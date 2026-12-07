//! 3チャンク再認識（16.2, 16.18.3, 16.19.6, 7章）。
//!
//! - [`plan_recognition`] は対象区間から「前・対象・後」の認識コンテキストを決め、置き換える
//!   Chunk・Segment を求める（ADR-0002 I-11〜I-13）。
//! - [`apply_recognition`] は再認識の結果でそれらを一括で置き換える（正常完了時だけ呼ぶ）。
//!   Chunk は前・対象・後の 3 つ（音声の無い側は作らない）に再構成し、ID は常に新規。

use std::collections::BTreeSet;
use std::sync::Arc;

use crate::error::{DomainResult, ErrorKind, fail};
use crate::ids::{ChunkId, Id16, IdSource, SegmentId};
use crate::timeline::{SamplePosition, SampleRange};
use crate::transcript::{
    Chunk, LineageKind, LineageRecord, Segment, TimePrecision, TranscriptChar, TranscriptDocument,
};

/// 再認識コンテキストの前後の要素。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextSlot {
    /// 音声を持たない空要素（Null Chunk）。再生・デコード・ASR入力の対象にしない。
    Null,
    /// 音声範囲を持つ要素。
    Audio(SampleRange),
}

impl ContextSlot {
    pub fn has_audio(&self) -> bool {
        matches!(self, Self::Audio(_))
    }
}

/// 再認識の「前・対象・後」3区間。保存済みの物理Chunk構造とは区別する認識コンテキスト。
/// 対象区間は必ず音声を持つ。前後は対象と隙間なく接し、音声がない側は `Null`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecognitionWindow {
    before: ContextSlot,
    target: SampleRange,
    after: ContextSlot,
}

impl RecognitionWindow {
    /// 前後が対象区間に接していなければ `None`。
    pub fn new(before: ContextSlot, target: SampleRange, after: ContextSlot) -> Option<Self> {
        if let ContextSlot::Audio(b) = before {
            if b.end() != target.start() {
                return None;
            }
        }
        if let ContextSlot::Audio(a) = after {
            if a.start() != target.end() {
                return None;
            }
        }
        Some(Self {
            before,
            target,
            after,
        })
    }

    pub fn before(&self) -> ContextSlot {
        self.before
    }

    pub fn target(&self) -> SampleRange {
        self.target
    }

    pub fn after(&self) -> ContextSlot {
        self.after
    }

    /// ASRへ入力する音声範囲（Null要素は含まない）。
    pub fn input_range(&self) -> SampleRange {
        let start = match self.before {
            ContextSlot::Audio(b) => b.start(),
            ContextSlot::Null => self.target.start(),
        };
        let end = match self.after {
            ContextSlot::Audio(a) => a.end(),
            ContextSlot::Null => self.target.end(),
        };
        SampleRange::from_positions(start, end).expect("対象区間を含むため有効")
    }
}

/// 再認識の計画: 認識コンテキストと、結果で置き換える Chunk・Segment。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecognitionPlan {
    pub window: RecognitionWindow,
    /// 置き換える Chunk（コンテキストの範囲に含まれるもの）。
    pub chunks: Vec<ChunkId>,
    /// 置き換える Segment（コンテキストの範囲と交差するもの。文書順）。再認識中はロックする。
    pub segments: Vec<SegmentId>,
}

/// 再認識コンテキストを決める（16.2）。
///
/// - 前・後は、対象の端から直前・直後の境界（Chunk の端、音声の先頭・末尾）まで。
///   音声の先頭・末尾に接する側は Null（ADR-0002 I-11）。
/// - 対象・前・後のどれかが `min_len` より短ければ、隣の音声区間へ広げる
///   （対象は音声の範囲内で後ろ、次に前へ。前・後は次の境界まで, I-11）。
/// - コンテキストの端をまたぐ Segment があれば、それを含む境界まで広げる
///   （Segment を途中で切って置き換えない, I-12）。
pub fn plan_recognition(
    document: &TranscriptDocument,
    audio_frames: u64,
    target: SampleRange,
    min_len: u64,
) -> DomainResult<RecognitionPlan> {
    plan_recognition_moving(document, audio_frames, target, min_len, None)
}

/// [`plan_recognition`] と同じ。ただし Chunk の境界 `moved` は無いものとして決める
/// （既存の境界を動かすとき: 動かす前の境界で前・後を区切らない, 6.5）。
pub fn plan_recognition_moving(
    document: &TranscriptDocument,
    audio_frames: u64,
    target: SampleRange,
    min_len: u64,
    moved: Option<u64>,
) -> DomainResult<RecognitionPlan> {
    if audio_frames == 0 || target.end().0 > audio_frames {
        return fail(
            ErrorKind::InvalidRange,
            format!("再認識の対象が音声の範囲外です: {target}"),
        );
    }
    // 短い対象は音声の範囲内で広げる。
    let (mut start, mut end) = (target.start().0, target.end().0);
    if end - start < min_len {
        end = (start + min_len).min(audio_frames);
        start = end.saturating_sub(min_len);
    }

    let mut boundaries: BTreeSet<u64> = BTreeSet::from([0, audio_frames]);
    for chunk in document.chunks() {
        for edge in [chunk.range.start().0, chunk.range.end().0] {
            if edge <= audio_frames && Some(edge) != moved {
                boundaries.insert(edge);
            }
        }
    }
    let previous = |x: u64| boundaries.range(..x).next_back().copied().unwrap_or(0);
    let at_or_before = |x: u64| boundaries.range(..=x).next_back().copied().unwrap_or(0);
    let following = |x: u64| {
        boundaries
            .range(x + 1..)
            .next()
            .copied()
            .unwrap_or(audio_frames)
    };
    let at_or_after = |x: u64| boundaries.range(x..).next().copied().unwrap_or(x);

    let mut lo = start;
    if start > 0 {
        lo = previous(start);
        while start - lo < min_len && lo > 0 {
            lo = previous(lo);
        }
    }
    let mut hi = end;
    if end < audio_frames {
        hi = following(end);
        while hi - end < min_len && hi < audio_frames {
            hi = following(hi);
        }
    }
    // 端をまたぐ Segment を含める。
    loop {
        let outer = SampleRange::new(lo, hi).expect("対象を含む");
        let mut changed = false;
        for segment in document.segments() {
            let range = segment.range();
            if !range.intersects(&outer) {
                continue;
            }
            if range.start().0 < lo {
                lo = at_or_before(range.start().0);
                changed = true;
            }
            if range.end().0 > hi {
                hi = at_or_after(range.end().0);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let target = SampleRange::new(start, end).expect("長さがある");
    let before = SampleRange::new(lo, start).map_or(ContextSlot::Null, ContextSlot::Audio);
    let after = SampleRange::new(end, hi).map_or(ContextSlot::Null, ContextSlot::Audio);
    let window = RecognitionWindow::new(before, target, after).expect("接している");
    let outer = window.input_range();
    Ok(RecognitionPlan {
        window,
        chunks: document
            .chunks()
            .iter()
            .filter(|c| c.range.intersects(&outer))
            .map(|c| c.id)
            .collect(),
        segments: document
            .segments()
            .iter()
            .filter(|s| s.range().intersects(&outer))
            .map(|s| s.id())
            .collect(),
    })
}

/// 再認識で得た 1 つの Segment（時間は原本音声のサンプル位置）。
#[derive(Debug, Clone, PartialEq)]
pub struct RecognizedSegment {
    pub range: SampleRange,
    pub chars: Vec<TranscriptChar>,
    pub precision: TimePrecision,
    pub language: Option<String>,
}

/// 計画の Chunk・Segment がすべて文書にあるか。
fn check_plan(document: &TranscriptDocument, plan: &RecognitionPlan) -> DomainResult<()> {
    if let Some(id) = plan.chunks.iter().find(|id| document.chunk(**id).is_none()) {
        return fail(ErrorKind::UnknownChunk, format!("Chunkがありません: {id}"));
    }
    if let Some(id) = plan.segments.iter().find(|id| !document.contains(**id)) {
        return fail(
            ErrorKind::UnknownSegment,
            format!("Segmentがありません: {id}"),
        );
    }
    Ok(())
}

/// 再認識の結果で計画の Chunk・Segment を一括で置き換える（16.18.3, 7章）。
///
/// 結果の時間はコンテキストの範囲に収める（外れて長さが無くなるものは使わない）。
/// 計画の Chunk・Segment が文書に無ければ何も変えずに失敗する。
pub fn apply_recognition(
    document: &TranscriptDocument,
    plan: &RecognitionPlan,
    results: Vec<RecognizedSegment>,
    ids: &mut dyn IdSource,
) -> DomainResult<TranscriptDocument> {
    check_plan(document, plan)?;
    let outer = plan.window.input_range();
    let mut reserved: Vec<Id16> = Vec::new();
    let mut fresh = |ids: &mut dyn IdSource| {
        let id = ids.new_id(&|id| document.is_id_taken(id) || reserved.contains(&id));
        reserved.push(id);
        id
    };

    // Chunk: 前・対象・後（音声の無い側は作らない）。
    let mut new_chunks = Vec::new();
    for slot in [
        plan.window.before(),
        ContextSlot::Audio(plan.window.target()),
        plan.window.after(),
    ] {
        if let ContextSlot::Audio(range) = slot {
            new_chunks.push(Chunk {
                id: ChunkId(fresh(ids)),
                range,
            });
        }
    }
    let mut new_segments = Vec::new();
    let mut results = results;
    results.sort_by_key(|r| (r.range.start(), r.range.end()));
    for result in results {
        let clamp = |p: SamplePosition| p.0.clamp(outer.start().0, outer.end().0);
        let Some(range) = SampleRange::new(clamp(result.range.start()), clamp(result.range.end()))
        else {
            continue;
        };
        let segment = Segment::new(
            SegmentId(fresh(ids)),
            range,
            result.chars,
            result.precision,
            result.language,
        )?;
        new_segments.push(Arc::new(segment));
    }

    let replaced: Vec<&Arc<Segment>> = document
        .segments()
        .iter()
        .filter(|s| plan.segments.contains(&s.id()))
        .collect();
    let insert_at = document
        .segments()
        .iter()
        .position(|s| plan.segments.contains(&s.id()))
        .unwrap_or_else(|| {
            document
                .segments()
                .iter()
                .position(|s| s.range().start() >= outer.end())
                .unwrap_or(document.segments().len())
        });
    let mut segments: Vec<Arc<Segment>> = Vec::new();
    for (i, segment) in document.segments().iter().enumerate() {
        if i == insert_at {
            segments.extend(new_segments.iter().cloned());
        }
        if !plan.segments.contains(&segment.id()) {
            segments.push(Arc::clone(segment));
        }
    }
    if insert_at >= document.segments().len() {
        segments.extend(new_segments.iter().cloned());
    }
    let mut chunks: Vec<Chunk> = document
        .chunks()
        .iter()
        .filter(|c| !plan.chunks.contains(&c.id))
        .copied()
        .collect();
    chunks.extend(new_chunks.iter().copied());

    let mut lineage = document.lineage().to_vec();
    lineage.push(Arc::new(LineageRecord {
        kind: LineageKind::ReRecognition,
        source_ids: plan
            .chunks
            .iter()
            .map(|c| c.0)
            .chain(replaced.iter().map(|s| s.id().0))
            .collect(),
        result_ids: new_chunks
            .iter()
            .map(|c| c.id.0)
            .chain(new_segments.iter().map(|s| s.id().0))
            .collect(),
    }));
    document.with_parts(chunks, segments, lineage)
}
