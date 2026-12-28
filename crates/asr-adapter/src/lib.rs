//! sherpa-embed-asr（C ABI 0.20.0 以降）の Adapter。
//!
//! - [`Library`] は実行時読み込み、版・構造体の照合、エンジンなしの関数（配布物検査・実効設定・
//!   モデル最適化・音声ファイル読み込み）。
//! - [`VoiceprintStore`] はエンジン無しの声紋ストア（声紋の正本, 基本仕様 16.37.3）。
//! - [`LiveEngine`] はライブ認識。エンジンを専用スレッドに閉じ込め、供給・操作・イベント配送を分ける。
//! - [`Engine`] はエンジン1個（`Send` ではない。1スレッドで使う）。ファイル処理などで直接使える。
//!
//! ネイティブの型・ポインタはこのクレートの外へ出さない。イベントは [`AsrEvent`] へ写して渡す。
//! 設計の根拠は docs/asr-integration-assessment.md §8 と docs/asr-performance-plan.md §12。

mod engine;
mod error;
mod event;
mod journal;
mod library;
mod live;
mod options;
pub mod power;
pub mod sys;
mod voiceprint;

pub use engine::{Engine, EngineInfo, EventSink};
pub use error::{AsrError, Result};
pub use event::{AsrEvent, EventKind, MICROPHONE_SPEAKER};
pub use journal::{
    AppliedCursor, CursorError, DurableEventJournal, JournalError, JournalOwner, JournalRecord,
    JournalRecoveryInspection, OwnedJournalCandidate, OwnedJournalReader, discover_owned_journals,
    discover_owned_journals_for_project, inspect_owned_journal, inspect_owned_journals_for_project,
    open_owned_journal_reader,
};
pub use library::{DecodedAudio, Library, LibraryInfo, NativeSamples};
pub use live::{Delivery, EngineTurn, FeedPolicy, FeedStats, LiveConfig, LiveEngine, SAMPLE_RATE};
pub use options::{DiarizationBackend, EngineOptions, PartialCadence, transducer_missing};
pub use voiceprint::{
    VoiceprintDetail, VoiceprintProfile, VoiceprintSample, VoiceprintStore, VoiceprintStoreOptions,
};
