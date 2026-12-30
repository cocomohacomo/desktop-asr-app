//! UI ↔ コア契約（docs/implementation-code-plan.md §4, docs/ui-state-contract.md）。
//!
//! この型が契約の正本で、TypeScript 側（packages/contract-ts）は `export-ts` で生成する。
//! UIへ渡すのは表示用の射影であり、.vdoc や `domain` の内部構造そのものではない。
//!
//! 互換性: 項目の追加・削除・意味の変更をしたら [`CONTRACT_VERSION`] を上げ、
//! Mock Backend を同時に更新する。

pub mod command;
pub mod common;
pub mod document;
pub mod event;
pub mod status;
pub mod wire;

pub use command::{
    AssignSpeakerTarget, AudioExportFormat, BreakSpeakers, ChunkEdge, Command, CommandResult,
    CsvSource, DictionaryTerm, KeyBinding, LoopMode, PlaybackMode, ProjectAsrSetting,
    RecognitionMode, RejectCode, TermTransferMode, TextOp, TextPos, TextSpan,
};
pub use common::{Id16, Progress, SamplePos};
pub use document::{
    AudioInfo, AutoReplaced, AutoReplacedKind, ChunkBlockPatch, ChunkState, ChunkView,
    ContextSlotView, DocumentPatch, DocumentView, PartialView, RecognitionLock,
    RecognitionLockState, RecognitionWindowView, RepresentativeSpeakerView, SampleSpan,
    SegmentBlockPatch, SegmentView, SpeakerSpanView, SpeakerView, SuggestionKind, SuggestionView,
    TimePrecisionView, TrimView, TrimmedText,
};
pub use event::{
    AppDbBackupView, AppDbBackupsView, AsrRecoveryCandidateView, AsrSettingsView,
    AudioInspectionView, AudioVerdict, BackupView, BackupsView, BatchJobState, BatchJobView,
    BatchStage, BatchThrottle, BatchView, ChangeRecordView, CoreEvent, DictionaryView,
    FeatureEntry, FeatureKey, FeatureState, FileOperation, FileProgressView, FileStage,
    InputDeviceView, InputDevicesView, LanguageOption, LeftoverView, MetadataFieldView,
    NoticeLevel, PlaybackView, ProjectDictionaryView, ProjectInfoView, ProjectMetadataView,
    ProjectSearchHit, ProjectSearchResult, ProjectView, RecentProjectState, RecentProjectView,
    RecoveryKind, RecoveryLifecycleView, RecoveryView, RevisionPart, RevisionView,
    SegmentChangeView, SettingsApply, StreamEvent, VoiceprintBackupKind, VoiceprintBackupView,
    VoiceprintLibraryView, VoiceprintProfileView, VoiceprintStoreState,
};
pub use status::{
    AsrState, AsrStatus, AutoResume, BatchStatus, EngineStatus, Issue, LiveEngineState,
    OfflineEngineState, PersistenceState, RecordingState, RecordingStatus, SaveFailure, SaveState,
    SaveStatus, SpeakerState, SpeakerStatus, StatusView,
};

/// 契約のバージョン（SemVer）。UIは起動時に一致を確認する。
pub const CONTRACT_VERSION: &str = "0.64.0";

/// TypeScript の型定義を `out_dir` へ生成する（既存の内容は消す）。生成したファイル数を返す。
///
/// 依存する型も含めて1型1ファイルで出力し、すべてを再輸出する `index.ts` を作る。
pub fn export_typescript(out_dir: &std::path::Path) -> std::io::Result<usize> {
    use std::fmt::Write as _;
    use std::fs;
    use ts_rs::{Config, TS};

    if out_dir.exists() {
        fs::remove_dir_all(out_dir)?;
    }
    fs::create_dir_all(out_dir)?;

    let config = Config::new().with_out_dir(out_dir);
    let to_io = |e: ts_rs::ExportError| std::io::Error::other(e.to_string());
    <Command as TS>::export_all(&config).map_err(to_io)?;
    <CommandResult as TS>::export_all(&config).map_err(to_io)?;
    <CoreEvent as TS>::export_all(&config).map_err(to_io)?;
    <StreamEvent as TS>::export_all(&config).map_err(to_io)?;

    let mut names = Vec::new();
    for entry in fs::read_dir(out_dir)? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        if let Some(stem) = name.strip_suffix(".ts") {
            names.push(stem.to_owned());
        }
    }
    names.sort();

    let mut index =
        String::from("// 自動生成（cargo run -p contract --bin export-ts）。手で編集しない。\n");
    for name in &names {
        writeln!(index, "export type {{ {name} }} from \"./{name}\";")
            .expect("String への書き込み");
    }
    writeln!(
        index,
        "\n/** 契約のバージョン。コアの `contract::CONTRACT_VERSION` と一致する。 */\nexport const CONTRACT_VERSION = \"{CONTRACT_VERSION}\";"
    )
    .expect("String への書き込み");
    fs::write(out_dir.join("index.ts"), index)?;
    Ok(names.len())
}
