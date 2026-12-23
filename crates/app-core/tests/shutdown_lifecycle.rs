//! CODE-06/11: 録音の停止・音源の panic とアクターの終了の競合（統合試験）。
//!
//! 録音中のアクターを、停止の直後・停止なし・二重の停止・音源の panic・受け取り口の panic
//! の状態で終わらせ、次を確かめる:
//! - 音源から受け取った全てのフレームが、欠落・重複・順序の逆転なく録音ファイルにある。
//! - 受け付けた Final は終了の前に文書へ入り、購読者へ届く（1 回だけ）。
//! - 終了（`CoreHandle` の Drop）は止まらずに終わり、録音の占有印を外す。
//! - 音源の panic でアクターは止まらず、次のコマンドに応える。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app_core::{Core, CoreHandle, EngineAvailability, Microphone, Recognizer, Services};
use asr_adapter::{AsrEvent, Delivery, EventKind};
use audio::{Source, SourceRead};
use contract::{Command, CommandResult, CoreEvent, RecordingState};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

/// 録音に残るレートと同じにして、変換なしで 1 サンプルずつ照合する。
const RATE: u32 = 16_000;
const CHANNELS: u16 = 2;
const CHUNK: usize = 480;

/// 受け取ったサンプルの値（位置から決まるので、欠落・重複・順序の逆転が分かる）。
fn value(index: usize) -> f32 {
    f32::from(u16::try_from(index % 30_000).unwrap()) / 30_000.0
}

#[derive(Clone, Copy)]
enum Mode {
    /// 止めるまで少しずつ返し続ける。
    Endless,
    /// `n` 回返した後、途中までのサンプルを書いてから panic する。
    PanicAfter(usize),
    /// 何も返さず、待ち時間いっぱい待つ（読み取りが止まっている音源）。
    Silent,
}

/// 返したサンプル数を数える音源。
struct Counting {
    mode: Mode,
    produced: Arc<AtomicUsize>,
    reads: usize,
    stopped: bool,
}

impl Counting {
    fn push(&self, out: &mut Vec<f32>, samples: usize) {
        let start = self.produced.load(Ordering::Acquire);
        out.extend((start..start + samples).map(value));
        self.produced.fetch_add(samples, Ordering::AcqRel);
    }
}

impl Source for Counting {
    fn sample_rate(&self) -> u32 {
        RATE
    }
    fn channels(&self) -> u16 {
        CHANNELS
    }
    fn read(&mut self, out: &mut Vec<f32>, wait: Duration) -> SourceRead {
        if self.stopped {
            return SourceRead::Ended;
        }
        self.reads += 1;
        match self.mode {
            Mode::Silent => {
                std::thread::sleep(wait);
                return SourceRead::Ok;
            }
            Mode::PanicAfter(n) if self.reads > n => {
                // 書きかけのサンプル（半分の塊）を残して落ちる。
                self.push(out, CHUNK * usize::from(CHANNELS) / 2);
                panic!("試験: 音源の異常終了");
            }
            _ => {}
        }
        self.push(out, CHUNK * usize::from(CHANNELS));
        std::thread::sleep(Duration::from_millis(1));
        SourceRead::Ok
    }
    fn stop(&mut self) {
        self.stopped = true;
    }
}

struct Mic {
    mode: Mode,
    produced: Arc<AtomicUsize>,
}

impl Microphone for Mic {
    fn open(&self) -> Result<Box<dyn Source>, String> {
        Ok(Box::new(Counting {
            mode: self.mode,
            produced: Arc::clone(&self.produced),
            reads: 0,
            stopped: false,
        }))
    }
}

type DeliverySink = Box<dyn FnMut(Delivery) + Send>;

/// `finish` で Final を 1 件返す認識器。
struct OneFinal {
    sink: Mutex<Option<DeliverySink>>,
    finished: AtomicUsize,
}

impl Recognizer for OneFinal {
    fn new_session(&self) -> Result<(), String> {
        Ok(())
    }
    fn feed(&self, _samples: Vec<f32>) -> Result<(), String> {
        Ok(())
    }
    fn feed_live(&self, _samples: Vec<f32>) -> Result<(), String> {
        Ok(())
    }
    fn finish(&self) -> Result<(), String> {
        self.finished.fetch_add(1, Ordering::AcqRel);
        if let Some(sink) = self.sink.lock().unwrap().as_mut() {
            sink(Delivery::Event(AsrEvent {
                t0: 0.0,
                t1: 0.2,
                speech_t0: 0.0,
                speech_t1: 0.2,
                ..AsrEvent::new(EventKind::Final, "終了の試験")
            }));
        }
        Ok(())
    }
    fn cancel(&self) -> Result<(), String> {
        Ok(())
    }
}

struct Setup {
    handle: CoreHandle,
    rx: Receiver<CoreEvent>,
    produced: Arc<AtomicUsize>,
    recognizer: Arc<OneFinal>,
    dir: PathBuf,
}

fn setup(name: &str, mode: Mode) -> Setup {
    let dir = std::env::temp_dir().join(format!("app-core-shutdown-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let handle = CoreHandle::spawn(Core::new(
        TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    ));
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    let produced = Arc::new(AtomicUsize::new(0));
    let recognizer = Arc::new(OneFinal {
        sink: Mutex::new(Some(Box::new(handle.asr_sink()))),
        finished: AtomicUsize::new(0),
    });
    handle.attach(
        Services {
            recognizer: Some(Arc::clone(&recognizer) as Arc<dyn Recognizer>),
            microphone: Some(Arc::new(Mic {
                mode,
                produced: Arc::clone(&produced),
            })),
            recording_dir: Some(dir.clone()),
            emergency_dir: Some(dir.join("emergency")),
            ..Services::default()
        },
        EngineAvailability::Ready,
    );
    Setup {
        handle,
        rx,
        produced,
        recognizer,
        dir,
    }
}

/// 条件に合うイベントまで待ち、それまでに受け取ったイベントを（合ったものも含めて）返す。
fn wait_for(rx: &Receiver<CoreEvent>, pred: impl Fn(&CoreEvent) -> bool) -> Vec<CoreEvent> {
    let mut seen = Vec::new();
    loop {
        let event = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("イベントが届きません");
        let done = pred(&event);
        seen.push(event);
        if done {
            return seen;
        }
    }
}

fn wait_recording(
    rx: &Receiver<CoreEvent>,
    pred: impl Fn(&contract::StatusView) -> bool,
) -> Vec<CoreEvent> {
    wait_for(
        rx,
        |e| matches!(e, CoreEvent::StatusChanged { status } if pred(status)),
    )
}

/// アクターを終わらせる（止まらずに終わること）。終了までに届いたイベントを返す。
fn shut_down(handle: CoreHandle, rx: &Receiver<CoreEvent>) -> Vec<CoreEvent> {
    let (done_tx, done_rx) = mpsc::channel();
    std::thread::spawn(move || {
        drop(handle);
        let _ = done_tx.send(());
    });
    done_rx
        .recv_timeout(Duration::from_secs(20))
        .expect("終了が止まりました（デッドロック・永久待ち）");
    rx.try_iter().collect()
}

fn journal(dir: &Path) -> PathBuf {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|x| x == "jrn"))
        .expect("録音ファイルがある")
}

fn journal_samples(path: &Path) -> Vec<f32> {
    let file = std::fs::File::open(path).unwrap();
    let mut reader = audio::JournalReader::new(std::io::BufReader::new(file)).unwrap();
    let mut all = Vec::new();
    while let Some(block) = reader.next_block().unwrap() {
        all.extend(block);
    }
    all
}

/// 受け取った全てのサンプルが、順に 1 回ずつ録音ファイルにあり、占有印が外れている。
fn assert_all_audio_kept(dir: &Path, produced: &AtomicUsize) {
    let path = journal(dir);
    let samples = journal_samples(&path);
    let produced = produced.load(Ordering::Acquire);
    assert!(produced > 0, "音源が何も返していない");
    assert_eq!(
        samples.len(),
        produced,
        "受け取ったサンプル数と録音ファイルが違う"
    );
    for (i, sample) in samples.iter().enumerate() {
        assert!(
            sample.to_bits() == value(i).to_bits(),
            "{i} 番目のサンプルが違う（欠落・重複・順序の逆転）"
        );
    }
    assert!(
        !path.with_extension("active.json").exists(),
        "終了後も占有印が残っている"
    );
    // 未保存の末尾を退避していない（全て録音ファイルに入った）。
    let emergency = dir.join("emergency");
    let parts = std::fs::read_dir(&emergency).map_or(0, Iterator::count);
    assert_eq!(parts, 0, "退避が残っている");
}

fn finals(events: &[CoreEvent]) -> usize {
    events
        .iter()
        .filter(|e| matches!(e, CoreEvent::FinalCommitted { .. }))
        .count()
}
/// `SaveAs` の直後に Actor を破棄しても、保存ワーカーの完了を待ち、
/// Saved 通知を適用してから終了する（保存先を不完全なまま残さない）。
#[test]
fn shutdown_joins_inflight_project_save_and_applies_completion() {
    let Setup {
        handle, rx, dir, ..
    } = setup("save-shutdown", Mode::Silent);
    std::fs::create_dir_all(&dir).unwrap();
    let target = dir.join("shutdown-save.vdoc");
    assert_eq!(
        handle.execute(Command::SaveAs {
            path: target.to_string_lossy().into_owned(),
        }),
        CommandResult::Accepted
    );

    let events = shut_down(handle, &rx);
    let saved = events.iter().any(|event| {
        matches!(
            event,
            CoreEvent::Notice { code, .. } if code == "saved"
        )
    });
    assert!(
        saved,
        "shutdown drain must apply the queued Saved completion"
    );
    let reopened = vdoc::open(&target).expect("shutdown must wait for a valid .vdoc");
    assert_eq!(reopened.document.segments(), []);
    let _ = std::fs::remove_dir_all(dir);
}

/// 停止を受け付けた直後（停止スレッドの join の前）に終了しても、音声と Final を失わない。
#[test]
fn stop_then_immediate_shutdown_keeps_audio_and_final() {
    let Setup {
        handle,
        rx,
        produced,
        recognizer,
        dir,
    } = setup("stop-race", Mode::Endless);
    assert_eq!(
        handle.execute(Command::StartRecording),
        CommandResult::Accepted
    );
    wait_recording(&rx, |s| {
        s.recording.persisted_until.is_some_and(|p| p.0 > 0)
    });
    assert_eq!(
        handle.execute(Command::StopRecording),
        CommandResult::Accepted
    );
    let events = shut_down(handle, &rx);
    assert_eq!(finals(&events), 1, "受け付けた Final が 1 回だけ届く");
    assert_eq!(recognizer.finished.load(Ordering::Acquire), 1);
    assert_all_audio_kept(&dir, &produced);
    let _ = std::fs::remove_dir_all(dir);
}

/// 停止せずに終了しても（Drop の経路）、録音を止めて全ての音声と Final を残す。
#[test]
fn shutdown_while_recording_finalizes_and_releases_marker() {
    let Setup {
        handle,
        rx,
        produced,
        dir,
        ..
    } = setup("drop", Mode::Endless);
    assert_eq!(
        handle.execute(Command::StartRecording),
        CommandResult::Accepted
    );
    wait_recording(&rx, |s| {
        s.recording.persisted_until.is_some_and(|p| p.0 > 0)
    });
    let marker = journal(&dir).with_extension("active.json");
    assert!(marker.exists(), "録音中は占有印がある");
    let events = shut_down(handle, &rx);
    assert_eq!(finals(&events), 1);
    assert_all_audio_kept(&dir, &produced);
    let _ = std::fs::remove_dir_all(dir);
}

/// 停止を 2 回続けても、統合・通知・占有印の解放は 1 回だけで、音声は全て残る。
#[test]
fn double_stop_is_harmless() {
    let Setup {
        handle,
        rx,
        produced,
        recognizer,
        dir,
    } = setup("double-stop", Mode::Endless);
    assert_eq!(
        handle.execute(Command::StartRecording),
        CommandResult::Accepted
    );
    wait_recording(&rx, |s| {
        s.recording.persisted_until.is_some_and(|p| p.0 > 0)
    });
    assert_eq!(
        handle.execute(Command::StopRecording),
        CommandResult::Accepted
    );
    // 停止中の 2 回目は何もしないで受け付ける（停止スレッド・Final の確定を重ねない）。
    assert_eq!(
        handle.execute(Command::StopRecording),
        CommandResult::Accepted
    );
    let before_idle = wait_recording(&rx, |s| s.recording.state == RecordingState::Idle);
    // 止まった後の停止は、録音していないので受け付けない。
    assert!(matches!(
        handle.execute(Command::StopRecording),
        CommandResult::Rejected { .. }
    ));
    let events = shut_down(handle, &rx);
    // Final は全体で 1 回だけ。
    assert_eq!(finals(&before_idle) + finals(&events), 1);
    assert_eq!(recognizer.finished.load(Ordering::Acquire), 1);
    assert_all_audio_kept(&dir, &produced);
    let _ = std::fs::remove_dir_all(dir);
}

/// 音源が途中までのサンプルを書いて panic しても、そのサンプルまで録音ファイルに残り、
/// 録音は止まり、アクターは止まらずに次のコマンドに応え、終了で占有印を外す。
#[test]
fn source_panic_keeps_partial_audio_and_actor_stays_usable() {
    let Setup {
        handle,
        rx,
        produced,
        dir,
        ..
    } = setup("source-panic", Mode::PanicAfter(20));
    assert_eq!(
        handle.execute(Command::StartRecording),
        CommandResult::Accepted
    );
    wait_recording(&rx, |s| s.recording.state == RecordingState::Recording);
    wait_recording(&rx, |s| s.recording.state == RecordingState::Idle);
    // アクターは動いている（コマンドに応える）。録音した文書なので次の録音は受けない。
    assert!(matches!(
        handle.execute(Command::StartRecording),
        CommandResult::Rejected { .. }
    ));
    assert!(matches!(
        handle.execute(Command::StopRecording),
        CommandResult::Rejected { .. }
    ));
    let _ = shut_down(handle, &rx);
    assert_all_audio_kept(&dir, &produced);
    let _ = std::fs::remove_dir_all(dir);
}

/// Final を受け取る購読者が panic しても、他の購読者には届き、終了は止まらない。
#[test]
fn panicking_subscriber_does_not_block_final_delivery_or_shutdown() {
    let Setup {
        handle,
        rx,
        produced,
        dir,
        ..
    } = setup("sink-panic", Mode::Endless);
    handle.subscribe(Box::new(|e| {
        assert!(
            !matches!(e, CoreEvent::FinalCommitted { .. }),
            "試験: 受け取り口の異常終了"
        );
        true
    }));
    assert_eq!(
        handle.execute(Command::StartRecording),
        CommandResult::Accepted
    );
    wait_recording(&rx, |s| {
        s.recording.persisted_until.is_some_and(|p| p.0 > 0)
    });
    assert_eq!(
        handle.execute(Command::StopRecording),
        CommandResult::Accepted
    );
    let events = shut_down(handle, &rx);
    assert_eq!(finals(&events), 1);
    assert_all_audio_kept(&dir, &produced);
    let _ = std::fs::remove_dir_all(dir);
}

/// 音源の読み取りが何も返さず待っている間に終了しても、待ち時間で戻って終われる。
#[test]
fn shutdown_while_source_read_is_waiting_does_not_hang() {
    let Setup {
        handle, rx, dir, ..
    } = setup("silent", Mode::Silent);
    assert_eq!(
        handle.execute(Command::StartRecording),
        CommandResult::Accepted
    );
    wait_recording(&rx, |s| s.recording.state == RecordingState::Recording);
    let _ = shut_down(handle, &rx);
    let path = journal(&dir);
    assert_eq!(journal_samples(&path).len(), 0);
    assert!(!path.with_extension("active.json").exists());
    let _ = std::fs::remove_dir_all(dir);
}
