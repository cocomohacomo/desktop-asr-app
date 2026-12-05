//! コア → UI のイベント（§4.3）。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::command::PlaybackMode;
use crate::common::{Id16, SamplePos};
use crate::document::{DocumentPatch, DocumentView, PartialView, RecognitionLock};
use crate::status::StatusView;

/// 文書・状態イベント。配送順は保証される。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
pub enum CoreEvent {
    /// 文書全体（オープン時・再同期時・購読開始時）。
    DocumentSnapshot {
        document: DocumentView,
    },
    /// 1 Undo単位 = 1 Patch。
    DocumentPatch {
        patch: DocumentPatch,
    },
    /// 世代検査済みのPartialだけを送る。
    PartialUpdated {
        partial: PartialView,
    },
    #[serde(rename_all = "camelCase")]
    PartialCleared {
        job_id: Id16,
    },
    /// 新規確定Segment。直前の `DocumentPatch` と同じ版。
    #[serde(rename_all = "camelCase")]
    FinalCommitted {
        #[ts(type = "number")]
        doc_revision: u64,
        segment_ids: Vec<Id16>,
    },
    StatusChanged {
        status: StatusView,
    },
    RecognitionLockChanged {
        locks: Vec<RecognitionLock>,
    },
    /// 再生モード・対象Segment・速度・音量（16.21.6）。位置は Stream の `PlaybackPosition`。
    PlaybackStateChanged {
        playback: PlaybackView,
    },
    /// 声紋ストアの状態と登録されている人（APP-12）。
    VoiceprintsChanged {
        voiceprints: VoiceprintLibraryView,
    },
    #[serde(rename_all = "camelCase")]
    UndoStateChanged {
        can_undo: bool,
        can_redo: bool,
        undo_label: Option<String>,
        redo_label: Option<String>,
    },
    FeatureStates {
        features: Vec<FeatureEntry>,
    },
    Notice {
        level: NoticeLevel,
        code: String,
        message: String,
    },
    /// 開いているプロジェクト（新規・開く・保存・閉じる）。
    ProjectChanged {
        project: ProjectView,
    },
}

/// 開いているプロジェクト。保存の状態は `StatusView.save`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectView {
    /// 保存先の .vdoc（まだ保存していなければ無し）。
    pub path: Option<String>,
    /// 表示名（ファイル名、無ければ取り込んだ音声の名前、どちらも無ければ「無題」）。
    pub name: String,
    /// 保存していない変更がある。
    pub dirty: bool,
}

/// 再生状態。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackView {
    pub mode: PlaybackMode,
    /// ループ再生の対象（本文のキャレットが属するSegment）。
    pub segment_id: Option<Id16>,
    /// 再生速度（0.5〜5.0）。
    pub rate: f32,
    /// 音量（0.0〜1.0、0 はミュート）。
    pub volume: f32,
}

/// 声紋ストア（正本は ASR ライブラリの暗号化声紋ストア, 16.37.3）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct VoiceprintLibraryView {
    pub state: VoiceprintStoreState,
    pub profiles: Vec<VoiceprintProfileView>,
    /// 書き込み・読み込みの途中（終わると次の `VoiceprintsChanged` が届く）。
    pub working: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum VoiceprintStoreState {
    /// 読み込み中。
    Loading,
    Ready,
    /// 機能ごと使えない（ASR ライブラリが無い、暗号化できない環境）。平文に退避しない。
    Unavailable {
        reason: String,
    },
    /// ファイルを開けない（別のユーザー・PC、鍵が無い、改ざん）。上書きしない。
    AccessDenied {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct VoiceprintProfileView {
    pub id: String,
    pub display_name: String,
    /// 声紋のサンプル数（約 3 秒ごとに 1 つ）。
    pub samples: u32,
    pub seconds: f64,
    /// 識別に使うか。
    pub active: bool,
}

/// 高頻度ストリーム。間引いてよい。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
pub enum StreamEvent {
    PlaybackPosition {
        position: SamplePos,
    },
    /// チャンネル別の入力レベル（dBFS）。
    InputLevel {
        channels: Vec<f32>,
    },
    /// 未永続化区間を保存済みと表示しないため、両方の境界を送る。
    #[serde(rename_all = "camelCase")]
    RecordingHead {
        captured_until: SamplePos,
        persisted_until: SamplePos,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum NoticeLevel {
    Info,
    Warning,
    Error,
}

/// 成熟度を表示する機能（ui-state-contract §3.5）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum FeatureKey {
    Normalization,
    ContextCorrection,
    Diarization,
    Voiceprint,
    EnglishModel,
    ArrayMode,
    HotwordsLive,
    DictionaryLive,
}

/// 機能の成熟度（R3: 未検証・実験的な機能を標準機能と見せない）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FeatureState {
    Available,
    Experimental,
    ModelDependent,
    Unverified,
    Unavailable { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FeatureEntry {
    pub key: FeatureKey,
    pub state: FeatureState,
}
