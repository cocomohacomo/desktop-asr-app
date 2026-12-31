//! 実ライブラリでの通し試験（取り込み → 認識 → 文書への確定）。既定では実行しない。
//!
//! ```bash
//! ASR_LIB=<libsherpa_embed_asr.so|dll> ASR_ROOT=<モデル配置ルート> ASR_AUDIO=<16 kHz wav> \
//!   cargo test -p app-core --test live_asr -- --ignored
//! ```

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use app_core::{Core, CoreHandle, EngineAvailability, Services};
use asr_adapter::{EngineOptions, Library, LiveConfig, LiveEngine};
use contract::{AsrState, Command, CommandResult, CoreEvent};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

#[test]
#[ignore = "ASR ライブラリとモデルが要る"]
fn recognizes_imported_audio_into_the_document() {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} を指定する"));
    let library = Library::load(Path::new(&env("ASR_LIB"))).expect("ライブラリ");
    let core = Core::new(
        TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    let handle = CoreHandle::spawn(core);
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    let config = LiveConfig {
        options: EngineOptions::live(PathBuf::from(env("ASR_ROOT"))),
        ..LiveConfig::default()
    };
    let engine =
        LiveEngine::spawn(&library, config, handle.asr_sink()).expect("エンジンのスレッド");
    handle.attach(
        Services {
            recognizer: Some(Arc::new(engine)),
            loader: Some(Arc::new(app_core::FileLoader)),
            ..Services::default()
        },
        EngineAvailability::Preparing,
    );
    assert_eq!(
        handle.execute(Command::ImportAudio {
            path: env("ASR_AUDIO")
        }),
        CommandResult::Accepted
    );
    assert_eq!(
        handle.execute(Command::StartRecognition),
        CommandResult::Accepted
    );

    let mut finals = 0;
    let mut texts = Vec::new();
    loop {
        let event = rx
            .recv_timeout(Duration::from_secs(60))
            .expect("イベントが届かない");
        match &event {
            CoreEvent::PartialUpdated { partial } => eprintln!("partial: {}", partial.text),
            CoreEvent::FinalCommitted { .. } => finals += 1,
            CoreEvent::DocumentPatch { patch } => texts.push(format!("{patch:?}")),
            CoreEvent::Notice { code, message, .. } => eprintln!("notice {code}: {message}"),
            CoreEvent::StatusChanged { status }
                if status.asr.state == AsrState::Idle && finals > 0 =>
            {
                break;
            }
            _ => {}
        }
    }
    eprintln!("finals: {finals}");
    assert!(finals > 0);
}

/// チャンネルごとに別の人が同時に話している音声（2 ch 以上）で、確定した発話がすべて、
/// 開始の順に文書へ入る。`ASR_AUDIO_MULTI` に発話が重なる多チャンネルの wav を指定する。
#[test]
#[ignore = "ASR ライブラリとモデルが要る"]
fn simultaneous_channels_all_reach_the_document() {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} を指定する"));
    let library = Library::load(Path::new(&env("ASR_LIB"))).expect("ライブラリ");
    let handle = CoreHandle::spawn(Core::new(
        TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    ));
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    let mut options = EngineOptions::live(PathBuf::from(env("ASR_ROOT")));
    options.extra.push(("input_mode".into(), "separate".into()));
    let config = LiveConfig {
        options,
        ..LiveConfig::default()
    };
    let engine =
        LiveEngine::spawn(&library, config, handle.asr_sink()).expect("エンジンのスレッド");
    handle.attach(
        Services {
            recognizer: Some(Arc::new(engine)),
            loader: Some(Arc::new(app_core::FileLoader)),
            ..Services::default()
        },
        EngineAvailability::Preparing,
    );
    for command in [
        Command::ImportAudio {
            path: env("ASR_AUDIO_MULTI"),
        },
        Command::StartRecognition,
    ] {
        assert_eq!(handle.execute(command), CommandResult::Accepted);
    }

    let mut finals = Vec::new();
    loop {
        match rx
            .recv_timeout(Duration::from_secs(60))
            .expect("イベントが届かない")
        {
            CoreEvent::FinalCommitted { segment_ids, .. } => finals.extend(segment_ids),
            CoreEvent::Notice { code, message, .. } => {
                assert_ne!(code, "asrFinalNoTime", "{message}");
            }
            CoreEvent::StatusChanged { status }
                if status.asr.state == AsrState::Idle && !finals.is_empty() =>
            {
                break;
            }
            _ => {}
        }
    }
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    let document = loop {
        if let CoreEvent::DocumentSnapshot { document } =
            rx.recv_timeout(Duration::from_secs(5)).expect("文書")
        {
            break document;
        }
    };
    let spans: Vec<(u64, u64)> = document
        .segments
        .iter()
        .map(|s| (s.start.0, s.end.0))
        .collect();
    assert_eq!(spans.len(), finals.len());
    assert!(spans.is_sorted_by_key(|(start, _)| *start), "{spans:?}");
    assert!(
        spans.windows(2).any(|w| w[1].0 < w[0].1),
        "発話の重なる音声を指定する: {spans:?}"
    );
}

/// 自動判定に足りない短い範囲も、前に決まった入力の扱いで認識し、次からは自動に戻る。
#[test]
#[ignore = "ASR ライブラリとモデルが要る"]
fn short_range_uses_the_known_input_mode() {
    use app_core::Recognizer as _;
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} を指定する"));
    let library = Library::load(Path::new(&env("ASR_LIB"))).expect("ライブラリ");
    let mut options = EngineOptions::live(PathBuf::from(env("ASR_ROOT")));
    options.extra.push(("input_mode".into(), "auto".into()));
    let config = LiveConfig {
        options,
        ..LiveConfig::default()
    };
    let engine = LiveEngine::spawn(&library, config, |_| {}).expect("エンジンのスレッド");
    let mut reader =
        audio::open_source(&audio::AudioSource::file(env("ASR_AUDIO_MULTI"))).expect("音声");
    let (channels, mut samples) = (reader.channels(), Vec::new());
    assert_eq!(reader.sample_rate(), 16_000);
    reader.read_at(0, 16_000 * 20, &mut samples).expect("音声");
    let run = |seconds: f64, mode: Option<&str>| {
        if let Some(mode) = mode {
            engine.set_next_input_mode(mode);
        }
        engine.new_session().unwrap();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let frames = (seconds * 16_000.0) as usize;
        for piece in samples[..frames * usize::from(channels)].chunks(16_000) {
            engine.feed_channels(piece.to_vec(), channels).unwrap();
        }
        engine.finish().unwrap();
        engine.input_mode_used().unwrap()
    };
    let whole = run(20.0, None);
    assert_ne!(whole, "mix", "チャンネルごとに別の人が話す音声を指定する");
    assert_eq!(run(0.8, None), "mix", "短い範囲は自動では決まらない");
    assert_eq!(run(0.8, Some(&whole)), whole);
    assert_eq!(run(20.0, None), whole);
    assert_eq!(run(0.8, None), "mix", "指定は 1 回だけ");
}

/// 左右が逆につながった入力を混ぜて認識しても、声が打ち消し合って消えない。
#[test]
#[ignore = "ASR ライブラリとモデルが要る"]
fn opposite_phase_channels_keep_the_voice_when_mixed() {
    use app_core::Recognizer as _;
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} を指定する"));
    let library = Library::load(Path::new(&env("ASR_LIB"))).expect("ライブラリ");
    let mut options = EngineOptions::live(PathBuf::from(env("ASR_ROOT")));
    options.extra.push(("input_mode".into(), "mix".into()));
    let config = LiveConfig {
        options,
        ..LiveConfig::default()
    };
    let (tx, rx) = mpsc::channel();
    let engine = LiveEngine::spawn(&library, config, move |delivery| {
        if let asr_adapter::Delivery::Event(event) = delivery
            && event.kind == asr_adapter::EventKind::Final
        {
            let _ = tx.send(());
        }
    })
    .expect("エンジンのスレッド");
    let mut reader = audio::open_source(&audio::AudioSource::file(env("ASR_AUDIO"))).expect("音声");
    assert_eq!((reader.sample_rate(), reader.channels()), (16_000, 1));
    let mut voice = Vec::new();
    reader.read_at(0, 16_000 * 60, &mut voice).expect("音声");
    let stereo: Vec<f32> = voice.iter().flat_map(|&v| [v, -v]).collect();
    engine.new_session().unwrap();
    assert!(engine.keeps_channels());
    for piece in stereo.chunks(16_000) {
        engine.feed_channels(piece.to_vec(), 2).unwrap();
    }
    engine.finish().unwrap();
    assert_eq!(engine.input_mode_used().as_deref(), Some("mix"));
    assert!(rx.try_iter().count() > 0, "声が消えて確定が出ない");
}

/// 音声ファイルを実時間の速さで返す音源（マイクの代わり）。
struct Paced {
    samples: Vec<f32>,
    rate: u32,
    position: usize,
    started: std::time::Instant,
    stopped: bool,
}

impl audio::Source for Paced {
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn channels(&self) -> u16 {
        1
    }
    fn read(&mut self, out: &mut Vec<f32>, wait: Duration) -> audio::SourceRead {
        std::thread::sleep(wait.min(Duration::from_millis(10)));
        let elapsed = self.started.elapsed().as_secs_f64() * f64::from(self.rate);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let due = (elapsed as usize).min(self.samples.len());
        out.extend_from_slice(&self.samples[self.position..due]);
        self.position = due;
        if self.stopped {
            return audio::SourceRead::Ended;
        }
        audio::SourceRead::Ok
    }
    fn stop(&mut self) {
        self.stopped = true;
    }
}

struct FileMic(Vec<f32>, u32);

impl app_core::Microphone for FileMic {
    fn open(&self) -> Result<Box<dyn audio::Source>, String> {
        Ok(Box::new(Paced {
            samples: self.0.clone(),
            rate: self.1,
            position: 0,
            started: std::time::Instant::now(),
            stopped: false,
        }))
    }
}

#[test]
#[ignore = "ASR ライブラリとモデルが要る"]
fn recording_is_recognized_live() {
    let (partials, _) = record_live(|elapsed| elapsed == 0.0);
    assert!(partials > 0);
}

/// 認識経過表示: 切っている間は途中の文字が届かず、確定する本文は変わらない。録音の途中でも切り替わる。
#[test]
#[ignore = "ASR ライブラリとモデルが要る"]
fn live_partials_can_be_switched_while_recording() {
    let (none, off) = record_live(|_| false);
    assert_eq!(none, 0);
    // 半分まで話したところで有効にする。
    let (some, switched) = record_live(|elapsed| elapsed > 0.5);
    assert!(some > 0);
    assert_eq!(off, switched);
}

/// 実時間で録音し、届いた途中の文字の数と確定した本文を返す。`wanted` は録音の進み（0〜1）での
/// 認識経過表示の値（真になったら有効にする）。
fn record_live(wanted: impl Fn(f64) -> bool) -> (usize, String) {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} を指定する"));
    let library = Library::load(Path::new(&env("ASR_LIB"))).expect("ライブラリ");
    let decoded = library
        .decode_file(Path::new(&env("ASR_AUDIO")))
        .expect("音声");
    let core = Core::new(
        TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    let handle = CoreHandle::spawn(core);
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    let config = LiveConfig {
        options: EngineOptions::live(PathBuf::from(env("ASR_ROOT"))),
        ..LiveConfig::default()
    };
    let engine =
        LiveEngine::spawn(&library, config, handle.asr_sink()).expect("エンジンのスレッド");
    let dir = std::env::temp_dir().join(format!(
        "live-rec-{}-{:?}",
        std::process::id(),
        std::time::SystemTime::now()
    ));
    handle.attach(
        Services {
            recognizer: Some(Arc::new(engine)),
            microphone: Some(Arc::new(FileMic(decoded.to_mono(), decoded.sample_rate))),
            recording_dir: Some(dir),
            ..Services::default()
        },
        EngineAvailability::Preparing,
    );
    let mut enabled = false;
    let mut switch = |progress: f64| {
        if !enabled && wanted(progress) {
            enabled = true;
            handle.execute(Command::SetLivePartials { enabled });
        }
    };
    switch(0.0);
    assert_eq!(
        handle.execute(Command::StartRecording),
        CommandResult::Accepted
    );
    let started = std::time::Instant::now();
    let frames = u64::try_from(decoded.to_mono().len()).unwrap();
    let length = Duration::from_millis(frames * 1000 / u64::from(decoded.sample_rate));
    let (mut partials, mut finals, mut stop_sent) = (0, 0, false);
    let mut text = String::new();
    loop {
        switch(started.elapsed().as_secs_f64() / length.as_secs_f64());
        if !stop_sent && started.elapsed() > length + Duration::from_millis(300) {
            assert_eq!(
                handle.execute(Command::StopRecording),
                CommandResult::Accepted
            );
            stop_sent = true;
        }
        let Ok(event) = rx.recv_timeout(Duration::from_millis(100)) else {
            assert!(started.elapsed() < Duration::from_secs(60), "終わらない");
            continue;
        };
        match &event {
            CoreEvent::PartialUpdated { partial } if !partial.text.is_empty() => {
                partials += 1;
                eprintln!(
                    "{:>5} ms partial: {}",
                    started.elapsed().as_millis(),
                    partial.text
                );
            }
            CoreEvent::DocumentPatch { patch } => {
                for segment in patch.segment_blocks.iter().flat_map(|b| &b.insert) {
                    text.push_str(&segment.text);
                }
            }
            CoreEvent::FinalCommitted { .. } => {
                finals += 1;
                eprintln!("{:>5} ms final", started.elapsed().as_millis());
            }
            CoreEvent::Notice { code, message, .. } => eprintln!("notice {code}: {message}"),
            CoreEvent::StatusChanged { status }
                if stop_sent
                    && status.asr.state == AsrState::Idle
                    && status.recording.state == contract::RecordingState::Idle =>
            {
                break;
            }
            _ => {}
        }
    }
    eprintln!("partials: {partials}, finals: {finals}");
    assert!(finals > 0);
    (partials, text)
}

/// 試験用のエンジン生成（製品の `LiveEngines` と同じ組み立て）。
struct RealEngines {
    library: Library,
    root: PathBuf,
    english: Option<PathBuf>,
}

impl app_core::EngineFactory for RealEngines {
    fn english_unavailable(&self) -> Option<String> {
        self.english
            .is_none()
            .then(|| "ASR_EN_MODEL が無い".to_owned())
    }

    fn create(
        &self,
        config: &app_core::EngineConfig,
        sink: Box<dyn FnMut(asr_adapter::Delivery) + Send>,
    ) -> Result<Arc<dyn app_core::Recognizer>, String> {
        let mut options = EngineOptions::live(self.root.clone());
        options.seibunka = Some(config.normalize);
        options.dictionary.clone_from(&config.dictionary);
        options.diarization = config.speakers && self.library.info().diarization_available;
        if config.english {
            options.languages = vec![("en".into(), self.english.clone().unwrap())];
        }
        let config = LiveConfig {
            options,
            ..LiveConfig::default()
        };
        LiveEngine::spawn(&self.library, config, sink)
            .map(|engine| Arc::new(engine) as Arc<dyn app_core::Recognizer>)
            .map_err(|e| e.to_string())
    }
}

/// ASR 設定（ホットワード・辞書・他言語モデル・正文化）が実エンジンに届き、作り直しても認識できる。
/// `ASR_EN_MODEL` には transducer のフォルダを渡す（英語モデルが無ければ日本語モデルで代用できる）。
#[test]
#[ignore = "ASR ライブラリとモデルが要る"]
#[allow(clippy::too_many_lines)] // 設定の各段を順に確かめる通し試験
fn settings_reach_the_real_engine() {
    use contract::{AsrSettingsView, DictionaryTerm, SettingsApply};
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} を指定する"));
    let data = std::env::temp_dir().join(format!("live-settings-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let engines = RealEngines {
        library: Library::load(Path::new(&env("ASR_LIB"))).expect("ライブラリ"),
        root: PathBuf::from(env("ASR_ROOT")),
        english: std::env::var_os("ASR_EN_MODEL").map(PathBuf::from),
    };
    let core = Core::new(
        TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    let handle = CoreHandle::spawn(core);
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    handle.attach(
        Services {
            engines: Some(Arc::new(engines)),
            loader: Some(Arc::new(app_core::FileLoader)),
            data_dir: Some(data.clone()),
            ..Services::default()
        },
        EngineAvailability::Preparing,
    );
    let wait = |pred: &dyn Fn(&AsrSettingsView) -> bool| -> AsrSettingsView {
        loop {
            let event = rx
                .recv_timeout(Duration::from_secs(60))
                .expect("イベントが届かない");
            if let CoreEvent::Notice { code, message, .. } = &event {
                eprintln!("notice {code}: {message}");
            }
            if let CoreEvent::AsrSettingsChanged { settings } = event
                && pred(&settings)
            {
                return settings;
            }
        }
    };
    wait(&|s| s.engine == SettingsApply::Applied && s.storage_problem.is_none());

    // 絵文字はモデルが書けないので使われない語として返る。
    assert_eq!(
        handle.execute(Command::SetHotwords {
            terms: vec!["落石".into(), "🙂".into()]
        }),
        CommandResult::Accepted
    );
    let settings = wait(&|s| s.hotwords_apply == SettingsApply::Applied && s.hotwords.len() == 2);
    eprintln!("rejected: {:?}", settings.rejected_hotwords);
    assert_eq!(settings.rejected_hotwords, vec!["🙂"]);

    assert_eq!(
        handle.execute(Command::SetDictionaryTerms {
            dictionary_id: "common".into(),
            terms: vec![DictionaryTerm {
                term: "クバネティス".into(),
                reading: Some("くばねてぃす".into()),
                aliases: vec!["kube".into()],
                boost: None,
                category: None,
            }],
        }),
        CommandResult::Accepted
    );
    wait(&|s| s.engine == SettingsApply::Applying);
    let settings = wait(&|s| s.engine != SettingsApply::Applying);
    assert_eq!(settings.engine, SettingsApply::Applied);

    let english = std::env::var_os("ASR_EN_MODEL").is_some();
    assert_eq!(
        handle.execute(Command::SetAsrSettings {
            english: Some(english),
            normalize: Some(false),
            speakers: None,
            suggest_terms: None,
        }),
        CommandResult::Accepted
    );
    wait(&|s| s.engine == SettingsApply::Applying);
    // 作り直した後もホットワードは反映し直される。エンジンとどちらが先に済むかは決まらない。
    let settings = wait(&|s| {
        s.engine != SettingsApply::Applying && s.hotwords_apply != SettingsApply::Applying
    });
    assert_eq!(settings.engine, SettingsApply::Applied);
    assert_eq!(settings.hotwords_apply, SettingsApply::Applied);
    assert_eq!(settings.rejected_hotwords, vec!["🙂"]);

    // 作り直したエンジンで認識できる。
    assert_eq!(
        handle.execute(Command::ImportAudio {
            path: env("ASR_AUDIO")
        }),
        CommandResult::Accepted
    );
    assert_eq!(
        handle.execute(Command::SaveAs {
            path: std::env::temp_dir()
                .join(format!("live-settings-{}.vdoc", std::process::id()))
                .display()
                .to_string()
        }),
        CommandResult::Accepted
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    while handle.execute(Command::StartRecognition) != CommandResult::Accepted {
        assert!(std::time::Instant::now() < deadline, "認識を開始できません");
        let _ = rx.recv_timeout(Duration::from_millis(20));
    }
    let mut finals = 0;
    loop {
        match rx.recv_timeout(Duration::from_secs(60)).expect("イベント") {
            CoreEvent::FinalCommitted { .. } => finals += 1,
            CoreEvent::StatusChanged { status }
                if status.asr.state == AsrState::Idle && finals > 0 =>
            {
                break;
            }
            _ => {}
        }
    }
    assert!(finals > 0);
    drop(handle);
    let _ = std::fs::remove_dir_all(data);
}

/// ライブラリの封印でアプリ管理 DB のバックアップを作り、読み戻せる（平文が見えない）。
#[test]
#[ignore = "ASR ライブラリが要る"]
fn app_db_backup_with_library_seal() {
    struct LibrarySealer(Library, PathBuf);
    impl app_core::Sealer for LibrarySealer {
        fn seal(&self, path: &Path, data: &[u8]) -> Result<(), String> {
            self.0
                .seal_file(Some(&self.1), path, data)
                .map_err(|e| e.to_string())
        }
        fn unseal(&self, path: &Path) -> Result<Vec<u8>, String> {
            self.0
                .unseal_file(Some(&self.1), path)
                .map_err(|e| e.to_string())
        }
    }
    let library = Library::load(Path::new(&std::env::var("ASR_LIB").expect("ASR_LIB"))).unwrap();
    assert!(library.info().seal_available, "このビルドは暗号化できない");
    let dir = std::env::temp_dir().join(format!("live-appdb-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("app.db");
    let mut store = store::Store::open(&db).unwrap();
    store
        .set_terms(
            "common",
            &[store::Term {
                term: "占星学ひみつ".into(),
                reading: None,
                aliases: Vec::new(),
                boost: None,
                category: None,
            }],
        )
        .unwrap();
    let sealer = Arc::new(LibrarySealer(library.clone(), dir.join("user")));
    let backups = app_core::DbBackups::open(&dir.join("b"), sealer).unwrap();
    let info = backups.create(&db).unwrap();
    let written = std::fs::read(dir.join("b").join(format!("{}.sealed", info.id))).unwrap();
    let needle = "占星学ひみつ".as_bytes();
    assert!(
        !written.windows(needle.len()).any(|w| w == needle),
        "暗号化されている"
    );
    let summary = backups.extract(&info.id, &dir.join("out.db")).unwrap();
    assert_eq!(summary.dictionaries, vec![("共通辞書".to_owned(), 1)]);
    // 別の利用者フォルダ（別の鍵）では開けない。
    let other = app_core::DbBackups::open(
        &dir.join("b"),
        Arc::new(LibrarySealer(library, dir.join("other-user"))),
    )
    .unwrap();
    assert!(other.extract(&info.id, &dir.join("out2.db")).is_err());
    drop(store);
    std::fs::remove_dir_all(dir).unwrap();
}

/// 実ライブラリでのバッチ文字起こし: Job 専用のエンジンで認識し、.vdoc を公開する。
#[test]
#[ignore = "ASR ライブラリとモデルが要る"]
fn batch_transcribes_with_the_real_engine() {
    use contract::BatchJobState;
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} を指定する"));
    let root = std::env::temp_dir().join(format!("live-batch-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let engines = RealEngines {
        library: Library::load(Path::new(&env("ASR_LIB"))).expect("ライブラリ"),
        root: PathBuf::from(env("ASR_ROOT")),
        english: None,
    };
    let core = Core::new(
        TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    let handle = CoreHandle::spawn(core);
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    handle.attach(
        Services {
            engines: Some(Arc::new(engines)),
            data_dir: Some(root.join("data")),
            ..Services::default()
        },
        EngineAvailability::Preparing,
    );
    let audio = env("ASR_AUDIO");
    let result = handle.execute(Command::EnqueueBatch {
        // 2 本目は 1 本目のエンジンを使い回す（作り直し・ウォームアップ無し）
        paths: vec![audio.clone(), audio.clone()],
        output_dir: out.to_string_lossy().into_owned(),
    });
    assert_eq!(result, CommandResult::Accepted);
    let started = std::time::Instant::now();
    let outputs = loop {
        let event = rx
            .recv_timeout(Duration::from_secs(600))
            .expect("バッチが終わりません");
        if let CoreEvent::BatchChanged { batch } = event {
            for job in &batch.jobs {
                if matches!(job.state, BatchJobState::Failed | BatchJobState::NeedsInput) {
                    panic!("失敗: {:?}", job.error);
                }
            }
            if batch.jobs.len() == 2
                && batch
                    .jobs
                    .iter()
                    .all(|j| j.state == BatchJobState::Completed)
            {
                break batch
                    .jobs
                    .iter()
                    .map(|j| PathBuf::from(j.output_path.clone().unwrap()))
                    .collect::<Vec<_>>();
            }
        }
    };
    eprintln!("batch x2: {:.2}s", started.elapsed().as_secs_f64());
    let output = outputs[0].clone();
    let second = vdoc::open(&outputs[1]).expect("2 本目を開ける");
    let opened = vdoc::open(&output).expect("成果物を開ける");
    let text: String = opened
        .document
        .segments()
        .iter()
        .map(|s| s.text().to_owned())
        .collect();
    eprintln!("batch text: {text}");
    assert_ne!(text, "", "認識した本文がある");
    assert!(opened.audio.is_some());
    let text2: String = second
        .document
        .segments()
        .iter()
        .map(|s| s.text().to_owned())
        .collect();
    assert_eq!(text2, text, "使い回したエンジンでも同じ結果");
    drop(handle);
    let _ = std::fs::remove_dir_all(root);
}

/// 2 チャンネルの音声（左がマイク、右が PC の音）を実時間の速さで返す Web会議の入力。
struct MeetingFile {
    samples: Vec<f32>,
    position: usize,
    started: std::time::Instant,
    stopped: bool,
}

impl audio::Source for MeetingFile {
    fn sample_rate(&self) -> u32 {
        16_000
    }
    fn channels(&self) -> u16 {
        2
    }
    fn read(&mut self, out: &mut Vec<f32>, wait: Duration) -> audio::SourceRead {
        std::thread::sleep(wait.min(Duration::from_millis(10)));
        let due = usize::try_from(self.started.elapsed().as_millis()).unwrap() * 16 * 2;
        let due = due.min(self.samples.len());
        out.extend_from_slice(&self.samples[self.position..due]);
        self.position = due;
        if self.stopped {
            return audio::SourceRead::Ended;
        }
        audio::SourceRead::Ok
    }
    fn stop(&mut self) {
        self.stopped = true;
    }
}

struct MeetingMic(Vec<f32>);

impl app_core::Microphone for MeetingMic {
    fn open(&self) -> Result<Box<dyn audio::Source>, String> {
        Ok(Box::new(MeetingFile {
            samples: self.0.clone(),
            position: 0,
            started: std::time::Instant::now(),
            stopped: false,
        }))
    }
    fn open_device(&self, _: Option<&str>) -> Result<Box<dyn audio::Source>, String> {
        self.open()
    }
    fn meeting(&self) -> bool {
        true
    }
}

/// Web会議の録音で、マイクに入った相手の声が二重に文字にならず、マイクの話者とそれ以外が分かれる。
/// 録った後に範囲を認識し直しても同じ。`ASR_AUDIO_MEETING` に、相手の声がスピーカーからマイクへ
/// 回り込んだ 2 チャンネル・16 kHz の wav を指定する。
#[test]
#[ignore = "ASR ライブラリとモデルが要る"]
#[allow(clippy::too_many_lines)] // 1 本の通し試験
fn meeting_recording_writes_each_voice_once() {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} を指定する"));
    let library = Library::load(Path::new(&env("ASR_LIB"))).expect("ライブラリ");
    let mut reader =
        audio::open_source(&audio::AudioSource::file(env("ASR_AUDIO_MEETING"))).expect("音声");
    assert_eq!((reader.sample_rate(), reader.channels()), (16_000, 2));
    let mut samples = Vec::new();
    let frames = usize::try_from(reader.frames()).unwrap();
    reader.read_at(0, frames, &mut samples).expect("音声");
    let handle = CoreHandle::spawn(Core::new(
        TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    ));
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    let mut options = EngineOptions::live(PathBuf::from(env("ASR_ROOT")));
    options.extra.push(("input_mode".into(), "auto".into()));
    let config = LiveConfig {
        options,
        ..LiveConfig::default()
    };
    let engine =
        LiveEngine::spawn(&library, config, handle.asr_sink()).expect("エンジンのスレッド");
    let dir = std::env::temp_dir().join(format!("live-meeting-{}", std::process::id()));
    handle.attach(
        Services {
            recognizer: Some(Arc::new(engine)),
            loader: Some(Arc::new(app_core::FileLoader)),
            microphone: Some(Arc::new(MeetingMic(samples))),
            recording_dir: Some(dir.clone()),
            ..Services::default()
        },
        EngineAvailability::Preparing,
    );
    let status = |done: &dyn Fn(&contract::StatusView) -> bool| loop {
        match rx.recv_timeout(Duration::from_secs(90)).expect("知らせ") {
            CoreEvent::StatusChanged { status } if done(&status) => break,
            _ => {}
        }
    };
    status(&|s| s.asr.state == AsrState::Idle);
    assert_eq!(
        handle.execute(Command::StartRecording),
        CommandResult::Accepted
    );
    std::thread::sleep(Duration::from_millis(frames as u64 / 16 + 500));
    assert_eq!(
        handle.execute(Command::StopRecording),
        CommandResult::Accepted
    );
    status(&|s| {
        s.asr.state == AsrState::Idle && s.recording.state == contract::RecordingState::Idle
    });
    // （話者の名前, 本文）
    let written = || -> Vec<(String, String)> {
        let (tx, rx) = mpsc::channel();
        handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
        let document = loop {
            if let CoreEvent::DocumentSnapshot { document } =
                rx.recv_timeout(Duration::from_secs(5)).expect("文書")
            {
                break document;
            }
        };
        let name = |s: &contract::SegmentView| {
            let id = s.speaker_spans.first()?.speaker_id.clone();
            let speaker = document
                .speakers
                .iter()
                .find(|v| Some(&v.id) == id.as_ref())?;
            Some(speaker.name.clone())
        };
        document
            .segments
            .iter()
            .map(|s| (name(s).unwrap_or_default(), s.text.clone()))
            .collect()
    };
    let check = |lines: &[(String, String)]| {
        let pairs = |text: &str| -> std::collections::HashSet<(char, char)> {
            text.chars().zip(text.chars().skip(1)).collect()
        };
        let (own, others): (Vec<_>, Vec<_>) = lines.iter().partition(|(name, _)| name == "マイク");
        assert!(!own.is_empty() && !others.is_empty(), "{lines:#?}");
        for (_, a) in &own {
            for (_, b) in &others {
                let (a_pairs, b_pairs) = (pairs(a), pairs(b));
                let shared = a_pairs.intersection(&b_pairs).count();
                assert!(
                    shared * 2 < a_pairs.len().min(b_pairs.len()).max(4),
                    "二重: {a} / {b}"
                );
            }
        }
    };
    let recorded = written();
    eprintln!("{recorded:#?}");
    check(&recorded);

    // 録った音声の後ろ半分を認識し直す（録音の認識の後始末が終わるまでは断られる）。
    let range = Command::ReRecognizeRange {
        from: contract::SamplePos(frames as u64 / 2),
        to: contract::SamplePos(frames as u64),
    };
    let accepted = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        handle.execute(range.clone()) == CommandResult::Accepted
    });
    assert!(accepted);
    loop {
        match rx.recv_timeout(Duration::from_secs(90)).expect("知らせ") {
            CoreEvent::Notice { code, .. } if code == "reRecognitionDone" => break,
            _ => {}
        }
    }
    let again = written();
    eprintln!("{again:#?}");
    let count =
        |lines: &[(String, String)]| lines.iter().map(|(_, t)| t.chars().count()).sum::<usize>();
    assert!(count(&again) * 10 < count(&recorded) * 12, "二重に書かれた");
    let _ = std::fs::remove_dir_all(dir);
}
