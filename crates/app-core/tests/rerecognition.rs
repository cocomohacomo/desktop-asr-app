//! 再認識（P3-02, 基本仕様 7章・16.2・16.8・16.18.3, ADR-0002 I-11〜I-13）。

use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app_core::{
    AudioTrack, Core, CoreHandle, EngineAvailability, RecognitionInput, Recognizer, Services,
};
use asr_adapter::{AsrEvent, Delivery, EventKind};
use contract::TextOp;
use contract::{
    AsrState, ChunkState, Command, CommandResult, CoreEvent, Id16, PlaybackMode,
    RecognitionLockState, RejectCode, SamplePos, TextPos, TextSpan,
};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

const RATE: u32 = 16_000;
const SEC: u64 = RATE as u64;

fn final_event(text: &str, t: (f64, f64)) -> AsrEvent {
    AsrEvent {
        t0: t.0,
        t1: t.1,
        speech_t0: t.0 + 0.1,
        speech_t1: t.1 - 0.1,
        ..AsrEvent::new(EventKind::Final, text)
    }
}

fn reject_code(result: &CommandResult) -> Option<RejectCode> {
    match result {
        CommandResult::Rejected { code, .. } => Some(*code),
        CommandResult::Accepted => None,
    }
}

fn id(value: impl std::fmt::Display) -> Id16 {
    Id16(value.to_string())
}

/// 10 秒の音声を認識し、2 秒ずつ 4 つの Chunk・Segment（0〜8 秒）がある Core。
fn recognized_core() -> Core {
    let mut core = Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    core.set_engine(EngineAvailability::Ready);
    let samples = vec![0.0_f32; RATE as usize * 10];
    core.import_audio(AudioTrack::from_16k_mono("/tmp/a.wav", samples.into()));
    let (job, _, _) = core.start_recognition().unwrap();
    for n in 0..4 {
        let t = f64::from(n) * 2.0;
        core.apply_delivery(Delivery::Event(final_event(
            &format!("元{n}"),
            (t, t + 2.0),
        )));
    }
    core.finish_job(job.id, None);
    assert_eq!(core.document().chunks().len(), 4);
    core
}

fn texts(core: &Core) -> Vec<String> {
    core.document()
        .segments()
        .iter()
        .map(|s| s.text().to_owned())
        .collect()
}

fn chunk_id(core: &Core, n: usize) -> Id16 {
    id(core.document().chunks()[n].id)
}

#[test]
fn 隣接chunkの再認識は3chunkを入力して結果で置き換えundoで戻る() {
    let mut core = recognized_core();
    let before = texts(&core);
    let (job, input, events) = core.request_rerecognition(&[chunk_id(&core, 1)]).unwrap();
    // 前（0〜2 秒）・対象（2〜4 秒）・後（4〜6 秒）だけを渡す。
    assert!(
        matches!(&input, RecognitionInput::Samples(s) if s.len() == 6 * RATE as usize),
        "{input:?}"
    );
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::RecognitionLockChanged { locks } if locks.len() == 1
            && locks[0].locked_segment_ids.len() == 3
            && locks[0].state == RecognitionLockState::Running)));
    assert_eq!(core.status().asr.stage.as_deref(), Some("再認識中"));
    let view = core.view();
    assert_eq!(view.locks.len(), 1);
    assert_eq!(view.segments.iter().filter(|s| s.locked).count(), 3);
    assert_eq!(
        view.chunks
            .iter()
            .filter(|c| c.state == ChunkState::Recognizing)
            .count(),
        3
    );

    // Partial・Final は完了まで表示しない。
    let revision = core.revision();
    assert_eq!(
        core.apply_delivery(Delivery::Partial(AsrEvent::new(EventKind::Partial, "途中")))
            .len(),
        0
    );
    // セッションの 0 秒 = 入力の先頭（原本の 0 秒）。
    core.apply_delivery(Delivery::Event(final_event("新A", (0.0, 3.0))));
    core.apply_delivery(Delivery::Event(final_event("新B", (3.0, 6.0))));
    assert_eq!(core.revision(), revision);
    assert_eq!(texts(&core), before);

    let events = core.finish_job(job.id, None);
    assert!(events.iter().any(
        |e| matches!(e, CoreEvent::FinalCommitted { segment_ids, .. } if segment_ids.len() == 2)
    ));
    assert_eq!(texts(&core), ["新A", "新B", "元3"]);
    let segment = &core.document().segments()[1];
    assert_eq!(
        (segment.range().start().0, segment.range().end().0),
        (3 * SEC + SEC / 10, 6 * SEC - SEC / 10)
    );
    assert_eq!(core.view().locks.len(), 0);
    assert!(core.view().segments.iter().all(|s| !s.locked));
    assert_eq!(core.status().asr.state, AsrState::Idle);
    // 3 つの新しい Chunk（0〜2, 2〜4, 4〜6）+ 範囲外の 6〜8。
    let chunks: Vec<(u64, u64)> = core
        .document()
        .chunks()
        .iter()
        .map(|c| (c.range.start().0 / SEC, c.range.end().0 / SEC))
        .collect();
    assert_eq!(chunks, [(0, 2), (2, 4), (4, 6), (6, 8)]);

    // 1 回の Undo で元に戻り、Redo で再び結果になる。
    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    assert_eq!(texts(&core), before);
    assert_eq!(core.execute(&Command::Redo).0, CommandResult::Accepted);
    assert_eq!(texts(&core), ["新A", "新B", "元3"]);
}

#[test]
fn 取り消しと失敗では元の本文を残す() {
    let mut core = recognized_core();
    let before = texts(&core);

    let (job, _, _) = core.request_rerecognition(&[chunk_id(&core, 0)]).unwrap();
    core.apply_delivery(Delivery::Event(final_event("新", (0.0, 1.0))));
    let (result, events) = core.cancel_job(&id(job.id));
    assert_eq!(result, CommandResult::Accepted);
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::RecognitionLockChanged { locks }
            if locks[0].state == RecognitionLockState::Cancelling)));
    let events = core.finish_job(job.id, None);
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::Notice { code, .. } if code == "reRecognitionCancelled")));
    assert_eq!(texts(&core), before);
    assert_eq!(core.view().locks.len(), 0);

    let (job, _, _) = core
        .rerecognize_range(SamplePos(SEC), SamplePos(3 * SEC))
        .unwrap();
    core.apply_delivery(Delivery::Event(final_event("新", (0.0, 1.0))));
    let events = core.finish_job(job.id, Some("壊れた".into()));
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::Notice { code, .. } if code == "reRecognitionFailed")));
    assert_eq!(texts(&core), before);
    // 失敗・取り消しは Undo 履歴に残らない。
    assert_eq!(
        reject_code(&core.execute(&Command::Undo).0),
        Some(RejectCode::InvariantViolation)
    );
}

#[test]
fn ロック中の範囲は編集も再生もできず範囲外はできる() {
    let mut core = recognized_core();
    let (job, _, _) = core.request_rerecognition(&[chunk_id(&core, 0)]).unwrap();
    // 範囲は 0〜4 秒（対象 0〜2・後 2〜4）。Segment 0, 1 がロック。
    let edit = |core: &mut Core, segment: usize| {
        let target = id(core.document().segments()[segment].id());
        core.execute(&Command::CommitSegmentEdit {
            base_doc_revision: core.revision(),
            ops: vec![TextOp::Replace {
                range: TextSpan {
                    start: TextPos {
                        segment_id: target.clone(),
                        offset: 0,
                    },
                    end: TextPos {
                        segment_id: target,
                        offset: 1,
                    },
                },
                text: "改".into(),
            }],
        })
        .0
    };
    assert_eq!(reject_code(&edit(&mut core, 0)), Some(RejectCode::Locked));
    assert_eq!(reject_code(&edit(&mut core, 1)), Some(RejectCode::Locked));
    assert_eq!(edit(&mut core, 3), CommandResult::Accepted);

    let locked = id(core.document().segments()[0].id());
    core.set_loop_segment(&locked);
    core.set_loop(contract::LoopMode::Segment);
    let (result, _, _) = core.set_playback_mode(PlaybackMode::Playing);
    assert_eq!(reject_code(&result), Some(RejectCode::Locked));
    let free = id(core.document().segments()[3].id());
    core.set_loop_segment(&free);
    let (result, _, _) = core.set_playback_mode(PlaybackMode::Playing);
    assert_eq!(result, CommandResult::Accepted);

    // 二重の開始は拒否。
    assert_eq!(
        reject_code(
            &core
                .request_rerecognition(&[chunk_id(&core, 3)])
                .unwrap_err()
        ),
        Some(RejectCode::Locked)
    );
    core.finish_job(job.id, None);
    // 範囲外の編集（Undo）は再認識後も残っている。
    assert_eq!(core.document().segments().last().unwrap().text(), "改3");
}

#[test]
fn ロック範囲に触れるundoは拒否する() {
    let mut core = recognized_core();
    let target = id(core.document().segments()[0].id());
    let result = core.execute(&Command::CommitSegmentEdit {
        base_doc_revision: core.revision(),
        ops: vec![TextOp::Insert {
            at: TextPos {
                segment_id: target,
                offset: 0,
            },
            text: "x".into(),
        }],
    });
    assert_eq!(result.0, CommandResult::Accepted);
    let (job, _, _) = core.request_rerecognition(&[chunk_id(&core, 0)]).unwrap();
    assert_eq!(
        reject_code(&core.execute(&Command::Undo).0),
        Some(RejectCode::Locked)
    );
    core.finish_job(job.id, Some("x".into()));
    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
}

#[test]
fn 隣接しないchunk_未知のchunk_空の範囲は拒否する() {
    let mut core = recognized_core();
    let err = core
        .request_rerecognition(&[chunk_id(&core, 0), chunk_id(&core, 2)])
        .unwrap_err();
    assert_eq!(reject_code(&err), Some(RejectCode::ChunksNotAdjacent));
    let err = core
        .request_rerecognition(&[Id16("0000000000000000".into())])
        .unwrap_err();
    assert_eq!(reject_code(&err), Some(RejectCode::InvariantViolation));
    let err = core
        .rerecognize_range(SamplePos(SEC), SamplePos(SEC))
        .unwrap_err();
    assert_eq!(reject_code(&err), Some(RejectCode::NoValidTime));
    let err = core
        .rerecognize_range(SamplePos(0), SamplePos(20 * SEC))
        .unwrap_err();
    assert_eq!(reject_code(&err), Some(RejectCode::NoValidTime));
    // 隣接する 2 つはまとめて再認識できる。
    assert!(
        core.request_rerecognition(&[chunk_id(&core, 2), chunk_id(&core, 1)])
            .is_ok()
    );
}

#[test]
fn 範囲指定の再認識は境界でchunkを分ける() {
    let mut core = recognized_core();
    // 3〜5 秒（Chunk 1 と 2 の途中）→ 前 2〜3、後 5〜6（どちらも 1 秒あるので広げない）。
    let (job, input, _) = core
        .rerecognize_range(SamplePos(3 * SEC), SamplePos(5 * SEC))
        .unwrap();
    assert!(matches!(&input, RecognitionInput::Samples(s) if s.len() == 4 * RATE as usize));
    core.apply_delivery(Delivery::Event(final_event("全部", (0.5, 7.5))));
    core.finish_job(job.id, None);
    let chunks: Vec<(u64, u64)> = core
        .document()
        .chunks()
        .iter()
        .map(|c| (c.range.start().0, c.range.end().0))
        .collect();
    assert_eq!(
        chunks,
        [
            (0, 2 * SEC),
            (2 * SEC, 3 * SEC),
            (3 * SEC, 5 * SEC),
            (5 * SEC, 6 * SEC),
            (6 * SEC, 8 * SEC)
        ]
    );
    // 入力（4 秒）の外へはみ出す時刻は入力の末尾で切る。
    assert_eq!(texts(&core), ["元0", "全部", "元3"]);
    let segment = &core.document().segments()[1];
    assert_eq!(
        (segment.range().start().0, segment.range().end().0),
        (2 * SEC + SEC * 6 / 10, 6 * SEC)
    );
}

#[test]
fn 既存のchunk境界を動かすと前と2つのchunkを作り直す() {
    let mut core = recognized_core();
    // Chunk 1（2〜4 秒）と 2（4〜6 秒）の境界を 3.5 秒へ。前は Chunk 0、入力は 0〜6 秒。
    let (job, input, _) = core
        .move_chunk_boundary(&chunk_id(&core, 1), SamplePos(7 * SEC / 2))
        .unwrap();
    assert!(matches!(&input, RecognitionInput::Samples(s) if s.len() == 6 * RATE as usize));
    core.apply_delivery(Delivery::Event(final_event("前", (0.2, 1.8))));
    core.apply_delivery(Delivery::Event(final_event("左", (2.2, 3.3))));
    core.apply_delivery(Delivery::Event(final_event("右", (3.7, 5.8))));
    core.finish_job(job.id, None);
    let chunks: Vec<(u64, u64)> = core
        .document()
        .chunks()
        .iter()
        .map(|c| (c.range.start().0, c.range.end().0))
        .collect();
    assert_eq!(
        chunks,
        [
            (0, 2 * SEC),
            (2 * SEC, 7 * SEC / 2),
            (7 * SEC / 2, 6 * SEC),
            (6 * SEC, 8 * SEC)
        ]
    );
    assert_eq!(texts(&core), ["前", "左", "右", "元3"]);
    // 1 つの Undo で元へ。
    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    assert_eq!(core.document().chunks().len(), 4);
    assert_eq!(texts(&core), ["元0", "元1", "元2", "元3"]);
}

#[test]
fn chunk境界の移動は短すぎる_隣が無い_動いていないものを拒否する() {
    let mut core = recognized_core();
    let short = core.move_chunk_boundary(&chunk_id(&core, 1), SamplePos(5 * SEC / 2));
    assert_eq!(
        reject_code(&short.unwrap_err()),
        Some(RejectCode::NoValidTime)
    );
    let last = core.move_chunk_boundary(&chunk_id(&core, 3), SamplePos(7 * SEC));
    assert_eq!(
        reject_code(&last.unwrap_err()),
        Some(RejectCode::ChunksNotAdjacent)
    );
    let same = core.move_chunk_boundary(&chunk_id(&core, 1), SamplePos(4 * SEC));
    assert_eq!(
        reject_code(&same.unwrap_err()),
        Some(RejectCode::NoValidTime)
    );
}

// ---- アクター経由 ----

type DeliverySink = Box<dyn FnMut(Delivery) + Send>;

/// 決まった入力の扱いを答え、`new_session` ごとに受けた指定を記録する認識器。
struct Moded {
    used: Mutex<&'static str>,
    next: Mutex<Option<String>>,
    sessions: Mutex<Vec<Option<String>>>,
    echo: Echo,
}

impl Recognizer for Moded {
    fn new_session(&self) -> Result<(), String> {
        let next = self.next.lock().unwrap().take();
        self.sessions.lock().unwrap().push(next);
        self.echo.new_session()
    }
    fn feed(&self, samples: Vec<f32>) -> Result<(), String> {
        self.echo.feed(samples)
    }
    fn input_mode_used(&self) -> Option<String> {
        Some((*self.used.lock().unwrap()).into())
    }
    fn set_next_input_mode(&self, mode: &str) {
        *self.next.lock().unwrap() = Some(mode.into());
    }
    fn finish(&self) -> Result<(), String> {
        self.echo.finish()
    }
    fn cancel(&self) -> Result<(), String> {
        Ok(())
    }
}

/// 自動判定は短い範囲では話し声が足りない。音声全体で決まった入力の扱いを再認識に使う。
#[test]
fn 再認識は音声全体で決まった入力の扱いを使う() {
    let mut core = Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    core.set_engine(EngineAvailability::Ready);
    let mut track = AudioTrack::from_16k_mono("/tmp/a.wav", vec![0.0; RATE as usize * 4].into());
    track.channels = 2;
    core.import_audio(track);
    let handle = CoreHandle::spawn(core);
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    let recognizer = Arc::new(Moded {
        used: Mutex::new("separate"),
        next: Mutex::default(),
        sessions: Mutex::default(),
        echo: Echo {
            fed: Mutex::new(0),
            sink: Mutex::new(Some(Box::new(handle.asr_sink()))),
        },
    });
    handle.attach(
        Services {
            recognizer: Some(Arc::clone(&recognizer) as Arc<dyn Recognizer>),
            ..Services::default()
        },
        EngineAvailability::Ready,
    );
    let idle = |e: &CoreEvent| {
        matches!(e, CoreEvent::StatusChanged { status }
            if status.asr.state == contract::AsrState::Idle)
    };
    assert_eq!(
        handle.execute(Command::StartRecognition),
        CommandResult::Accepted
    );
    wait_for(&rx, |e| matches!(e, CoreEvent::FinalCommitted { .. }));
    wait_for(&rx, idle);
    // 再認識の間に答える扱い（短くて判定できなかった mix）は、音声の扱いとして覚えない。
    *recognizer.used.lock().unwrap() = "mix";
    for _ in 0..2 {
        assert_eq!(
            handle.execute(Command::ReRecognizeRange {
                from: contract::SamplePos(SEC),
                to: contract::SamplePos(2 * SEC),
            }),
            CommandResult::Accepted
        );
        wait_for(
            &rx,
            |e| matches!(e, CoreEvent::Notice { code, .. } if code == "reRecognitionDone"),
        );
    }
    let separate = Some("separate".to_owned());
    assert_eq!(
        *recognizer.sessions.lock().unwrap(),
        [None, separate.clone(), separate]
    );
}

/// 受け取ったサンプル数を記録し、`finish` で 1 つの Final を返す認識器。
struct Echo {
    fed: Mutex<usize>,
    sink: Mutex<Option<DeliverySink>>,
}

impl Recognizer for Echo {
    fn new_session(&self) -> Result<(), String> {
        *self.fed.lock().unwrap() = 0;
        Ok(())
    }
    fn feed(&self, samples: Vec<f32>) -> Result<(), String> {
        *self.fed.lock().unwrap() += samples.len();
        Ok(())
    }
    fn finish(&self) -> Result<(), String> {
        let fed = u32::try_from(*self.fed.lock().unwrap()).unwrap();
        let seconds = f64::from(fed) / f64::from(RATE);
        if let Some(sink) = self.sink.lock().unwrap().as_mut() {
            sink(Delivery::Event(final_event("再", (0.0, seconds))));
        }
        Ok(())
    }
    fn cancel(&self) -> Result<(), String> {
        Ok(())
    }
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
fn アクターは範囲の音声だけを供給して置き換える() {
    let handle = CoreHandle::spawn(recognized_core());
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    let recognizer = Arc::new(Echo {
        fed: Mutex::new(0),
        sink: Mutex::new(Some(Box::new(handle.asr_sink()))),
    });
    handle.attach(
        Services {
            recognizer: Some(Arc::clone(&recognizer) as Arc<dyn Recognizer>),
            ..Services::default()
        },
        EngineAvailability::Ready,
    );
    let CoreEvent::DocumentSnapshot { document } =
        wait_for(&rx, |e| matches!(e, CoreEvent::DocumentSnapshot { .. }))
    else {
        unreachable!()
    };
    let target = document.chunks[3].id.clone();
    assert_eq!(
        handle.execute(Command::RequestReRecognition {
            chunk_ids: vec![target]
        }),
        CommandResult::Accepted
    );
    // ロックを外してから結果を確定する。
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::RecognitionLockChanged { locks } if locks.is_empty()),
    );
    wait_for(&rx, |e| matches!(e, CoreEvent::FinalCommitted { .. }));
    // 末尾の Chunk（6〜8 秒）: 前 4〜6、後 8〜10 → 6 秒分。
    assert_eq!(*recognizer.fed.lock().unwrap(), 6 * RATE as usize);
}

#[test]
fn chunk結合は結合と再認識を1つのundo単位にする() {
    let mut core = recognized_core();
    assert!(core.merge_rerecognizes());
    let (job, input, _) = core
        .merge_chunks_and_rerecognize(&[chunk_id(&core, 2), chunk_id(&core, 1)])
        .unwrap();
    // 前（0〜2）・結合した対象（2〜6）・後（6〜8）。
    assert!(
        matches!(&input, RecognitionInput::Samples(s) if s.len() == 8 * RATE as usize),
        "{input:?}"
    );
    core.apply_delivery(Delivery::Event(final_event("結合後", (2.0, 6.0))));
    let events = core.finish_job(job.id, None);
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::UndoStateChanged { undo_label: Some(label), .. } if label == "チャンク結合・再認識")));
    let chunks: Vec<(u64, u64)> = core
        .document()
        .chunks()
        .iter()
        .map(|c| (c.range.start().0 / SEC, c.range.end().0 / SEC))
        .collect();
    assert_eq!(chunks, [(0, 2), (2, 6), (6, 8)]);
    assert_eq!(texts(&core), ["結合後"]);
    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    assert_eq!(core.document().chunks().len(), 4);
    assert_eq!(texts(&core), ["元0", "元1", "元2", "元3"]);

    // 隣接していなければ拒否。音声認識が使えなければ構造だけの結合になる。
    assert_eq!(
        reject_code(
            &core
                .merge_chunks_and_rerecognize(&[chunk_id(&core, 0), chunk_id(&core, 2)])
                .unwrap_err()
        ),
        Some(RejectCode::ChunksNotAdjacent)
    );
    core.set_engine(EngineAvailability::Unavailable("試験".into()));
    assert!(!core.merge_rerecognizes());
}

/// `event` の Final への正文化。`choices` は同音語の候補（文字の位置, 長さ, 文）。
fn normalized(event: &AsrEvent, text: &str, choices: Option<&str>) -> Delivery {
    Delivery::Event(AsrEvent {
        kind: EventKind::Normalized,
        text: text.into(),
        correction_options: choices.map(str::to_owned),
        ..event.clone()
    })
}

/// 全体の文字起こしと同じく、再認識の本文も正文化の後の文になり、同音語の候補が付く。
#[test]
fn 再認識の本文にも正文化と同音語の候補が入る() {
    let mut core = recognized_core();
    let (job, _, _) = core.request_rerecognition(&[chunk_id(&core, 1)]).unwrap();
    let at = |event: AsrEvent, unix: f64| AsrEvent {
        t0_unix: unix,
        t1_unix: unix + 1.0,
        ..event
    };
    let first = at(
        AsrEvent {
            raw_text: Some("あのきしゃが来た".into()),
            char_times: (0..8).map(|n| 0.2 + f64::from(n) * 0.1).collect(),
            ..final_event("あの、きしゃが来た", (0.0, 3.0))
        },
        100.0,
    );
    let second = at(final_event("新B", (3.0, 6.0)), 103.0);
    for event in [&first, &second] {
        core.apply_delivery(Delivery::Event(event.clone()));
    }
    let choices = r#"{"choices":[{"at":0,"len":3,"options":[{"text":"記者"},{"text":"汽車"}]}]}"#;
    let events = core.apply_delivery(normalized(&first, "きしゃが来た。", Some(choices)));
    assert!(events.is_empty(), "完了まで見せない: {events:?}");

    core.finish_job(job.id, None);
    assert_eq!(texts(&core), ["きしゃが来た。", "新B", "元3"]);
    // 残った文字は時刻を保つ（文末の「。」だけ時刻なし）。
    let segment = &core.document().segments()[0];
    let timed: Vec<bool> = segment
        .chars()
        .iter()
        .map(|c| c.alignment.is_some())
        .collect();
    assert_eq!(timed, [true, true, true, true, true, true, false]);
    let shown: Vec<String> = core.view().segments[0]
        .suggestions
        .iter()
        .map(|s| s.replacement.clone())
        .collect();
    assert_eq!(shown, ["記者", "汽車"]);

    // 正文化も含めて 1 回の Undo で戻る。
    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    assert_eq!(texts(&core), ["元0", "元1", "元2", "元3"]);
}

#[test]
fn 再認識しても段落の始まりは同じ文字に残る() {
    let mut core = recognized_core();
    let ids: Vec<Id16> = core.view().segments.iter().map(|s| s.id.clone()).collect();
    let break_at = |segment: usize, offset| Command::BreakParagraph {
        base_doc_revision: 0,
        at: TextPos {
            segment_id: ids[segment].clone(),
            offset,
        },
        speakers: None,
    };
    // 元0 | ¶元1 | 元¶2 | 元3
    for (segment, offset) in [(1, 0), (2, 1)] {
        let mut command = break_at(segment, offset);
        if let Command::BreakParagraph {
            base_doc_revision, ..
        } = &mut command
        {
            *base_doc_revision = core.revision();
        }
        assert_eq!(core.execute(&command).0, CommandResult::Accepted);
    }
    let (job, _, _) = core.request_rerecognition(&[chunk_id(&core, 1)]).unwrap();
    core.apply_delivery(Delivery::Event(final_event("元0、元1", (0.0, 4.0))));
    core.apply_delivery(Delivery::Event(final_event("元2。", (4.0, 6.0))));
    core.finish_job(job.id, None);
    assert_eq!(texts(&core), ["元0、元1", "元2。", "元3"]);
    let segments = core.document().segments();
    assert_eq!(segments[0].paragraph_starts(), [3]);
    assert_eq!(segments[1].paragraph_starts(), [1]);
    assert!(segments.iter().all(|s| !s.marks().paragraph));
}
