//! コア → UI のイベント（§4.3）。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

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
