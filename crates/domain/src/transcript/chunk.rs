//! Chunk・代表話者・ID系譜。

use crate::ids::{ChunkId, Id16, SpeakerId};
use crate::timeline::SampleRange;

/// 永続Chunk（音声区間の管理単位）。必ず原本音声上の時間範囲を持つ。
///
/// 音声を持たない Null Chunk は永続Chunkではなく、再認識コンテキストの空要素として
/// [`crate::recognition::ContextSlot::Null`] で表す（16.2, 16.19.6）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Chunk {
    pub id: ChunkId,
    pub range: SampleRange,
}

/// Chunkの代表話者（補助情報）。Segment単位の話者情報から導出し、Segmentを上書きしない。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepresentativeSpeaker {
    /// 関連する全文字が同じ話者。
    Uniform(SpeakerId),
    /// 2人以上の話者が含まれる（出現順）。
    Mixed(Vec<SpeakerId>),
    /// 関連Segmentがない、または未割り当ての文字を含み一意に決まらない。
    Unknown,
}

/// ID系譜の操作種別。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineageKind {
    SegmentSplit,
    SegmentMerge,
    ChunkMerge,
    /// 再認識による置き換え（前・対象・後の Chunk と、その範囲の Segment）。
    ReRecognition,
}

/// 旧IDと新IDの対応（6.2, 16.22 #15）。通常の編集画面では表示せず、履歴・詳細で参照する。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LineageRecord {
    pub kind: LineageKind,
    pub source_ids: Vec<Id16>,
    pub result_ids: Vec<Id16>,
}
