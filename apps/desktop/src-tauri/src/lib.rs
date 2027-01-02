//! Tauri シェル。UI（ウェブビュー）とコアアクターを契約の型でつなぐだけにし、処理を持たない。

mod about;
mod alarm;
mod applog;
mod export_file;
mod hung_page;
mod launch_files;
#[cfg(target_os = "linux")]
mod linux_render;
mod startup;
mod window_ui;

use messages::tr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use app_core::{
    Core, CoreHandle, EngineAvailability, EngineConfig, EngineFactory, FileLoader, Microphone,
    Prepared, Recognizer, Services, VoiceprintService,
};
use asr_adapter::{
    DiarizationBackend, EngineOptions, EngineTurn, Library, LiveConfig, LiveEngine, SAMPLE_RATE,
};
use contract::{Command, CommandResult, CoreEvent, StreamEvent};
use tauri::ipc::Channel;
use tauri::{Manager, State};

/// コアアクターへの窓口（アプリ全体で1つ）。
struct CoreState(Arc<CoreHandle>);

/// コアの契約バージョン。UIは自分の版と比べ、不一致なら警告する。
#[tauri::command]
fn contract_version() -> &'static str {
    contract::CONTRACT_VERSION
}

/// コマンドを実行して受理/拒否を返す。コアの処理を待つ間、非同期ランタイムを塞がない。
#[tauri::command]
async fn execute_command(
    state: State<'_, CoreState>,
    command: Command,
) -> Result<CommandResult, String> {
    let core = Arc::clone(&state.0);
    tauri::async_runtime::spawn_blocking(move || {
        // 断られた操作は診断のログへ（種類だけ。引数には本文が入りうる）。
        let kind = variant_name(&command);
        let result = core.execute(command);
        applog::rejected(&kind, &result);
        result
    })
    .await
    .map_err(|e| e.to_string())
}

/// 送れなかったイベントの扱い。画面が閉じた（チャネルが切れた）なら購読をやめる。
/// JSON にできない値（JavaScript の number で表せない整数, TYPE-002）はそのイベントだけを
/// 落として記録し、購読は続ける（1 件の不具合で画面への配送全体を止めない）。
fn keep_subscription(result: tauri::Result<()>) -> bool {
    match result {
        Ok(()) => true,
        Err(tauri::Error::Json(error)) => {
            eprintln!("desktop-asr: イベントを画面へ送れません（契約の値の範囲外）: {error}");
            true
        }
        Err(_) => false,
    }
}

/// イベントを購読する。最初に文書全体が届き、以後は順に届く。
/// ウィンドウが閉じて送れなくなったら、コア側で購読を外す。
/// 登録が済むのは待たない: 主のスレッドで動くので、コアが起動の準備中だと画面が固まる。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
fn subscribe_events(
    state: State<'_, CoreState>,
    on_event: Channel<CoreEvent>,
) -> Result<u64, String> {
    state
        .0
        .subscribe_posted(Box::new(move |event| {
            keep_subscription(on_event.send(event.clone()))
        }))
        .ok_or_else(|| tr!("shell.subscribeEvents").into())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
fn unsubscribe_events(state: State<'_, CoreState>, subscription_id: u64) {
    state.0.unsubscribe(subscription_id);
}

/// ASR ライブラリ（`.so` / `.dll` / `.dylib`）のパス。
const LIB_ENV: &str = "SHERPA_EMBED_ASR_LIB";
/// モデル一式（バンドル）のルート。
const ROOT_ENV: &str = "SHERPA_EMBED_ASR_ROOT";

/// ASR の入力サンプルレート（Hz）。
const RATE_HZ: u32 = 16_000;

/// Engine maintenance runs after every Actor message, but memory snapshots are
/// expensive enough that the OS query is refreshed only at this cadence.
const MEMORY_REFRESH_INTERVAL: Duration = Duration::from_secs(3);

struct MemorySampler {
    system: sysinfo::System,
    last_refresh: Option<Instant>,
    available_mb: Option<u64>,
}

impl MemorySampler {
    fn new() -> Self {
        Self {
            system: sysinfo::System::new(),
            last_refresh: None,
            available_mb: None,
        }
    }

    fn refresh_due_at(&self, now: Instant) -> bool {
        self.last_refresh
            .is_none_or(|last| now.saturating_duration_since(last) >= MEMORY_REFRESH_INTERVAL)
    }

    fn available_mb(&mut self, now: Instant) -> Option<u64> {
        if self.refresh_due_at(now) {
            self.system.refresh_memory();
            let available = self.system.available_memory();
            self.available_mb = (available > 0).then_some(available / (1024 * 1024));
            self.last_refresh = Some(now);
        }
        self.available_mb
    }
}
const _: () = assert!(RATE_HZ as usize == SAMPLE_RATE);

/// 英語モデルのフォルダ（`SHERPA_EMBED_ASR_EN_MODEL` で変えられる。既定はバンドルの中, 16.37.5）。
const EN_MODEL_ENV: &str = "SHERPA_EMBED_ASR_EN_MODEL";
const EN_MODEL_DIR: &str = "models/sherpa-onnx-zipformer-en-2023-06-26";

/// ASR 設定どおりのライブエンジンを作る（英語モデルは英語認識が有効なときだけ読み込む）。
struct LiveEngines {
    library: Library,
    options: EngineOptions,
    root: PathBuf,
    english: Result<PathBuf, String>,
    /// 声紋ストアが使える（話者識別で登録した人も識別する）。
    voiceprints: bool,
    /// Reuse one sysinfo instance and throttle refreshes across Actor messages.
    memory_sampler: Mutex<MemorySampler>,
    /// 設定を替えて作り直すとき、前のエンジンの解放を待つ（一括処理用のエンジンは並ばない）。
    live_turn: EngineTurn,
}

impl LiveEngines {
    fn new(library: Library, options: EngineOptions, root: &Path, voiceprints: bool) -> Self {
        let dir =
            std::env::var_os(EN_MODEL_ENV).map_or_else(|| root.join(EN_MODEL_DIR), PathBuf::from);
        let missing = asr_adapter::transducer_missing(&dir);
        let english = if missing.is_empty() {
            Ok(dir)
        } else {
            Err(tr!(
                "shell.liveEnginesNew",
                dir = dir.display(),
                join = missing.join(", ")
            ))
        };
        Self {
            library,
            options,
            root: root.to_path_buf(),
            english,
            voiceprints,
            memory_sampler: Mutex::new(MemorySampler::new()),
            live_turn: EngineTurn::default(),
        }
    }
}

/// 文脈補正に要る軽量モデル（かな漢字表か n-gram）があるか。
fn correction_ready(root: &Path) -> bool {
    root.join("models/seibunka/kana_kanji.tsv").is_file()
        || root.join("configs/seibunka_ngram.bin").is_file()
}

/// 認識モード → ライブラリの `input_mode`。
fn input_mode(mode: contract::RecognitionMode) -> &'static str {
    match mode {
        contract::RecognitionMode::Auto => "auto",
        contract::RecognitionMode::Mix => "mix",
        contract::RecognitionMode::Separate => "separate",
    }
}

/// 左右を分けて認識するとき、話者を声で決めるか（`channel_diarization`）。
///
/// 自動なら声で決める。Web会議の PC の音には何人もの声が入り、「チャンネル = 話者」では 1 人に
/// まとまるため。「1 人 1 マイク」を選んだときはチャンネルで決める。ライブラリの既定は版で違う
/// （`85217f9` から声）ので、どちらも明示する。
fn speakers_by_voice(mode: contract::RecognitionMode) -> bool {
    mode != contract::RecognitionMode::Separate
}

impl EngineFactory for LiveEngines {
    fn english_unavailable(&self) -> Option<String> {
        self.english.as_ref().err().cloned()
    }

    fn features(&self) -> Vec<contract::FeatureEntry> {
        use contract::{FeatureEntry, FeatureKey as K, FeatureState as S};
        let unavailable = |reason: &str| S::Unavailable {
            reason: reason.into(),
        };
        let diarization = if self.library.info().diarization_available {
            S::Available
        } else {
            unavailable(tr!("shell.features"))
        };
        let voiceprint = if self.voiceprints {
            S::Available
        } else {
            unavailable(tr!("shell.features2"))
        };
        let english = match &self.english {
            Ok(_) => S::ModelDependent,
            Err(reason) => unavailable(reason),
        };
        let correction = if correction_ready(&self.root) {
            S::Available
        } else {
            unavailable(tr!("shell.features3"))
        };
        vec![
            FeatureEntry {
                key: K::Normalization,
                state: S::ModelDependent,
            },
            FeatureEntry {
                key: K::ContextCorrection,
                state: correction,
            },
            FeatureEntry {
                key: K::Diarization,
                state: diarization,
            },
            FeatureEntry {
                key: K::Voiceprint,
                state: voiceprint,
            },
            FeatureEntry {
                key: K::EnglishModel,
                state: english,
            },
            FeatureEntry {
                key: K::ArrayMode,
                state: S::ModelDependent,
            },
            FeatureEntry {
                key: K::HotwordsLive,
                state: S::Available,
            },
            FeatureEntry {
                key: K::DictionaryLive,
                state: S::Available,
            },
        ]
    }

    fn available_memory_mb(&self) -> Option<u64> {
        self.memory_sampler
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .available_mb(Instant::now())
    }

    fn create(
        &self,
        config: &EngineConfig,
        sink: Box<dyn FnMut(asr_adapter::Delivery) + Send>,
    ) -> Result<Arc<dyn Recognizer>, String> {
        // 初回の確定を速くするため、無音 1 秒で暖機する（docs/asr-performance-plan.md §12）。
        self.spawn(
            self.options.clone(),
            config,
            Some(vec![0.0; SAMPLE_RATE]),
            Some(self.live_turn.clone()),
            sink,
        )
    }

    fn create_batch(
        &self,
        config: &EngineConfig,
        sink: Box<dyn FnMut(asr_adapter::Delivery) + Send>,
    ) -> Result<Arc<dyn Recognizer>, String> {
        // ファイル処理の設定（Partial なし）。暖機しない（エンジンは Job をまたいで使い回す）。
        let preset = EngineOptions::offline(&self.root);
        let options = EngineOptions {
            num_threads_asr: preset.num_threads_asr,
            parallel_workers: preset.parallel_workers,
            beam_search: preset.beam_search,
            asr_pool_threads: preset.asr_pool_threads,
            partials: preset.partials,
            ..self.options.clone()
        };
        self.spawn(options, config, None, None, sink)
    }
}

impl LiveEngines {
    fn spawn(
        &self,
        mut options: EngineOptions,
        config: &EngineConfig,
        warmup: Option<Vec<f32>>,
        turn: Option<EngineTurn>,
        sink: Box<dyn FnMut(asr_adapter::Delivery) + Send>,
    ) -> Result<Arc<dyn Recognizer>, String> {
        options.seibunka = Some(config.normalize);
        // ライブラリの既定も有効。モデルがあるときだけ明示し、足りないときは警告を出さない。
        options.correction_suggest = Some(correction_ready(&self.root));
        options.dictionary.clone_from(&config.dictionary);
        // 話者識別: 話者分離。声紋ストアが使えれば登録した人の識別も行う（native）。
        options.diarization = config.speakers && self.library.info().diarization_available;
        options.diarization_backend = options.diarization.then_some(if self.voiceprints {
            DiarizationBackend::Native
        } else {
            DiarizationBackend::Host
        });
        if config.english {
            let dir = self.english.clone()?;
            options.languages = vec![("en".into(), dir)];
        }
        // 話者の付け直しは変わった区間だけ受け取る（既定は約 30 秒ごとにセッションの全区間）。
        options
            .extra
            .push(("relabel_changed_only".into(), "1".into()));
        // 認識モード・主言語（UX-07）。1 チャンネルの入力では mix と同じ。
        options
            .extra
            .push(("input_mode".into(), input_mode(config.mode).into()));
        if options.diarization {
            options.extra.push((
                "channel_diarization".into(),
                u8::from(speakers_by_voice(config.mode)).to_string(),
            ));
        }
        options
            .extra
            .push(("language".into(), config.language.clone()));
        // 区切り文字を含むパスなどは作る前に断る。
        options
            .to_options_string()
            .map_err(|e| tr!("shell.spawn", e = e))?;
        let config = LiveConfig {
            options,
            turn,
            warmup,
            // モデルの読み込みは CPU を使い切るので、起動時は画面が出てから始める。
            before_create: Some(startup::wait_for_page),
            ..LiveConfig::default()
        };
        LiveEngine::spawn(&self.library, config, sink)
            .map(|engine| Arc::new(engine) as Arc<dyn Recognizer>)
            .map_err(|e| e.to_string())
    }
}

/// 入力デバイス（マイク）。選んだデバイスが無ければ開始を失敗させる（既定へ黙って切り替えない）。
struct DefaultMicrophone;

impl Microphone for DefaultMicrophone {
    fn open(&self) -> Result<Box<dyn audio::Source>, String> {
        self.open_device(None)
    }

    fn open_device(&self, device_id: Option<&str>) -> Result<Box<dyn audio::Source>, String> {
        audio::open_input(device_id).map_err(|e| e.to_string())
    }

    fn meeting(&self) -> bool {
        audio::loopback_supported()
    }

    fn devices(&self) -> Result<Vec<audio::InputDevice>, String> {
        audio::input_devices().map_err(|e| e.to_string())
    }
}

/// 環境変数で指定された ASR ライブラリとモデルを読み込む。
fn load_asr(bundled: &[PathBuf]) -> Result<(Library, PathBuf), String> {
    let (lib, root) = asr_location(bundled)?;
    let library = Library::load(Path::new(&lib))
        .map_err(|e| tr!("shell.loadAsr", e = e, reinstall_hint = reinstall_hint()))?;
    let missing = library
        .bundle_check(Some(&root))
        .map_err(|e| tr!("shell.loadAsr2", e = e, reinstall_hint = reinstall_hint()))?;
    if !missing.is_empty() {
        return Err(missing_models_message(&missing));
    }
    Ok((library, root))
}

/// 同梱の音声認識が欠けている・壊れているときの案内（W3-4）。編集・録音・保存は使える。
fn reinstall_hint() -> &'static str {
    tr!("shell.reinstallHint")
}

fn missing_models_message(missing: &[String]) -> String {
    const SHOWN: usize = 3;
    let list = missing
        .iter()
        .take(SHOWN)
        .cloned()
        .collect::<Vec<_>>()
        .join("、");
    let more = match missing.len().saturating_sub(SHOWN) {
        0 => String::new(),
        n => tr!("shell.shown", n = n),
    };
    tr!(
        "shell.shown2",
        list = list,
        more = more,
        reinstall_hint = reinstall_hint()
    )
}

/// ASR ライブラリのファイル名（OS ごと）。
const LIB_FILE: &str = if cfg!(windows) {
    "sherpa_embed_asr.dll"
} else if cfg!(target_os = "macos") {
    "libsherpa_embed_asr.dylib"
} else {
    "libsherpa_embed_asr.so"
};

/// ASR ライブラリとモデルの場所。環境変数があればそれ、無ければ同梱の `asr/`
/// （`asr/<ライブラリ>` と `asr/models/…`。`tools/package/stage-asr.sh` で用意する）。
fn asr_location(bundled: &[PathBuf]) -> Result<(PathBuf, PathBuf), String> {
    let lib = std::env::var_os(LIB_ENV).map(PathBuf::from);
    let root = std::env::var_os(ROOT_ENV).map(PathBuf::from);
    if let (Some(lib), Some(root)) = (&lib, &root) {
        return Ok((lib.clone(), root.clone()));
    }
    for dir in bundled {
        let candidate = dir.join(LIB_FILE);
        if candidate.is_file() {
            return Ok((
                lib.unwrap_or(candidate),
                root.unwrap_or_else(|| dir.clone()),
            ));
        }
    }
    Err(tr!("shell.asrLocation", reinstall_hint = reinstall_hint()))
}

/// 同梱の ASR を探す場所: 実行ファイルの隣の `asr/`（持ち運び用）、インストール先のリソース。
fn bundled_asr_dirs(resource_dir: Option<PathBuf>) -> Vec<PathBuf> {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("asr")));
    exe.into_iter()
        .chain(resource_dir.map(|d| d.join("asr")))
        .collect()
}

/// 取り込める音声の拡張子（ダイアログの絞り込み）。
const AUDIO_EXTENSIONS: &[&str] = &["wav", "mp3", "m4a", "aac", "flac", "ogg", "wma"];
const VIDEO_EXTENSIONS: &[&str] = &["mp4", "mov", "mkv", "m4v", "webm", "avi", "wmv"];

/// 「このアプリについて」: 版・音声認識の状態・ライセンス文書の一覧。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
fn app_info(state: State<'_, about::AboutState>) -> about::AppInfo {
    about::info(&state)
}

/// ライセンス文書を読む（一覧の `id` だけ）。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
fn read_notice(state: State<'_, about::AboutState>, id: String) -> Result<String, String> {
    about::read(&state, &id)
}

/// 上書きの事前確認用: パスにファイルが既にあるか。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
fn path_exists(path: String) -> bool {
    // 画面が選んだ絶対パスだけを調べる（相対パスは作業フォルダ次第で意味が変わる, S2-004）。
    let path = std::path::Path::new(&path);
    path.is_absolute() && path.exists()
}

/// フォルダに新しいファイルを作れるか。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
fn directory_writable(path: String) -> bool {
    let dir = std::path::Path::new(&path);
    if !dir.is_absolute() || !dir.is_dir() {
        return false;
    }
    // 同じ名前のファイルがもうあれば、中身を消さずに別の名前で確かめる。
    for n in 0..16 {
        let probe = dir.join(format!(
            ".desktop-asr-write-probe-{}-{n}",
            std::process::id()
        ));
        match std::fs::File::create_new(&probe) {
            Ok(_) => {
                let _ = std::fs::remove_file(&probe);
                return true;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return false,
        }
    }
    false
}

/// 取り込み先に書けないときの一時フォルダ。
#[tauri::command]
fn import_temp_dir() -> String {
    let dir = std::env::temp_dir().join("desktop-asr");
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        // 取り込む文書が入る。ほかの利用者に読ませない。
        let _ = std::fs::DirBuilder::new().mode(0o700).create(&dir);
    }
    #[cfg(not(unix))]
    let _ = std::fs::create_dir_all(&dir);
    dir.display().to_string()
}

/// ファイルを選ぶ（OS の標準のダイアログ）。`kind` は選ぶものの種類、`multiple` は複数選ぶか。
/// 選ばなければ `None`。`DESKTOP_ASR_PATH_PROMPT` があればダイアログを出さず `Err("prompt")`
/// （UI がパスの入力欄で聞く。WebDriver の試験用）。
#[tauri::command]
async fn choose_paths(
    app: tauri::AppHandle,
    grants: State<'_, export_file::ExportGrants>,
    kind: String,
    suggested: Option<String>,
) -> Result<Option<Vec<String>>, String> {
    use tauri_plugin_dialog::DialogExt;
    if std::env::var_os("DESKTOP_ASR_PATH_PROMPT").is_some() {
        return Err("prompt".into());
    }
    let dialog = app.dialog().file();
    let to_strings = |paths: Vec<tauri_plugin_dialog::FilePath>| -> Vec<String> {
        paths
            .into_iter()
            .filter_map(|p| p.into_path().ok())
            .map(|p| p.display().to_string())
            .collect()
    };
    let one = |p: Option<tauri_plugin_dialog::FilePath>| p.map(|p| to_strings(vec![p]));
    let picked = match kind.as_str() {
        "openProject" => one(dialog
            .set_title(tr!("shell.choosePaths"))
            .add_filter(tr!("shell.choosePaths2"), &["vdoc"])
            .blocking_pick_file()),
        "relocateAudio" => one(dialog
            .set_title(tr!("shell.choosePaths3"))
            .add_filter(tr!("shell.choosePaths4"), AUDIO_EXTENSIONS)
            .blocking_pick_file()),
        "importAudio" => dialog
            .set_title(tr!("shell.choosePaths5"))
            .add_filter(tr!("shell.choosePaths4"), AUDIO_EXTENSIONS)
            .blocking_pick_files()
            .map(to_strings),
        "importVideo" => dialog
            .set_title(tr!("shell.choosePaths6"))
            .add_filter(tr!("shell.choosePaths7"), VIDEO_EXTENSIONS)
            .blocking_pick_files()
            .map(to_strings),
        "importMedia" => dialog
            .set_title(tr!("shell.choosePaths8"))
            .add_filter(
                tr!("shell.choosePaths9"),
                &[AUDIO_EXTENSIONS, VIDEO_EXTENSIONS].concat(),
            )
            .blocking_pick_files()
            .map(to_strings),
        "batchAudio" => dialog
            .set_title(tr!("shell.choosePaths10"))
            .add_filter(
                tr!("shell.choosePaths9"),
                &[AUDIO_EXTENSIONS, VIDEO_EXTENSIONS].concat(),
            )
            .add_filter(tr!("shell.choosePaths4"), AUDIO_EXTENSIONS)
            .add_filter(tr!("shell.choosePaths7"), VIDEO_EXTENSIONS)
            .blocking_pick_files()
            .map(to_strings),
        "batchOutput" => one(dialog
            .set_title(tr!("shell.choosePaths11"))
            .blocking_pick_folder()),
        "saveProject" => one(dialog
            .set_title(tr!("shell.choosePaths12"))
            .add_filter(tr!("shell.choosePaths2"), &["vdoc"])
            .set_file_name(suggested.unwrap_or_else(|| tr!("shell.choosePaths13").into()))
            .blocking_save_file()),
        "exportSettings" => one(dialog
            .set_title(tr!("shell.choosePaths14"))
            .add_filter(tr!("shell.choosePaths15"), &["json"])
            .set_file_name(suggested.unwrap_or_else(|| "asr-settings.json".into()))
            .blocking_save_file()),
        "importSettings" => one(dialog
            .set_title(tr!("shell.choosePaths16"))
            .add_filter(tr!("shell.choosePaths15"), &["json"])
            .blocking_pick_file()),
        "exportKeyBindings" => one(dialog
            .set_title(tr!("shell.choosePaths17"))
            .add_filter(tr!("shell.choosePaths18"), &["json"])
            .set_file_name(suggested.unwrap_or_else(|| "vdoc-keys.json".into()))
            .blocking_save_file()),
        "importKeyBindings" => one(dialog
            .set_title(tr!("shell.choosePaths19"))
            .add_filter(tr!("shell.choosePaths18"), &["json"])
            .blocking_pick_file()),
        "exportFile" => {
            let name = suggested.unwrap_or_else(|| tr!("shell.choosePaths20").into());
            let dialog = dialog.set_title(tr!("shell.choosePaths21"));
            let dialog = match export_file::extension_of(&name) {
                Some(ext) => {
                    dialog.add_filter(tr!("shell.choosePaths22", ext = ext), &[ext.as_str()])
                }
                None => dialog,
            };
            let picked = one(dialog.set_file_name(name).blocking_save_file());
            // 書けるのは、ここで選ばれたパスだけ（write_export_file）。
            if let Some(paths) = &picked {
                for path in paths {
                    grants.grant(PathBuf::from(path));
                }
            }
            picked
        }
        other => return Err(tr!("shell.choosePaths23", other = other)),
    };
    Ok(picked.filter(|paths| !paths.is_empty()))
}

/// 書き出したファイルを書く（W1-1）。本体は生のバイト列、パスは `path` ヘッダー（encodeURIComponent）。
/// 書けるのは書き出しの保存ダイアログで選んだパスだけ。試験の設定（`DESKTOP_ASR_PATH_PROMPT`）では入力されたパス。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
fn write_export_file(
    request: tauri::ipc::Request<'_>,
    grants: State<'_, export_file::ExportGrants>,
) -> Result<(), String> {
    let raw = request
        .headers()
        .get("path")
        .and_then(|v| v.to_str().ok())
        .ok_or_else(|| tr!("shell.writeExportFile").to_string())?;
    let path = PathBuf::from(export_file::percent_decode(raw)?);
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err(tr!("shell.writeExportFile2").into());
    };
    let prompt_mode = std::env::var_os("DESKTOP_ASR_PATH_PROMPT").is_some();
    let expected_parent = if prompt_mode {
        None
    } else {
        Some(
            grants
                .take(&path)
                .ok_or_else(|| tr!("shell.writeExportFile3").to_string())?,
        )
    };
    export_file::write_atomically_in_parent(&path, data, expected_parent.as_deref())
        .map_err(|error| tr!("shell.writeExportFile4", error = error))
}

/// 録音ジャーナルの置き場所。`DESKTOP_ASR_RECORDING_DIR` で変えられる（既定は一時ディレクトリ）。
fn recording_dir() -> Option<PathBuf> {
    std::env::var_os("DESKTOP_ASR_RECORDING_DIR").map(PathBuf::from)
}

/// アプリ管理領域（バックアップ・保存の目印, 10.3）。`DESKTOP_ASR_DATA_DIR` で変えられる。
/// 次に、実行ファイルの隣に `data` フォルダがあればそこ（持ち運び版。インストール不要の ZIP）。
/// 既定は OS の利用者ごとのアプリデータのフォルダ（インストール先とは別）。
fn data_dir(default: Option<PathBuf>) -> Option<PathBuf> {
    std::env::var_os("DESKTOP_ASR_DATA_DIR")
        .map(PathBuf::from)
        .or_else(portable_root)
        .or(default)
}

/// 持ち運び版のデータの置き場（実行ファイルの隣の `data` フォルダ。無ければ持ち運び版ではない）。
fn portable_root() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    portable_data_in(exe.parent()?)
}

/// `dir` に `data` フォルダがあればそのパス。
fn portable_data_in(dir: &Path) -> Option<PathBuf> {
    let data = dir.join("data");
    data.is_dir().then_some(data)
}

/// 声紋ストアのファイル。`DESKTOP_ASR_VOICEPRINT_STORE` で変えられる
/// （既定はライブラリの利用者フォルダの `voiceprints.oed`。相対パスはその下）。
/// 持ち運び版では `data/voiceprints.oed`（暗号化は Windows の利用者ごとなので、別の PC・利用者では開けない）。
fn voiceprint_store() -> Option<PathBuf> {
    std::env::var_os("DESKTOP_ASR_VOICEPRINT_STORE")
        .map(PathBuf::from)
        .or_else(|| portable_root().map(|d| d.join("voiceprints.oed")))
}

/// 声紋ストア（正本は ASR ライブラリの暗号化声紋ストア, 16.37.3）。エンジンと同じファイルを開く。
/// 暗号化できない環境では使わない（平文へ退避しない）。
fn voiceprints(library: &Library, options: &EngineOptions) -> VoiceprintService {
    if !library.info().seal_available {
        return VoiceprintService::Unavailable(tr!("shell.voiceprints").into());
    }
    match library.open_voiceprint_store(&options.voiceprint_store_options()) {
        Ok(store) => VoiceprintService::Store(Box::new(store)),
        Err(e) => VoiceprintService::Unavailable(tr!("shell.voiceprints2", e = e)),
    }
}

/// アプリ管理 DB のバックアップの暗号化（ライブラリの封印。この PC・この利用者だけが開ける）。
struct LibrarySealer {
    library: Library,
    user_dir: Option<PathBuf>,
}

impl app_core::Sealer for LibrarySealer {
    fn seal(&self, path: &Path, data: &[u8]) -> Result<(), String> {
        self.library
            .seal_file(self.user_dir.as_deref(), path, data)
            .map_err(|e| e.to_string())
    }

    fn unseal(&self, path: &Path) -> Result<Vec<u8>, String> {
        self.library
            .unseal_file(self.user_dir.as_deref(), path)
            .map_err(|e| e.to_string())
    }
}

/// 再生器の報告の受け口。
type PlaybackSink = Box<dyn FnMut(audio::PlayerReport) + Send + 'static>;

/// 再生（出力デバイスが無ければ再生なし）。
fn open_player(sink: PlaybackSink) -> Option<audio::Player> {
    audio::DeviceOutput::open_default()
        .map_err(|e| e.to_string())
        .and_then(|output| audio::Player::start(Box::new(output), sink).map_err(|e| e.to_string()))
        .inspect_err(|e| applog::log(&tr!("shell.openPlayer", e = e)))
        .ok()
}

/// ASR 以外の部品: 音声の取り込み、マイク、再生。
fn devices(player: Option<audio::Player>, data_dir: Option<PathBuf>) -> Services {
    Services {
        loader: Some(Arc::new(FileLoader)),
        microphone: Some(Arc::new(DefaultMicrophone)),
        recording_dir: recording_dir(),
        player,
        data_dir,
        ..Services::default()
    }
}

/// 音声認識の状態（使えるなら `Ok((版, モデルの場所))`、使えなければ理由）。
type AsrOutcome = Result<(String, PathBuf), String>;

/// コアを起動する。ライブラリの読み込みと装置を開くのはコアのスレッドで行い、待たずに戻る
/// （その間に主のスレッドがウェブビューを作る）。画面の操作・購読は準備が済んでから順に処理する。
/// 音声認識の状態は、分かったときに `on_asr` へ渡す。
fn start_core(
    data_dir: Option<PathBuf>,
    bundled: Vec<PathBuf>,
    on_asr: impl FnOnce(AsrOutcome) + Send + 'static,
) -> CoreHandle {
    let handle = CoreHandle::spawn(empty_core());
    let playback = handle.playback_sink();
    handle.prepare(move || {
        // 音声の出力先を開くのとライブラリの読み込みは、互いに待たない。
        let (player, asr) = std::thread::scope(|scope| {
            let player = scope.spawn(|| open_player(playback));
            let asr = load_asr(&bundled);
            (player.join().unwrap_or_default(), asr)
        });
        startup::mark(tr!("shell.startCore"));
        let (prepared, outcome) = prepare_core(asr, devices(player, data_dir), &bundled);
        startup::mark(tr!("shell.startCore2"));
        on_asr(outcome);
        prepared
    });
    let mut seen = Vec::new();
    handle.subscribe_posted(Box::new(move |event| {
        applog::event(event, &mut seen);
        startup::engine_event(event);
        true
    }));
    handle
}

fn empty_core() -> Core {
    let rate = domain::SampleRate::new(RATE_HZ).expect("0 ではない");
    Core::new(
        domain::TranscriptDocument::empty(rate),
        Vec::new(),
        Box::new(domain::RandomIdSource),
    )
}

/// コアに取り付ける部品をまとめる。ASR が使えれば、エンジンはコアが裏で起動する。
fn prepare_core(
    asr: Result<(Library, PathBuf), String>,
    devices: Services,
    bundled: &[PathBuf],
) -> (Prepared, AsrOutcome) {
    match asr {
        Ok((library, root)) => {
            let outcome = Ok((library.info().version.clone(), root.clone()));
            applog::log(&tr!(
                "shell.prepareCore",
                version = library.info().version,
                diarization_available = library.info().diarization_available,
                root = root.display()
            ));
            let mut options = EngineOptions::live(&root);
            options.voiceprint_store = voiceprint_store();
            // 認識経過表示の既定は無効。有効ならコアがエンジンを作った直後に伝える。
            options.partials.emit_partials = Some(false);
            let voiceprints = voiceprints(&library, &options);
            let usable = matches!(voiceprints, VoiceprintService::Store(_));
            // 暗号化できない環境では DB のバックアップを作らない（平文では作らない, 16.19.10）。
            let sealer: Option<Arc<dyn app_core::Sealer>> =
                library.info().seal_available.then(|| {
                    Arc::new(LibrarySealer {
                        library: library.clone(),
                        user_dir: options.user_dir.clone(),
                    }) as Arc<dyn app_core::Sealer>
                });
            // エンジンはコアが ASR 設定（英語認識・正文化・辞書・話者識別）を読んでから作る。
            let engines = LiveEngines::new(library, options, &root, usable);
            let prepared = Prepared {
                core: empty_core(),
                services: Services {
                    engines: Some(Arc::new(engines)),
                    voiceprints,
                    sealer,
                    ..devices
                },
                engine: EngineAvailability::Preparing,
            };
            (prepared, outcome)
        }
        Err(reason) => {
            applog::log(&tr!(
                "shell.prepareCore2",
                reason = reason,
                join = bundled
                    .iter()
                    .map(|d| d.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
            // ASR が無くても編集の骨格は動かせるよう、見本文書で起動する。
            // 音声認識が無くても、取り込み・録音（ジャーナルへの保全）・再生はできる。
            let (document, speakers) = app_core::demo::document();
            let prepared = Prepared {
                core: Core::new(document, speakers, Box::new(domain::RandomIdSource)),
                services: devices,
                engine: EngineAvailability::Unavailable(reason.clone()),
            };
            (prepared, Err(reason))
        }
    }
}

/// 高頻度ストリーム（再生位置・録音の境界）を購読する。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
fn subscribe_stream(
    state: State<'_, CoreState>,
    on_event: Channel<StreamEvent>,
) -> Result<u64, String> {
    state
        .0
        .subscribe_stream_posted(Box::new(move |event| {
            keep_subscription(on_event.send(event.clone()))
        }))
        .ok_or_else(|| tr!("shell.subscribeStream").into())
}

#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
fn unsubscribe_stream(state: State<'_, CoreState>, subscription_id: u64) {
    state.0.unsubscribe_stream(subscription_id);
}

/// 主のウィンドウを開く（設定は tauri.conf.json、`create: false` にしてここで作る）。
/// 持ち運び版では 画面（`WebView2`）の利用者データも `data/webview` に置き、PC に残さない。
/// 画面が固まって作り直すときも、同じ作り方をする（`hung_page`）。
fn open_main_window(app: &tauri::AppHandle) -> tauri::Result<()> {
    let Some(config) = app.config().app.windows.first().cloned() else {
        return Ok(());
    };
    // 右クリックのメニューの「貼り付け」で、クリップボードを読む。
    let mut builder =
        tauri::WebviewWindowBuilder::from_config(app, &config)?.enable_clipboard_access();
    // タイトルバーは画面が描く（`main_window_action`）。画面の端での大きさの変更は Tauri が受ける。
    #[cfg(not(target_os = "macos"))]
    {
        builder = builder.decorations(false);
    }
    if let Some(dir) = &app.state::<window_ui::WebviewData>().0 {
        builder = builder.data_directory(dir.clone());
    }
    // 起動中の窓を出せる OS では、中身を読み終えるまで主の画面を隠しておく（白い画面を見せない）。
    if startup::hide_until_loaded() {
        builder = builder.visible(false);
    }
    builder
        .on_page_load(|window, payload| {
            if matches!(payload.event(), tauri::webview::PageLoadEvent::Finished) {
                startup::page_loaded(&window);
            }
        })
        .build()?;
    Ok(())
}

/// アプリを起動する。
///
/// # Panics
/// Tauri の起動に失敗した場合。
#[allow(clippy::too_many_lines)] // 起動の手順とコマンドの一覧を、上から順に読めるように並べる
pub fn run() {
    #[cfg(target_os = "linux")]
    linux_render::prepare();
    startup::begin();
    tauri::Builder::default()
        // 単一起動: 2 つ目の起動は今のウィンドウを前へ出して終わる
        // （同じデータ領域・未保存の編集の記録を 2 つの実行で取り合わない）。
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            if let Some(window) = app.get_webview_window(window_ui::MAIN) {
                let _ = window.unminimize();
                let _ = window.show();
                let _ = window.set_focus();
            }
            // エクスプローラーで .vdoc を開いた: 今のウィンドウで開く（未保存の確認は UI が行う）。
            launch_files::forward(app, args, &cwd);
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let cwd = std::env::current_dir().unwrap_or_default();
            app.manage(launch_files::LaunchFiles::new(launch_files::vdoc_paths(
                std::env::args(),
                &cwd,
            )));
            startup::show_splash(app.handle());
            let portable = portable_root();
            let data_dir = data_dir(app.path().app_local_data_dir().ok());
            applog::init(data_dir.as_deref());
            applog::log(&tr!(
                "shell.run",
                env = env!("CARGO_PKG_VERSION"),
                os = std::env::consts::OS,
                arch = std::env::consts::ARCH
            ));
            if let Some(dir) = &portable {
                applog::log(&tr!("shell.run2", dir = dir.display()));
            }
            if let Err(e) = asr_adapter::power::disable_power_throttling() {
                applog::log(&e);
            }
            let resource_dir = app.path().resource_dir().ok();
            let bundled = bundled_asr_dirs(resource_dir.clone());
            let about = about::AboutState::new(
                about::app_notice_dirs(resource_dir.as_deref()),
                // 認識は使えなくても、同梱の asr フォルダにライセンスがあれば見せる。
                bundled.iter().map(|dir| dir.join("licenses")).collect(),
            );
            app.manage(about.clone());
            // コアの準備は裏で進め、主のスレッドはすぐに画面を作り始める。
            let core = start_core(data_dir, bundled, move |asr| about.set_asr(asr));
            hung_page::watch(app.handle(), &core);
            app.manage(CoreState(Arc::new(core)));
            window_ui::manage(app, portable.as_ref().map(|dir| dir.join("webview")));
            app.manage(export_file::ExportGrants::default());
            // 画面はコアの状態を使うので、すべて用意してから作る。
            open_main_window(app.handle())?;
            startup::mark(tr!("shell.run3"));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            contract_version,
            execute_command,
            subscribe_events,
            unsubscribe_events,
            subscribe_stream,
            unsubscribe_stream,
            choose_paths,
            path_exists,
            directory_writable,
            import_temp_dir,
            write_export_file,
            app_info,
            read_notice,
            window_ui::open_recorder_window,
            window_ui::show_main_window,
            window_ui::close_recorder_window,
            window_ui::keep_recorder_window,
            window_ui::drag_recorder_window,
            window_ui::main_window_action,
            window_ui::main_window_maximized,
            window_ui::set_taskbar_status,
            window_ui::notify,
            window_ui::set_close_guard,
            window_ui::confirm_close,
            hung_page::close_request_received,
            hung_page::page_alive,
            launch_files::take_launch_files,
            alarm::set_alarm,
            alarm::documents_dir
        ])
        .on_window_event(window_ui::on_window_event)
        .build(tauri::generate_context!())
        .expect("アプリを起動できません")
        .run(|app, event| {
            // 固まった画面を作り直す間は、ウィンドウが無くなっても終わらせない。
            if let tauri::RunEvent::ExitRequested {
                api, code: None, ..
            } = &event
                && app
                    .try_state::<hung_page::HungPage>()
                    .is_some_and(|page| page.reopening())
            {
                api.prevent_exit();
            }
            // 終了時にコアを明示的に止める（録音の末尾・未保存の編集の記録・バックアップ・ロックの解放）。
            // Tauri は終了時に管理中の状態を破棄しないので、CoreHandle の Drop は呼ばれない。
            if let tauri::RunEvent::Exit = event
                && let Some(core) = app.try_state::<CoreState>()
            {
                applog::log(tr!("shell.run4"));
                core.0.shutdown();
            }
        });
}

/// 列挙の値の名前（`Debug` の先頭）だけを取る。名前を書き終えたところで書式化を打ち切るので、
/// 本文などの大きな引数を文字列にしない（REV5-007）。
fn variant_name<T: std::fmt::Debug>(value: &T) -> String {
    use std::fmt::Write as _;

    // 派生した Debug は最初の 1 回の書き込みで名前を書く（続けて「 {」「(」と中身）。
    // 最初の書き込みだけを受け取り、以降は失敗を返して書式化を止める。
    struct Head(String);
    impl std::fmt::Write for Head {
        fn write_str(&mut self, s: &str) -> std::fmt::Result {
            let name = s.split([' ', '{', '(']).next().unwrap_or_default();
            self.0.push_str(name);
            Err(std::fmt::Error)
        }
    }
    let mut head = Head(String::new());
    let _ = write!(head, "{value:?}");
    head.0
}

#[cfg(test)]
mod tests {
    use super::{portable_data_in, variant_name};

    #[derive(Debug)]
    #[allow(dead_code)] // 書式化の形だけを試す
    enum Sample {
        Unit,
        Tuple(String),
        Struct { text: String },
    }

    #[test]
    fn variant_name_takes_only_the_name() {
        assert_eq!(variant_name(&Sample::Unit), "Unit");
        assert_eq!(variant_name(&Sample::Tuple("本文".repeat(10_000))), "Tuple");
        assert_eq!(
            variant_name(&Sample::Struct {
                text: "本文".into()
            }),
            "Struct"
        );
        assert_eq!(variant_name(&contract::Command::Undo), "Undo");
    }

    #[test]
    fn 一人一マイクだけチャンネルで話者を決める() {
        use contract::RecognitionMode::{Auto, Mix, Separate};
        assert!(super::speakers_by_voice(Auto));
        assert!(super::speakers_by_voice(Mix));
        assert!(!super::speakers_by_voice(Separate));
    }

    #[test]
    fn 欠けたモデルの案内は数件だけ示して入れ直しを勧める() {
        let missing: Vec<String> = (1..=5).map(|i| format!("models/m{i}.onnx")).collect();
        let message = super::missing_models_message(&missing);
        assert!(message.contains("models/m1.onnx、models/m2.onnx、models/m3.onnx ほか 2 件"));
        assert!(message.contains("入れ直して"));
        assert!(message.contains("編集・録音・保存はそのまま使えます"));
    }

    #[test]
    fn 実行ファイルの隣にdataがあれば持ち運び版() {
        let dir = std::env::temp_dir().join(format!("desktop-asr-portable-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(portable_data_in(&dir), None);
        std::fs::create_dir_all(dir.join("data")).unwrap();
        assert_eq!(portable_data_in(&dir), Some(dir.join("data")));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod memory_sampler_tests {
    use super::*;

    #[test]
    fn memory_sampler_throttles_os_refreshes_without_recreating_system() {
        let now = Instant::now();
        let mut sampler = MemorySampler::new();
        assert!(sampler.refresh_due_at(now));
        sampler.last_refresh = Some(now);
        sampler.available_mb = Some(4_096);
        let before_refresh = (now + MEMORY_REFRESH_INTERVAL)
            .checked_sub(Duration::from_millis(1))
            .unwrap();
        assert!(!sampler.refresh_due_at(before_refresh));
        assert_eq!(sampler.available_mb(before_refresh), Some(4_096));
        assert!(sampler.refresh_due_at(now + MEMORY_REFRESH_INTERVAL));
    }
}
