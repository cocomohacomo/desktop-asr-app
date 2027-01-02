//! 本文上の論理位置。

use messages::tr;
use std::sync::Arc;

use crate::error::{DomainResult, ErrorKind, fail};
use crate::ids::SegmentId;
use crate::transcript::{Segment, TranscriptDocument};

/// 本文上の論理位置。Segmentと、そのSegment内の書記素オフセット（0〜len）で表す。
///
/// 表示上の折り返し・行には依存しない（16.24.1）。
/// Segment境界上の位置は、どちらのSegmentに属するかを `segment` で明示する。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextPosition {
    pub segment: SegmentId,
    pub offset: usize,
}

impl TextPosition {
    pub fn new(segment: SegmentId, offset: usize) -> Self {
        Self { segment, offset }
    }
}

/// 文字範囲（start ≦ end、文書順）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct TextRange {
    pub start: TextPosition,
    pub end: TextPosition,
}

impl TextRange {
    pub fn new(start: TextPosition, end: TextPosition) -> Self {
        Self { start, end }
    }
}

/// 編集結果。新しい文書と、編集後のキャレット論理位置（挿入先がない場合は `None`）。
#[derive(Debug, Clone)]
pub struct EditResult {
    pub document: TranscriptDocument,
    pub caret: Option<TextPosition>,
}

/// 位置を検証し、Segmentの文書順インデックスとSegmentを返す。
pub fn locate(
    document: &TranscriptDocument,
    position: TextPosition,
) -> DomainResult<(usize, Arc<Segment>)> {
    let Some(index) = document.index_of(position.segment) else {
        return fail(
            ErrorKind::UnknownSegment,
            tr!("domainPosition.locate", segment = position.segment),
        );
    };
    let segment = Arc::clone(&document.segments()[index]);
    if position.offset > segment.len() {
        return fail(
            ErrorKind::InvalidPosition,
            tr!(
                "domainPosition.locate2",
                position = format_args!("{:?}", position)
            ),
        );
    }
    Ok((index, segment))
}

/// 範囲を検証し、先頭・末尾Segmentの文書順インデックスを返す。
pub fn locate_range(
    document: &TranscriptDocument,
    range: TextRange,
) -> DomainResult<(usize, usize)> {
    let (first, _) = locate(document, range.start)?;
    let (last, _) = locate(document, range.end)?;
    if first > last || (first == last && range.start.offset > range.end.offset) {
        return fail(ErrorKind::InvalidRange, tr!("domainPosition.locateRange"));
    }
    Ok((first, last))
}
