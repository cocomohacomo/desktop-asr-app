//! 発話の無い所に、新しい Chunk を作る（ADR-0002 I-26）。

use app_core::{AudioTrack, Core, EngineAvailability, RecognitionInput};
use asr_adapter::{AsrEvent, Delivery, EventKind};
use contract::{Command, CommandResult, CoreEvent, RejectCode, SamplePos};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

const RATE: u32 = 16_000;

/// 1 文字 0.5 秒の Final。
fn spoken(text: &str, start: f64) -> AsrEvent {
    let count = u32::try_from(text.chars().count()).unwrap();
    let at = |i: u32| start + 0.5 * f64::from(i);
    AsrEvent {
        t0: start,
        t1: at(count),
        speech_t0: start,
        speech_t1: at(count),
        raw_text: Some(text.into()),
        char_times: (0..count).map(at).collect(),
        speaker: Some("spk_0".into()),
        ..AsrEvent::new(EventKind::Final, text)
    }
}

fn hear(core: &mut Core, event: AsrEvent) {
    core.apply_delivery(Delivery::Event(event));
}

fn at(seconds: f64) -> SamplePos {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    SamplePos((seconds * f64::from(RATE)) as u64)
}

/// 20 秒の音声だけがある Core。
fn empty() -> Core {
    let mut core = Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    core.set_engine(EngineAvailability::Ready);
    let samples = vec![0.1_f32; RATE as usize * 20];
    core.import_audio(AudioTrack::from_16k_mono("/tmp/a.wav", samples.into()));
    core
}

/// 0〜2 秒「あいうえ」と 10〜12 秒「かきくけ」。
fn core() -> Core {
    let mut core = empty();
    let (job, _, _) = core.start_recognition().unwrap();
    hear(&mut core, spoken("あいうえ", 0.0));
    hear(&mut core, spoken("かきくけ", 10.0));
    core.finish_job(job.id, None);
    core
}

fn texts(core: &Core) -> Vec<&str> {
    let segments = core.document().segments().iter();
    segments.map(|s| s.text()).collect()
}

fn typed(core: &mut Core, from: f64, to: f64, text: &str) -> (CommandResult, Vec<CoreEvent>) {
    core.execute(&Command::CreateChunk {
        base_doc_revision: core.revision(),
        from: at(from),
        to: at(to),
        text: Some(text.into()),
    })
}

fn code(result: &CommandResult) -> Option<RejectCode> {
    match result {
        CommandResult::Rejected { code, .. } => Some(*code),
        CommandResult::Accepted => None,
    }
}

fn noticed(events: &[CoreEvent], expected: &str) -> bool {
    events
        .iter()
        .any(|e| matches!(e, CoreEvent::Notice { code, .. } if code == expected))
}

#[test]
fn 認識した文字のうち範囲の中のものだけを時刻順に入れ_1回で元に戻せる() {
    let mut core = core();
    let before = core.document().clone();
    let (job, input, _) = core
        .create_chunk(core.revision(), at(5.0), at(7.0))
        .unwrap();
    // 前後 1.5 秒も聞かせる（3.5〜8.5 秒）。
    assert!(
        matches!(&input, RecognitionInput::Samples(s) if s.len() == RATE as usize * 5),
        "{input:?}"
    );
    // 範囲の前から後ろまで続く発話（4〜8 秒）。
    hear(&mut core, spoken("さしすせそたちつ", 0.5));
    assert_eq!(texts(&core), ["あいうえ", "かきくけ"]);
    let events = core.finish_job(job.id, None);
    assert!(noticed(&events, "reRecognitionDone"));
    assert_eq!(texts(&core), ["あいうえ", "すせそた", "かきくけ"]);
    let added = &core.document().segments()[1];
    assert_eq!(added.range().start().0, at(5.0).0);
    assert_eq!(added.range().end().0, at(7.0).0);
    let chunk = core.document().chunks_intersecting(added.range())[0];
    assert_eq!(chunk.range, added.range());

    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    assert_eq!(core.document().segments(), before.segments());
    assert_eq!(core.document().chunks(), before.chunks());
    assert_eq!(core.execute(&Command::Redo).0, CommandResult::Accepted);
    assert_eq!(texts(&core), ["あいうえ", "すせそた", "かきくけ"]);
}

#[test]
fn 文字が出なければ何も変えずに知らせる() {
    let mut core = core();
    let before = core.document().clone();
    let (job, _, _) = core
        .create_chunk(core.revision(), at(5.0), at(7.0))
        .unwrap();
    // 範囲の外の文字だけ。
    hear(&mut core, spoken("さし", 0.0));
    let events = core.finish_job(job.id, None);
    assert!(noticed(&events, "chunkNotHeard"));
    assert_eq!(core.document().chunks(), before.chunks());
    assert_eq!(core.document().lineage(), before.lineage());
    assert_eq!(texts(&core), ["あいうえ", "かきくけ"]);
    // 止めたときも変えない。
    let (job, _, _) = core
        .create_chunk(core.revision(), at(5.0), at(7.0))
        .unwrap();
    core.finish_job(job.id, Some("止めた".into()));
    assert_eq!(texts(&core), ["あいうえ", "かきくけ"]);
}

#[test]
fn 打った文字を編集済みの発話として入れる() {
    let mut core = core();
    let (result, _) = typed(&mut core, 5.0, 7.0, " （拍手）\n ");
    assert_eq!(result, CommandResult::Accepted);
    assert_eq!(texts(&core), ["あいうえ", "（拍手）", "かきくけ"]);
    let added = &core.document().segments()[1];
    assert!(added.is_edited());
    assert_eq!(added.chars()[0].speaker, None);
    assert!(added.chars().iter().all(|c| c.alignment.is_none()));
}

#[test]
fn 発話に掛かる_短い_空の_古い指定は拒否する() {
    let mut core = core();
    for (from, to, text, expected) in [
        (1.5, 4.0, "あ", RejectCode::NoValidTime),
        (5.0, 5.3, "あ", RejectCode::NoValidTime),
        (19.8, 30.0, "あ", RejectCode::NoValidTime),
        (7.0, 5.0, "あ", RejectCode::NoValidTime),
    ] {
        let (result, _) = typed(&mut core, from, to, text);
        assert_eq!(code(&result), Some(expected), "{from}〜{to}");
    }
    assert!(code(&typed(&mut core, 5.0, 7.0, " \n").0).is_some());
    let stale = core.create_chunk(core.revision() + 1, at(5.0), at(7.0));
    assert_eq!(code(&stale.unwrap_err()), Some(RejectCode::StaleRevision));
    assert_eq!(texts(&core), ["あいうえ", "かきくけ"]);
}

fn split(core: &mut Core, seconds: f64) -> CommandResult {
    core.execute(&Command::SplitAt {
        base_doc_revision: core.revision(),
        at: at(seconds),
    })
    .0
}

#[test]
fn 鳴らしている位置にいちばん近い文字の間で分ける() {
    let mut core = core();
    let before = core.document().clone();
    // 文字は 0.5 秒ごと。1.3 秒は「え」（1.5 秒）に近い。
    assert_eq!(split(&mut core, 1.3), CommandResult::Accepted);
    assert_eq!(texts(&core), ["あいう", "え", "かきくけ"]);
    let right = core.document().segments()[1].range().start();
    assert_eq!(right.0, at(1.5).0);
    assert!(
        core.document()
            .chunks()
            .iter()
            .any(|c| c.range.start() == right)
    );
    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    assert_eq!(core.document().segments(), before.segments());
    assert_eq!(core.document().chunks(), before.chunks());
    // 発話の始まりのすぐ後でも、空の発話は作らない。
    assert_eq!(split(&mut core, 0.05), CommandResult::Accepted);
    assert_eq!(texts(&core), ["あ", "いうえ", "かきくけ"]);
}

#[test]
fn 文字の無い所は分けない() {
    let mut core = core();
    for seconds in [6.0, 0.0, 19.0] {
        let rejected = split(&mut core, seconds);
        assert_eq!(code(&rejected), Some(RejectCode::SplitAtEdge), "{seconds}");
    }
    assert_eq!(texts(&core), ["あいうえ", "かきくけ"]);
}

#[test]
fn 時刻の無い文字は長さの割合で分ける() {
    let mut core = core();
    typed(&mut core, 5.0, 7.0, "はくしゅ");
    assert_eq!(split(&mut core, 6.1), CommandResult::Accepted);
    assert_eq!(texts(&core), ["あいうえ", "はく", "しゅ", "かきくけ"]);
}

#[test]
fn 隣に接する範囲にも作れる() {
    let mut core = core();
    let (result, _) = typed(&mut core, 2.0, 10.0, "間");
    assert_eq!(result, CommandResult::Accepted);
    assert_eq!(texts(&core), ["あいうえ", "間", "かきくけ"]);
    let chunks = core.document().chunks();
    assert!(
        chunks
            .windows(2)
            .all(|c| c[0].range.end() <= c[1].range.start())
    );
}

/// 先に一部だけ作っても、残りの文字起こしを始められ、作った所は重ねない。
#[test]
fn 作ったchunkを飛び越さずに残りを文字起こしする() {
    let mut core = empty();
    assert_eq!(
        typed(&mut core, 5.0, 7.0, "先に").0,
        CommandResult::Accepted
    );
    assert!(core.status().asr.resumable);
    let (job, input, _) = core.start_recognition().unwrap();
    let RecognitionInput::Continued { seconds, muted, .. } = input else {
        panic!("{input:?}");
    };
    assert!(seconds.abs() < f64::EPSILON);
    assert_eq!(muted, [(at(5.0).0, at(7.0).0)]);
    hear(&mut core, spoken("あいうえ", 1.0));
    hear(&mut core, spoken("かきくけ", 10.0));
    core.finish_job(job.id, None);
    assert_eq!(texts(&core), ["あいうえ", "先に", "かきくけ"]);
    let chunks = core.document().chunks();
    assert!(
        chunks
            .windows(2)
            .all(|c| c[0].range.end() <= c[1].range.start())
    );
    assert!(!core.status().asr.resumable);
}

#[test]
fn 話者は見本の声と比べて付け_まとめて元に戻る() {
    for (heard, expected) in [("spk_7", Some("話者1")), ("spk_8", Some("話者2"))] {
        let mut core = core();
        assert_eq!(
            typed(&mut core, 5.0, 7.0, "はい").0,
            CommandResult::Accepted
        );
        let job = loop {
            let (job, input, _) = core.start_text_recognition().expect("話者の判定");
            if matches!(&input, RecognitionInput::Joined(parts) if parts.len() == 3) {
                break job;
            }
            core.finish_job(job.id, None);
        };
        // 見本 2 秒が 2 つと、新しい発話 2 秒。間に 1 秒の無音が入る。
        let voice = |text, start, speaker: &str| AsrEvent {
            speaker: Some(speaker.into()),
            ..spoken(text, start)
        };
        hear(&mut core, voice("あいうえ", 0.0, "spk_7"));
        hear(&mut core, voice("かきくけ", 3.0, "spk_7"));
        hear(&mut core, voice("はいはい", 6.0, heard));
        core.finish_job(job.id, None);
        let speaker = core.document().segments()[1].chars()[0].speaker;
        let entry = core.speakers().iter().find(|e| Some(e.id) == speaker);
        assert_eq!(entry.map(|e| e.name.as_str()), expected);
        assert_eq!(texts(&core)[1], "はい");
        assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
        assert_eq!(texts(&core), ["あいうえ", "かきくけ"]);
    }
}

fn recut(core: &mut Core, from: f64, to: f64, heard: &[AsrEvent]) -> Vec<CoreEvent> {
    let (job, _, _) = core.recut_chunk(core.revision(), at(from), at(to)).unwrap();
    for event in heard {
        hear(core, event.clone());
    }
    core.finish_job(job.id, None)
}

/// 時刻が重ならず、発話がどれも Chunk に掛かり、`range` がちょうど 1 つの Chunk。
fn assert_one_chunk(core: &Core, from: f64, to: f64) {
    let chunks = core.document().chunks();
    assert!(
        chunks
            .windows(2)
            .all(|c| c[0].range.end() <= c[1].range.start())
    );
    assert!(
        chunks
            .iter()
            .any(|c| c.range.start().0 == at(from).0 && c.range.end().0 == at(to).0),
        "{chunks:?}"
    );
}

#[test]
fn 発話の途中から無い所までを1つのチャンクに切り出し_外の文字は残す() {
    let mut core = core();
    let before = core.document().clone();
    let origin = before.segments()[0].chars()[0].speaker;
    assert!(origin.is_some());
    // 1〜4 秒。聞かせるのは 0〜5.5 秒なので、セッションの 0 秒は音声の 0 秒。
    let events = recut(&mut core, 1.0, 4.0, &[spoken("あいさしすせ", 0.0)]);
    assert!(noticed(&events, "reRecognitionDone"));
    assert_eq!(texts(&core), ["あい", "さしすせ", "かきくけ"]);
    let segments = core.document().segments();
    // 前に残った発話の ID は変わらず、差し替えた所は元の話者のまま。
    assert_eq!(segments[0].id(), before.segments()[0].id());
    assert_eq!(segments[0].range().end().0, at(1.0).0);
    assert!(segments[1].chars().iter().all(|c| c.speaker == origin));
    assert_one_chunk(&core, 1.0, 4.0);
    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    assert_eq!(core.document().segments(), before.segments());
    assert_eq!(core.document().chunks(), before.chunks());
}

#[test]
fn 発話の中だけを切り出すと前後が残る() {
    let mut core = core();
    recut(&mut core, 10.5, 11.5, &[spoken("がぎ", 1.5)]);
    assert_eq!(texts(&core), ["あいうえ", "か", "がぎ", "け"]);
    assert_one_chunk(&core, 10.5, 11.5);
}

#[test]
fn 複数のチャンクに掛かる範囲も1つのチャンクになる() {
    let mut core = core();
    recut(
        &mut core,
        0.5,
        11.0,
        &[spoken("いう", 0.5), spoken("か", 10.0)],
    );
    assert_eq!(texts(&core), ["あ", "いう", "か", "くけ"]);
    assert_one_chunk(&core, 0.5, 11.0);
}

#[test]
fn 切り出しで文字が出なければ何も変えない() {
    let mut core = core();
    let before = core.document().clone();
    let events = recut(&mut core, 1.0, 4.0, &[]);
    assert!(noticed(&events, "chunkNotHeard"));
    assert_eq!(core.document().segments(), before.segments());
    assert_eq!(core.document().chunks(), before.chunks());
    let short = core.recut_chunk(core.revision(), at(1.0), at(1.2));
    assert_eq!(code(&short.unwrap_err()), Some(RejectCode::NoValidTime));
}

#[test]
fn 切り出した段落の始まりは残る() {
    let mut core = core();
    let id = core.document().segments()[1].id().to_string();
    let broken = core.execute(&Command::BreakParagraph {
        base_doc_revision: core.revision(),
        at: contract::TextPos {
            segment_id: contract::Id16(id),
            offset: 0,
        },
        speakers: None,
    });
    assert_eq!(broken.0, CommandResult::Accepted);
    // 8.5 秒から聞かせる。
    recut(&mut core, 10.0, 11.0, &[spoken("かき", 1.5)]);
    assert_eq!(texts(&core), ["あいうえ", "かき", "くけ"]);
    let starts: Vec<bool> = core
        .document()
        .segments()
        .iter()
        .map(|s| s.marks().paragraph)
        .collect();
    assert_eq!(starts[1..], [true, false]);
}

#[test]
fn 範囲の文字だけを消し_1回で元に戻せる() {
    let mut core = core();
    let before = core.document().clone();
    let clear = |core: &mut Core, from: f64, to: f64| {
        core.execute(&Command::ClearRange {
            base_doc_revision: core.revision(),
            from: at(from),
            to: at(to),
        })
        .0
    };
    assert_eq!(clear(&mut core, 0.5, 11.0), CommandResult::Accepted);
    assert_eq!(texts(&core), ["あ", "くけ"]);
    assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    assert_eq!(core.document().segments(), before.segments());
    // 文字の無い所。
    assert!(code(&clear(&mut core, 5.0, 7.0)).is_some());
    // 全部消してもよい。
    assert_eq!(clear(&mut core, 0.0, 20.0), CommandResult::Accepted);
    assert_eq!(texts(&core), [] as [&str; 0]);
}

#[test]
fn 範囲の端で切れた音から出た隣の文字は重ねない() {
    // 「い」は 0.5 秒、「え」は 1.5 秒から。範囲のすぐ外にある。
    let mut core = core();
    let heard = [spoken("い", 0.65), spoken("さえ", 0.9)];
    recut(&mut core, 0.6, 1.45, &heard);
    assert_eq!(texts(&core), ["あい", "さ", "え", "かきくけ"]);

    // 文字の無い所から、次の発話の頭だけが出た (聞かせるのは 3.5 秒から)。
    let before = core.document().clone();
    let (job, _, _) = core
        .create_chunk(core.revision(), at(5.0), at(10.0))
        .unwrap();
    hear(&mut core, spoken("か", 6.45));
    let events = core.finish_job(job.id, None);
    assert!(noticed(&events, "chunkNotHeard"));
    assert_eq!(core.document().segments(), before.segments());

    // 「かき」のうち「か」だけに時刻がある（表示の書き換えで「き」は時刻が無い）。隣の発話は 10 秒から
    // でも、その頭の文字の時刻は 10.5 秒。
    let mut core = empty();
    let (job, _, _) = core.start_recognition().unwrap();
    let mut late = spoken("かきくけ", 10.0);
    late.char_times = vec![10.5, 10.7, 11.0, 11.5];
    hear(&mut core, late);
    core.finish_job(job.id, None);
    let (job, _, _) = core
        .create_chunk(core.revision(), at(5.0), at(10.0))
        .unwrap();
    let mut joined = spoken("かき", 6.45);
    joined.raw_text = Some("か木".into());
    hear(&mut core, joined);
    let events = core.finish_job(job.id, None);
    assert!(noticed(&events, "chunkNotHeard"), "{:?}", texts(&core));

    // 実機での値: 次の発話 (9.96 秒から) の頭の文字の時刻が、発話の始まりより前で、選んだ範囲の中にある。
    let mut core = empty();
    let (job, _, _) = core.start_recognition().unwrap();
    let mut early = spoken("本日の会議", 9.96);
    early.t0 = 8.8;
    early.char_times = vec![8.8, 9.38, 9.78, 10.18, 10.4];
    hear(&mut core, early);
    core.finish_job(job.id, None);
    assert_eq!(core.document().segments()[0].range().start().0, at(9.96).0);
    let (job, _, _) = core
        .create_chunk(core.revision(), at(4.466), at(9.96))
        .unwrap();
    // 聞かせるのは 2.966 秒から。
    let mut again = spoken("本日", 5.8);
    again.char_times = vec![5.8, 6.7];
    (again.speech_t0, again.speech_t1) = (6.98, 7.5);
    (again.t0, again.t1) = (5.8, 7.5);
    hear(&mut core, again);
    let events = core.finish_job(job.id, None);
    assert!(noticed(&events, "chunkNotHeard"), "{:?}", texts(&core));
}

#[test]
fn 発話の始まりに合わせた範囲で_時刻の早い頭の文字を落とさない() {
    // 実機での値: 発話の始まりは 2.858 秒だが、頭の文字の時刻は 2.654 秒と 2.874 秒。
    let first = AsrEvent {
        char_times: vec![0.5, 0.8, 1.2, 1.8],
        ..spoken("ですから", 0.5)
    };
    let second = |shift: f64, text: &str| AsrEvent {
        t0: 2.6 - shift,
        speech_t0: 2.858 - shift,
        t1: 7.0 - shift,
        speech_t1: 7.0 - shift,
        char_times: [2.654, 2.84, 3.2, 3.6, 4.0].map(|t| t - shift).to_vec(),
        ..spoken(text, 2.654 - shift)
    };
    // 前の発話とつながって 1 つの結果になることもある。聞かせるのは 1.358 秒から。
    let joined = |text: &str| AsrEvent {
        speech_t0: 0.1,
        t0: 0.1,
        t1: 5.6,
        speech_t1: 5.6,
        char_times: [1.8, 2.654, 2.84, 3.2, 3.6, 4.0]
            .map(|t| t - 1.358)
            .to_vec(),
        ..spoken(text, 0.4)
    };
    for (heard, expected) in [
        (second(1.358, "最初に先週"), "最初に先週"),
        (joined("ら最初に先週"), "最初に先週"),
        // 元の文字と違っても落とさない。前の発話の「ら」は入れない。
        (joined("ら再度は次週"), "再度は次週"),
    ] {
        let mut core = empty();
        let (job, _, _) = core.start_recognition().unwrap();
        hear(&mut core, first.clone());
        hear(&mut core, second(0.0, "最初に先週"));
        core.finish_job(job.id, None);
        assert_eq!(texts(&core), ["ですから", "最初に先週"]);
        let range = core.document().segments()[1].range();
        let (job, _, _) = core
            .recut_chunk(
                core.revision(),
                SamplePos(range.start().0),
                SamplePos(range.end().0),
            )
            .unwrap();
        hear(&mut core, heard);
        core.finish_job(job.id, None);
        assert_eq!(texts(&core), ["ですから", expected]);
    }
}

#[test]
fn 頭の文字の時刻がさらに早くても_末尾に次の頭が出ても_正しく切り出す() {
    // 実機での値を 10 秒ずらしたもの。次の「今月」の時刻は発話の始まりより 0.35 秒早い。
    let mut core = empty();
    let (job, _, _) = core.start_recognition().unwrap();
    let first = AsrEvent {
        t0: 8.0,
        speech_t0: 8.09,
        t1: 10.458,
        speech_t1: 10.4,
        char_times: vec![8.078, 8.3, 9.0, 9.782],
        ..spoken("予算通で", 8.0)
    };
    let second = AsrEvent {
        t0: 10.458,
        speech_t0: 10.636,
        t1: 13.0,
        speech_t1: 13.0,
        char_times: vec![10.286, 10.386, 10.9, 11.2, 11.6],
        ..spoken("今月の残り", 10.286)
    };
    hear(&mut core, first);
    hear(&mut core, second);
    core.finish_job(job.id, None);
    let (job, _, _) = core
        .recut_chunk(core.revision(), at(8.09), at(10.458))
        .unwrap();
    // 聞かせるのは 6.59 秒から。頭の「予」は 7.4 秒 (0.69 秒早い)。
    let again = AsrEvent {
        t0: 0.1,
        speech_t0: 0.1,
        t1: 5.3,
        speech_t1: 5.3,
        char_times: [7.4, 8.05, 9.0, 9.782, 10.062, 10.262]
            .map(|t| t - 6.59)
            .to_vec(),
        ..spoken("予算通で今月", 0.8)
    };
    hear(&mut core, again);
    core.finish_job(job.id, None);
    assert_eq!(texts(&core), ["予算通で", "今月の残り"]);
}

#[test]
fn 戻った時刻の文字を残し_話の途中では音を切らない() {
    // 実機での値。2 つの発話がつながった結果で、範囲の頭の「最」だけ時刻が聞かせた音の先頭になる。
    let mut core = empty();
    let (job, _, _) = core.start_recognition().unwrap();
    let first = AsrEvent {
        t0: 0.0,
        speech_t0: 0.2,
        t1: 2.7,
        speech_t1: 2.6,
        char_times: vec![1.6, 1.8, 2.0, 2.4, 2.5],
        ..spoken("を始めます", 1.6)
    };
    let second = AsrEvent {
        t0: 2.858,
        speech_t0: 2.858,
        t1: 7.082,
        speech_t1: 7.082,
        char_times: vec![2.654, 2.874, 3.114, 3.5, 3.7],
        ..spoken("最初に先週", 2.654)
    };
    let third = AsrEvent {
        speech_t1: 12.0,
        t1: 12.0,
        ..spoken("新しい", 7.5)
    };
    for event in [first, second, third] {
        hear(&mut core, event);
    }
    core.finish_job(job.id, None);
    let (job, input, _) = core
        .recut_chunk(core.revision(), at(2.858), at(7.082))
        .unwrap();
    // 1.358 秒から、次の発話の終わり (12 秒) の 0.5 秒後まで。
    let expected = usize::try_from(at(12.5).0 - at(1.358).0).unwrap();
    assert!(
        matches!(&input, RecognitionInput::Samples(s) if s.len().abs_diff(expected) < 4),
        "{input:?}"
    );
    let again = AsrEvent {
        t0: 0.0,
        speech_t0: 0.188,
        t1: 5.738,
        speech_t1: 5.358,
        char_times: [
            1.578, 1.738, 1.978, 2.378, 2.458, 1.358, 2.738, 3.058, 3.538, 3.738,
        ]
        .map(|t| t - 1.358)
        .to_vec(),
        ..spoken("を始めます最初に先週", 0.22)
    };
    hear(&mut core, again);
    core.finish_job(job.id, None);
    assert_eq!(texts(&core), ["を始めます", "最初に先週", "新しい"]);
}

/// 文字ごとの時刻を決めた Final。
fn timed(text: &str, speech: (f64, f64), times: &[f64], channel: i32) -> AsrEvent {
    AsrEvent {
        t0: speech.0,
        speech_t0: speech.0,
        t1: speech.1,
        speech_t1: speech.1,
        char_times: times.to_vec(),
        channel,
        ..spoken(text, speech.0)
    }
}

/// 時刻を、聞かせた音の始まり `start` からにする。
fn shifted(event: &AsrEvent, start: f64) -> AsrEvent {
    AsrEvent {
        t0: event.t0 - start,
        t1: event.t1 - start,
        speech_t0: event.speech_t0 - start,
        speech_t1: event.speech_t1 - start,
        char_times: event.char_times.iter().map(|t| t - start).collect(),
        ..event.clone()
    }
}

/// `before` を文字起こしした後、`[from, to)` を認識し直して `heard`（文書の時刻）が出たときの本文。
fn recut_heard(before: &[AsrEvent], from: f64, to: f64, heard: &[AsrEvent]) -> Vec<String> {
    let mut core = empty();
    let (job, _, _) = core.start_recognition().unwrap();
    for event in before {
        hear(&mut core, event.clone());
    }
    core.finish_job(job.id, None);
    let (job, _, _) = core.recut_chunk(core.revision(), at(from), at(to)).unwrap();
    let start = (from - 1.5).max(0.0);
    for event in heard {
        hear(&mut core, shifted(event, start));
    }
    core.finish_job(job.id, None);
    texts(&core).into_iter().map(str::to_owned).collect()
}

#[test]
fn もう一方のチャンネルの次の発話の頭を_範囲の中に重ねない() {
    // 実機での値: 右の「先」は、元の発話の始まり (7.42 秒) より 1.3 秒早く出る。
    let left = timed("最初に", (2.858, 7.082), &[2.9, 4.0, 6.0], 0);
    let right = timed("先週は雨", (7.42, 9.0), &[7.3, 7.6, 7.9, 8.4], 1);
    let again = timed("先週は雨", (6.478, 9.0), &[6.128, 6.868, 7.108, 8.4], 1);
    let after = recut_heard(
        &[left.clone(), right.clone()],
        2.858,
        7.082,
        &[left.clone(), again.clone()],
    );
    assert_eq!(after, ["最初に", "先週は雨"]);
    // 範囲の中で同じ言葉を別に言っていれば、残す。
    let own = timed("先週は雨", (3.0, 5.0), &[3.0, 3.5, 4.0, 4.5], 0);
    let after = recut_heard(&[own.clone(), right], 2.858, 7.082, &[own, again]);
    assert_eq!(after, ["先週は雨", "先週は雨"]);
}

#[test]
fn 端の文字の時刻が範囲の外へずれても_欠けも重なりもしない() {
    // 実機での値: 発話は 11.76 秒で終わるが、「た」の時刻は範囲の終わり 12.106 秒より後に出る。
    let own = timed(
        "作りました",
        (7.69, 11.76),
        &[10.2, 10.6, 10.9, 11.2, 11.5],
        0,
    );
    let other = timed("予算は", (12.2, 14.0), &[12.2, 12.6, 13.0], 1);
    let again = timed(
        "作りました",
        (7.69, 12.3),
        &[10.2, 10.6, 10.9, 11.53, 12.25],
        0,
    );
    let after = recut_heard(&[own, other], 7.69, 12.106, &[again]);
    assert_eq!(after, ["作りました", "予算は"]);

    // 範囲の終わりが発話の途中。後ろに残る「の通りで」が、範囲の中の時刻でも出る。
    let whole = timed(
        "予算は計画の通りで",
        (12.8, 17.0),
        &[13.4, 14.5, 14.8, 15.3, 15.5, 15.95, 16.2, 16.4, 16.6],
        0,
    );
    let again = timed(
        "予算は計画の通りで",
        (12.8, 17.0),
        &[
            13.376, 14.516, 14.756, 15.236, 15.396, 15.676, 15.8, 15.956, 16.116,
        ],
        0,
    );
    let after = recut_heard(&[whole], 12.106, 15.914, &[again]);
    assert_eq!(after, ["予算は計画", "の通りで"]);

    // 範囲の始まりが発話の途中。前に残った「先週」が、範囲の中の時刻でも出る。
    let whole = timed("先週は雨", (6.59, 9.0), &[6.6, 6.9, 7.3, 8.4], 1);
    let again = timed("先週は雨", (7.2, 9.0), &[7.2, 7.4, 7.6, 8.4], 1);
    let after = recut_heard(&[whole], 7.114, 13.194, &[again]);
    assert_eq!(after, ["先週", "は雨"]);
}

#[test]
fn 認識し直して文字が変わっても_範囲の外の文字は変えない() {
    // 合わない文字は、前後の合う文字と同じ側か、時刻のとおりに置く。
    let whole = timed(
        "予算は計画の通りで",
        (4.0, 8.5),
        &[4.0, 4.5, 5.0, 5.5, 6.0, 6.5, 7.0, 7.5, 8.0],
        0,
    );
    let again = timed(
        "予算が計画の通りで",
        (4.0, 8.5),
        &[4.0, 4.5, 4.9, 5.2, 5.6, 5.9, 6.2, 7.5, 8.0],
        0,
    );
    let after = recut_heard(&[whole], 4.0, 6.4, &[again]);
    assert_eq!(after, ["予算が計画", "の通りで"]);
}

#[test]
fn 認識し直した発話を_元の発話の始まりより前へ広げない() {
    // 実機での値: もう一方のチャンネルの発話は 15.13 秒からなのに、13.726 秒からと出る。
    let left = timed(
        "分かりました",
        (12.2, 14.6),
        &[12.2, 12.6, 13.0, 13.4, 13.8, 14.2],
        0,
    );
    let right = timed(
        "予算は計画",
        (15.13, 16.81),
        &[15.1, 15.4, 15.6, 16.0, 16.4],
        1,
    );
    let again = timed(
        "予算は計画",
        (13.726, 16.81),
        &[13.376, 14.516, 14.756, 16.0, 16.4],
        1,
    );
    let mut core = empty();
    let (job, _, _) = core.start_recognition().unwrap();
    hear(&mut core, left.clone());
    hear(&mut core, right);
    core.finish_job(job.id, None);
    let (job, _, _) = core
        .recut_chunk(core.revision(), at(12.106), at(15.914))
        .unwrap();
    for event in [left, again] {
        hear(&mut core, shifted(&event, 12.106 - 1.5));
    }
    core.finish_job(job.id, None);
    assert_eq!(texts(&core), ["分かりました", "予算は", "計画"]);
    let range = core.document().segments()[1].range();
    assert_eq!(range.start().0, at(15.13).0);
    assert_eq!(range.end().0, at(15.914).0);
}

#[test]
fn 範囲の端のわずかな切れ端に_長さの無い発話を残さない() {
    // 実機での値を 10 秒ずらしたもの: 発話は 10.11 秒まで、範囲は 10.106 秒まで。「す」の時刻は範囲の後。
    let own = timed(
        "割ほどです",
        (7.34, 10.11),
        &[7.4, 8.0, 8.8, 9.9, 10.108],
        1,
    );
    let again = timed(
        "割ほどです",
        (7.34, 10.122),
        &[7.4, 8.0, 8.8, 9.994, 10.154],
        1,
    );
    let after = recut_heard(&[own], 7.194, 10.106, &[again]);
    assert_eq!(after, ["割ほどです"]);
}
