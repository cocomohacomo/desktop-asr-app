//! 障害注入（P9）: ASR エンジンの異常・モデルの読み込み失敗・書けない保存先。
//! どの場合も、確定済みの本文・音声・既存のファイルを失わず、状態が止まったままにならないこと。

use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::sync::Condvar;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app_core::{
    AudioLoader, AudioTrack, Core, CoreHandle, EngineAvailability, Recognizer, Services,
};
#[cfg(unix)]
use app_core::{EngineConfig, EngineFactory};
#[cfg(unix)]
use asr_adapter::EngineInfo;
use asr_adapter::{AsrError, AsrEvent, Delivery, EventKind};
use contract::{AsrState, Command, CommandResult, CoreEvent, RejectCode};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

const RATE: u32 = 16_000;
type Sink = Box<dyn FnMut(Delivery) + Send>;

fn empty_core() -> Core {
    Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    )
}

fn final_event(text: &str, t: (f64, f64)) -> AsrEvent {
    AsrEvent {
        t0: t.0,
        t1: t.1,
        speech_t0: t.0,
        speech_t1: t.1,
        ..AsrEvent::new(EventKind::Final, text)
    }
}

struct Loader;
impl AudioLoader for Loader {
    fn load(&self, path: &str) -> Result<AudioTrack, String> {
        AudioTrack::open(path)
    }
}

fn write_wav(path: &Path, frames: u32) {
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
    for i in 0..frames {
        bytes.extend_from_slice(&i16::try_from(i % 1_000).unwrap().to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

/// 10 秒の WAV を置く。
fn wav(dir: &Path) -> String {
    let path = dir.join("a.wav");
    write_wav(&path, RATE * 10);
    path.to_str().unwrap().into()
}

/// 最初の供給で Final を 1 つ出し、`fail_after` 回目からの供給で失敗（または panic）する認識器。
struct Broken {
    sink: Mutex<Option<Sink>>,
    feeds: AtomicUsize,
    fail_after: usize,
    panic: bool,
}

impl Recognizer for Broken {
    fn new_session(&self) -> Result<(), String> {
        Ok(())
    }
    fn feed(&self, _: Vec<f32>) -> Result<(), String> {
        let n = self.feeds.fetch_add(1, Ordering::SeqCst);
        if n == 0
            && let Some(sink) = self.sink.lock().unwrap().as_mut()
        {
            sink(Delivery::Event(final_event("確定済み", (0.0, 1.0))));
        }
        if n + 1 >= self.fail_after {
            assert!(!self.panic, "エンジンのクラッシュ（試験）");
            return Err("エンジンが応答しません（試験）".into());
        }
        Ok(())
    }
    fn finish(&self) -> Result<(), String> {
        Ok(())
    }
    fn cancel(&self) -> Result<(), String> {
        Ok(())
    }
}

fn subscribe(handle: &CoreHandle) -> Receiver<CoreEvent> {
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    rx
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

#[cfg(unix)]
fn wait_for_named(
    rx: &Receiver<CoreEvent>,
    phase: &str,
    pred: impl Fn(&CoreEvent) -> bool,
) -> CoreEvent {
    loop {
        let event = rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap_or_else(|error| {
                panic!("イベント待機フェーズ '{phase}' が失敗しました: {error}")
            });
        if pred(&event) {
            return event;
        }
    }
}

fn reject_code(result: &CommandResult) -> Option<RejectCode> {
    match result {
        CommandResult::Rejected { code, .. } => Some(*code),
        CommandResult::Accepted => None,
    }
}

fn run_broken(panic: bool) {
    let dir = dir(if panic { "panic" } else { "error" });
    let handle = CoreHandle::spawn(empty_core());
    let rx = subscribe(&handle);
    let recognizer = Arc::new(Broken {
        sink: Mutex::new(Some(Box::new(handle.asr_sink()))),
        feeds: AtomicUsize::new(0),
        fail_after: 3,
        panic,
    });
    handle.attach(
        Services {
            recognizer: Some(recognizer as Arc<dyn Recognizer>),
            loader: Some(Arc::new(Loader)),
            ..Services::default()
        },
        EngineAvailability::Ready,
    );
    assert_eq!(
        handle.execute(Command::ImportAudio { path: wav(&dir) }),
        CommandResult::Accepted
    );
    assert_eq!(
        handle.execute(Command::StartRecognition),
        CommandResult::Accepted
    );
    wait_for(&rx, |e| matches!(e, CoreEvent::FinalCommitted { .. }));
    // 失敗しても認識中のまま止まらない。
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::StatusChanged { status } if status.asr.state != AsrState::Running),
    );
    // 確定済みの本文は残り、編集・保存の操作は続けられる。
    let target = dir.join("p.vdoc");
    assert_eq!(
        handle.execute(Command::SaveAs {
            path: target.to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "saved"),
    );
    let saved = vdoc::open(&target).unwrap();
    assert_eq!(saved.document.segments()[0].text(), "確定済み");
    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("fault-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn 認識の途中でエンジンが失敗しても確定済みの本文を残し止まらない() {
    run_broken(false);
}

#[test]
fn 認識の途中でエンジンが落ちても確定済みの本文を残し止まらない() {
    run_broken(true);
}

/// The first feeder call verifies that the Active binding was committed before audio is consumed.
#[cfg(unix)]
struct BarrierRecognizer {
    target: PathBuf,
    sink: Mutex<Sink>,
    emitted: std::sync::atomic::AtomicBool,
}

#[cfg(unix)]
impl Recognizer for BarrierRecognizer {
    fn new_session(&self) -> Result<(), String> {
        let project = vdoc::open(&self.target).map_err(|error| error.to_string())?;
        let bindings = project
            .preserved
            .journal_recovery_bindings()
            .map_err(|error| error.to_string())?;
        if !bindings.iter().any(|binding| {
            binding.lifecycle == vdoc::RecoveryLifecycle::Active
                && binding.terminal_sequence.is_none()
        }) {
            return Err("recognition feeder started before Active binding became durable".into());
        }
        Ok(())
    }

    fn feed(&self, _samples: Vec<f32>) -> Result<(), String> {
        if !self.emitted.swap(true, Ordering::AcqRel) {
            let mut sink = self.sink.lock().map_err(|error| error.to_string())?;
            sink(Delivery::Event(final_event(
                "barrier-committed",
                (0.0, 1.0),
            )));
        }
        Ok(())
    }

    fn finish(&self) -> Result<(), String> {
        Ok(())
    }

    fn cancel(&self) -> Result<(), String> {
        Ok(())
    }
}

#[cfg(unix)]
struct BarrierFactory {
    target: PathBuf,
}

#[cfg(unix)]
impl EngineFactory for BarrierFactory {
    fn english_unavailable(&self) -> Option<String> {
        None
    }

    fn create(
        &self,
        _config: &EngineConfig,
        mut sink: Sink,
    ) -> Result<Arc<dyn Recognizer>, String> {
        sink(Delivery::Ready(EngineInfo {
            create_time: Duration::ZERO,
            init_warnings: Vec::new(),
            effective_options: serde_json::Value::Null,
        }));
        Ok(Arc::new(BarrierRecognizer {
            target: self.target.clone(),
            sink: Mutex::new(sink),
            emitted: std::sync::atomic::AtomicBool::new(false),
        }))
    }
}

#[cfg(unix)]
#[test]
fn durable_recognition_waits_for_active_snapshot_and_persists_terminal_binding() {
    let dir = dir("durable-start-terminal");
    let target = dir.join("project.vdoc");
    let handle = CoreHandle::spawn(empty_core());
    let rx = subscribe(&handle);
    let factory = Arc::new(BarrierFactory {
        target: target.clone(),
    });
    handle.attach(
        Services {
            engines: Some(factory as Arc<dyn EngineFactory>),
            loader: Some(Arc::new(Loader)),
            data_dir: Some(dir.join("appdata")),
            ..Services::default()
        },
        EngineAvailability::Preparing,
    );

    assert_eq!(
        handle.execute(Command::ImportAudio { path: wav(&dir) }),
        CommandResult::Accepted
    );
    assert_eq!(
        handle.execute(Command::SaveAs {
            path: target.to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    wait_for(
        &rx,
        |event| matches!(event, CoreEvent::Notice { code, .. } if code == "saved"),
    );

    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    loop {
        if handle.execute(Command::StartRecognition) == CommandResult::Accepted {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "engine did not become ready for durable recognition"
        );
        let _ = rx.recv_timeout(Duration::from_millis(20));
    }

    wait_for(&rx, |event| {
        matches!(event, CoreEvent::FinalCommitted { .. })
    });
    // This second save is the terminal binding snapshot. It must follow the durable
    // journal terminal record and the already-applied semantic callback.
    wait_for(
        &rx,
        |event| matches!(event, CoreEvent::Notice { code, .. } if code == "saved"),
    );

    let saved = vdoc::open(&target).unwrap();
    assert!(
        saved
            .document
            .segments()
            .iter()
            .any(|segment| segment.text() == "barrier-committed"),
        "the callback must be applied only after the Active binding is durable"
    );
    let bindings = saved.preserved.journal_recovery_bindings().unwrap();
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].lifecycle, vdoc::RecoveryLifecycle::Completed);
    assert!(
        bindings[0].terminal_sequence.is_some(),
        "Completed must expose the durable terminal sequence"
    );

    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Holds the feeder while an already-accepted callback waits for the final drain.
#[cfg(unix)]
struct CancelBarrierRecognizer {
    sink: Mutex<Sink>,
    gate: Arc<(Mutex<bool>, Condvar)>,
    entered: Arc<(Mutex<bool>, Condvar)>,
    pending: std::sync::atomic::AtomicBool,
    cancelled: std::sync::atomic::AtomicBool,
}

#[cfg(unix)]
impl Recognizer for CancelBarrierRecognizer {
    fn new_session(&self) -> Result<(), String> {
        Ok(())
    }

    fn feed(&self, _samples: Vec<f32>) -> Result<(), String> {
        // Model an adapter-accepted callback whose delivery is completed by drain_events().
        self.pending.store(true, Ordering::Release);
        let (entered, wake) = &*self.entered;
        *entered.lock().map_err(|error| error.to_string())? = true;
        wake.notify_all();

        let (released, wake) = &*self.gate;
        let mut released = released.lock().map_err(|error| error.to_string())?;
        while !*released {
            let (next, timeout) = wake
                .wait_timeout(released, Duration::from_secs(10))
                .map_err(|error| error.to_string())?;
            released = next;
            if timeout.timed_out() && !*released {
                return Err("test cancellation gate timed out".into());
            }
        }
        Ok(())
    }

    fn drain_events(&self) {
        if self.cancelled.load(Ordering::Acquire) && self.pending.swap(false, Ordering::AcqRel) {
            if let Ok(mut sink) = self.sink.lock() {
                sink(Delivery::Event(final_event("cancel-drained", (0.0, 1.0))));
            }
        }
    }

    fn finish(&self) -> Result<(), String> {
        Ok(())
    }

    fn cancel(&self) -> Result<(), String> {
        self.cancelled.store(true, Ordering::Release);
        Ok(())
    }
}

#[cfg(unix)]
struct CancelBarrierFactory {
    gate: Arc<(Mutex<bool>, Condvar)>,
    entered: Arc<(Mutex<bool>, Condvar)>,
}

#[cfg(unix)]
impl EngineFactory for CancelBarrierFactory {
    fn english_unavailable(&self) -> Option<String> {
        None
    }

    fn create(
        &self,
        _config: &EngineConfig,
        mut sink: Sink,
    ) -> Result<Arc<dyn Recognizer>, String> {
        sink(Delivery::Ready(EngineInfo {
            create_time: Duration::ZERO,
            init_warnings: Vec::new(),
            effective_options: serde_json::Value::Null,
        }));
        Ok(Arc::new(CancelBarrierRecognizer {
            sink: Mutex::new(sink),
            gate: Arc::clone(&self.gate),
            entered: Arc::clone(&self.entered),
            pending: std::sync::atomic::AtomicBool::new(false),
            cancelled: std::sync::atomic::AtomicBool::new(false),
        }))
    }
}

#[cfg(unix)]
#[test]
fn cancellation_drains_accepted_callback_before_persisting_cancelled_binding() {
    let dir = dir("durable-cancel-terminal");
    let target = dir.join("project.vdoc");
    let gate = Arc::new((Mutex::new(false), Condvar::new()));
    let entered = Arc::new((Mutex::new(false), Condvar::new()));
    let handle = CoreHandle::spawn(empty_core());
    let rx = subscribe(&handle);
    let factory = Arc::new(CancelBarrierFactory {
        gate: Arc::clone(&gate),
        entered: Arc::clone(&entered),
    });
    handle.attach(
        Services {
            engines: Some(factory as Arc<dyn EngineFactory>),
            loader: Some(Arc::new(Loader)),
            data_dir: Some(dir.join("appdata")),
            ..Services::default()
        },
        EngineAvailability::Preparing,
    );

    assert_eq!(
        handle.execute(Command::ImportAudio { path: wav(&dir) }),
        CommandResult::Accepted
    );
    assert_eq!(
        handle.execute(Command::SaveAs {
            path: target.to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    wait_for_named(
        &rx,
        "initial project save",
        |event| matches!(event, CoreEvent::Notice { code, .. } if code == "saved"),
    );

    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while handle.execute(Command::StartRecognition) != CommandResult::Accepted {
        assert!(
            std::time::Instant::now() < deadline,
            "recognition did not become ready"
        );
        let _ = rx.recv_timeout(Duration::from_millis(20));
    }

    // Wait for the feeder itself rather than a UI lock projection. The active
    // recovery binding was durably saved before the feeder can enter feed().
    let (started, wake) = &*entered;
    let mut started = started.lock().unwrap();
    while !*started {
        let (next, timeout) = wake.wait_timeout(started, Duration::from_secs(10)).unwrap();
        started = next;
        assert!(
            !timeout.timed_out() || *started,
            "recognition feeder did not enter feed()"
        );
    }
    drop(started);

    let active = vdoc::open(&target).unwrap();
    let bindings = active.preserved.journal_recovery_bindings().unwrap();
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].lifecycle, vdoc::RecoveryLifecycle::Active);
    let job_id = domain::JobId::parse(&bindings[0].job_id)
        .expect("durable active binding must contain a valid JobId");

    // The feeder's final drain delivers the accepted callback before JobFinished.
    assert_eq!(
        handle.execute(Command::CancelJob { job_id }),
        CommandResult::Accepted
    );
    let (released, wake) = &*gate;
    *released.lock().unwrap() = true;
    wake.notify_all();

    wait_for_named(&rx, "drained FinalCommitted", |event| {
        matches!(event, CoreEvent::FinalCommitted { .. })
    });
    wait_for_named(
        &rx,
        "terminal snapshot save",
        |event| matches!(event, CoreEvent::Notice { code, .. } if code == "saved"),
    );

    let saved = vdoc::open(&target).unwrap();
    assert!(
        saved
            .document
            .segments()
            .iter()
            .any(|segment| segment.text() == "cancel-drained"),
        "accepted callback must be applied before the cancellation terminal boundary"
    );
    let bindings = saved.preserved.journal_recovery_bindings().unwrap();
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].lifecycle, vdoc::RecoveryLifecycle::Cancelled);
    assert!(
        bindings[0].terminal_sequence.is_some(),
        "Cancelled must expose the durable terminal sequence"
    );

    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 作るたびに落ちる認識器を返すエンジン生成（作った回数を数える）。
#[cfg(unix)]
#[derive(Default)]
struct PanickyFactory {
    created: AtomicUsize,
}

#[cfg(unix)]
impl EngineFactory for PanickyFactory {
    fn english_unavailable(&self) -> Option<String> {
        None
    }
    fn create(&self, _: &EngineConfig, mut sink: Sink) -> Result<Arc<dyn Recognizer>, String> {
        self.created.fetch_add(1, Ordering::SeqCst);
        sink(Delivery::Ready(EngineInfo {
            create_time: Duration::ZERO,
            init_warnings: Vec::new(),
            effective_options: serde_json::Value::Null,
        }));
        Ok(Arc::new(Broken {
            sink: Mutex::new(None),
            feeds: AtomicUsize::new(0),
            fail_after: 1,
            panic: true,
        }))
    }
}

/// エンジンが落ちたら、中の状態を信用せず同じ設定で作り直してから次の認識に使う。
#[cfg(unix)]
// DirectorySyncUnavailable の環境では耐久開始バリアが意図的に認識を拒否する。
#[test]
fn エンジンが落ちたら作り直す() {
    let dir = dir("rebuild");
    let handle = CoreHandle::spawn(empty_core());
    let rx = subscribe(&handle);
    let factory = Arc::new(PanickyFactory::default());
    handle.attach(
        Services {
            engines: Some(Arc::clone(&factory) as Arc<dyn EngineFactory>),
            loader: Some(Arc::new(Loader)),
            data_dir: Some(dir.join("appdata")),
            ..Services::default()
        },
        EngineAvailability::Preparing,
    );
    assert_eq!(
        handle.execute(Command::ImportAudio { path: wav(&dir) }),
        CommandResult::Accepted
    );
    assert_eq!(
        handle.execute(Command::SaveAs {
            path: dir.join("recognition.vdoc").to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    // 保存とエンジン準備が終わるまでは認識を断られる。
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while handle.execute(Command::StartRecognition) != CommandResult::Accepted {
        assert!(std::time::Instant::now() < deadline, "認識を始められません");
        let _ = rx.recv_timeout(Duration::from_millis(20));
    }
    // 速い環境では、ここまでに最初の供給で落ちて作り直しが始まっていることがある。
    assert!(factory.created.load(Ordering::SeqCst) >= 1);
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while factory.created.load(Ordering::SeqCst) < 2 {
        assert!(std::time::Instant::now() < deadline, "作り直されません");
        let _ = rx.recv_timeout(Duration::from_millis(100));
    }
    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}

/// モデル・ライブラリを読み込めない: 認識は断るが、取り込み・保存はできる。
#[test]
fn モデルを読み込めなくても認識以外は使える() {
    let dir = dir("model");
    let handle = CoreHandle::spawn(empty_core());
    let rx = subscribe(&handle);
    handle.attach(
        Services {
            loader: Some(Arc::new(Loader)),
            ..Services::default()
        },
        EngineAvailability::Preparing,
    );
    let mut sink = handle.asr_sink();
    sink(Delivery::Failed(AsrError::Create(
        "モデルがありません（試験）".into(),
    )));
    wait_for(&rx, |e| {
        matches!(e, CoreEvent::StatusChanged { status }
            if status.engines.live == contract::LiveEngineState::Error)
    });
    assert_eq!(
        handle.execute(Command::ImportAudio { path: wav(&dir) }),
        CommandResult::Accepted
    );
    assert_eq!(
        reject_code(&handle.execute(Command::StartRecognition)),
        Some(RejectCode::FeatureUnavailable)
    );
    assert_eq!(
        handle.execute(Command::SaveAs {
            path: dir.join("p.vdoc").to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "saved"),
    );
    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 書けない保存先（フォルダーのつもりがファイル）: 失敗を知らせ、未保存のまま残し、別の場所へは保存できる。
#[test]
fn 書けない保存先では失敗を知らせ_未保存のまま別の場所へ保存できる() {
    let dir = dir("denied");
    let handle = CoreHandle::spawn(empty_core());
    let rx = subscribe(&handle);
    handle.attach(
        Services {
            loader: Some(Arc::new(Loader)),
            ..Services::default()
        },
        EngineAvailability::Unavailable("試験".into()),
    );
    handle.execute(Command::ImportAudio { path: wav(&dir) });
    let blocker = dir.join("not-a-dir");
    std::fs::write(&blocker, b"x").unwrap();
    let bad = blocker.join("p.vdoc");
    let result = handle.execute(Command::SaveAs {
        path: bad.to_str().unwrap().into(),
    });
    assert_eq!(
        reject_code(&result),
        Some(RejectCode::FileAccess),
        "{result:?}"
    );
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::ProjectChanged { project } if project.dirty && project.path.is_none()),
    );
    assert_eq!(
        std::fs::read(&blocker).unwrap(),
        b"x",
        "ほかのファイルを壊さない"
    );
    assert!(!Path::new(&format!("{}.lock", bad.display())).exists());
    let good = dir.join("p.vdoc");
    assert_eq!(
        handle.execute(Command::SaveAs {
            path: good.to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "saved"),
    );
    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}
