//! 本文・Chunk構造の不変スナップショット。

use messages::tr;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use super::{Chunk, LineageRecord, RepresentativeSpeaker, Segment};
use crate::error::{DomainResult, ErrorKind, fail};
use crate::ids::{ChunkId, Id16, SegmentId, SpeakerId};
use crate::timeline::{SampleRange, SampleRate};

/// プロジェクトの本文・Chunk構造のスナップショット。
///
/// 不変条件（16.24.2, 16.30, 16.35.2, 16.36.1）:
/// - Chunk・Segment の ID は一意。
/// - Chunk は開始位置順に並び、互いに重ならない。
/// - すべての Segment は時間範囲の交差により1つ以上の Chunk と関連する。
///
/// Chunk–Segment の関連は保持せず、時間範囲の交差から都度導出する（多対多）。
/// Segment・系譜と不変検索indexは `Arc` で共有し、Clone時のindex複製を避ける。
/// 変更されていない要素は編集の前後で同じポインタになる（差分Undo/Redoが利用する）。
#[derive(Debug, Clone)]
pub struct TranscriptDocument {
    sample_rate: SampleRate,
    chunks: Vec<Chunk>,
    segments: Vec<Arc<Segment>>,
    lineage: Vec<Arc<LineageRecord>>,
    index: Arc<HashMap<SegmentId, usize>>,
    chunk_index: Arc<HashMap<ChunkId, usize>>,
    lineage_ids: Arc<HashSet<Id16>>,
}

impl TranscriptDocument {
    pub fn new(
        sample_rate: SampleRate,
        mut chunks: Vec<Chunk>,
        segments: Vec<Arc<Segment>>,
        lineage: Vec<Arc<LineageRecord>>,
    ) -> DomainResult<Self> {
        chunks.sort_by_key(|c| c.range.start());

        let mut chunk_index = HashMap::with_capacity(chunks.len());
        for (i, chunk) in chunks.iter().enumerate() {
            if chunk_index.insert(chunk.id, i).is_some() {
                return fail(
                    ErrorKind::DuplicateId,
                    tr!("domainDocument.transcriptDocumentNew", id = chunk.id),
                );
            }
            if i > 0 && chunks[i - 1].range.intersects(&chunk.range) {
                return fail(
                    ErrorKind::ChunksOverlap,
                    tr!(
                        "domainDocument.transcriptDocumentNew2",
                        i = format_args!("{:?}", chunks[i - 1]),
                        chunk = format_args!("{:?}", chunk)
                    ),
                );
            }
        }

        let mut index = HashMap::with_capacity(segments.len());
        for (i, segment) in segments.iter().enumerate() {
            if index.insert(segment.id(), i).is_some() {
                return fail(
                    ErrorKind::DuplicateId,
                    tr!("domainDocument.transcriptDocumentNew3", id = segment.id()),
                );
            }

            // Chunk は開始位置順・非重複なので、Segment の開始位置より後ろに
            // 終端がある最初の Chunk だけを調べれば交差判定できる。
            // Segment は文書順であり時間順とは限らないため、二ポインタ走査ではなく
            // partition_point による O(log C) 検索を使う。
            let range = segment.range();
            let first_possible = chunks.partition_point(|chunk| chunk.range.end() <= range.start());
            let intersects = chunks
                .get(first_possible)
                .is_some_and(|chunk| chunk.range.intersects(&range));
            if !intersects {
                return fail(
                    ErrorKind::SegmentWithoutChunk,
                    tr!(
                        "domainDocument.transcriptDocumentNew4",
                        id = segment.id(),
                        range = range
                    ),
                );
            }
        }

        let mut lineage_ids = HashSet::new();
        for record in &lineage {
            lineage_ids.extend(record.source_ids.iter().copied());
            lineage_ids.extend(record.result_ids.iter().copied());
        }

        Ok(Self {
            sample_rate,
            chunks,
            segments,
            lineage,
            index: Arc::new(index),
            chunk_index: Arc::new(chunk_index),
            lineage_ids: Arc::new(lineage_ids),
        })
    }

    pub fn empty(sample_rate: SampleRate) -> Self {
        Self::new(sample_rate, Vec::new(), Vec::new(), Vec::new()).expect("空の文書は常に有効")
    }

    pub fn sample_rate(&self) -> SampleRate {
        self.sample_rate
    }

    /// 開始位置順のChunk。
    pub fn chunks(&self) -> &[Chunk] {
        &self.chunks
    }

    /// 本文の並び順（文書順）のSegment。同時発話では時間範囲が重なり得る。
    pub fn segments(&self) -> &[Arc<Segment>] {
        &self.segments
    }

    /// ID系譜（追記のみ）。
    pub fn lineage(&self) -> &[Arc<LineageRecord>] {
        &self.lineage
    }

    pub fn contains(&self, id: SegmentId) -> bool {
        self.index.contains_key(&id)
    }

    /// 文書順のインデックス。
    pub fn index_of(&self, id: SegmentId) -> Option<usize> {
        self.index.get(&id).copied()
    }

    pub fn segment(&self, id: SegmentId) -> Option<&Arc<Segment>> {
        self.index_of(id).map(|i| &self.segments[i])
    }

    pub fn chunk(&self, id: ChunkId) -> Option<&Chunk> {
        self.chunk_index.get(&id).map(|index| &self.chunks[*index])
    }

    /// IDが文書内（Chunk・Segment・系譜の旧ID含む）で使用済みか。新規ID生成時の重複検査に使う。
    pub fn is_id_taken(&self, id: Id16) -> bool {
        self.chunk_index.contains_key(&ChunkId(id))
            || self.index.contains_key(&SegmentId(id))
            || self.lineage_ids.contains(&id)
    }

    /// 範囲と交差するChunk（開始位置順）。
    pub fn chunks_intersecting(&self, range: SampleRange) -> Vec<Chunk> {
        let first_possible = self
            .chunks
            .partition_point(|chunk| chunk.range.end() <= range.start());
        self.chunks[first_possible..]
            .iter()
            .take_while(|chunk| chunk.range.start() < range.end())
            .filter(|chunk| chunk.range.intersects(&range))
            .copied()
            .collect()
    }

    /// Segmentに関連するChunk（時間範囲の交差から導出）。
    pub fn chunks_of(&self, id: SegmentId) -> Vec<Chunk> {
        self.segment(id)
            .map(|s| self.chunks_intersecting(s.range()))
            .unwrap_or_default()
    }

    /// Chunkに関連するSegment（文書順）。
    ///
    /// Segmentは文書順で時間順とは限らないため、時間検索用indexを導入する場合も
    /// 結果順序の復元コストと追加メモリを実測してから判断する。現状は線形走査を維持する。
    pub fn segments_of(&self, id: ChunkId) -> Vec<Arc<Segment>> {
        let Some(chunk) = self.chunk(id) else {
            return Vec::new();
        };
        self.segments
            .iter()
            .filter(|s| s.range().intersects(&chunk.range))
            .cloned()
            .collect()
    }

    /// 全 Chunk の要約（[`Self::chunks`] と同じ順）を Segment の一度の走査で求める
    /// （GPT-PERF-002A）。Chunk ごとに [`Self::segments_of`] と [`Self::representative_speaker_of`]
    /// を呼ぶと O(Chunk 数 × Segment 数) の走査と一時 Vec が要るので、射影はこちらを使う。
    /// 結果は両者と同じ（Segment は文書順に見るので、話者の出現順も同じ）。
    pub fn chunk_summaries(&self) -> Vec<ChunkSummary> {
        self.chunk_summaries_in(0..self.chunks.len())
    }

    /// 時間順の `part` 番目の Chunk だけの要約。
    pub fn chunk_summaries_in(&self, part: Range<usize>) -> Vec<ChunkSummary> {
        #[derive(Default)]
        struct Acc {
            has_segments: bool,
            speakers: Vec<SpeakerId>,
            has_unassigned: bool,
        }
        let mut acc: Vec<Acc> = std::iter::repeat_with(Acc::default)
            .take(part.len())
            .collect();
        let chunks = &self.chunks[part];
        let (Some(from), Some(to)) = (chunks.first(), chunks.last()) else {
            return Vec::new();
        };
        let mut speakers: Vec<SpeakerId> = Vec::new();
        for segment in &self.segments {
            let range = segment.range();
            if range.end() <= from.range.start() || to.range.end() <= range.start() {
                continue;
            }
            // 話者は発話ごとに 1 回だけ数え、またがる Chunk のそれぞれに足す。
            speakers.clear();
            let has_unassigned = add_speakers(segment, &mut speakers);
            let first = chunks.partition_point(|chunk| chunk.range.end() <= range.start());
            for (offset, chunk) in chunks[first..].iter().enumerate() {
                if chunk.range.start() >= range.end() {
                    break;
                }
                if !chunk.range.intersects(&range) {
                    continue;
                }
                let a = &mut acc[first + offset];
                a.has_segments = true;
                a.has_unassigned |= has_unassigned;
                for speaker in &speakers {
                    if !a.speakers.contains(speaker) {
                        a.speakers.push(*speaker);
                    }
                }
            }
        }
        acc.into_iter()
            .map(|a| ChunkSummary {
                has_segments: a.has_segments,
                representative_speaker: representative(a.speakers, a.has_unassigned),
            })
            .collect()
    }

    /// Chunkの代表話者（補助情報）。
    pub fn representative_speaker_of(&self, id: ChunkId) -> RepresentativeSpeaker {
        let mut speakers: Vec<SpeakerId> = Vec::new();
        let mut has_unassigned = false;
        for segment in self.segments_of(id) {
            has_unassigned |= add_speakers(&segment, &mut speakers);
        }
        representative(speakers, has_unassigned)
    }

    /// Segmentを差し替えた新しい文書（Chunk・系譜は維持）。
    pub fn with_segments(&self, segments: Vec<Arc<Segment>>) -> DomainResult<Self> {
        Self::new(
            self.sample_rate,
            self.chunks.clone(),
            segments,
            self.lineage.clone(),
        )
    }

    /// 各要素を差し替えた新しい文書。
    pub fn with_parts(
        &self,
        chunks: Vec<Chunk>,
        segments: Vec<Arc<Segment>>,
        lineage: Vec<Arc<LineageRecord>>,
    ) -> DomainResult<Self> {
        Self::new(self.sample_rate, chunks, segments, lineage)
    }
}

/// Chunk の要約（[`TranscriptDocument::chunk_summaries`]）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChunkSummary {
    /// 交差する Segment がある。
    pub has_segments: bool,
    pub representative_speaker: RepresentativeSpeaker,
}

/// 発話の話者を、出た順に重複なく足す。未割り当ての文字があれば `true`。
fn add_speakers(segment: &Segment, speakers: &mut Vec<SpeakerId>) -> bool {
    let mut has_unassigned = false;
    let mut previous = None;
    for c in segment.chars() {
        match c.speaker {
            // ほとんどの文字は前の文字と同じ話者。
            Some(speaker) if previous != Some(speaker) => {
                if !speakers.contains(&speaker) {
                    speakers.push(speaker);
                }
                previous = Some(speaker);
            }
            Some(_) => {}
            None => has_unassigned = true,
        }
    }
    has_unassigned
}

fn representative(speakers: Vec<SpeakerId>, has_unassigned: bool) -> RepresentativeSpeaker {
    match speakers.len() {
        n if n >= 2 => RepresentativeSpeaker::Mixed(speakers),
        1 if !has_unassigned => RepresentativeSpeaker::Uniform(speakers[0]),
        _ => RepresentativeSpeaker::Unknown,
    }
}

#[cfg(test)]
mod clone_index_tests {
    use super::*;

    #[test]
    fn cloning_document_shares_immutable_indexes() {
        let document = TranscriptDocument::empty(SampleRate::new(16_000).unwrap());
        let cloned = document.clone();

        assert!(Arc::ptr_eq(&document.index, &cloned.index));
        assert!(Arc::ptr_eq(&document.chunk_index, &cloned.chunk_index));
        assert!(Arc::ptr_eq(&document.lineage_ids, &cloned.lineage_ids));
    }
}
