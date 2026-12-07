//! 16.21.2, 16.24.3, 16.25 / AT-009: 文字編集。

use domain::testing::{aligned, chunk, doc, range, s, seg, sp, standard, texts, with_speakers};
use domain::{ErrorKind, SpeakerSpan, TextPosition, TextRange};
use editing::{delete, insert, replace};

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
        panic!("Segmentは1つ")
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
fn 貼り付けの改行は除去し書記素単位で挿入する() {
    let family = "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}";
    let d = doc(vec![chunk(1, 0, 100)], vec![seg(1, 0, 100, "ab", None)]);
    let result = insert(&d, at(1, 1), &format!("1\r\n2\n{family}")).unwrap();
    assert_eq!(
        result.document.segments()[0].text(),
        format!("a12{family}b")
    );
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
fn 置換で挿入先segmentがなくなる場合は操作全体を確定しない() {
    let d = standard();
    // 1 つのSegmentの全文の置換は、そのSegmentに残す（時間範囲はそのSegmentのもの）。
    let whole = replace(&d, span((1, 0), (1, 5)), "新しい文").unwrap();
    assert_eq!(texts(&whole.document), "新しい文|今日は|晴れです");
    assert_eq!(whole.document.segments()[0].id(), d.segments()[0].id());
    // 複数のSegmentがすべて空になる置換は確定しない。
    let error = replace(&d, span((1, 0), (2, 3)), "新しい文").unwrap_err();
    assert_eq!(error.kind, ErrorKind::NoTargetSegment);
    assert_eq!(texts(&d), "こんにちは|今日は|晴れです");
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
