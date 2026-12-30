//! 録音ジャーナル（P2-02, 基本仕様 16.26）。
//!
//! 取得した音声を追記専用の一時ファイルへ順に書き、`fsync` まで済んだ位置を
//! 「永続化境界」として管理する。強制終了後は [`recover`] で最後の完全なブロックまで戻す。
//!
//! 形式（リトルエンディアン）:
//!
//! ```text
//! ヘッダー 32 バイト: "DASRJRN1" | version u16 | channels u16 | rate u32 | created_ms u64 | reserved u32 | crc32 u32
//! ブロック: "BLK1" | frames u32 | first_frame u64 | crc32 u32 | f32 × frames × channels
//! ```
//!
//! ブロックの CRC は `frames`・`first_frame`・本体を対象にする。途中で切れた・壊れたブロックと
//! それ以降は復旧で捨てる。書き込みに失敗したときは、書きかけのブロックを切り詰め、
//! 失敗した音声はメモリに残して次の永続化で再試行する（取得済み音声を失わない, AT-003）。

use messages::tr;
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use crate::{AudioError, IoFailure};

const MAGIC: &[u8; 8] = b"DASRJRN1";
const VERSION: u16 = 1;
const HEADER_SIZE: usize = 32;
const HEADER_LEN: u64 = HEADER_SIZE as u64;
const BLOCK_MAGIC: &[u8; 4] = b"BLK1";
const BLOCK_HEADER_LEN: usize = 20;
/// 1 ブロックの上限（壊れた長さで巨大な確保をしないため）。
const MAX_BLOCK_FRAMES: u32 = 1 << 22; // Existing v1 reader compatibility.
const WRITE_BLOCK_FRAMES: usize = 1 << 16;
/// Bound allocations even when a journal header is malicious.
const MAX_CHANNELS: u16 = 64;
const MAX_BLOCK_BYTES: usize = 64 * 1024 * 1024;

/// ジャーナルの音声形式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JournalFormat {
    pub sample_rate: u32,
    pub channels: u16,
}

/// 書き込み先。テストで失敗を注入できるよう抽象化している。
pub trait Storage: Send {
    fn write_at(&mut self, offset: u64, bytes: &[u8]) -> io::Result<()>;
    fn sync(&mut self) -> io::Result<()>;
    fn truncate(&mut self, len: u64) -> io::Result<()>;
}

impl Storage for File {
    fn write_at(&mut self, offset: u64, bytes: &[u8]) -> io::Result<()> {
        self.seek(SeekFrom::Start(offset))?;
        self.write_all(bytes)
    }
    fn sync(&mut self) -> io::Result<()> {
        self.sync_data()
    }
    fn truncate(&mut self, len: u64) -> io::Result<()> {
        self.set_len(len)
    }
}

/// 録音ジャーナルの書き手。
pub struct JournalWriter<S: Storage = File> {
    storage: S,
    format: JournalFormat,
    path: Option<PathBuf>,
    /// 永続化済みのファイル長（完全なブロックの終わり）。
    persisted_len: u64,
    persisted_frames: u64,
    /// まだ永続化していないサンプル（インターリーブ）。
    pending: Vec<f32>,
    /// 直近の永続化の失敗（成功すれば消える）。
    failure: Option<IoFailure>,
}

impl<S: Storage> std::fmt::Debug for JournalWriter<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JournalWriter")
            .field("format", &self.format)
            .field("path", &self.path)
            .field("persisted_frames", &self.persisted_frames)
            .field("pending_frames", &self.pending_frames())
            .field("failure", &self.failure)
            .finish_non_exhaustive()
    }
}

impl JournalWriter<File> {
    /// 新しいジャーナルを作る（既存のファイルは上書きしない）。ヘッダーまで永続化して返す。
    pub fn create(path: &Path, format: JournalFormat, created_ms: u64) -> Result<Self, AudioError> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(path)
            .map_err(|e| AudioError::io(tr!("audioJournal.create"), &e))?;
        // The path was created exclusively by this call. If writing or syncing the
        // header fails, remove the incomplete file so a later emergency-spill retry can
        // create a fresh journal at the same deterministic path.
        let mut writer = match Self::with_storage(file, format, created_ms) {
            Ok(writer) => writer,
            Err(error) => {
                let _ = std::fs::remove_file(path);
                return Err(error);
            }
        };
        writer.path = Some(path.to_owned());
        sync_parent(path);
        Ok(writer)
    }

    /// 既存のジャーナルを検査し（壊れた末尾は切り詰める）、続きを書けるように開く。
    pub fn open_append(path: &Path) -> Result<Self, AudioError> {
        let recovered = recover(path)?;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .map_err(|e| AudioError::io(tr!("audioJournal.openAppend"), &e))?;
        let len = file
            .metadata()
            .map_err(|e| AudioError::io(tr!("audioJournal.openAppend2"), &e))?
            .len();
        Ok(Self {
            storage: file,
            format: recovered.format,
            path: Some(path.to_owned()),
            persisted_len: len,
            persisted_frames: recovered.frames,
            pending: Vec::new(),
            failure: None,
        })
    }
}

/// 退避ジャーナル `part`（`main` の `start` フレーム目からの続き）を `main` へ書き足す。
/// すでに `main` にあるフレームは飛ばすので、途中で失敗しても繰り返してよい（冪等）。
/// 失敗したら書きかけを捨て、`main` の永続化境界はそこまで進んだままになる。
pub fn merge_part<S: Storage>(
    main: &mut JournalWriter<S>,
    part: &Path,
    start: u64,
) -> Result<(), AudioError> {
    main.persist()?;
    // Do not treat a damaged/truncated tail as clean EOF. Preserve the part and
    // report the damage; after the valid prefix is repaired, a later retry can
    // merge that prefix idempotently without silently deleting the source.
    let file = File::open(part).map_err(|e| AudioError::io(tr!("audioJournal.mergePart"), &e))?;
    let mut reader = JournalReader::new(io::BufReader::new(file))?;
    if reader.format() != main.format {
        return Err(AudioError::Format(tr!("audioJournal.mergePart2").into()));
    }
    if start > main.persisted_frames {
        return Err(AudioError::Format(tr!(
            "audioJournal.mergePart3",
            start = start,
            persisted_frames = main.persisted_frames
        )));
    }
    let channels = usize::from(main.format.channels);
    // When a spill overlaps already-persisted audio, compare the actual PCM bytes
    // before skipping it. Matching frame counts alone cannot prove idempotency.
    let mut existing = if start < main.persisted_frames {
        let main_path = main
            .path
            .as_ref()
            .ok_or_else(|| AudioError::Format(tr!("audioJournal.mergePart4").into()))?;
        let file = File::open(main_path)
            .map_err(|e| AudioError::io(tr!("audioJournal.mergePart5"), &e))?;
        Some(ExistingPcmCursor::new(
            JournalReader::new(io::BufReader::new(file))?,
            channels,
        ))
    } else {
        None
    };
    let existing_frames = main.persisted_frames;
    let mut position = start;
    while let Some(block) = reader.next_block()? {
        let block_frames = u64::try_from(block.len() / channels)
            .map_err(|_| AudioError::Format(tr!("audioJournal.mergePart6").into()))?;
        let end = position
            .checked_add(block_frames)
            .ok_or_else(|| AudioError::Format(tr!("audioJournal.mergePart7").into()))?;
        // Only compare against audio that existed before this merge began. Frames
        // appended earlier in this same pass are already covered by the source block.
        let have = existing_frames;
        if let Some(cursor) = existing.as_mut() {
            let skip_to = position.min(have);
            if skip_to > cursor.position {
                cursor.consume(None, skip_to - cursor.position)?;
            }
            let overlap_frames = end.min(have).saturating_sub(position);
            if overlap_frames > 0 {
                let overlap_samples = usize::try_from(overlap_frames)
                    .ok()
                    .and_then(|frames| frames.checked_mul(channels))
                    .ok_or_else(|| AudioError::Format(tr!("audioJournal.mergePart8").into()))?;
                cursor.consume(Some(&block[..overlap_samples]), overlap_frames)?;
            }
        }
        if end > have {
            // 0 にすり替えると重複を二重に書くので、変換できなければ不正として止める（S1-006）。
            let skip = usize::try_from(have.saturating_sub(position))
                .ok()
                .and_then(|frames| frames.checked_mul(channels))
                .filter(|&samples| samples <= block.len())
                .ok_or_else(|| AudioError::Format(tr!("audioJournal.mergePart8").into()))?;
            main.append(&block[skip..]);
            if let Err(e) = main.persist() {
                main.pending.clear();
                return Err(e);
            }
        }
        position = end;
    }
    if reader.has_damaged_tail() {
        return Err(AudioError::Format(tr!("audioJournal.mergePart9").into()));
    }
    Ok(())
}

/// 退避 `part` の全フレームが、録音ファイル `main` の `start` からの位置に同じ中身で
/// 入っているかを、両方を開き直して読み比べる（書き込みはしない。CODE-05）。
/// 退避を消してよいのは、これが `Ok(true)` を返したときだけ。
pub fn part_is_merged(main: &Path, part: &Path, start: u64) -> Result<bool, AudioError> {
    let open = |path: &Path| -> Result<JournalReader<io::BufReader<File>>, AudioError> {
        let file =
            File::open(path).map_err(|e| AudioError::io(tr!("audioJournal.partIsMerged"), &e))?;
        JournalReader::new(io::BufReader::new(file))
    };
    let mut part_reader = open(part)?;
    let main_reader = open(main)?;
    if part_reader.format() != main_reader.format() {
        return Ok(false);
    }
    let channels = usize::from(main_reader.format().channels);
    let mut cursor = ExistingPcmCursor::new(main_reader, channels);
    if cursor.consume(None, start).is_err() {
        return Ok(false);
    }
    while let Some(block) = part_reader.next_block()? {
        let frames = u64::try_from(block.len() / channels)
            .map_err(|_| AudioError::Format(tr!("audioJournal.mergePart6").into()))?;
        if cursor.consume(Some(&block), frames).is_err() {
            return Ok(false);
        }
    }
    Ok(!part_reader.has_damaged_tail())
}

/// Sequentially compares or skips frames from an existing main journal without
/// loading the complete recording into memory.
struct ExistingPcmCursor<R> {
    reader: JournalReader<R>,
    channels: usize,
    block: Vec<f32>,
    offset: usize,
    position: u64,
}

impl<R: Read> ExistingPcmCursor<R> {
    fn new(reader: JournalReader<R>, channels: usize) -> Self {
        Self {
            reader,
            channels,
            block: Vec::new(),
            offset: 0,
            position: 0,
        }
    }

    fn consume(&mut self, expected: Option<&[f32]>, frames: u64) -> Result<(), AudioError> {
        let sample_count = usize::try_from(frames)
            .ok()
            .and_then(|count| count.checked_mul(self.channels))
            .ok_or_else(|| AudioError::Format(tr!("audioJournal.mergePart8").into()))?;
        if expected.is_some_and(|samples| samples.len() != sample_count) {
            return Err(AudioError::Format(tr!("audioJournal.consume").into()));
        }

        let mut consumed = 0usize;
        while consumed < sample_count {
            if self.offset == self.block.len() {
                self.block = self
                    .reader
                    .next_block()?
                    .ok_or_else(|| AudioError::Format(tr!("audioJournal.consume2").into()))?;
                self.offset = 0;
            }
            let count = (sample_count - consumed).min(self.block.len() - self.offset);
            if let Some(expected) = expected {
                let actual = &self.block[self.offset..self.offset + count];
                let wanted = &expected[consumed..consumed + count];
                if actual
                    .iter()
                    .zip(wanted)
                    .any(|(left, right)| left.to_bits() != right.to_bits())
                {
                    return Err(AudioError::Format(tr!("audioJournal.consume3").into()));
                }
            }
            self.offset += count;
            consumed += count;
            self.position += (count / self.channels) as u64;
        }
        Ok(())
    }
}

impl<S: Storage> JournalWriter<S> {
    pub fn with_storage(
        mut storage: S,
        format: JournalFormat,
        created_ms: u64,
    ) -> Result<Self, AudioError> {
        if format.sample_rate == 0 || format.channels == 0 || format.channels > MAX_CHANNELS {
            return Err(AudioError::Format(tr!("audioJournal.withStorage").into()));
        }
        let header = encode_header(format, created_ms);
        storage
            .write_at(0, &header)
            .and_then(|()| storage.sync())
            .map_err(|e| AudioError::io(tr!("audioJournal.withStorage2"), &e))?;
        Ok(Self {
            storage,
            format,
            path: None,
            persisted_len: HEADER_LEN,
            persisted_frames: 0,
            pending: Vec::new(),
            failure: None,
        })
    }

    pub fn format(&self) -> JournalFormat {
        self.format
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    /// 取得した音声（インターリーブ）を受け取る。端数のフレームは捨てる。
    pub fn append(&mut self, interleaved: &[f32]) {
        let channels = usize::from(self.format.channels);
        let whole = interleaved.len() / channels * channels;
        self.pending.extend_from_slice(&interleaved[..whole]);
    }

    /// 永続化を確認した境界（フレーム数）。
    pub fn persisted_frames(&self) -> u64 {
        self.persisted_frames
    }

    pub(crate) fn pending_samples(&self) -> &[f32] {
        &self.pending
    }

    /// 取得済み境界（フレーム数）。
    pub fn captured_frames(&self) -> u64 {
        self.persisted_frames + self.pending_frames()
    }

    pub fn pending_frames(&self) -> u64 {
        (self.pending.len() / usize::from(self.format.channels)) as u64
    }

    /// Allocated bytes retained by the unsaved PCM buffer.
    pub fn pending_bytes(&self) -> usize {
        self.pending
            .capacity()
            .saturating_mul(std::mem::size_of::<f32>())
    }

    /// まだ永続化できていない音声（失敗時に別の場所へ退避するため）。
    pub fn pending(&self) -> &[f32] {
        &self.pending
    }

    /// まだ永続化していないサンプルを取り出す（別のジャーナルへ移すとき）。
    pub fn take_pending(&mut self) -> Vec<f32> {
        std::mem::take(&mut self.pending)
    }

    pub fn failure(&self) -> Option<&IoFailure> {
        self.failure.as_ref()
    }

    /// 溜まった音声を1ブロックとして書き、`fsync` する。成功すると永続化境界が進む。
    pub fn persist(&mut self) -> Result<u64, AudioError> {
        if self.pending.is_empty() {
            return Ok(self.persisted_frames);
        }
        let channels = usize::from(self.format.channels);
        let max = WRITE_BLOCK_FRAMES * channels;
        // Keep a cursor into pending rather than draining each block. Vec::drain shifts
        // the remaining PCM on every iteration, which becomes quadratic for large spills.
        let mut consumed = 0usize;
        while consumed < self.pending.len() {
            let take = (self.pending.len() - consumed).min(max);
            let end = consumed + take;
            let block = encode_block(
                &self.pending[consumed..end],
                channels,
                self.persisted_frames,
            );
            let written = self
                .storage
                .write_at(self.persisted_len, &block)
                .and_then(|()| self.storage.sync());
            if let Err(e) = written {
                // Keep the successfully persisted prefix consumed, but retain the failed
                // block and everything after it for a later retry.
                let repair = self.storage.truncate(self.persisted_len);
                self.pending.drain(..consumed);
                let failure = IoFailure::from_io(&e);
                self.failure = Some(failure.clone());
                let message = match repair {
                    Ok(()) => tr!("audioJournal.persist", e = e),
                    Err(truncate_error) => tr!(
                        "audioJournal.persist2",
                        e = e,
                        truncate_error = truncate_error
                    ),
                };
                return Err(AudioError::Io { failure, message });
            }
            self.persisted_len += block.len() as u64;
            self.persisted_frames += (take / channels) as u64;
            consumed = end;
        }
        self.pending.clear();
        // 書けない間に溜めた分の領域を、録音の終わりまで持ち続けない。普段の大きさまでは残し、
        // 毎回の確保し直しは避ける。
        self.pending.shrink_to(max);
        self.failure = None;
        Ok(self.persisted_frames)
    }

    /// 残りを永続化して閉じる。失敗しても取得済み音声は返す値から取り出せる。
    pub fn finish(mut self) -> Result<JournalSummary, Box<(AudioError, Self)>> {
        match self.persist() {
            Ok(frames) => Ok(JournalSummary {
                path: self.path.clone(),
                format: self.format,
                frames,
            }),
            Err(e) => Err(Box::new((e, self))),
        }
    }
}

/// 閉じたジャーナルの要約。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalSummary {
    pub path: Option<PathBuf>,
    pub format: JournalFormat,
    pub frames: u64,
}

/// 復旧の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recovered {
    pub format: JournalFormat,
    pub created_ms: u64,
    /// 完全なブロックに含まれるフレーム数（＝最後の永続化境界）。
    pub frames: u64,
    pub blocks: u64,
    /// 捨てた末尾のバイト数（書きかけ・破損）。
    pub discarded_bytes: u64,
}

/// ジャーナルを検査し、壊れた末尾を切り詰める（強制終了後の復旧, AT-002）。
pub fn recover(path: &Path) -> Result<Recovered, AudioError> {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(|e| AudioError::io(tr!("audioJournal.openAppend"), &e))?;
    let mut reader = JournalReader::new(&mut file)?;
    while reader.next_block()?.is_some() {}
    let (format, created_ms, frames, blocks, valid_len) = (
        reader.format,
        reader.created_ms,
        reader.frames,
        reader.blocks,
        reader.offset,
    );
    let total = file
        .metadata()
        .map_err(|e| AudioError::io(tr!("audioJournal.openAppend2"), &e))?
        .len();
    if total > valid_len {
        file.set_len(valid_len)
            .and_then(|()| file.sync_all())
            .map_err(|e| AudioError::io(tr!("audioJournal.recover"), &e))?;
    }
    Ok(Recovered {
        format,
        created_ms,
        frames,
        blocks,
        discarded_bytes: total.saturating_sub(valid_len),
    })
}

/// ジャーナルを先頭からブロック単位で読む（全量をメモリに載せない）。
#[derive(Debug)]
pub struct JournalReader<R> {
    inner: R,
    format: JournalFormat,
    created_ms: u64,
    offset: u64,
    frames: u64,
    blocks: u64,
    done: bool,
    damaged_tail: bool,
}

impl<R: Read> JournalReader<R> {
    pub fn new(mut inner: R) -> Result<Self, AudioError> {
        let mut header = [0u8; HEADER_SIZE];
        inner.read_exact(&mut header).map_err(|e| {
            if e.kind() == io::ErrorKind::UnexpectedEof {
                AudioError::Format(tr!("audioJournal.journalReaderNew").into())
            } else {
                AudioError::io(tr!("audioJournal.journalReaderNew2"), &e)
            }
        })?;
        let (format, created_ms) = decode_header(&header)?;
        Ok(Self {
            inner,
            format,
            created_ms,
            offset: HEADER_LEN,
            frames: 0,
            blocks: 0,
            done: false,
            damaged_tail: false,
        })
    }

    pub fn format(&self) -> JournalFormat {
        self.format
    }

    pub fn frames_read(&self) -> u64 {
        self.frames
    }

    /// Whether the stream ended because of malformed/truncated data rather than clean EOF.
    pub fn has_damaged_tail(&self) -> bool {
        self.damaged_tail
    }

    /// 次の完全なブロック（インターリーブ）。終わり・破損で `None`。
    pub fn next_block(&mut self) -> Result<Option<Vec<f32>>, AudioError> {
        if self.done {
            return Ok(None);
        }
        let block = self.read_block()?;
        if block.is_none() {
            self.done = true;
        }
        Ok(block)
    }

    fn read_block(&mut self) -> Result<Option<Vec<f32>>, AudioError> {
        let mut head = [0u8; BLOCK_HEADER_LEN];
        match self.inner.read(&mut head[..1]) {
            Ok(0) => return Ok(None),
            Ok(_) => {}
            Err(e) => return Err(AudioError::io(tr!("audioJournal.journalReaderNew2"), &e)),
        }
        if let Err(error) = self.inner.read_exact(&mut head[1..]) {
            if error.kind() == io::ErrorKind::UnexpectedEof {
                self.damaged_tail = true;
                return Ok(None);
            }
            return Err(AudioError::io(
                tr!("audioJournal.journalReaderNew2"),
                &error,
            ));
        }
        if &head[..4] != BLOCK_MAGIC {
            self.damaged_tail = true;
            return Ok(None);
        }
        let frames = u32::from_le_bytes(head[4..8].try_into().expect("4 bytes"));
        let first = u64::from_le_bytes(head[8..16].try_into().expect("8 bytes"));
        let crc = u32::from_le_bytes(head[16..20].try_into().expect("4 bytes"));
        if frames == 0 || frames > MAX_BLOCK_FRAMES || first != self.frames {
            self.damaged_tail = true;
            return Ok(None);
        }
        let Some(samples) = usize::try_from(frames)
            .ok()
            .and_then(|f| f.checked_mul(usize::from(self.format.channels)))
        else {
            self.damaged_tail = true;
            return Ok(None);
        };
        let Some(body_len) = samples.checked_mul(4) else {
            self.damaged_tail = true;
            return Ok(None);
        };
        if body_len > MAX_BLOCK_BYTES {
            self.damaged_tail = true;
            return Ok(None);
        }
        let mut body = vec![0u8; body_len];
        match self.inner.read_exact(&mut body) {
            Ok(()) => {}
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => {
                self.damaged_tail = true;
                return Ok(None);
            }
            Err(e) => return Err(AudioError::io(tr!("audioJournal.journalReaderNew2"), &e)),
        }
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(&head[4..16]);
        hasher.update(&body);
        if hasher.finalize() != crc {
            self.damaged_tail = true;
            return Ok(None);
        }
        self.offset += (BLOCK_HEADER_LEN + body.len()) as u64;
        self.frames += u64::from(frames);
        self.blocks += 1;
        Ok(Some(
            body.chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect(),
        ))
    }
}

/// ブロックの位置（本体の先頭オフセット）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct BlockIndex {
    pub offset: u64,
    pub first_frame: u64,
    pub frames: u32,
    pub crc: u32,
}

/// ブロックのヘッダーだけを読んで索引を作る（本体は読まない）。書きかけ・不整合の手前で止まる。
pub(crate) fn index_blocks(
    file: &mut File,
) -> Result<(JournalFormat, Vec<BlockIndex>), AudioError> {
    let io = |e: &io::Error| AudioError::io(tr!("audioJournal.journalReaderNew2"), e);
    let length = file.metadata().map_err(|e| io(&e))?.len();
    file.seek(SeekFrom::Start(0)).map_err(|e| io(&e))?;
    let mut header = [0u8; HEADER_SIZE];
    file.read_exact(&mut header)
        .map_err(|_| AudioError::Format(tr!("audioJournal.journalReaderNew").into()))?;
    let (format, _) = decode_header(&header)?;
    let frame_bytes = u64::from(format.channels) * 4;
    let mut blocks = Vec::new();
    let mut offset = HEADER_LEN;
    let mut next_frame = 0;
    let mut head = [0u8; BLOCK_HEADER_LEN];
    while offset + BLOCK_HEADER_LEN as u64 <= length {
        file.seek(SeekFrom::Start(offset)).map_err(|e| io(&e))?;
        match file.read_exact(&mut head) {
            Ok(()) if &head[..4] == BLOCK_MAGIC => {}
            Ok(()) => break,
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => break,
            Err(e) => return Err(io(&e)),
        }
        let frames = u32::from_le_bytes([head[4], head[5], head[6], head[7]]);
        let first_frame = u64::from_le_bytes(head[8..16].try_into().expect("8 バイト"));
        let crc = u32::from_le_bytes([head[16], head[17], head[18], head[19]]);
        let body = u64::from(frames)
            .checked_mul(frame_bytes)
            .ok_or_else(|| AudioError::Format(tr!("audioJournal.indexBlocks").into()))?;
        let body_offset = offset + BLOCK_HEADER_LEN as u64;
        if frames == 0
            || frames > MAX_BLOCK_FRAMES
            || body > MAX_BLOCK_BYTES as u64
            || first_frame != next_frame
            || body_offset.checked_add(body).is_none_or(|end| end > length)
        {
            break;
        }
        blocks.push(BlockIndex {
            offset: body_offset,
            first_frame,
            frames,
            crc,
        });
        next_frame += u64::from(frames);
        offset = body_offset + body;
    }
    Ok((format, blocks))
}

/// 索引したブロックの本体を読み、CRC を確かめる。
pub(crate) fn read_block_at(
    file: &mut File,
    block: &BlockIndex,
    format: JournalFormat,
) -> Result<Vec<f32>, AudioError> {
    let io = |e: &io::Error| AudioError::io(tr!("audioJournal.journalReaderNew2"), e);
    let len = usize::try_from(block.frames)
        .ok()
        .and_then(|frames| frames.checked_mul(usize::from(format.channels)))
        .and_then(|samples| samples.checked_mul(4))
        .filter(|len| *len <= MAX_BLOCK_BYTES)
        .ok_or_else(|| AudioError::Format(tr!("audioJournal.indexBlocks").into()))?;
    let mut body = vec![0u8; len];
    file.seek(SeekFrom::Start(block.offset))
        .map_err(|e| io(&e))?;
    file.read_exact(&mut body).map_err(|e| io(&e))?;
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&block.frames.to_le_bytes());
    hasher.update(&block.first_frame.to_le_bytes());
    hasher.update(&body);
    if hasher.finalize() != block.crc {
        return Err(AudioError::Format(tr!(
            "audioJournal.readBlockAt",
            first_frame = block.first_frame
        )));
    }
    Ok(body
        .chunks_exact(4)
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect())
}

fn encode_header(format: JournalFormat, created_ms: u64) -> [u8; HEADER_SIZE] {
    let mut h = [0u8; HEADER_SIZE];
    h[..8].copy_from_slice(MAGIC);
    h[8..10].copy_from_slice(&VERSION.to_le_bytes());
    h[10..12].copy_from_slice(&format.channels.to_le_bytes());
    h[12..16].copy_from_slice(&format.sample_rate.to_le_bytes());
    h[16..24].copy_from_slice(&created_ms.to_le_bytes());
    let crc = crc32fast::hash(&h[..28]);
    h[28..32].copy_from_slice(&crc.to_le_bytes());
    h
}

fn decode_header(h: &[u8; HEADER_SIZE]) -> Result<(JournalFormat, u64), AudioError> {
    let bad = |m: &str| AudioError::Format(tr!("audioJournal.decodeHeader", m = m));
    if &h[..8] != MAGIC {
        return Err(bad(tr!("audioJournal.decodeHeader2")));
    }
    let crc = u32::from_le_bytes([h[28], h[29], h[30], h[31]]);
    if crc32fast::hash(&h[..28]) != crc {
        return Err(bad(tr!("audioJournal.decodeHeader3")));
    }
    let version = u16::from_le_bytes([h[8], h[9]]);
    if version != VERSION {
        return Err(bad(tr!("audioJournal.decodeHeader4")));
    }
    let channels = u16::from_le_bytes([h[10], h[11]]);
    let sample_rate = u32::from_le_bytes([h[12], h[13], h[14], h[15]]);
    let created_ms = u64::from_le_bytes(
        h[16..24]
            .try_into()
            .map_err(|_| bad(tr!("audioJournal.decodeHeader5")))?,
    );
    if channels == 0 || channels > MAX_CHANNELS || sample_rate == 0 {
        return Err(bad(tr!("audioJournal.decodeHeader6")));
    }
    Ok((
        JournalFormat {
            sample_rate,
            channels,
        },
        created_ms,
    ))
}

fn encode_block(samples: &[f32], channels: usize, first_frame: u64) -> Vec<u8> {
    let frames = u32::try_from(samples.len() / channels).expect("ブロックの上限内");
    let mut block = Vec::with_capacity(BLOCK_HEADER_LEN + samples.len() * 4);
    block.extend_from_slice(BLOCK_MAGIC);
    block.extend_from_slice(&frames.to_le_bytes());
    block.extend_from_slice(&first_frame.to_le_bytes());
    block.extend_from_slice(&[0; 4]);
    for s in samples {
        block.extend_from_slice(&s.to_le_bytes());
    }
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&block[4..16]);
    hasher.update(&block[BLOCK_HEADER_LEN..]);
    let crc = hasher.finalize();
    block[16..20].copy_from_slice(&crc.to_le_bytes());
    block
}

/// 新しいファイルの作成をディレクトリにも反映する（Unix のみ意味がある）。
fn sync_parent(path: &Path) {
    #[cfg(unix)]
    if let Some(parent) = path.parent()
        && let Ok(dir) = File::open(if parent.as_os_str().is_empty() {
            Path::new(".")
        } else {
            parent
        })
    {
        let _ = dir.sync_all();
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
mod tests {
    use super::*;

    const STEREO_48K: JournalFormat = JournalFormat {
        sample_rate: 48_000,
        channels: 2,
    };

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("audio-journal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        let _ = std::fs::remove_file(&path);
        path
    }

    fn ramp(frames: usize, channels: usize, start: usize) -> Vec<f32> {
        (start * channels..(start + frames) * channels)
            .map(|i| i as f32 / 1000.0)
            .collect()
    }

    fn read_all(path: &Path) -> Vec<f32> {
        let mut reader = JournalReader::new(File::open(path).unwrap()).unwrap();
        let mut all = Vec::new();
        while let Some(block) = reader.next_block().unwrap() {
            all.extend(block);
        }
        all
    }

    #[test]
    fn persisted_audio_reads_back_in_order() {
        let path = temp("roundtrip.jrn");
        let mut w = JournalWriter::create(&path, STEREO_48K, 1).unwrap();
        w.append(&ramp(100, 2, 0));
        assert_eq!((w.captured_frames(), w.persisted_frames()), (100, 0));
        w.persist().unwrap();
        w.append(&ramp(50, 2, 100));
        w.append(&[9.0]); // 端数は捨てる
        let summary = w.finish().unwrap();
        assert_eq!(summary.frames, 150);
        assert_eq!(read_all(&path), ramp(150, 2, 0));
        // 既存のファイルは上書きしない。
        assert!(JournalWriter::create(&path, STEREO_48K, 1).is_err());
    }

    /// 書けない間に溜めた音声の領域は、書けた後に手放す。
    #[test]
    fn memory_kept_for_unsaved_audio_is_released_once_it_is_written() {
        let path = temp("release.jrn");
        let mut w = JournalWriter::create(&path, STEREO_48K, 1).unwrap();
        let normal = WRITE_BLOCK_FRAMES * 2 * size_of::<f32>();
        w.append(&ramp(WRITE_BLOCK_FRAMES * 5, 2, 0));
        assert!(w.pending_bytes() >= normal * 5);
        w.persist().unwrap();
        assert!(w.pending_bytes() <= normal, "{}", w.pending_bytes());
        w.append(&ramp(10, 2, WRITE_BLOCK_FRAMES * 5));
        w.finish().unwrap();
        assert_eq!(read_all(&path), ramp(WRITE_BLOCK_FRAMES * 5 + 10, 2, 0));
    }

    #[test]
    fn failed_header_initialization_removes_exclusively_created_file() {
        let path = temp("failed-header-init.jrn");
        let invalid_format = JournalFormat {
            sample_rate: 0,
            channels: 1,
        };
        assert!(JournalWriter::create(&path, invalid_format, 0).is_err());
        assert!(
            !path.exists(),
            "failed initialization must not leave a create_new path that blocks retries"
        );
    }

    #[test]
    fn recovery_drops_a_torn_tail() {
        let path = temp("torn.jrn");
        let mut w = JournalWriter::create(&path, STEREO_48K, 7).unwrap();
        w.append(&ramp(80, 2, 0));
        w.persist().unwrap();
        w.append(&ramp(40, 2, 80));
        w.persist().unwrap();
        drop(w);
        // 強制終了で 3 つ目のブロックが途中まで書かれた状態を作る。
        let full = std::fs::metadata(&path).unwrap().len();
        let block = encode_block(&ramp(30, 2, 120), 2, 120);
        let mut f = OpenOptions::new().append(true).open(&path).unwrap();
        f.write_all(&block[..block.len() / 2]).unwrap();
        drop(f);

        let recovered = recover(&path).unwrap();
        assert_eq!(recovered.frames, 120);
        assert_eq!(recovered.blocks, 2);
        assert_eq!(recovered.created_ms, 7);
        assert_eq!(recovered.discarded_bytes, (block.len() / 2) as u64);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), full);
        assert_eq!(read_all(&path), ramp(120, 2, 0));
    }

    #[test]
    fn recovery_stops_at_a_corrupt_block() {
        let path = temp("corrupt.jrn");
        let mut w = JournalWriter::create(&path, STEREO_48K, 0).unwrap();
        for i in 0..3 {
            w.append(&ramp(10, 2, i * 10));
            w.persist().unwrap();
        }
        drop(w);
        // 2 つ目のブロックの本体を 1 バイト壊す。
        let mut bytes = std::fs::read(&path).unwrap();
        let block_len = BLOCK_HEADER_LEN + 10 * 2 * 4;
        bytes[HEADER_SIZE + block_len + BLOCK_HEADER_LEN + 3] ^= 0xff;
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(recover(&path).unwrap().frames, 10);
    }

    #[test]
    fn journal_reader_propagates_non_eof_io_errors() {
        struct FailAfterHeader(std::io::Cursor<Vec<u8>>);
        impl Read for FailAfterHeader {
            fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
                if self.0.position() >= HEADER_LEN {
                    return Err(io::Error::other("injected read failure"));
                }
                self.0.read(out)
            }
        }
        let header = encode_header(STEREO_48K, 0).to_vec();
        let mut reader = JournalReader::new(FailAfterHeader(std::io::Cursor::new(header))).unwrap();
        assert!(matches!(reader.next_block(), Err(AudioError::Io { .. })));
    }

    #[test]
    fn journal_header_rejects_excessive_channel_count() {
        let mut header = encode_header(STEREO_48K, 0);
        header[10..12].copy_from_slice(&u16::MAX.to_le_bytes());
        let crc = crc32fast::hash(&header[..28]);
        header[28..32].copy_from_slice(&crc.to_le_bytes());
        assert!(matches!(decode_header(&header), Err(AudioError::Format(_))));
    }

    #[test]
    fn not_a_journal_is_rejected() {
        let path = temp("other.bin");
        std::fs::write(&path, [0u8; 64]).unwrap();
        assert!(matches!(recover(&path), Err(AudioError::Format(_))));
    }

    /// 指定回数だけ書き込みに失敗する記憶域。
    #[derive(Default)]
    struct Flaky {
        bytes: Vec<u8>,
        fail_writes: usize,
    }

    impl Storage for Flaky {
        fn write_at(&mut self, offset: u64, bytes: &[u8]) -> io::Result<()> {
            let offset = offset as usize;
            if self.fail_writes > 0 {
                self.fail_writes -= 1;
                // 一部だけ書けたところで満杯になる。
                self.bytes.truncate(offset);
                self.bytes.extend_from_slice(&bytes[..bytes.len() / 3]);
                return Err(io::Error::from(io::ErrorKind::StorageFull));
            }
            self.bytes.truncate(offset);
            self.bytes.extend_from_slice(bytes);
            Ok(())
        }
        fn sync(&mut self) -> io::Result<()> {
            Ok(())
        }
        fn truncate(&mut self, len: u64) -> io::Result<()> {
            self.bytes.truncate(len as usize);
            Ok(())
        }
    }

    #[test]
    fn truncate_failure_is_reported_and_pending_audio_can_be_retried() {
        struct FailWriteAndTruncateOnce {
            bytes: Vec<u8>,
            fail_write: bool,
            fail_truncate: bool,
        }
        impl Storage for FailWriteAndTruncateOnce {
            fn write_at(&mut self, offset: u64, bytes: &[u8]) -> io::Result<()> {
                let offset = usize::try_from(offset).unwrap();
                self.bytes.truncate(offset);
                if std::mem::take(&mut self.fail_write) {
                    self.bytes.extend_from_slice(&bytes[..bytes.len() / 3]);
                    return Err(io::Error::from(io::ErrorKind::StorageFull));
                }
                self.bytes.extend_from_slice(bytes);
                Ok(())
            }
            fn sync(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn truncate(&mut self, len: u64) -> io::Result<()> {
                if std::mem::take(&mut self.fail_truncate) {
                    return Err(io::Error::other("injected truncate failure"));
                }
                self.bytes.truncate(usize::try_from(len).unwrap());
                Ok(())
            }
        }

        let samples = ramp(64, 2, 0);
        let mut writer = JournalWriter::with_storage(
            FailWriteAndTruncateOnce {
                bytes: Vec::new(),
                fail_write: false,
                fail_truncate: false,
            },
            STEREO_48K,
            0,
        )
        .unwrap();
        writer.storage.fail_write = true;
        writer.storage.fail_truncate = true;
        writer.append(&samples);
        let error = writer.persist().unwrap_err();
        assert!(
            error.to_string().contains("切り詰めにも失敗"),
            "both the write and repair failures must be visible: {error}"
        );
        assert_eq!(writer.persisted_frames(), 0);
        assert_eq!(writer.pending(), samples);
        writer.persist().unwrap();

        let mut reader = JournalReader::new(&writer.storage.bytes[..]).unwrap();
        assert_eq!(reader.next_block().unwrap().unwrap(), samples);
        assert!(reader.next_block().unwrap().is_none());
    }

    #[test]
    fn multi_block_persist_compacts_once_and_retains_only_unwritten_suffix() {
        struct FailSecondWrite {
            bytes: Vec<u8>,
            writes: usize,
        }
        impl Storage for FailSecondWrite {
            fn write_at(&mut self, offset: u64, bytes: &[u8]) -> io::Result<()> {
                self.writes += 1;
                let offset = offset as usize;
                self.bytes.truncate(offset);
                if self.writes == 3 {
                    self.bytes.extend_from_slice(&bytes[..bytes.len() / 3]);
                    return Err(io::Error::from(io::ErrorKind::StorageFull));
                }
                self.bytes.extend_from_slice(bytes);
                Ok(())
            }
            fn sync(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn truncate(&mut self, len: u64) -> io::Result<()> {
                self.bytes.truncate(len as usize);
                Ok(())
            }
        }

        let frames = WRITE_BLOCK_FRAMES + 10;
        let samples = ramp(frames, 2, 0);
        let mut writer = JournalWriter::with_storage(
            FailSecondWrite {
                bytes: Vec::new(),
                writes: 0,
            },
            STEREO_48K,
            0,
        )
        .unwrap();
        writer.append(&samples);
        assert!(writer.persist().is_err());
        assert_eq!(
            writer.persisted_frames(),
            u64::try_from(WRITE_BLOCK_FRAMES).unwrap()
        );
        assert_eq!(
            writer.pending(),
            &samples[WRITE_BLOCK_FRAMES * 2..],
            "the committed prefix is removed once and only the failed suffix remains"
        );
        writer.persist().unwrap();
        assert_eq!(writer.persisted_frames(), u64::try_from(frames).unwrap());
        let mut reader = JournalReader::new(&writer.storage.bytes[..]).unwrap();
        let mut restored = Vec::new();
        while let Some(block) = reader.next_block().unwrap() {
            restored.extend(block);
        }
        assert_eq!(restored, samples);
    }

    #[test]
    fn sync_failure_keeps_audio_and_retries_without_advancing_durability() {
        struct FailSyncOnce {
            bytes: Vec<u8>,
            fail_sync: bool,
        }
        impl Storage for FailSyncOnce {
            fn write_at(&mut self, offset: u64, bytes: &[u8]) -> io::Result<()> {
                let offset = usize::try_from(offset).unwrap();
                self.bytes.truncate(offset);
                self.bytes.extend_from_slice(bytes);
                Ok(())
            }
            fn sync(&mut self) -> io::Result<()> {
                if std::mem::take(&mut self.fail_sync) {
                    Err(io::Error::other("injected fsync failure"))
                } else {
                    Ok(())
                }
            }
            fn truncate(&mut self, len: u64) -> io::Result<()> {
                self.bytes.truncate(usize::try_from(len).unwrap());
                Ok(())
            }
        }

        let mut writer = JournalWriter::with_storage(
            FailSyncOnce {
                bytes: Vec::new(),
                fail_sync: false,
            },
            STEREO_48K,
            0,
        )
        .unwrap();
        let samples = ramp(32, 2, 0);
        writer.append(&samples);
        writer.storage.fail_sync = true;

        assert!(
            writer.persist().is_err(),
            "a failed fsync must not advance the durable boundary"
        );
        assert_eq!(writer.persisted_frames(), 0);
        assert_eq!(writer.captured_frames(), 32);
        assert_eq!(writer.pending(), samples);
        assert_eq!(writer.storage.bytes.len() as u64, HEADER_LEN);

        writer.persist().unwrap();
        assert_eq!(writer.persisted_frames(), 32);
        let mut reader = JournalReader::new(&writer.storage.bytes[..]).unwrap();
        assert_eq!(reader.next_block().unwrap().unwrap(), samples);
        assert!(reader.next_block().unwrap().is_none());
    }

    #[test]
    fn failed_truncate_keeps_pending_audio_and_retry_replaces_partial_tail() {
        struct FailWriteAndTruncateOnce {
            bytes: Vec<u8>,
            fail_write: bool,
            fail_truncate: bool,
        }
        impl Storage for FailWriteAndTruncateOnce {
            fn write_at(&mut self, offset: u64, bytes: &[u8]) -> io::Result<()> {
                let offset = usize::try_from(offset).unwrap();
                self.bytes.truncate(offset);
                if std::mem::take(&mut self.fail_write) {
                    self.bytes.extend_from_slice(&bytes[..bytes.len() / 2]);
                    return Err(io::Error::from(io::ErrorKind::StorageFull));
                }
                self.bytes.extend_from_slice(bytes);
                Ok(())
            }
            fn sync(&mut self) -> io::Result<()> {
                Ok(())
            }
            fn truncate(&mut self, len: u64) -> io::Result<()> {
                if std::mem::take(&mut self.fail_truncate) {
                    return Err(io::Error::other("injected truncate failure"));
                }
                self.bytes.truncate(usize::try_from(len).unwrap());
                Ok(())
            }
        }

        let mut writer = JournalWriter::with_storage(
            FailWriteAndTruncateOnce {
                bytes: Vec::new(),
                fail_write: false,
                fail_truncate: false,
            },
            STEREO_48K,
            0,
        )
        .unwrap();
        let samples = ramp(64, 2, 0);
        writer.append(&samples);
        writer.storage.fail_write = true;
        writer.storage.fail_truncate = true;

        assert!(writer.persist().is_err());
        assert_eq!(writer.persisted_frames(), 0);
        assert_eq!(writer.pending(), samples);
        assert!(writer.storage.bytes.len() > HEADER_LEN as usize);

        // write_at starts at the durable boundary and overwrites the partial tail.
        writer.persist().unwrap();
        assert_eq!(writer.persisted_frames(), 64);
        let mut reader = JournalReader::new(&writer.storage.bytes[..]).unwrap();
        assert_eq!(reader.next_block().unwrap().unwrap(), samples);
        assert!(reader.next_block().unwrap().is_none());
    }

    #[test]
    fn disk_full_keeps_captured_audio_and_retries() {
        let mut w = JournalWriter::with_storage(Flaky::default(), STEREO_48K, 0).unwrap();
        w.append(&ramp(10, 2, 0));
        w.persist().unwrap();
        w.storage.fail_writes = 1;
        w.append(&ramp(10, 2, 10));
        let err = w.persist().unwrap_err();
        assert!(matches!(
            err,
            AudioError::Io {
                failure: IoFailure::StorageFull,
                ..
            }
        ));
        // 永続化境界は進まず、取得済みの音声は残る。書きかけは切り詰められる。
        assert_eq!((w.persisted_frames(), w.captured_frames()), (10, 20));
        assert_eq!(w.failure(), Some(&IoFailure::StorageFull));
        assert_eq!(w.storage.bytes.len() as u64, w.persisted_len);
        // 空きができれば続きから書ける。
        w.append(&ramp(5, 2, 20));
        w.persist().unwrap();
        assert_eq!(w.persisted_frames(), 25);
        assert_eq!(w.failure(), None);
        let mut reader = JournalReader::new(&w.storage.bytes[..]).unwrap();
        let mut all = Vec::new();
        while let Some(b) = reader.next_block().unwrap() {
            all.extend(b);
        }
        assert_eq!(all, ramp(25, 2, 0));
    }

    #[test]
    fn damaged_emergency_tail_is_preserved_and_valid_prefix_can_be_retried() {
        let main_path = temp("merge-damaged-main.jrn");
        let part_path = temp("merge-damaged-part.jrn");
        let mut main = JournalWriter::create(&main_path, STEREO_48K, 0).unwrap();
        main.append(&ramp(10, 2, 0));
        main.finish().unwrap();

        let mut part = JournalWriter::create(&part_path, STEREO_48K, 0).unwrap();
        part.append(&ramp(5, 2, 10));
        part.finish().unwrap();
        let mut bytes = std::fs::read(&part_path).unwrap();
        bytes.extend_from_slice(b"BLK1\x10");
        std::fs::write(&part_path, bytes).unwrap();

        let mut main = JournalWriter::open_append(&main_path).unwrap();
        assert!(merge_part(&mut main, &part_path, 10).is_err());
        // The complete prefix is already committed; the damaged suffix remains in
        // the source part and is reported by startup inspection.
        assert_eq!(main.persisted_frames(), 15);
        assert!(part_path.exists());

        // Startup inspection reports and trims the damaged tail, retaining the
        // valid prefix for a later idempotent merge.
        let recovered = recover(&part_path).unwrap();
        assert!(recovered.discarded_bytes > 0);
        merge_part(&mut main, &part_path, 10).unwrap();
        assert_eq!(main.persisted_frames(), 15);
        assert_eq!(read_all(&main_path), ramp(15, 2, 0));
        let _ = std::fs::remove_file(main_path);
        let _ = std::fs::remove_file(part_path);
    }

    #[test]
    fn conflicting_overlap_is_rejected_without_modifying_main() {
        let main_path = temp("merge-conflict-main.jrn");
        let part_path = temp("merge-conflict-part.jrn");
        let mut main = JournalWriter::create(&main_path, STEREO_48K, 1).unwrap();
        main.append(&ramp(20, 2, 0));
        main.finish().unwrap();

        let mut conflicting_part = JournalWriter::create(&part_path, STEREO_48K, 1).unwrap();
        conflicting_part.append(&[123.0; 10 * 2]);
        conflicting_part.finish().unwrap();

        let mut main = JournalWriter::open_append(&main_path).unwrap();
        assert!(merge_part(&mut main, &part_path, 10).is_err());
        assert_eq!(main.persisted_frames(), 20);
        assert_eq!(read_all(&main_path), ramp(20, 2, 0));

        let _ = std::fs::remove_file(main_path);
        let _ = std::fs::remove_file(part_path);
    }

    #[test]
    fn overlap_verification_handles_existing_prefix_and_multiple_spill_blocks() {
        let main_path = temp("merge-overlap-main.jrn");
        let part_path = temp("merge-overlap-part.jrn");
        let existing_frames = WRITE_BLOCK_FRAMES - 5;
        let part_frames = WRITE_BLOCK_FRAMES + 10;

        let mut main = JournalWriter::create(&main_path, STEREO_48K, 1).unwrap();
        main.append(&ramp(existing_frames, 2, 0));
        main.finish().unwrap();

        let mut part = JournalWriter::create(&part_path, STEREO_48K, 1).unwrap();
        part.append(&ramp(part_frames, 2, 0));
        part.finish().unwrap();

        let mut main = JournalWriter::open_append(&main_path).unwrap();
        merge_part(&mut main, &part_path, 0).unwrap();

        assert_eq!(main.persisted_frames(), part_frames as u64);
        assert_eq!(read_all(&main_path), ramp(part_frames, 2, 0));
        let _ = std::fs::remove_file(main_path);
        let _ = std::fs::remove_file(part_path);
    }

    #[test]
    fn part_is_merged_once_even_when_repeated() {
        let main_path = temp("merge-main.jrn");
        let part_path = temp("merge-part.jrn");
        let mut main = JournalWriter::create(&main_path, STEREO_48K, 1).unwrap();
        main.append(&ramp(10, 2, 0));
        main.persist().unwrap();
        let mut part = JournalWriter::create(&part_path, STEREO_48K, 1).unwrap();
        part.append(&ramp(5, 2, 10));
        part.persist().unwrap();
        part.append(&ramp(5, 2, 15));
        part.finish().unwrap();
        merge_part(&mut main, &part_path, 10).unwrap();
        // もう一度でも二重にならない。
        merge_part(&mut main, &part_path, 10).unwrap();
        assert_eq!(main.persisted_frames(), 20);
        drop(main);
        // 異常終了の後: 開き直して続きを書ける。
        let mut again = JournalWriter::open_append(&main_path).unwrap();
        merge_part(&mut again, &part_path, 10).unwrap();
        assert_eq!(again.persisted_frames(), 20);
        again.append(&ramp(2, 2, 20));
        again.finish().unwrap();
        let mut reader = JournalReader::new(std::fs::File::open(&main_path).unwrap()).unwrap();
        let mut all = Vec::new();
        while let Some(b) = reader.next_block().unwrap() {
            all.extend(b);
        }
        assert_eq!(all, ramp(22, 2, 0));
        // 続いていない退避は統合しない。
        let mut main = JournalWriter::open_append(&main_path).unwrap();
        assert!(merge_part(&mut main, &part_path, 30).is_err());
    }

    /// CODE-05 の故障の種類。
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Fault {
        /// 何も書けずに失敗。
        Write,
        /// ブロックの途中まで書けて失敗（満杯）。
        PartialWrite,
        /// 書けたが `fsync` に失敗。
        Sync,
        /// 書きかけの切り詰めに失敗。
        Truncate,
    }

    /// 実ファイルに書き、決めた呼び出しで故障を起こす記憶域。
    /// `plan` は（故障, その種類の操作の何回目か。1 から）。
    struct Scripted {
        file: File,
        plan: Vec<(Fault, usize)>,
        writes: usize,
        syncs: usize,
        truncates: usize,
    }

    impl Scripted {
        fn fault(&self, kinds: &[Fault], nth: usize) -> Option<Fault> {
            self.plan
                .iter()
                .find(|(fault, at)| kinds.contains(fault) && *at == nth)
                .map(|(fault, _)| *fault)
        }
    }

    impl Storage for Scripted {
        fn write_at(&mut self, offset: u64, bytes: &[u8]) -> io::Result<()> {
            self.writes += 1;
            match self.fault(&[Fault::Write, Fault::PartialWrite], self.writes) {
                Some(Fault::Write) => Err(io::Error::other("write failed")),
                Some(_) => {
                    Storage::write_at(&mut self.file, offset, &bytes[..bytes.len() / 2])?;
                    Err(io::Error::from(io::ErrorKind::StorageFull))
                }
                None => Storage::write_at(&mut self.file, offset, bytes),
            }
        }
        fn sync(&mut self) -> io::Result<()> {
            self.syncs += 1;
            if self.fault(&[Fault::Sync], self.syncs).is_some() {
                return Err(io::Error::other("sync failed"));
            }
            self.file.sync_data()
        }
        fn truncate(&mut self, len: u64) -> io::Result<()> {
            self.truncates += 1;
            if self.fault(&[Fault::Truncate], self.truncates).is_some() {
                return Err(io::Error::other("truncate failed"));
            }
            self.file.set_len(len)
        }
    }

    /// 強制終了した直後にディスクから読み戻せる音声（完全なブロックだけ。壊れた末尾は捨てる）。
    fn durable(path: &Path) -> Vec<f32> {
        let mut reader = JournalReader::new(File::open(path).unwrap()).unwrap();
        let mut all = Vec::new();
        while let Some(block) = reader.next_block().unwrap() {
            all.extend(block);
        }
        all
    }

    /// CODE-05: 永続化の境界（書き込み・途中までの書き込み・fsync・切り詰め）の失敗と、
    /// その連続・組み合わせ。受け取った全フレームについて、いつ止まっても
    /// - ディスクから読める音声は受け取った音声の先頭部分（壊れた・書きかけを採らない）、
    /// - 永続化済みと保持中（未保存）を合わせると、受け取った音声の全部（欠落・重複なし）、
    /// - 失敗した永続化を成功扱いしない（永続化済みのフレーム数が進まない）、
    /// - 再試行で、受け取った音声が欠落・重複・順序の逆転なく全て書ける。
    #[test]
    fn persistence_failure_matrix_never_loses_or_duplicates_pcm() {
        use Fault::{PartialWrite, Sync, Truncate, Write};
        let frames = WRITE_BLOCK_FRAMES * 2 + 7;
        let plans: &[&[(Fault, usize)]] = &[
            &[(Write, 1)],
            &[(PartialWrite, 1)],
            &[(Sync, 1)],
            &[(Write, 1), (Truncate, 1)],
            &[(PartialWrite, 1), (Truncate, 1)],
            &[(Sync, 1), (Truncate, 1)],
            // 2 回続けて失敗する（再試行も失敗する）。
            &[(Write, 1), (Write, 2)],
            &[
                (PartialWrite, 1),
                (PartialWrite, 2),
                (Truncate, 1),
                (Truncate, 2),
            ],
            &[(Sync, 1), (Write, 2), (Truncate, 2)],
            // 1 回の永続化の 2 ブロック目・3 ブロック目で失敗する（先頭のブロックは書けている）。
            &[(Write, 2)],
            &[(PartialWrite, 3), (Truncate, 1)],
            &[(Sync, 2), (Sync, 3)],
        ];
        for (n, plan) in plans.iter().enumerate() {
            for channels in [1u16, 2] {
                let path = temp(&format!("matrix-{n}-{channels}.jrn"));
                let format = JournalFormat {
                    sample_rate: 16_000,
                    channels,
                };
                // ヘッダーを書いてから、故障を仕掛けた記憶域に差し替える。
                let header = JournalWriter::create(&path, format, 0).unwrap();
                let persisted_len = header.persisted_len;
                drop(header);
                let file = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(&path)
                    .unwrap();
                let mut writer = JournalWriter {
                    storage: Scripted {
                        file,
                        plan: plan.to_vec(),
                        writes: 0,
                        syncs: 0,
                        truncates: 0,
                    },
                    format,
                    path: Some(path.clone()),
                    persisted_len,
                    persisted_frames: 0,
                    pending: Vec::new(),
                    failure: None,
                };
                let channels = usize::from(channels);
                let first = ramp(frames, channels, 0);
                let second = ramp(frames / 3, channels, frames);
                let all: Vec<f32> = first.iter().chain(&second).copied().collect();
                writer.append(&first);
                let mut received = first.len();
                let mut failures = 0;
                for attempt in 0..6 {
                    if attempt == 2 {
                        // 失敗の後も録音は続く（後から来た音声も同じ順で保持する）。
                        writer.append(&second);
                        received = all.len();
                    }
                    let before = writer.persisted_frames();
                    let result = writer.persist();
                    if result.is_err() {
                        failures += 1;
                        assert!(writer.failure().is_some(), "{plan:?}: 失敗を記録する");
                    }
                    let persisted = usize::try_from(writer.persisted_frames()).unwrap() * channels;
                    assert!(persisted >= usize::try_from(before).unwrap() * channels);
                    // 永続化済み + 保持中 = 受け取った全部（順序どおり）。
                    let mut kept = all[..persisted].to_vec();
                    kept.extend_from_slice(writer.pending());
                    assert_eq!(
                        kept,
                        all[..received],
                        "{plan:?}: 欠落・重複（試行 {attempt}）"
                    );
                    // 強制終了したとして読めるのは、受け取った音声の先頭部分だけで、
                    // 永続化済みと言った分は必ず読める。
                    let on_disk = durable(&path);
                    assert!(on_disk.len() >= persisted, "{plan:?}: 永続化済みが読めない");
                    assert_eq!(
                        on_disk,
                        all[..on_disk.len()],
                        "{plan:?}: 壊れた音声を採った"
                    );
                    if result.is_ok() && attempt >= 2 {
                        break;
                    }
                }
                assert!(failures >= 1, "{plan:?}: 故障が起きていない");
                let summary = writer.finish().expect("再試行で書ける");
                assert_eq!(summary.frames, u64::try_from(all.len() / channels).unwrap());
                assert_eq!(durable(&path), all, "{plan:?}: 最終的な中身");
                assert_eq!(recover(&path).unwrap().frames, summary.frames);
            }
        }
    }

    /// CODE-05: 退避の統合の途中（録音ファイルへの書き込み・fsync）で失敗しても、退避は
    /// 残り、再試行で欠落・重複なく統合できる。統合の途中までの音声は照合して飛ばす。
    #[test]
    fn merge_failure_keeps_the_part_and_retry_is_exact() {
        use Fault::{PartialWrite, Sync, Truncate, Write};
        let plans: &[&[(Fault, usize)]] = &[
            &[(Write, 1)],
            &[(Write, 2)],
            &[(PartialWrite, 2), (Truncate, 1)],
            &[(Sync, 3)],
            &[(Write, 2), (Write, 3)],
        ];
        for (n, plan) in plans.iter().enumerate() {
            let format = JournalFormat {
                sample_rate: 16_000,
                channels: 1,
            };
            let main_path = temp(&format!("merge-main-{n}.jrn"));
            let part_path = temp(&format!("merge-part-{n}.jrn"));
            let head = ramp(100, 1, 0);
            let tail = ramp(WRITE_BLOCK_FRAMES * 2 + 5, 1, 100);
            let mut main = JournalWriter::create(&main_path, format, 0).unwrap();
            main.append(&head);
            main.finish().unwrap();
            // 退避は複数ブロック（統合も複数回の書き込みになる）。
            let mut part = JournalWriter::create(&part_path, format, 0).unwrap();
            for chunk in tail.chunks(WRITE_BLOCK_FRAMES / 2) {
                part.append(chunk);
                part.persist().unwrap();
            }
            part.finish().unwrap();
            let part_bytes = std::fs::read(&part_path).unwrap();

            let open = |plan: Vec<(Fault, usize)>| {
                let plain = JournalWriter::open_append(&main_path).unwrap();
                JournalWriter {
                    storage: Scripted {
                        file: OpenOptions::new()
                            .read(true)
                            .write(true)
                            .open(&main_path)
                            .unwrap(),
                        plan,
                        writes: 0,
                        syncs: 0,
                        truncates: 0,
                    },
                    format,
                    path: Some(main_path.clone()),
                    persisted_len: plain.persisted_len,
                    persisted_frames: plain.persisted_frames,
                    pending: Vec::new(),
                    failure: None,
                }
            };
            let mut failures = 0;
            for _ in 0..4 {
                let mut writer = open(if failures == 0 {
                    plan.to_vec()
                } else {
                    Vec::new()
                });
                match merge_part(&mut writer, &part_path, 100) {
                    Ok(()) => break,
                    Err(_) => failures += 1,
                }
                // 失敗しても退避はそのまま（統合は退避を消さない）。録音ファイルは
                // 元の音声に続く退避の先頭部分。
                assert_eq!(std::fs::read(&part_path).unwrap(), part_bytes, "{plan:?}");
                let on_disk = durable(&main_path);
                let expected: Vec<f32> = head.iter().chain(&tail).copied().collect();
                assert_eq!(on_disk, expected[..on_disk.len()], "{plan:?}");
                assert!(on_disk.len() >= head.len(), "{plan:?}: 元の音声を失った");
                if on_disk.len() < head.len() + tail.len() {
                    // 途中までしか入っていない退避は「統合済み」と判定しない（消させない）。
                    assert!(
                        !part_is_merged(&main_path, &part_path, 100).unwrap(),
                        "{plan:?}"
                    );
                }
            }
            assert!(failures >= 1, "{plan:?}: 故障が起きていない");
            let expected: Vec<f32> = head.iter().chain(&tail).copied().collect();
            assert_eq!(durable(&main_path), expected, "{plan:?}: 統合後の中身");
            assert!(part_is_merged(&main_path, &part_path, 100).unwrap());
            // 位置がずれた・中身が違う退避は統合済みとみなさない。
            assert!(!part_is_merged(&main_path, &part_path, 99).unwrap());
            assert!(!part_is_merged(&main_path, &part_path, 101).unwrap());
            // もう一度統合しても何も足さない（冪等）。
            let mut writer = JournalWriter::open_append(&main_path).unwrap();
            merge_part(&mut writer, &part_path, 100).unwrap();
            assert_eq!(durable(&main_path), expected, "{plan:?}: 二重統合");
        }
    }
}
