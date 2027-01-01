//! ASR 設定と辞書（P7, 基本仕様 16.20.3・16.20.4・16.37.1・16.37.5）。

use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app_core::{
    Core, CoreHandle, EngineAvailability, EngineConfig, EngineFactory, FileLoader, Recognizer,
    Services,
};
use asr_adapter::{AsrError, Delivery, EngineInfo};
#[cfg(unix)]
use asr_adapter::{AsrEvent, EventKind};
use contract::{
    AsrSettingsView, Command, CommandResult, CoreEvent, CsvSource, DictionaryTerm, RecognitionMode,
    RejectCode, SettingsApply, TermTransferMode,
};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

const RATE: u32 = 16_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("app-core-settings-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn empty_core() -> Core {
    Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    )
}

fn reject_code(result: &CommandResult) -> Option<RejectCode> {
    match result {
        CommandResult::Rejected { code, .. } => Some(*code),
        CommandResult::Accepted => None,
    }
}

fn settings_in(events: &[CoreEvent]) -> Option<AsrSettingsView> {
    events.iter().rev().find_map(|e| match e {
        CoreEvent::AsrSettingsChanged { settings } => Some(settings.clone()),
        _ => None,
    })
}

fn term(text: &str) -> DictionaryTerm {
    DictionaryTerm {
        term: text.into(),
        reading: None,
        aliases: Vec::new(),
        boost: None,
        category: None,
    }
}

#[test]
fn 既定値と入力の規則() {
    let mut core = empty_core();
    let settings = settings_in(&core.snapshot_events()).unwrap();
    assert!(!settings.english);
    assert!(settings.normalize);
    assert!(settings.storage_problem.is_some(), "保存先が無い");
    // 英語モデルが無ければ有効にできない。
    let (result, _) = core.execute(&Command::SetAsrSettings {
        english: Some(true),
        normalize: None,
        speakers: None,
        suggest_terms: None,
    });
    assert_eq!(reject_code(&result), Some(RejectCode::FeatureUnavailable));

    let (result, _) = core.execute(&Command::SetAsrSettings {
        english: None,
        normalize: Some(false),
        speakers: None,
        suggest_terms: None,
    });
    assert_eq!(result, CommandResult::Accepted);
    assert!(
        !settings_in(&core.take_settings_changes())
            .unwrap()
            .normalize
    );

    for bad in [
        vec!["a:4".to_owned()],
        vec![String::new()],
        vec!["落石".to_owned(), "落石".to_owned()],
        vec![" 前".to_owned()],
    ] {
        let (result, _) = core.execute(&Command::SetHotwords { terms: bad });
        assert_eq!(reject_code(&result), Some(RejectCode::InvalidSetting));
    }
    let (result, _) = core.execute(&Command::SetHotwords {
        terms: vec!["落石".into()],
    });
    assert_eq!(result, CommandResult::Accepted);
    assert_eq!(
        settings_in(&core.take_settings_changes()).unwrap().hotwords,
        vec!["落石"]
    );

    // 辞書: 作る・語を置き換える・読む・消す。
    let (result, _) = core.execute(&Command::CreateDictionary {
        name: "医療".into(),
    });
    assert_eq!(result, CommandResult::Accepted);
    let events = core.take_settings_changes();
    let Some(CoreEvent::DictionariesChanged { dictionaries }) = events.last() else {
        panic!("{events:?}")
    };
    assert_eq!(dictionaries.len(), 2);
    assert!(dictionaries[0].common);
    let id = dictionaries[1].id.clone();
    let (result, _) = core.execute(&Command::SetDictionaryTerms {
        dictionary_id: id.clone(),
        terms: vec![term("占星学"), term("占星学")],
    });
    assert_eq!(reject_code(&result), Some(RejectCode::InvalidSetting));
    let (result, events) = core.execute(&Command::SetDictionaryTerms {
        dictionary_id: id.clone(),
        terms: vec![term("占星学")],
    });
    assert_eq!(result, CommandResult::Accepted);
    assert!(events.iter().any(|event| matches!(
        event,
        CoreEvent::DictionaryTerms { dictionary_id, terms, .. }
            if dictionary_id == &id && terms == &vec![term("占星学")]
    )));
    let (_, events) = core.execute(&Command::RequestDictionaryTerms {
        dictionary_id: id.clone(),
    });
    assert_eq!(
        events,
        vec![CoreEvent::DictionaryTerms {
            dictionary_id: id.clone(),
            terms: vec![term("占星学")],
            categories: Vec::new(),
        }]
    );
    let (result, _) = core.execute(&Command::DeleteDictionary {
        dictionary_id: "common".into(),
    });
    assert_eq!(reject_code(&result), Some(RejectCode::InvalidSetting));
    let (result, _) = core.execute(&Command::DeleteDictionary {
        dictionary_id: id.clone(),
    });
    assert_eq!(result, CommandResult::Accepted);
    let (result, _) = core.execute(&Command::RequestDictionaryTerms { dictionary_id: id });
    assert_eq!(reject_code(&result), Some(RejectCode::UnknownItem));
}

/// 偽の認識器: ホットワードを記録し、`finish` は合図があるまで待つ（実行中の Job を作る）。
struct FakeRecognizer {
    hotwords: Arc<Mutex<Vec<Vec<String>>>>,
    partials: Arc<Mutex<Vec<bool>>>,
    hold: Arc<Mutex<Option<Receiver<()>>>>,
}

impl Recognizer for FakeRecognizer {
    fn new_session(&self) -> Result<(), String> {
        Ok(())
    }
    fn feed(&self, _: Vec<f32>) -> Result<(), String> {
        Ok(())
    }
    fn finish(&self) -> Result<(), String> {
        if let Some(hold) = self.hold.lock().unwrap().as_ref() {
            let _ = hold.recv_timeout(Duration::from_secs(10));
        }
        Ok(())
    }
    fn cancel(&self) -> Result<(), String> {
        Ok(())
    }
    fn set_partials(&self, enabled: bool) {
        self.partials.lock().unwrap().push(enabled);
    }
    fn set_hotwords(&self, terms: &[String]) -> Result<Vec<String>, String> {
        self.hotwords.lock().unwrap().push(terms.to_vec());
        // 「X」はモデルが書けない文字とする。
        Ok(terms.iter().filter(|t| t.contains('X')).cloned().collect())
    }
}

/// 偽のエンジン生成: 作った設定を記録する。英語ありのエンジンは準備に失敗させられる。
#[derive(Default)]
struct FakeFactory {
    created: Mutex<Vec<EngineConfig>>,
    fail_english: bool,
    warnings: Vec<String>,
    hotwords: Arc<Mutex<Vec<Vec<String>>>>,
    partials: Arc<Mutex<Vec<bool>>>,
    hold: Arc<Mutex<Option<Receiver<()>>>>,
    /// 空きメモリ（MB）。
    memory: Mutex<Option<u64>>,
}

type Sink = Box<dyn FnMut(Delivery) + Send>;

impl EngineFactory for FakeFactory {
    fn english_unavailable(&self) -> Option<String> {
        None
    }

    fn available_memory_mb(&self) -> Option<u64> {
        *self.memory.lock().unwrap()
    }

    fn features(&self) -> Vec<contract::FeatureEntry> {
        vec![contract::FeatureEntry {
            key: contract::FeatureKey::ArrayMode,
            state: contract::FeatureState::Unavailable {
                reason: "未対応".into(),
            },
        }]
    }

    fn create(&self, config: &EngineConfig, mut sink: Sink) -> Result<Arc<dyn Recognizer>, String> {
        self.created.lock().unwrap().push(config.clone());
        if self.fail_english && config.english {
            sink(Delivery::Failed(AsrError::Load(
                "英語モデルが壊れています".into(),
            )));
        } else {
            sink(Delivery::Ready(EngineInfo {
                create_time: Duration::ZERO,
                init_warnings: self.warnings.clone(),
                effective_options: serde_json::Value::Null,
            }));
        }
        Ok(Arc::new(FakeRecognizer {
            hotwords: Arc::clone(&self.hotwords),
            partials: Arc::clone(&self.partials),
            hold: Arc::clone(&self.hold),
        }))
    }
}

fn wait_for(rx: &Receiver<CoreEvent>, pred: impl Fn(&CoreEvent) -> bool) -> CoreEvent {
    loop {
        let event = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("イベントが届きません");
        if pred(&event) {
            return event;
        }
    }
}

fn wait_settings(
    rx: &Receiver<CoreEvent>,
    pred: impl Fn(&AsrSettingsView) -> bool,
) -> AsrSettingsView {
    let CoreEvent::AsrSettingsChanged { settings } = wait_for(
        rx,
        |e| matches!(e, CoreEvent::AsrSettingsChanged { settings } if pred(settings)),
    ) else {
        unreachable!()
    };
    settings
}

fn start(factory: &Arc<FakeFactory>, data: &std::path::Path) -> (CoreHandle, Receiver<CoreEvent>) {
    start_with(Arc::clone(factory) as Arc<dyn EngineFactory>, data)
}

fn start_with(
    engines: Arc<dyn EngineFactory>,
    data: &std::path::Path,
) -> (CoreHandle, Receiver<CoreEvent>) {
    let handle = CoreHandle::spawn(empty_core());
    let (tx, rx): (Sender<CoreEvent>, _) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    handle.attach(
        Services {
            engines: Some(engines),
            loader: Some(Arc::new(FileLoader)),
            data_dir: Some(data.to_path_buf()),
            ..Services::default()
        },
        EngineAvailability::Preparing,
    );
    (handle, rx)
}

fn created(factory: &FakeFactory) -> Vec<EngineConfig> {
    factory.created.lock().unwrap().clone()
}

/// 認識経過表示: 既定は無効。変えるとエンジンを作り直さずに伝え、次のエンジン・次の起動にも引き継ぐ。
#[test]
fn 認識経過表示は既定で無効で_エンジンを作り直さずに切り替わる() {
    let dir = dir("live-partials");
    let factory = Arc::new(FakeFactory::default());
    let (handle, rx) = start(&factory, &dir.join("data"));
    let settings = wait_settings(&rx, |s| {
        s.engine == SettingsApply::Applied && s.storage_problem.is_none()
    });
    assert!(!settings.live_partials);
    assert_eq!(factory.partials.lock().unwrap().last(), Some(&false));
    let engines = created(&factory).len();
    assert_eq!(
        handle.execute(Command::SetLivePartials { enabled: true }),
        CommandResult::Accepted
    );
    wait_settings(&rx, |s| s.live_partials);
    assert_eq!(factory.partials.lock().unwrap().last(), Some(&true));
    assert_eq!(created(&factory).len(), engines);
    // 作り直したエンジンにも伝える。
    let told = factory.partials.lock().unwrap().len();
    handle.execute(Command::SetRecognitionOptions {
        mode: Some(RecognitionMode::Separate),
        primary_language: None,
    });
    wait_settings(&rx, |s| {
        s.recognition_mode == RecognitionMode::Separate && s.engine == SettingsApply::Applied
    });
    assert_eq!(factory.partials.lock().unwrap()[told..], [true]);
    // 設定のファイルでも持ち運べる。
    let file = dir.join("settings.json");
    let path = file.to_string_lossy().into_owned();
    handle.execute(Command::ExportSettings {
        path: path.clone(),
        display: None,
    });
    handle.execute(Command::SetLivePartials { enabled: false });
    wait_settings(&rx, |s| !s.live_partials);
    assert_eq!(
        handle.execute(Command::ImportSettings { path }),
        CommandResult::Accepted
    );
    wait_settings(&rx, |s| s.live_partials);
    drop(handle);
    let (_handle, rx) = start(&Arc::new(FakeFactory::default()), &dir.join("data"));
    wait_settings(&rx, |s| s.live_partials && s.storage_problem.is_none());
}

#[test]
fn 認識モードと主言語はエンジンの設定として作り直す() {
    let dir = dir("mode");
    let factory = Arc::new(FakeFactory::default());
    let (handle, rx) = start(&factory, &dir.join("data"));
    wait_settings(&rx, |s| {
        s.engine == SettingsApply::Applied && s.storage_problem.is_none()
    });
    // 認識モード・主言語（UX-07）: エンジンの設定として作り直す。使えない主言語は拒否する。
    let before = created(&factory).len();
    assert_eq!(created(&factory)[0].mode, RecognitionMode::Auto);
    assert_eq!(
        handle.execute(Command::SetRecognitionOptions {
            mode: Some(RecognitionMode::Separate),
            primary_language: None,
        }),
        CommandResult::Accepted
    );
    wait_settings(&rx, |s| {
        s.recognition_mode == RecognitionMode::Separate
            && s.recognition_mode_note.is_some()
            && s.engine == SettingsApply::Applied
    });
    let configs = created(&factory);
    assert_eq!(configs.len(), before + 1);
    assert_eq!(configs.last().unwrap().mode, RecognitionMode::Separate);
    assert_eq!(configs.last().unwrap().language, "ja");
    assert!(matches!(
        handle.execute(Command::SetRecognitionOptions {
            mode: None,
            primary_language: Some("en".into()),
        }),
        CommandResult::Rejected {
            code: RejectCode::FeatureUnavailable,
            ..
        }
    ));
    assert_eq!(
        handle.execute(Command::SetRecognitionOptions {
            mode: Some(RecognitionMode::Auto),
            primary_language: Some("ja".into()),
        }),
        CommandResult::Accepted
    );
    wait_settings(&rx, |s| {
        s.recognition_mode == RecognitionMode::Auto && s.engine == SettingsApply::Applied
    });
}

#[test]
fn 設定どおりにエンジンを作り_変わると作り直し_保存する() {
    let dir = dir("engine");
    let data = dir.join("data");
    let factory = Arc::new(FakeFactory::default());
    let (handle, rx) = start(&factory, &data);
    wait_settings(&rx, |s| {
        s.engine == SettingsApply::Applied && s.storage_problem.is_none()
    });
    assert_eq!(
        created(&factory),
        vec![EngineConfig::new(false, true, true)]
    );

    // ホットワードは作り直さずにそのまま反映し、使われない語を知らせる。
    assert_eq!(
        handle.execute(Command::SetHotwords {
            terms: vec!["落石".into(), "Xの語".into()]
        }),
        CommandResult::Accepted
    );
    let settings = wait_settings(&rx, |s| {
        s.hotwords_apply == SettingsApply::Applied && !s.rejected_hotwords.is_empty()
    });
    assert_eq!(settings.rejected_hotwords, vec!["Xの語"]);
    assert_eq!(created(&factory).len(), 1);

    // 共通辞書の語が変わると、辞書つきで作り直す（ホットワードも反映し直す）。
    assert_eq!(
        handle.execute(Command::SetDictionaryTerms {
            dictionary_id: "common".into(),
            terms: vec![term("占星学")],
        }),
        CommandResult::Accepted
    );
    wait_for(&rx, |e| matches!(e, CoreEvent::DictionariesChanged { .. }));
    wait_settings(&rx, |s| s.engine == SettingsApply::Applied);
    let configs = created(&factory);
    assert_eq!(configs.len(), 2);
    let path = configs[1].dictionary.clone().expect("辞書つき");
    let written: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(written, serde_json::json!([{"term": "占星学"}]));
    assert!(path.starts_with(data.join("asr")));

    // 英語認識・正文化。
    assert_eq!(
        handle.execute(Command::SetAsrSettings {
            english: Some(true),
            normalize: Some(false),
            speakers: None,
            suggest_terms: None,
        }),
        CommandResult::Accepted
    );
    wait_settings(&rx, |s| s.english && s.engine == SettingsApply::Applying);
    wait_settings(&rx, |s| {
        s.english
            && s.engine == SettingsApply::Applied
            && s.hotwords_apply == SettingsApply::Applied
    });
    let last = created(&factory).last().cloned().unwrap();
    assert!(last.english && !last.normalize && last.speakers);

    // 話者識別を切る。
    assert_eq!(
        handle.execute(Command::SetAsrSettings {
            english: None,
            normalize: None,
            speakers: Some(false),
            suggest_terms: None,
        }),
        CommandResult::Accepted
    );
    wait_settings(&rx, |s| {
        !s.speakers && !s.effective_speakers && s.engine == SettingsApply::Applied
    });
    assert!(!created(&factory).last().unwrap().speakers);
    let hotwords = factory.hotwords.lock().unwrap().clone();
    assert!(hotwords.len() >= 3, "作り直すたびに反映: {hotwords:?}");
    assert_eq!(
        handle.execute(Command::SetBackupInterval { minutes: 20 }),
        CommandResult::Accepted
    );
    drop(handle);

    // 開き直すと設定が残っている（DB は data/app.db）。
    let factory = Arc::new(FakeFactory::default());
    let (_handle, rx) = start(&factory, &data);
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::BackupsChanged { backups } if backups.interval_minutes == 20),
    );
    let settings = wait_settings(&rx, |s| s.engine == SettingsApply::Applied && s.english);
    assert!(!settings.normalize && !settings.speakers);
    assert!(!created(&factory)[0].speakers);
    assert_eq!(settings.hotwords, vec!["落石", "Xの語"]);
    assert_eq!(created(&factory)[0].dictionary, Some(path));
}

#[test]
fn 新しい設定のエンジンが失敗したら前の設定に戻す() {
    let dir = dir("fallback");
    let factory = Arc::new(FakeFactory {
        fail_english: true,
        ..FakeFactory::default()
    });
    let (handle, rx) = start(&factory, &dir.join("data"));
    wait_settings(&rx, |s| {
        s.engine == SettingsApply::Applied && s.storage_problem.is_none()
    });
    assert_eq!(
        handle.execute(Command::SetAsrSettings {
            english: Some(true),
            normalize: None,
            speakers: None,
            suggest_terms: None,
        }),
        CommandResult::Accepted
    );
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "engineConfigFailed"),
    );
    let settings = wait_settings(&rx, |s| matches!(s.engine, SettingsApply::Failed { .. }));
    assert!(settings.english);
    // 英語なしの設定で作り直し、認識は使える。
    let configs = created(&factory);
    assert_eq!(configs.len(), 3, "{configs:?}");
    assert!(configs[1].english);
    assert!(!configs[2].english);
    // 失敗した設定は、設定が変わるまで試さない。
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(
        handle.execute(Command::GetDocumentSnapshot),
        CommandResult::Accepted
    );
    assert_eq!(created(&factory).len(), 3);
    // 英語を戻すと求める設定と動いている設定が一致する。
    assert_eq!(
        handle.execute(Command::SetAsrSettings {
            english: Some(false),
            normalize: None,
            speakers: None,
            suggest_terms: None,
        }),
        CommandResult::Accepted
    );
    wait_settings(&rx, |s| !s.english && s.engine == SettingsApply::Applied);
}

/// 16 kHz mono 16 bit の無音の WAV。
#[cfg(unix)]
fn write_wav(path: &std::path::Path, frames: u32) {
    let data_len = frames * 2;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&RATE.to_le_bytes());
    bytes.extend_from_slice(&(RATE * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    bytes.resize(bytes.len() + data_len as usize, 0);
    std::fs::write(path, bytes).unwrap();
}

#[cfg(unix)]
// Windows でディレクトリ同期が未確認の場合は耐久開始バリアが fail-closed になる。
#[test]
fn 認識中の変更は終わってから反映する() {
    let dir = dir("idle");
    let wav = dir.join("a.wav");
    write_wav(&wav, RATE);
    let (release, hold) = mpsc::channel();
    let factory = Arc::new(FakeFactory::default());
    *factory.hold.lock().unwrap() = Some(hold);
    let (handle, rx) = start(&factory, &dir.join("data"));
    wait_settings(&rx, |s| {
        s.engine == SettingsApply::Applied && s.storage_problem.is_none()
    });
    assert_eq!(
        handle.execute(Command::ImportAudio {
            path: wav.to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    assert_eq!(
        handle.execute(Command::SaveAs {
            path: dir.join("recognition.vdoc").to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while handle.execute(Command::StartRecognition) != CommandResult::Accepted {
        assert!(std::time::Instant::now() < deadline, "認識を開始できません");
        let _ = rx.recv_timeout(Duration::from_millis(20));
    }
    assert_eq!(
        handle.execute(Command::SetAsrSettings {
            english: None,
            normalize: Some(false),
            speakers: None,
            suggest_terms: None,
        }),
        CommandResult::Accepted
    );
    wait_settings(&rx, |s| s.engine == SettingsApply::WaitingForIdle);
    assert_eq!(created(&factory).len(), 1, "実行中の条件は変えない");
    release.send(()).unwrap();
    wait_settings(&rx, |s| !s.normalize && s.engine == SettingsApply::Applied);
    let configs = created(&factory);
    assert_eq!(configs.len(), 2);
    assert!(!configs[1].normalize);
}

#[cfg(unix)]
#[test]
fn 認識中に足した語は空の辞書からでもすぐ効く() {
    let dir = dir("live-term");
    let wav = dir.join("a.wav");
    write_wav(&wav, RATE);
    let (release, hold) = mpsc::channel();
    let factory = Arc::new(FakeFactory::default());
    *factory.hold.lock().unwrap() = Some(hold);
    let (handle, rx) = start(&factory, &dir.join("data"));
    wait_settings(&rx, |s| {
        s.engine == SettingsApply::Applied && s.storage_problem.is_none()
    });
    for command in [
        Command::ImportAudio {
            path: wav.to_str().unwrap().into(),
        },
        Command::SaveAs {
            path: dir.join("live-term.vdoc").to_str().unwrap().into(),
        },
    ] {
        assert_eq!(handle.execute(command), CommandResult::Accepted);
    }
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while handle.execute(Command::StartRecognition) != CommandResult::Accepted {
        assert!(std::time::Instant::now() < deadline, "認識を開始できません");
        let _ = rx.recv_timeout(Duration::from_millis(20));
    }
    assert_eq!(
        handle.execute(Command::AddDictionaryTerm {
            dictionary_id: "common".into(),
            term: "落石".into(),
            alias: None,
        }),
        CommandResult::Accepted
    );
    wait_settings(&rx, |s| s.engine == SettingsApply::WaitingForIdle);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while factory.hotwords.lock().unwrap().last() != Some(&vec!["落石".to_owned()]) {
        assert!(
            std::time::Instant::now() < deadline,
            "今のエンジンに語が届きません"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(created(&factory).len(), 1, "エンジンは作り直していない");
    release.send(()).unwrap();
    wait_settings(&rx, |s| s.engine == SettingsApply::Applied);
    assert!(created(&factory)[1].dictionary.is_some());
}

/// 作ったエンジンの報告の送り先を、試験から使えるように残す生成。
#[cfg(unix)]
#[derive(Default)]
struct TappedFactory {
    sinks: Mutex<Vec<Sink>>,
    hold: Arc<Mutex<Option<Receiver<()>>>>,
}

#[cfg(unix)]
impl TappedFactory {
    fn report(&self, engine: usize, delivery: Delivery) {
        (self.sinks.lock().unwrap()[engine])(delivery);
    }

    fn say(&self, engine: usize, text: &str) {
        self.report(
            engine,
            Delivery::Event(AsrEvent {
                t0: 0.0,
                t1: 0.5,
                speech_t0: 0.0,
                speech_t1: 0.5,
                ..AsrEvent::new(EventKind::Final, text)
            }),
        );
    }
}

#[cfg(unix)]
impl EngineFactory for TappedFactory {
    fn english_unavailable(&self) -> Option<String> {
        None
    }
    fn create(&self, _: &EngineConfig, mut sink: Sink) -> Result<Arc<dyn Recognizer>, String> {
        sink(Delivery::Ready(EngineInfo {
            create_time: Duration::ZERO,
            init_warnings: Vec::new(),
            effective_options: serde_json::Value::Null,
        }));
        self.sinks.lock().unwrap().push(sink);
        Ok(Arc::new(FakeRecognizer {
            hotwords: Arc::default(),
            partials: Arc::default(),
            hold: Arc::clone(&self.hold),
        }))
    }
}

/// 作り直す前のエンジンが遅れて出した文字・失敗は、今の認識に混ざらない。
#[cfg(unix)]
#[test]
fn 前のエンジンの遅れた報告は今の認識に入らない() {
    let dir = dir("late-engine");
    let wav = dir.join("a.wav");
    write_wav(&wav, RATE);
    let (release, hold) = mpsc::channel();
    let factory = Arc::new(TappedFactory::default());
    *factory.hold.lock().unwrap() = Some(hold);
    let engines = Arc::clone(&factory) as Arc<dyn EngineFactory>;
    let (handle, rx) = start_with(engines, &dir.join("data"));
    wait_settings(&rx, |s| {
        s.engine == SettingsApply::Applied && s.storage_problem.is_none()
    });
    let run = |command| assert_eq!(handle.execute(command), CommandResult::Accepted);
    run(Command::SetAsrSettings {
        english: None,
        normalize: Some(false),
        speakers: None,
        suggest_terms: None,
    });
    wait_settings(&rx, |s| !s.normalize && s.engine == SettingsApply::Applied);
    assert_eq!(factory.sinks.lock().unwrap().len(), 2);
    run(Command::ImportAudio {
        path: wav.to_str().unwrap().into(),
    });
    run(Command::SaveAs {
        path: dir.join("late.vdoc").to_str().unwrap().into(),
    });
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while handle.execute(Command::StartRecognition) != CommandResult::Accepted {
        assert!(std::time::Instant::now() < deadline, "認識を開始できません");
        let _ = rx.recv_timeout(Duration::from_millis(20));
    }
    // 受け付け始める時刻は決まっていないので、今のエンジンの文字が入るまで、両方から送り続ける。
    let texts = loop {
        assert!(std::time::Instant::now() < deadline, "文字が入りません");
        factory.say(0, "前のエンジン");
        factory.report(0, Delivery::Failed(AsrError::Load("前の失敗".into())));
        factory.say(1, "今のエンジン");
        run(Command::GetDocumentSnapshot);
        let snapshot = |e: &CoreEvent| matches!(e, CoreEvent::DocumentSnapshot { .. });
        let CoreEvent::DocumentSnapshot { document } = wait_for(&rx, snapshot) else {
            unreachable!()
        };
        if !document.segments.is_empty() {
            break document
                .segments
                .iter()
                .map(|s| s.text.clone())
                .collect::<Vec<_>>();
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(texts.iter().all(|t| t == "今のエンジン"), "{texts:?}");
    release.send(()).unwrap();
    drop(handle);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn 壊れた設定のファイルは上書きせず_保存できないと知らせる() {
    let dir = dir("corrupt");
    let data = dir.join("data");
    std::fs::create_dir_all(&data).unwrap();
    let junk = b"not a database, but some bytes that someone left here.....".to_vec();
    std::fs::write(data.join("app.db"), &junk).unwrap();
    let factory = Arc::new(FakeFactory::default());
    let (handle, rx) = start(&factory, &data);
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "settingsUnavailable"),
    );
    assert_eq!(
        handle.execute(Command::SetHotwords {
            terms: vec!["落石".into()]
        }),
        CommandResult::Accepted
    );
    let settings = wait_settings(&rx, |s| s.hotwords == ["落石"]);
    assert!(settings.storage_problem.is_some());
    drop(handle);
    assert_eq!(std::fs::read(data.join("app.db")).unwrap(), junk);
}

// ---- プロジェクトの上書きと追加辞書の選択（.vdoc 版 1.2） ----

fn dictionary_ids(core: &mut Core) -> Vec<String> {
    core.take_settings_changes()
        .into_iter()
        .rev()
        .find_map(|e| match e {
            CoreEvent::DictionariesChanged { dictionaries } => {
                Some(dictionaries.into_iter().map(|d| d.id).collect())
            }
            _ => None,
        })
        .unwrap()
}

#[test]
#[allow(clippy::too_many_lines)] // 上書き・選択・辞書の削除・新しいプロジェクトを順に確かめる
fn プロジェクトの上書きと追加辞書の選択() {
    use contract::ProjectAsrSetting;
    let mut core = empty_core();
    let set = |core: &mut Core, setting, value| {
        core.execute(&Command::SetProjectAsrSetting { setting, value })
            .0
    };
    assert_eq!(
        reject_code(&set(&mut core, ProjectAsrSetting::English, Some(true))),
        Some(RejectCode::FeatureUnavailable)
    );
    assert_eq!(
        set(&mut core, ProjectAsrSetting::Normalize, Some(false)),
        CommandResult::Accepted
    );
    assert!(
        core.project_state().is_dirty(),
        "プロジェクトの変更として保存する"
    );
    let settings = settings_in(&core.take_settings_changes()).unwrap();
    assert!(settings.normalize && !settings.effective_normalize);
    assert_eq!(settings.project_normalize, Some(false));
    assert_eq!(core.wanted_engine(), (false, false, true));
    // アプリ共通の値に戻す。
    set(&mut core, ProjectAsrSetting::Normalize, None);
    assert_eq!(core.wanted_engine(), (false, true, true));
    // 話者識別もプロジェクトごとに切れる。
    set(&mut core, ProjectAsrSetting::Speakers, Some(false));
    let settings = settings_in(&core.take_settings_changes()).unwrap();
    assert!(settings.speakers && !settings.effective_speakers);
    assert_eq!(settings.project_speakers, Some(false));
    assert_eq!(core.wanted_engine(), (false, true, false));
    set(&mut core, ProjectAsrSetting::Speakers, None);
    assert_eq!(core.wanted_engine(), (false, true, true));

    core.execute(&Command::CreateDictionary {
        name: "医療".into(),
    });
    core.execute(&Command::CreateDictionary {
        name: "法律".into(),
    });
    let ids = dictionary_ids(&mut core);
    let (medical, law) = (ids[1].clone(), ids[2].clone());
    core.execute(&Command::SetDictionaryTerms {
        dictionary_id: "common".into(),
        terms: vec![term("共通"), term("重複")],
    });
    let mut boosted = term("重複");
    boosted.boost = Some(1.0);
    core.execute(&Command::SetDictionaryTerms {
        dictionary_id: law.clone(),
        terms: vec![boosted, term("法律語")],
    });
    core.execute(&Command::SetDictionaryTerms {
        dictionary_id: medical.clone(),
        terms: vec![term("医療語")],
    });
    // 選ぶまでは共通辞書だけ。
    let only_common: serde_json::Value =
        serde_json::from_str(&core.engine_dictionary().unwrap()).unwrap();
    assert_eq!(only_common.as_array().unwrap().len(), 2);

    let select = |core: &mut Core, ids: Vec<String>| {
        core.execute(&Command::SetProjectDictionaries {
            dictionary_ids: ids,
        })
        .0
    };
    assert_eq!(
        reject_code(&select(&mut core, vec!["common".into()])),
        Some(RejectCode::InvalidSetting)
    );
    assert_eq!(
        reject_code(&select(&mut core, vec![law.clone(), law.clone()])),
        Some(RejectCode::InvalidSetting)
    );
    assert_eq!(
        reject_code(&select(&mut core, vec!["nothere".into()])),
        Some(RejectCode::UnknownItem)
    );
    let before = core.dictionary_version();
    assert_eq!(
        select(&mut core, vec![law.clone(), medical.clone()]),
        CommandResult::Accepted
    );
    assert!(
        core.dictionary_version() > before,
        "エンジンの辞書を作り直す"
    );
    let merged: serde_json::Value =
        serde_json::from_str(&core.engine_dictionary().unwrap()).unwrap();
    // 共通辞書が先に勝ち、選んだ順に続く。
    assert_eq!(
        merged,
        serde_json::json!([
            {"term": "共通"}, {"term": "重複"}, {"term": "法律語"}, {"term": "医療語"}
        ])
    );
    let settings = settings_in(&core.take_settings_changes()).unwrap();
    assert_eq!(
        settings
            .project_dictionaries
            .iter()
            .map(|d| (d.name.as_str(), d.available))
            .collect::<Vec<_>>(),
        vec![("法律", true), ("医療", true)]
    );

    // この PC から消えた辞書は使わないが、プロジェクトの参照は残せる。
    core.execute(&Command::DeleteDictionary {
        dictionary_id: law.clone(),
    });
    let settings = settings_in(&core.take_settings_changes()).unwrap();
    assert!(!settings.project_dictionaries[0].available);
    assert_eq!(settings.project_dictionaries[0].name, "法律");
    assert_eq!(
        select(&mut core, vec![medical.clone(), law.clone()]),
        CommandResult::Accepted
    );
    let merged: serde_json::Value =
        serde_json::from_str(&core.engine_dictionary().unwrap()).unwrap();
    assert_eq!(merged.as_array().unwrap().len(), 3);

    // 新しいプロジェクトは上書きも選択も無い。
    core.new_project(true);
    let settings = settings_in(&core.take_settings_changes()).unwrap();
    assert_eq!(settings.project_dictionaries, Vec::new());
    assert_eq!(settings.project_normalize, None);
}

#[test]
fn プロジェクトの設定は保存して開くと戻りエンジンに反映する() {
    use contract::ProjectAsrSetting;
    let dir = dir("project");
    let data = dir.join("data");
    let vdoc = dir.join("p.vdoc");
    let factory = Arc::new(FakeFactory::default());
    let (handle, rx) = start(&factory, &data);
    wait_settings(&rx, |s| {
        s.engine == SettingsApply::Applied && s.storage_problem.is_none()
    });
    handle.execute(Command::CreateDictionary {
        name: "医療".into(),
    });
    let CoreEvent::DictionariesChanged { dictionaries } = wait_for(
        &rx,
        |e| matches!(e, CoreEvent::DictionariesChanged { dictionaries } if dictionaries.len() == 2),
    ) else {
        unreachable!()
    };
    let medical = dictionaries[1].id.clone();
    handle.execute(Command::SetDictionaryTerms {
        dictionary_id: medical.clone(),
        terms: vec![term("医療語")],
    });
    assert_eq!(
        handle.execute(Command::SetProjectDictionaries {
            dictionary_ids: vec![medical.clone()]
        }),
        CommandResult::Accepted
    );
    assert_eq!(
        handle.execute(Command::SetProjectAsrSetting {
            setting: ProjectAsrSetting::Normalize,
            value: Some(false)
        }),
        CommandResult::Accepted
    );
    wait_settings(&rx, |s| {
        !s.effective_normalize && s.engine == SettingsApply::Applying
    });
    wait_settings(&rx, |s| {
        !s.effective_normalize && s.engine == SettingsApply::Applied
    });
    let last = created(&factory).last().cloned().unwrap();
    assert!(!last.normalize);
    let written: serde_json::Value =
        serde_json::from_slice(&std::fs::read(last.dictionary.unwrap()).unwrap()).unwrap();
    assert_eq!(written, serde_json::json!([{"term": "医療語"}]));

    assert_eq!(
        handle.execute(Command::SaveAs {
            path: vdoc.to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "saved"),
    );

    // 新しいプロジェクトではアプリ共通の値（正文化あり・辞書なし）に戻る。
    assert_eq!(
        handle.execute(Command::NewProject {
            discard_unsaved: Some(true)
        }),
        CommandResult::Accepted
    );
    wait_settings(&rx, |s| {
        s.effective_normalize && s.engine == SettingsApply::Applied
    });
    let last = created(&factory).last().cloned().unwrap();
    assert!(last.normalize && last.dictionary.is_none());

    // 開き直すと上書きと辞書の選択が戻り、エンジンもそのとおりに作り直す。
    assert_eq!(
        handle.execute(Command::OpenProject {
            path: vdoc.to_str().unwrap().into(),
            discard_unsaved: Some(true)
        }),
        CommandResult::Accepted
    );
    let settings = wait_settings(&rx, |s| {
        !s.effective_normalize && s.engine == SettingsApply::Applied
    });
    assert_eq!(settings.project_dictionaries[0].id, medical);
    let last = created(&factory).last().cloned().unwrap();
    assert!(!last.normalize && last.dictionary.is_some());
}

#[test]
fn 本文の修正から用語の候補を出し_登録はユーザーの操作で行う() {
    use contract::{Id16, TextOp, TextPos, TextSpan};
    use domain::testing::{chunk, doc, s, seg};
    let document = doc(
        vec![chunk(1, 0, 32_000)],
        vec![
            seg(1, 0, 16_000, "クーバネティスを使う", None),
            seg(2, 16_000, 32_000, "それで行きました", None),
        ],
    );
    let mut core = Core::new(
        document,
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    let at = |n: u32, offset: u32| TextPos {
        segment_id: Id16(s(n).to_string()),
        offset,
    };
    let fix = |core: &mut Core, n: u32, from: u32, to: u32, text: &str| {
        let base_doc_revision = core.revision();
        let (result, events) = core.execute(&Command::CommitSegmentEdit {
            base_doc_revision,
            ops: vec![TextOp::Replace {
                range: TextSpan {
                    start: at(n, from),
                    end: at(n, to),
                },
                text: text.into(),
            }],
        });
        assert_eq!(result, CommandResult::Accepted);
        events
            .into_iter()
            .filter_map(|e| match e {
                CoreEvent::TermSuggested {
                    segment_id,
                    term,
                    wrong,
                } => Some((segment_id, term, wrong)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };

    // 「ー」を消す修正 → 語の全体を候補にする（登録はしない）。
    let suggested = fix(&mut core, 1, 1, 2, "");
    assert_eq!(
        suggested,
        vec![(
            Id16(s(1).to_string()),
            "クバネティス".to_owned(),
            "クーバネティス".to_owned()
        )]
    );
    assert!(core.engine_dictionary().is_none(), "自動では登録しない");
    // 送り仮名の直しは候補にしない。
    assert_eq!(fix(&mut core, 2, 3, 8, "行った"), Vec::new());

    // ユーザーが登録する。誤記は別名になり、同じ語にもう一度足すと別名だけ加わる。
    let add = |core: &mut Core, term: &str, alias: Option<&str>| {
        core.execute(&Command::AddDictionaryTerm {
            dictionary_id: "common".into(),
            term: term.into(),
            alias: alias.map(Into::into),
        })
        .0
    };
    assert_eq!(
        add(&mut core, "クバネティス", Some("クーバネティス")),
        CommandResult::Accepted
    );
    assert_eq!(
        add(&mut core, "クバネティス", Some("クバネテス")),
        CommandResult::Accepted
    );
    assert_eq!(
        reject_code(&add(&mut core, "", None)),
        Some(RejectCode::InvalidSetting)
    );
    let dictionary: serde_json::Value =
        serde_json::from_str(&core.engine_dictionary().unwrap()).unwrap();
    assert_eq!(
        dictionary[0],
        serde_json::json!({"term": "クバネティス", "aliases": ["クーバネティス", "クバネテス"]})
    );

    // 辞書にある語（同じ誤記）はもう候補にしない。
    fix(&mut core, 1, 0, 6, "クーバネティス");
    assert_eq!(fix(&mut core, 1, 1, 2, ""), Vec::new());

    // 設定で止められる。
    core.execute(&Command::SetAsrSettings {
        english: None,
        normalize: None,
        speakers: None,
        suggest_terms: Some(false),
    });
    let settings = settings_in(&core.take_settings_changes()).unwrap();
    assert!(!settings.suggest_terms);
    assert_eq!(fix(&mut core, 1, 0, 6, "ドッカー"), Vec::new());
}

#[test]
#[allow(clippy::too_many_lines)] // 書き出し・取り込み・拒否する場合を順に確かめる
fn 設定を書き出して別の環境へ取り込む() {
    let dir = dir("export");
    let file = dir.join("settings.json");
    let path = file.to_string_lossy().into_owned();
    let mut from = empty_core();
    from.execute(&Command::SetAsrSettings {
        english: None,
        normalize: Some(false),
        speakers: Some(false),
        suggest_terms: None,
    });
    from.execute(&Command::SetHotwords {
        terms: vec!["落石".into(), "占星学".into()],
    });
    from.execute(&Command::SetDictionaryTerms {
        dictionary_id: "common".into(),
        terms: vec![term("クバネティス")],
    });
    from.execute(&Command::SetRecognitionOptions {
        mode: Some(contract::RecognitionMode::Separate),
        primary_language: None,
    });
    from.execute(&Command::SetChangeHistorySettings {
        editor_name: Some("編集者".into()),
        record_changes: Some(false),
    });
    from.set_autosave_interval(Some(20));
    from.set_backup_interval(50);
    let export = |display: &str| Command::ExportSettings {
        path: path.clone(),
        display: Some(display.into()),
    };
    let (result, _) = from.execute(&export("[]"));
    assert_eq!(reject_code(&result), Some(RejectCode::InvalidSetting));
    let (result, events) = from.execute(&export(r#"{"lineHeight":1.8}"#));
    assert_eq!(result, CommandResult::Accepted);
    assert!(matches!(&events[..], [CoreEvent::Notice { code, .. }] if code == "settingsExported"));
    let mut written: serde_json::Value =
        serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(written["format"], "desktop-asr-settings");
    assert_eq!(written["version"], 1);
    assert_eq!(written["asr"]["normalize"], false);
    for key in ["voiceprints", "dictionaries", "bindings"] {
        assert!(written.get(key).is_none(), "{key} は別のファイル");
    }
    assert!(
        !written.to_string().contains("編集者"),
        "人の名前は入れない"
    );

    // 認識・保存・変更履歴・表示の設定が移る。
    let mut other = empty_core();
    let (result, events) = other.execute(&Command::ImportSettings { path: path.clone() });
    assert_eq!(result, CommandResult::Accepted);
    assert!(events.iter().any(
        |e| matches!(e, CoreEvent::DisplaySettingsImported { display } if display == r#"{"lineHeight":1.8}"#)
    ));
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::BackupsChanged { backups }
            if backups.interval_minutes == 50 && backups.autosave_minutes == Some(20)
    )));
    let settings = settings_in(&other.take_settings_changes()).unwrap();
    assert_eq!(
        settings.recognition_mode,
        contract::RecognitionMode::Separate
    );
    assert!(!settings.record_changes);

    // 以前の版のファイル（辞書も入っている）は、今も辞書ごと取り込める。
    for key in ["save", "history", "display"] {
        written.as_object_mut().unwrap().remove(key);
    }
    written["dictionaries"] = serde_json::json!([
        {"name": "共通辞書", "common": true,
         "terms": [{"term": "クバネティス", "aliases": ["クーバネティス"]}]},
        {"name": "医療", "terms": [{"term": "血圧"}]},
    ]);
    std::fs::write(&file, written.to_string()).unwrap();

    // 取り込む側には先に別の語・ホットワードがある（消さずに合わせる）。
    let mut to = empty_core();
    to.execute(&Command::SetHotwords {
        terms: vec!["既存".into(), "落石".into()],
    });
    to.execute(&Command::SetDictionaryTerms {
        dictionary_id: "common".into(),
        terms: vec![term("既存の語")],
    });
    to.take_settings_changes();
    let (result, events) = to.execute(&Command::ImportSettings { path: path.clone() });
    assert_eq!(result, CommandResult::Accepted);
    assert!(
        matches!(&events[..], [CoreEvent::Notice { code, message, .. }] if code == "settingsImported" && message.contains("1 個作成")),
        "{events:?}"
    );
    let changes = to.take_settings_changes();
    let settings = settings_in(&changes).unwrap();
    assert!(!settings.normalize && !settings.speakers && settings.suggest_terms);
    assert_eq!(settings.hotwords, vec!["既存", "落石", "占星学"]);
    let dictionaries = changes
        .iter()
        .find_map(|e| match e {
            CoreEvent::DictionariesChanged { dictionaries } => Some(dictionaries.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(dictionaries.len(), 2);
    assert_eq!(dictionaries[1].name, "医療");
    assert_eq!(dictionaries[1].term_count, 1);
    let (_, events) = to.execute(&Command::RequestDictionaryTerms {
        dictionary_id: "common".into(),
    });
    let Some(CoreEvent::DictionaryTerms { terms, .. }) = events.first() else {
        panic!("語が届く")
    };
    let names: Vec<&str> = terms.iter().map(|t| t.term.as_str()).collect();
    assert_eq!(names, ["既存の語", "クバネティス"]);
    assert_eq!(terms[1].aliases, ["クーバネティス"]);

    // 2 回取り込んでも増えない。
    let (_, events) = to.execute(&Command::ImportSettings { path: path.clone() });
    assert!(
        matches!(&events[..], [CoreEvent::Notice { message, .. }] if message.contains("0 個作成、語を 0 個追加")),
        "{events:?}"
    );
    to.take_settings_changes();

    // 形式の違うファイル・新しい版・規則に合わない語は何も変えない。
    let bad = dir.join("bad.json");
    let bad_path = bad.to_string_lossy().into_owned();
    for (content, code) in [
        ("not json", RejectCode::InvalidSetting),
        (
            r#"{"format":"other","version":1}"#,
            RejectCode::InvalidSetting,
        ),
        (
            r#"{"format":"desktop-asr-settings","version":2}"#,
            RejectCode::InvalidSetting,
        ),
        (
            r#"{"format":"desktop-asr-settings","version":1,"asr":{"normalize":true},
               "dictionaries":[{"name":"新","terms":[{"term":"良"}]},{"name":"x","common":true,"terms":[{"term":" 悪"}]}]}"#,
            RejectCode::InvalidSetting,
        ),
        (
            r#"{"format":"desktop-asr-settings","version":1,"hotwords":["a:b"]}"#,
            RejectCode::InvalidSetting,
        ),
        (
            r#"{"format":"desktop-asr-settings","version":1,"asr":{"normalize":true},"save":{"backupMinutes":5}}"#,
            RejectCode::InvalidSetting,
        ),
    ] {
        std::fs::write(&bad, content).unwrap();
        let (result, _) = to.execute(&Command::ImportSettings {
            path: bad_path.clone(),
        });
        assert_eq!(reject_code(&result), Some(code), "{content}");
    }
    assert_eq!(to.take_settings_changes(), Vec::new(), "何も変わらない");
    let (result, _) = to.execute(&Command::ImportSettings {
        path: dir.join("none.json").to_string_lossy().into_owned(),
    });
    assert_eq!(reject_code(&result), Some(RejectCode::FileAccess));
    let (result, _) = to.execute(&Command::ExportSettings {
        path: dir
            .join("no-dir")
            .join("x.json")
            .to_string_lossy()
            .into_owned(),
        display: None,
    });
    assert_eq!(reject_code(&result), Some(RejectCode::FileAccess));
}

#[test]
fn 用語を1語ずつ書き換え_消す() {
    let mut core = empty_core();
    let id = || "common".to_owned();
    let terms_of = |events: &[CoreEvent]| match events {
        [CoreEvent::DictionaryTerms { terms, .. }] => terms.clone(),
        other => panic!("語の一覧が届かない: {other:?}"),
    };
    let (_, events) = core.execute(&Command::UpdateDictionaryTerm {
        dictionary_id: id(),
        original: None,
        term: DictionaryTerm {
            category: Some("地名".into()),
            ..term("落石")
        },
    });
    assert_eq!(terms_of(&events)[0].category.as_deref(), Some("地名"));
    core.execute(&Command::UpdateDictionaryTerm {
        dictionary_id: id(),
        original: None,
        term: term("見積"),
    });

    // 書き換え: 名前と分類を変える。ほかの語と重なる名前は拒否して変えない。
    let (result, events) = core.execute(&Command::UpdateDictionaryTerm {
        dictionary_id: id(),
        original: Some("落石".into()),
        term: DictionaryTerm {
            category: Some("災害".into()),
            ..term("落石事故")
        },
    });
    assert_eq!(result, CommandResult::Accepted);
    let names: Vec<_> = terms_of(&events).into_iter().map(|t| t.term).collect();
    assert_eq!(names, ["落石事故", "見積"]);
    let (result, _) = core.execute(&Command::UpdateDictionaryTerm {
        dictionary_id: id(),
        original: Some("見積".into()),
        term: term("落石事故"),
    });
    assert_eq!(reject_code(&result), Some(RejectCode::InvalidSetting));
    let (result, _) = core.execute(&Command::UpdateDictionaryTerm {
        dictionary_id: id(),
        original: Some("無い語".into()),
        term: term("別"),
    });
    assert_eq!(reject_code(&result), Some(RejectCode::UnknownItem));

    // 消す。
    let (_, events) = core.execute(&Command::DeleteDictionaryTerm {
        dictionary_id: id(),
        term: "落石事故".into(),
    });
    assert_eq!(terms_of(&events).len(), 1);
    let (result, _) = core.execute(&Command::DeleteDictionaryTerm {
        dictionary_id: id(),
        term: "落石事故".into(),
    });
    assert_eq!(reject_code(&result), Some(RejectCode::UnknownItem));
}

#[test]
fn メモリが足りなければ重い機能を止めて知らせ_機能の状態を送る() {
    let dir = dir("memory");
    let factory = Arc::new(FakeFactory::default());
    *factory.memory.lock().unwrap() = Some(500);
    let (handle, rx) = start(&factory, &dir.join("data"));
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::FeatureStates { features } if features.len() == 1),
    );
    wait_for(&rx, |e| {
        matches!(e, CoreEvent::StatusChanged { status } if status.limited_by_memory
            == [contract::FeatureKey::EnglishModel, contract::FeatureKey::Diarization])
    });
    // 英語を有効にしても、メモリが空くまでは英語・話者識別なしで作る。
    handle.execute(Command::SetAsrSettings {
        english: Some(true),
        normalize: None,
        speakers: None,
        suggest_terms: None,
    });
    wait_settings(&rx, |s| s.english && s.engine == SettingsApply::Applied);
    let last = created(&factory).last().cloned().unwrap();
    assert!(!last.english && !last.speakers);

    // 空いたら、次の作り直しで戻す。
    *factory.memory.lock().unwrap() = Some(8000);
    handle.execute(Command::SetAsrSettings {
        english: None,
        normalize: Some(false),
        speakers: None,
        suggest_terms: None,
    });
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::StatusChanged { status } if status.limited_by_memory.is_empty()),
    );
    wait_settings(&rx, |s| !s.normalize && s.engine == SettingsApply::Applied);
    let last = created(&factory).last().cloned().unwrap();
    assert!(last.english && last.speakers);
}

#[test]
fn 認識モードのプロジェクト上書きがエンジン設定に効き_保存の対象になる() {
    let mut core = empty_core();
    assert_eq!(core.wanted_engine_config(None).mode, RecognitionMode::Auto);
    assert_eq!(
        core.execute(&Command::SetProjectRecognitionMode {
            mode: Some(RecognitionMode::Separate),
        })
        .0,
        CommandResult::Accepted
    );
    assert!(core.project_state().is_dirty());
    assert_eq!(
        core.wanted_engine_config(None).mode,
        RecognitionMode::Separate
    );
    let settings = settings_in(&core.take_settings_changes()).unwrap();
    assert_eq!(settings.recognition_mode, RecognitionMode::Auto);
    assert_eq!(
        settings.project_recognition_mode,
        Some(RecognitionMode::Separate)
    );
    assert_eq!(
        settings.effective_recognition_mode,
        RecognitionMode::Separate
    );
    assert!(settings.recognition_mode_note.is_some());
    // アプリ共通の値に戻す。
    core.execute(&Command::SetProjectRecognitionMode { mode: None });
    assert_eq!(core.wanted_engine_config(None).mode, RecognitionMode::Auto);
}

fn terms_of(events: &[CoreEvent]) -> (Vec<DictionaryTerm>, Vec<String>) {
    events
        .iter()
        .find_map(|e| match e {
            CoreEvent::DictionaryTerms {
                terms, categories, ..
            } => Some((terms.clone(), categories.clone())),
            _ => None,
        })
        .expect("DictionaryTerms")
}

fn new_dictionary(core: &mut Core, name: &str) -> String {
    core.execute(&Command::CreateDictionary { name: name.into() });
    core.take_settings_changes()
        .iter()
        .rev()
        .find_map(|e| match e {
            CoreEvent::DictionariesChanged { dictionaries } => dictionaries
                .iter()
                .find(|d| d.name == name)
                .map(|d| d.id.clone()),
            _ => None,
        })
        .expect("作った辞書")
}

#[test]
fn カテゴリの登録_語の移動とコピー_csvの取り込み() {
    let mut core = empty_core();
    let a = new_dictionary(&mut core, "A");
    let b = new_dictionary(&mut core, "B");
    // 語が無くても残るカテゴリ。重複・空は拒否。
    let (result, events) = core.execute(&Command::SetDictionaryCategories {
        dictionary_id: a.clone(),
        categories: vec!["人名".into(), "製品".into()],
        terms: None,
    });
    assert_eq!(result, CommandResult::Accepted);
    assert_eq!(terms_of(&events).1, ["人名", "製品"]);
    for bad in [
        vec!["人名".to_owned(), "人名".to_owned()],
        vec![String::new()],
    ] {
        let (result, _) = core.execute(&Command::SetDictionaryCategories {
            dictionary_id: a.clone(),
            categories: bad,
            terms: None,
        });
        assert_eq!(reject_code(&result), Some(RejectCode::InvalidSetting));
    }
    // CSV: 見出し付きで取り込み、同じ用語は置き換える。
    let csv = "用語,読み,別名,カテゴリ\n山田太郎,やまだたろう,山田太朗,人名\n議事録,,,\n";
    let (result, events) = core.execute(&Command::ImportDictionaryCsv {
        dictionary_id: a.clone(),
        source: CsvSource::Text { text: csv.into() },
        replace: false,
    });
    assert_eq!(result, CommandResult::Accepted);
    let (terms, categories) = terms_of(&events);
    assert_eq!(terms.len(), 2);
    assert_eq!(terms[0].aliases, ["山田太朗"]);
    assert_eq!(categories, ["人名", "製品"]);
    assert!(
        events.iter().any(
            |e| matches!(e, CoreEvent::Notice { code, .. } if code == "dictionaryCsvImported")
        )
    );
    // ファイルからも読める。規則に合わない行があれば何も変えない。
    let base = dir("csv");
    let path = base.join("terms.csv");
    std::fs::write(&path, "\u{feff}用語,読み\n議事録,ぎじろく\n悪い,ABC\n").unwrap();
    let (result, _) = core.execute(&Command::ImportDictionaryCsv {
        dictionary_id: a.clone(),
        source: CsvSource::Path {
            path: path.to_string_lossy().into_owned(),
        },
        replace: false,
    });
    assert_eq!(reject_code(&result), Some(RejectCode::InvalidSetting));
    std::fs::write(&path, "用語,読み\n議事録,ぎじろく\n").unwrap();
    let (_, events) = core.execute(&Command::ImportDictionaryCsv {
        dictionary_id: a.clone(),
        source: CsvSource::Path {
            path: path.to_string_lossy().into_owned(),
        },
        replace: false,
    });
    let (terms, _) = terms_of(&events);
    assert_eq!(terms.len(), 2, "同じ用語は置き換え");
    assert_eq!(terms[1].reading.as_deref(), Some("ぎじろく"));
    // コピーは元に残り、移動は元から消える。
    let (result, events) = core.execute(&Command::TransferDictionaryTerms {
        dictionary_id: a.clone(),
        target_dictionary_id: b.clone(),
        terms: vec!["議事録".into()],
        mode: TermTransferMode::Copy,
    });
    assert_eq!(result, CommandResult::Accepted);
    assert_eq!(terms_of(&events).0.len(), 2);
    let (_, events) = core.execute(&Command::TransferDictionaryTerms {
        dictionary_id: a.clone(),
        target_dictionary_id: b.clone(),
        terms: vec!["山田太郎".into(), "議事録".into()],
        mode: TermTransferMode::Move,
    });
    assert_eq!(terms_of(&events).0, Vec::<DictionaryTerm>::new());
    let (_, events) = core.execute(&Command::RequestDictionaryTerms {
        dictionary_id: b.clone(),
    });
    let current = terms_of(&events).0;
    let names: Vec<&str> = current.iter().map(|t| t.term.as_str()).collect();
    assert_eq!(names, ["議事録", "山田太郎"]);
    // カテゴリの改名: 語の分類と登録を同時に変える。
    let renamed: Vec<DictionaryTerm> = current
        .into_iter()
        .map(|mut t| {
            if t.category.as_deref() == Some("人名") {
                t.category = Some("氏名".into());
            }
            t
        })
        .collect();
    let (result, events) = core.execute(&Command::SetDictionaryCategories {
        dictionary_id: b.clone(),
        categories: vec!["氏名".into()],
        terms: Some(renamed),
    });
    assert_eq!(result, CommandResult::Accepted);
    let (terms, categories) = terms_of(&events);
    assert_eq!(categories, ["氏名"]);
    assert_eq!(terms[1].category.as_deref(), Some("氏名"));
}

/// 前の話者モデルで登録した声紋は、英語の警告ではなく、登録し直しの案内にする。
#[test]
fn voiceprints_of_the_old_speaker_model_ask_for_enrolling_again() {
    let dir = dir("other-speaker-model");
    let factory = Arc::new(FakeFactory {
        // ライブラリの 1 つの説明が「;」で 2 つに分かれて届く。
        warnings: vec![
            "voiceprint_store: the voiceprints were made with another speaker model and cannot be compared".into(),
            "enroll again with this one (a new store, or after deleting them)".into(),
            "seibunka_unavailable".into(),
        ],
        ..FakeFactory::default()
    });
    let (_handle, rx) = start(&factory, &dir.join("data"));
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "voiceprintOtherModel"),
    );
    let CoreEvent::Notice { message, .. } = wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "asrInitWarnings"),
    ) else {
        unreachable!()
    };
    assert!(message.contains("seibunka_unavailable"));
    assert!(
        !message.contains("enroll") && !message.contains("speaker model"),
        "{message}"
    );
}
