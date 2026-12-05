//! sherpa-embed-asr（C ABI 0.20.0 以降）の Adapter。
//!
//! - [`Library`] は実行時読み込み、版・構造体の照合、エンジンなしの関数（配布物検査・実効設定・
//!   モデル最適化・音声ファイル読み込み）。
//! - [`LiveEngine`] はライブ認識。エンジンを専用スレッドに閉じ込め、供給・操作・イベント配送を分ける。
//! - [`Engine`] はエンジン1個（`Send` ではない。1スレッドで使う）。ファイル処理などで直接使える。
//!
//! ネイティブの型・ポインタはこのクレートの外へ出さない。イベントは [`AsrEvent`] へ写して渡す。
//! 設計の根拠は docs/asr-integration-assessment.md §8 と docs/asr-performance-plan.md §12。

mod engine;
mod error;
mod event;
mod library;
mod live;
mod options;
pub mod sys;

pub use engine::{Engine, EngineInfo, EventSink};
pub use error::{AsrError, Result};
pub use event::{AsrEvent, EventKind};
pub use library::{DecodedAudio, Library, LibraryInfo};
pub use live::{Delivery, FeedPolicy, FeedStats, LiveConfig, LiveEngine, SAMPLE_RATE};
pub use options::{DiarizationBackend, EngineOptions, PartialCadence};
