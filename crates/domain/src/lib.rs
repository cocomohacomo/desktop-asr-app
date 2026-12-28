//! ドメインモデル: ID・時間軸・書記素・Chunk/Segment・構造編集。
//!
//! 基本仕様（docs/basic-specification.md）の不変条件を型と生成時検証で守る。
//! 内部表現と仕様解釈は docs/adr/0002-domain-model.md。
//! UI・OS・I/O に依存しない。

pub mod error;
pub mod ids;
pub mod position;
pub mod recognition;
pub mod structure;
pub mod text;
pub mod timeline;
pub mod transcript;
pub mod trim;

#[cfg(feature = "test-support")]
pub mod testing;

pub use error::{DomainError, DomainResult, ErrorKind};
pub use ids::{ChunkId, Generation, Id16, IdSource, JobId, RandomIdSource, SegmentId, SpeakerId};
pub use position::{EditResult, TextPosition, TextRange};
pub use timeline::{SamplePosition, SampleRange, SampleRate};
pub use transcript::{
    CharAlignment, Chunk, ChunkSummary, LineageKind, LineageRecord, MAX_HEADING_CHARS,
    MAX_NOTE_CHARS, RepresentativeSpeaker, Segment, SegmentMarks, SpeakerSpan, TimePrecision,
    TranscriptChar, TranscriptDocument,
};
