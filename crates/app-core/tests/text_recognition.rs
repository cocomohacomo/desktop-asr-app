//! 分けた発話・選んだ範囲の再認識（ADR-0002 I-16〜I-21）。

use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use app_core::{
    AudioTrack, Core, CoreHandle, EngineAvailability, RecognitionInput, Recognizer, Services,
};
use asr_adapter::{AsrEvent, Delivery, EventKind};
use contract::{
    AsrState, ChunkEdge, Command, CommandResult, CoreEvent, Id16, RejectCode, SamplePos, TextOp,
    TextPos,
};
use domain::testing::SequentialIdSource;
use domain::{JobId, SampleRate, TranscriptDocument};

const RATE: u32 = 16_000;

/// 文字ごとの時刻が 0.2 秒おきに付く Final（`start` 秒から）。
fn spoken(text: &str, start: f64) -> AsrEvent {
    let count = text.chars().count();
    let at = |i: usize| start + 0.2 * f64::from(u32::try_from(i).unwrap());
    AsrEvent {
        t0: start,
        t1: at(count),
        speech_t0: start,
        speech_t1: at(count),
        raw_text: Some(text.into()),
        char_times: (0..count).map(at).collect(),
        ..AsrEvent::new(EventKind::Final, text)
    }
}

/// 0 秒から「あいうえおかきくけこ」、2 秒から「さしすせそたちつてと」（1 文字 0.2 秒）。
fn core() -> Core {
    let mut core = Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    core.set_engine(EngineAvailability::Ready);
    let samples = vec![0.0_f32; RATE as usize * 4];
    core.import_audio(AudioTrack::from_16k_mono("/tmp/a.wav", samples.into()));
    let (job, _, _) = core.start_recognition().unwrap();
    core.apply_delivery(Delivery::Event(spoken("あいうえおかきくけこ", 0.0)));
    core.apply_delivery(Delivery::Event(spoken("さしすせそたちつてと", 2.0)));
    core.finish_job(job.id, None);
    core
}

fn texts(core: &Core) -> Vec<String> {
    core.document()
        .segments()
        .iter()
        .map(|s| s.text().to_owned())
        .collect()
}

fn pos(core: &Core, segment: usize, offset: u32) -> TextPos {
    TextPos {
        segment_id: Id16(core.document().segments()[segment].id().to_string()),
        offset,
    }
}

fn enter(core: &mut Core, segment: usize, offset: u32) {
    let command = Command::BreakParagraph {
        base_doc_revision: core.revision(),
        at: pos(core, segment, offset),
        speakers: None,
    };
    assert_eq!(core.execute(&command).0, CommandResult::Accepted);
}

fn insert(core: &mut Core, base: u64, at: TextPos, text: &str) -> CommandResult {
    core.execute(&Command::CommitSegmentEdit {
        base_doc_revision: base,
        ops: vec![TextOp::Insert {
            at,
            text: text.into(),
        }],
    })
    .0
}

/// 次の再認識を始める。聞かせる長さ（ミリ秒）を返す。
fn start(core: &mut Core) -> Option<(JobId, usize)> {
    let (job, input, _) = core.start_text_recognition()?;
    let RecognitionInput::Samples(samples) = input else {
        panic!("{input:?}")
    };
    Some((job.id, samples.len() * 1000 / RATE as usize))
}

fn finish(core: &mut Core, job: JobId, result: &str) -> Vec<CoreEvent> {
    core.apply_delivery(Delivery::Event(spoken(result, 0.0)));
    core.finish_job(job, None)
}

fn undo(core: &mut Core) {
    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
}

#[test]
fn 改段落の両側をchunkごとに認識し直し_1回で元に戻せる() {
    let mut core = core();
    let before = texts(&core);
    enter(&mut core, 0, 4);
    assert_eq!(core.document().chunks().len(), 3);
    let ids: Vec<_> = core.document().segments().iter().map(|s| s.id()).collect();

    let (job, length) = start(&mut core).unwrap();
    assert_eq!(length, 800);
    // 操作を妨げない: 状態は待機のまま、発話はロックしない。
    assert_eq!(core.status().asr.state, AsrState::Idle);
    assert!(core.view().segments.iter().all(|s| !s.locked));
    assert_eq!(start(&mut core), None);
    finish(&mut core, job, "アイウエ。");
    let (job, length) = start(&mut core).unwrap();
    assert_eq!(length, 1200);
    finish(&mut core, job, "オカキクケコ");
    assert_eq!(start(&mut core), None);

    assert_eq!(texts(&core), ["アイウエ。", "オカキクケコ", &before[1]]);
    // 発話は同じもののまま（キャレットが動かない）。時刻は原本の時間軸。
    let segments = core.document().segments();
    assert_eq!(ids, segments.iter().map(|s| s.id()).collect::<Vec<_>>());
    assert!(!segments[1].is_edited());
    assert!(segments[1].marks().paragraph);
    let second = segments[1].chars()[1].alignment.unwrap().start.0;
    assert_eq!(second, u64::from(RATE));

    undo(&mut core);
    assert_eq!(texts(&core), before);
    assert_eq!(core.document().chunks().len(), 2);
    assert_eq!(core.execute(&Command::Redo).0, CommandResult::Accepted);
    assert_eq!(texts(&core)[0], "アイウエ。");
}

fn join(core: &mut Core, segment: usize, speaker: Option<Id16>) -> Vec<CoreEvent> {
    let command = Command::JoinParagraph {
        base_doc_revision: core.revision(),
        segment_ids: vec![pos(core, segment, 0).segment_id],
        speaker_id: speaker,
    };
    let (result, events) = core.execute(&command);
    assert_eq!(result, CommandResult::Accepted);
    events
}

fn told(events: &[CoreEvent], wanted: &str) -> bool {
    events
        .iter()
        .any(|e| matches!(e, CoreEvent::Notice { code, .. } if code == wanted))
}

#[test]
fn 段落をつなげるとchunkも1つになって認識し直し_1回で元に戻せる() {
    let mut core = core();
    let before = texts(&core);
    join(&mut core, 1, None);
    assert_eq!(core.document().chunks().len(), 1);
    assert_eq!(texts(&core), [before.concat()]);

    let (job, _) = start(&mut core).unwrap();
    finish(&mut core, job, "あいうえおかきくけこサシスセソ");
    assert_eq!(start(&mut core), None);
    assert_eq!(texts(&core), ["あいうえおかきくけこサシスセソ"]);

    undo(&mut core);
    assert_eq!(texts(&core), before);
    assert_eq!(core.document().chunks().len(), 2);
}

/// 0 番目の発話の先頭に「え」を打つ。
fn correct_head(core: &mut Core) {
    let (at, base) = (pos(core, 0, 0), core.revision());
    assert_eq!(insert(core, base, at, "え"), CommandResult::Accepted);
}

#[test]
fn 片側だけを直した段落をつなげると直していない側だけを認識し直す() {
    let mut core = core();
    correct_head(&mut core);
    let before = texts(&core);
    let events = join(&mut core, 1, None);
    assert!(told(&events, "editedTextKept"));
    assert_eq!(core.document().chunks().len(), 1);
    // 後ろの 2 秒と、前の文脈 1.5 秒を聞かせる。
    let (job, length) = start(&mut core).unwrap();
    assert_eq!(length, 3500);
    finish(&mut core, job, "うえおかきくけこサシスセソタチツテト");
    assert_eq!(texts(&core), ["えあいうえおかきくけこサシスセソタチツテト"]);
    assert_eq!(start(&mut core), None);

    // つなげた所でもう一度分けると、直した側だけを残す。
    let events_after = {
        enter(&mut core, 0, 11);
        core.document().segments().to_vec()
    };
    assert_eq!(
        events_after
            .iter()
            .map(|s| s.is_edited())
            .collect::<Vec<_>>(),
        [true, false]
    );
    undo(&mut core);
    undo(&mut core);
    assert_eq!(texts(&core), before);
    assert_eq!(core.document().chunks().len(), 2);
    // 知らせるのは文書ごとに 1 回。
    assert!(!told(&join(&mut core, 1, None), "editedTextKept"));
}

#[test]
fn 直した段落を分けると直していないchunkだけを認識し直す() {
    let mut core = core();
    correct_head(&mut core);
    enter(&mut core, 0, 5);
    let edited = |core: &Core| {
        let segments = core.document().segments();
        segments.iter().map(|s| s.is_edited()).collect::<Vec<_>>()
    };
    assert_eq!(edited(&core), [true, false, false]);
    let (job, _) = start(&mut core).unwrap();
    finish(&mut core, job, "オカキクケコ");
    assert_eq!(start(&mut core), None);
    assert_eq!(&texts(&core)[..2], ["えあいうえ", "オカキクケコ"]);
    // 直した側をさらに分けても、直した文字のある方だけを残す。
    undo(&mut core);
    assert_eq!(edited(&core), [true, false]);
}

#[test]
fn 境目でちょうど消した文字があればどちらのchunkも残す() {
    let mut core = core();
    let command = Command::CommitSegmentEdit {
        base_doc_revision: core.revision(),
        ops: vec![TextOp::Delete {
            range: contract::TextSpan {
                start: pos(&core, 0, 4),
                end: pos(&core, 0, 5),
            },
        }],
    };
    assert_eq!(core.execute(&command).0, CommandResult::Accepted);
    enter(&mut core, 0, 4);
    assert_eq!(core.document().chunks().len(), 3);
    assert_eq!(start(&mut core), None);
}

#[test]
fn 手で直した発話と確認済みの発話は認識し直さない() {
    let mut core = core();
    for offset in [0, 8] {
        let (at, base) = (pos(&core, 0, offset), core.revision());
        assert_eq!(insert(&mut core, base, at, "え"), CommandResult::Accepted);
    }
    enter(&mut core, 0, 5);
    // チャンクは分かれる。
    assert_eq!(core.document().chunks().len(), 3);
    assert_eq!(start(&mut core), None);
    let command = Command::SetSegmentsReviewed {
        base_doc_revision: core.revision(),
        segment_ids: vec![pos(&core, 2, 0).segment_id],
        reviewed: true,
    };
    core.execute(&command);
    enter(&mut core, 2, 5);
    assert_eq!(start(&mut core), None);
}

#[test]
fn 待つ間に直した_戻した_また分けた発話の結果は使わない() {
    let mut core = core();
    enter(&mut core, 0, 4);
    // 左を認識している間に、左へ打つ。
    let (job, _) = start(&mut core).unwrap();
    let (at, base) = (pos(&core, 0, 4), core.revision());
    assert_eq!(insert(&mut core, base, at, "ん"), CommandResult::Accepted);
    finish(&mut core, job, "アイウエ");
    assert_eq!(texts(&core)[0], "あいうえん");
    // 右を認識している間に、右をもう一度分ける。続きは新しい発話だけ。
    let (job, _) = start(&mut core).unwrap();
    enter(&mut core, 1, 3);
    finish(&mut core, job, "オカキクケコ");
    assert_eq!(texts(&core)[1..3], ["おかき", "くけこ"]);
    let (job, length) = start(&mut core).unwrap();
    assert_eq!(length, 600);
    // 認識している間に元に戻す。
    undo(&mut core);
    finish(&mut core, job, "オカキ");
    assert_eq!(texts(&core)[1], "おかきくけこ");
    assert_eq!(start(&mut core), None);
    // 空の結果・失敗では元の文字を残す。
    enter(&mut core, 2, 5);
    let (job, _) = start(&mut core).unwrap();
    core.finish_job(job, None);
    let (job, _) = start(&mut core).unwrap();
    core.finish_job(job, Some("壊れた".into()));
    assert_eq!(texts(&core)[2..], ["さしすせそ", "たちつてと"]);
}

#[test]
fn 結果と行き違った入力は_打った文字を優先する() {
    let mut core = core();
    enter(&mut core, 0, 4);
    let (at, base) = (pos(&core, 0, 4), core.revision());
    let (job, _) = start(&mut core).unwrap();
    finish(&mut core, job, "アイウエ");
    // 画面はまだ前の版。その版へ打った文字を断らない。
    assert_eq!(insert(&mut core, base, at, "ん"), CommandResult::Accepted);
    assert_eq!(texts(&core)[0], "あいうえん");
    undo(&mut core);
    undo(&mut core);
    assert_eq!(texts(&core)[0], "あいうえおかきくけこ");
}

#[test]
fn 時刻の無い文字の前でも近くの文字でchunkを分ける() {
    let mut core = core();
    let (job, _, _) = core
        .rerecognize_range(SamplePos(0), SamplePos(u64::from(RATE) * 2))
        .unwrap();
    let mut event = spoken("あいう三かきくけこ", 0.0);
    event.text = "あいう3かきくけこ".into();
    core.apply_delivery(Delivery::Event(event));
    core.finish_job(job.id, None);
    let chunks = core.document().chunks().len();
    enter(&mut core, 0, 3);
    assert_eq!(texts(&core)[..2], ["あいう", "3かきくけこ"]);
    assert_eq!(core.document().chunks().len(), chunks + 1);
    assert!(start(&mut core).is_some());
}

fn select(
    core: &mut Core,
    from: (usize, u32),
    to: (usize, u32),
) -> Result<(JobId, usize), CommandResult> {
    let (from, to) = (pos(core, from.0, from.1), pos(core, to.0, to.1));
    let (job, input, _) = core.rerecognize_selection(core.revision(), &from, &to)?;
    let RecognitionInput::Samples(samples) = input else {
        panic!("{input:?}")
    };
    Ok((job.id, samples.len() * 1000 / RATE as usize))
}

#[test]
fn 選んだ文字だけを認識し直す() {
    let mut core = core();
    let before = texts(&core);
    // 「うえ」（0.4〜0.8 秒）。前後 1.5 秒を足して聞かせる（先頭は音声の始まりまで）。
    let (job, length) = select(&mut core, (0, 2), (0, 4)).unwrap();
    assert_eq!(length, 2300);
    assert_eq!(core.status().asr.state, AsrState::Running);
    // 前後の聞こえ方が変わっても、選んだ所だけを使う。
    finish(&mut core, job, "あイ上江おカキクケコさ");
    assert_eq!(texts(&core), ["あい上江おかきくけこ", &before[1]]);
    assert_eq!(core.status().asr.state, AsrState::Idle);
    undo(&mut core);
    assert_eq!(texts(&core), before);

    // 隣の文字が違って聞こえたら、時刻で切る。
    let (job, _) = select(&mut core, (0, 2), (0, 4)).unwrap();
    finish(&mut core, job, "アイ上江オカキクケコさ");
    assert_eq!(texts(&core)[0], "あい上江おかきくけこ");
    undo(&mut core);
    // 空の選択は断る。
    assert_eq!(
        select(&mut core, (0, 2), (0, 2)).unwrap_err(),
        CommandResult::rejected(
            RejectCode::NoTargetSegment,
            "再認識する文字を選んでください。"
        )
    );
}

#[test]
fn 発話をまたぐ選択は全部そろってから1回で反映する() {
    let mut core = core();
    let before = texts(&core);
    // 手で直した文字も、選んだ範囲なら置き換える。外の文字は残す。
    let (at, base) = (pos(&core, 0, 0), core.revision());
    insert(&mut core, base, at, "◎");
    let (job, _) = select(&mut core, (0, 9), (1, 2)).unwrap();
    // 1.6〜2.0 秒に前後を足した 0.1〜3.5 秒。「けこ」は 1.5 秒から。
    core.apply_delivery(Delivery::Event(spoken("きくKKさしす", 1.1)));
    core.finish_job(job, None);
    assert_eq!(texts(&core)[0], format!("◎{}", before[0]));
    let (job, _) = start(&mut core).unwrap();
    core.apply_delivery(Delivery::Event(spoken("けこSSすせ", 1.1)));
    core.finish_job(job, None);
    assert_eq!(texts(&core), ["◎あいうえおかきくKK", "SSすせそたちつてと"]);
    undo(&mut core);
    assert_eq!(texts(&core)[1], before[1]);
    assert_eq!(texts(&core)[0], format!("◎{}", before[0]));
}

#[test]
fn 分けた境目の語が両側に聞こえても_元にあった側だけに残す() {
    let mut core = core();
    enter(&mut core, 0, 4);
    let (job, _) = start(&mut core).unwrap();
    finish(&mut core, job, "アイウえ。");
    let (job, _) = start(&mut core).unwrap();
    finish(&mut core, job, "ウえ、おカきくけこ");
    assert_eq!(texts(&core)[..2], ["アイウえ。", "おカきくけこ"]);
}

#[test]
fn くり返し再生中に改段落しても再生は止まらず_鳴っている側をくり返す() {
    let mut core = core();
    let target = pos(&core, 0, 0).segment_id;
    core.set_loop_segment(&target);
    core.set_loop(contract::LoopMode::Segment);
    core.set_playback_mode(contract::PlaybackMode::Playing);
    enter(&mut core, 0, 4);
    let (_, actions) = core.playback_after_change();
    assert_eq!(actions.len(), 1, "{actions:?}");
    let view = core.playback_view();
    assert_eq!(view.mode, contract::PlaybackMode::Playing);
    assert_eq!(view.segment_id, Some(pos(&core, 0, 0).segment_id));
}

type DeliverySink = Box<dyn FnMut(Delivery) + Send>;

/// `open` を開けるまで `finish` で待つ認識器。
struct Gate {
    open: Mutex<bool>,
    opened: Condvar,
    cancelled: Mutex<usize>,
    /// 今のセッションを始めたときの `cancelled`（`finish` の前に取り消されても分かるように）。
    session: Mutex<usize>,
    /// 今のセッションに音声を渡されたか（渡される前に止められたら、本物と同じく待たずに終わる）。
    fed: Mutex<bool>,
    sink: Mutex<DeliverySink>,
}

impl Recognizer for Gate {
    fn new_session(&self) -> Result<(), String> {
        *self.session.lock().unwrap() = *self.cancelled.lock().unwrap();
        *self.fed.lock().unwrap() = false;
        Ok(())
    }
    fn feed(&self, _samples: Vec<f32>) -> Result<(), String> {
        *self.fed.lock().unwrap() = true;
        Ok(())
    }
    fn finish(&self) -> Result<(), String> {
        if !*self.fed.lock().unwrap() {
            return Ok(());
        }
        let cancelled = *self.session.lock().unwrap();
        let open = self.open.lock().unwrap();
        let _open = self
            .opened
            .wait_while(open, |open| {
                !*open && *self.cancelled.lock().unwrap() == cancelled
            })
            .unwrap();
        if *self.cancelled.lock().unwrap() == cancelled {
            (self.sink.lock().unwrap())(Delivery::Event(spoken("新しい文", 0.0)));
        }
        Ok(())
    }
    fn cancel(&self) -> Result<(), String> {
        // `finish` が条件を見てから眠るまでの間に合図が消えないよう、同じロックの中で変える。
        let _open = self.open.lock().unwrap();
        *self.cancelled.lock().unwrap() += 1;
        self.opened.notify_all();
        Ok(())
    }
}

fn move_edge(core: &mut Core, chunk: usize, edge: ChunkEdge, millis: u64) -> CommandResult {
    let command = Command::MoveChunkBoundary {
        base_doc_revision: core.revision(),
        chunk_id: Id16(core.document().chunks()[chunk].id.to_string()),
        edge,
        to: SamplePos(millis * u64::from(RATE) / 1000),
    };
    core.execute(&command).0
}

#[test]
fn chunkの境界を動かすと文字が移り_両側を認識し直し_1回で元に戻せる() {
    let mut core = core();
    let before = texts(&core);
    let ids: Vec<_> = core.document().segments().iter().map(|s| s.id()).collect();
    // 手で直した発話も、利用者が頼んだ再認識なので対象にする。
    let (base, at) = (core.revision(), pos(&core, 0, 0));
    assert_eq!(insert(&mut core, base, at, "え"), CommandResult::Accepted);

    // 後ろのチャンクの始まりは、前のチャンクの終わりと同じ境界。
    let moved = move_edge(&mut core, 1, ChunkEdge::Start, 1600);
    assert_eq!(moved, CommandResult::Accepted);
    assert_eq!(
        texts(&core),
        ["えあいうえおかきく", "けこさしすせそたちつてと"]
    );
    let (job, length) = start(&mut core).unwrap();
    assert_eq!(length, 1600);
    finish(&mut core, job, "アイウエオカキク");
    let (job, length) = start(&mut core).unwrap();
    assert_eq!(length, 2400);
    finish(&mut core, job, "ケコサシスセソタチツテト");
    assert_eq!(start(&mut core), None);
    assert_eq!(
        texts(&core),
        ["アイウエオカキク", "ケコサシスセソタチツテト"]
    );
    assert!(core.document().segments().iter().map(|s| s.id()).eq(ids));

    undo(&mut core);
    assert_eq!(
        texts(&core),
        [format!("え{}", before[0]), before[1].clone()]
    );
    assert_eq!(
        core.document().chunks()[1].range.start().0,
        u64::from(RATE) * 2
    );

    // 0.5 秒より短くなる位置・音声の外には動かせない。
    for (chunk, edge, millis) in [
        (0, ChunkEdge::End, 400),
        (1, ChunkEdge::Start, 3700),
        (1, ChunkEdge::End, 4100),
    ] {
        let result = move_edge(&mut core, chunk, edge, millis);
        assert!(matches!(
            result,
            CommandResult::Rejected {
                code: RejectCode::NoValidTime,
                ..
            }
        ));
    }
}

#[test]
fn 続く発話を1つのchunkに結合して認識し直し_1回で元に戻せる() {
    let mut core = core();
    let before = texts(&core);
    let segment_ids: Vec<Id16> = (0..2).map(|i| pos(&core, i, 0).segment_id).collect();
    let join = |core: &mut Core, segment_ids: Vec<Id16>| {
        core.execute(&Command::JoinIntoChunk {
            base_doc_revision: core.revision(),
            segment_ids,
        })
        .0
    };
    assert_ne!(
        join(&mut core, segment_ids[..1].to_vec()),
        CommandResult::Accepted
    );
    assert_eq!(join(&mut core, segment_ids), CommandResult::Accepted);
    assert_eq!(core.document().chunks().len(), 1);
    let (job, length) = start(&mut core).unwrap();
    assert_eq!(length, 4000);
    finish(&mut core, job, "まとめて聞いた文");
    assert_eq!(texts(&core), ["まとめて聞いた文"]);
    undo(&mut core);
    assert_eq!(texts(&core), before);
    assert_eq!(core.document().chunks().len(), 2);
}

fn redo(core: &mut Core) {
    assert_eq!(core.execute(&Command::Redo).0, CommandResult::Accepted);
}

fn merge(core: &mut Core, segments: std::ops::Range<usize>) {
    let segment_ids = segments.map(|i| pos(core, i, 0).segment_id).collect();
    let command = Command::MergeSegments {
        base_doc_revision: core.revision(),
        segment_ids,
        join_chunks: Some(true),
    };
    assert_eq!(core.execute(&command).0, CommandResult::Accepted);
}

#[test]
fn 発話の結合は_残るchunkの境目と再認識も含めて_1回で元に戻せる() {
    let mut core = core();
    let before = texts(&core);
    let chunks = core.document().chunks().to_vec();
    merge(&mut core, 0..2);
    assert_eq!(core.document().chunks().len(), 1);
    assert_eq!(texts(&core), [before.concat()]);
    // 結果が届く前でも後でも 1 回で戻る。
    undo(&mut core);
    assert_eq!(texts(&core), before);
    assert_eq!(core.document().chunks(), chunks);
    redo(&mut core);
    undo(&mut core);
    assert_eq!(start(&mut core), None, "戻した発話は認識し直さない");
    merge(&mut core, 0..2);
    let (job, length) = start(&mut core).unwrap();
    assert_eq!(length, 4000);
    finish(&mut core, job, "まとめて聞いた文");
    assert_eq!(texts(&core), ["まとめて聞いた文"]);
    undo(&mut core);
    assert_eq!(texts(&core), before);
    assert_eq!(core.document().chunks(), chunks);
    redo(&mut core);
    assert_eq!(texts(&core), ["まとめて聞いた文"]);
}

#[test]
fn 分割で作った境目だけの結合は_認識し直さず手直しを残す() {
    let mut core = core();
    let before = texts(&core);
    enter(&mut core, 0, 4);
    let (at, base) = (pos(&core, 0, 4), core.revision());
    assert_eq!(insert(&mut core, base, at, "ん"), CommandResult::Accepted);
    merge(&mut core, 0..2);
    assert_eq!(texts(&core), ["あいうえんおかきくけこ", &before[1]]);
    assert_eq!(core.document().chunks().len(), 2);
    assert_eq!(start(&mut core), None);
}

#[test]
fn 裏の再認識の結果が届いても_やり直しは残る() {
    // ほかの発話の編集と、同じ発話の編集を、戻してからやり直す。
    for (index, offset) in [(2, 1), (0, 4)] {
        let mut core = core();
        enter(&mut core, 0, 4);
        let (job, _) = start(&mut core).unwrap();
        let (at, base) = (pos(&core, index, offset), core.revision());
        assert_eq!(insert(&mut core, base, at, "ん"), CommandResult::Accepted);
        let typed = texts(&core)[index].clone();
        undo(&mut core);
        finish(&mut core, job, "アイウエ");
        assert_eq!(texts(&core)[0], "アイウエ");
        redo(&mut core);
        assert_eq!(texts(&core)[index], typed, "やり直した後の姿は変わらない");
        undo(&mut core);
        assert_eq!(texts(&core)[0], "アイウエ");
        // 改段落まで戻し、もう一度最後までやり直せる。
        undo(&mut core);
        assert_eq!(texts(&core)[0], "あいうえおかきくけこ");
        redo(&mut core);
        redo(&mut core);
        assert_eq!(texts(&core)[index], typed);
        assert_ne!(core.execute(&Command::Redo).0, CommandResult::Accepted);
    }
}

fn extract(core: &mut Core, from: (usize, u32), to: (usize, u32)) -> CommandResult {
    let command = Command::ExtractChunk {
        base_doc_revision: core.revision(),
        from: pos(core, from.0, from.1),
        to: pos(core, to.0, to.1),
    };
    core.execute(&command).0
}

/// Chunk の始まり（ミリ秒）。
fn chunk_starts(core: &Core) -> Vec<u64> {
    let chunks = core.document().chunks().iter();
    chunks
        .map(|c| c.range.start().0 * 1000 / u64::from(RATE))
        .collect()
}

#[test]
fn 選んだ範囲を1つのchunkに切り出し_その範囲だけを認識し直し_1回で元に戻せる() {
    let mut core = core();
    let before = texts(&core);
    // 手で直した発話も対象にする。
    let (base, at) = (core.revision(), pos(&core, 0, 0));
    insert(&mut core, base, at, "え");
    // 「うえ」（0.4〜0.8 秒）。0.5 秒より短くても、前後 1.5 秒を足して聞かせる。
    assert_eq!(extract(&mut core, (0, 3), (0, 5)), CommandResult::Accepted);
    assert_eq!(texts(&core)[..3], ["えあい", "うえ", "おかきくけこ"]);
    assert_eq!(chunk_starts(&core), [0, 400, 800, 2000]);
    // 段落は区切らない。
    let segments = core.document().segments();
    assert!(!segments[1].marks().paragraph && !segments[2].marks().paragraph);
    let (job, length) = start(&mut core).unwrap();
    assert_eq!(length, 2300);
    finish(&mut core, job, "あイ上江おカキクケコさ");
    // 外側は認識し直さない。
    assert_eq!(start(&mut core), None);
    assert_eq!(texts(&core)[..3], ["えあい", "上江", "おかきくけこ"]);
    undo(&mut core);
    assert_eq!(
        texts(&core),
        [format!("え{}", before[0]), before[1].clone()]
    );
    assert_eq!(chunk_starts(&core), [0, 2000]);

    // 認識している間に元に戻したら、結果は使わない。
    extract(&mut core, (0, 3), (0, 5));
    let (job, _) = start(&mut core).unwrap();
    undo(&mut core);
    finish(&mut core, job, "あイ上江おカキクケコさ");
    assert_eq!(texts(&core)[1], before[1]);
    assert_eq!(chunk_starts(&core), [0, 2000]);
    // 空の選択は断る。
    assert_ne!(extract(&mut core, (0, 2), (0, 2)), CommandResult::Accepted);
}

#[test]
fn 複数のchunkにまたがる選択は_選んだ所だけを1つに結合して切り出す() {
    let mut core = core();
    let before = texts(&core);
    assert_eq!(extract(&mut core, (0, 8), (1, 2)), CommandResult::Accepted);
    assert_eq!(
        texts(&core),
        ["あいうえおかきく", "けこさし", "すせそたちつてと"]
    );
    assert_eq!(chunk_starts(&core), [0, 1600, 2400]);
    let (job, length) = start(&mut core).unwrap();
    assert_eq!(length, 3800);
    core.apply_delivery(Delivery::Event(spoken("おかきくKKSSすせそ", 0.7)));
    core.finish_job(job, None);
    assert_eq!(start(&mut core), None);
    assert_eq!(texts(&core)[1], "KKSS");
    undo(&mut core);
    assert_eq!(texts(&core), before);
    assert_eq!(chunk_starts(&core), [0, 2000]);

    // 全体を選べば、全体が1つになる。
    assert_eq!(extract(&mut core, (0, 0), (1, 10)), CommandResult::Accepted);
    assert_eq!(chunk_starts(&core), [0]);
    assert_eq!(texts(&core).len(), 1);
}

#[test]
fn 発話がいくつもあるchunkから切り出しても_発話を保ち1回で元に戻せる() {
    let mut core = core();
    enter(&mut core, 0, 4);
    let chunk_ids = core.document().chunks().iter();
    let chunk_ids = chunk_ids.map(|c| Id16(c.id.to_string())).collect();
    let merge = Command::MergeChunks {
        base_doc_revision: core.revision(),
        chunk_ids,
    };
    assert_eq!(core.execute(&merge).0, CommandResult::Accepted);
    while let Some((job, _)) = start(&mut core) {
        core.finish_job(job, None);
    }
    let before = texts(&core);
    assert_eq!(chunk_starts(&core), [0]);

    assert_eq!(extract(&mut core, (0, 2), (2, 2)), CommandResult::Accepted);
    assert_eq!(
        texts(&core),
        ["あい", "うえ", "おかきくけこ", "さし", "すせそたちつてと"]
    );
    assert_eq!(chunk_starts(&core), [0, 400, 2400]);
    for result in ["あいウエおかきくけこさ", "あいうえオカキクケコさしすせ"]
    {
        let (job, _) = start(&mut core).unwrap();
        finish(&mut core, job, result);
    }
    assert_eq!(texts(&core)[1..3], ["ウエ", "オカキクケコ"]);
    undo(&mut core);
    assert_eq!(texts(&core), before);
    assert_eq!(chunk_starts(&core), [0]);
    // 残りの順番も、元に戻したら続けない。
    assert_eq!(start(&mut core), None);

    // 発話の境目なら、Chunk だけを分ける。
    assert_eq!(extract(&mut core, (1, 0), (1, 6)), CommandResult::Accepted);
    assert_eq!(texts(&core), before);
    assert_eq!(chunk_starts(&core), [0, 800, 2000]);
}

#[test]
fn 文字の鳴り始めを答える() {
    let mut core = core();
    let mut at = |segment, offset| {
        let at = pos(&core, segment, offset);
        let (_, events) = core.execute(&Command::LocateText { at });
        match events.as_slice() {
            [CoreEvent::TextLocated { position, .. }] => position.0 * 10 / u64::from(RATE),
            other => panic!("{other:?}"),
        }
    };
    assert_eq!(at(0, 3), 6);
    assert_eq!(at(1, 0), 20);
    // 発話の末尾は次の発話の始まり、最後の発話なら終わり。
    assert_eq!(at(0, 10), 20);
    assert_eq!(at(1, 10), 40);
}

#[test]
fn アクターは改段落の後に自動で始め_利用者の再認識には順番を譲る() {
    let core = core();
    let (at, base) = (pos(&core, 0, 4), core.revision());
    let other = Id16(core.document().chunks()[1].id.to_string());
    let handle = CoreHandle::spawn(core);
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    let recognizer = Arc::new(Gate {
        open: Mutex::new(false),
        opened: Condvar::new(),
        cancelled: Mutex::new(0),
        session: Mutex::new(0),
        fed: Mutex::new(false),
        sink: Mutex::new(Box::new(handle.asr_sink())),
    });
    handle.attach(
        Services {
            recognizer: Some(Arc::clone(&recognizer) as Arc<dyn Recognizer>),
            ..Services::default()
        },
        EngineAvailability::Ready,
    );
    let command = Command::BreakParagraph {
        base_doc_revision: base,
        at,
        speakers: None,
    };
    assert_eq!(handle.execute(command), CommandResult::Accepted);
    // 裏の再認識が動いている間も、本人の再認識は断られず先に行われる。
    let command = Command::RequestReRecognition {
        chunk_ids: vec![other],
    };
    assert_eq!(handle.execute(command), CommandResult::Accepted);
    assert_eq!(*recognizer.cancelled.lock().unwrap(), 1);
    *recognizer.open.lock().unwrap() = true;
    recognizer.opened.notify_all();
    // 本人の再認識（前のチャンクになった右側も作り直す）が先で、残った左側がその後に続く。
    let wait = |pred: fn(&CoreEvent) -> bool| {
        while !pred(&rx.recv_timeout(Duration::from_secs(5)).unwrap()) {}
    };
    wait(|e| matches!(e, CoreEvent::Notice { code, .. } if code == "reRecognitionDone"));
    wait(|e| matches!(e, CoreEvent::FinalCommitted { segment_ids, .. } if segment_ids.len() == 1));
}

/// 改段落の直後に別の文書を開いても、読み込みの間に裏の再認識が始まって断られることはない。
#[test]
fn 裏の再認識が残っていても別の文書を開ける() {
    let path = std::env::temp_dir().join(format!("open-behind-split-{}.vdoc", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let path = path.to_string_lossy().into_owned();
    let other = CoreHandle::spawn(Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    ));
    let (tx, rx) = mpsc::channel();
    other.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    let save = Command::SaveAs { path: path.clone() };
    assert_eq!(other.execute(save), CommandResult::Accepted);
    let saved = |e: &CoreEvent| matches!(e, CoreEvent::ProjectChanged { project } if project.path.is_some());
    while !saved(&rx.recv_timeout(Duration::from_secs(5)).unwrap()) {}
    drop(other);

    let core = core();
    let (at, base) = (pos(&core, 0, 4), core.revision());
    let handle = CoreHandle::spawn(core);
    let recognizer = Arc::new(Gate {
        open: Mutex::new(false),
        opened: Condvar::new(),
        cancelled: Mutex::new(0),
        session: Mutex::new(0),
        fed: Mutex::new(false),
        sink: Mutex::new(Box::new(handle.asr_sink())),
    });
    handle.attach(
        Services {
            recognizer: Some(Arc::clone(&recognizer) as Arc<dyn Recognizer>),
            ..Services::default()
        },
        EngineAvailability::Ready,
    );
    let command = Command::BreakParagraph {
        base_doc_revision: base,
        at,
        speakers: None,
    };
    assert_eq!(handle.execute(command), CommandResult::Accepted);
    let open = Command::OpenProject {
        path: path.clone(),
        discard_unsaved: Some(true),
    };
    // 取り消しがセッションの始まりより先に届くと、認識は最後まで進む（本物は短い範囲を認識して終わる）。
    // 開くのはその終わりを待つので、少し後に認識を終わらせる。
    let gate = Arc::clone(&recognizer);
    let release = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(200));
        *gate.open.lock().unwrap() = true;
        gate.opened.notify_all();
    });
    assert_eq!(handle.execute(open), CommandResult::Accepted);
    release.join().unwrap();
    drop(handle);
    let _ = std::fs::remove_file(path);
}

/// Shift+Enter（後ろを別の話者にする改段落）。
fn split_speaker(core: &mut Core, segment: usize, offset: u32) -> (CommandResult, Vec<CoreEvent>) {
    core.execute(&Command::BreakParagraph {
        base_doc_revision: core.revision(),
        at: pos(core, segment, offset),
        speakers: Some(contract::BreakSpeakers {
            before: None,
            after: None,
            following: Vec::new(),
        }),
    })
}

#[test]
fn 発話の先頭で話者を分けても_同じchunkなら分けて認識し直す() {
    let mut core = core();
    let chunk_ids = core.document().chunks().iter();
    let chunk_ids = chunk_ids.map(|c| Id16(c.id.to_string())).collect();
    core.execute(&Command::MergeChunks {
        base_doc_revision: core.revision(),
        chunk_ids,
    });
    while let Some((job, _)) = start(&mut core) {
        core.finish_job(job, None);
    }
    assert_eq!(chunk_starts(&core), [0]);
    assert_eq!(split_speaker(&mut core, 1, 0).0, CommandResult::Accepted);
    assert_eq!(chunk_starts(&core), [0, 2000]);
    assert_eq!(start(&mut core).unwrap().1, 2000);
    undo(&mut core);
    assert_eq!(chunk_starts(&core), [0]);
}

#[test]
fn 時刻のある文字が無い発話も_文字の割合でchunkごと分ける() {
    let mut core = core();
    let (from, to) = (pos(&core, 0, 0), pos(&core, 0, 10));
    let edit = Command::CommitSegmentEdit {
        base_doc_revision: core.revision(),
        ops: vec![TextOp::Replace {
            range: contract::TextSpan {
                start: from,
                end: to,
            },
            text: "全部書き直した".into(),
        }],
    };
    assert_eq!(core.execute(&edit).0, CommandResult::Accepted);
    assert_eq!(texts(&core)[0], "全部書き直した");
    for speakers in [true, false] {
        let (result, events) = if speakers {
            split_speaker(&mut core, 0, 2)
        } else {
            core.execute(&Command::BreakParagraph {
                base_doc_revision: core.revision(),
                at: pos(&core, 0, 2),
                speakers: None,
            })
        };
        assert_eq!(result, CommandResult::Accepted);
        assert!(
            events.iter().any(
                |e| matches!(e, CoreEvent::Notice { code, .. } if code == "splitTimeEstimated")
            )
        );
        assert_eq!(texts(&core)[..2], ["全部", "書き直した"]);
        let starts = chunk_starts(&core);
        assert_eq!(starts.len(), 3, "{starts:?}");
        undo(&mut core);
        assert_eq!(texts(&core)[0], "全部書き直した");
        assert_eq!(chunk_starts(&core).len(), 2);
    }
}

/// Web会議で 2 人が同時に話した所を認識し直しても、その発話を話した側の文だけを使う。
#[test]
fn web_会議の発話には_同時に話したもう片方の側の文を混ぜない() {
    let mut core = Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    core.set_engine(EngineAvailability::Ready);
    let samples = vec![0.0_f32; RATE as usize * 4];
    let mut track = AudioTrack::from_16k_mono("/tmp/a.wav", samples.into());
    track.channels = 2;
    core.import_audio(track);
    let side = |channel, text: &str, start| AsrEvent {
        channel,
        speaker: Some(["microphone", "spk_0"][usize::try_from(channel).unwrap()].into()),
        ..spoken(text, start)
    };
    let (job, _, _) = core.start_recognition().unwrap();
    core.apply_delivery(Delivery::Event(side(0, "あいうえおかきくけこ", 0.0)));
    core.apply_delivery(Delivery::Event(side(1, "さしすせそ", 0.5)));
    core.finish_job(job.id, None);

    enter(&mut core, 0, 4);
    let (job, _) = start(&mut core).unwrap();
    core.apply_delivery(Delivery::Event(side(1, "サシ", 0.5)));
    core.apply_delivery(Delivery::Event(side(0, "アイウエ", 0.0)));
    core.finish_job(job, None);
    assert!(
        texts(&core).contains(&"アイウエ".to_owned()),
        "{:?}",
        texts(&core)
    );
    assert!(texts(&core).iter().all(|t| !t.contains("サシ")));
}
