//! 認識結果の反映（Adapter → Core）とアクターの供給・取り消し。

use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app_core::{
    AudioLoader, AudioTrack, Core, CoreHandle, EngineAvailability, Recognizer, Services,
};
use asr_adapter::{AsrEvent, Delivery, EventKind};
use contract::{AsrState, Command, CommandResult, CoreEvent, Id16, LiveEngineState, RejectCode};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TimePrecision, TranscriptDocument};

const RATE: u32 = 16_000;

fn empty_core() -> Core {
    Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    )
}

fn track(seconds: usize) -> AudioTrack {
    AudioTrack::from_16k_mono("/tmp/a.wav", vec![0.0_f32; RATE as usize * seconds].into())
}

fn final_event(text: &str, t: (f64, f64), speech: (f64, f64)) -> AsrEvent {
    AsrEvent {
        t0: t.0,
        t1: t.1,
        speech_t0: speech.0,
        speech_t1: speech.1,
        ..AsrEvent::new(EventKind::Final, text)
    }
}

fn ready_core() -> Core {
    let mut core = empty_core();
    core.set_engine(EngineAvailability::Ready);
    let (result, _) = core.import_audio(track(10));
    assert_eq!(result, CommandResult::Accepted);
    core
}

fn reject_code(result: &CommandResult) -> Option<RejectCode> {
    match result {
        CommandResult::Rejected { code, .. } => Some(*code),
        CommandResult::Accepted => None,
    }
}

#[test]
fn recognition_needs_engine_and_audio() {
    let mut core = empty_core();
    let err = core.start_recognition().unwrap_err();
    assert_eq!(reject_code(&err), Some(RejectCode::FeatureUnavailable));

    core.set_engine(EngineAvailability::Preparing);
    let err = core.start_recognition().unwrap_err();
    assert_eq!(reject_code(&err), Some(RejectCode::NoTargetSegment));

    core.import_audio(track(1));
    let (job, samples, _) = core.start_recognition().unwrap();
    assert!(matches!(&samples, app_core::RecognitionInput::Samples(s) if s.len() == RATE as usize));
    assert_eq!(core.status().asr.state, AsrState::Running);
    // 実行中は二重開始も音声の差し替えもできない。
    assert_eq!(
        reject_code(&core.start_recognition().unwrap_err()),
        Some(RejectCode::Locked)
    );
    assert_eq!(
        reject_code(&core.import_audio(track(1)).0),
        Some(RejectCode::Locked)
    );
    core.finish_job(job.id, None);
    assert_eq!(core.status().asr.state, AsrState::Idle);
}

#[test]
fn partial_and_final_become_segments() {
    let mut core = ready_core();
    let (job, _, _) = core.start_recognition().unwrap();

    let events = core.apply_delivery(Delivery::Partial(AsrEvent::new(EventKind::Partial, "うん")));
    assert!(
        matches!(&events[..], [CoreEvent::PartialUpdated { partial }]
        if partial.text == "うん" && partial.job_id == Id16(job.id.to_string()))
    );

    let mut event = final_event("うん。今月1日。", (0.9, 3.1), (1.0, 3.0));
    event.raw_text = Some("うん今月一日".into());
    event.char_times = vec![1.0, 1.25, 1.5, 1.75, 2.0, 2.25];
    event.speaker = Some("spk0".into());
    let events = core.apply_delivery(Delivery::Event(event));

    assert!(matches!(
        events.first(),
        Some(CoreEvent::PartialCleared { .. })
    ));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::DocumentPatch { .. }))
    );
    let Some(CoreEvent::FinalCommitted {
        doc_revision,
        segment_ids,
    }) = events.last()
    else {
        panic!("FinalCommitted が無い: {events:?}");
    };
    assert_eq!(*doc_revision, core.revision());
    assert_eq!(segment_ids.len(), 1);

    let document = core.document();
    let chunk = &document.chunks()[0];
    assert_eq!(
        (chunk.range.start().0, chunk.range.end().0),
        (14_400, 49_600)
    );
    let segment = &document.segments()[0];
    assert_eq!(segment.text(), "うん。今月1日。");
    assert_eq!(segment.precision(), TimePrecision::Segment);
    assert_eq!(
        (segment.range().start().0, segment.range().end().0),
        (16_000, 48_000)
    );
    let starts: Vec<Option<u64>> = segment
        .chars()
        .iter()
        .map(|c| c.alignment.map(|a| a.start.0))
        .collect();
    assert_eq!(
        starts,
        [
            Some(16_000),
            Some(20_000),
            None,
            Some(24_000),
            Some(28_000),
            None,
            Some(36_000),
            None
        ]
    );
    // 話者ラベルは文書の話者として登録される。
    assert_eq!(core.speakers().len(), 1);
    assert_eq!(core.speakers()[0].name, "話者1");
    assert!(
        segment
            .chars()
            .iter()
            .all(|c| c.speaker == Some(core.speakers()[0].id))
    );
    // ASR の確定は Undo の単位ではない。
    let (undo, _) = core.execute(&Command::Undo);
    assert!(reject_code(&undo).is_some());
    assert_eq!(core.document().segments().len(), 1);
}

#[test]
fn chunks_do_not_overlap_and_missing_speech_falls_back_to_chunk() {
    let mut core = ready_core();
    core.start_recognition().unwrap();
    core.apply_delivery(Delivery::Event(final_event(
        "一つ目",
        (0.0, 2.0),
        (0.2, 1.8),
    )));
    // 前の Chunk と重なる開始は前の終わりへ寄せ、発話区間が無ければ Chunk 精度になる。
    core.apply_delivery(Delivery::Event(final_event(
        "二つ目",
        (1.5, 4.0),
        (0.0, 0.0),
    )));
    let document = core.document();
    let second = &document.chunks()[1];
    assert_eq!(
        (second.range.start().0, second.range.end().0),
        (32_000, 64_000)
    );
    let segment = &document.segments()[1];
    assert_eq!(segment.precision(), TimePrecision::ChunkFallback);
    assert_eq!(segment.range(), second.range);
}

#[test]
fn final_without_time_is_reported_not_committed() {
    let mut core = ready_core();
    core.start_recognition().unwrap();
    let revision = core.revision();
    let events = core.apply_delivery(Delivery::Event(final_event(
        "外",
        (20.0, 21.0),
        (20.0, 21.0),
    )));
    assert!(matches!(&events[..], [CoreEvent::Notice { code, .. }] if code == "asrFinalNoTime"));
    assert_eq!(core.revision(), revision);
}

#[test]
fn cancelled_job_drops_later_results() {
    let mut core = ready_core();
    let (job, _, _) = core.start_recognition().unwrap();
    let (result, _) = core.cancel_job(&Id16(job.id.to_string()));
    assert_eq!(result, CommandResult::Accepted);
    assert_eq!(core.status().asr.state, AsrState::Cancelling);
    let revision = core.revision();
    let events = core.apply_delivery(Delivery::Event(final_event("遅い", (0.0, 1.0), (0.0, 1.0))));
    assert_eq!(events.len(), 0);
    assert_eq!(core.revision(), revision);
    core.finish_job(job.id, None);
    assert_eq!(core.status().asr.state, AsrState::Idle);
}

#[test]
fn engine_state_is_reported() {
    let mut core = empty_core();
    core.set_engine(EngineAvailability::Preparing);
    assert_eq!(core.status().engines.live, LiveEngineState::Preparing);
    core.apply_delivery(Delivery::Failed(asr_adapter::AsrError::Stopped));
    assert_eq!(core.status().engines.live, LiveEngineState::Error);
}

// ---- アクター経由 ----

type DeliverySink = Box<dyn FnMut(Delivery) + Send>;

/// 受け取った音声を記録し、`finish` で決まった Final を返す認識器。
struct MockRecognizer {
    fed: Mutex<usize>,
    sink: Mutex<Option<DeliverySink>>,
}

impl Recognizer for MockRecognizer {
    fn new_session(&self) -> Result<(), String> {
        Ok(())
    }
    fn feed(&self, samples: Vec<f32>) -> Result<(), String> {
        *self.fed.lock().unwrap() += samples.len();
        Ok(())
    }
    fn finish(&self) -> Result<(), String> {
        if let Some(sink) = self.sink.lock().unwrap().as_mut() {
            sink(Delivery::Event(final_event(
                "こんにちは",
                (0.0, 1.0),
                (0.1, 0.9),
            )));
        }
        Ok(())
    }
    fn cancel(&self) -> Result<(), String> {
        Ok(())
    }
}

struct MockLoader;

impl AudioLoader for MockLoader {
    fn load(&self, path: &str) -> Result<AudioTrack, String> {
        if path == "a.wav" {
            Ok(track(3))
        } else {
            Err("対応していない形式です。".into())
        }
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
            .recv_timeout(Duration::from_secs(5))
            .expect("イベントが届きません");
        if pred(&event) {
            return event;
        }
    }
}

#[test]
fn actor_imports_feeds_and_commits() {
    let handle = CoreHandle::spawn(empty_core());
    let rx = subscribe(&handle);
    let recognizer = Arc::new(MockRecognizer {
        fed: Mutex::new(0),
        sink: Mutex::new(Some(Box::new(handle.asr_sink()))),
    });
    // 取り付け前は機能なしで拒否する。
    assert_eq!(
        reject_code(&handle.execute(Command::StartRecognition)),
        Some(RejectCode::FeatureUnavailable)
    );
    handle.attach(
        Services {
            recognizer: Some(Arc::clone(&recognizer) as Arc<dyn Recognizer>),
            loader: Some(Arc::new(MockLoader)),
            ..Services::default()
        },
        EngineAvailability::Ready,
    );
    assert_eq!(
        reject_code(&handle.execute(Command::ImportAudio {
            path: "x.mp4".into()
        })),
        Some(RejectCode::FeatureUnavailable)
    );
    assert_eq!(
        handle.execute(Command::ImportAudio {
            path: "a.wav".into()
        }),
        CommandResult::Accepted
    );
    assert_eq!(
        handle.execute(Command::StartRecognition),
        CommandResult::Accepted
    );
    wait_for(&rx, |e| matches!(e, CoreEvent::FinalCommitted { .. }));
    // 供給スレッドの終了で Idle に戻る。
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::StatusChanged { status } if status.asr.state == AsrState::Idle),
    );
    assert_eq!(*recognizer.fed.lock().unwrap(), RATE as usize * 3);
    // 認識済みの音声を丸ごとやり直すと重複するので受けない（再認識は Chunk 単位）。
    assert_eq!(
        reject_code(&handle.execute(Command::StartRecognition)),
        Some(RejectCode::Locked)
    );
    // 認識器がアクターへの送信口を持っていても止まれる。
    drop(handle);
}
