//! Versioned, checksummed journal for non-coalescible ASR events.
//!
//! The journal is deliberately not connected to either queue yet. It establishes and tests
//! the durable record contract before queue ownership and replay semantics are changed.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::{AsrEvent, EventKind};

const MAGIC: &[u8; 4] = b"ASRJ";
const VERSION: u16 = 1;
const HEADER_LEN: usize = 40;
const MAX_PAYLOAD_LEN: usize = 64 * 1024 * 1024;

/// A decoded durable delivery. `sequence` is journal-global; generation and stream
/// identify the producer lifecycle to which the event belongs.
#[derive(Debug, Clone, PartialEq)]
pub struct JournalRecord {
    pub sequence: u64,
    pub generation: u64,
    pub stream: u64,
    pub event: AsrEvent,
}

/// Errors are fail-closed: only an incomplete final record is treated as a torn tail.
#[derive(Debug)]
pub enum JournalError {
    Io(io::Error),
    Encode(serde_json::Error),
    InvalidHeader { offset: u64, reason: &'static str },
    ChecksumMismatch { offset: u64 },
    NonMonotonicSequence { offset: u64 },
    PayloadTooLarge { length: usize },
}

impl std::fmt::Display for JournalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "ASR event journal I/O: {error}"),
            Self::Encode(error) => write!(f, "ASR event journal encoding: {error}"),
            Self::InvalidHeader { offset, reason } => {
                write!(f, "invalid ASR event journal record at {offset}: {reason}")
            }
            Self::ChecksumMismatch { offset } => {
                write!(f, "ASR event journal checksum mismatch at {offset}")
            }
            Self::NonMonotonicSequence { offset } => {
                write!(f, "ASR event journal sequence is not increasing at {offset}")
            }
            Self::PayloadTooLarge { length } => {
                write!(f, "ASR event journal payload is too large: {length}")
            }
        }
    }
}

impl std::error::Error for JournalError {}

impl From<io::Error> for JournalError {
    fn from(value: io::Error) -> Self { Self::Io(value) }
}

impl From<serde_json::Error> for JournalError {
    fn from(value: serde_json::Error) -> Self { Self::Encode(value) }
}

#[derive(Serialize, Deserialize)]
struct EventDto {
    kind: i32,
    event_sequence: u64,
    text: String,
    raw_text: Option<String>,
    speaker: Option<String>,
    other_speaker: Option<String>,
    speaker_name: Option<String>,
    speaker_status: Option<String>,
    speaker_confidence: f64,
    t0: f64,
    t1: f64,
    speech_t0: f64,
    speech_t1: f64,
    t0_unix: f64,
    t1_unix: f64,
    char_times: Vec<f64>,
    turn_index: i32,
    speaker_count: i32,
    overlapped: bool,
    backchannel: bool,
    correction_applied: bool,
    correction_prob: f64,
    correction_options: Option<String>,
    rtf: f64,
    audio_sec: f64,
    wall_sec: f64,
    rss_bytes: i64,
    channel: i32,
    language: Option<String>,
    lost_head_sec: f64,
}

impl EventDto {
    fn from_event(event: &AsrEvent) -> Self {
        Self {
            kind: event_kind_code(event.kind),
            event_sequence: event.seq,
            text: event.text.clone(),
            raw_text: event.raw_text.clone(),
            speaker: event.speaker.clone(),
            other_speaker: event.other_speaker.clone(),
            speaker_name: event.speaker_name.clone(),
            speaker_status: event.speaker_status.clone(),
            speaker_confidence: event.speaker_confidence,
            t0: event.t0,
            t1: event.t1,
            speech_t0: event.speech_t0,
            speech_t1: event.speech_t1,
            t0_unix: event.t0_unix,
            t1_unix: event.t1_unix,
            char_times: event.char_times.clone(),
            turn_index: event.turn_index,
            speaker_count: event.speaker_count,
            overlapped: event.overlapped,
            backchannel: event.backchannel,
            correction_applied: event.correction_applied,
            correction_prob: event.correction_prob,
            correction_options: event.correction_options.clone(),
            rtf: event.rtf,
            audio_sec: event.audio_sec,
            wall_sec: event.wall_sec,
            rss_bytes: event.rss_bytes,
            channel: event.channel,
            language: event.language.clone(),
            lost_head_sec: event.lost_head_sec,
        }
    }

    fn into_event(self, stream: u64) -> Result<AsrEvent, JournalError> {
        let kind = event_kind_from_code(self.kind).ok_or(JournalError::InvalidHeader {
            offset: 0,
            reason: "unknown event kind code",
        })?;
        Ok(AsrEvent {
            kind,
            seq: self.event_sequence,
            stream,
            // Instant is process-local and intentionally reconstructed during replay.
            received_at: std::time::Instant::now(),
            text: self.text,
            raw_text: self.raw_text,
            speaker: self.speaker,
            other_speaker: self.other_speaker,
            speaker_name: self.speaker_name,
            speaker_status: self.speaker_status,
            speaker_confidence: self.speaker_confidence,
            t0: self.t0,
            t1: self.t1,
            speech_t0: self.speech_t0,
            speech_t1: self.speech_t1,
            t0_unix: self.t0_unix,
            t1_unix: self.t1_unix,
            char_times: self.char_times,
            turn_index: self.turn_index,
            speaker_count: self.speaker_count,
            overlapped: self.overlapped,
            backchannel: self.backchannel,
            correction_applied: self.correction_applied,
            correction_prob: self.correction_prob,
            correction_options: self.correction_options,
            rtf: self.rtf,
            audio_sec: self.audio_sec,
            wall_sec: self.wall_sec,
            rss_bytes: self.rss_bytes,
            channel: self.channel,
            language: self.language,
            lost_head_sec: self.lost_head_sec,
        })
    }
}

// Stable on-disk codes. Do not use Rust enum discriminants or native ABI constants.
fn event_kind_code(kind: EventKind) -> i32 {
    match kind {
        EventKind::Partial => 1,
        EventKind::Final => 2,
        EventKind::Speaker => 3,
        EventKind::Polished => 4,
        EventKind::Metrics => 5,
        EventKind::Error => 6,
        EventKind::Turn => 7,
        EventKind::Overlap => 8,
        EventKind::Relabel => 9,
        EventKind::LlmContext => 10,
        EventKind::Correction => 11,
        EventKind::Normalized => 12,
        EventKind::Unknown(value) => -value.abs().max(1),
    }
}

fn event_kind_from_code(code: i32) -> Option<EventKind> {
    Some(match code {
        1 => EventKind::Partial,
        2 => EventKind::Final,
        3 => EventKind::Speaker,
        4 => EventKind::Polished,
        5 => EventKind::Metrics,
        6 => EventKind::Error,
        7 => EventKind::Turn,
        8 => EventKind::Overlap,
        9 => EventKind::Relabel,
        10 => EventKind::LlmContext,
        11 => EventKind::Correction,
        12 => EventKind::Normalized,
        value if value < 0 => EventKind::Unknown(value.saturating_neg()),
        _ => return None,
    })
}

/// Append-only journal. Each successful append is flushed through the OS with sync_data.
#[derive(Debug)]
pub struct DurableEventJournal {
    path: PathBuf,
    file: File,
    next_sequence: u64,
}

impl DurableEventJournal {
    /// Open or create a journal, validating all complete records and truncating only a torn tail.
    pub fn open(path: impl AsRef<Path>) -> Result<(Self, Vec<JournalRecord>), JournalError> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new().create(true).read(true).write(true).open(&path)?;
        let records = recover(&mut file)?;
        let next_sequence = records.last().map_or(1, |record| record.sequence.saturating_add(1));
        file.seek(SeekFrom::End(0))?;
        Ok((Self { path, file, next_sequence }, records))
    }

    pub fn path(&self) -> &Path { &self.path }

    /// Persist the complete record before returning its journal sequence.
    pub fn append(&mut self, generation: u64, event: &AsrEvent) -> Result<u64, JournalError> {
        if event.kind == EventKind::Partial {
            return Err(JournalError::InvalidHeader {
                offset: self.file.seek(SeekFrom::End(0))?,
                reason: "Partial events are coalesced in memory and cannot be journaled",
            });
        }
        let payload = serde_json::to_vec(&EventDto::from_event(event))?;
        if payload.len() > MAX_PAYLOAD_LEN || payload.len() > u32::MAX as usize {
            return Err(JournalError::PayloadTooLarge { length: payload.len() });
        }
        let sequence = self.next_sequence;
        let mut header = [0_u8; HEADER_LEN];
        header[0..4].copy_from_slice(MAGIC);
        header[4..6].copy_from_slice(&VERSION.to_le_bytes());
        header[6..8].copy_from_slice(&0_u16.to_le_bytes());
        header[8..16].copy_from_slice(&sequence.to_le_bytes());
        header[16..24].copy_from_slice(&generation.to_le_bytes());
        header[24..32].copy_from_slice(&event.stream.to_le_bytes());
        header[32..36].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        let checksum = crc32c_parts(&header[..36], &payload);
        header[36..40].copy_from_slice(&checksum.to_le_bytes());

        self.file.seek(SeekFrom::End(0))?;
        self.file.write_all(&header)?;
        self.file.write_all(&payload)?;
        self.file.sync_data()?;
        self.next_sequence = self.next_sequence.checked_add(1).ok_or(
            JournalError::InvalidHeader {
                offset: self.file.seek(SeekFrom::End(0))?,
                reason: "journal sequence exhausted",
            },
        )?;
        Ok(sequence)
    }
}

fn recover(file: &mut File) -> Result<Vec<JournalRecord>, JournalError> {
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(0))?;
    file.read_to_end(&mut bytes)?;
    let mut offset = 0_usize;
    let mut records = Vec::new();
    let mut previous_sequence = 0_u64;

    while offset < bytes.len() {
        let remaining = bytes.len() - offset;
        if remaining < HEADER_LEN {
            file.set_len(offset as u64)?;
            file.sync_data()?;
            break;
        }
        let header = &bytes[offset..offset + HEADER_LEN];
        if &header[..4] != MAGIC {
            return Err(JournalError::InvalidHeader { offset: offset as u64, reason: "bad magic" });
        }
        let version = u16::from_le_bytes(header[4..6].try_into().expect("fixed header slice"));
        if version != VERSION {
            return Err(JournalError::InvalidHeader { offset: offset as u64, reason: "unsupported version" });
        }
        let sequence = u64::from_le_bytes(header[8..16].try_into().expect("fixed header slice"));
        let generation = u64::from_le_bytes(header[16..24].try_into().expect("fixed header slice"));
        let stream = u64::from_le_bytes(header[24..32].try_into().expect("fixed header slice"));
        let payload_len = u32::from_le_bytes(header[32..36].try_into().expect("fixed header slice")) as usize;
        let expected_crc = u32::from_le_bytes(header[36..40].try_into().expect("fixed header slice"));
        if payload_len > MAX_PAYLOAD_LEN {
            return Err(JournalError::PayloadTooLarge { length: payload_len });
        }
        if sequence <= previous_sequence {
            return Err(JournalError::NonMonotonicSequence { offset: offset as u64 });
        }
        let record_end = offset + HEADER_LEN + payload_len;
        if record_end > bytes.len() {
            file.set_len(offset as u64)?;
            file.sync_data()?;
            break;
        }
        let payload = &bytes[offset + HEADER_LEN..record_end];
        if crc32c_parts(&header[..36], payload) != expected_crc {
            return Err(JournalError::ChecksumMismatch { offset: offset as u64 });
        }
        let dto: EventDto = serde_json::from_slice(payload)?;
        let event = dto.into_event(stream)?;
        if event.kind == EventKind::Partial {
            return Err(JournalError::InvalidHeader { offset: offset as u64, reason: "journal contains a coalescible Partial" });
        }
        records.push(JournalRecord { sequence, generation, stream, event });
        previous_sequence = sequence;
        offset = record_end;
    }
    file.seek(SeekFrom::End(0))?;
    Ok(records)
}

fn crc32c_parts(header: &[u8], payload: &[u8]) -> u32 {
    let mut crc = !0_u32;
    for byte in header.iter().chain(payload) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0x82f6_3b78_u32 & (0_u32.wrapping_sub(crc & 1)));
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("asr-event-journal-{}-{name}.bin", std::process::id()))
    }

    #[test]
    fn append_and_reopen_preserves_semantic_event_fields() {
        let path = temp_path("roundtrip");
        let _ = std::fs::remove_file(&path);
        let (mut journal, _) = DurableEventJournal::open(&path).unwrap();
        let mut event = AsrEvent::new(EventKind::Final, "確定本文");
        event.seq = 42;
        event.stream = 7;
        event.raw_text = Some("raw".into());
        event.speaker = Some("speaker-1".into());
        event.char_times = vec![0.1, 0.2, 0.3];
        event.t0 = 1.25;
        event.speech_t1 = 3.5;
        assert_eq!(journal.append(9, &event).unwrap(), 1);
        drop(journal);

        let (_journal, records) = DurableEventJournal::open(&path).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].sequence, 1);
        assert_eq!(records[0].generation, 9);
        assert_eq!(records[0].stream, 7);
        assert_eq!(records[0].event.text, "確定本文");
        assert_eq!(records[0].event.raw_text.as_deref(), Some("raw"));
        assert_eq!(records[0].event.speaker.as_deref(), Some("speaker-1"));
        assert_eq!(records[0].event.char_times, vec![0.1, 0.2, 0.3]);
        assert_eq!(records[0].event.t0, 1.25);
        assert_eq!(records[0].event.speech_t1, 3.5);
        assert!(records[0].event.received_at.elapsed() < Duration::from_secs(1));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn torn_final_header_and_payload_are_truncated_but_complete_records_survive() {
        for (name, tail) in [("header", vec![b'A', b'S']), ("payload", {
            let mut bytes = Vec::new();
            bytes.extend_from_slice(MAGIC);
            bytes.extend_from_slice(&VERSION.to_le_bytes());
            bytes.extend_from_slice(&0_u16.to_le_bytes());
            bytes.extend_from_slice(&2_u64.to_le_bytes());
            bytes.extend_from_slice(&1_u64.to_le_bytes());
            bytes.extend_from_slice(&1_u64.to_le_bytes());
            bytes.extend_from_slice(&100_u32.to_le_bytes());
            bytes.extend_from_slice(&0_u32.to_le_bytes());
            bytes.extend_from_slice(b"short");
            bytes
        })] {
            let path = temp_path(name);
            let _ = std::fs::remove_file(&path);
            let (mut journal, _) = DurableEventJournal::open(&path).unwrap();
            let event = AsrEvent::new(EventKind::Final, "first");
            journal.append(1, &event).unwrap();
            drop(journal);
            let mut file = OpenOptions::new().append(true).open(&path).unwrap();
            file.write_all(&tail).unwrap();
            drop(file);
            let (_journal, records) = DurableEventJournal::open(&path).unwrap();
            assert_eq!(records.len(), 1);
            let _ = std::fs::remove_file(path);
        }
    }

    #[test]
    fn checksum_corruption_fails_closed_instead_of_truncating() {
        let path = temp_path("corrupt");
        let _ = std::fs::remove_file(&path);
        let (mut journal, _) = DurableEventJournal::open(&path).unwrap();
        journal.append(1, &AsrEvent::new(EventKind::Final, "keep me")).unwrap();
        drop(journal);
        let mut bytes = std::fs::read(&path).unwrap();
        *bytes.last_mut().unwrap() ^= 0x01;
        std::fs::write(&path, &bytes).unwrap();
        assert!(matches!(DurableEventJournal::open(&path), Err(JournalError::ChecksumMismatch { .. })));
        assert_eq!(std::fs::metadata(&path).unwrap().len(), bytes.len() as u64);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn partial_events_are_rejected_from_durable_journal() {
        let path = temp_path("partial");
        let _ = std::fs::remove_file(&path);
        let (mut journal, _) = DurableEventJournal::open(&path).unwrap();
        assert!(journal.append(1, &AsrEvent::new(EventKind::Partial, "partial")).is_err());
        drop(journal);
        let _ = std::fs::remove_file(path);
    }
}
