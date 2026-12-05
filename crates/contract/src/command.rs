//! UI → コアのコマンド（§4.4）。
//!
//! 戻り値は受理/拒否のみ。状態の変化は `CoreEvent` で届く（UIが結果データを組み立てない）。
//! 文書を変えるコマンドは `baseDocRevision` を持ち、手元の版が古ければ `StaleRevision` で拒否される。
//!
//! バッチ・復旧・設定・話者管理・Chunk境界のコマンドは、該当フェーズで追加する。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::common::{Id16, SamplePos};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
pub enum Command {
    // ---- 文書
    /// 再同期。`DocumentSnapshot` が届く。
    GetDocumentSnapshot,
    /// 未確定編集の確定（Enter）。`ops` を順に適用し、全体で1つのUndo単位とする。
    /// 各操作の位置は直前の操作を適用した後の文書上の位置。
    #[serde(rename_all = "camelCase")]
    CommitSegmentEdit {
        #[ts(type = "number")]
        base_doc_revision: u64,
        ops: Vec<TextOp>,
    },
    #[serde(rename_all = "camelCase")]
    SplitSegment {
        #[ts(type = "number")]
        base_doc_revision: u64,
        at: TextPos,
    },
    #[serde(rename_all = "camelCase")]
    MergeSegments {
        #[ts(type = "number")]
        base_doc_revision: u64,
        segment_ids: Vec<Id16>,
    },
    #[serde(rename_all = "camelCase")]
    MergeChunks {
        #[ts(type = "number")]
        base_doc_revision: u64,
        chunk_ids: Vec<Id16>,
    },
    /// 話者の割り当て（`speakerId: null` は未割り当てに戻す）。
    #[serde(rename_all = "camelCase")]
    AssignSpeaker {
        #[ts(type = "number")]
        base_doc_revision: u64,
        target: AssignSpeakerTarget,
        speaker_id: Option<Id16>,
    },
    Undo,
    Redo,

    // ---- プロジェクト
    NewProject,
    OpenProject {
        path: String,
    },
    Save,
    CloseProject,
    ImportAudio {
        path: String,
    },

    // ---- 録音・認識
    StartRecording,
    StopRecording,
    StartRecognition,
    #[serde(rename_all = "camelCase")]
    CancelJob {
        job_id: Id16,
    },
    /// 隣接する Chunk を再認識する（7章, 16.2）。前後の Chunk を認識コンテキストに加え、
    /// 前・対象・後の 3 つの Chunk として作り直す。結果は正常に終わったときだけ一括で反映し、
    /// 1 つの Undo 単位とする。実行中は範囲の Segment を編集・再生できない（`RecognitionLockChanged`）。
    #[serde(rename_all = "camelCase")]
    RequestReRecognition {
        chunk_ids: Vec<Id16>,
    },
    /// 波形で指定した `[from, to)` を対象にした Chunk 分割（仮境界の確定）と再認識（6.5, 16.2）。
    /// 前・対象・後の 3 つの Chunk に作り直す。短い区間は隣へ広げる。
    ReRecognizeRange {
        from: SamplePos,
        to: SamplePos,
    },

    // ---- 再生
    SetPlaybackMode {
        mode: PlaybackMode,
    },
    #[serde(rename_all = "camelCase")]
    SetLoopSegment {
        segment_id: Id16,
    },
    Seek {
        position: SamplePos,
    },
    /// 再生速度（1.0 = 等速）。
    SetRate {
        rate: f32,
    },
    /// 音量（0.0〜1.0）。
    SetVolume {
        volume: f32,
    },

    // ---- 声紋（APP-12, 16.19.5・16.37.3）。正本は ASR ライブラリの暗号化声紋ストア。
    // 結果は `VoiceprintsChanged`（失敗は `Notice`）で届く。Undo の対象ではない。
    /// 声紋ストアを読み直す（別のプログラムが変えたとき）。
    RefreshVoiceprints,
    /// 文書の音声の `[from, to)`（サンプル位置）から登録する。`profileId` が無ければ新しい人。
    /// 同じ人なら追加登録。無音を除いて 3 秒以上の声が要る。
    #[serde(rename_all = "camelCase")]
    EnrollVoiceprint {
        profile_id: Option<String>,
        display_name: String,
        from: SamplePos,
        to: SamplePos,
    },
    #[serde(rename_all = "camelCase")]
    RenameVoiceprint {
        profile_id: String,
        display_name: String,
    },
    /// 識別に使うか（使わないだけで消さない）。
    #[serde(rename_all = "camelCase")]
    SetVoiceprintActive {
        profile_id: String,
        active: bool,
    },
    /// その人の声紋を全サンプルごと消す（取り消せない）。
    #[serde(rename_all = "camelCase")]
    DeleteVoiceprint {
        profile_id: String,
    },
}

/// 本文上の論理位置（Segment と書記素オフセット）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TextPos {
    pub segment_id: Id16,
    pub offset: u32,
}

/// 文字範囲（文書順で start ≦ end）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TextSpan {
    pub start: TextPos,
    pub end: TextPos,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TextOp {
    /// 改行は除去される。話者は直前文字（先頭なら直後文字）から継承する。
    Insert {
        at: TextPos,
        text: String,
    },
    Delete {
        range: TextSpan,
    },
    /// 削除と挿入を一体で行う（選択中の入力・貼り付け）。
    Replace {
        range: TextSpan,
        text: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AssignSpeakerTarget {
    /// 指定Segmentの全文字。
    #[serde(rename_all = "camelCase")]
    Segments { segment_ids: Vec<Id16> },
    /// キャレットが属する speaker span だけ（16.22 #8）。
    SpanAt { at: TextPos },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PlaybackMode {
    Stop,
    SegmentLoop,
}

/// コマンドの受理/拒否。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum CommandResult {
    Accepted,
    /// R7: 拒否したときは理由を返す。文言は ui-state-contract §6。
    Rejected {
        code: RejectCode,
        message: String,
    },
}

impl CommandResult {
    pub fn rejected(code: RejectCode, message: impl Into<String>) -> Self {
        Self::Rejected {
            code,
            message: message.into(),
        }
    }
}

/// 拒否理由コード（ui-state-contract §6）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
pub enum RejectCode {
    Locked,
    Saving,
    StaleRevision,
    NoValidTime,
    NoTargetSegment,
    SplitAtEdge,
    SplitTimeUndetermined,
    MergeNotAdjacent,
    ChunksNotAdjacent,
    GraphemeBoundary,
    PendingEdit,
    InvariantViolation,
    MemoryLimited,
    FeatureUnavailable,
    /// 声紋ストアにその人が居ない。
    UnknownVoiceprint,
    /// 声紋ストアの前の操作がまだ終わっていない（1 つずつ行う）。
    VoiceprintBusy,
    /// まだ実装していない操作（開発中のみ）。
    NotImplemented,
}
