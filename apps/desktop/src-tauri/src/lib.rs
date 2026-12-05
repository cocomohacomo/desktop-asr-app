//! Tauri シェル。UI（ウェブビュー）とコアアクターを契約の型でつなぐだけにし、処理を持たない。

use std::path::{Path, PathBuf};
use std::sync::Arc;

use app_core::{
    AudioLoader, AudioTrack, Core, CoreHandle, EngineAvailability, Microphone, Services,
};
use asr_adapter::{EngineOptions, Library, LiveConfig, LiveEngine, SAMPLE_RATE};
use contract::{Command, CommandResult, CoreEvent};
use tauri::State;
use tauri::ipc::Channel;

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
    tauri::async_runtime::spawn_blocking(move || core.execute(command))
        .await
        .map_err(|e| e.to_string())
}

/// イベントを購読する。最初に文書全体が届き、以後は順に届く。
/// ウィンドウが閉じて送れなくなったら、コア側で購読を外す。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
fn subscribe_events(state: State<'_, CoreState>, on_event: Channel<CoreEvent>) {
    state
        .0
        .subscribe(Box::new(move |event| on_event.send(event.clone()).is_ok()));
}

/// ASR ライブラリ（`.so` / `.dll` / `.dylib`）のパス。
const LIB_ENV: &str = "SHERPA_EMBED_ASR_LIB";
/// モデル一式（バンドル）のルート。
const ROOT_ENV: &str = "SHERPA_EMBED_ASR_ROOT";

/// ASR の入力サンプルレート（Hz）。
const RATE_HZ: u32 = 16_000;
const _: () = assert!(RATE_HZ as usize == SAMPLE_RATE);

/// ライブラリのデコーダで音声ファイルを読み、認識用に 16 kHz mono へ変換する。
struct LibraryLoader(Library);

impl AudioLoader for LibraryLoader {
    fn load(&self, path: &str) -> Result<AudioTrack, String> {
        let decoded = self
            .0
            .decode_file(Path::new(path))
            .map_err(|e| format!("音声を読み込めません: {e}"))?;
        let channels = u16::try_from(decoded.channels).map_err(|_| {
            format!(
                "{} チャンネルの音声には対応していません。",
                decoded.channels
            )
        })?;
        AudioTrack::from_pcm(path, decoded.sample_rate, channels, &decoded.samples)
    }
}

/// 既定の入力デバイス（マイク）。
struct DefaultMicrophone;

impl Microphone for DefaultMicrophone {
    fn open(&self) -> Result<Box<dyn audio::Source>, String> {
        audio::MicSource::open(None)
            .map(|mic| Box::new(mic) as Box<dyn audio::Source>)
            .map_err(|e| e.to_string())
    }
}

/// 環境変数で指定された ASR ライブラリとモデルを読み込む。
fn load_asr() -> Result<(Library, PathBuf), String> {
    let lib = std::env::var_os(LIB_ENV)
        .ok_or_else(|| format!("ASRライブラリが設定されていません（{LIB_ENV}）。"))?;
    let root = std::env::var_os(ROOT_ENV)
        .map(PathBuf::from)
        .ok_or_else(|| format!("ASRモデルの場所が設定されていません（{ROOT_ENV}）。"))?;
    let library = Library::load(Path::new(&lib))
        .map_err(|e| format!("ASRライブラリを読み込めません: {e}"))?;
    let missing = library
        .bundle_check(Some(&root))
        .map_err(|e| format!("ASRモデルを確認できません: {e}"))?;
    if !missing.is_empty() {
        return Err(format!("ASRモデルが足りません: {}", missing.join(", ")));
    }
    Ok((library, root))
}

/// 録音ジャーナルの置き場所。`DESKTOP_ASR_RECORDING_DIR` で変えられる（既定は一時ディレクトリ）。
fn recording_dir() -> Option<PathBuf> {
    std::env::var_os("DESKTOP_ASR_RECORDING_DIR").map(PathBuf::from)
}

/// コアを作り、ASR が使えればライブエンジンを裏で起動して取り付ける。
fn start_core() -> CoreHandle {
    match load_asr() {
        Ok((library, root)) => {
            let document = domain::TranscriptDocument::empty(
                domain::SampleRate::new(RATE_HZ).expect("0 ではない"),
            );
            let core = Core::new(document, Vec::new(), Box::new(domain::RandomIdSource));
            let handle = CoreHandle::spawn(core);
            let config = LiveConfig {
                options: EngineOptions::live(root),
                // 初回の確定を速くするため、無音 1 秒で暖機する（docs/asr-performance-plan.md §12）。
                warmup: Some(vec![0.0; SAMPLE_RATE]),
                ..LiveConfig::default()
            };
            let engine = LiveEngine::spawn(&library, config, handle.asr_sink());
            handle.attach(
                Services {
                    recognizer: Some(Arc::new(engine)),
                    loader: Some(Arc::new(LibraryLoader(library))),
                    microphone: Some(Arc::new(DefaultMicrophone)),
                    recording_dir: recording_dir(),
                },
                EngineAvailability::Preparing,
            );
            handle
        }
        Err(reason) => {
            eprintln!("desktop-asr: {reason}");
            // ASR が無くても編集の骨格は動かせるよう、見本文書で起動する。
            let (document, speakers) = app_core::demo::document();
            let core = Core::new(document, speakers, Box::new(domain::RandomIdSource));
            let handle = CoreHandle::spawn(core);
            // 音声認識が無くても録音（ジャーナルへの保全）はできる。
            let services = Services {
                microphone: Some(Arc::new(DefaultMicrophone)),
                recording_dir: recording_dir(),
                ..Services::default()
            };
            handle.attach(services, EngineAvailability::Unavailable(reason));
            handle
        }
    }
}

/// アプリを起動する。
///
/// # Panics
/// Tauri の起動に失敗した場合。
pub fn run() {
    tauri::Builder::default()
        .manage(CoreState(Arc::new(start_core())))
        .invoke_handler(tauri::generate_handler![
            contract_version,
            execute_command,
            subscribe_events
        ])
        .run(tauri::generate_context!())
        .expect("アプリを起動できません");
}
