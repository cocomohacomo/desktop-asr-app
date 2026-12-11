//! Segment・Chunk の構造編集と話者操作（16.21.7, 16.22.2〜16.22.3, 6.5）。
//!
//! どの操作も、結果が不変条件を満たさない場合は失敗を返し、入力文書を変更しない（全体ロールバック）。

use std::sync::Arc;

use crate::error::{DomainResult, ErrorKind, fail};
use crate::ids::{ChunkId, Id16, IdSource, SegmentId, SpeakerId};
use crate::position::{EditResult, TextPosition, locate};
use crate::timeline::SampleRange;
use crate::transcript::{
    Chunk, LineageKind, LineageRecord, Segment, TimePrecision, TranscriptChar, TranscriptDocument,
};

/// キャレット位置でSegmentを分割する。両側に新しいIDを発行し、系譜を記録する。
///
/// 時間範囲は、Segment精度なら右側先頭文字の文字時刻を境界とし、決定できない場合は分割しない
/// （ADR-0002 I-2, I-3）。Chunk精度のSegmentは両側が元の範囲を共有する（16.31, I-4）。
pub fn split_segment(
    document: &TranscriptDocument,
    position: TextPosition,
    ids: &mut dyn IdSource,
) -> DomainResult<EditResult> {
    let (index, segment) = locate(document, position)?;
    if position.offset == 0 || position.offset >= segment.len() {
        return fail(
            ErrorKind::SplitAtEdge,
            "Segmentの先頭・末尾では分割できません（空Segmentを作らない）。",
        );
    }

    let (left_chars, right_chars) = segment.chars().split_at(position.offset);
    let (left_range, right_range) = split_ranges(&segment, left_chars, right_chars)?;

    let left_id = SegmentId(new_id(document, ids, &[]));
    let right_id = SegmentId(new_id(document, ids, &[left_id.0]));
    let language = segment.language().map(str::to_owned);
    let left = Segment::new(
        left_id,
        left_range,
        left_chars.to_vec(),
        segment.precision(),
        language.clone(),
    )?
    .mark_edited(segment.is_edited());
    let right = Segment::new(
        right_id,
        right_range,
        right_chars.to_vec(),
        segment.precision(),
        language,
    )?
    .mark_edited(segment.is_edited());

    let mut segments = document.segments().to_vec();
    segments.splice(index..=index, [Arc::new(left), Arc::new(right)]);
    let mut lineage = document.lineage().to_vec();
    lineage.push(Arc::new(LineageRecord {
        kind: LineageKind::SegmentSplit,
        source_ids: vec![segment.id().0],
        result_ids: vec![left_id.0, right_id.0],
    }));

    let doc = document.with_parts(document.chunks().to_vec(), segments, lineage)?;
    Ok(EditResult {
        document: doc,
        caret: Some(TextPosition::new(right_id, 0)),
    })
}

/// 文書順で連続するSegmentを1つに結合する。
///
/// 文字・文字時刻・話者は文字順に統合し、時間範囲は元Segmentの最小開始〜最大終了とする（16.22 #16）。
/// 新しいIDを発行し、系譜を記録する。精度・言語の扱いは ADR-0002 I-5。
pub fn merge_segments(
    document: &TranscriptDocument,
    segment_ids: &[SegmentId],
    ids: &mut dyn IdSource,
) -> DomainResult<EditResult> {
    if segment_ids.len() < 2 {
        return fail(
            ErrorKind::MergeTooFew,
            "結合には2つ以上のSegmentが必要です。",
        );
    }
    let mut indexes = Vec::with_capacity(segment_ids.len());
    for &id in segment_ids {
        let Some(i) = document.index_of(id) else {
            return fail(
                ErrorKind::UnknownSegment,
                format!("Segmentがありません: {id}"),
            );
        };
        indexes.push(i);
    }
    indexes.sort_unstable();
    indexes.dedup();
    if indexes.len() < 2 {
        return fail(
            ErrorKind::MergeTooFew,
            "結合には2つ以上のSegmentが必要です。",
        );
    }
    if indexes.windows(2).any(|w| w[1] != w[0] + 1) {
        return fail(
            ErrorKind::MergeNotAdjacent,
            "隣接していないSegmentは結合できません（間のSegmentを暗黙に結合しない）。",
        );
    }

    let sources: Vec<&Arc<Segment>> = indexes.iter().map(|&i| &document.segments()[i]).collect();
    let range = sources
        .iter()
        .skip(1)
        .fold(sources[0].range(), |acc, s| acc.hull(&s.range()));
    let precision = if sources
        .iter()
        .all(|s| s.precision() == TimePrecision::Segment)
    {
        TimePrecision::Segment
    } else {
        TimePrecision::ChunkFallback
    };
    let language = if sources
        .iter()
        .all(|s| s.language() == sources[0].language())
    {
        sources[0].language().map(str::to_owned)
    } else {
        None
    };
    let chars: Vec<TranscriptChar> = sources
        .iter()
        .flat_map(|s| s.chars().iter().cloned())
        .collect();

    let merged_id = SegmentId(new_id(document, ids, &[]));
    let merged = Segment::new(merged_id, range, chars, precision, language)?
        .mark_edited(sources.iter().any(|s| s.is_edited()));

    let first = indexes[0];
    let mut segments = document.segments().to_vec();
    segments.splice(first..first + indexes.len(), [Arc::new(merged)]);
    let mut lineage = document.lineage().to_vec();
    lineage.push(Arc::new(LineageRecord {
        kind: LineageKind::SegmentMerge,
        source_ids: sources.iter().map(|s| s.id().0).collect(),
        result_ids: vec![merged_id.0],
    }));

    let doc = document.with_parts(document.chunks().to_vec(), segments, lineage)?;
    Ok(EditResult {
        document: doc,
        caret: Some(TextPosition::new(merged_id, sources[0].len())),
    })
}

/// 選択Segmentを、文書順で連続するグループに分ける（16.22 #13: 非連続の間を暗黙に結合しない）。
/// 文書にないIDは無視する。
pub fn group_contiguous(
    document: &TranscriptDocument,
    selection: &[SegmentId],
) -> Vec<Vec<SegmentId>> {
    let mut indexes: Vec<usize> = selection
        .iter()
        .filter_map(|&id| document.index_of(id))
        .collect();
    indexes.sort_unstable();
    indexes.dedup();

    let mut groups: Vec<Vec<SegmentId>> = Vec::new();
    let mut previous: Option<usize> = None;
    for i in indexes {
        let id = document.segments()[i].id();
        match (previous, groups.last_mut()) {
            (Some(p), Some(group)) if i == p + 1 => group.push(id),
            _ => groups.push(vec![id]),
        }
        previous = Some(i);
    }
    groups
}

/// 文書全体で `from` の話者を `to` に付け替える（話者の統合, UX-05）。
/// 文字・時刻・Segment 構成は変えない。参照が無ければ文書は変わらない。
pub fn replace_speaker(
    document: &TranscriptDocument,
    from: SpeakerId,
    to: Option<SpeakerId>,
) -> DomainResult<TranscriptDocument> {
    let mut segments = document.segments().to_vec();
    for (index, segment) in document.segments().iter().enumerate() {
        if !segment.chars().iter().any(|c| c.speaker == Some(from)) {
            continue;
        }
        let chars = segment
            .chars()
            .iter()
            .cloned()
            .map(|c| {
                if c.speaker == Some(from) {
                    c.with_speaker(to)
                } else {
                    c
                }
            })
            .collect();
        segments[index] = Arc::new(segment.with_chars(chars)?);
    }
    document.with_segments(segments)
}

/// 指定Segmentの全文字の話者を変更する（`None` は未割り当て）。対象全体で1操作（16.29.2）。
pub fn assign_speaker(
    document: &TranscriptDocument,
    segment_ids: &[SegmentId],
    speaker: Option<SpeakerId>,
) -> DomainResult<EditResult> {
    let mut segments = document.segments().to_vec();
    for &id in segment_ids {
        let Some(index) = document.index_of(id) else {
            return fail(
                ErrorKind::UnknownSegment,
                format!("Segmentがありません: {id}"),
            );
        };
        let segment = &document.segments()[index];
        let chars = segment
            .chars()
            .iter()
            .cloned()
            .map(|c| c.with_speaker(speaker))
            .collect();
        segments[index] = Arc::new(segment.with_chars(chars)?);
    }
    Ok(EditResult {
        document: document.with_segments(segments)?,
        caret: None,
    })
}

/// キャレットが属する speaker span だけの話者を変更する（16.22 #8）。
/// キャレットが文字間にある場合は直前文字（先頭なら先頭文字）の span を対象とする（ADR-0002 I-9）。
pub fn assign_speaker_to_span_at(
    document: &TranscriptDocument,
    position: TextPosition,
    speaker: Option<SpeakerId>,
) -> DomainResult<EditResult> {
    let (index, segment) = locate(document, position)?;
    let char_index = position.offset.saturating_sub(1);
    let span = segment
        .speaker_spans()
        .into_iter()
        .find(|s| s.start <= char_index && char_index < s.end())
        .expect("空でないSegmentの各文字はいずれかのspanに属する");

    let mut chars = segment.chars().to_vec();
    for c in &mut chars[span.start..span.end()] {
        c.speaker = speaker;
    }
    let mut segments = document.segments().to_vec();
    segments[index] = Arc::new(segment.with_chars(chars)?);
    Ok(EditResult {
        document: document.with_segments(segments)?,
        caret: Some(position),
    })
}

/// 隣接（端点が接する）Chunkを結合する（6.5, 16.3, ADR-0002 I-7）。
///
/// Segmentは変更せず、関連は時間範囲の交差から再導出される。時刻のオフセット加算・再基準化は行わない。
/// 再認識との一体化は P3-02 で扱う。
pub fn merge_chunks(
    document: &TranscriptDocument,
    chunk_ids: &[ChunkId],
    ids: &mut dyn IdSource,
) -> DomainResult<TranscriptDocument> {
    let mut targets: Vec<Chunk> = Vec::new();
    for &id in chunk_ids {
        let Some(chunk) = document.chunk(id) else {
            return fail(ErrorKind::UnknownChunk, format!("Chunkがありません: {id}"));
        };
        if !targets.contains(chunk) {
            targets.push(*chunk);
        }
    }
    if targets.len() < 2 {
        return fail(ErrorKind::MergeTooFew, "結合には2つ以上のChunkが必要です。");
    }
    targets.sort_by_key(|c| c.range.start());
    if targets
        .windows(2)
        .any(|w| w[0].range.end() != w[1].range.start())
    {
        return fail(
            ErrorKind::ChunksNotAdjacent,
            "隣接していないChunkは結合できません。",
        );
    }

    let merged_id = ChunkId(new_id(document, ids, &[]));
    let range = SampleRange::from_positions(
        targets[0].range.start(),
        targets[targets.len() - 1].range.end(),
    )
    .expect("接している範囲の結合は有効");
    let mut chunks: Vec<Chunk> = document
        .chunks()
        .iter()
        .filter(|c| !targets.contains(c))
        .copied()
        .collect();
    chunks.push(Chunk {
        id: merged_id,
        range,
    });

    let mut lineage = document.lineage().to_vec();
    lineage.push(Arc::new(LineageRecord {
        kind: LineageKind::ChunkMerge,
        source_ids: targets.iter().map(|c| c.id.0).collect(),
        result_ids: vec![merged_id.0],
    }));
    document.with_parts(chunks, document.segments().to_vec(), lineage)
}

fn split_ranges(
    segment: &Segment,
    left: &[TranscriptChar],
    right: &[TranscriptChar],
) -> DomainResult<(SampleRange, SampleRange)> {
    if segment.precision() == TimePrecision::ChunkFallback {
        return Ok((segment.range(), segment.range()));
    }
    let undetermined = || {
        fail(
            ErrorKind::SplitTimeUndetermined,
            "分割位置の音声時刻を既存の文字時刻から決定できないため分割できません（時刻を推測しない）。",
        )
    };

    let Some(boundary) = right[0].alignment.map(|a| a.start) else {
        return undetermined();
    };
    // 文字時刻の順序が分割位置と矛盾する場合も確定しない。
    let consistent = left
        .iter()
        .all(|c| c.alignment.is_none_or(|a| a.start < boundary))
        && right
            .iter()
            .all(|c| c.alignment.is_none_or(|a| a.start >= boundary));
    match (
        SampleRange::from_positions(segment.range().start(), boundary),
        SampleRange::from_positions(boundary, segment.range().end()),
    ) {
        (Some(l), Some(r)) if consistent => Ok((l, r)),
        _ => undetermined(),
    }
}

fn new_id(document: &TranscriptDocument, ids: &mut dyn IdSource, reserved: &[Id16]) -> Id16 {
    ids.new_id(&|id| document.is_id_taken(id) || reserved.contains(&id))
}
