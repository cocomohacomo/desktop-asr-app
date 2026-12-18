//! 本文・Chunk・Segmentのモデル。

mod chunk;
mod document;
mod segment;

pub use chunk::{Chunk, LineageKind, LineageRecord, RepresentativeSpeaker};
pub use document::{ChunkSummary, TranscriptDocument};
pub use segment::{
    CharAlignment, MAX_HEADING_CHARS, MAX_NOTE_CHARS, Segment, SegmentMarks, SpeakerSpan,
    TimePrecision, TranscriptChar,
};
