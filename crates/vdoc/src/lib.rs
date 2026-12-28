//! .vdoc プロジェクトファイル（基本仕様 4章・16.9・16.18.1・16.34.4〜16.34.5・16.34.16〜16.34.17）。
//!
//! - ZIP 互換コンテナ。最上位の `manifest.json` に形式のバージョン、作成・更新したアプリ、
//!   エントリごとのサイズと SHA-256 を持つ（[`Manifest`]）。
//! - 原本音声は `audio/original.<ext>` に無圧縮（Stored）で、バイト列を変えずに入れる。
//!   アプリで録った音は 16 bit の FLAC にして入れる（表せない音だけ 32 bit float の WAV）。
//!   読むときはコンテナ内の位置（[`audio::ByteSlice`]）を直接読む（全体を展開しない）。
//! - JSON は Deflate。Major.Minor で版を管理し、未対応の Major は開かない。
//! - 読み込みはパス・重複・件数・サイズ・圧縮率・CRC・チェックサム・JSON の深さ・参照整合性を
//!   検査し、安全でなければ何も変えずに拒否する（[`open`]）。
//! - 保存は同じフォルダの一時ファイルへ書き、読み直して全体を検証してから置き換える（[`save`]）。
//! - 保存のたびに文書を Revision として記録する（最大 10 件, [`History`]・[`load_revision`]）。
//! - アプリ管理領域へ .vdoc をバックアップし（音声は世代の間で 1 つを共有）、検査してから復元する（[`BackupStore`]）。
//! - 強制終了で残った保存の一時ファイルを検査して回収する（[`find_leftovers`]・[`recover_leftover`]）。
//!
//! 書式の詳細は docs/adr/0003-vdoc-format.md。

mod applied;
mod backup;
mod changes;
mod content_epoch;
mod convert;
mod encode;
mod error;
mod flac;
mod history;
mod limits;
mod metadata;
mod model;
pub mod progress;
mod read;
mod recovery;
mod recovery_binding;
pub mod storage_error;
mod time;
mod write;

pub use applied::AppliedEventCursor;
pub use backup::{
    BackupInfo, BackupOutcome, BackupStore, MAX_BACKUPS, RestoreOutcome, SharedAudio,
};
pub use changes::{
    ChangeLog, ChangeRecord, MAX_CHANGE_RECORDS, MAX_SEGMENTS_PER_RECORD, SegmentChangeRecord,
};
pub use encode::{AudioFormat, export_audio};
pub use error::{VdocError, VdocErrorKind, VdocResult};
pub use history::{History, MAX_REVISIONS, Revision, RevisionPlan};
pub use limits::Limits;
pub use metadata::{
    MAX_META_ITEMS, MAX_META_LINE, MAX_META_TEXT, MetadataField, ProjectMetadata, check_metadata,
    check_title,
};
pub use model::{
    AppStamp, AudioMeta, DictionaryRef, FORMAT_MAJOR, FORMAT_MINOR, FORMAT_NAME,
    MAX_PROJECT_DICTIONARIES, Manifest, ManifestEntry, ProjectMeta, ProjectSettings,
};
pub use read::{
    AudioEntry, FileStamp, OpenedProject, Preserved, RestoredRevision, load_revision,
    load_revision_with_limits, open, open_with_limits,
};
pub use recovery::{discard_leftover, find_leftovers, inspect_leftover, recover_leftover};
pub use recovery_binding::{
    JournalRecoveryBinding, JournalRecoveryBindingInput, RecoveryLifecycle, RecoveryReplayPolicy,
};
pub use time::{format_utc, now_iso8601};
pub use write::{
    AudioPayload, ProjectSnapshot, SaveDurability, SaveOutcome, save, sync_parent_dir,
};

/// 原本音声のエントリ名（`audio/original.<ext>`）。
pub fn audio_entry_name(extension: &str) -> String {
    format!("audio/original.{extension}")
}

/// 保存先と同じフォルダの一時ファイルの名前の先頭（再起動時の回収の目印）。
pub const TEMP_PREFIX: &str = ".vdoc-save-";

/// 1 つのプロジェクトのスピーカー（ID と名前）。Voiceprint は含めない（16.37.3）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Speaker {
    pub id: domain::SpeakerId,
    pub name: String,
    /// 役割のラベル（無しは未設定）。
    pub role: Option<String>,
}
