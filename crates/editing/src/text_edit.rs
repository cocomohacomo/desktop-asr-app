//! 文字編集（16.21.2, 16.24.3, 16.25）。
//!
//! どの操作も、結果が不変条件を満たさない場合は失敗を返し、入力文書を変更しない。

use std::sync::Arc;

use domain::position::{locate, locate_range};
use domain::text;
use domain::{
    DomainError, DomainResult, EditResult, ErrorKind, TextPosition, TextRange, TranscriptChar,
    TranscriptDocument,
};

/// キャレット位置へ文字列を挿入する。改行は除去し、挿入位置のSegmentへ所属させる。
///
/// 追加文字の時刻は未割り当て。話者は直前文字（先頭なら直後文字）の話者を継承する。
/// 既存の書記素と結合してしまう挿入は拒否する（ADR-0002 I-10, `Segment::new` が検証）。
pub fn insert(
    document: &TranscriptDocument,
    position: TextPosition,
    input: &str,
) -> DomainResult<EditResult> {
    let (index, segment) = locate(document, position)?;
    let stripped = text::strip_line_breaks(input);
    let clusters = text::graphemes(&stripped);
    if clusters.is_empty() {
        return Ok(EditResult {
            document: document.clone(),
            caret: Some(position),
        });
    }

    let inherited = segment.chars()[position.offset.saturating_sub(1)].speaker;
    let mut chars = segment.chars().to_vec();
    chars.splice(
        position.offset..position.offset,
        clusters
            .iter()
            .map(|g| TranscriptChar::new(*g).with_speaker(inherited)),
    );

    let mut segments = document.segments().to_vec();
    segments[index] = Arc::new(segment.with_chars(chars)?.mark_edited(true));
    let caret = TextPosition::new(position.segment, position.offset + clusters.len());
    Ok(EditResult {
        document: document.with_segments(segments)?,
        caret: Some(caret),
    })
}

/// 文字範囲を削除する。Segmentをまたいでもよい。
///
/// 削除文字の時刻・話者のみ除去し、空になったSegmentは削除する。隣接Segmentは自動統合しない。
pub fn delete(document: &TranscriptDocument, range: TextRange) -> DomainResult<EditResult> {
    let (first, last) = locate_range(document, range)?;
    if range.start == range.end {
        return Ok(EditResult {
            document: document.clone(),
            caret: Some(range.start),
        });
    }

    let mut segments = document.segments().to_vec();
    let mut first_survives = false;
    let mut last_survives = false;
    for i in (first..=last).rev() {
        let segment = &document.segments()[i];
        let from = if i == first { range.start.offset } else { 0 };
        let to = if i == last {
            range.end.offset
        } else {
            segment.len()
        };
        let mut chars = segment.chars().to_vec();
        chars.drain(from..to);
        if chars.is_empty() {
            segments.remove(i);
            continue;
        }
        segments[i] = Arc::new(segment.with_chars(chars)?.mark_edited(true));
        first_survives |= i == first;
        last_survives |= i == last;
    }

    // 先頭Segmentが残れば削除開始位置、なければ末尾Segmentの先頭。どちらもなければ挿入先なし。
    let caret = if first_survives {
        Some(range.start)
    } else if last_survives {
        Some(TextPosition::new(range.end.segment, 0))
    } else {
        None
    };
    Ok(EditResult {
        document: document.with_segments(segments)?,
        caret,
    })
}

/// 範囲を文字列で置き換える（選択中の入力・貼り付け）。削除と挿入は一体で成功・失敗する。
///
/// 範囲内のSegmentがすべて空になり挿入先がない場合は、操作全体を確定しない（ADR-0002 I-1）。
pub fn replace(
    document: &TranscriptDocument,
    range: TextRange,
    input: &str,
) -> DomainResult<EditResult> {
    if text::strip_line_breaks(input).is_empty() {
        return delete(document, range);
    }
    // 1 つのSegmentの中の置換は、全文を置き換えてもそのSegmentに残す（時間範囲はそのSegmentのもの）。
    // 先に入力を挿入してから元の範囲を消すので、Segmentが空になることはない。
    if range.start.segment == range.end.segment && range.start.offset < range.end.offset {
        let inserted = insert(document, range.start, input)?;
        let Some(after) = inserted.caret else {
            return Ok(inserted);
        };
        let shift = after.offset - range.start.offset;
        let old = TextRange::new(
            after,
            TextPosition::new(range.end.segment, range.end.offset + shift),
        );
        let deleted = delete(&inserted.document, old)?;
        return Ok(EditResult {
            document: deleted.document,
            caret: Some(after),
        });
    }
    let deleted = delete(document, range)?;
    match deleted.caret {
        Some(caret) => insert(&deleted.document, caret, input),
        None => Err(DomainError::new(
            ErrorKind::NoTargetSegment,
            "選択範囲のSegmentがすべて削除されるため、入力文字の所属先Segmentがありません。",
        )),
    }
}
