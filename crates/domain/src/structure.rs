//! Segment・Chunk の構造編集と話者操作（16.21.7, 16.22.2〜16.22.3, 6.5）。
//!
//! どの操作も、結果が不変条件を満たさない場合は失敗を返し、入力文書を変更しない（全体ロールバック）。

use messages::tr;
use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::sync::Arc;

use crate::error::{DomainResult, ErrorKind, fail};
use crate::ids::{ChunkId, Id16, IdSource, SegmentId, SpeakerId};
use crate::position::{EditResult, TextPosition, locate};
use crate::timeline::{SamplePosition, SampleRange};
use crate::transcript::{
    CharAlignment, Chunk, LineageKind, LineageRecord, Segment, SegmentMarks, TimePrecision,
    TranscriptChar, TranscriptDocument,
};

/// キャレット位置でSegmentを分割する。両側に新しいIDを発行し、系譜を記録する。
///
/// 時間範囲は、Segment精度なら右側先頭文字の文字時刻を境界とし、無ければ近くの時刻のある文字を使う。
/// 使える文字時刻がひとつも無ければ、文字の割合で見積もった位置で分ける（ADR-0002 I-22）。
/// 音の長さが足りず見積もれないときだけ、分割しない（Chunk精度なら両側が元の範囲を共有する, 16.31, I-4）。
/// 境界がChunkの内側なら、Chunkも同じ位置で分ける（I-16）。
pub fn split_segment(
    document: &TranscriptDocument,
    position: TextPosition,
    ids: &mut dyn IdSource,
) -> DomainResult<EditResult> {
    let (index, segment) = locate(document, position)?;
    if position.offset == 0 || position.offset >= segment.len() {
        return fail(ErrorKind::SplitAtEdge, tr!("domainStructure.splitSegment"));
    }

    let (left_chars, right_chars) = segment.chars().split_at(position.offset);
    let (mut left_chars, mut right_chars) = (left_chars.to_vec(), right_chars.to_vec());
    let measured = split_time(&segment, &left_chars, &right_chars);
    let estimated = match measured {
        Some(_) => None,
        None => estimated_time(document, index, position.offset),
    };
    let boundary = measured.or(estimated.as_ref().map(|(at, _)| *at));
    let ranges = boundary.and_then(|at| {
        Some((
            SampleRange::from_positions(segment.range().start(), at)?,
            SampleRange::from_positions(at, segment.range().end())?,
        ))
    });
    let (left_range, right_range) = match ranges {
        Some(ranges) => {
            // 本文の側と音の側が違う文字は、時刻を外す。
            for c in &mut left_chars {
                c.alignment = c.alignment.filter(|a| a.start < ranges.1.start());
            }
            for c in &mut right_chars {
                c.alignment = c.alignment.filter(|a| a.start >= ranges.1.start());
            }
            ranges
        }
        None if segment.precision() == TimePrecision::ChunkFallback => {
            (segment.range(), segment.range())
        }
        None => {
            return fail(
                ErrorKind::SplitTimeUndetermined,
                tr!("domainStructure.splitSegment2"),
            );
        }
    };

    let paragraph = right_chars[0].paragraph;
    let left_id = SegmentId(new_id(document, ids, &[]));
    let right_id = SegmentId(new_id(document, ids, &[left_id.0]));
    let language = segment.language().map(str::to_owned);
    let left = Segment::new(
        left_id,
        left_range,
        left_chars,
        segment.precision(),
        language.clone(),
    )?
    .mark_edited(segment.is_edited())
    // 見出し・メモは前の発話に残し、確認済みは両方に引き継ぐ。
    .with_marks(segment.marks().clone());
    let right = Segment::new(
        right_id,
        right_range,
        right_chars,
        segment.precision(),
        language,
    )?
    .mark_edited(segment.is_edited())
    .with_marks(SegmentMarks {
        reviewed: segment.marks().reviewed,
        paragraph,
        ..SegmentMarks::default()
    });

    let mut segments = document.segments().to_vec();
    // 同じChunkの範囲を共有していた発話も、見積もった位置の前後に合わせる。
    if let (Some(_), Some((_, shared))) = (&ranges, &estimated) {
        for i in shared.clone().filter(|&i| i != index) {
            let range = if i < index { left_range } else { right_range };
            segments[i] = Arc::new(segments[i].with_range(range));
        }
    }
    segments.splice(index..=index, [Arc::new(left), Arc::new(right)]);
    let mut chunks = document.chunks().to_vec();
    let mut record = LineageRecord {
        kind: LineageKind::SegmentSplit,
        source_ids: vec![segment.id().0],
        result_ids: vec![left_id.0, right_id.0],
    };
    if ranges.is_some() {
        cut_chunk(document, &mut chunks, right_range.start(), ids, &mut record);
    }
    let mut lineage = document.lineage().to_vec();
    lineage.push(Arc::new(record));

    let doc = document.with_parts(chunks, segments, lineage)?;
    Ok(EditResult {
        document: doc,
        caret: Some(TextPosition::new(right_id, 0)),
    })
}

/// 文書順で連続するSegmentを1つに結合する。
///
/// 文字・文字時刻・話者は文字順に統合し、時間範囲は元Segmentの最小開始〜最大終了とする（16.22 #16）。
/// 新しいIDを発行し、系譜を記録する。精度・言語の扱いは ADR-0002 I-5。
/// 発話の分割と一緒に分けたChunkの境界が間にあれば、それも結合する（認識が作った境界は残す, I-16）。
pub fn merge_segments(
    document: &TranscriptDocument,
    segment_ids: &[SegmentId],
    ids: &mut dyn IdSource,
) -> DomainResult<EditResult> {
    if segment_ids.len() < 2 {
        return fail(ErrorKind::MergeTooFew, tr!("domainStructure.mergeSegments"));
    }
    let mut indexes = Vec::with_capacity(segment_ids.len());
    for &id in segment_ids {
        let Some(i) = document.index_of(id) else {
            return fail(
                ErrorKind::UnknownSegment,
                tr!("domainStructure.mergeSegments2", id = id),
            );
        };
        indexes.push(i);
    }
    indexes.sort_unstable();
    indexes.dedup();
    if indexes.len() < 2 {
        return fail(ErrorKind::MergeTooFew, tr!("domainStructure.mergeSegments"));
    }
    if indexes.windows(2).any(|w| w[1] != w[0] + 1) {
        return fail(
            ErrorKind::MergeNotAdjacent,
            tr!("domainStructure.mergeSegments3"),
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
        .mark_edited(sources.iter().any(|s| s.is_edited()))
        .with_marks(merged_marks(&sources));

    let first = indexes[0];
    let mut segments = document.segments().to_vec();
    segments.splice(first..first + indexes.len(), [Arc::new(merged)]);
    let mut lineage = document.lineage().to_vec();
    lineage.push(Arc::new(LineageRecord {
        kind: LineageKind::SegmentMerge,
        source_ids: sources.iter().map(|s| s.id().0).collect(),
        result_ids: vec![merged_id.0],
    }));

    let mut doc = document.with_parts(document.chunks().to_vec(), segments, lineage)?;
    let origins = split_origins(document);
    for at in sources
        .windows(2)
        .filter_map(|pair| split_boundary(document, &origins, pair[0], pair[1]))
    {
        doc = merge_chunks_at(&doc, at, ids)?;
    }
    Ok(EditResult {
        document: doc,
        caret: Some(TextPosition::new(merged_id, sources[0].len())),
    })
}

/// `at` で接する2つのChunkを結合する。
fn merge_chunks_at(
    document: &TranscriptDocument,
    at: SamplePosition,
    ids: &mut dyn IdSource,
) -> DomainResult<TranscriptDocument> {
    let touching: Vec<ChunkId> = document
        .chunks()
        .iter()
        .filter(|c| c.range.end() == at || c.range.start() == at)
        .map(|c| c.id)
        .collect();
    merge_chunks(document, &touching, ids)
}

/// `at` を内側に含むChunkを `at` で2つに分ける。元のIDと新しいIDを系譜 `record` の最後に並べる
/// （系譜の種類は増やさない。Chunkの分は、元が最後の1つ、結果が最後の2つ）。
/// `at` がChunkの端・外なら何もしない。
fn cut_chunk(
    document: &TranscriptDocument,
    chunks: &mut Vec<Chunk>,
    at: SamplePosition,
    ids: &mut dyn IdSource,
    record: &mut LineageRecord,
) -> bool {
    let found = chunks
        .iter()
        .position(|c| c.range.start() < at && at < c.range.end());
    let Some(index) = found else { return false };
    let source = chunks[index];
    let (Some(left), Some(right)) = (
        SampleRange::from_positions(source.range.start(), at),
        SampleRange::from_positions(at, source.range.end()),
    ) else {
        return false;
    };
    record.source_ids.push(source.id.0);
    let halves = [left, right].map(|range| {
        let id = new_id(document, ids, &record.result_ids);
        record.result_ids.push(id);
        Chunk {
            id: ChunkId(id),
            range,
        }
    });
    chunks.splice(index..=index, halves);
    true
}

/// 発話の分割で作った発話・Chunkから、分ける前のIDを引く表（分けたものでなければ載せない）。
/// 同じ元から分けたものどうしを結合したものも、その元から分けたものとして扱う
/// （2 か所で分けて順につなげ直しても、最初の境界まで戻せるようにする）。
fn split_origins(document: &TranscriptDocument) -> HashMap<Id16, Id16> {
    let mut origins: HashMap<Id16, Id16> = HashMap::new();
    for record in document.lineage() {
        let origin = |id: &Id16| origins.get(id).copied().unwrap_or(*id);
        match record.kind {
            // 結果は [発話, 発話]・[発話, 発話, Chunk, Chunk]・[Chunk, Chunk] のどれかで、元はその半分。
            LineageKind::SegmentSplit => {
                let from: Vec<Id16> = record.source_ids.iter().map(origin).collect();
                for (&result, &from) in record
                    .result_ids
                    .iter()
                    .zip(from.iter().flat_map(|id| [id, id]))
                {
                    origins.insert(result, from);
                }
            }
            LineageKind::SegmentMerge | LineageKind::ChunkMerge => {
                let mut from = record.source_ids.iter().map(origin);
                if let (Some(first), Some(&result)) = (from.next(), record.result_ids.first())
                    && from.all(|id| id == first)
                {
                    origins.insert(result, first);
                }
            }
            LineageKind::ReRecognition => {}
        }
    }
    origins
}

/// `a` と `b` が、同じものを分けてできたか。
fn same_origin(origins: &HashMap<Id16, Id16>, a: Id16, b: Id16) -> bool {
    origins.get(&a).unwrap_or(&a) == origins.get(&b).unwrap_or(&b)
}

/// `left` と `right` の間にある、発話の分割と一緒に作ったChunkの境界。無ければ `None`。
fn split_boundary(
    document: &TranscriptDocument,
    origins: &HashMap<Id16, Id16>,
    left: &Segment,
    right: &Segment,
) -> Option<SamplePosition> {
    let at = |segment: &Segment| {
        document
            .chunks()
            .iter()
            .find(|c| c.range.contains(segment.range().start()))
    };
    let (before, after) = (at(left)?, at(right)?);
    (before.range.end() == after.range.start() && same_origin(origins, before.id.0, after.id.0))
        .then_some(after.range.start())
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
                tr!("domainStructure.mergeSegments2", id = id),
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
        .expect("空でない発話の各文字はいずれかのspanに属する");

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
            return fail(
                ErrorKind::UnknownChunk,
                tr!("domainStructure.mergeChunks", id = id),
            );
        };
        if !targets.contains(chunk) {
            targets.push(*chunk);
        }
    }
    if targets.len() < 2 {
        return fail(ErrorKind::MergeTooFew, tr!("domainStructure.mergeChunks2"));
    }
    targets.sort_by_key(|c| c.range.start());
    if targets
        .windows(2)
        .any(|w| w[0].range.end() != w[1].range.start())
    {
        return fail(
            ErrorKind::ChunksNotAdjacent,
            tr!("domainStructure.mergeChunks3"),
        );
    }
    replace_with_one_chunk(document, &targets, ids)
}

/// 時刻順のChunk `targets`（1つ以上）を、間の隙間も含む1つのChunkにする。
fn replace_with_one_chunk(
    document: &TranscriptDocument,
    targets: &[Chunk],
    ids: &mut dyn IdSource,
) -> DomainResult<TranscriptDocument> {
    let merged_id = ChunkId(new_id(document, ids, &[]));
    let range = targets
        .iter()
        .skip(1)
        .fold(targets[0].range, |all, c| all.hull(&c.range));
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

/// 文書順で連続する発話 `segment_ids` を1つに結合し、それらに掛かるChunkも、間の無音ごと
/// 1つにする（ADR-0002 I-20）。Chunkが2つ以上でなければ結合しない。結合した発話のIDも返す。
pub fn join_into_chunk(
    document: &TranscriptDocument,
    segment_ids: &[SegmentId],
    ids: &mut dyn IdSource,
) -> DomainResult<(TranscriptDocument, SegmentId)> {
    let Some(&first) = segment_ids.first() else {
        return fail(ErrorKind::MergeTooFew, tr!("domainStructure.joinIntoChunk"));
    };
    let (joined, id) = if segment_ids.iter().all(|&id| id == first) {
        (document.clone(), first)
    } else {
        let merged = merge_segments(document, segment_ids, ids)?;
        let id = merged.caret.map_or(first, |caret| caret.segment);
        (merged.document, id)
    };
    let Some(segment) = joined.segment(id) else {
        return fail(
            ErrorKind::UnknownSegment,
            tr!("domainStructure.mergeSegments2", id = id),
        );
    };
    let range = segment.range();
    if chunks_in(document, range).len() < 2 {
        return fail(ErrorKind::MergeTooFew, tr!("domainStructure.mergeChunks2"));
    }
    let targets = chunks_in(&joined, range);
    // 発話の分割で作った境界だけなら、発話の結合で1つに戻っている。
    if targets.len() < 2 {
        return Ok((joined, id));
    }
    Ok((replace_with_one_chunk(&joined, &targets, ids)?, id))
}

/// 文書順で連続する発話 `segment_ids` を1つに結合する。それでも発話が2つ以上のChunkに掛かっていれば、
/// Chunkも [`join_into_chunk`] と同じく1つにして、その発話のIDを返す（再認識の対象）。
pub fn merge_with_chunks(
    document: &TranscriptDocument,
    segment_ids: &[SegmentId],
    ids: &mut dyn IdSource,
) -> DomainResult<(TranscriptDocument, Option<SegmentId>)> {
    let merged = merge_segments(document, segment_ids, ids)?;
    let id = merged.caret.map(|caret| caret.segment);
    let Some(segment) = id.and_then(|id| merged.document.segment(id)) else {
        return Ok((merged.document, None));
    };
    let targets = chunks_in(&merged.document, segment.range());
    if targets.len() < 2 {
        return Ok((merged.document, None));
    }
    let document = replace_with_one_chunk(&merged.document, &targets, ids)?;
    Ok((document, id))
}

/// `range` に掛かるChunk（時刻順）。
fn chunks_in(document: &TranscriptDocument, range: SampleRange) -> Vec<Chunk> {
    document
        .chunks()
        .iter()
        .filter(|c| c.range.intersects(&range))
        .copied()
        .collect()
}

/// 選択 `from`〜`to` に文字が入っている発話の番号と、両端の文字の位置。1文字も入っていない
/// 両端の発話は除く。選択が空なら `None`。
fn selected_segments(
    document: &TranscriptDocument,
    from: TextPosition,
    to: TextPosition,
) -> DomainResult<Option<(usize, usize, usize, usize)>> {
    let (mut first, segment) = locate(document, from)?;
    let mut start = from.offset;
    if start == segment.len() {
        (first, start) = (first + 1, 0);
    }
    let (mut last, _) = locate(document, to)?;
    let mut end = to.offset;
    if end == 0 {
        let Some(before) = last.checked_sub(1) else {
            return Ok(None);
        };
        (last, end) = (before, document.segments()[before].len());
    }
    let empty = first > last || (first == last && start >= end);
    Ok((!empty).then_some((first, start, last, end)))
}

/// 選択 `from`〜`to` が、すでにちょうど1つのChunkか（切り出しても区切りは変わらない）。
pub fn is_one_chunk(document: &TranscriptDocument, from: TextPosition, to: TextPosition) -> bool {
    let Ok(Some((first, 0, last, end))) = selected_segments(document, from, to) else {
        return false;
    };
    let segments = document.segments();
    if end != segments[last].len() {
        return false;
    }
    let range = hull(&segments[first..=last]);
    let mut touched = document
        .chunks()
        .iter()
        .filter(|c| c.range.intersects(&range));
    let (Some(chunk), None) = (touched.next(), touched.next()) else {
        return false;
    };
    segments
        .iter()
        .enumerate()
        .all(|(i, s)| (first..=last).contains(&i) || !s.range().intersects(&chunk.range))
}

fn hull(segments: &[Arc<Segment>]) -> SampleRange {
    segments
        .iter()
        .skip(1)
        .fold(segments[0].range(), |all, s| all.hull(&s.range()))
}

/// 本文で選んだ `from`〜`to` を1つのChunkに切り出す（ADR-0002 I-21）。切り出した発話のIDも返す。
///
/// - 選択の端が発話の途中なら、発話もそこで分ける（[`split_segment`]。段落の印は付けず、話者も変えない）。
///   発話の境目なら、Chunkだけを分ける。
/// - 選択が複数のChunkにまたがれば、選んだ発話とChunkをそれぞれ1つに結合する（[`join_into_chunk`]）。
/// - 端の近くに時刻のある文字が無ければ、文字の割合で見積もる（I-22）。音の長さが足りなければ何も変えない。
/// - 選んだ発話は、中身が同じものも新しい `Arc` にする（この操作の Undo に含める）。
/// - 位置を見積もった端があれば、最後の値を真にする。
pub fn extract_chunk(
    document: &TranscriptDocument,
    from: TextPosition,
    to: TextPosition,
    ids: &mut dyn IdSource,
) -> DomainResult<(TranscriptDocument, Vec<SegmentId>, bool)> {
    let Some((first, start, last, end)) = selected_segments(document, from, to)? else {
        return fail(ErrorKind::MergeTooFew, tr!("domainStructure.extractChunk"));
    };
    let mut estimated = false;
    let mut split = |document: &TranscriptDocument, at: TextPosition, ids: &mut dyn IdSource| {
        // 後ろの端を分けると、前の端の近くに時刻のある文字が無くなることもあるので、分けるたびに確かめる。
        estimated |= needs_estimated_split(document, at);
        let (_, segment) = locate(document, at)?;
        let undetermined = || {
            fail(
                ErrorKind::SplitTimeUndetermined,
                tr!("domainStructure.extractChunk2"),
            )
        };
        let split = match split_segment(document, at, ids) {
            Err(e) if e.kind == ErrorKind::SplitTimeUndetermined => return undetermined(),
            split => split?,
        };
        let right = split.caret.and_then(|c| split.document.segment(c.segment));
        if right.is_none_or(|right| right.range() == segment.range()) {
            return undetermined();
        }
        Ok(split.document)
    };
    let id = |document: &TranscriptDocument, index: usize| document.segments()[index].id();

    // 後ろの端から分ける（前の発話の番号と文字の位置が変わらない）。
    let mut doc = document.clone();
    if end < document.segments()[last].len() {
        doc = split(&doc, TextPosition::new(id(&doc, last), end), ids)?;
    } else if last + 1 < document.segments().len() {
        doc = cut_chunk_before(&doc, id(&doc, last + 1), ids)?;
    }
    let (first, last) = if start > 0 {
        doc = split(&doc, TextPosition::new(id(&doc, first), start), ids)?;
        (first + 1, last + 1)
    } else {
        doc = cut_chunk_before(&doc, id(&doc, first), ids)?;
        (first, last)
    };

    let chosen: Vec<SegmentId> = doc.segments()[first..=last]
        .iter()
        .map(|s| s.id())
        .collect();
    let range = hull(&doc.segments()[first..=last]);
    let touched = doc.chunks().iter().filter(|c| c.range.intersects(&range));
    if touched.count() > 1 {
        let (joined, id) = join_into_chunk(&doc, &chosen, ids)?;
        return Ok((joined, vec![id], estimated));
    }
    let mut segments = doc.segments().to_vec();
    for segment in &mut segments[first..=last] {
        *segment = Arc::new(segment.as_ref().clone());
    }
    Ok((doc.with_segments(segments)?, chosen, estimated))
}

/// Chunkの端。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChunkEdge {
    Start,
    End,
}

/// Chunk `chunk_id` の端を `to` へ動かし、端に接する発話の時間と文字も合わせる（ADR-0002 I-19）。
/// 変わった発話のIDも返す（どれもIDは変わらない）。
///
/// - 隣のChunkと接していれば共通の境界を動かす。離れていれば、隣のChunkか音声 `[0, frames)` の端まで。
/// - 広がった側の端の発話は `to` まで延ばす。縮んだ側の発話が `to` をまたげば、`to` より向こうの文字を
///   隣の発話へ移す（隣が接していなければ文字は残す）。どちらの発話にも1文字は残す。
/// - 端の発話どうしが時間で重なるときは、Chunkだけを動かす。
/// - 縮んだChunkが `min_len` より短くなる位置、発話が無くなる位置には動かせない。
pub fn move_chunk_edge(
    document: &TranscriptDocument,
    chunk_id: ChunkId,
    edge: ChunkEdge,
    to: SamplePosition,
    frames: u64,
    min_len: u64,
) -> DomainResult<(TranscriptDocument, Vec<SegmentId>)> {
    let chunks = document.chunks();
    let Some(index) = chunks.iter().position(|c| c.id == chunk_id) else {
        return fail(
            ErrorKind::UnknownChunk,
            tr!("domainStructure.moveChunkEdge", chunk_id = chunk_id),
        );
    };
    let chunk = chunks[index];
    // 境界 `at` の前後にあるChunk（離れている側は無い）と、動かせる範囲。
    let (at, left, right) = match edge {
        ChunkEdge::Start => {
            let before = index.checked_sub(1);
            let touching = before.filter(|&i| chunks[i].range.end() == chunk.range.start());
            (chunk.range.start(), touching, Some(index))
        }
        ChunkEdge::End => {
            let touching = chunks
                .get(index + 1)
                .filter(|next| next.range.start() == chunk.range.end());
            (chunk.range.end(), Some(index), touching.map(|_| index + 1))
        }
    };
    let low = match left {
        Some(i) => chunks[i].range.start().0,
        None => index.checked_sub(1).map_or(0, |i| chunks[i].range.end().0),
    };
    let high = match right {
        Some(i) => chunks[i].range.end().0,
        None => chunks
            .get(index + 1)
            .map_or(frames.max(at.0), |c| c.range.start().0),
    };
    let earlier = to < at;
    let shrunk = if earlier { left } else { right };
    let left_over = if earlier {
        to.0.saturating_sub(low)
    } else {
        high.saturating_sub(to.0)
    };
    if to == at {
        return fail(
            ErrorKind::NoValidTime,
            tr!("domainStructure.moveChunkEdge2"),
        );
    }
    if to.0 < low || to.0 > high {
        return fail(
            ErrorKind::NoValidTime,
            tr!("domainStructure.moveChunkEdge3"),
        );
    }
    if shrunk.is_some() && left_over < min_len.max(1) {
        return fail(
            ErrorKind::NoValidTime,
            tr!("domainStructure.moveChunkEdge4"),
        );
    }

    let moved = with_edge(chunks, left, right, to)?;

    let mut segments = document.segments().to_vec();
    let starts_in = |chunk: Option<usize>, last: bool| {
        let range = chunks[chunk?].range;
        let inside = |s: &Arc<Segment>| range.contains(s.range().start());
        if last {
            segments.iter().rposition(inside)
        } else {
            segments.iter().position(inside)
        }
    };
    let before = starts_in(left, true);
    let after = starts_in(right, false);
    let apart = before.is_none_or(|i| segments[i].range().end() <= at)
        && match (before, after) {
            (Some(before), Some(after)) => before + 1 == after,
            _ => true,
        };
    let mut changed = Vec::new();
    if apart {
        let (before, after) = (
            before.map(|i| (i, Arc::clone(&segments[i]))),
            after.map(|i| (i, Arc::clone(&segments[i]))),
        );
        let (new_before, new_after) = move_text(
            before.as_ref().map(|(_, s)| &**s),
            after.as_ref().map(|(_, s)| &**s),
            to,
            earlier,
        )?;
        for (old, new) in [(before, new_before), (after, new_after)] {
            if let (Some((i, old)), Some(new)) = (old, new)
                && *old != new
            {
                changed.push(new.id());
                segments[i] = Arc::new(new);
            }
        }
    }
    let document = document.with_parts(moved, segments, document.lineage().to_vec())?;
    Ok((document, changed))
}

/// Chunk `left` の終わりと `right` の始まりを `to` にした一覧。
fn with_edge(
    chunks: &[Chunk],
    left: Option<usize>,
    right: Option<usize>,
    to: SamplePosition,
) -> DomainResult<Vec<Chunk>> {
    let mut moved = chunks.to_vec();
    for (side, start, end) in [(left, None, Some(to)), (right, Some(to), None)] {
        let Some(i) = side else { continue };
        let range = moved[i].range;
        let range =
            SampleRange::from_positions(start.unwrap_or(range.start()), end.unwrap_or(range.end()));
        let Some(range) = range else {
            return fail(ErrorKind::NoValidTime, tr!("domainStructure.withEdge"));
        };
        moved[i].range = range;
    }
    Ok(moved)
}

/// 境界を `to` へ動かしたときの、前後の発話（[`move_chunk_edge`]）。
fn move_text(
    before: Option<&Segment>,
    after: Option<&Segment>,
    to: SamplePosition,
    earlier: bool,
) -> DomainResult<(Option<Segment>, Option<Segment>)> {
    let from = |segment: &Segment| segment.chars().to_vec();
    // `to` 以降に始まる最初の文字。
    let first_after = |chars: &[TranscriptChar]| {
        chars
            .iter()
            .position(|c| c.alignment.is_some_and(|a| a.start >= to))
    };
    // 手で直した文字が移った先も、手で直した発話として扱う（後の自動の再認識で消さない）。
    let mut moved = false;
    let mut head = before.map(from);
    let mut tail = after.map(from);
    if let (Some(head), Some(tail)) = (&mut head, &mut tail) {
        if earlier {
            if let Some(cut) = first_after(head) {
                let speaker = tail[0].speaker;
                let moving = head.split_off(cut.max(1));
                moved = !moving.is_empty();
                tail.splice(..0, moving.into_iter().map(|c| received(c, speaker)));
            }
        } else if tail
            .iter()
            .any(|c| c.alignment.is_some_and(|a| a.start < to))
        {
            let cut = first_after(tail).unwrap_or(tail.len() - 1);
            moved = cut > 0;
            let speaker = head[head.len() - 1].speaker;
            head.extend(tail.drain(..cut).map(|c| received(c, speaker)));
        }
    }
    let rebuild = |segment: &Segment, chars: Vec<TranscriptChar>, range: Option<SampleRange>| {
        let Some(range) = range else {
            return fail(ErrorKind::NoValidTime, tr!("domainStructure.moveText"));
        };
        let last = SamplePosition(range.end().0 - 1);
        let chars = chars
            .into_iter()
            .map(|c| {
                let alignment = c
                    .alignment
                    .map(|a| CharAlignment::at(a.start.clamp(range.start(), last).0));
                c.with_alignment(alignment)
            })
            .collect();
        segment.with_range(range).with_chars(chars)
    };
    let new_before = before
        .zip(head)
        .map(|(segment, chars)| {
            let range = segment.range();
            let end = if earlier { range.end().min(to) } else { to };
            rebuild(
                segment,
                chars,
                SampleRange::from_positions(range.start(), end),
            )
        })
        .transpose()?;
    let new_after = after
        .zip(tail)
        .map(|(segment, chars)| {
            let range = segment.range();
            let start = if earlier { to } else { range.start().max(to) };
            rebuild(
                segment,
                chars,
                SampleRange::from_positions(start, range.end()),
            )
        })
        .transpose()?;
    let (from_edited, to_edited) = (
        before.is_some_and(Segment::is_edited),
        after.is_some_and(Segment::is_edited),
    );
    Ok((
        new_before.map(|s| s.mark_edited(moved && !earlier && to_edited)),
        new_after.map(|s| s.mark_edited(moved && earlier && from_edited)),
    ))
}

/// 隣の発話から移ってきた文字: 受け取る側の話者にし、段落の印は外す。
fn received(c: TranscriptChar, speaker: Option<SpeakerId>) -> TranscriptChar {
    c.with_speaker(speaker).with_paragraph(false)
}

/// 発話 `segment_id` と、文書順で次の発話との境界（前の終わり・後の始まり）を `to` へ動かす（W1-3）。
///
/// 本文・文字時刻・話者・ID は変えない。2 つの発話は同じ Chunk にあり、時間順に並び（重ならない）、
/// どちらも発話精度の時刻を持つこと。`to` は前の開始より後・後の終了より前・Chunk の中で、
/// 前の発話の文字時刻（開始）は `to` より前、後の発話の文字時刻は `to` 以降であること（時刻を推測しない）。
/// 間の無音は境界に吸収される（前は `[start, to)`、後は `[to, end)`）。
pub fn move_segment_boundary(
    document: &TranscriptDocument,
    segment_id: SegmentId,
    to: SamplePosition,
) -> DomainResult<EditResult> {
    let Some(index) = document.index_of(segment_id) else {
        return fail(
            ErrorKind::UnknownSegment,
            tr!(
                "domainStructure.moveSegmentBoundary",
                segment_id = segment_id
            ),
        );
    };
    let not_adjacent = |reason: &str| fail(ErrorKind::SegmentsNotAdjacent, reason.to_owned());
    let Some(next) = document.segments().get(index + 1) else {
        return not_adjacent(tr!("domainStructure.moveSegmentBoundary2"));
    };
    let current = &document.segments()[index];
    let (before, after) = (current.range(), next.range());
    if current.precision() != TimePrecision::Segment || next.precision() != TimePrecision::Segment {
        return fail(
            ErrorKind::NoValidTime,
            tr!("domainStructure.moveSegmentBoundary3"),
        );
    }
    if before.start() >= after.start() || before.end() > after.start() {
        return not_adjacent(tr!("domainStructure.moveSegmentBoundary4"));
    }
    let chunk = document
        .chunks()
        .iter()
        .find(|chunk| chunk.range.contains(before.start()));
    let Some(chunk) = chunk.filter(|chunk| chunk.range.contains(after.start())) else {
        return not_adjacent(tr!("domainStructure.moveSegmentBoundary5"));
    };
    let fits_chars = current
        .chars()
        .iter()
        .all(|c| c.alignment.is_none_or(|a| a.start < to))
        && next
            .chars()
            .iter()
            .all(|c| c.alignment.is_none_or(|a| a.start >= to));
    let ranges = (
        SampleRange::from_positions(before.start(), to),
        SampleRange::from_positions(to, after.end()),
    );
    let (Some(left), Some(right)) = ranges else {
        return fail(
            ErrorKind::NoValidTime,
            tr!("domainStructure.moveSegmentBoundary6"),
        );
    };
    if !fits_chars || !chunk.range.contains(to) {
        return fail(
            ErrorKind::NoValidTime,
            tr!("domainStructure.moveSegmentBoundary7"),
        );
    }
    if left == before && right == after {
        return Ok(EditResult {
            document: document.clone(),
            caret: None,
        });
    }
    let mut segments = document.segments().to_vec();
    segments[index] = Arc::new(current.with_range(left));
    segments[index + 1] = Arc::new(next.with_range(right));
    Ok(EditResult {
        document: document.with_segments(segments)?,
        caret: None,
    })
}

/// 分割位置の時刻の境界。右側先頭文字の時刻を使い、無ければ（打ち足した文字・句読点・書き換えた数字など）
/// いちばん近い、時刻のある文字の時刻を使う（同じ近さなら後ろ）。境界の前後で文字時刻の順序が
/// 矛盾しない位置だけを使い、どこにも無ければ `None`（[`estimated_time`] で見積もる）。
fn split_time(
    segment: &Segment,
    left: &[TranscriptChar],
    right: &[TranscriptChar],
) -> Option<SamplePosition> {
    let time = |c: &TranscriptChar| c.alignment.map(|a| a.start);
    let range = segment.range();
    let inside = |at: SamplePosition| range.start() < at && at < range.end();
    let last_left = left.iter().filter_map(time).max();
    let first_right = right.iter().filter_map(time).min();
    let after = right.iter().enumerate().find_map(|(i, c)| {
        let at = time(c)?;
        let ordered = Some(at) > last_left && Some(at) == first_right;
        (inside(at) && ordered).then_some((i, at))
    });
    let before = left.iter().rev().enumerate().find_map(|(i, c)| {
        let at = time(c)?;
        let ordered = Some(at) == last_left && first_right.is_none_or(|right| at <= right);
        (inside(at) && ordered).then_some((i + 1, at))
    });
    match (before, after) {
        (Some((near, at)), Some((far, _))) if near < far => Some(at),
        (_, Some((_, at))) | (Some((_, at)), None) => Some(at),
        (None, None) => nearest_time(left, right, inside),
    }
}

/// 文字時刻が前後したり重なったりして、順序どおりに分けられる時刻が無いときの境界。
/// 近くの文字の時刻のうち、本文の側と音の側が食い違う文字がいちばん少ないもの（同じなら近いほう）を使う。
fn nearest_time(
    left: &[TranscriptChar],
    right: &[TranscriptChar],
    inside: impl Fn(SamplePosition) -> bool,
) -> Option<SamplePosition> {
    /// 調べる、前後それぞれの文字の数。
    const NEAR: usize = 16;
    let time = |c: &TranscriptChar| c.alignment.map(|a| a.start);
    let near = |chars: &mut dyn Iterator<Item = &TranscriptChar>, first: usize| {
        chars
            .enumerate()
            .filter_map(|(i, c)| Some((i + first, time(c).filter(|&at| inside(at))?)))
            .take(NEAR)
            .collect::<Vec<_>>()
    };
    let mut found = near(&mut right.iter(), 0);
    found.extend(near(&mut left.iter().rev(), 1));
    let crossed = |at: SamplePosition| {
        left.iter().filter_map(time).filter(|&t| t >= at).count()
            + right.iter().filter_map(time).filter(|&t| t < at).count()
    };
    found
        .into_iter()
        .min_by_key(|&(distance, at)| (crossed(at), distance))
        .map(|(_, at)| at)
}

/// `position` で分けるとき、使える文字時刻がひとつも無く、位置を見積もることになるか。
pub fn needs_estimated_split(document: &TranscriptDocument, position: TextPosition) -> bool {
    let Ok((_, segment)) = locate(document, position) else {
        return false;
    };
    if position.offset == 0 || position.offset >= segment.len() {
        return false;
    }
    let (left, right) = segment.chars().split_at(position.offset);
    split_time(&segment, left, right).is_none()
}

/// 使える文字時刻がひとつも無い発話の境界（I-22）: 範囲を前後の文字の長さの割合で分けた位置。
/// Chunkの範囲を共有する発話（I-4）は、まとめて1つの範囲として割合を数え、その番号の範囲も返す。
/// 文字の時刻は作らない。前後に音を残せなければ `None`。
fn estimated_time(
    document: &TranscriptDocument,
    index: usize,
    offset: usize,
) -> Option<(SamplePosition, RangeInclusive<usize>)> {
    let segments = document.segments();
    let segment = &segments[index];
    let range = segment.range();
    let shares = |s: &&Arc<Segment>| {
        segment.precision() == TimePrecision::ChunkFallback
            && s.precision() == TimePrecision::ChunkFallback
            && s.range() == range
    };
    let first = index - segments[..index].iter().rev().take_while(shares).count();
    let last = index + segments[index + 1..].iter().take_while(shares).count();
    let spoken = |chars: &[TranscriptChar]| chars.iter().map(spoken_length).sum::<u64>();
    let all = |segments: &[Arc<Segment>]| segments.iter().map(|s| spoken(s.chars())).sum::<u64>();
    let before = all(&segments[first..index]) + spoken(&segment.chars()[..offset]);
    let total = all(&segments[first..=last]);
    let length = range.end().0 - range.start().0;
    if length < 2 {
        return None;
    }
    let share = u128::from(length) * u128::from(before) / u128::from(total.max(1));
    let at = u64::try_from(share).ok()?.clamp(1, length - 1);
    Some((SamplePosition(range.start().0 + at), first..=last))
}

/// 声に出したときの長さの目安。漢字・数字は、かなの2文字分とみなす。空白は数えない。
fn spoken_length(c: &TranscriptChar) -> u64 {
    match c.text.chars().next() {
        Some(c) if c.is_whitespace() => 0,
        Some('\u{3400}'..='\u{9fff}' | '0'..='9' | '０'..='９') => 2,
        _ => 1,
    }
}

fn new_id(document: &TranscriptDocument, ids: &mut dyn IdSource, reserved: &[Id16]) -> Id16 {
    ids.new_id(&|id| document.is_id_taken(id) || reserved.contains(&id))
}

/// 結合した発話の印: 全部が確認済みなら確認済み、見出しは最初のもの、メモはつなぐ。
/// 段落は先頭の発話のもの（つなぎ目の段落の印は外れる。発話の途中の印は文字と一緒に残る）。
fn merged_marks(sources: &[&Arc<Segment>]) -> SegmentMarks {
    let heading = sources.iter().find_map(|s| s.marks().heading.clone());
    let notes: Vec<&str> = sources
        .iter()
        .filter_map(|s| s.marks().note.as_deref())
        .collect();
    SegmentMarks {
        reviewed: sources.iter().all(|s| s.marks().reviewed),
        heading,
        note: (!notes.is_empty()).then(|| notes.join("\n")),
        paragraph: sources.first().is_some_and(|s| s.marks().paragraph),
    }
}

/// 発話 `target` から新しい段落にする印を付ける・外す（本文・時刻・話者は変えない）。
pub fn set_paragraph(
    document: &TranscriptDocument,
    target: SegmentId,
    paragraph: bool,
) -> DomainResult<TranscriptDocument> {
    let Some(index) = document.index_of(target) else {
        return fail(
            ErrorKind::UnknownSegment,
            tr!("domainStructure.setParagraph", target = target),
        );
    };
    let segment = &document.segments()[index];
    if segment.marks().paragraph == paragraph {
        return Ok(document.clone());
    }
    let marks = SegmentMarks {
        paragraph,
        ..segment.marks().clone()
    };
    let mut segments = document.segments().to_vec();
    segments[index] = Arc::new(segment.as_ref().clone().with_marks(marks));
    document.with_segments(segments)
}

/// キャレット位置で段落を区切る（Enter）。発話の途中なら分割し、後ろの発話から新しい段落にする。
/// 先頭（offset 0）なら分割せず、その発話から新しい段落にする（前の発話と同じChunkなら、Chunkは分ける）。
/// 音の長さが足りず分割できない位置では、発話を分けずに後ろの文字へ段落の印を付ける
/// （ADR-0002 I-15・I-22）。新しい段落の先頭の位置を返す。
pub fn break_paragraph(
    document: &TranscriptDocument,
    at: TextPosition,
    ids: &mut dyn IdSource,
) -> DomainResult<(TranscriptDocument, TextPosition)> {
    if at.offset == 0 {
        let marked = set_paragraph(document, at.segment, true)?;
        return Ok((cut_chunk_before(&marked, at.segment, ids)?, at));
    }
    let split = match split_segment(document, at, ids) {
        Err(e) if e.kind == ErrorKind::SplitTimeUndetermined => {
            let (_, segment) = locate(document, at)?;
            let mut starts = segment.paragraph_starts();
            starts.push(at.offset);
            return Ok((set_paragraph_starts(document, at.segment, &starts)?, at));
        }
        split => split?,
    };
    let right = split.caret.expect("分割の結果は後ろの発話の先頭を指す");
    Ok((set_paragraph(&split.document, right.segment, true)?, right))
}

/// 発話 `target` と前の発話が1つのChunkにあれば、`target` の始まりでChunkを分ける。
pub fn cut_chunk_before(
    document: &TranscriptDocument,
    target: SegmentId,
    ids: &mut dyn IdSource,
) -> DomainResult<TranscriptDocument> {
    let Some(index) = document.index_of(target).filter(|&i| i > 0) else {
        return Ok(document.clone());
    };
    let (before, segment) = (&document.segments()[index - 1], &document.segments()[index]);
    // 前の発話と時間が重なっていても（同時に話した所など）、`target` の始まりで分ける。
    let at = segment.range().start();
    let mut chunks = document.chunks().to_vec();
    let mut record = LineageRecord {
        kind: LineageKind::SegmentSplit,
        source_ids: Vec::new(),
        result_ids: Vec::new(),
    };
    let shared = chunks
        .iter()
        .any(|c| c.range.contains(before.range().start()) && c.range.contains(at));
    if !shared || !cut_chunk(document, &mut chunks, at, ids, &mut record) {
        return Ok(document.clone());
    }
    let mut lineage = document.lineage().to_vec();
    lineage.push(Arc::new(record));
    document.with_parts(chunks, document.segments().to_vec(), lineage)
}

/// `at` を鳴らしている所で分ける（ADR-0002 I-27）。
///
/// 発話の途中なら、`at` にいちばん近い時刻の文字の前で発話とChunkを分ける（[`split_segment`]）。
/// 時刻のある文字が無ければ、文字の長さの割合で選び、最後の値を真にする。
/// 発話の間なら、両側に発話があるChunkだけを `at` で分ける。
pub fn split_at(
    document: &TranscriptDocument,
    at: SamplePosition,
    ids: &mut dyn IdSource,
) -> DomainResult<(TranscriptDocument, bool)> {
    let segments = document.segments();
    let covering = segments
        .iter()
        .rposition(|s| s.range().start() < at && at < s.range().end());
    if let Some(index) = covering {
        let (position, estimated) = nearest_break(document, index, at)?;
        let split = split_segment(document, position, ids)?;
        return Ok((split.document, estimated));
    }
    let both_sides = |chunk: &Chunk| {
        let own = |s: &&Arc<Segment>| chunk.range.contains(s.range().start());
        segments.iter().filter(own).any(|s| s.range().start() < at)
            && segments.iter().filter(own).any(|s| s.range().start() >= at)
    };
    let mut chunks = document.chunks().to_vec();
    let mut record = LineageRecord {
        kind: LineageKind::SegmentSplit,
        source_ids: Vec::new(),
        result_ids: Vec::new(),
    };
    let inside = chunks.iter().any(|c| c.range.contains(at) && both_sides(c));
    if !inside || !cut_chunk(document, &mut chunks, at, ids, &mut record) {
        return fail(ErrorKind::SplitAtEdge, tr!("domainStructure.splitAt"));
    }
    let mut lineage = document.lineage().to_vec();
    lineage.push(Arc::new(record));
    let document = document.with_parts(chunks, segments.to_vec(), lineage)?;
    Ok((document, false))
}

/// 発話 `index` の中で、`at` にいちばん近い文字の間。割合で選んだら真も返す。
fn nearest_break(
    document: &TranscriptDocument,
    index: usize,
    at: SamplePosition,
) -> DomainResult<(TextPosition, bool)> {
    let segment = &document.segments()[index];
    let timed = segment
        .chars()
        .iter()
        .enumerate()
        .skip(1)
        .filter_map(|(offset, c)| Some((c.alignment?.start.0.abs_diff(at.0), offset)))
        .min();
    if let Some((_, offset)) = timed {
        return Ok((TextPosition::new(segment.id(), offset), false));
    }
    // 時刻の無い発話: 分けたときの見積もりの位置（[`estimated_time`]）が `at` に近い所。
    let range = segment.range();
    let alike = document.segments().iter().enumerate().filter(|(i, s)| {
        *i == index
            || (segment.precision() == TimePrecision::ChunkFallback
                && s.precision() == TimePrecision::ChunkFallback
                && s.range() == range)
    });
    alike
        .flat_map(|(i, s)| (1..s.len()).map(move |offset| (i, s.id(), offset)))
        .filter_map(|(i, id, offset)| {
            let (time, _) = estimated_time(document, i, offset)?;
            Some((time.0.abs_diff(at.0), i, offset, id))
        })
        .min()
        .map(|(_, _, offset, id)| (TextPosition::new(id, offset), true))
        .ok_or_else(|| {
            crate::error::DomainError::new(ErrorKind::SplitAtEdge, tr!("domainStructure.splitAt"))
        })
}

/// 発話の途中の段落の始まり（書記素の位置）を `starts` に差し替える（本文・時刻・話者は変えない）。
/// 発話の中でない位置は受け付けない。
pub fn set_paragraph_starts(
    document: &TranscriptDocument,
    target: SegmentId,
    starts: &[usize],
) -> DomainResult<TranscriptDocument> {
    let Some(index) = document.index_of(target) else {
        return fail(
            ErrorKind::UnknownSegment,
            tr!("domainStructure.setParagraph", target = target),
        );
    };
    let segment = &document.segments()[index];
    if let Some(bad) = starts.iter().find(|&&at| at == 0 || at >= segment.len()) {
        return fail(
            ErrorKind::InvalidPosition,
            tr!("domainStructure.setParagraphStarts", bad = bad),
        );
    }
    let next = segment.as_ref().clone().with_paragraph_starts(starts);
    if &next == segment.as_ref() {
        return Ok(document.clone());
    }
    let mut segments = document.segments().to_vec();
    segments[index] = Arc::new(next);
    document.with_segments(segments)
}

/// 段落 `targets`（文書順）を前の段落へつなげる: 先頭の発話の段落の印を外し、全体の話者を `speaker` にする。
///
/// つなぎ目の両側の発話が別のChunkなら、発話もChunkも間の無音ごと1つにし、できた発話のIDを返す
/// （ADR-0002 I-24）。同じChunkの中か、同時に話していて時間が重なるなら、発話は結合しない。
pub fn join_paragraph(
    document: &TranscriptDocument,
    targets: &[SegmentId],
    speaker: Option<SpeakerId>,
    ids: &mut dyn IdSource,
) -> DomainResult<(TranscriptDocument, Option<SegmentId>)> {
    let Some(&first) = targets.first() else {
        return Ok((document.clone(), None));
    };
    let changed: Vec<SegmentId> = targets
        .iter()
        .copied()
        .filter(|&id| {
            document.index_of(id).is_none_or(|i| {
                document.segments()[i]
                    .chars()
                    .iter()
                    .any(|c| c.speaker != speaker)
            })
        })
        .collect();
    let joined = set_paragraph(document, first, false)?;
    let joined = assign_speaker(&joined, &changed, speaker)?.document;
    let sides = joined
        .index_of(first)
        .and_then(|i| i.checked_sub(1))
        .map(|i| (i, &joined.segments()[i], &joined.segments()[i + 1]))
        .filter(|(_, before, after)| {
            before.range().end() <= after.range().start()
                && chunks_in(&joined, before.range().hull(&after.range())).len() > 1
        });
    let Some((index, before, after)) = sides else {
        return Ok((joined, None));
    };
    let (merged, _) = merge_with_chunks(&joined, &[before.id(), after.id()], ids)?;
    let id = merged.segments()[index].id();
    Ok((merged, Some(id)))
}

/// 発話の確認済みの印をまとめて変える（本文・時刻・話者は変えない）。変わらない発話はそのまま。
pub fn set_reviewed(
    document: &TranscriptDocument,
    targets: &[SegmentId],
    reviewed: bool,
) -> DomainResult<TranscriptDocument> {
    let mut segments = document.segments().to_vec();
    for id in targets {
        let Some(index) = segments.iter().position(|s| s.id() == *id) else {
            return fail(
                ErrorKind::UnknownSegment,
                tr!("domainStructure.mergeSegments2", id = id),
            );
        };
        let segment = &segments[index];
        if segment.marks().reviewed == reviewed {
            continue;
        }
        let marks = SegmentMarks {
            reviewed,
            ..segment.marks().clone()
        };
        segments[index] = Arc::new(segment.as_ref().clone().with_marks(marks));
    }
    document.with_segments(segments)
}

/// 発話の見出し・メモを変える（空なら外す）。
pub fn set_note(
    document: &TranscriptDocument,
    target: SegmentId,
    heading: Option<String>,
    note: Option<String>,
) -> DomainResult<TranscriptDocument> {
    let mut segments = document.segments().to_vec();
    let Some(index) = segments.iter().position(|s| s.id() == target) else {
        return fail(
            ErrorKind::UnknownSegment,
            tr!("domainStructure.setParagraph", target = target),
        );
    };
    let segment = &segments[index];
    let marks = SegmentMarks {
        reviewed: segment.marks().reviewed,
        heading,
        note,
        paragraph: segment.marks().paragraph,
    }
    .normalized()?;
    if &marks == segment.marks() {
        return Ok(document.clone());
    }
    segments[index] = Arc::new(segment.as_ref().clone().with_marks(marks));
    document.with_segments(segments)
}
