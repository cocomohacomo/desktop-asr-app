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
    core.set_live_partials(true);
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

fn on_channel(channel: i32, speaker: &str, event: AsrEvent) -> AsrEvent {
    AsrEvent {
        channel,
        speaker: Some(speaker.into()),
        ..event
    }
}

fn texts(core: &Core) -> Vec<&str> {
    core.document()
        .segments()
        .iter()
        .map(|s| s.text())
        .collect()
}

/// 別のチャンネルの同時発話は、届いた順にかかわらず、それぞれの時刻のまま開始の順に並ぶ。
#[test]
fn simultaneous_channels_keep_their_own_time_and_start_order() {
    let mut core = ready_core();
    core.start_recognition().unwrap();
    for event in [
        on_channel(1, "ch_1", final_event("相づち", (2.5, 4.0), (3.0, 3.5))),
        on_channel(0, "ch_0", final_event("長い話", (0.5, 6.5), (1.0, 6.0))),
        on_channel(1, "ch_1", final_event("返事", (4.5, 5.5), (4.8, 5.2))),
        on_channel(0, "ch_0", final_event("次の話", (6.5, 8.0), (6.6, 7.9))),
    ] {
        let events = core.apply_delivery(Delivery::Event(event));
        assert!(
            matches!(events.last(), Some(CoreEvent::FinalCommitted { .. })),
            "{events:?}"
        );
    }
    assert_eq!(texts(&core), ["長い話", "相づち", "返事", "次の話"]);
    let document = core.document();
    let starts: Vec<u64> = document
        .segments()
        .iter()
        .map(|s| s.range().start().0)
        .collect();
    assert_eq!(starts, [16_000, 48_000, 76_800, 105_600]);
    assert!(
        document
            .chunks()
            .windows(2)
            .all(|w| w[0].range.end() <= w[1].range.start())
    );
}

/// 先に届いた発話の手前にだけある短い発話も、時間を失わない（隙間に Chunk を作る）。
#[test]
fn a_late_final_before_the_known_chunks_gets_its_own_chunk() {
    let mut core = ready_core();
    core.start_recognition().unwrap();
    core.apply_delivery(Delivery::Event(on_channel(
        1,
        "ch_1",
        final_event("後の話", (5.0, 7.0), (5.2, 6.8)),
    )));
    core.apply_delivery(Delivery::Event(on_channel(
        0,
        "ch_0",
        final_event("先の話", (1.0, 3.0), (1.2, 2.8)),
    )));
    assert_eq!(texts(&core), ["先の話", "後の話"]);
    assert_eq!(core.document().chunks().len(), 2);
}

/// 同時発話の Final が間に入った後でも、前の発話の正文化は元に戻せる。
#[test]
fn automatic_text_can_be_undone_after_a_final_was_inserted_before_it() {
    let mut core = ready_core();
    core.start_recognition().unwrap();
    let late = on_channel(1, "ch_1", final_event("はい", (3.0, 4.0), (3.0, 4.0)));
    core.apply_delivery(Delivery::Event(late.clone()));
    core.apply_delivery(Delivery::Event(AsrEvent {
        kind: EventKind::Normalized,
        text: "はい。".into(),
        ..late
    }));
    assert_eq!(texts(&core), ["はい。"]);
    core.apply_delivery(Delivery::Event(on_channel(
        0,
        "ch_0",
        final_event("長い話", (1.0, 5.0), (1.0, 5.0)),
    )));
    assert_eq!(texts(&core), ["長い話", "はい。"]);
    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    assert_eq!(texts(&core), ["長い話", "はい"]);
    assert_eq!(core.execute(&Command::Redo).0, CommandResult::Accepted);
    assert_eq!(texts(&core), ["長い話", "はい。"]);
}

/// 正文化が本文を替えたときも、同音語の候補がその場で画面に届き、離れた文字の時刻も残る。
#[test]
fn homophones_reach_the_view_together_with_the_replaced_text() {
    let mut core = ready_core();
    core.start_recognition().unwrap();
    let spoken = AsrEvent {
        raw_text: Some("あのきしゃが来た".into()),
        char_times: (0..8).map(|n| 1.2 + f64::from(n) * 0.1).collect(),
        ..final_event("あの、きしゃが来た", (1.0, 3.0), (1.0, 3.0))
    };
    core.apply_delivery(Delivery::Event(spoken.clone()));
    let choices = r#"{"choices":[{"at":0,"len":3,"options":[{"text":"記者"},{"text":"汽車"}]}]}"#;
    core.apply_delivery(Delivery::Event(AsrEvent {
        kind: EventKind::Normalized,
        text: "きしゃが来た。".into(),
        correction_options: Some(choices.into()),
        ..spoken
    }));
    assert_eq!(texts(&core), ["きしゃが来た。"]);
    assert_eq!(core.view().segments[0].suggestions.len(), 2);
    let timed = core.document().segments()[0].chars().iter();
    assert_eq!(timed.filter(|c| c.alignment.is_some()).count(), 6);
}

/// 認識経過表示: 既定では途中の文字を出さず、確定した本文だけが入る。途中で切ると出ていた文字も消える。
#[test]
fn partials_are_hidden_by_default_and_cleared_when_turned_off() {
    let mut core = ready_core();
    core.start_recognition().unwrap();
    let partial = || Delivery::Partial(AsrEvent::new(EventKind::Partial, "うん"));
    assert!(!core.live_partials());
    assert_eq!(core.apply_delivery(partial()), Vec::new());

    assert_eq!(core.set_live_partials(true).1, Vec::new());
    assert!(matches!(
        &core.apply_delivery(partial())[..],
        [CoreEvent::PartialUpdated { .. }]
    ));
    assert!(matches!(
        &core.set_live_partials(false).1[..],
        [CoreEvent::PartialCleared { .. }]
    ));
    // 切る前に計算された分が後から届いても出さない。
    assert_eq!(core.apply_delivery(partial()), Vec::new());

    let events = core.apply_delivery(Delivery::Event(final_event(
        "うん。",
        (0.9, 2.0),
        (1.0, 2.0),
    )));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::FinalCommitted { .. }))
    );
}

#[test]
fn partials_are_shown_per_channel() {
    let mut core = ready_core();
    core.set_live_partials(true);
    core.start_recognition().unwrap();
    let partial = |channel, text: &str| {
        Delivery::Partial(AsrEvent {
            channel,
            ..AsrEvent::new(EventKind::Partial, text)
        })
    };
    let shown = |events: &[CoreEvent]| match events.first() {
        Some(CoreEvent::PartialUpdated { partial }) => {
            Some((partial.text.clone(), partial.others.clone()))
        }
        _ => None,
    };
    core.apply_delivery(partial(1, "はい"));
    let events = core.apply_delivery(partial(0, "それで"));
    assert_eq!(shown(&events), Some(("それで".into(), vec!["はい".into()])));
    // 片方が確定しても、話し続けているほうの途中結果は残る。
    let events = core.apply_delivery(Delivery::Event(on_channel(
        1,
        "ch_1",
        final_event("はい。", (1.0, 2.0), (1.0, 2.0)),
    )));
    assert_eq!(shown(&events), Some(("それで".into(), vec![])));
    let events = core.apply_delivery(partial(0, ""));
    assert!(matches!(&events[..], [CoreEvent::PartialCleared { .. }]));
}

fn relabel(speaker: &str, (index, count): (i32, i32), t: (f64, f64)) -> Delivery {
    Delivery::Event(AsrEvent {
        t0: t.0,
        t1: t.1,
        speaker: Some(speaker.into()),
        turn_index: index,
        speaker_count: count,
        ..AsrEvent::new(EventKind::Relabel, "")
    })
}

fn speaker_names(core: &Core) -> Vec<String> {
    core.document()
        .segments()
        .iter()
        .map(|s| {
            let id = s.chars()[0].speaker.unwrap();
            let entry = core.speakers().iter().find(|e| e.id == id).unwrap();
            entry.name.clone()
        })
        .collect()
}

/// 登録した人の最初の発話が短いなどで名前の無いまま届いても、後から名前が届いたら付ける。
#[test]
fn an_enrolled_name_that_arrives_late_replaces_the_number() {
    let heard = |text: &str, t: (f64, f64), name: Option<&str>| {
        let mut event = on_channel(0, "p_01", final_event(text, t, t));
        event.speaker_name = name.map(str::to_owned);
        Delivery::Event(event)
    };
    let mut core = ready_core();
    core.start_recognition().unwrap();
    core.apply_delivery(heard("はい", (0.0, 1.0), None));
    assert_eq!(speaker_names(&core), ["話者1"]);
    let events = core.apply_delivery(heard("山田です", (1.0, 2.0), Some("山田")));
    assert_eq!(speaker_names(&core), ["山田", "山田"]);
    assert!(events.iter().any(|e| matches!(
        e,
        CoreEvent::DocumentPatch { patch } if patch.speakers.as_ref().is_some_and(|s| s[0].name == "山田")
    )));

    // 利用者が付けた名前は替えない。
    let mut core = ready_core();
    core.start_recognition().unwrap();
    core.apply_delivery(heard("はい", (0.0, 1.0), None));
    let speaker_id = Id16(core.speakers()[0].id.to_string());
    let rename = Command::RenameSpeaker {
        speaker_id,
        name: "司会".into(),
    };
    assert_eq!(core.execute(&rename).0, CommandResult::Accepted);
    core.apply_delivery(heard("山田です", (1.0, 2.0), Some("山田")));
    assert_eq!(speaker_names(&core), ["司会", "司会"]);
}

/// 付け直しはまとまりの最後で 1 回の Undo 単位として反映し、使われなくなった話者も外す。
#[test]
fn relabels_fix_speakers_as_one_undo_step() {
    let mut core = ready_core();
    core.start_recognition().unwrap();
    for (label, text, t) in [
        ("spk_0", "一", (0.0, 1.0)),
        ("spk_1", "二", (1.0, 2.0)),
        ("spk_1", "三", (2.0, 3.0)),
    ] {
        core.apply_delivery(Delivery::Event(on_channel(
            0,
            label,
            final_event(text, t, t),
        )));
    }
    assert_eq!(speaker_names(&core), ["話者1", "話者2", "話者2"]);
    let events = core.apply_delivery(relabel("spk_0", (0, 2), (1.0, 2.0)));
    assert_eq!(events, [], "まとまりの途中では反映しない");
    core.apply_delivery(relabel("spk_0", (1, 2), (2.0, 3.0)));
    assert_eq!(speaker_names(&core), ["話者1", "話者1", "話者1"]);
    assert_eq!(core.speakers().len(), 1);

    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    assert_eq!(speaker_names(&core), ["話者1", "話者2", "話者2"]);
    assert_eq!(core.execute(&Command::Redo).0, CommandResult::Accepted);
    assert_eq!(speaker_names(&core), ["話者1", "話者1", "話者1"]);
}

/// 確認済みの発話と、利用者が話者を変えた発話は付け直さない。
#[test]
fn relabels_leave_reviewed_and_reassigned_segments_alone() {
    let mut core = ready_core();
    core.start_recognition().unwrap();
    for (label, text, t) in [
        ("spk_0", "一", (0.0, 1.0)),
        ("spk_1", "二", (1.0, 2.0)),
        ("spk_1", "三", (2.0, 3.0)),
    ] {
        core.apply_delivery(Delivery::Event(on_channel(
            0,
            label,
            final_event(text, t, t),
        )));
    }
    let id = |i: usize| Id16(core.document().segments()[i].id().to_string());
    let (second, third) = (id(1), id(2));
    let reviewed = Command::SetSegmentsReviewed {
        base_doc_revision: core.revision(),
        segment_ids: vec![second],
        reviewed: true,
    };
    assert_eq!(core.execute(&reviewed).0, CommandResult::Accepted);
    let (result, _) = core.execute(&Command::CreateSpeaker {
        name: "田中".into(),
    });
    assert_eq!(result, CommandResult::Accepted);
    let tanaka = core.speakers().last().unwrap().id;
    let assign = Command::AssignSpeaker {
        base_doc_revision: core.revision(),
        target: contract::AssignSpeakerTarget::Segments {
            segment_ids: vec![third],
        },
        speaker_id: Some(Id16(tanaka.to_string())),
    };
    assert_eq!(core.execute(&assign).0, CommandResult::Accepted);

    core.apply_delivery(relabel("spk_0", (0, 1), (1.0, 3.0)));
    assert_eq!(speaker_names(&core), ["話者1", "話者2", "田中"]);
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

fn profile(id: &str, name: &str) -> contract::VoiceprintProfileView {
    contract::VoiceprintProfileView {
        id: id.into(),
        display_name: name.into(),
        samples: 1,
        seconds: 3.0,
        active: true,
    }
}

#[test]
fn known_speakers_limit_identified_labels() {
    let mut core = ready_core();
    core.voiceprint_finished(&app_core::VoiceprintDone {
        op: app_core::VoiceprintOp::Refresh,
        outcome: Ok(0),
        status: Ok(()),
        profiles: Ok(vec![profile("spk_a", "山田"), profile("spk_b", "佐藤")]),
        auto_backup: None,
        backups: None,
    });
    // 声紋ストアにいない人・重複は拒否する。
    let (result, _) = core.execute(&Command::SetProjectKnownSpeakers {
        profile_ids: Some(vec!["nobody".into()]),
    });
    assert_eq!(reject_code(&result), Some(RejectCode::UnknownVoiceprint));
    let (result, _) = core.execute(&Command::SetProjectKnownSpeakers {
        profile_ids: Some(vec!["spk_a".into(), "spk_a".into()]),
    });
    assert_eq!(reject_code(&result), Some(RejectCode::InvalidSetting));
    let (result, _) = core.execute(&Command::SetProjectKnownSpeakers {
        profile_ids: Some(vec!["spk_a".into()]),
    });
    assert_eq!(result, CommandResult::Accepted);
    // 設定の変更はアクターがまとめて知らせる。
    let known = core
        .take_settings_changes()
        .iter()
        .find_map(|e| match e {
            CoreEvent::AsrSettingsChanged { settings } => settings.known_speakers.clone(),
            _ => None,
        })
        .expect("既知話者が知らされる");
    assert_eq!(known.len(), 1);
    assert_eq!((known[0].name.as_str(), known[0].available), ("山田", true));

    let (job, _, _) = core.start_recognition().unwrap();
    let identified = |text: &str, t: (f64, f64), label: &str| {
        let mut event = final_event(text, t, t);
        event.speaker = Some(label.into());
        event.speaker_status = Some("identified".into());
        event
    };
    core.apply_delivery(Delivery::Event(identified("はい", (1.0, 2.0), "spk_a")));
    // 限定外の人と識別された発話は話者を付けない（強制的に割り当てない）。
    core.apply_delivery(Delivery::Event(identified("いいえ", (3.0, 4.0), "spk_b")));
    // 識別されていない（クラスタの）ラベルはそのまま使う。
    let mut cluster = final_event("そう", (5.0, 6.0), (5.0, 6.0));
    cluster.speaker = Some("spk0".into());
    core.apply_delivery(Delivery::Event(cluster));
    core.finish_job(job.id, None);

    let speakers = core.speakers();
    assert_eq!(speakers.len(), 2);
    let segments = core.document().segments();
    let speaker_of = |text: &str| {
        segments
            .iter()
            .find(|s| s.text().contains(text))
            .unwrap_or_else(|| panic!("{text} が無い"))
            .chars()[0]
            .speaker
    };
    assert_eq!(speaker_of("はい"), Some(speakers[0].id));
    assert_eq!(speaker_of("いいえ"), None);
    assert_eq!(speaker_of("そう"), Some(speakers[1].id));

    // 限定を外すと既知話者は無くなる。
    let (result, _) = core.execute(&Command::SetProjectKnownSpeakers { profile_ids: None });
    assert_eq!(result, CommandResult::Accepted);
}

/// AT-024: システム時計が変わっても（確定の壁時計の時刻が戻っても）、文書の時間は音声の位置で決まる。
#[test]
fn system_clock_change_does_not_move_sample_positions() {
    let mut core = ready_core();
    core.start_recognition().unwrap();
    // 2 件目で時計が 1 時間戻った。
    for (text, t, unix) in [("一", 1.0, 1_700_000_000.0), ("二", 3.0, 1_699_996_402.0)] {
        core.apply_delivery(Delivery::Event(AsrEvent {
            t0_unix: unix,
            t1_unix: unix + 1.0,
            ..final_event(text, (t, t + 1.0), (t, t + 1.0))
        }));
    }
    let starts: Vec<u64> = core
        .document()
        .segments()
        .iter()
        .map(|s| s.range().start().0)
        .collect();
    assert_eq!(starts, vec![u64::from(RATE), 3 * u64::from(RATE)]);
}

/// Web会議のマイクの話者は 1 人に決まる。声が似ていても、付け直しでも、PC の音の話者と混ざらない。
#[test]
fn meeting_microphone_is_always_its_own_speaker() {
    let mut core = ready_core();
    core.start_recognition().unwrap();
    let microphone = asr_adapter::MICROPHONE_SPEAKER;
    for event in [
        on_channel(
            0,
            microphone,
            final_event("始めます", (0.0, 1.0), (0.0, 1.0)),
        ),
        on_channel(1, "spk_0", final_event("はい", (1.0, 2.0), (1.0, 2.0))),
        on_channel(0, microphone, final_event("では", (2.0, 4.0), (2.0, 4.0))),
        on_channel(1, "spk_0", final_event("ええ", (2.1, 3.9), (2.1, 3.9))),
    ] {
        core.apply_delivery(Delivery::Event(event));
    }
    let names = |core: &Core| -> Vec<(String, String)> {
        let speakers = &core.view().speakers;
        core.document()
            .segments()
            .iter()
            .map(|s| {
                let id = s.chars()[0].speaker.unwrap().to_string();
                let speaker = speakers.iter().find(|v| v.id.0 == id).unwrap();
                (s.text().to_owned(), speaker.name.clone())
            })
            .collect()
    };
    let expected = |last: &str| {
        [
            ("始めます", "マイク"),
            ("はい", "話者1"),
            ("では", "マイク"),
            ("ええ", last),
        ]
        .map(|(text, name)| (text.to_owned(), name.to_owned()))
    };
    assert_eq!(names(&core), expected("話者1"));
    // 声で見直した結果: マイクの発話の分は使わず、同時に話していた PC の音の側にも当てない。
    core.apply_delivery(relabel("spk_3", (0, 3), (0.0, 1.0)));
    core.apply_delivery(relabel("spk_3", (1, 3), (2.0, 4.0)));
    core.apply_delivery(relabel("spk_1", (2, 3), (2.1, 3.9)));
    assert_eq!(names(&core), expected("話者2"));
}
