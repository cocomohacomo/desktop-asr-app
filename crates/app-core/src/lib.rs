//! コアのファサード（docs/implementation-code-plan.md §6.1）。
//!
//! - [`Core`]は文書・Undo履歴・版を持ち、契約の [`contract::Command`] を処理して
//!   [`contract::CoreEvent`] を返す。ドメイン状態を変更するのはここだけ。
//! - [`CoreHandle`]は `Core` を専用スレッド（コアアクター、単一書込者）で動かし、
//!   任意のスレッドからコマンドを送り、イベントを購読する。
//! - [`projection`]はドメインの文書から画面向けの表示用射影と差分を作る。
//! - 認識（[`Recognizer`]、製品は `asr_adapter::LiveEngine`）の結果は、アクター経由で
//!   [`Core`] が文書へ反映する（Final は Chunk と Segment として末尾に加える）。
//! - 録音（[`Microphone`] が開く `audio::Source`）はアクターが `audio::Recorder` で
//!   ジャーナルへ永続化しながら認識器へ供給し、境界と失敗を [`Core`] が状態として持つ。
//! - 再生（`audio::Player`）は、何をどこから鳴らすかを [`Core`] が決め、アクターが実行する。
//! - 声紋（[`Voiceprints`]、製品は `asr_adapter::VoiceprintStore`）は ASR ライブラリの
//!   暗号化声紋ストアが正本。[`Core`] が受け付けを判断し、アクターの専用スレッドで 1 つずつ行う。
//! - ASR 設定と辞書はアプリ管理 DB（`store`）に保存する。エンジンの生成時の設定が変わったら、
//!   アクターが [`EngineFactory`] でエンジンを作り直す（録音・認識の後）。

mod actor;
mod audio_cache;
mod backup;
mod batch;
#[cfg(test)]
mod child_process;
mod core;
mod db_backup;
pub mod demo;
mod dictionary_csv;
mod edit_journal;
mod enroll_quality;
mod fault;
mod feeding;
mod import_check;
mod input_device;
mod key_bindings;
mod learning;
mod lock;
mod playback;
mod project;
mod project_metadata;
pub mod projection;
mod projector;
mod recognition;
mod recording;
mod recovery;
mod rename;
mod replacing;
mod rerecognition;
pub mod resources;
mod settings;
mod settings_file;
mod speaker_check;
mod speaker_fix;
mod speakers;

pub(crate) use vdoc::storage_error;
mod text_match;
mod text_recognition;
mod text_stage;
mod trim;
mod unheard;
mod voiceprint;
mod voiceprint_backup;

pub use actor::{
    AsrMailboxStats, AsrPipelineStats, AudioLoader, CoreHandle, EngineFactory, EventSink,
    FileLoader, Microphone, Prepared, Services, StreamSink,
};
pub use backup::{BackupState, DEFAULT_BACKUP_MINUTES, Leftover, valid_backup_minutes};
pub use batch::{RESUME_BACKLOG_SEC, WAIT_BACKLOG_SEC};
pub use core::{Core, SpeakerEntry};
pub use db_backup::{
    DB_BACKUP_GENERATIONS, DB_BACKUP_INTERVAL, DbBackupInfo, DbBackups, Sealer, losses,
};
pub use playback::{PlaybackAction, PlaybackState, RATE_RANGE};
pub use project::{JournalRecoveryPlan, ProjectState, SaveRequest, app_stamp};
pub use recognition::{
    ActiveJob, AudioTrack, EngineAvailability, RecognitionInput, Recognizer, StartedJob,
};
pub use recording::{RecordingPhase, RecordingSession, RecordingStart};
pub use settings::{EngineConfig, MAX_HOTWORDS, check_hotwords};
pub use voiceprint::{
    ENROLL_SECONDS, VoiceprintDone, VoiceprintError, VoiceprintErrorKind, VoiceprintOp,
    VoiceprintService, VoiceprintState, Voiceprints,
};
pub use voiceprint_backup::{
    MIN_PASSPHRASE_CHARS, VOICEPRINT_BACKUP_GENERATIONS, VoiceprintBackupInfo, VoiceprintBackups,
};
