//! Versioned, checksummed journal for non-coalescible ASR events.
//!
//! This module establishes the durable record contract before queue integration.

use crate::{AsrEvent, EventKind};
use fs4::FileExt;
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const MAGIC: &[u8; 4] = b"ASRJ";
const VERSION: u16 = 2;
const FILE_MAGIC: &[u8; 4] = b"ASJF";
const FILE_VERSION: u16 = 2;
const FILE_HEADER_LEN: usize = 32;
const HEADER_LEN: usize = 40;
const MAX_PAYLOAD_LEN: usize = 64 * 1024 * 1024;

/// Durable owner binding for one recognition journal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalOwner {
    pub project_id: String,
    pub job_id: String,
    pub generation: u64,
}

/// A metadata-only candidate for explicit recovery review.
///
/// Discovery does not open, repair, or replay the journal. Callers must subsequently
/// use `DurableEventJournal::open_owned` with this owner; that operation verifies the
/// immutable journal instance ID against the journal header before any tail repair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OwnedJournalCandidate {
    pub path: PathBuf,
    pub owner: JournalOwner,
    pub journal_id: String,
    /// Present only when the durable owner sidecar has a validated v2 session identity.
    pub session_id: Option<String>,
}

/// Read-only reconciliation result for an owned journal and a `ProjectSnapshot` cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalRecoveryInspection {
    pub owner: JournalOwner,
    pub journal_id: String,
    /// Legacy v1 owner sidecars remain inspectable but cannot create a recovery binding.
    pub session_id: Option<String>,
    pub last_sequence: u64,
    /// Terminal marker sequence is a lifecycle boundary, not an unapplied ASR event.
    pub terminal_sequence: Option<u64>,
    pub snapshot_applied_sequence: u64,
    pub unapplied_sequence_range: Option<(u64, u64)>,
}

/// Read-only, lock-holding stream over a validated owned journal.
///
/// The complete journal is validated before the reader is returned. A shared file lock
/// remains held while records are consumed so a cooperating writer cannot append or repair
/// the journal between validation and replay.
#[derive(Debug)]
pub struct OwnedJournalReader {
    file: File,
    owner: JournalOwner,
    journal_id: String,
    session_id: Option<String>,
    next_offset: u64,
    previous_sequence: u64,
    last_sequence: u64,
    terminal_sequence: Option<u64>,
    snapshot_applied_sequence: u64,
}

impl OwnedJournalReader {
    /// Exact identity validated while acquiring the shared journal lock.
    pub fn owner(&self) -> &JournalOwner {
        &self.owner
    }

    pub fn journal_id(&self) -> &str {
        &self.journal_id
    }

    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    pub fn last_sequence(&self) -> u64 {
        self.last_sequence
    }

    pub fn terminal_sequence(&self) -> Option<u64> {
        self.terminal_sequence
    }

    pub fn snapshot_applied_sequence(&self) -> u64 {
        self.snapshot_applied_sequence
    }

    /// Return the next validated record that the snapshot has already applied, in order.
    ///
    /// Call this until it returns `None` before the first [`Self::next_record`], which skips
    /// whatever is left of the applied range.
    pub fn next_applied_record(&mut self) -> Result<Option<JournalRecord>, JournalError> {
        if self.previous_sequence < self.snapshot_applied_sequence {
            self.read_next()
        } else {
            Ok(None)
        }
    }

    /// Return the next validated record after the supplied snapshot cursor.
    ///
    /// Records at or below the cursor are consumed and skipped. At most one decoded record
    /// is retained by this reader at a time.
    pub fn next_record(&mut self) -> Result<Option<JournalRecord>, JournalError> {
        while let Some(record) = self.read_next()? {
            if record.sequence > self.snapshot_applied_sequence {
                return Ok(Some(record));
            }
        }
        Ok(None)
    }

    fn read_next(&mut self) -> Result<Option<JournalRecord>, JournalError> {
        if self.previous_sequence >= self.last_sequence {
            return Ok(None);
        }
        let (record, next_offset) = read_record(
            &mut self.file,
            self.next_offset,
            self.previous_sequence,
            false,
        )?
        .ok_or(JournalError::ChangedAfterValidation {
            offset: self.next_offset,
        })?;
        if record.generation != self.owner.generation {
            return Err(JournalError::InvalidHeader {
                offset: self.next_offset,
                reason: "record generation does not match durable journal owner",
            });
        }
        self.previous_sequence = record.sequence;
        self.next_offset = next_offset;
        Ok(Some(record))
    }
}

impl JournalOwner {
    pub fn new(
        project_id: impl Into<String>,
        job_id: impl Into<String>,
        generation: u64,
    ) -> Result<Self, JournalError> {
        let owner = Self {
            project_id: project_id.into(),
            job_id: job_id.into(),
            generation,
        };
        if !valid_owner_id(&owner.project_id) || !valid_owner_id(&owner.job_id) {
            return Err(JournalError::InvalidOwner);
        }
        Ok(owner)
    }
}

fn valid_owner_id(value: &str) -> bool {
    value.len() == 16
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
}

#[derive(Debug, Clone, PartialEq)]
pub struct JournalRecord {
    pub sequence: u64,
    pub generation: u64,
    pub stream: u64,
    /// Semantic event payload. Terminal records deliberately have no ASR payload.
    pub event: Option<AsrEvent>,
    /// A durable job boundary, not a transcript event.
    pub terminal: bool,
}

#[derive(Debug)]
pub enum JournalError {
    Io(io::Error),
    Encode(serde_json::Error),
    InvalidHeader { offset: u64, reason: &'static str },
    ChangedAfterValidation { offset: u64 },
    ChecksumMismatch { offset: u64 },
    NonMonotonicSequence { offset: u64 },
    CursorAheadOfJournal { applied: u64, last_sequence: u64 },
    PayloadTooLarge { length: usize },
    InvalidOwner,
    OwnerRequired,
    OwnerMismatch,
    SessionIdentityRequired,
}
impl std::fmt::Display for JournalError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "ASR event journal I/O: {e}"),
            Self::Encode(e) => write!(f, "ASR event journal encoding: {e}"),
            Self::InvalidHeader { offset, reason } => {
                write!(f, "invalid ASR journal record at {offset}: {reason}")
            }
            Self::ChangedAfterValidation { offset } => {
                write!(
                    f,
                    "ASR journal changed after read-only validation at {offset}"
                )
            }
            Self::ChecksumMismatch { offset } => {
                write!(f, "ASR journal checksum mismatch at {offset}")
            }
            Self::NonMonotonicSequence { offset } => {
                write!(f, "ASR journal sequence is not contiguous at {offset}")
            }
            Self::CursorAheadOfJournal {
                applied,
                last_sequence,
            } => write!(
                f,
                "ASR applied cursor {applied} is ahead of journal sequence {last_sequence}"
            ),
            Self::PayloadTooLarge { length } => {
                write!(f, "ASR journal payload is too large: {length}")
            }
            Self::InvalidOwner => write!(f, "invalid ASR journal owner identity"),
            Self::OwnerRequired => {
                write!(f, "existing ASR journal has no valid durable owner binding")
            }
            Self::OwnerMismatch => write!(
                f,
                "ASR journal owner or journal instance identity does not match"
            ),
            Self::SessionIdentityRequired => write!(
                f,
                "ASR journal owner sidecar has no durable session identity; legacy journal cannot be bound for recovery"
            ),
        }
    }
}
impl std::error::Error for JournalError {}
impl From<io::Error> for JournalError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}
impl From<serde_json::Error> for JournalError {
    fn from(e: serde_json::Error) -> Self {
        Self::Encode(e)
    }
}

#[derive(Serialize, Deserialize)]
struct EventDto {
    kind_code: i32,
    event_flags: u8,
    event_sequence: u64,
    text: String,
    raw_text: Option<String>,
    speaker: Option<String>,
    other_speaker: Option<String>,
    speaker_name: Option<String>,
    speaker_status: Option<String>,
    speaker_confidence: u64,
    t0: u64,
    t1: u64,
    speech_t0: u64,
    speech_t1: u64,
    t0_unix: u64,
    t1_unix: u64,
    char_times: Vec<u64>,
    turn_index: i32,
    speaker_count: i32,
    correction_prob: u64,
    correction_options: Option<String>,
    rtf: u64,
    audio_sec: u64,
    wall_sec: u64,
    rss_bytes: i64,
    channel: i32,
    language: Option<String>,
    lost_head_sec: u64,
}
impl EventDto {
    fn from_event(e: &AsrEvent) -> Self {
        let (kind_code, kind_unknown) = match e.kind {
            EventKind::Partial => (1, false),
            EventKind::Final => (2, false),
            EventKind::Speaker => (3, false),
            EventKind::Polished => (4, false),
            EventKind::Metrics => (5, false),
            EventKind::Error => (6, false),
            EventKind::Turn => (7, false),
            EventKind::Overlap => (8, false),
            EventKind::Relabel => (9, false),
            EventKind::LlmContext => (10, false),
            EventKind::Correction => (11, false),
            EventKind::Normalized => (12, false),
            EventKind::Unknown(raw) => (raw, true),
        };
        let mut event_flags = u8::from(kind_unknown);
        if e.overlapped {
            event_flags |= 1 << 1;
        }
        if e.backchannel {
            event_flags |= 1 << 2;
        }
        if e.correction_applied {
            event_flags |= 1 << 3;
        }
        Self {
            kind_code,
            event_flags,
            event_sequence: e.seq,
            text: e.text.clone(),
            raw_text: e.raw_text.clone(),
            speaker: e.speaker.clone(),
            other_speaker: e.other_speaker.clone(),
            speaker_name: e.speaker_name.clone(),
            speaker_status: e.speaker_status.clone(),
            speaker_confidence: e.speaker_confidence.to_bits(),
            t0: e.t0.to_bits(),
            t1: e.t1.to_bits(),
            speech_t0: e.speech_t0.to_bits(),
            speech_t1: e.speech_t1.to_bits(),
            t0_unix: e.t0_unix.to_bits(),
            t1_unix: e.t1_unix.to_bits(),
            char_times: e.char_times.iter().map(|value| value.to_bits()).collect(),
            turn_index: e.turn_index,
            speaker_count: e.speaker_count,
            correction_prob: e.correction_prob.to_bits(),
            correction_options: e.correction_options.clone(),
            rtf: e.rtf.to_bits(),
            audio_sec: e.audio_sec.to_bits(),
            wall_sec: e.wall_sec.to_bits(),
            rss_bytes: e.rss_bytes,
            channel: e.channel,
            language: e.language.clone(),
            lost_head_sec: e.lost_head_sec.to_bits(),
        }
    }
    fn into_event(self, stream: u64, offset: u64) -> Result<AsrEvent, JournalError> {
        if self.event_flags & !0x0f != 0 {
            return Err(JournalError::InvalidHeader {
                offset,
                reason: "unsupported event flags",
            });
        }
        let kind = if self.event_flags & 1 != 0 {
            EventKind::Unknown(self.kind_code)
        } else {
            match self.kind_code {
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
                _ => {
                    return Err(JournalError::InvalidHeader {
                        offset,
                        reason: "unknown stable event kind code",
                    });
                }
            }
        };
        Ok(AsrEvent {
            kind,
            seq: self.event_sequence,
            stream,
            received_at: std::time::Instant::now(),
            text: self.text,
            raw_text: self.raw_text,
            speaker: self.speaker,
            other_speaker: self.other_speaker,
            speaker_name: self.speaker_name,
            speaker_status: self.speaker_status,
            speaker_confidence: f64::from_bits(self.speaker_confidence),
            t0: f64::from_bits(self.t0),
            t1: f64::from_bits(self.t1),
            speech_t0: f64::from_bits(self.speech_t0),
            speech_t1: f64::from_bits(self.speech_t1),
            t0_unix: f64::from_bits(self.t0_unix),
            t1_unix: f64::from_bits(self.t1_unix),
            char_times: self.char_times.into_iter().map(f64::from_bits).collect(),
            turn_index: self.turn_index,
            speaker_count: self.speaker_count,
            overlapped: self.event_flags & (1 << 1) != 0,
            backchannel: self.event_flags & (1 << 2) != 0,
            correction_applied: self.event_flags & (1 << 3) != 0,
            correction_prob: f64::from_bits(self.correction_prob),
            correction_options: self.correction_options,
            rtf: f64::from_bits(self.rtf),
            audio_sec: f64::from_bits(self.audio_sec),
            wall_sec: f64::from_bits(self.wall_sec),
            rss_bytes: self.rss_bytes,
            channel: self.channel,
            language: self.language,
            lost_head_sec: f64::from_bits(self.lost_head_sec),
        })
    }
}

#[derive(Debug)]
pub struct DurableEventJournal {
    path: PathBuf,
    file: File,
    next_sequence: u64,
    last_sequence: u64,
    terminal_sequence: Option<u64>,
    read_offset: u64,
    read_previous: u64,
    /// 最初のレコードの位置（読み戻しの巻き戻し先）。
    records_start: u64,
    poisoned: bool,
    journal_id: Option<String>,
    session_id: Option<String>,
}
impl DurableEventJournal {
    /// Open a journal only when its durable project/job/generation owner matches.
    ///
    /// A newly-created journal is bound before this method returns. An existing journal
    /// without an owner sidecar is rejected rather than silently adopted. This deliberately
    /// fails closed if a crash occurs between journal creation and owner-sidecar creation.
    pub fn open_owned(path: impl AsRef<Path>, owner: &JournalOwner) -> Result<Self, JournalError> {
        if !valid_owner_id(&owner.project_id) || !valid_owner_id(&owner.job_id) {
            return Err(JournalError::InvalidOwner);
        }
        Self::open_internal(path.as_ref(), Some(owner))
    }

    pub fn owner_path(&self) -> PathBuf {
        self.path.with_extension("owner")
    }

    /// Open or create the journal. Only an incomplete final record is truncated.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, JournalError> {
        Self::open_internal(path.as_ref(), None)
    }

    fn open_internal(path: &Path, owner: Option<&JournalOwner>) -> Result<Self, JournalError> {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            std::fs::create_dir_all(parent)?;
        }
        let mut existed = match std::fs::metadata(path) {
            Ok(_) => true,
            Err(error) if error.kind() == io::ErrorKind::NotFound => false,
            Err(error) => return Err(JournalError::Io(error)),
        };
        let mut options = OpenOptions::new();
        options.read(true).write(true);
        let mut file = if existed {
            options.open(path)?
        } else {
            match options.create_new(true).open(path) {
                Ok(file) => file,
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    existed = true;
                    OpenOptions::new().read(true).write(true).open(path)?
                }
                Err(error) => return Err(JournalError::Io(error)),
            }
        };
        FileExt::lock(&file)?;

        // Verify an existing owner's sidecar before initialize/recovery can mutate a torn tail.
        let (expected_journal_id, existing_session_id) =
            if let Some(expected_owner) = owner.filter(|_| existed) {
                let (stored_owner, stored_journal_id, stored_session_id) =
                    read_owner(&path.with_extension("owner"))?;
                if &stored_owner != expected_owner {
                    return Err(JournalError::OwnerMismatch);
                }
                if file.metadata()?.len() == 0 {
                    return Err(JournalError::OwnerRequired);
                }
                if stored_session_id.is_none() {
                    return Err(JournalError::SessionIdentityRequired);
                }
                (Some(stored_journal_id), stored_session_id)
            } else {
                (None, None)
            };

        let (journal_id, record_start) = initialize_or_read_file_header(path, &mut file)?;
        if let Some(expected_journal_id) = expected_journal_id.as_deref() {
            if Some(expected_journal_id) != journal_id.as_deref() {
                return Err(JournalError::OwnerMismatch);
            }
        }

        let (last_sequence, terminal_sequence) = scan_and_repair(&mut file, record_start)?;
        let next_sequence = last_sequence
            .checked_add(1)
            .ok_or(JournalError::InvalidHeader {
                offset: record_start,
                reason: "journal sequence exhausted",
            })?;
        file.seek(SeekFrom::Start(record_start))?;
        let journal = Self {
            path: path.to_path_buf(),
            file,
            next_sequence,
            last_sequence,
            terminal_sequence,
            read_offset: record_start,
            read_previous: 0,
            records_start: record_start,
            poisoned: false,
            journal_id,
            session_id: existing_session_id,
        };
        let mut journal = journal;
        if let Some(owner) = owner.filter(|_| !existed) {
            let journal_id = journal.journal_id().ok_or(JournalError::OwnerRequired)?;
            journal.session_id = Some(write_owner_if_absent(
                &journal.owner_path(),
                owner,
                journal_id,
            )?);
        }
        Ok(journal)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Stable 128-bit identity for new-format journals. Legacy v1 journals have no identity.
    pub fn journal_id(&self) -> Option<&str> {
        self.journal_id.as_deref()
    }

    /// Independently generated, durable identity for this owned recognition session.
    /// Legacy v1 owner sidecars intentionally return `None`.
    pub fn session_id(&self) -> Option<&str> {
        self.session_id.as_deref()
    }

    /// Highest journal sequence validated when this handle was opened, plus any
    /// records successfully appended through this handle.
    pub fn last_sequence(&self) -> u64 {
        self.last_sequence
    }

    /// Sequence of the durable terminal boundary, if this journal has been closed.
    pub fn terminal_sequence(&self) -> Option<u64> {
        self.terminal_sequence
    }

    /// Cursor file paired with this journal. The cursor is independent from the
    /// event log so a torn cursor tail can be repaired without touching events.
    pub fn applied_cursor_path(&self) -> PathBuf {
        self.path.with_extension("cursor")
    }

    /// Open the cursor bound to this journal's immutable instance identity.
    /// Legacy journals without an instance ID cannot enter identity-based replay.
    pub fn open_applied_cursor(&self) -> Result<AppliedCursor, CursorError> {
        let journal_id = self
            .journal_id
            .as_deref()
            .ok_or(CursorError::JournalIdentityRequired)?;
        AppliedCursor::open_for_journal(self.applied_cursor_path(), journal_id)
    }

    /// Read records strictly after the durable applied sequence. Skipped records
    /// are still fully validated by `next_record`; this does not make application
    /// and cursor advancement transactional. The consumer must make application
    /// idempotent across a crash between those two operations.
    pub fn next_record_after(
        &mut self,
        applied_sequence: u64,
    ) -> Result<Option<JournalRecord>, JournalError> {
        let last_sequence = self.last_sequence();
        if applied_sequence > last_sequence {
            return Err(JournalError::CursorAheadOfJournal {
                applied: applied_sequence,
                last_sequence,
            });
        }
        loop {
            let Some(record) = self.next_record()? else {
                return Ok(None);
            };
            if record.sequence > applied_sequence {
                return Ok(Some(record));
            }
        }
    }

    /// 指定した番号のレコードを読み戻す（GPT-MEM-002A: Actor の受け口が溢れて本文を手放した
    /// イベントを、書いた側のジャーナルから取り出す）。読み位置は前へ進めるだけで、
    /// 既に通り過ぎた番号なら先頭から読み直す。番号順に頼めば全体で一度読むだけ。
    /// 無ければ `Ok(None)`。追記とは同じハンドルを使い、追記は常に末尾へ移ってから書く。
    pub fn read_record_at(&mut self, sequence: u64) -> Result<Option<JournalRecord>, JournalError> {
        if sequence == 0 || sequence > self.last_sequence {
            return Ok(None);
        }
        if self.read_previous >= sequence {
            self.read_offset = self.records_start;
            self.read_previous = 0;
        }
        while let Some(record) = self.next_record()? {
            match record.sequence.cmp(&sequence) {
                std::cmp::Ordering::Less => {}
                std::cmp::Ordering::Equal => return Ok(Some(record)),
                std::cmp::Ordering::Greater => return Ok(None),
            }
        }
        Ok(None)
    }

    /// Read the next validated record without loading the complete journal into memory.
    pub fn next_record(&mut self) -> Result<Option<JournalRecord>, JournalError> {
        let Some((record, next_offset)) =
            read_record(&mut self.file, self.read_offset, self.read_previous, false)?
        else {
            return Ok(None);
        };
        self.read_previous = record.sequence;
        self.read_offset = next_offset;
        Ok(Some(record))
    }

    /// `sync_data` completes before this method acknowledges the append.
    pub fn append(&mut self, generation: u64, event: &AsrEvent) -> Result<u64, JournalError> {
        let offset = self.file.seek(SeekFrom::End(0))?;
        if self.poisoned {
            return Err(JournalError::InvalidHeader {
                offset,
                reason: "journal requires reopen after a failed append",
            });
        }
        if event.kind == EventKind::Partial {
            return Err(JournalError::InvalidHeader {
                offset,
                reason: "Partial events are coalesced in memory",
            });
        }
        if self.terminal_sequence.is_some() {
            return Err(JournalError::InvalidHeader {
                offset,
                reason: "journal is already terminal",
            });
        }
        if self.next_sequence == u64::MAX {
            return Err(JournalError::InvalidHeader {
                offset,
                reason: "journal sequence exhausted",
            });
        }
        let payload = serde_json::to_vec(&EventDto::from_event(event))?;
        if payload.len() > MAX_PAYLOAD_LEN || payload.len() > u32::MAX as usize {
            return Err(JournalError::PayloadTooLarge {
                length: payload.len(),
            });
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
        let crc = crc32c_parts(&header[..36], &payload);
        header[36..40].copy_from_slice(&crc.to_le_bytes());
        let write_result = (|| -> io::Result<()> {
            self.file.write_all(&header)?;
            self.file.write_all(&payload)?;
            self.file.sync_data()
        })();
        if let Err(error) = write_result {
            // The durable outcome is uncertain after an I/O error. Do not append behind
            // a possible torn record; require recovery through open() before reuse.
            self.poisoned = true;
            return Err(JournalError::Io(error));
        }
        self.next_sequence += 1;
        self.last_sequence = sequence;
        Ok(sequence)
    }

    /// Append the single terminal boundary after all recognizer callbacks have been drained.
    /// The zero-payload record is checksummed and synced before its sequence is returned.
    pub fn append_terminal(&mut self, generation: u64) -> Result<u64, JournalError> {
        let offset = self.file.seek(SeekFrom::End(0))?;
        if self.poisoned {
            return Err(JournalError::InvalidHeader {
                offset,
                reason: "journal requires reopen after a failed append",
            });
        }
        if self.terminal_sequence.is_some() {
            return Err(JournalError::InvalidHeader {
                offset,
                reason: "journal already has a terminal record",
            });
        }
        if self.next_sequence == u64::MAX {
            return Err(JournalError::InvalidHeader {
                offset,
                reason: "journal sequence exhausted",
            });
        }
        let sequence = self.next_sequence;
        let mut header = [0_u8; HEADER_LEN];
        header[0..4].copy_from_slice(MAGIC);
        header[4..6].copy_from_slice(&VERSION.to_le_bytes());
        header[6..8].copy_from_slice(&1_u16.to_le_bytes());
        header[8..16].copy_from_slice(&sequence.to_le_bytes());
        header[16..24].copy_from_slice(&generation.to_le_bytes());
        header[24..32].copy_from_slice(&0_u64.to_le_bytes());
        header[32..36].copy_from_slice(&0_u32.to_le_bytes());
        let crc = crc32c_parts(&header[..36], &[]);
        header[36..40].copy_from_slice(&crc.to_le_bytes());
        if let Err(error) = (|| -> io::Result<()> {
            self.file.write_all(&header)?;
            self.file.sync_data()
        })() {
            self.poisoned = true;
            return Err(JournalError::Io(error));
        }
        self.next_sequence += 1;
        self.last_sequence = sequence;
        self.terminal_sequence = Some(sequence);
        Ok(sequence)
    }
}

/// Validate an existing file preamble or initialize a new journal. A non-empty
/// unrecognized/partial prefix is never treated as an empty journal.
fn initialize_or_read_file_header(
    path: &Path,
    file: &mut File,
) -> Result<(Option<String>, u64), JournalError> {
    let length = file.metadata()?.len();
    if length == 0 {
        let id = rand::random::<[u8; 16]>();
        let mut header = [0_u8; FILE_HEADER_LEN];
        header[0..4].copy_from_slice(FILE_MAGIC);
        header[4..6].copy_from_slice(&FILE_VERSION.to_le_bytes());
        header[6..8].copy_from_slice(&0_u16.to_le_bytes());
        header[8..24].copy_from_slice(&id);
        header[24..28].copy_from_slice(&0_u32.to_le_bytes());
        let checksum = crc32c_parts(&header[..28], &[]);
        header[28..32].copy_from_slice(&checksum.to_le_bytes());
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&header)?;
        file.sync_all()?;
        sync_parent_directory(path)?;
        return Ok((Some(hex_id(&id)), FILE_HEADER_LEN as u64));
    }

    if length < 4 {
        return Err(JournalError::InvalidHeader {
            offset: 0,
            reason: "truncated file prefix",
        });
    }
    file.seek(SeekFrom::Start(0))?;
    let mut magic = [0_u8; 4];
    file.read_exact(&mut magic)?;
    if &magic == MAGIC {
        return Ok((None, 0));
    }
    if &magic != FILE_MAGIC {
        return Err(JournalError::InvalidHeader {
            offset: 0,
            reason: "unknown journal file magic",
        });
    }
    if length < FILE_HEADER_LEN as u64 {
        return Err(JournalError::InvalidHeader {
            offset: 0,
            reason: "truncated journal file header",
        });
    }
    file.seek(SeekFrom::Start(0))?;
    let mut header = [0_u8; FILE_HEADER_LEN];
    file.read_exact(&mut header)?;
    let version = u16::from_le_bytes(header[4..6].try_into().expect("fixed file header"));
    let flags = u16::from_le_bytes(header[6..8].try_into().expect("fixed file header"));
    if version != FILE_VERSION || flags != 0 || header[24..28] != [0; 4] {
        return Err(JournalError::InvalidHeader {
            offset: 0,
            reason: "unsupported file header version, flags, or reserved bytes",
        });
    }
    let expected = u32::from_le_bytes(header[28..32].try_into().expect("fixed file header"));
    if crc32c_parts(&header[..28], &[]) != expected {
        return Err(JournalError::ChecksumMismatch { offset: 0 });
    }
    let mut id = [0_u8; 16];
    id.copy_from_slice(&header[8..24]);
    Ok((Some(hex_id(&id)), FILE_HEADER_LEN as u64))
}

fn hex_id(bytes: &[u8; 16]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(32);
    for byte in bytes {
        output.push(char::from(HEX[usize::from(byte >> 4)]));
        output.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    output
}

#[cfg(unix)]
fn sync_parent_directory(path: &Path) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    File::open(parent)?.sync_all()?;
    Ok(())
}

#[cfg(windows)]
#[allow(clippy::unnecessary_wraps)] // Keep the cross-platform fallible sync interface; Unix can fail here.
fn sync_parent_directory(_path: &Path) -> io::Result<()> {
    // Windows directory-entry durability is not claimed by this implementation.
    // The file itself is fully synchronized before open() returns.
    Ok(())
}

const OWNER_MAGIC: &[u8; 4] = b"ASRO";
const OWNER_LEGACY_VERSION: u16 = 1;
const OWNER_VERSION: u16 = 2;
const OWNER_LEGACY_RECORD_LEN: usize = 84;
const OWNER_RECORD_LEN: usize = 116;

fn encode_owner(
    owner: &JournalOwner,
    journal_id: &str,
    session_id: &str,
) -> Result<[u8; OWNER_RECORD_LEN], JournalError> {
    if !valid_owner_id(&owner.project_id) || !valid_owner_id(&owner.job_id) {
        return Err(JournalError::InvalidOwner);
    }
    if !valid_journal_id(journal_id) || !valid_journal_id(session_id) || journal_id == session_id {
        return Err(JournalError::OwnerRequired);
    }
    let mut bytes = [0_u8; OWNER_RECORD_LEN];
    bytes[0..4].copy_from_slice(OWNER_MAGIC);
    bytes[4..6].copy_from_slice(&OWNER_VERSION.to_le_bytes());
    bytes[6..8].copy_from_slice(&0_u16.to_le_bytes());
    bytes[8..24].copy_from_slice(owner.project_id.as_bytes());
    bytes[24..40].copy_from_slice(owner.job_id.as_bytes());
    bytes[40..48].copy_from_slice(&owner.generation.to_le_bytes());
    bytes[48..80].copy_from_slice(journal_id.as_bytes());
    bytes[80..112].copy_from_slice(session_id.as_bytes());
    let checksum = crc32c_parts(&bytes[..112], &[]);
    bytes[112..116].copy_from_slice(&checksum.to_le_bytes());
    Ok(bytes)
}

fn read_owner(path: &Path) -> Result<(JournalOwner, String, Option<String>), JournalError> {
    let mut file = File::open(path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            JournalError::OwnerRequired
        } else {
            JournalError::Io(error)
        }
    })?;
    let length = file.metadata()?.len();
    if length != OWNER_LEGACY_RECORD_LEN as u64 && length != OWNER_RECORD_LEN as u64 {
        return Err(JournalError::OwnerRequired);
    }
    let mut bytes = vec![0_u8; length as usize];
    file.read_exact(&mut bytes)?;
    if &bytes[..4] != OWNER_MAGIC || bytes[6..8] != [0, 0] {
        return Err(JournalError::OwnerRequired);
    }

    let version = u16::from_le_bytes(bytes[4..6].try_into().expect("fixed owner version"));
    let (checksum_start, session_id) = match version {
        OWNER_LEGACY_VERSION if bytes.len() == OWNER_LEGACY_RECORD_LEN => (80, None),
        OWNER_VERSION if bytes.len() == OWNER_RECORD_LEN => {
            let session = std::str::from_utf8(&bytes[80..112])
                .map_err(|_| JournalError::OwnerRequired)?
                .to_owned();
            if !valid_journal_id(&session) {
                return Err(JournalError::OwnerRequired);
            }
            (112, Some(session))
        }
        _ => return Err(JournalError::OwnerRequired),
    };
    let expected_crc = u32::from_le_bytes(
        bytes[checksum_start..checksum_start + 4]
            .try_into()
            .expect("fixed owner checksum"),
    );
    if crc32c_parts(&bytes[..checksum_start], &[]) != expected_crc {
        return Err(JournalError::OwnerRequired);
    }

    let project_id = std::str::from_utf8(&bytes[8..24])
        .map_err(|_| JournalError::OwnerRequired)?
        .to_owned();
    let job_id = std::str::from_utf8(&bytes[24..40])
        .map_err(|_| JournalError::OwnerRequired)?
        .to_owned();
    let generation = u64::from_le_bytes(bytes[40..48].try_into().expect("fixed owner generation"));
    let journal_id = std::str::from_utf8(&bytes[48..80])
        .map_err(|_| JournalError::OwnerRequired)?
        .to_owned();
    if !valid_journal_id(&journal_id) || session_id.as_deref() == Some(journal_id.as_str()) {
        return Err(JournalError::OwnerRequired);
    }

    Ok((
        JournalOwner::new(project_id, job_id, generation)?,
        journal_id,
        session_id,
    ))
}

/// Discover journal files with a valid durable owner sidecar.
///
/// This is an inventory operation only: it never opens the journal for writing,
/// repairs torn tails, advances cursors, or applies events. Missing or corrupt owner
/// metadata fails the scan closed. A returned candidate is not yet trusted for replay:
/// callers must reopen it with `open_owned`, which verifies the journal's embedded
/// immutable instance ID against the sidecar before any recovery mutation.
/// Discover only journals durably owned by the requested project.
///
/// The scan remains metadata-only and does not open or repair journal files. Candidates
/// owned by other projects are intentionally excluded so callers cannot accidentally
/// replay them into the currently open document. The returned owner/job/generation and
/// journal identity must still be revalidated with `open_owned` before replay.
pub fn discover_owned_journals_for_project(
    directory: impl AsRef<Path>,
    project_id: &str,
) -> Result<Vec<OwnedJournalCandidate>, JournalError> {
    if !valid_owner_id(project_id) {
        return Err(JournalError::InvalidOwner);
    }
    // 名前から別のプロジェクトのものと分かるファイルは読まない。1 つ壊れていても、
    // ほかのプロジェクトの検査・復旧を止めない。
    let others = |path: &Path| {
        path.file_stem()
            .and_then(|name| name.to_str())
            .and_then(|name| name.split_once('-'))
            .is_some_and(|(id, _)| valid_owner_id(id) && id != project_id)
    };
    Ok(discover_journals(directory.as_ref(), others)?
        .into_iter()
        .filter(|candidate| candidate.owner.project_id == project_id)
        .collect())
}

/// Inspect every owned journal belonging to one project against its snapshot cursors.
///
/// This is a read-only catalog operation: it validates each journal and reports unapplied
/// sequence ranges, but never repairs, replays, acknowledges, or deletes records. Cursor
/// values must come from the opened project's durable snapshot, not the companion cursor files.
pub fn inspect_owned_journals_for_project<S: std::hash::BuildHasher>(
    directory: impl AsRef<Path>,
    project_id: &str,
    snapshot_applied_cursors: &std::collections::HashMap<String, u64, S>,
) -> Result<Vec<JournalRecoveryInspection>, JournalError> {
    if !valid_owner_id(project_id) {
        return Err(JournalError::InvalidOwner);
    }

    discover_owned_journals_for_project(directory, project_id)?
        .into_iter()
        .map(|candidate| {
            let applied_sequence = snapshot_applied_cursors
                .get(&candidate.journal_id)
                .copied()
                .unwrap_or(0);
            inspect_owned_journal(candidate.path, &candidate.owner, applied_sequence)
        })
        .collect()
}

pub fn discover_owned_journals(
    directory: impl AsRef<Path>,
) -> Result<Vec<OwnedJournalCandidate>, JournalError> {
    discover_journals(directory.as_ref(), |_| false)
}

fn discover_journals(
    directory: &Path,
    skip: impl Fn(&Path) -> bool,
) -> Result<Vec<OwnedJournalCandidate>, JournalError> {
    let entries = match std::fs::read_dir(directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(JournalError::Io(error)),
    };

    let mut candidates = Vec::new();
    for entry in entries {
        let entry = entry.map_err(JournalError::Io)?;
        let file_type = entry.file_type().map_err(JournalError::Io)?;
        if !file_type.is_file()
            || entry
                .path()
                .extension()
                .is_none_or(|extension| extension != "journal")
            || skip(&entry.path())
        {
            continue;
        }

        let path = entry.path();
        let (owner, journal_id, session_id) = read_owner(&path.with_extension("owner"))?;
        candidates.push(OwnedJournalCandidate {
            path,
            owner,
            journal_id,
            session_id,
        });
    }
    candidates.sort_by(|left, right| left.path.cmp(&right.path));
    Ok(candidates)
}

fn write_owner_if_absent(
    path: &Path,
    owner: &JournalOwner,
    journal_id: &str,
) -> Result<String, JournalError> {
    let session_id = loop {
        let candidate = hex_id(&rand::random::<[u8; 16]>());
        if candidate != journal_id {
            break candidate;
        }
    };
    let bytes = encode_owner(owner, journal_id, &session_id)?;
    let mut file = match OpenOptions::new().write(true).create_new(true).open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let (stored_owner, stored_journal_id, stored_session_id) = read_owner(path)?;
            if stored_owner == *owner && stored_journal_id == journal_id {
                return stored_session_id.ok_or(JournalError::SessionIdentityRequired);
            }
            return Err(JournalError::OwnerMismatch);
        }
        Err(error) => return Err(JournalError::Io(error)),
    };
    file.write_all(&bytes)?;
    file.sync_all()?;
    sync_parent_directory(path)?;
    Ok(session_id)
}

fn scan_and_repair(file: &mut File, record_start: u64) -> Result<(u64, Option<u64>), JournalError> {
    let mut offset = record_start;
    let mut previous = 0_u64;
    let mut terminal_sequence = None;
    loop {
        if terminal_sequence.is_some() && file.metadata()?.len() > offset {
            return Err(JournalError::InvalidHeader {
                offset,
                reason: "bytes appear after terminal boundary",
            });
        }
        let Some((record, next_offset)) = read_record(file, offset, previous, true)? else {
            break;
        };
        previous = record.sequence;
        if record.terminal {
            terminal_sequence = Some(record.sequence);
        }
        offset = next_offset;
    }
    file.seek(SeekFrom::End(0))?;
    Ok((previous, terminal_sequence))
}

fn read_record(
    file: &mut File,
    offset: u64,
    previous: u64,
    truncate_torn_tail: bool,
) -> Result<Option<(JournalRecord, u64)>, JournalError> {
    file.seek(SeekFrom::Start(offset))?;
    let mut header = [0_u8; HEADER_LEN];
    let mut read = 0;
    while read < HEADER_LEN {
        let count = file.read(&mut header[read..])?;
        if count == 0 {
            if read == 0 {
                return Ok(None);
            }
            if truncate_torn_tail {
                file.set_len(offset)?;
                file.sync_data()?;
                return Ok(None);
            }
            return Err(JournalError::InvalidHeader {
                offset,
                reason: "truncated header after open",
            });
        }
        read += count;
    }
    if &header[..4] != MAGIC {
        return Err(JournalError::InvalidHeader {
            offset,
            reason: "bad magic",
        });
    }
    let version = u16::from_le_bytes(header[4..6].try_into().expect("fixed header"));
    let flags = u16::from_le_bytes(header[6..8].try_into().expect("fixed header"));
    if version != 1 && version != VERSION {
        return Err(JournalError::InvalidHeader {
            offset,
            reason: "unsupported version",
        });
    }
    if flags > 1 || (version == 1 && flags != 0) {
        return Err(JournalError::InvalidHeader {
            offset,
            reason: "unsupported flags",
        });
    }
    let sequence = u64::from_le_bytes(header[8..16].try_into().expect("fixed header"));
    let generation = u64::from_le_bytes(header[16..24].try_into().expect("fixed header"));
    let stream = u64::from_le_bytes(header[24..32].try_into().expect("fixed header"));
    let length = u32::from_le_bytes(header[32..36].try_into().expect("fixed header")) as usize;
    let expected_crc = u32::from_le_bytes(header[36..40].try_into().expect("fixed header"));
    if length > MAX_PAYLOAD_LEN {
        return Err(JournalError::PayloadTooLarge { length });
    }
    let expected_sequence = previous.checked_add(1).ok_or(JournalError::InvalidHeader {
        offset,
        reason: "journal sequence exhausted",
    })?;
    if sequence != expected_sequence {
        return Err(JournalError::NonMonotonicSequence { offset });
    }
    if flags == 1 && (length != 0 || stream != 0) {
        return Err(JournalError::InvalidHeader {
            offset,
            reason: "terminal record must have an empty payload and zero stream",
        });
    }
    let mut payload = vec![0_u8; length];
    let mut payload_read = 0;
    while payload_read < length {
        let count = file.read(&mut payload[payload_read..])?;
        if count == 0 {
            if truncate_torn_tail {
                file.set_len(offset)?;
                file.sync_data()?;
                return Ok(None);
            }
            return Err(JournalError::InvalidHeader {
                offset,
                reason: "truncated payload after open",
            });
        }
        payload_read += count;
    }
    if crc32c_parts(&header[..36], &payload) != expected_crc {
        return Err(JournalError::ChecksumMismatch { offset });
    }
    let (event, terminal) = decode_record_payload(flags, &payload, stream, offset)?;
    let next_offset = offset + HEADER_LEN as u64 + length as u64;
    Ok(Some((
        JournalRecord {
            sequence,
            generation,
            stream,
            event,
            terminal,
        },
        next_offset,
    )))
}

fn decode_record_payload(
    flags: u16,
    payload: &[u8],
    stream: u64,
    offset: u64,
) -> Result<(Option<AsrEvent>, bool), JournalError> {
    let terminal = flags == 1;
    if terminal {
        return Ok((None, true));
    }
    let dto: EventDto = serde_json::from_slice(payload)?;
    let event = dto.into_event(stream, offset)?;
    if event.kind == EventKind::Partial {
        return Err(JournalError::InvalidHeader {
            offset,
            reason: "journal contains Partial",
        });
    }
    Ok((Some(event), false))
}

/// Inspect an owned journal against the authoritative cursor in a `ProjectSnapshot`.
///
/// This function is deliberately read-only: it validates the immutable owner binding,
/// journal header, contiguous record sequence, checksums, and record generations without
/// repairing a torn tail or advancing either cursor. A torn or corrupt journal fails closed.
pub fn inspect_owned_journal(
    path: impl AsRef<Path>,
    expected_owner: &JournalOwner,
    snapshot_applied_sequence: u64,
) -> Result<JournalRecoveryInspection, JournalError> {
    let path = path.as_ref();
    let mut file = OpenOptions::new().read(true).open(path)?;
    FileExt::lock_shared(&file)?;
    inspect_owned_journal_file(path, &mut file, expected_owner, snapshot_applied_sequence)
}

/// Validate the already-open, already-locked journal handle.
///
/// Keeping validation on the same handle used by the reader prevents a path replacement
/// between validation and streaming from binding the lock to different file contents.
fn inspect_owned_journal_file(
    path: &Path,
    file: &mut File,
    expected_owner: &JournalOwner,
    snapshot_applied_sequence: u64,
) -> Result<JournalRecoveryInspection, JournalError> {
    if !valid_owner_id(&expected_owner.project_id) || !valid_owner_id(&expected_owner.job_id) {
        return Err(JournalError::InvalidOwner);
    }

    let (stored_owner, stored_journal_id, session_id) = read_owner(&path.with_extension("owner"))?;
    if &stored_owner != expected_owner {
        return Err(JournalError::OwnerMismatch);
    }

    if file.metadata()?.len() < FILE_HEADER_LEN as u64 {
        return Err(JournalError::InvalidHeader {
            offset: 0,
            reason: "truncated journal file header",
        });
    }
    file.seek(SeekFrom::Start(0))?;
    let mut header = [0_u8; FILE_HEADER_LEN];
    file.read_exact(&mut header)?;
    let version = u16::from_le_bytes(header[4..6].try_into().expect("fixed file header"));
    let flags = u16::from_le_bytes(header[6..8].try_into().expect("fixed file header"));
    if &header[..4] != FILE_MAGIC
        || version != FILE_VERSION
        || flags != 0
        || header[24..28] != [0; 4]
    {
        return Err(JournalError::InvalidHeader {
            offset: 0,
            reason: "unsupported or invalid journal file header",
        });
    }
    let expected_crc = u32::from_le_bytes(header[28..32].try_into().expect("fixed file checksum"));
    if crc32c_parts(&header[..28], &[]) != expected_crc {
        return Err(JournalError::ChecksumMismatch { offset: 0 });
    }
    let mut raw_id = [0_u8; 16];
    raw_id.copy_from_slice(&header[8..24]);
    let journal_id = hex_id(&raw_id);
    if journal_id != stored_journal_id {
        return Err(JournalError::OwnerMismatch);
    }

    let mut offset = FILE_HEADER_LEN as u64;
    let mut last_sequence = 0_u64;
    let mut terminal_sequence = None;
    while let Some((record, next_offset)) = read_record(file, offset, last_sequence, false)? {
        if terminal_sequence.is_some() {
            return Err(JournalError::InvalidHeader {
                offset,
                reason: "record appears after terminal boundary",
            });
        }
        if record.generation != expected_owner.generation {
            return Err(JournalError::InvalidHeader {
                offset,
                reason: "record generation does not match durable journal owner",
            });
        }
        last_sequence = record.sequence;
        if record.terminal {
            terminal_sequence = Some(record.sequence);
        }
        offset = next_offset;
    }
    let last_event_sequence = terminal_sequence.map_or(last_sequence, |sequence| sequence - 1);
    if snapshot_applied_sequence > last_event_sequence {
        return Err(JournalError::CursorAheadOfJournal {
            applied: snapshot_applied_sequence,
            last_sequence: last_event_sequence,
        });
    }

    Ok(JournalRecoveryInspection {
        owner: stored_owner,
        journal_id,
        session_id,
        last_sequence,
        terminal_sequence,
        snapshot_applied_sequence,
        unapplied_sequence_range: (snapshot_applied_sequence < last_event_sequence)
            .then_some((snapshot_applied_sequence + 1, last_event_sequence)),
    })
}

/// Open a validated owned journal for bounded, read-only record streaming.
///
/// Validation is completed before the reader is returned. The reader holds a shared lock
/// until dropped, preventing cooperating journal writers from changing the validated bytes.
pub fn open_owned_journal_reader(
    path: impl AsRef<Path>,
    expected_owner: &JournalOwner,
    snapshot_applied_sequence: u64,
) -> Result<OwnedJournalReader, JournalError> {
    let path = path.as_ref();
    let mut file = OpenOptions::new().read(true).open(path)?;
    FileExt::lock_shared(&file)?;
    let inspection =
        inspect_owned_journal_file(path, &mut file, expected_owner, snapshot_applied_sequence)?;
    Ok(OwnedJournalReader {
        file,
        owner: inspection.owner,
        journal_id: inspection.journal_id,
        session_id: inspection.session_id,
        next_offset: FILE_HEADER_LEN as u64,
        previous_sequence: 0,
        last_sequence: inspection.last_sequence,
        terminal_sequence: inspection.terminal_sequence,
        snapshot_applied_sequence,
    })
}

fn crc32c_parts(header: &[u8], payload: &[u8]) -> u32 {
    let mut crc = !0_u32;
    for byte in header.iter().chain(payload) {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0x82f6_3b78 & 0_u32.wrapping_sub(crc & 1));
        }
    }
    !crc
}

#[cfg(test)]
mod owner_tests {
    use super::*;

    fn owner_path(name: &str) -> PathBuf {
        // Keep discovery tests isolated: they scan every journal in the directory,
        // so sharing the process temp root lets parallel tests observe each other's
        // intentionally unowned journals and fail nondeterministically.
        let directory =
            std::env::temp_dir().join(format!("asr-journal-owner-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        directory.join("journal.journal")
    }

    fn remove_pair(path: &Path) {
        let _ = std::fs::remove_file(path);
        let _ = std::fs::remove_file(path.with_extension("owner"));
        if let Some(directory) = path.parent() {
            let _ = std::fs::remove_dir_all(directory);
        }
    }

    fn owner(generation: u64) -> JournalOwner {
        JournalOwner::new("project000000001", "job0000000000001", generation).unwrap()
    }

    #[test]
    fn owned_journal_binds_and_reopens_only_for_the_same_owner() {
        let path = owner_path("match");
        remove_pair(&path);
        drop(DurableEventJournal::open_owned(&path, &owner(7)).unwrap());
        drop(DurableEventJournal::open_owned(&path, &owner(7)).unwrap());
        assert!(matches!(
            DurableEventJournal::open_owned(&path, &owner(8)),
            Err(JournalError::OwnerMismatch)
        ));
        remove_pair(&path);
    }

    #[test]
    fn inspection_excludes_terminal_marker_from_unapplied_event_range() {
        let path = owner_path("terminal-inspection");
        remove_pair(&path);
        let mut journal = DurableEventJournal::open_owned(&path, &owner(7)).unwrap();
        journal
            .append(7, &AsrEvent::new(EventKind::Final, "final"))
            .unwrap();
        assert_eq!(journal.append_terminal(7).unwrap(), 2);
        drop(journal);

        let inspection = inspect_owned_journal(&path, &owner(7), 1).unwrap();
        assert_eq!(inspection.last_sequence, 2);
        assert_eq!(inspection.terminal_sequence, Some(2));
        assert_eq!(inspection.unapplied_sequence_range, None);
        assert!(matches!(
            inspect_owned_journal(&path, &owner(7), 2),
            Err(JournalError::CursorAheadOfJournal {
                applied: 2,
                last_sequence: 1
            })
        ));
        remove_pair(&path);
    }

    #[test]
    fn existing_unbound_journal_is_never_silently_adopted() {
        let path = owner_path("unbound");
        remove_pair(&path);
        drop(DurableEventJournal::open(&path).unwrap());
        assert!(matches!(
            DurableEventJournal::open_owned(&path, &owner(1)),
            Err(JournalError::OwnerRequired)
        ));
        assert!(!path.with_extension("owner").exists());
        remove_pair(&path);
    }

    #[test]
    fn owner_record_corruption_fails_closed() {
        let path = owner_path("corrupt");
        remove_pair(&path);
        drop(DurableEventJournal::open_owned(&path, &owner(1)).unwrap());
        let owner_file = path.with_extension("owner");
        let mut bytes = std::fs::read(&owner_file).unwrap();
        bytes[24] ^= 1;
        std::fs::write(&owner_file, &bytes).unwrap();
        assert!(matches!(
            DurableEventJournal::open_owned(&path, &owner(1)),
            Err(JournalError::OwnerRequired)
        ));
        remove_pair(&path);
    }

    #[test]
    fn owner_mismatch_does_not_repair_or_truncate_journal_bytes() {
        let path = owner_path("mismatch-no-mutation");
        remove_pair(&path);
        {
            let mut journal = DurableEventJournal::open_owned(&path, &owner(1)).unwrap();
            journal
                .append(1, &AsrEvent::new(EventKind::Final, "preserve"))
                .unwrap();
        }
        let mut file = OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(b"torn-tail").unwrap();
        file.sync_all().unwrap();
        drop(file);
        let before = std::fs::read(&path).unwrap();

        assert!(matches!(
            DurableEventJournal::open_owned(&path, &owner(2)),
            Err(JournalError::OwnerMismatch)
        ));
        assert_eq!(std::fs::read(&path).unwrap(), before);

        let reopened = DurableEventJournal::open_owned(&path, &owner(1)).unwrap();
        assert_eq!(
            std::fs::metadata(&path).unwrap().len(),
            before.len() as u64 - 9
        );
        drop(reopened);
        remove_pair(&path);
    }

    #[test]
    fn copied_owner_sidecar_cannot_bind_a_different_journal_instance() {
        let first = owner_path("instance-first");
        let second = owner_path("instance-second");
        remove_pair(&first);
        remove_pair(&second);
        drop(DurableEventJournal::open_owned(&first, &owner(1)).unwrap());
        drop(DurableEventJournal::open_owned(&second, &owner(1)).unwrap());
        std::fs::copy(
            first.with_extension("owner"),
            second.with_extension("owner"),
        )
        .unwrap();

        let before = std::fs::read(&second).unwrap();
        assert!(matches!(
            DurableEventJournal::open_owned(&second, &owner(1)),
            Err(JournalError::OwnerMismatch)
        ));
        assert_eq!(std::fs::read(&second).unwrap(), before);
        remove_pair(&first);
        remove_pair(&second);
    }

    #[test]
    fn discovery_lists_only_owned_journals_without_mutating_them() {
        let directory =
            std::env::temp_dir().join(format!("asr-journal-discovery-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let first = directory.join("first.journal");
        let second = directory.join("second.journal");
        {
            let mut journal = DurableEventJournal::open_owned(&first, &owner(7)).unwrap();
            journal
                .append(7, &AsrEvent::new(EventKind::Final, "keep-first"))
                .unwrap();
        }
        {
            let mut journal = DurableEventJournal::open_owned(&second, &owner(8)).unwrap();
            journal
                .append(8, &AsrEvent::new(EventKind::Final, "keep-second"))
                .unwrap();
        }
        let first_before = std::fs::read(&first).unwrap();
        let second_before = std::fs::read(&second).unwrap();

        let candidates = discover_owned_journals(&directory).unwrap();
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].path, first);
        assert_eq!(candidates[0].owner, owner(7));
        assert_eq!(candidates[1].path, second);
        assert_eq!(candidates[1].owner, owner(8));
        assert!(
            candidates
                .iter()
                .all(|candidate| candidate.journal_id.len() == 32)
        );
        assert_eq!(std::fs::read(&first).unwrap(), first_before);
        assert_eq!(std::fs::read(&second).unwrap(), second_before);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn project_scoped_discovery_excludes_other_projects_without_mutation() {
        let directory =
            std::env::temp_dir().join(format!("asr-journal-project-scope-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let first = directory.join("project-a.journal");
        let second = directory.join("project-b.journal");
        let owner_a = JournalOwner::new("aaaaaaaaaaaaaaaa", "1111111111111111", 7).unwrap();
        let owner_b = JournalOwner::new("bbbbbbbbbbbbbbbb", "2222222222222222", 8).unwrap();
        drop(DurableEventJournal::open_owned(&first, &owner_a).unwrap());
        drop(DurableEventJournal::open_owned(&second, &owner_b).unwrap());
        let first_before = std::fs::read(&first).unwrap();
        let second_before = std::fs::read(&second).unwrap();

        let candidates =
            discover_owned_journals_for_project(&directory, "aaaaaaaaaaaaaaaa").unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].path, first);
        assert_eq!(candidates[0].owner, owner_a);
        assert_eq!(std::fs::read(&first).unwrap(), first_before);
        assert_eq!(std::fs::read(&second).unwrap(), second_before);
        assert!(discover_owned_journals_for_project(&directory, "invalid").is_err());
        let _ = std::fs::remove_dir_all(directory);
    }

    /// ほかのプロジェクトの壊れた記録が、このプロジェクトの検査を止めない。自分のものなら止める。
    #[test]
    fn project_scoped_discovery_is_not_blocked_by_another_projects_broken_journal() {
        let directory = std::env::temp_dir().join(format!(
            "desktop-asr-journal-isolation-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        std::fs::write(directory.join("aaaaaaaaaaaaaaaa-job-1.journal"), b"").unwrap();
        let others = discover_owned_journals_for_project(&directory, "bbbbbbbbbbbbbbbb").unwrap();
        assert_eq!(others.len(), 0);
        assert!(discover_owned_journals_for_project(&directory, "aaaaaaaaaaaaaaaa").is_err());
        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn discovery_fails_closed_when_a_journal_has_no_owner_sidecar() {
        let directory = std::env::temp_dir().join(format!(
            "asr-journal-discovery-unowned-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("unowned.journal");
        drop(DurableEventJournal::open(&path).unwrap());

        assert!(matches!(
            discover_owned_journals(&directory),
            Err(JournalError::OwnerRequired)
        ));
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn session_identity_is_distinct_and_stable_across_reopen() {
        let path = owner_path("session-identity");
        remove_pair(&path);
        let (journal_id, session_id) = {
            let journal = DurableEventJournal::open_owned(&path, &owner(4)).unwrap();
            (
                journal.journal_id().unwrap().to_owned(),
                journal.session_id().unwrap().to_owned(),
            )
        };
        assert_ne!(journal_id, session_id);
        assert_eq!(session_id.len(), 32);
        assert!(
            session_id
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        );
        let reopened = DurableEventJournal::open_owned(&path, &owner(4)).unwrap();
        assert_eq!(reopened.session_id(), Some(session_id.as_str()));
        drop(reopened);
        let candidates = discover_owned_journals(path.parent().unwrap()).unwrap();
        let candidate = candidates.iter().find(|item| item.path == path).unwrap();
        assert_eq!(candidate.session_id.as_deref(), Some(session_id.as_str()));
        remove_pair(&path);
    }

    #[test]
    fn legacy_v1_owner_is_discoverable_but_cannot_be_used_for_recovery_binding() {
        let directory = std::env::temp_dir().join(format!(
            "asr-journal-owner-legacy-v1-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("legacy.journal");
        let journal_id = {
            let journal = DurableEventJournal::open(&path).unwrap();
            journal.journal_id().unwrap().to_owned()
        };
        let legacy_owner = owner(5);
        let mut bytes = [0_u8; OWNER_LEGACY_RECORD_LEN];
        bytes[0..4].copy_from_slice(OWNER_MAGIC);
        bytes[4..6].copy_from_slice(&OWNER_LEGACY_VERSION.to_le_bytes());
        bytes[8..24].copy_from_slice(legacy_owner.project_id.as_bytes());
        bytes[24..40].copy_from_slice(legacy_owner.job_id.as_bytes());
        bytes[40..48].copy_from_slice(&legacy_owner.generation.to_le_bytes());
        bytes[48..80].copy_from_slice(journal_id.as_bytes());
        let checksum = crc32c_parts(&bytes[..80], &[]);
        bytes[80..84].copy_from_slice(&checksum.to_le_bytes());
        let owner_path = path.with_extension("owner");
        std::fs::write(&owner_path, bytes).unwrap();
        let before = std::fs::read(&owner_path).unwrap();

        assert!(matches!(
            DurableEventJournal::open_owned(&path, &legacy_owner),
            Err(JournalError::SessionIdentityRequired)
        ));
        assert_eq!(std::fs::read(&owner_path).unwrap(), before);
        let candidates = discover_owned_journals(path.parent().unwrap()).unwrap();
        let candidate = candidates.iter().find(|item| item.path == path).unwrap();
        assert_eq!(candidate.session_id, None);
        assert_eq!(std::fs::read(&owner_path).unwrap(), before);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn invalid_owner_ids_are_rejected_before_journal_creation() {
        let path = owner_path("invalid");
        remove_pair(&path);
        assert!(matches!(
            JournalOwner::new("../unsafe", "job0000000000001", 1),
            Err(JournalError::InvalidOwner)
        ));
        assert!(!path.exists());
        remove_pair(&path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    fn path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("asr-journal-{}-{name}.bin", std::process::id()))
    }
    /// GPT-MEM-002A: 追記中の同じハンドルから番号で読み戻せる（前へ・巻き戻し・範囲外）。
    #[test]
    fn read_record_at_reads_back_while_appending() {
        let p = path("read-at");
        let _ = std::fs::remove_file(&p);
        let mut j = DurableEventJournal::open(&p).unwrap();
        for n in 1..=3 {
            assert_eq!(
                j.append(5, &AsrEvent::new(EventKind::Final, format!("f{n}")))
                    .unwrap(),
                n
            );
        }
        let text = |r: Option<JournalRecord>| r.and_then(|r| r.event).map(|e| e.text);
        assert_eq!(text(j.read_record_at(2).unwrap()).as_deref(), Some("f2"));
        assert_eq!(text(j.read_record_at(3).unwrap()).as_deref(), Some("f3"));
        assert_eq!(text(j.read_record_at(1).unwrap()).as_deref(), Some("f1"));
        // 読んだ後でも追記は末尾へ。
        assert_eq!(
            j.append(5, &AsrEvent::new(EventKind::Final, "f4")).unwrap(),
            4
        );
        assert_eq!(text(j.read_record_at(4).unwrap()).as_deref(), Some("f4"));
        assert!(j.read_record_at(5).unwrap().is_none());
        assert!(j.read_record_at(0).unwrap().is_none());
        drop(j);
        let j = DurableEventJournal::open(&p).unwrap();
        assert_eq!(j.last_sequence(), 4);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn append_reopen_roundtrip_preserves_event_fields_and_identity() {
        let p = path("roundtrip");
        let _ = std::fs::remove_file(&p);
        let mut j = DurableEventJournal::open(&p).unwrap();
        let mut e = AsrEvent::new(EventKind::Final, "確定本文");
        e.t1 = f64::NAN;
        e.speech_t0 = f64::INFINITY;
        e.char_times = vec![0.1, -0.0];
        e.seq = 44;
        e.stream = 8;
        e.raw_text = Some("raw".into());
        e.speaker = Some("spk".into());
        e.overlapped = true;
        e.backchannel = true;
        e.correction_applied = true;
        e.t0 = 1.25;
        assert_eq!(j.append(12, &e).unwrap(), 1);
        drop(j);
        let mut j = DurableEventJournal::open(&p).unwrap();
        let record = j.next_record().unwrap().unwrap();
        assert_eq!(record.sequence, 1);
        assert_eq!(record.generation, 12);
        assert_eq!(record.stream, 8);
        let event = record.event.as_ref().expect("event record has payload");
        assert!(!record.terminal);
        assert_eq!(event.seq, 44);
        assert_eq!(event.text, "確定本文");
        assert!(event.t1.is_nan());
        assert_eq!(event.speech_t0, f64::INFINITY);
        assert!(event.overlapped);
        assert!(event.backchannel);
        assert!(event.correction_applied);
        assert_eq!(event.char_times[1].to_bits(), (-0.0_f64).to_bits());
        assert!(j.next_record().unwrap().is_none());
        let _ = std::fs::remove_file(p);
    }
    #[test]
    fn legacy_v1_event_records_remain_readable_after_terminal_format_upgrade() {
        let p = path("v1-record-compat");
        let _ = std::fs::remove_file(&p);
        {
            let mut journal = DurableEventJournal::open(&p).unwrap();
            journal
                .append(7, &AsrEvent::new(EventKind::Final, "legacy v1"))
                .unwrap();
        }

        let mut bytes = std::fs::read(&p).unwrap();
        let record_start = FILE_HEADER_LEN;
        bytes[record_start + 4..record_start + 6].copy_from_slice(&1_u16.to_le_bytes());
        let payload_len = u32::from_le_bytes(
            bytes[record_start + 32..record_start + 36]
                .try_into()
                .unwrap(),
        ) as usize;
        let payload_start = record_start + HEADER_LEN;
        let checksum = crc32c_parts(
            &bytes[record_start..record_start + 36],
            &bytes[payload_start..payload_start + payload_len],
        );
        bytes[record_start + 36..record_start + HEADER_LEN]
            .copy_from_slice(&checksum.to_le_bytes());
        std::fs::write(&p, bytes).unwrap();

        {
            let mut journal = DurableEventJournal::open(&p).unwrap();
            assert_eq!(
                journal
                    .append(7, &AsrEvent::new(EventKind::Final, "new v2"))
                    .unwrap(),
                2
            );
        }
        let mut reopened = DurableEventJournal::open(&p).unwrap();
        assert_eq!(
            reopened.next_record().unwrap().unwrap().event.unwrap().text,
            "legacy v1"
        );
        assert_eq!(
            reopened.next_record().unwrap().unwrap().event.unwrap().text,
            "new v2"
        );
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn terminal_record_is_durable_unique_and_prevents_later_appends() {
        let p = path("terminal");
        let _ = std::fs::remove_file(&p);
        let mut journal = DurableEventJournal::open(&p).unwrap();
        let event = AsrEvent::new(EventKind::Final, "final");
        assert_eq!(journal.append(7, &event).unwrap(), 1);
        assert_eq!(journal.append_terminal(7).unwrap(), 2);
        assert_eq!(journal.terminal_sequence(), Some(2));
        assert!(journal.append(7, &event).is_err());
        assert!(journal.append_terminal(7).is_err());
        drop(journal);

        let mut reopened = DurableEventJournal::open(&p).unwrap();
        assert_eq!(reopened.last_sequence(), 2);
        assert_eq!(reopened.terminal_sequence(), Some(2));
        let first = reopened.next_record().unwrap().unwrap();
        assert!(!first.terminal);
        assert_eq!(first.event.unwrap().text, "final");
        let terminal = reopened.next_record().unwrap().unwrap();
        assert!(terminal.terminal);
        assert!(terminal.event.is_none());
        assert_eq!(terminal.sequence, 2);
        assert!(reopened.next_record().unwrap().is_none());
        assert!(reopened.append(7, &event).is_err());
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn reopen_rejects_even_a_torn_tail_after_terminal_boundary() {
        let p = path("terminal-tail");
        let _ = std::fs::remove_file(&p);
        let mut journal = DurableEventJournal::open(&p).unwrap();
        journal.append_terminal(7).unwrap();
        drop(journal);

        let original_len = std::fs::metadata(&p).unwrap().len();
        let mut file = OpenOptions::new().append(true).open(&p).unwrap();
        file.write_all(&[0x41, 0x53, 0x52]).unwrap();
        file.sync_all().unwrap();
        assert!(DurableEventJournal::open(&p).is_err());
        assert_eq!(
            std::fs::metadata(&p).unwrap().len(),
            original_len + 3,
            "terminal corruption must not be silently truncated"
        );
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn unknown_event_kind_is_roundtripped_without_code_collision() {
        let p = path("unknown");
        let _ = std::fs::remove_file(&p);
        let mut j = DurableEventJournal::open(&p).unwrap();
        j.append(1, &AsrEvent::new(EventKind::Unknown(0), "unknown"))
            .unwrap();
        drop(j);
        let mut j = DurableEventJournal::open(&p).unwrap();
        assert_eq!(
            j.next_record().unwrap().unwrap().event.unwrap().kind,
            EventKind::Unknown(0)
        );
        let _ = std::fs::remove_file(p);
    }
    #[test]
    fn torn_final_header_and_payload_are_truncated() {
        for (name, tail) in [
            ("header", vec![b'A', b'S']),
            ("payload", {
                let mut v = Vec::new();
                v.extend_from_slice(MAGIC);
                v.extend_from_slice(&VERSION.to_le_bytes());
                v.extend_from_slice(&0_u16.to_le_bytes());
                v.extend_from_slice(&2_u64.to_le_bytes());
                v.extend_from_slice(&1_u64.to_le_bytes());
                v.extend_from_slice(&1_u64.to_le_bytes());
                v.extend_from_slice(&100_u32.to_le_bytes());
                v.extend_from_slice(&0_u32.to_le_bytes());
                v.extend_from_slice(b"short");
                v
            }),
        ] {
            let p = path(name);
            let _ = std::fs::remove_file(&p);
            let mut j = DurableEventJournal::open(&p).unwrap();
            j.append(1, &AsrEvent::new(EventKind::Final, "first"))
                .unwrap();
            drop(j);
            let mut f = OpenOptions::new().append(true).open(&p).unwrap();
            f.write_all(&tail).unwrap();
            drop(f);
            let mut j = DurableEventJournal::open(&p).unwrap();
            assert_eq!(
                j.next_record().unwrap().unwrap().event.unwrap().text,
                "first"
            );
            assert!(j.next_record().unwrap().is_none());
            let _ = std::fs::remove_file(p);
        }
    }
    #[test]
    fn complete_record_checksum_corruption_fails_closed() {
        let p = path("corrupt");
        let _ = std::fs::remove_file(&p);
        let mut j = DurableEventJournal::open(&p).unwrap();
        j.append(1, &AsrEvent::new(EventKind::Final, "retain"))
            .unwrap();
        drop(j);
        let mut bytes = std::fs::read(&p).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        std::fs::write(&p, &bytes).unwrap();
        assert!(matches!(
            DurableEventJournal::open(&p),
            Err(JournalError::ChecksumMismatch { .. })
        ));
        assert_eq!(std::fs::metadata(&p).unwrap().len(), bytes.len() as u64);
        let _ = std::fs::remove_file(p);
    }
    #[test]
    fn crc32c_matches_the_standard_check_value() {
        assert_eq!(crc32c_parts(&[], b"123456789"), 0xe306_9283);
    }

    #[test]
    fn partial_events_are_not_journaled() {
        let p = path("partial");
        let _ = std::fs::remove_file(&p);
        let mut j = DurableEventJournal::open(&p).unwrap();
        assert!(
            j.append(1, &AsrEvent::new(EventKind::Partial, "partial"))
                .is_err()
        );
        drop(j);
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(test)]
mod file_header_tests {
    use super::*;

    fn test_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "asr-journal-file-header-{}-{name}.bin",
            std::process::id()
        ))
    }

    #[test]
    fn new_journal_identity_survives_reopen_and_rename() {
        let original = test_path("identity");
        let renamed = test_path("identity-renamed");
        let _ = std::fs::remove_file(&original);
        let _ = std::fs::remove_file(&renamed);
        let journal_id = {
            let journal = DurableEventJournal::open(&original).unwrap();
            let id = journal.journal_id().unwrap().to_owned();
            assert_eq!(id.len(), 32);
            assert!(
                id.bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            );
            id
        };
        std::fs::rename(&original, &renamed).unwrap();
        let reopened = DurableEventJournal::open(&renamed).unwrap();
        assert_eq!(reopened.journal_id(), Some(journal_id.as_str()));
        drop(reopened);
        let _ = std::fs::remove_file(renamed);
    }

    #[test]
    fn independent_journals_receive_distinct_ids() {
        let first = test_path("unique-first");
        let second = test_path("unique-second");
        let _ = std::fs::remove_file(&first);
        let _ = std::fs::remove_file(&second);
        let first_id = DurableEventJournal::open(&first)
            .unwrap()
            .journal_id()
            .unwrap()
            .to_owned();
        let second_id = DurableEventJournal::open(&second)
            .unwrap()
            .journal_id()
            .unwrap()
            .to_owned();
        assert_ne!(first_id, second_id);
        let _ = std::fs::remove_file(first);
        let _ = std::fs::remove_file(second);
    }

    #[test]
    fn legacy_v1_journal_remains_appendable_without_fabricated_identity() {
        let modern = test_path("legacy-source");
        let legacy = test_path("legacy-copy");
        let _ = std::fs::remove_file(&modern);
        let _ = std::fs::remove_file(&legacy);
        {
            let mut journal = DurableEventJournal::open(&modern).unwrap();
            journal
                .append(1, &AsrEvent::new(EventKind::Final, "legacy first"))
                .unwrap();
        }
        let mut bytes = std::fs::read(&modern).unwrap();
        bytes.drain(..FILE_HEADER_LEN);
        std::fs::write(&legacy, bytes).unwrap();
        {
            let mut journal = DurableEventJournal::open(&legacy).unwrap();
            assert_eq!(journal.journal_id(), None);
            assert_eq!(
                journal
                    .append(1, &AsrEvent::new(EventKind::Final, "legacy second"))
                    .unwrap(),
                2
            );
        }
        let mut journal = DurableEventJournal::open(&legacy).unwrap();
        assert_eq!(journal.journal_id(), None);
        assert_eq!(
            journal.next_record().unwrap().unwrap().event.unwrap().text,
            "legacy first"
        );
        assert_eq!(
            journal.next_record().unwrap().unwrap().event.unwrap().text,
            "legacy second"
        );
        let _ = std::fs::remove_file(modern);
        let _ = std::fs::remove_file(legacy);
    }

    #[test]
    fn malformed_new_file_header_fails_closed_without_truncation() {
        let path = test_path("bad-header");
        let _ = std::fs::remove_file(&path);
        let mut bytes = [0_u8; FILE_HEADER_LEN];
        bytes[..4].copy_from_slice(FILE_MAGIC);
        bytes[4..6].copy_from_slice(&FILE_VERSION.to_le_bytes());
        bytes[8..24].copy_from_slice(&[7_u8; 16]);
        bytes[28..32].copy_from_slice(&0_u32.to_le_bytes());
        std::fs::write(&path, bytes).unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(DurableEventJournal::open(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let _ = std::fs::remove_file(path);
    }
}

const CURSOR_MAGIC: &[u8; 4] = b"ASRC";
const CURSOR_VERSION: u16 = 1;
const CURSOR_FILE_MAGIC: &[u8; 4] = b"ASCI";
const CURSOR_FILE_VERSION: u16 = 1;
const CURSOR_FILE_HEADER_LEN: usize = 32;
const CURSOR_RECORD_LEN: usize = 20;

/// Applied progress for a journal. This file is append-only so a crash cannot
/// replace a valid prior cursor with an empty or partially-written new one.
///
/// The OS file lock is held for the lifetime of this value. A caller must apply
/// an event durably before calling `advance`. A crash after application but
/// before `advance` may replay that event; callers must therefore make Core
/// application idempotent before claiming exactly-once replay.
#[derive(Debug)]
pub struct AppliedCursor {
    path: PathBuf,
    file: File,
    last_applied: u64,
    poisoned: bool,
}

/// Cursor storage/recovery failure. Complete record corruption fails closed;
/// only an incomplete final record is truncated.
#[derive(Debug)]
pub enum CursorError {
    Io(io::Error),
    InvalidRecord { offset: u64, reason: &'static str },
    ChecksumMismatch { offset: u64 },
    NonContiguousSequence { offset: u64 },
    SequenceRegression { current: u64, requested: u64 },
    SequenceGap { expected: u64, requested: u64 },
    SequenceExhausted,
    JournalIdentityRequired,
    InvalidJournalIdentity,
    UnboundCursor,
    JournalIdentityMismatch { expected: String, actual: String },
    Poisoned,
}

impl std::fmt::Display for CursorError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(f, "ASR applied cursor I/O: {error}"),
            Self::InvalidRecord { offset, reason } => {
                write!(f, "invalid ASR applied cursor record at {offset}: {reason}")
            }
            Self::ChecksumMismatch { offset } => {
                write!(f, "ASR applied cursor checksum mismatch at {offset}")
            }
            Self::NonContiguousSequence { offset } => {
                write!(
                    f,
                    "ASR applied cursor sequence is not contiguous at {offset}"
                )
            }
            Self::SequenceRegression { current, requested } => write!(
                f,
                "ASR applied cursor cannot move backwards from {current} to {requested}"
            ),
            Self::SequenceGap {
                expected,
                requested,
            } => write!(
                f,
                "ASR applied cursor must advance to {expected}, not {requested}"
            ),
            Self::SequenceExhausted => write!(f, "ASR applied cursor sequence exhausted"),
            Self::JournalIdentityRequired => {
                write!(f, "identity-based replay requires a journal instance ID")
            }
            Self::InvalidJournalIdentity => write!(f, "invalid ASR journal instance ID"),
            Self::UnboundCursor => write!(
                f,
                "legacy ASR applied cursor is not bound to a journal identity"
            ),
            Self::JournalIdentityMismatch { expected, actual } => write!(
                f,
                "ASR applied cursor belongs to journal {actual}, not {expected}"
            ),
            Self::Poisoned => write!(
                f,
                "ASR applied cursor requires reopen after an append failure"
            ),
        }
    }
}

impl std::error::Error for CursorError {}

impl From<io::Error> for CursorError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

impl AppliedCursor {
    /// Open/create a standalone legacy cursor. This API does not establish journal identity.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, CursorError> {
        Self::open_internal(path.as_ref(), None)
    }

    /// Open/create a cursor bound to a 128-bit journal instance ID.
    /// Existing sequence-only cursors are rejected rather than silently adopted.
    pub fn open_for_journal(path: impl AsRef<Path>, journal_id: &str) -> Result<Self, CursorError> {
        if !valid_journal_id(journal_id) {
            return Err(CursorError::InvalidJournalIdentity);
        }
        Self::open_internal(path.as_ref(), Some(journal_id))
    }

    fn open_internal(path: &Path, journal_id: Option<&str>) -> Result<Self, CursorError> {
        let path = path.to_path_buf();
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&path)?;
        FileExt::lock(&file)?;
        let record_start = match journal_id {
            Some(id) => initialize_or_validate_cursor_header(&path, &mut file, id)?,
            None => 0,
        };
        let last_applied = scan_cursor(&mut file, record_start)?;
        file.seek(SeekFrom::End(0))?;
        Ok(Self {
            path,
            file,
            last_applied,
            poisoned: false,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn last_applied_sequence(&self) -> u64 {
        self.last_applied
    }

    /// Persist the next contiguous cursor sequence. Repeating the current value
    /// is an idempotent no-op; gaps and regressions are rejected. Success follows `sync_data`.
    pub fn advance(&mut self, sequence: u64) -> Result<bool, CursorError> {
        if self.poisoned {
            return Err(CursorError::Poisoned);
        }
        if sequence < self.last_applied {
            return Err(CursorError::SequenceRegression {
                current: self.last_applied,
                requested: sequence,
            });
        }
        if sequence == self.last_applied {
            return Ok(false);
        }
        let expected = self
            .last_applied
            .checked_add(1)
            .ok_or(CursorError::SequenceExhausted)?;
        if sequence != expected {
            return Err(CursorError::SequenceGap {
                expected,
                requested: sequence,
            });
        }

        let mut record = [0_u8; CURSOR_RECORD_LEN];
        record[0..4].copy_from_slice(CURSOR_MAGIC);
        record[4..6].copy_from_slice(&CURSOR_VERSION.to_le_bytes());
        record[6..8].copy_from_slice(&0_u16.to_le_bytes());
        record[8..16].copy_from_slice(&sequence.to_le_bytes());
        let crc = crc32c_parts(&record[..16], &[]);
        record[16..20].copy_from_slice(&crc.to_le_bytes());

        let write_result = (|| -> io::Result<()> {
            self.file.seek(SeekFrom::End(0))?;
            self.file.write_all(&record)?;
            self.file.sync_data()
        })();
        if let Err(error) = write_result {
            self.poisoned = true;
            return Err(CursorError::Io(error));
        }
        self.last_applied = sequence;
        Ok(true)
    }
}

fn valid_journal_id(value: &str) -> bool {
    value.len() == 32
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn decode_journal_id(value: &str) -> Result<[u8; 16], CursorError> {
    if !valid_journal_id(value) {
        return Err(CursorError::InvalidJournalIdentity);
    }
    let mut id = [0_u8; 16];
    for (index, byte) in id.iter_mut().enumerate() {
        let start = index * 2;
        *byte = u8::from_str_radix(&value[start..start + 2], 16)
            .map_err(|_| CursorError::InvalidJournalIdentity)?;
    }
    Ok(id)
}

fn encode_journal_id(bytes: &[u8; 16]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(32);
    for byte in bytes {
        output.push(char::from(HEX[usize::from(byte >> 4)]));
        output.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    output
}

fn initialize_or_validate_cursor_header(
    path: &Path,
    file: &mut File,
    expected_id: &str,
) -> Result<u64, CursorError> {
    let expected_bytes = decode_journal_id(expected_id)?;
    let length = file.metadata()?.len();
    if length == 0 {
        let mut header = [0_u8; CURSOR_FILE_HEADER_LEN];
        header[0..4].copy_from_slice(CURSOR_FILE_MAGIC);
        header[4..6].copy_from_slice(&CURSOR_FILE_VERSION.to_le_bytes());
        header[6..8].copy_from_slice(&0_u16.to_le_bytes());
        header[8..24].copy_from_slice(&expected_bytes);
        header[24..28].copy_from_slice(&0_u32.to_le_bytes());
        let checksum = crc32c_parts(&header[..28], &[]);
        header[28..32].copy_from_slice(&checksum.to_le_bytes());
        file.seek(SeekFrom::Start(0))?;
        file.write_all(&header)?;
        file.sync_all()?;
        sync_parent_directory(path)?;
        return Ok(CURSOR_FILE_HEADER_LEN as u64);
    }
    if length < CURSOR_FILE_HEADER_LEN as u64 {
        return Err(CursorError::UnboundCursor);
    }
    file.seek(SeekFrom::Start(0))?;
    let mut header = [0_u8; CURSOR_FILE_HEADER_LEN];
    file.read_exact(&mut header)?;
    if &header[0..4] != CURSOR_FILE_MAGIC {
        return Err(CursorError::UnboundCursor);
    }
    let version = u16::from_le_bytes(header[4..6].try_into().expect("fixed cursor file header"));
    let flags = u16::from_le_bytes(header[6..8].try_into().expect("fixed cursor file header"));
    if version != CURSOR_FILE_VERSION || flags != 0 || header[24..28] != [0; 4] {
        return Err(CursorError::InvalidRecord {
            offset: 0,
            reason: "unsupported cursor file header version, flags, or reserved bytes",
        });
    }
    let expected_crc =
        u32::from_le_bytes(header[28..32].try_into().expect("fixed cursor file header"));
    if crc32c_parts(&header[..28], &[]) != expected_crc {
        return Err(CursorError::ChecksumMismatch { offset: 0 });
    }
    let mut actual_bytes = [0_u8; 16];
    actual_bytes.copy_from_slice(&header[8..24]);
    if actual_bytes != expected_bytes {
        return Err(CursorError::JournalIdentityMismatch {
            expected: expected_id.to_owned(),
            actual: encode_journal_id(&actual_bytes),
        });
    }
    Ok(CURSOR_FILE_HEADER_LEN as u64)
}

fn scan_cursor(file: &mut File, record_start: u64) -> Result<u64, CursorError> {
    let length = file.metadata()?.len();
    if length < record_start {
        return Err(CursorError::UnboundCursor);
    }
    let records_length = length - record_start;
    let complete_records = records_length / CURSOR_RECORD_LEN as u64;
    let valid_length = record_start + complete_records * CURSOR_RECORD_LEN as u64;
    let mut previous = 0_u64;

    for index in 0..complete_records {
        let offset = record_start + index * CURSOR_RECORD_LEN as u64;
        file.seek(SeekFrom::Start(offset))?;
        let mut record = [0_u8; CURSOR_RECORD_LEN];
        file.read_exact(&mut record)?;
        if &record[0..4] != CURSOR_MAGIC {
            return Err(CursorError::InvalidRecord {
                offset,
                reason: "bad magic",
            });
        }
        let version = u16::from_le_bytes(record[4..6].try_into().expect("fixed cursor record"));
        let flags = u16::from_le_bytes(record[6..8].try_into().expect("fixed cursor record"));
        if version != CURSOR_VERSION {
            return Err(CursorError::InvalidRecord {
                offset,
                reason: "unsupported version",
            });
        }
        if flags != 0 {
            return Err(CursorError::InvalidRecord {
                offset,
                reason: "unsupported flags",
            });
        }
        let sequence = u64::from_le_bytes(record[8..16].try_into().expect("fixed cursor record"));
        let expected_crc =
            u32::from_le_bytes(record[16..20].try_into().expect("fixed cursor record"));
        if crc32c_parts(&record[..16], &[]) != expected_crc {
            return Err(CursorError::ChecksumMismatch { offset });
        }
        let expected = previous
            .checked_add(1)
            .ok_or(CursorError::SequenceExhausted)?;
        if sequence != expected {
            return Err(CursorError::NonContiguousSequence { offset });
        }
        previous = sequence;
    }

    if length != valid_length {
        file.set_len(valid_length)?;
        file.sync_data()?;
    }
    Ok(previous)
}

#[cfg(test)]
mod cursor_identity_tests {
    use super::*;

    fn test_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "asr-cursor-identity-{}-{name}.bin",
            std::process::id()
        ))
    }

    #[test]
    fn bound_cursor_persists_and_reopens_for_matching_journal() {
        let journal_path = test_path("matching-journal");
        let _ = std::fs::remove_file(&journal_path);
        let mut journal = DurableEventJournal::open(&journal_path).unwrap();
        journal
            .append(1, &AsrEvent::new(EventKind::Final, "first"))
            .unwrap();
        let mut cursor = journal.open_applied_cursor().unwrap();
        assert_eq!(cursor.last_applied_sequence(), 0);
        assert!(cursor.advance(1).unwrap());
        drop(cursor);
        let reopened = journal.open_applied_cursor().unwrap();
        assert_eq!(reopened.last_applied_sequence(), 1);
        drop(reopened);
        drop(journal);
        let _ = std::fs::remove_file(journal_path.with_extension("cursor"));
        let _ = std::fs::remove_file(journal_path);
    }

    #[test]
    fn cursor_from_another_journal_fails_closed_without_modification() {
        let first_path = test_path("first-journal");
        let second_path = test_path("second-journal");
        let _ = std::fs::remove_file(&first_path);
        let _ = std::fs::remove_file(&second_path);
        let mut first = DurableEventJournal::open(&first_path).unwrap();
        first
            .append(1, &AsrEvent::new(EventKind::Final, "first"))
            .unwrap();
        let second = DurableEventJournal::open(&second_path).unwrap();
        let cursor_path = first.applied_cursor_path();
        {
            let mut cursor = first.open_applied_cursor().unwrap();
            cursor.advance(1).unwrap();
        }
        let before = std::fs::read(&cursor_path).unwrap();
        let second_id = second.journal_id().unwrap();
        assert!(matches!(
            AppliedCursor::open_for_journal(&cursor_path, second_id),
            Err(CursorError::JournalIdentityMismatch { .. })
        ));
        assert_eq!(std::fs::read(&cursor_path).unwrap(), before);
        drop(first);
        drop(second);
        let _ = std::fs::remove_file(cursor_path);
        let _ = std::fs::remove_file(first_path);
        let _ = std::fs::remove_file(second_path);
    }

    #[test]
    fn legacy_sequence_only_cursor_is_not_adopted_for_identity_replay() {
        let journal_path = test_path("legacy-cursor-journal");
        let _ = std::fs::remove_file(&journal_path);
        let journal = DurableEventJournal::open(&journal_path).unwrap();
        let cursor_path = journal.applied_cursor_path();
        {
            let mut legacy = AppliedCursor::open(&cursor_path).unwrap();
            legacy.advance(1).unwrap();
        }
        let before = std::fs::read(&cursor_path).unwrap();
        assert!(matches!(
            journal.open_applied_cursor(),
            Err(CursorError::UnboundCursor)
        ));
        assert_eq!(std::fs::read(&cursor_path).unwrap(), before);
        drop(journal);
        let _ = std::fs::remove_file(cursor_path);
        let _ = std::fs::remove_file(journal_path);
    }

    #[test]
    fn corrupted_bound_cursor_header_fails_closed_without_truncation() {
        let journal_path = test_path("corrupt-header-journal");
        let _ = std::fs::remove_file(&journal_path);
        let journal = DurableEventJournal::open(&journal_path).unwrap();
        let cursor_path = journal.applied_cursor_path();
        drop(journal.open_applied_cursor().unwrap());
        // The journal handle owns an exclusive OS lock; release it before reopening the same path.
        drop(journal);
        let mut bytes = std::fs::read(&cursor_path).unwrap();
        bytes[28] ^= 0x80;
        std::fs::write(&cursor_path, &bytes).unwrap();
        assert!(matches!(
            DurableEventJournal::open(&journal_path)
                .unwrap()
                .open_applied_cursor(),
            Err(CursorError::ChecksumMismatch { offset: 0 })
        ));
        assert_eq!(std::fs::read(&cursor_path).unwrap(), bytes);
        let _ = std::fs::remove_file(cursor_path);
        let _ = std::fs::remove_file(journal_path);
    }

    #[test]
    fn legacy_journal_cannot_open_identity_bound_cursor() {
        let modern_path = test_path("legacy-journal-source");
        let legacy_path = test_path("legacy-journal-copy");
        let _ = std::fs::remove_file(&modern_path);
        let _ = std::fs::remove_file(&legacy_path);
        {
            let mut modern = DurableEventJournal::open(&modern_path).unwrap();
            modern
                .append(1, &AsrEvent::new(EventKind::Final, "legacy"))
                .unwrap();
        }
        let mut bytes = std::fs::read(&modern_path).unwrap();
        bytes.drain(..FILE_HEADER_LEN);
        std::fs::write(&legacy_path, bytes).unwrap();
        let legacy = DurableEventJournal::open(&legacy_path).unwrap();
        assert!(matches!(
            legacy.open_applied_cursor(),
            Err(CursorError::JournalIdentityRequired)
        ));
        let _ = std::fs::remove_file(legacy_path);
        let _ = std::fs::remove_file(modern_path);
    }

    #[test]
    fn invalid_or_mismatched_identity_is_rejected() {
        let path = test_path("invalid-id");
        let _ = std::fs::remove_file(&path);
        assert!(matches!(
            AppliedCursor::open_for_journal(&path, "ABCDEF"),
            Err(CursorError::InvalidJournalIdentity)
        ));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn torn_bound_cursor_tail_is_repaired_after_header() {
        let journal_path = test_path("torn-tail-journal");
        let _ = std::fs::remove_file(&journal_path);
        let mut journal = DurableEventJournal::open(&journal_path).unwrap();
        journal
            .append(1, &AsrEvent::new(EventKind::Final, "first"))
            .unwrap();
        let cursor_path = journal.applied_cursor_path();
        {
            let mut cursor = journal.open_applied_cursor().unwrap();
            cursor.advance(1).unwrap();
        }
        let mut file = OpenOptions::new().append(true).open(&cursor_path).unwrap();
        file.write_all(&[1, 2, 3, 4, 5]).unwrap();
        file.sync_all().unwrap();
        drop(file);
        let reopened = journal.open_applied_cursor().unwrap();
        assert_eq!(reopened.last_applied_sequence(), 1);
        assert_eq!(
            std::fs::metadata(&cursor_path).unwrap().len(),
            (CURSOR_FILE_HEADER_LEN + CURSOR_RECORD_LEN) as u64
        );
        drop(reopened);
        drop(journal);
        let _ = std::fs::remove_file(cursor_path);
        let _ = std::fs::remove_file(journal_path);
    }
}

#[cfg(test)]
mod cursor_tests {
    use super::*;

    fn cursor_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "asr-applied-cursor-{}-{name}.bin",
            std::process::id()
        ))
    }

    #[test]
    fn journal_fails_closed_on_a_complete_record_sequence_gap() {
        let path = cursor_path("journal-gap");
        let _ = std::fs::remove_file(&path);
        {
            let mut journal = DurableEventJournal::open(&path).unwrap();
            journal
                .append(1, &AsrEvent::new(EventKind::Final, "first"))
                .unwrap();
            journal
                .append(1, &AsrEvent::new(EventKind::Final, "second"))
                .unwrap();
        }
        let mut bytes = std::fs::read(&path).unwrap();
        let first_payload_len = u32::from_le_bytes(
            bytes[FILE_HEADER_LEN + 32..FILE_HEADER_LEN + 36]
                .try_into()
                .unwrap(),
        ) as usize;
        let second_offset = FILE_HEADER_LEN + HEADER_LEN + first_payload_len;
        let second_payload_len = u32::from_le_bytes(
            bytes[second_offset + 32..second_offset + 36]
                .try_into()
                .unwrap(),
        ) as usize;
        let second_end = second_offset + HEADER_LEN + second_payload_len;
        bytes[second_offset + 8..second_offset + 16].copy_from_slice(&3_u64.to_le_bytes());
        let crc = crc32c_parts(
            &bytes[second_offset..second_offset + 36],
            &bytes[second_offset + HEADER_LEN..second_end],
        );
        bytes[second_offset + 36..second_offset + 40].copy_from_slice(&crc.to_le_bytes());
        std::fs::write(&path, &bytes).unwrap();

        assert!(matches!(
            DurableEventJournal::open(&path),
            Err(JournalError::NonMonotonicSequence { offset })
                if offset == second_offset as u64
        ));
        assert_eq!(std::fs::metadata(&path).unwrap().len(), bytes.len() as u64);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn journal_rejects_a_cursor_ahead_of_its_last_record() {
        let path = cursor_path("cursor-ahead");
        let journal_path = path.with_extension("journal");
        let _ = std::fs::remove_file(&journal_path);
        {
            let mut journal = DurableEventJournal::open(&journal_path).unwrap();
            journal
                .append(1, &AsrEvent::new(EventKind::Final, "only"))
                .unwrap();
        }
        let mut journal = DurableEventJournal::open(&journal_path).unwrap();
        assert!(matches!(
            journal.next_record_after(2),
            Err(JournalError::CursorAheadOfJournal {
                applied: 2,
                last_sequence: 1
            })
        ));
        let _ = std::fs::remove_file(journal_path);
    }

    #[test]
    fn cursor_is_contiguous_idempotent_and_durable_across_reopen() {
        let path = cursor_path("monotonic");
        let _ = std::fs::remove_file(&path);
        {
            let mut cursor = AppliedCursor::open(&path).unwrap();
            assert_eq!(cursor.last_applied_sequence(), 0);
            assert!(cursor.advance(1).unwrap());
            assert!(cursor.advance(2).unwrap());
            assert!(!cursor.advance(2).unwrap());
            assert!(matches!(
                cursor.advance(1),
                Err(CursorError::SequenceRegression {
                    current: 2,
                    requested: 1
                })
            ));
            assert!(matches!(
                cursor.advance(4),
                Err(CursorError::SequenceGap {
                    expected: 3,
                    requested: 4
                })
            ));
            assert!(cursor.advance(3).unwrap());
        }
        let cursor = AppliedCursor::open(&path).unwrap();
        assert_eq!(cursor.last_applied_sequence(), 3);
        drop(cursor);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn cursor_repairs_only_an_incomplete_final_record() {
        let path = cursor_path("torn");
        let _ = std::fs::remove_file(&path);
        {
            let mut cursor = AppliedCursor::open(&path).unwrap();
            cursor.advance(1).unwrap();
        }
        let valid_length = std::fs::metadata(&path).unwrap().len();
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(b"ASR")
            .unwrap();
        let cursor = AppliedCursor::open(&path).unwrap();
        assert_eq!(cursor.last_applied_sequence(), 1);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), valid_length);
        drop(cursor);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn cursor_fails_closed_on_complete_checksum_corruption() {
        let path = cursor_path("corrupt");
        let _ = std::fs::remove_file(&path);
        {
            let mut cursor = AppliedCursor::open(&path).unwrap();
            cursor.advance(1).unwrap();
        }
        let mut bytes = std::fs::read(&path).unwrap();
        *bytes.last_mut().unwrap() ^= 1;
        std::fs::write(&path, &bytes).unwrap();
        assert!(matches!(
            AppliedCursor::open(&path),
            Err(CursorError::ChecksumMismatch { offset: 0 })
        ));
        assert_eq!(
            std::fs::metadata(&path).unwrap().len(),
            CURSOR_RECORD_LEN as u64
        );
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn cursor_fails_closed_on_a_valid_but_non_contiguous_sequence() {
        let path = cursor_path("gap");
        let _ = std::fs::remove_file(&path);
        let mut bytes = Vec::new();
        for sequence in [1_u64, 3_u64] {
            let mut record = [0_u8; CURSOR_RECORD_LEN];
            record[0..4].copy_from_slice(CURSOR_MAGIC);
            record[4..6].copy_from_slice(&CURSOR_VERSION.to_le_bytes());
            record[6..8].copy_from_slice(&0_u16.to_le_bytes());
            record[8..16].copy_from_slice(&sequence.to_le_bytes());
            let crc = crc32c_parts(&record[..16], &[]);
            record[16..20].copy_from_slice(&crc.to_le_bytes());
            bytes.extend_from_slice(&record);
        }
        std::fs::write(&path, &bytes).unwrap();
        assert!(matches!(
            AppliedCursor::open(&path),
            Err(CursorError::NonContiguousSequence { offset: 20 })
        ));
        assert_eq!(std::fs::metadata(&path).unwrap().len(), bytes.len() as u64);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn journal_iteration_skips_records_already_covered_by_cursor() {
        let path = cursor_path("replay-journal");
        let journal_path = path.with_extension("journal");
        let _ = std::fs::remove_file(&journal_path);
        {
            let mut journal = DurableEventJournal::open(&journal_path).unwrap();
            journal
                .append(1, &AsrEvent::new(EventKind::Final, "first"))
                .unwrap();
            journal
                .append(1, &AsrEvent::new(EventKind::Final, "second"))
                .unwrap();
        }
        let mut journal = DurableEventJournal::open(&journal_path).unwrap();
        let record = journal.next_record_after(1).unwrap().unwrap();
        assert_eq!(record.sequence, 2);
        assert_eq!(record.event.as_ref().unwrap().text, "second");
        assert!(journal.next_record_after(1).unwrap().is_none());
        let _ = std::fs::remove_file(journal_path);
    }
}

#[cfg(test)]
mod readonly_reader_tests {
    use super::*;

    #[test]
    fn reader_streams_only_records_after_snapshot_cursor_without_mutation() {
        let directory =
            std::env::temp_dir().join(format!("asr-journal-reader-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("owned.journal");
        let owner = JournalOwner::new("aaaaaaaaaaaaaaaa", "1111111111111111", 7).unwrap();
        {
            let mut journal = DurableEventJournal::open_owned(&path, &owner).unwrap();
            journal
                .append(7, &AsrEvent::new(EventKind::Final, "first"))
                .unwrap();
            journal
                .append(7, &AsrEvent::new(EventKind::Speaker, "second"))
                .unwrap();
            journal
                .append(7, &AsrEvent::new(EventKind::Polished, "third"))
                .unwrap();
        }
        let before = std::fs::read(&path).unwrap();

        let mut reader = open_owned_journal_reader(&path, &owner, 1).unwrap();
        let second = reader.next_record().unwrap().unwrap();
        assert_eq!(second.sequence, 2);
        assert_eq!(second.event.unwrap().text, "second");
        let third = reader.next_record().unwrap().unwrap();
        assert_eq!(third.sequence, 3);
        assert_eq!(third.event.unwrap().text, "third");
        assert!(reader.next_record().unwrap().is_none());
        drop(reader);

        assert_eq!(std::fs::read(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(directory);
    }
}

#[cfg(test)]
mod recovery_inspection_tests {
    use super::*;

    #[test]
    fn inspection_reconciles_snapshot_cursor_without_mutating_journal() {
        let directory =
            std::env::temp_dir().join(format!("asr-journal-inspection-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("owned.journal");
        let owner = JournalOwner::new("aaaaaaaaaaaaaaaa", "1111111111111111", 7).unwrap();
        {
            let mut journal = DurableEventJournal::open_owned(&path, &owner).unwrap();
            journal
                .append(7, &AsrEvent::new(EventKind::Final, "preserve"))
                .unwrap();
            journal
                .append(7, &AsrEvent::new(EventKind::Speaker, "speaker"))
                .unwrap();
        }
        let before = std::fs::read(&path).unwrap();

        let pending = inspect_owned_journal(&path, &owner, 1).unwrap();
        assert_eq!(pending.last_sequence, 2);
        assert_eq!(pending.snapshot_applied_sequence, 1);
        assert_eq!(pending.unapplied_sequence_range, Some((2, 2)));

        let complete = inspect_owned_journal(&path, &owner, 2).unwrap();
        assert_eq!(complete.unapplied_sequence_range, None);
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn inspection_rejects_cursor_ahead_and_owner_mismatch_without_repair() {
        let directory = std::env::temp_dir().join(format!(
            "asr-journal-inspection-reject-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("owned.journal");
        let owner = JournalOwner::new("aaaaaaaaaaaaaaaa", "1111111111111111", 7).unwrap();
        drop(DurableEventJournal::open_owned(&path, &owner).unwrap());
        let before = std::fs::read(&path).unwrap();

        assert!(matches!(
            inspect_owned_journal(&path, &owner, 1),
            Err(JournalError::CursorAheadOfJournal { .. })
        ));
        let wrong_owner = JournalOwner::new("aaaaaaaaaaaaaaaa", "1111111111111111", 8).unwrap();
        assert!(matches!(
            inspect_owned_journal(&path, &wrong_owner, 0),
            Err(JournalError::OwnerMismatch)
        ));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn inspection_rejects_torn_tail_without_truncating_it() {
        let directory = std::env::temp_dir().join(format!(
            "asr-journal-inspection-torn-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("owned.journal");
        let owner = JournalOwner::new("aaaaaaaaaaaaaaaa", "1111111111111111", 7).unwrap();
        drop(DurableEventJournal::open_owned(&path, &owner).unwrap());
        {
            let mut file = OpenOptions::new().append(true).open(&path).unwrap();
            file.write_all(b"torn-tail").unwrap();
            file.sync_all().unwrap();
        }
        let before = std::fs::read(&path).unwrap();

        assert!(matches!(
            inspect_owned_journal(&path, &owner, 0),
            Err(JournalError::InvalidHeader { .. })
        ));
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let _ = std::fs::remove_dir_all(directory);
    }
}

#[cfg(test)]
mod project_recovery_catalog_tests {
    use super::*;
    use std::collections::HashMap;

    #[test]
    fn project_catalog_uses_snapshot_cursors_and_excludes_other_projects() {
        let directory = std::env::temp_dir().join(format!(
            "asr-project-recovery-catalog-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();

        let first_owner = JournalOwner::new("project000000001", "job0000000000001", 7).unwrap();
        let other_owner = JournalOwner::new("project000000002", "job0000000000002", 8).unwrap();
        let first_path = directory.join("project000000001-first.journal");
        let other_path = directory.join("project000000002-other.journal");

        let first_id = {
            let mut journal = DurableEventJournal::open_owned(&first_path, &first_owner).unwrap();
            journal
                .append(7, &AsrEvent::new(EventKind::Final, "first"))
                .unwrap();
            journal
                .append(7, &AsrEvent::new(EventKind::Speaker, "second"))
                .unwrap();
            journal.journal_id().unwrap().to_owned()
        };
        {
            let mut journal = DurableEventJournal::open_owned(&other_path, &other_owner).unwrap();
            journal
                .append(8, &AsrEvent::new(EventKind::Final, "other project"))
                .unwrap();
        }

        let cursors = HashMap::from([(first_id, 1_u64)]);
        let inspections =
            inspect_owned_journals_for_project(&directory, "project000000001", &cursors).unwrap();

        assert_eq!(inspections.len(), 1);
        assert_eq!(inspections[0].owner, first_owner);
        assert_eq!(inspections[0].last_sequence, 2);
        assert_eq!(inspections[0].snapshot_applied_sequence, 1);
        assert_eq!(inspections[0].unapplied_sequence_range, Some((2, 2)));

        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn project_catalog_returns_empty_for_missing_directory() {
        let directory = std::env::temp_dir().join(format!(
            "asr-project-recovery-catalog-missing-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        let inspections =
            inspect_owned_journals_for_project(&directory, "project000000001", &HashMap::new())
                .unwrap();
        assert_eq!(inspections.len(), 0);
    }
}
