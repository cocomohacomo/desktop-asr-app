//! ステータスバー（§4.5, ui-state-contract §3.3）。本文テキストは含めない（R4）。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::common::{Id16, Progress, SamplePos};
use crate::event::FeatureKey;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct StatusView {
    pub recording: RecordingStatus,
    pub engines: EngineStatus,
    pub asr: AsrStatus,
    pub speaker: SpeakerStatus,
    pub save: SaveStatus,
    pub batch: BatchStatus,
    /// メモリ不足で制限中の機能（16.37.4）。
    pub limited_by_memory: Vec<FeatureKey>,
    pub issues: Vec<Issue>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecordingStatus {
    pub state: RecordingState,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub channels: Option<u16>,
    /// 取得済み境界。
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub captured_until: Option<SamplePos>,
    /// 永続化を確認した境界（R5: これより後ろを保存済みと見せない）。
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub persisted_until: Option<SamplePos>,
    /// 録音状態とは別に持つ（16.26.2）。
    pub persistence: PersistenceState,
    /// 自動で再開する一時停止（録音中にデバイスが使えなくなった）。無ければ利用者の一時停止か、一時停止していない。
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub auto_resume: Option<AutoResume>,
}

/// 録音中にデバイスが使えなくなって一時停止したときの、自動の再開を待つ段階。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum AutoResume {
    /// 入力デバイスを開き直している（既定のデバイス、選んだデバイスが無ければ既定）。
    WaitingForDevice,
    /// 新しいデバイスを開いた。音を検出したら録音を再開する。
    WaitingForSound,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum RecordingState {
    Idle,
    Starting,
    Recording,
    /// 一時停止中（`PauseRecording`）。録音時間は進まない。
    Paused,
    Stopping,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PersistenceState {
    Ok,
    Failed,
}

/// Live / Offline の2系統（16.37.4）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct EngineStatus {
    pub live: LiveEngineState,
    pub offline: OfflineEngineState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum LiveEngineState {
    /// 準備中でも録音は開始できる。
    Preparing,
    Ready,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum OfflineEngineState {
    Released,
    Loading,
    Ready,
    Busy,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AsrStatus {
    pub state: AsrState,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<String>,
    pub progress: Progress,
    /// 音声ファイル全体の文字起こし中だけ入る。`CancelJob` で止める対象。
    /// 録音中の認識・再認識（`RecognitionLock.jobId` で止める）では入らない。
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_id: Option<Id16>,
    /// 途中で終わった（止めた・落ちた後に復旧した）文字起こしがあり、`StartRecognition` で続きから始まる。
    #[serde(default)]
    pub resumable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum AsrState {
    Idle,
    LoadingModel,
    Running,
    Cancelling,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct SpeakerStatus {
    pub state: SpeakerState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SpeakerState {
    Off,
    Running,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SaveStatus {
    pub state: SaveState,
    /// ISO 8601。
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_saved_at: Option<String>,
    /// `state == Failed` のときだけ: 今回の失敗の Notice コードと本文。状態と同じ更新で届くので、
    /// 画面は前回の失敗の通知と取り違えない（R-14）。
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<SaveFailure>,
}

/// 保存の失敗の理由（`Notice` の `code`・`message` と同じもの）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SaveFailure {
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum SaveState {
    Saved,
    Dirty,
    Saving,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct BatchStatus {
    pub running: u32,
    pub queued: u32,
    pub progress: Progress,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct Issue {
    pub level: crate::event::NoticeLevel,
    pub code: String,
    pub message: String,
}

impl StatusView {
    /// 何も動いていない状態。
    pub fn idle() -> Self {
        Self {
            recording: RecordingStatus {
                state: RecordingState::Idle,
                device: None,
                channels: None,
                captured_until: None,
                persisted_until: None,
                persistence: PersistenceState::Ok,
                auto_resume: None,
            },
            engines: EngineStatus {
                live: LiveEngineState::Preparing,
                offline: OfflineEngineState::Released,
            },
            asr: AsrStatus {
                state: AsrState::Idle,
                stage: None,
                progress: Progress::None,
                job_id: None,
                resumable: false,
            },
            speaker: SpeakerStatus {
                state: SpeakerState::Off,
            },
            save: SaveStatus {
                state: SaveState::Saved,
                last_saved_at: None,
                failure: None,
            },
            batch: BatchStatus {
                running: 0,
                queued: 0,
                progress: Progress::None,
            },
            limited_by_memory: Vec::new(),
            issues: Vec::new(),
        }
    }
}
