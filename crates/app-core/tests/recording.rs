//! 録音（音源 → ジャーナル ＋ 認識器）とコアの状態。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app_core::{Core, CoreHandle, EngineAvailability, Microphone, Recognizer, Services};
use asr_adapter::{AsrEvent, Delivery, EventKind};
use audio::{Source, SourceRead};
use contract::{
    AsrState, AutoResume, Command, CommandResult, CoreEvent, PersistenceState, RecordingState,
    RejectCode, StatusView,
};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

/// デバイスのレート。
const RATE: u32 = 48_000;
/// 録音に残るレート。
const RECORDED: u32 = 16_000;
/// 1 秒分がほぼ書けた位置。変換器に残る最後の数十ミリ秒は、止めたときに書かれる。
const ALMOST_ALL: u64 = 15_000;

/// 1 秒分の 48 kHz ステレオを返し、その後は止めるまで（または `fail` まで）待ち続ける音源。
struct Scripted {
    remaining: usize,
    stopped: bool,
    fail: Arc<AtomicBool>,
}

impl Source for Scripted {
    fn sample_rate(&self) -> u32 {
        RATE
    }
    fn channels(&self) -> u16 {
        2
    }
    fn device_name(&self) -> Option<String> {
        Some("試験用マイク".into())
    }
    fn read(&mut self, out: &mut Vec<f32>, _wait: Duration) -> SourceRead {
        if self.remaining > 0 {
            let n = self.remaining.min(960);
            out.extend(std::iter::repeat_n(0.1, n * 2));
            self.remaining -= n;
            return SourceRead::Ok;
        }
        if self.fail.load(Ordering::Acquire) {
            return SourceRead::Failed("録音デバイスを使えなくなりました".into());
        }
        if self.stopped {
            return SourceRead::Ended;
        }
        std::thread::sleep(Duration::from_millis(1));
        SourceRead::Ok
    }
    fn stop(&mut self) {
        self.stopped = true;
    }
}

struct Mic {
    fail: Arc<AtomicBool>,
}

impl Microphone for Mic {
    fn open(&self) -> Result<Box<dyn Source>, String> {
        Ok(Box::new(Scripted {
            remaining: RATE as usize,
            stopped: false,
            fail: Arc::clone(&self.fail),
        }))
    }

    fn devices(&self) -> Result<Vec<audio::InputDevice>, String> {
        Ok(vec![audio::InputDevice {
            id: "mic".into(),
            name: "試験用マイク".into(),
            is_default: true,
            channels: Some(2),
            sample_rate: Some(RATE),
            loopback: false,
        }])
    }
}

type DeliverySink = Box<dyn FnMut(Delivery) + Send>;

/// 供給量を数え、`finish` で Final（0.5〜0.9 秒）を返す認識器。
struct Recognizer16k {
    fed: AtomicUsize,
    sink: Mutex<Option<DeliverySink>>,
    /// 録音からの供給を断る（認識が追いつかない状態）。
    backlogged: AtomicBool,
}

impl Recognizer for Recognizer16k {
    fn new_session(&self) -> Result<(), String> {
        self.fed.store(0, Ordering::Release);
        Ok(())
    }
    fn feed(&self, samples: Vec<f32>) -> Result<(), String> {
        self.fed.fetch_add(samples.len(), Ordering::AcqRel);
        Ok(())
    }
    fn feed_live(&self, samples: Vec<f32>) -> Result<(), String> {
        if self.backlogged.load(Ordering::Acquire) {
            return Err("認識が追いついていません".into());
        }
        self.feed(samples)
    }
    fn finish(&self) -> Result<(), String> {
        if let Some(sink) = self.sink.lock().unwrap().as_mut() {
            sink(Delivery::Event(AsrEvent {
                t0: 0.4,
                t1: 1.0,
                speech_t0: 0.5,
                speech_t1: 0.9,
                ..AsrEvent::new(EventKind::Final, "録音のテスト")
            }));
        }
        Ok(())
    }
    fn cancel(&self) -> Result<(), String> {
        Ok(())
    }
}

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("app-core-rec-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn empty_core() -> Core {
    Core::new(
        TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    )
}

fn subscribe(handle: &CoreHandle) -> Receiver<CoreEvent> {
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    rx
}

/// 進みを待つ上限。録音はディスクへの書き込みを待ちながら進み、CI の Windows では数秒止まることがある。
const PATIENCE: Duration = Duration::from_secs(30);

fn wait_for(rx: &Receiver<CoreEvent>, pred: impl Fn(&CoreEvent) -> bool) -> CoreEvent {
    loop {
        let event = rx.recv_timeout(PATIENCE).expect("イベントが届きません");
        if pred(&event) {
            return event;
        }
    }
}

fn status_where(rx: &Receiver<CoreEvent>, pred: impl Fn(&StatusView) -> bool) -> StatusView {
    match wait_for(
        rx,
        |e| matches!(e, CoreEvent::StatusChanged { status } if pred(status)),
    ) {
        CoreEvent::StatusChanged { status } => status,
        _ => unreachable!(),
    }
}

/// 録音の進みを待つ。進みだけの変化は状態の通知を間引くので、購読し直して今の状態を見る。
fn progress_where(handle: &CoreHandle, pred: impl Fn(&StatusView) -> bool) -> StatusView {
    let started = std::time::Instant::now();
    while started.elapsed() < PATIENCE {
        let status = status_where(&subscribe(handle), |_| true);
        if pred(&status) {
            return status;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("録音が進みません");
}

fn reject_code(result: &CommandResult) -> Option<RejectCode> {
    match result {
        CommandResult::Rejected { code, .. } => Some(*code),
        CommandResult::Accepted => None,
    }
}

struct Setup {
    handle: CoreHandle,
    rx: Receiver<CoreEvent>,
    recognizer: Arc<Recognizer16k>,
    fail: Arc<AtomicBool>,
    dir: PathBuf,
}

fn setup(name: &str) -> Setup {
    let handle = CoreHandle::spawn(empty_core());
    let rx = subscribe(&handle);
    let recognizer = Arc::new(Recognizer16k {
        fed: AtomicUsize::new(0),
        sink: Mutex::new(Some(Box::new(handle.asr_sink()))),
        backlogged: AtomicBool::new(false),
    });
    let fail = Arc::new(AtomicBool::new(false));
    let dir = temp_dir(name);
    handle.attach(
        Services {
            recognizer: Some(Arc::clone(&recognizer) as Arc<dyn Recognizer>),
            microphone: Some(Arc::new(Mic {
                fail: Arc::clone(&fail),
            })),
            recording_dir: Some(dir.clone()),
            ..Services::default()
        },
        EngineAvailability::Ready,
    );
    Setup {
        handle,
        rx,
        recognizer,
        fail,
        dir,
    }
}

/// 一覧の知らせのうち、デバイスの数とエラー。
fn next_devices(rx: &Receiver<CoreEvent>) -> (usize, Option<String>) {
    match wait_for(rx, |e| matches!(e, CoreEvent::InputDevicesChanged { .. })) {
        CoreEvent::InputDevicesChanged { devices } => (devices.devices.len(), devices.error),
        _ => unreachable!(),
    }
}

/// 画面は、イベントの購読や音声機能の取り付けが済む前に一覧を求めることがある。
#[test]
fn input_devices_requested_early_still_reach_the_screen() {
    let handle = CoreHandle::spawn(empty_core());
    assert_eq!(
        handle.execute(Command::RequestInputDevices),
        CommandResult::Accepted
    );
    // 購読より先に求めた一覧も、購読した時点で届く（まだ音声機能が無いのでエラー）。
    let rx = subscribe(&handle);
    assert!(next_devices(&rx).1.is_some());
    // 音声機能が付いたら取り直して届く。
    handle.attach(
        Services {
            microphone: Some(Arc::new(Mic {
                fail: Arc::new(AtomicBool::new(false)),
            })),
            ..Services::default()
        },
        EngineAvailability::Ready,
    );
    assert_eq!(next_devices(&rx), (1, None));
    // 後から購読した画面（ミニウィンドウなど）にも届く。
    assert_eq!(next_devices(&subscribe(&handle)), (1, None));
}

#[test]
fn recording_without_microphone_is_unavailable() {
    let handle = CoreHandle::spawn(empty_core());
    assert_eq!(
        reject_code(&handle.execute(Command::StartRecording)),
        Some(RejectCode::FeatureUnavailable)
    );
    assert_eq!(
        reject_code(&handle.execute(Command::StopRecording)),
        Some(RejectCode::NoTargetSegment)
    );
}

#[test]
fn records_persists_recognizes_and_stops() {
    let Setup {
        handle,
        rx,
        recognizer,
        dir,
        ..
    } = setup("ok");
    assert_eq!(
        handle.execute(Command::StartRecording),
        CommandResult::Accepted
    );
    let status = status_where(&rx, |s| s.recording.state == RecordingState::Recording);
    assert_eq!(status.recording.device.as_deref(), Some("試験用マイク"));
    assert_eq!(status.recording.channels, Some(2));
    assert_eq!(status.asr.state, AsrState::Running);
    // 録音中は取り込み・認識・二重録音を受けない。
    assert_eq!(
        reject_code(&handle.execute(Command::StartRecording)),
        Some(RejectCode::Locked)
    );
    assert_eq!(
        reject_code(&handle.execute(Command::StartRecognition)),
        Some(RejectCode::Locked)
    );
    // 1 秒分が永続化されるまで待つ。
    let status = progress_where(&handle, |s| {
        s.recording.persisted_until.map(|p| p.0) >= Some(ALMOST_ALL)
    });
    assert!(status.recording.captured_until >= status.recording.persisted_until);
    assert_eq!(status.recording.persistence, PersistenceState::Ok);

    assert_eq!(
        handle.execute(Command::StopRecording),
        CommandResult::Accepted
    );
    // Final は録音の時間軸（16 kHz）で文書に入る。
    wait_for(&rx, |e| matches!(e, CoreEvent::FinalCommitted { .. }));
    status_where(&rx, |s| {
        s.recording.state == RecordingState::Idle && s.asr.state == AsrState::Idle
    });
    assert_eq!(recognizer.fed.load(Ordering::Acquire), 16_000);

    // 文書の音声は録音したもの。次の録音は空の文書でしか始められない。
    assert_eq!(
        reject_code(&handle.execute(Command::StartRecording)),
        Some(RejectCode::Locked)
    );
    let journal = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|x| x == "jrn"))
        .unwrap();
    let recovered = audio::recover(&journal).unwrap();
    assert_eq!(recovered.frames, u64::from(RECORDED));
    assert_eq!(recovered.format.channels, 2);
    // 使っている間は占有印があり、終了で外す（未保存の録音は次の起動で復旧候補になる）。
    let marker = journal.with_extension("active.json");
    assert!(marker.exists());
    drop(handle);
    assert!(!marker.exists());
}

#[test]
fn final_times_use_the_recording_rate() {
    let Setup { handle, rx, .. } = setup("times");
    let (tx, view_rx) = mpsc::channel();
    handle.execute(Command::StartRecording);
    progress_where(&handle, |s| {
        s.recording.persisted_until.map(|p| p.0) >= Some(ALMOST_ALL)
    });
    handle.execute(Command::StopRecording);
    wait_for(&rx, |e| matches!(e, CoreEvent::FinalCommitted { .. }));
    // 新しい購読者に届く文書全体で、Segment の時間を確かめる。
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    let CoreEvent::DocumentSnapshot { document } =
        view_rx.recv_timeout(Duration::from_secs(5)).unwrap()
    else {
        panic!("最初は DocumentSnapshot");
    };
    let segment = &document.segments[0];
    assert_eq!(segment.text, "録音のテスト");
    assert_eq!((segment.start.0, segment.end.0), (8_000, 14_400));
    let audio = document.audio.expect("音声の情報");
    assert_eq!((audio.sample_rate, audio.channels), (RECORDED, 2));
}

#[test]
fn device_loss_pauses_and_resumes_on_sound_from_the_reopened_device() {
    let Setup {
        handle, rx, fail, ..
    } = setup("lost");
    handle.execute(Command::StartRecording);
    progress_where(&handle, |s| {
        s.recording.captured_until.map(|p| p.0) >= Some(ALMOST_ALL)
    });
    fail.store(true, Ordering::Release);
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "recordingDeviceChanged"),
    );
    status_where(&rx, |s| {
        s.recording.state == RecordingState::Paused
            && s.recording.auto_resume == Some(AutoResume::WaitingForDevice)
    });
    // デバイスを開き直すまでは、手で再開できない（停止はできる）。
    assert!(matches!(
        handle.execute(Command::ResumeRecording),
        CommandResult::Rejected { .. }
    ));
    // 新しいデバイスが使えるようになると開き直し、音を検出して自動で再開する。
    fail.store(false, Ordering::Release);
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "recordingAutoResumed"),
    );
    let status = progress_where(&handle, |s| {
        s.recording.state == RecordingState::Recording
            && s.recording.captured_until.map(|p| p.0) > Some(u64::from(RECORDED) * 3 / 2)
    });
    assert_eq!(status.recording.auto_resume, None);
    handle.execute(Command::StopRecording);
    let status = status_where(&rx, |s| s.recording.state == RecordingState::Idle);
    assert_eq!(status.recording.persistence, PersistenceState::Ok);
    status_where(&rx, |s| s.asr.state == AsrState::Idle);
}

#[test]
fn recognizer_backlog_is_reported_once_and_recording_continues() {
    let Setup {
        handle,
        rx,
        recognizer,
        dir,
        ..
    } = setup("backlog");
    recognizer.backlogged.store(true, Ordering::Release);
    handle.execute(Command::StartRecording);
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "asrInputLost"),
    );
    // 認識に渡せなくても録音は 1 秒分すべて永続化される。
    progress_where(&handle, |s| {
        s.recording.persisted_until.map(|p| p.0) >= Some(ALMOST_ALL)
    });
    handle.execute(Command::StopRecording);
    status_where(&rx, |s| s.recording.state == RecordingState::Idle);
    // 録音の後で、渡せなかった区間を自動で再認識する。
    let mut lost = 0;
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let event = rx
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .expect("再認識が始まらない");
        match &event {
            CoreEvent::Notice { code, .. } if code == "asrInputLost" => lost += 1,
            CoreEvent::Notice { code, .. } if code == "asrCatchUp" => break,
            _ => {}
        }
    }
    assert_eq!(lost, 0, "知らせるのは録音ごとに 1 回");
    let journal = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|x| x == "jrn"))
        .unwrap();
    assert_eq!(
        audio::recover(&journal).unwrap().frames,
        u64::from(RECORDED)
    );
}

#[test]
fn 選んだチャンネルで入力レベルを確かめ_録音の開始で確認を止める() {
    let Setup { handle, rx, .. } = setup("level");
    let (stx, srx) = mpsc::channel();
    handle.subscribe_stream(Box::new(move |e| stx.send(e.clone()).is_ok()));
    assert_eq!(
        handle.execute(Command::SetInputChannels {
            channels: Some(vec![1, 1]),
        }),
        CommandResult::Accepted
    );
    assert_eq!(
        handle.execute(Command::SetInputLevelTest { active: true }),
        CommandResult::Accepted
    );
    wait_for(&rx, |e| {
        matches!(e, CoreEvent::InputDevicesChanged { devices }
            if devices.level_test && devices.selected_channels == Some(vec![1]))
    });
    // 選んだ 1 チャンネルだけのレベルが届く（0.1 ≒ -20 dBFS）。
    let level = loop {
        if let contract::StreamEvent::InputLevel { channels } = srx
            .recv_timeout(Duration::from_secs(5))
            .expect("レベルが届きません")
        {
            break channels;
        }
    };
    assert_eq!(level.len(), 1);
    assert!((level[0] + 20.0).abs() < 0.5, "{level:?}");

    // 録音を始めると確認は止まり、録音も選んだチャンネルで行う。
    assert_eq!(
        handle.execute(Command::StartRecording),
        CommandResult::Accepted
    );
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::InputDevicesChanged { devices } if !devices.level_test),
    );
    let status = status_where(&rx, |s| s.recording.state == RecordingState::Recording);
    assert_eq!(status.recording.channels, Some(1));
    assert_eq!(
        reject_code(&handle.execute(Command::SetInputLevelTest { active: true })),
        Some(RejectCode::Locked)
    );
    handle.execute(Command::StopRecording);
}

#[test]
fn recording_can_be_paused_and_resumed_until_stopped() {
    let Setup { handle, rx, .. } = setup("pause");
    // 録音していなければ一時停止できない。
    assert_eq!(
        reject_code(&handle.execute(Command::PauseRecording)),
        Some(RejectCode::NoTargetSegment)
    );
    assert_eq!(
        handle.execute(Command::StartRecording),
        CommandResult::Accepted
    );
    progress_where(&handle, |s| {
        s.recording.persisted_until.map(|p| p.0) >= Some(ALMOST_ALL)
    });
    assert_eq!(
        handle.execute(Command::PauseRecording),
        CommandResult::Accepted
    );
    let paused = status_where(&rx, |s| s.recording.state == RecordingState::Paused);
    // 一時停止中も録音の扱い（取り込み・認識・二重録音は受けない）。録った分は残る。
    assert!(paused.recording.captured_until.map(|p| p.0) >= Some(ALMOST_ALL));
    assert_eq!(
        reject_code(&handle.execute(Command::StartRecording)),
        Some(RejectCode::Locked)
    );
    assert_eq!(
        handle.execute(Command::PauseRecording),
        CommandResult::Accepted
    );
    assert_eq!(
        handle.execute(Command::ResumeRecording),
        CommandResult::Accepted
    );
    status_where(&rx, |s| s.recording.state == RecordingState::Recording);
    assert_eq!(
        handle.execute(Command::StopRecording),
        CommandResult::Accepted
    );
    status_where(&rx, |s| s.recording.state == RecordingState::Idle);
    assert_eq!(
        reject_code(&handle.execute(Command::ResumeRecording)),
        Some(RejectCode::NoTargetSegment)
    );
}

/// Web会議を録れる環境のマイク（左右に別の大きさの音を出す）。開いた ID を覚える。
struct MeetingMic(Mutex<Vec<Option<String>>>);

impl Microphone for MeetingMic {
    fn open(&self) -> Result<Box<dyn Source>, String> {
        self.open_device(None)
    }
    fn open_device(&self, id: Option<&str>) -> Result<Box<dyn Source>, String> {
        self.0.lock().unwrap().push(id.map(str::to_owned));
        Ok(Box::new(Scripted {
            remaining: RATE as usize,
            stopped: false,
            fail: Arc::default(),
        }))
    }
    fn meeting(&self) -> bool {
        true
    }
}

/// 分けて受け取る認識器。セッションごとに、Web会議の音声として始めたかと、渡された長さを覚える。
#[derive(Default)]
struct SplitRecognizer {
    next: AtomicBool,
    sessions: Mutex<Vec<(bool, usize)>>,
    channels: AtomicUsize,
}

impl Recognizer for SplitRecognizer {
    fn new_session(&self) -> Result<(), String> {
        let meeting = self.next.swap(false, Ordering::AcqRel);
        self.sessions.lock().unwrap().push((meeting, 0));
        Ok(())
    }
    fn set_next_meeting(&self) {
        self.next.store(true, Ordering::Release);
    }
    fn keeps_channels(&self) -> bool {
        true
    }
    fn feed(&self, _: Vec<f32>) -> Result<(), String> {
        Ok(())
    }
    fn feed_channels(&self, pcm: Vec<f32>, channels: u16) -> Result<(), String> {
        let frames = pcm.len() / usize::from(channels);
        self.sessions.lock().unwrap().last_mut().unwrap().1 += frames;
        self.channels.store(channels.into(), Ordering::Release);
        Ok(())
    }
    fn feed_live_channels(&self, pcm: Vec<f32>, channels: u16) -> Result<(), String> {
        self.feed_channels(pcm, channels)
    }
    fn finish(&self) -> Result<(), String> {
        Ok(())
    }
    fn cancel(&self) -> Result<(), String> {
        Ok(())
    }
}

/// 選んでいなければ Web会議を録り、左右を分けて認識する。録った後の認識し直しでも分ける。
#[test]
fn meeting_is_recorded_by_default_and_recognized_per_channel() {
    let handle = CoreHandle::spawn(empty_core());
    let rx = subscribe(&handle);
    let recognizer = Arc::new(SplitRecognizer::default());
    let microphone = Arc::new(MeetingMic(Mutex::default()));
    let dir = temp_dir("meeting");
    handle.attach(
        Services {
            recognizer: Some(Arc::clone(&recognizer) as Arc<dyn Recognizer>),
            loader: Some(Arc::new(app_core::FileLoader)),
            microphone: Some(Arc::clone(&microphone) as Arc<dyn Microphone>),
            recording_dir: Some(dir.clone()),
            ..Services::default()
        },
        EngineAvailability::Ready,
    );
    assert_eq!(
        handle.execute(Command::StartRecording),
        CommandResult::Accepted
    );
    progress_where(&handle, |s| {
        s.recording.captured_until.is_some_and(|p| p.0 >= 15_000)
    });
    assert_eq!(
        handle.execute(Command::StopRecording),
        CommandResult::Accepted
    );
    status_where(&rx, |s| s.recording.state == RecordingState::Idle);
    assert_eq!(
        *microphone.0.lock().unwrap(),
        [Some("meeting:default".to_owned())]
    );

    // 録音の認識が終わってから、全体を認識し直す。
    let started = (0..200).any(|_| {
        std::thread::sleep(Duration::from_millis(10));
        handle.execute(Command::StartRecognition) == CommandResult::Accepted
    });
    assert!(started);
    for _ in 0..200 {
        let fed = |s: &(bool, usize)| s.1 >= 16_000;
        if recognizer.sessions.lock().unwrap().get(1).is_some_and(fed) {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(recognizer.channels.load(Ordering::Acquire), 2);
    let sessions = recognizer.sessions.lock().unwrap();
    // 回り込みを除いても長さは変わらない（末尾まで渡し、時刻もずれない）。
    assert!(sessions.len() >= 2);
    assert!(
        sessions.iter().all(|&s| s == (true, 16_000)),
        "{sessions:?}"
    );
    drop(sessions);
    let _ = std::fs::remove_dir_all(dir);
}
