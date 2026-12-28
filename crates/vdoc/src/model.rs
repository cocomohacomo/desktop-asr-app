//! .vdoc 内の JSON の形（版 1.8）。名前は camelCase。
//!
//! 各ファイルの最上位と Manifest は、知らない項目を `extra` に残し、保存し直しても消さない
//! （16.34.4）。Segment など要素の中の知らない項目は編集で作り直すため保持しない。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

pub const FORMAT_NAME: &str = "vdoc";
/// 後方互換の無い変更で上げる。読めるのはこの Major だけ。
pub const FORMAT_MAJOR: u32 = 1;
/// 後方互換のある追加で上げる。新しい Minor は読める（知らない項目は残す）。
/// 1.1: 保存履歴（`history/revisions.json`・`history/blobs/`）を追加。
/// 1.2: プロジェクトの ASR 設定（`project.json` の `asrSettings`）を追加。
/// 1.3: ASR 適用カーソル（`project.json` の `asrAppliedCursors`）を追加。
/// 1.4: ASR ジャーナル復旧バインディング（`project.json` の `asrJournalRecoveryBindings`）を追加。
/// 1.5: ASR 再起動復旧の意味的な内容世代（`project.json` の `asrContentEpoch`）を追加。
/// 1.6: 発話単位の変更履歴（`history/changes.json`）と、発話の校正済み・見出し・メモを追加。
/// 1.7: プロジェクトのメタ情報（`project.json` の `metadata`）を追加。
/// 1.8: 発話の途中の段落の始まり（`transcript.json` の `paragraphStarts`）を追加。
pub const FORMAT_MINOR: u32 = 8;

pub(crate) const MANIFEST: &str = "manifest.json";
pub(crate) const PROJECT: &str = "project.json";
pub(crate) const CHUNKS: &str = "chunks/chunks.json";
pub(crate) const TRANSCRIPT: &str = "transcript/transcript.json";
pub(crate) const ALIGNMENT: &str = "transcript/alignment.json";
pub(crate) const SPEAKERS: &str = "speakers/speakers.json";
pub(crate) const LINEAGE: &str = "history/lineage.json";

/// 版 1.0 で必ずあるエントリ（音声は `project.json` が指すときだけ）。
pub(crate) const REQUIRED: [&str; 6] = [PROJECT, CHUNKS, TRANSCRIPT, ALIGNMENT, SPEAKERS, LINEAGE];

/// 作成・更新したアプリ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStamp {
    pub app: String,
    pub version: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Compression {
    Stored,
    Deflated,
}

/// エントリ 1 つの記録。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ManifestEntry {
    pub path: String,
    /// 展開後のバイト数。
    pub size: u64,
    /// 展開後の SHA-256（小文字 16 進）。
    pub sha256: String,
    pub compression: Compression,
    /// 無ければプロジェクトとして成り立たない。
    pub required: bool,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// `manifest.json`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub format: String,
    /// `"Major.Minor"`。
    pub format_version: String,
    pub created_by: AppStamp,
    pub updated_by: AppStamp,
    pub created_at: String,
    pub updated_at: String,
    pub entries: Vec<ManifestEntry>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Manifest {
    pub fn entry(&self, path: &str) -> Option<&ManifestEntry> {
        self.entries.iter().find(|e| e.path == path)
    }
}

/// 原本音声の記録（`project.json` の `audio`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioMeta {
    /// コンテナ内のエントリ名（`audio/original.<ext>`）。
    pub entry: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub frames: u64,
    /// 取り込んだときのファイル名（表示用。録音なら無し）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original_name: Option<String>,
}

/// `project.json`。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProjectFile {
    pub project_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// 文書の時間軸（原本音声のサンプルレート）。
    pub sample_rate: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<AudioMeta>,
    #[serde(default, skip_serializing_if = "ProjectSettings::is_empty")]
    pub asr_settings: ProjectSettings,
    /// メタ情報（版 1.7）。
    #[serde(default, skip_serializing_if = "crate::ProjectMetadata::is_empty")]
    pub metadata: crate::ProjectMetadata,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// プロジェクトの ASR 設定（16.20.3・16.20.4）。無い項目はアプリ共通の値を使う。
/// 辞書の本体は持たず、PC ローカルのアプリ DB の辞書への参照だけを持つ。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSettings {
    /// 英語認識の上書き。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub english: Option<bool>,
    /// 正文化の上書き。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize: Option<bool>,
    /// 使う追加辞書（優先する順）。名前は別の PC で辞書が見つからないときの表示用。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dictionaries: Vec<DictionaryRef>,
    /// 話者識別の上書き。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speakers: Option<bool>,
    /// 既知話者の限定（声紋ストアの人への参照）。無ければ登録済みの全員を識別に使う。
    /// 限定中は、ここに無い人と識別された発話を誰にも割り当てない（強制割当しない, 16.20.5）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub known_speakers: Option<Vec<DictionaryRef>>,
    /// 認識モードの上書き（`auto` / `mix` / `separate`。知らない値は読むときに無視する）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recognition_mode: Option<String>,
}

impl ProjectSettings {
    pub fn is_empty(&self) -> bool {
        self.english.is_none()
            && self.normalize.is_none()
            && self.dictionaries.is_empty()
            && self.speakers.is_none()
            && self.known_speakers.is_none()
            && self.recognition_mode.is_none()
    }
}

/// 追加辞書・声紋の人への参照（ID と、見つからないときに表示する名前）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictionaryRef {
    pub id: String,
    pub name: String,
}

/// 1 つのプロジェクトが選べる追加辞書の数の上限。
pub const MAX_PROJECT_DICTIONARIES: usize = 100;

/// 保存し直しても変えないプロジェクトの情報。
#[derive(Debug, Clone, PartialEq)]
pub struct ProjectMeta {
    pub project_id: domain::Id16,
    pub title: Option<String>,
    pub created_at: String,
    pub created_by: AppStamp,
}

// 文書のファイルの形（ここから下）は、項目を JSON の名前の順に並べる（`write::document_json`）。

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChunkDto {
    pub end: u64,
    pub id: String,
    pub start: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ChunksFile {
    pub chunks: Vec<ChunkDto>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum PrecisionDto {
    Segment,
    Chunk,
}

/// 同じ話者が続く文字の範囲（書記素の位置）。`speaker` が無ければ未割り当て。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SpanDto {
    pub from: usize,
    pub len: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speaker: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SegmentDto {
    /// ユーザーが手修正した（16.22.1 の保護対象）。
    #[serde(default)]
    pub edited: bool,
    pub end: u64,
    /// 発話の前に置く見出し。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading: Option<String>,
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    /// 発話のメモ。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// 話者が同じでも、この発話から新しい段落にする。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub paragraph: bool,
    /// 発話の途中で新しい段落が始まる位置（書記素、昇順）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paragraph_starts: Vec<usize>,
    pub precision: PrecisionDto,
    /// 校正で確認済み。
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub reviewed: bool,
    pub speakers: Vec<SpanDto>,
    pub start: u64,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct TranscriptFile {
    /// 本文の順。
    pub segments: Vec<SegmentDto>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// 書記素 `index` の音声上の位置（ASR の文字時刻。終了はある場合だけ）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CharTimeDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<u64>,
    pub index: usize,
    pub start: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AlignmentDto {
    pub chars: Vec<CharTimeDto>,
    pub segment_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AlignmentFile {
    /// 文字時刻のある Segment だけ。
    pub segments: Vec<AlignmentDto>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SpeakerDto {
    pub id: String,
    pub name: String,
    /// 役割のラベル（後から足した項目。無ければ書かない）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SpeakersFile {
    pub speakers: Vec<SpeakerDto>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum LineageKindDto {
    SegmentSplit,
    SegmentMerge,
    ChunkMerge,
    ReRecognition,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LineageDto {
    pub kind: LineageKindDto,
    pub result_ids: Vec<String>,
    pub source_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LineageFile {
    pub records: Vec<LineageDto>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}
