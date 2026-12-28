//! 文書の表示用射影（§4.2, ui-state-contract §3.1〜3.4）。

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::common::{Id16, Progress, SamplePos};

/// 文書全体。オープン時・再同期時に `DocumentSnapshot` で送る。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DocumentView {
    /// 文書の版。変更のたびに1ずつ増える。UIは欠番を検出したら再同期する。
    #[ts(type = "number")]
    #[serde(with = "crate::wire::js_safe")]
    pub doc_revision: u64,
    pub audio: Option<AudioInfo>,
    /// 時間順。
    pub chunks: Vec<Arc<ChunkView>>,
    /// 本文順。変わっていない発話は前の版と同じものを共有する（1 件の変更で全体を写さない）。
    pub segments: Vec<Arc<SegmentView>>,
    pub speakers: Vec<SpeakerView>,
    /// 再認識中の対象（編集・再生禁止）。
    pub locks: Vec<RecognitionLock>,
    /// 保存すると廃棄する、音声の前後の切り取り。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub trim: Option<TrimView>,
}

/// 音声の前後の切り取り（`TrimAudio`）。保存するまで音声と本文は変わらず、元に戻せる。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TrimView {
    /// 残す範囲。
    pub keep: SampleSpan,
    /// 保存すると消える本文（本文順）。
    pub discarded: Vec<TrimmedText>,
}

/// 発話の `[start, end)`（書記素）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TrimmedText {
    pub segment_id: Id16,
    pub start: u32,
    pub end: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AudioInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub total_samples: SamplePos,
}

/// Segment（本文の発話単位）。確定Segmentは必ず有効な時間範囲と1件以上のChunkを持つ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[allow(clippy::struct_excessive_bools)] // 発話の印をそのまま UI へ渡す
#[serde(rename_all = "camelCase")]
pub struct SegmentView {
    pub id: Id16,
    /// 確定本文（改行なし）。位置のやり取りは書記素オフセットで行う。
    pub text: String,
    pub start: SamplePos,
    pub end: SamplePos,
    /// 時間範囲の精度。`chunk` は Chunk 範囲を代替採用したもの（16.31）。
    pub time_precision: TimePrecisionView,
    /// 時間範囲が交差するChunk（1件以上、M:N）。
    pub chunk_ids: Vec<Id16>,
    /// 同じ話者の連続範囲（書記素オフセット、`to` は含まない）。
    pub speaker_spans: Vec<SpeakerSpanView>,
    pub language: Option<String>,
    /// ユーザー編集済み。後着のASR結果で上書きされない。
    pub edit_protected: bool,
    /// 再認識対象。
    pub locked: bool,
    /// 確定後の自動置き換えが直前に起きた（16.37.2）。
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_replaced: Option<AutoReplaced>,
    /// 適用待ちの提案（16.37.2）。空なら何も出さない。
    pub suggestions: Vec<SuggestionView>,
    /// 校正で確認済み（`SetSegmentsReviewed`）。偽なら送らない。
    #[ts(as = "Option<bool>", optional)]
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reviewed: bool,
    /// この発話の前に置く見出し（`SetSegmentNote`）。
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    /// 発話のメモ（`SetSegmentNote`）。
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// 前の発話と話者が同じでも、この発話から新しい段落（`BreakParagraph`）。偽なら送らない。
    #[ts(as = "Option<bool>", optional)]
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paragraph: bool,
    /// 発話の途中で新しい段落が始まる位置（書記素、昇順。0 は含まない）。空なら送らない。
    #[ts(as = "Option<Vec<u32>>", optional)]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paragraph_starts: Vec<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TimePrecisionView {
    Segment,
    Chunk,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SpeakerSpanView {
    pub from: u32,
    pub to: u32,
    pub speaker_id: Option<Id16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AutoReplaced {
    pub kind: AutoReplacedKind,
    /// 置き換えが起きた `docRevision`。表示を消すタイミングはUIが決める。
    #[ts(type = "number")]
    #[serde(with = "crate::wire::js_safe")]
    pub at: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum AutoReplacedKind {
    Normalized,
    Corrected,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SuggestionView {
    pub id: String,
    pub kind: SuggestionKind,
    /// 書記素オフセット。
    pub from: u32,
    pub to: u32,
    pub replacement: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SuggestionKind {
    Normalized,
    Correction,
    Homophone,
}

/// Chunk（音声の処理区間）。Null Chunk は永続Chunkではないため含まない。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChunkView {
    pub id: Id16,
    pub start: SamplePos,
    pub end: SamplePos,
    pub state: ChunkState,
    pub representative_speaker: RepresentativeSpeakerView,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ChunkState {
    Unrecognized,
    Recognizing,
    Recognized,
    Error,
}

/// Chunkの代表話者（Segment話者から導出する補助情報）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum RepresentativeSpeakerView {
    Single { id: Id16 },
    Mixed { ids: Vec<Id16> },
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SpeakerView {
    pub id: Id16,
    pub name: String,
    /// 役割のラベル（司会・記録など。無しは未設定, UX-05）。
    pub role: Option<String>,
}

/// 再認識のロック（ui-state-contract §3.4）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecognitionLock {
    pub job_id: Id16,
    pub state: RecognitionLockState,
    pub locked_segment_ids: Vec<Id16>,
    pub locked_range: SampleSpan,
    pub window: RecognitionWindowView,
    pub progress: Progress,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum RecognitionLockState {
    Running,
    /// 「処理を中止しています」（7章）。
    Cancelling,
}

/// 半開区間 `[start, end)`。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SampleSpan {
    pub start: SamplePos,
    pub end: SamplePos,
}

/// 前・対象・後の3区間（16.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct RecognitionWindowView {
    pub before: ContextSlotView,
    pub target: SampleSpan,
    pub after: ContextSlotView,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ContextSlotView {
    /// 音声を持たない空要素（Null Chunk）。
    Null,
    Audio {
        start: SamplePos,
        end: SamplePos,
    },
}

/// Partial（確定前の認識結果）。確定データとは分離し、編集できない（16.20.7）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PartialView {
    pub job_id: Id16,
    #[ts(type = "number")]
    #[serde(with = "crate::wire::js_safe")]
    pub generation: u64,
    pub anchor_after_segment_id: Option<Id16>,
    /// 最新Partialのみ（古いものはコアで集約済み）。
    pub text: String,
    /// 同時に話しているほかの入力チャンネルの最新Partial（チャンネル順。無ければ空）。
    pub others: Vec<String>,
}

/// 1つのUndo単位に対応する文書の差分。部分状態を送らない。
///
/// UIは `baseRevision` が手元の版と一致するときだけ適用し、一致しなければ再同期する。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DocumentPatch {
    #[ts(type = "number")]
    #[serde(with = "crate::wire::js_safe")]
    pub base_revision: u64,
    #[ts(type = "number")]
    #[serde(with = "crate::wire::js_safe")]
    pub doc_revision: u64,
    /// 本文順で連続するSegment群の置き換え。配列の順に適用する。
    pub segment_blocks: Vec<SegmentBlockPatch>,
    /// 変わったChunkの範囲。認識中は確定のたびにChunkが 1 つ増えるので、全体は送らない。
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chunk_block: Option<ChunkBlockPatch>,
    /// 変更後の話者一覧全体。
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speakers: Option<Vec<SpeakerView>>,
}

/// 時間順のChunkの `at` 番目から `remove` 件を、`insert` で置き換える。
///
/// 変わった最初から最後までの 1 つの範囲で表す（離れた 2 か所の変更なら、間の変わらないChunkも入る）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChunkBlockPatch {
    pub at: u32,
    pub remove: u32,
    pub insert: Vec<Arc<ChunkView>>,
}

/// `afterId` の直後（`null` なら先頭）にある `removeIds` のSegmentを、`insert` で置き換える。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SegmentBlockPatch {
    pub after_id: Option<Id16>,
    pub remove_ids: Vec<Id16>,
    pub insert: Vec<Arc<SegmentView>>,
}
