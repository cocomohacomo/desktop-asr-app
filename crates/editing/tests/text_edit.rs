//! 16.21.2, 16.24.3, 16.25 / AT-009: 文字編集。

use domain::testing::{aligned, chunk, doc, range, s, seg, sp, standard, texts, with_speakers};
use domain::{ErrorKind, SpeakerSpan, TextPosition, TextRange};
use editing::{SegmentReplacements, delete, insert, replace};

fn at(segment: u32, offset: usize) -> TextPosition {
    TextPosition::new(s(segment), offset)
}

fn span(from: (u32, usize), to: (u32, usize)) -> TextRange {
    TextRange::new(at(from.0, from.1), at(to.0, to.1))
}

fn spans(parts: &[(usize, usize, char)]) -> Vec<SpeakerSpan> {
    parts
        .iter()
        .map(|&(start, len, who)| SpeakerSpan {
            start,
            len,
            speaker: Some(sp(who)),
        })
        .collect()
}

#[test]
fn 挿入文字は挿入位置のsegmentに属し時刻は未割り当て() {
    let d = doc(
        vec![chunk(1, 0, 16_000)],
        vec![aligned(1, 0, 16_000, "あいう", Some(sp('a')))],
    );
    let result = insert(&d, at(1, 1), "XY").unwrap();
    let [segment] = result.document.segments() else {
        panic!("発話は1つ")
    };
    assert_eq!(segment.text(), "あXYいう");
    assert!(segment.chars()[1].alignment.is_none());
    assert!(segment.chars()[2].alignment.is_none());
    assert!(segment.chars()[0].alignment.is_some());
    assert!(segment.chars()[3].alignment.is_some()); // 既存文字の時刻は維持
    assert_eq!(segment.range(), range(0, 16_000)); // 文字編集でSegment時間は変えない
    assert_eq!(result.caret, Some(at(1, 3)));
}

#[test]
fn 挿入文字は直前文字の話者を継承し先頭では直後文字の話者を継承する() {
    let d = doc(
        vec![chunk(1, 0, 100)],
        vec![with_speakers(
            1,
            0,
            100,
            &[("ab", Some(sp('a'))), ("cd", Some(sp('b')))],
        )],
    );
    let at_boundary = insert(&d, at(1, 2), "x").unwrap().document;
    assert_eq!(at_boundary.segments()[0].chars()[2].speaker, Some(sp('a')));
    let at_head = insert(&d, at(1, 0), "x").unwrap().document;
    assert_eq!(at_head.segments()[0].chars()[0].speaker, Some(sp('a')));
    let unassigned = doc(
        vec![chunk(1, 0, 100)],
        vec![with_speakers(1, 0, 100, &[("ab", None)])],
    );
    assert_eq!(
        insert(&unassigned, at(1, 1), "x")
            .unwrap()
            .document
            .segments()[0]
            .chars()[1]
            .speaker,
        None
    );
}

#[test]
fn 挿入によってspeaker_spanの境界を移動しない() {
    let d = doc(
        vec![chunk(1, 0, 100)],
        vec![with_speakers(
            1,
            0,
            100,
            &[("ab", Some(sp('a'))), ("cd", Some(sp('b')))],
        )],
    );
    let edited = insert(&d, at(1, 3), "x").unwrap().document;
    assert_eq!(
        edited.segments()[0].speaker_spans(),
        spans(&[(0, 2, 'a'), (2, 3, 'b')])
    );
}

#[test]
fn 貼り付けの各行は段落になり書記素単位で挿入する() {
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    let d = doc(vec![chunk(1, 0, 100)], vec![seg(1, 0, 100, "ab", None)]);
    let result = insert(&d, at(1, 1), &format!("1\r\n2\n\n{family}\n")).unwrap();
    assert_eq!(
        result.document.segments()[0].text(),
        format!("a12{family}b")
    );
    assert_eq!(result.document.segments()[0].paragraph_starts(), [2, 3]);
    assert_eq!(result.caret, Some(at(1, 4))); // 1, 2, 家族絵文字 = 3書記素
}

#[test]
fn 改行だけの挿入は文書を変えない() {
    let d = standard();
    let result = insert(&d, at(1, 1), "\r\n").unwrap();
    assert_eq!(result.caret, Some(at(1, 1)));
    assert!(std::sync::Arc::ptr_eq(
        &d.segments()[0],
        &result.document.segments()[0]
    ));
}

#[test]
fn 書記素クラスタを結合させる挿入は確定しない() {
    let d = doc(vec![chunk(1, 0, 100)], vec![seg(1, 0, 100, "ex", None)]);
    assert_eq!(
        insert(&d, at(1, 1), "\u{0301}").unwrap_err().kind,
        ErrorKind::GraphemeBoundary
    );
}

#[test]
fn 絵文字はひとつの単位で削除される() {
    let d = doc(
        vec![chunk(1, 0, 100)],
        vec![seg(1, 0, 100, "a\u{1F44D}\u{1F3FD}b", None)],
    );
    let result = delete(&d, span((1, 1), (1, 2))).unwrap();
    assert_eq!(result.document.segments()[0].text(), "ab");
}

#[test]
fn 削除は対象文字の時刻だけを除去し残りの対応を維持する() {
    let d = doc(
        vec![chunk(1, 0, 16_000)],
        vec![aligned(1, 0, 16_000, "あいうえ", None)],
    );
    let before = d.segments()[0].chars();
    let after = delete(&d, span((1, 1), (1, 3))).unwrap().document;
    assert_eq!(after.segments()[0].text(), "あえ");
    assert_eq!(
        after.segments()[0].chars()[0].alignment,
        before[0].alignment
    );
    assert_eq!(
        after.segments()[0].chars()[1].alignment,
        before[3].alignment
    );
}

#[test]
fn segmentをまたぐ削除は空になったsegmentだけを削除し隣接segmentを統合しない() {
    let d = standard(); // こんにちは|今日は|晴れです
    let result = delete(&d, span((1, 3), (3, 2))).unwrap();
    assert_eq!(texts(&result.document), "こんに|です");
    assert_eq!(
        result
            .document
            .segments()
            .iter()
            .map(|x| x.id())
            .collect::<Vec<_>>(),
        [s(1), s(3)]
    ); // IDは維持
    assert_eq!(result.caret, Some(at(1, 3)));
    assert_eq!(
        result.document.segments()[1].chars()[0].speaker,
        Some(sp('a'))
    ); // 残存文字の話者は維持
}

#[test]
fn 先頭segmentが空になった場合のキャレットは末尾segmentの先頭() {
    let result = delete(&standard(), span((1, 0), (2, 1))).unwrap();
    assert_eq!(texts(&result.document), "日は|晴れです");
    assert_eq!(result.caret, Some(at(2, 0)));
}

#[test]
fn 異なる話者のspanは削除後も統合せず同じ話者のspanは統合する() {
    let d = doc(
        vec![chunk(1, 0, 100)],
        vec![with_speakers(
            1,
            0,
            100,
            &[
                ("ab", Some(sp('a'))),
                ("cd", Some(sp('b'))),
                ("ef", Some(sp('a'))),
            ],
        )],
    );
    let partial = delete(&d, span((1, 1), (1, 3))).unwrap().document;
    assert_eq!(
        partial.segments()[0].speaker_spans(),
        spans(&[(0, 1, 'a'), (1, 1, 'b'), (2, 2, 'a')])
    );
    let whole = delete(&d, span((1, 2), (1, 4))).unwrap().document;
    assert_eq!(whole.segments()[0].speaker_spans(), spans(&[(0, 4, 'a')]));
}

#[test]
fn 発話を丸ごと含む置換は先頭のsegmentに残す() {
    let d = standard();
    // 1 つのSegmentの全文の置換は、そのSegmentに残す（時間範囲はそのSegmentのもの）。
    let whole = replace(&d, span((1, 0), (1, 5)), "新しい文").unwrap();
    assert_eq!(texts(&whole.document), "新しい文|今日は|晴れです");
    assert_eq!(whole.document.segments()[0].id(), d.segments()[0].id());
    // 複数のSegmentを丸ごと選んで打ったときも、先頭のSegmentに残す。
    let both = replace(&d, span((1, 0), (2, 3)), "新しい文").unwrap();
    assert_eq!(texts(&both.document), "新しい文|晴れです");
    assert_eq!(both.document.segments()[0].id(), d.segments()[0].id());
    assert_eq!(both.document.segments()[0].range(), d.segments()[0].range());
    assert_eq!(both.caret, Some(at(1, 4)));
}

#[test]
fn 段落の境目を含む削除は段落をつなげ段落の頭が消えたら次へ移す() {
    let flags = |d: &domain::TranscriptDocument| {
        d.segments()
            .iter()
            .map(|s| s.marks().paragraph)
            .collect::<Vec<_>>()
    };
    let d = domain::structure::set_paragraph(&standard(), s(2), true).unwrap();
    // 境目をまたいで消す: 1 つの段落になる。
    let joined = delete(&d, span((1, 2), (2, 1))).unwrap().document;
    assert_eq!(texts(&joined), "こん|日は|晴れです");
    assert_eq!(flags(&joined), [false, false, false]);
    // 段落の先頭の発話だけを消す: 次の発話が段落の先頭になる。
    let head = delete(&d, span((2, 0), (2, 3))).unwrap().document;
    assert_eq!(flags(&head), [false, true]);
    // 段落の終わりを消す: 次の段落はそのまま。
    let tail = delete(&d, span((1, 2), (1, 5))).unwrap().document;
    assert_eq!(flags(&tail), [false, true, false]);
    let whole = delete(&d, span((1, 0), (1, 5))).unwrap().document;
    assert_eq!(flags(&whole), [true, false]);
}

#[test]
fn 置換は選択範囲を削除して入力文字を挿入する() {
    let result = replace(&standard(), span((1, 2), (2, 2)), "ばんは、明").unwrap();
    assert_eq!(texts(&result.document), "こんばんは、明|は|晴れです");
}

#[test]
fn 範囲が逆順なら拒否する() {
    assert_eq!(
        delete(&standard(), span((2, 0), (1, 1))).unwrap_err().kind,
        ErrorKind::InvalidRange
    );
    assert_eq!(
        delete(&standard(), span((1, 9), (1, 9))).unwrap_err().kind,
        ErrorKind::InvalidPosition
    );
}

#[test]
fn 文字編集したsegmentは編集済みになる() {
    let d = standard();
    assert!(!d.segments()[0].is_edited());
    let edited = insert(&d, at(1, 0), "X").unwrap().document;
    assert!(edited.segments()[0].is_edited());
    assert!(!edited.segments()[1].is_edited());
    let deleted = delete(&d, span((1, 4), (2, 1))).unwrap().document;
    assert!(deleted.segments()[..2].iter().all(|x| x.is_edited()));
}

#[test]
fn まとめた置換は1つずつ適用したときと同じ文書になる() {
    use rand::rngs::StdRng;
    use rand::{Rng, SeedableRng};
    const WORDS: [Option<&str>; 5] = [
        None,
        Some("雨"),
        Some("か\u{3099}き"),
        Some(""),
        Some("長い語"),
    ];

    let mut rng = StdRng::seed_from_u64(20_261_225);
    let (mut accepted, mut rejected) = (0, 0);
    for _ in 0..500 {
        let base = doc(
            vec![chunk(1, 0, 200), chunk(2, 200, 400)],
            (0..4)
                .map(|n| {
                    let start = u64::from(n) * 100;
                    aligned(n + 1, start, start + 100, "今日は晴れ", Some(sp('a')))
                })
                .collect(),
        );
        let mut expected = Ok(base.clone());
        let mut batch = SegmentReplacements::new(&base);
        let mut actual = Ok(());
        for _ in 0..rng.random_range(1..8) {
            // 無い発話・範囲の外・本文を全部消す操作も混ぜる。
            let (id, from) = (rng.random_range(1..=5), rng.random_range(0..5));
            let range = span((id, from), (id, rng.random_range(0..=6)));
            let input = WORDS[rng.random_range(0..WORDS.len())];
            expected = expected.and_then(|d| {
                match input {
                    Some(input) => replace(&d, range, input),
                    None => delete(&d, range),
                }
                .map(|r| r.document)
            });
            actual = actual.and_then(|()| batch.apply(range, input));
        }
        match (expected, actual.and_then(|()| batch.finish())) {
            (Ok(expected), Ok(actual)) => {
                assert_eq!(expected.segments(), actual.segments());
                assert_eq!(expected.chunks(), actual.chunks());
                // 触れていない発話は同じ実体のまま（差分に入れない）。
                for edited in actual.segments().iter().filter(|s| !s.is_edited()) {
                    let original = base.segment(edited.id()).unwrap();
                    assert!(std::sync::Arc::ptr_eq(edited, original));
                }
                accepted += 1;
            }
            (Err(expected), Err(actual)) => {
                assert_eq!(expected.kind, actual.kind);
                rejected += 1;
            }
            (expected, actual) => panic!("{expected:?} / {actual:?}"),
        }
    }
    assert!(accepted > 50 && rejected > 50, "{accepted} / {rejected}");
}

/// 「|」で発話を、「¶」で段落の始まりを表す。
fn layout(d: &domain::TranscriptDocument) -> String {
    d.segments()
        .iter()
        .map(|s| {
            let head = if s.marks().paragraph { "¶" } else { "" };
            let body = s.chars().iter().map(|c| {
                let mark = if c.paragraph { "¶" } else { "" };
                format!("{mark}{}", c.text)
            });
            format!("{head}{}", body.collect::<String>())
        })
        .collect::<Vec<_>>()
        .join("|")
}

/// ab¶cd|ef
fn inner_break() -> domain::TranscriptDocument {
    let d = doc(
        vec![chunk(1, 0, 300)],
        vec![
            seg(1, 0, 100, "abcd", Some(sp('a'))),
            seg(2, 100, 200, "ef", Some(sp('a'))),
        ],
    );
    domain::structure::set_paragraph_starts(&d, s(1), &[2]).unwrap()
}

#[test]
fn 発話の途中の段落の印は文字の挿入と削除に付いて動く() {
    let d = inner_break();
    let edit = |r: domain::DomainResult<domain::EditResult>| layout(&r.unwrap().document);
    assert_eq!(edit(insert(&d, at(1, 1), "X")), "aXb¶cd|ef");
    assert_eq!(edit(insert(&d, at(1, 3), "X")), "ab¶cXd|ef");
    // 段落の頭への挿入は、その段落の頭になる。
    assert_eq!(edit(insert(&d, at(1, 2), "XY")), "ab¶XYcd|ef");
    assert_eq!(edit(insert(&d, at(1, 1), "X\nY")), "aX¶Yb¶cd|ef");
    for (from, to, expected) in [
        ((1, 0), (1, 1), "b¶cd|ef"),
        // 前の段落の終わりを消しても、次の段落はそのまま。
        ((1, 1), (1, 2), "a¶cd|ef"),
        ((1, 0), (1, 2), "¶cd|ef"),
        // 段落の頭が消えたら次の文字が頭になる。
        ((1, 2), (1, 3), "ab¶d|ef"),
        ((1, 2), (1, 4), "ab|¶ef"),
        ((1, 2), (2, 1), "ab|¶f"),
        // 境目を含めて消すとつながる。
        ((1, 1), (1, 3), "ad|ef"),
        ((1, 1), (2, 1), "a|f"),
        ((1, 0), (1, 4), "ef"),
    ] {
        assert_eq!(
            edit(delete(&d, span(from, to))),
            expected,
            "{from:?} {to:?}"
        );
    }
}

#[test]
fn 発話の途中の段落の印は置換でも正しい所に残る() {
    let d = inner_break();
    for (from, to, input, expected) in [
        ((1, 2), (1, 3), "X", "ab¶Xd|ef"),
        ((1, 1), (1, 3), "X", "aXd|ef"),
        ((1, 1), (1, 2), "X", "aX¶cd|ef"),
        ((1, 0), (1, 4), "X\r\nY\r\n", "X¶Y|ef"),
        ((1, 2), (2, 1), "X", "ab¶X|f"),
        ((1, 1), (2, 1), "X\nY", "aX¶Y|f"),
    ] {
        let next = replace(&d, span(from, to), input).unwrap().document;
        assert_eq!(layout(&next), expected, "{from:?} {to:?} {input:?}");
    }
}
