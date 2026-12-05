//! 3チャンク再認識（16.2, 16.18.3, 16.19.6, ADR-0002 I-11〜I-13）。

use domain::recognition::{
    ContextSlot, RecognitionPlan, RecognizedSegment, apply_recognition, plan_recognition,
};
use domain::testing::{SequentialIdSource, c, chunk, doc, range, s, seg, sp};
use domain::{
    ErrorKind, LineageKind, SampleRange, TimePrecision, TranscriptChar, TranscriptDocument,
};

const SEC: u64 = 16_000;

/// 1 秒ずつの Chunk 4 つ（0〜4 秒）、音声は 5 秒（4〜5 秒は Chunk なし）。各 Chunk に Segment 1 つ。
fn four() -> TranscriptDocument {
    doc(
        (1..=4)
            .map(|n| chunk(n, u64::from(n - 1) * SEC, u64::from(n) * SEC))
            .collect(),
        (1..=4)
            .map(|n| {
                seg(
                    n,
                    u64::from(n - 1) * SEC + 1_000,
                    u64::from(n) * SEC - 1_000,
                    &format!("文{n}"),
                    Some(sp('a')),
                )
            })
            .collect(),
    )
}

type Span = (u64, u64);

fn audio(slot: ContextSlot) -> Option<Span> {
    match slot {
        ContextSlot::Null => None,
        ContextSlot::Audio(r) => Some((r.start().0, r.end().0)),
    }
}

fn spans(plan: &RecognitionPlan) -> (Option<Span>, Span, Option<Span>) {
    let t = plan.window.target();
    (
        audio(plan.window.before()),
        (t.start().0, t.end().0),
        audio(plan.window.after()),
    )
}

#[test]
fn 前後は隣のchunkまでで音声の端はnull() {
    let d = four();
    // 2 つ目の Chunk を対象: 前は 1 つ目、後ろは 3 つ目。
    let plan = plan_recognition(&d, 5 * SEC, range(SEC, 2 * SEC), SEC).unwrap();
    assert_eq!(
        spans(&plan),
        (Some((0, SEC)), (SEC, 2 * SEC), Some((2 * SEC, 3 * SEC)))
    );
    assert_eq!(plan.chunks, [c(1), c(2), c(3)]);
    assert_eq!(plan.segments, [s(1), s(2), s(3)]);

    // 先頭の Chunk: 前は Null。
    let plan = plan_recognition(&d, 5 * SEC, range(0, SEC), SEC).unwrap();
    assert_eq!(spans(&plan), (None, (0, SEC), Some((SEC, 2 * SEC))));
    // 末尾まで: 後ろは Null。
    let plan = plan_recognition(&d, 5 * SEC, range(3 * SEC, 5 * SEC), SEC).unwrap();
    assert_eq!(
        spans(&plan),
        (Some((2 * SEC, 3 * SEC)), (3 * SEC, 5 * SEC), None)
    );
}

#[test]
fn 短い区間は隣へ広げる() {
    let d = four();
    // 対象 0.25 秒 → 1 秒へ（後ろへ）。
    let plan = plan_recognition(&d, 5 * SEC, range(SEC, SEC + 4_000), SEC).unwrap();
    assert_eq!(plan.window.target(), range(SEC, 2 * SEC));
    // 対象の前が 0.5 秒しかない（Chunk の途中から）→ さらに前の境界まで。
    let plan = plan_recognition(&d, 5 * SEC, range(SEC + 8_000, 3 * SEC), SEC).unwrap();
    assert_eq!(audio(plan.window.before()), Some((0, SEC + 8_000)));
    // 末尾の手前 0.5 秒: 後ろは音声の末尾まで（それ以上は広げられない）。
    let plan = plan_recognition(&d, 5 * SEC, range(3 * SEC, 4 * SEC + 8_000), SEC).unwrap();
    assert_eq!(audio(plan.window.after()), Some((4 * SEC + 8_000, 5 * SEC)));
    // 音声より長い対象は作れない。
    assert_eq!(
        plan_recognition(&d, 5 * SEC, range(0, 6 * SEC), SEC)
            .unwrap_err()
            .kind,
        ErrorKind::InvalidRange
    );
}

#[test]
fn 端をまたぐsegmentは含めて広げる() {
    // Segment 2 が Chunk 2 と 3 にまたがる。
    let d = doc(
        (1..=4)
            .map(|n| chunk(n, u64::from(n - 1) * SEC, u64::from(n) * SEC))
            .collect(),
        vec![
            seg(1, 1_000, SEC - 1_000, "一", None),
            seg(2, SEC + 1_000, 2 * SEC + 8_000, "二", None),
            seg(3, 3 * SEC + 1_000, 4 * SEC - 1_000, "四", None),
        ],
    );
    // 対象 Chunk 1、後ろは Chunk 2 だが、Segment 2 が Chunk 3 へはみ出す → Chunk 3 の終わりまで。
    let plan = plan_recognition(&d, 4 * SEC, range(0, SEC), SEC).unwrap();
    assert_eq!(audio(plan.window.after()), Some((SEC, 3 * SEC)));
    assert_eq!(plan.chunks, [c(1), c(2), c(3)]);
    assert_eq!(plan.segments, [s(1), s(2)]);
}

fn result(start: u64, end: u64, text: &str) -> RecognizedSegment {
    RecognizedSegment {
        range: range(start, end),
        chars: domain::text::graphemes(text)
            .into_iter()
            .map(TranscriptChar::new)
            .collect(),
        precision: TimePrecision::Segment,
        language: None,
    }
}

#[test]
fn 結果で3つのchunkとsegmentを置き換えundoで戻る() {
    let d = four();
    let plan = plan_recognition(&d, 5 * SEC, range(SEC, 2 * SEC), SEC).unwrap();
    let mut ids = SequentialIdSource::default();
    let next = apply_recognition(
        &d,
        &plan,
        vec![
            result(SEC + 2_000, 2 * SEC + 4_000, "新しい二"),
            result(500, SEC, "新しい一"),
            // コンテキストの外へはみ出す部分は切る。
            result(2 * SEC + 8_000, 4 * SEC, "新しい三"),
        ],
        &mut ids,
    )
    .unwrap();

    let chunks: Vec<SampleRange> = next.chunks().iter().map(|c| c.range).collect();
    assert_eq!(
        chunks,
        [
            range(0, SEC),
            range(SEC, 2 * SEC),
            range(2 * SEC, 3 * SEC),
            range(3 * SEC, 4 * SEC)
        ]
    );
    assert!(next.chunk(c(4)).is_some(), "範囲外の Chunk は残る");
    assert!(
        next.chunk(c(1)).is_none() && next.chunk(c(2)).is_none(),
        "ID は新規"
    );
    let texts: Vec<&str> = next.segments().iter().map(|s| s.text()).collect();
    assert_eq!(texts, ["新しい一", "新しい二", "新しい三", "文4"]);
    assert_eq!(next.segments()[2].range(), range(2 * SEC + 8_000, 3 * SEC));
    assert!(
        next.segments()[..3]
            .iter()
            .all(|s| s.chars().iter().all(|c| c.speaker.is_none())),
        "話者は未割り当て"
    );
    let lineage = next.lineage().last().unwrap();
    assert_eq!(lineage.kind, LineageKind::ReRecognition);
    assert_eq!(lineage.source_ids.len(), 6);
    assert_eq!(lineage.result_ids.len(), 6);
    // 範囲外の Segment は同じもの（差分として 1 つの Undo 単位にできる）。
    assert!(std::sync::Arc::ptr_eq(
        &next.segments()[3],
        &d.segments()[3]
    ));
}

#[test]
fn 結果が空なら範囲の本文を消してchunkは残す() {
    let d = four();
    let plan = plan_recognition(&d, 5 * SEC, range(3 * SEC, 4 * SEC), SEC).unwrap();
    let next =
        apply_recognition(&d, &plan, Vec::new(), &mut SequentialIdSource::default()).unwrap();
    let texts: Vec<&str> = next.segments().iter().map(|s| s.text()).collect();
    assert_eq!(texts, ["文1", "文2"]);
    assert_eq!(next.chunks().len(), 2 + 3);
}

#[test]
fn 計画の対象が無くなっていれば何も変えない() {
    let d = four();
    let plan = plan_recognition(&d, 5 * SEC, range(SEC, 2 * SEC), SEC).unwrap();
    let other = doc(vec![chunk(9, 0, SEC)], vec![seg(9, 0, SEC, "別", None)]);
    assert!(
        apply_recognition(
            &other,
            &plan,
            Vec::new(),
            &mut SequentialIdSource::default()
        )
        .is_err()
    );
}
