//! .vdoc の原子的保存（4.5, 16.9, 16.34.16）。
//!
//! 1. 保存先が開いたときから外部で変わっていないことを確かめる（変わっていれば上書きしない）。
//! 2. 同じフォルダに一時ファイルを新規作成し、音声（無圧縮）・JSON（Deflate）・Manifest を書く。
//! 3. ディスクへ書き出し（fsync）、一時ファイルを読み直して読み込みと同じ検査をすべて行い、
//!    書いた文書と読み直した文書が一致することを確かめる。
//! 4. 一時ファイルを保存先の名前へ置き換える（rename。フォルダも fsync）。
//!
//! rename 前の失敗では保存先を変えない。rename 後にフォルダ同期が失敗した場合は、
//! 保存内容とアプリ状態を一致させたうえで永続化の不確実性を警告する。
//! Windows で権限のないプロセスがフォルダを同期できないときは、ファイル本体の
//! fsync と rename までを成功とし、毎回の警告にはしない。
//! 失敗した一時ファイルは消す（中身はメモリ上の文書と
//! 元のファイルから作ったもので、それらは残っている）。元の .vdoc・録音ジャーナル・
//! 取り込んだ音声は消さない。

use messages::tr;
use std::collections::{BTreeMap, HashSet};
use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use audio::{AudioError, AudioReader, AudioSource};
use domain::{SampleRange, TranscriptDocument};
use serde::Serialize;
use sha2::{Digest, Sha256};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive};

use crate::Speaker;
use crate::convert::{
    alignment_file, chunks_file, lineage_file, same_files, speakers_file, transcript_file,
};
use crate::encode::Clamped;
use crate::error::{VdocError, VdocErrorKind, VdocResult, fail};
use crate::flac::Encoded;
use crate::history::{self, DOCUMENT_FILES, History, REVISIONS, RevisionPlan, blob_name};
use crate::limits::Limits;
use crate::model::{
    ALIGNMENT, AppStamp, AudioMeta, CHUNKS, Compression, FORMAT_MAJOR, FORMAT_MINOR, FORMAT_NAME,
    LINEAGE, MANIFEST, Manifest, ManifestEntry, PROJECT, ProjectFile, ProjectMeta, SPEAKERS,
    TRANSCRIPT,
};
use crate::progress::{self, ProgressStage};
use crate::read::{FileStamp, OpenedProject, Preserved, hex, open_with_limits};
use crate::time::now_iso8601;
use crate::{TEMP_PREFIX, audio_entry_name};

/// 入れる音声。
#[derive(Debug, Clone)]
pub enum AudioPayload {
    /// 原本（取り込んだファイル、または開いている .vdoc 内の音声）をバイト列のまま入れる。
    Original {
        source: AudioSource,
        /// 形式の拡張子（`audio/original.<ext>`）。
        extension: String,
        sample_rate: u32,
        channels: u16,
        frames: u64,
        original_name: Option<String>,
    },
    /// 取り込んだばかりのファイル。動画なら音声だけを取り出して入れ、ほかは [`Self::Original`] と同じ。
    Imported {
        source: AudioSource,
        extension: String,
        sample_rate: u32,
        channels: u16,
        frames: u64,
        original_name: Option<String>,
    },
    /// 録音（ジャーナル）を 16 bit の FLAC にして入れる。表せない音なら 32 bit float の WAV にする。
    Recording { source: AudioSource },
    /// 音声の `keep` だけを、録音と同じ形式で入れる（前後の切り取り）。範囲の外の音はどこにも残さない。
    Trimmed {
        source: AudioSource,
        keep: SampleRange,
        original_name: Option<String>,
    },
}

/// 保存する内容（保存開始の時点で固定した不変の写し, AT-011）。
#[derive(Debug, Clone)]
pub struct ProjectSnapshot {
    pub meta: ProjectMeta,
    pub document: TranscriptDocument,
    pub speakers: Vec<Speaker>,
    pub audio: Option<AudioPayload>,
    /// プロジェクトの ASR 設定（Revision には含めない）。
    pub settings: crate::ProjectSettings,
    /// メタ情報（Revision には含めない）。
    pub metadata: crate::ProjectMetadata,
    pub preserved: Preserved,
    /// 今のアプリ（`updatedBy`）。
    pub app: AppStamp,
    /// 保存先の、開いた・前回保存したときの状態。違っていれば上書きしない。
    /// 新しく作る（別名で保存する）ときは `None`（既にあるファイルは置き換える）。
    pub expected: Option<FileStamp>,
    /// 保存履歴（親と新しい Revision の ID）。
    pub revision: RevisionPlan,
    /// 発話単位の変更履歴（空なら書かない）。
    pub changes: crate::ChangeLog,
}

/// 保存の結果: 保存したファイルを開き直したもの（音声の位置・状態は新しいファイルのもの）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveDurability {
    /// The containing directory was successfully synchronized.
    Confirmed,
    /// ファイル本体は同期し、名前の置き換えも終わった。フォルダの同期だけを、OS か保存先が
    /// 受け付けない（Windows の `FlushFileBuffers` が拒否される。共有フォルダーなど）。
    DirectorySyncUnavailable(String),
    /// The replacement happened, but directory-entry durability could not be confirmed.
    Unconfirmed(String),
}

impl SaveDurability {
    /// 認識・復旧の境界として使える保存か。
    ///
    /// 中身の同期・読み直しての照合・置き換えは終わっている。フォルダの同期を受け付けない
    /// 保存先（共有フォルダーなど）も認める。拒むと、そこでは文字起こしを始められない。
    /// その保存先では、直後の電源断で名前の置き換えが戻り、前の版のファイルになることがある。
    /// 同期を試みて入出力の失敗が返った [`Self::Unconfirmed`] は認めない。
    pub fn is_usable_boundary(&self) -> bool {
        !matches!(self, Self::Unconfirmed(_))
    }
}

#[derive(Debug, Clone)]
pub struct SaveOutcome {
    pub project: OpenedProject,
    pub durability: SaveDurability,
}

fn io_error(context: &str) -> impl Fn(io::Error) -> VdocError + '_ {
    move |e| VdocError::io(context, &e)
}

fn zip_error(e: zip::result::ZipError) -> VdocError {
    match e {
        zip::result::ZipError::Io(io) => VdocError::io(tr!("vdocWrite.zipError"), &io),
        other => VdocError::new(VdocErrorKind::Io, tr!("vdocWrite.zipError2", other = other)),
    }
}

/// 書いたバイト数と SHA-256 を数える。
struct Hashing<'a, W: Write> {
    inner: &'a mut W,
    hasher: Sha256,
    size: u64,
}

impl<W: Write> Write for Hashing<'_, W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let n = self.inner.write(buf)?;
        self.hasher.update(&buf[..n]);
        self.size += n as u64;
        Ok(n)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

struct Writer {
    zip: ZipWriter<BufWriter<File>>,
    entries: Vec<ManifestEntry>,
    /// ここまでの大きさがこれ未満なら、前のファイルのエントリを圧縮済みのまま写す（[`copy_entry`]）。
    raw_copy_limit: u64,
}

/// 圧縮で増える分とヘッダーの余裕を見て、4 GB より手前に置く。
const RAW_COPY_LIMIT: u64 = 3 << 30;

impl Writer {
    /// 書いたエントリの展開後の合計が `limit` 未満か。
    fn fits_before(&self, limit: u64) -> bool {
        self.entries.iter().map(|e| e.size).sum::<u64>() < limit
    }

    fn put(
        &mut self,
        name: &str,
        compression: Compression,
        body: impl FnOnce(&mut dyn Write) -> VdocResult<()>,
    ) -> VdocResult<String> {
        self.put_entry(name, compression, true, body)
    }

    /// エントリを書き、中身の SHA-256 を返す。
    fn put_entry(
        &mut self,
        name: &str,
        compression: Compression,
        required: bool,
        body: impl FnOnce(&mut dyn Write) -> VdocResult<()>,
    ) -> VdocResult<String> {
        let options = SimpleFileOptions::default()
            .compression_method(match compression {
                Compression::Stored => CompressionMethod::Stored,
                Compression::Deflated => CompressionMethod::Deflated,
            })
            .large_file(compression == Compression::Stored);
        self.zip.start_file(name, options).map_err(zip_error)?;
        let mut hashing = Hashing {
            inner: &mut self.zip,
            hasher: Sha256::new(),
            size: 0,
        };
        body(&mut hashing)?;
        let (sha256, size) = (hex(&hashing.hasher.finalize()), hashing.size);
        self.entries.push(ManifestEntry {
            path: name.to_owned(),
            size,
            sha256: sha256.clone(),
            compression,
            required,
            extra: serde_json::Map::new(),
        });
        Ok(sha256)
    }

    /// 直前に書いたエントリを捨て、その場所から書き直せるようにする。
    /// 続けて、捨てたものより大きいエントリを書くこと（ファイルは切り詰めない）。
    fn discard_last(&mut self) -> VdocResult<()> {
        self.zip.abort_file().map_err(zip_error)?;
        self.entries.pop();
        Ok(())
    }

    fn bytes(&mut self, name: &str, required: bool, bytes: &[u8]) -> VdocResult<String> {
        self.put_entry(name, Compression::Deflated, required, |w| {
            w.write_all(bytes)
                .map_err(io_error(tr!("vdocWrite.zipError")))
        })
    }

    fn json(&mut self, name: &str, value: &impl Serialize) -> VdocResult<()> {
        self.bytes(name, true, &to_json(name, value)?).map(drop)
    }
}

fn to_json(name: &str, value: &impl Serialize) -> VdocResult<Vec<u8>> {
    serde_json::to_vec(value)
        .map_err(|e| VdocError::new(VdocErrorKind::Schema, format!("{name}: {e}")))
}

/// 文書のファイル 1 つの JSON。知らない項目 `extra` があれば足す。
///
/// 項目の並びは名前の順にそろえる。中身が同じなら前の版で保存したものと同じバイト列になり、
/// 保存履歴で共有できる（JSON の形の項目も名前の順に並べてあり、普段はそのまま書ける）。
fn document_json<T: Serialize>(
    name: &str,
    value: &T,
    extra: Option<&serde_json::Map<String, serde_json::Value>>,
) -> VdocResult<Vec<u8>> {
    let Some(extra) = extra.filter(|extra| !extra.is_empty()) else {
        return to_json(name, value);
    };
    let mut json = serde_json::to_value(value)
        .map_err(|e| VdocError::new(VdocErrorKind::Schema, format!("{name}: {e}")))?;
    if let serde_json::Value::Object(map) = &mut json {
        for (k, v) in extra {
            map.entry(k.clone()).or_insert_with(|| v.clone());
        }
    }
    to_json(name, &json)
}

/// 写した分を進み具合に数える。
struct Counted<R>(R);

impl<R: Read> Read for Counted<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.0.read(buf)?;
        progress::advance(n as u64);
        Ok(n)
    }
}

/// 読み出し元のバイト列をそのまま写す。
pub(crate) fn copy_original(source: &AudioSource, out: &mut dyn Write) -> VdocResult<()> {
    let mut file = File::open(&source.path).map_err(io_error(tr!("vdocWrite.copyOriginal")))?;
    let mut reader: Box<dyn Read> = match source.slice {
        None => Box::new(file),
        Some(slice) => {
            file.seek(SeekFrom::Start(slice.offset))
                .map_err(io_error(tr!("vdocWrite.copyOriginal2")))?;
            Box::new(file.take(slice.len))
        }
    };
    io::copy(&mut Counted(&mut reader), out).map_err(io_error(tr!("vdocWrite.copyOriginal3")))?;
    Ok(())
}

/// WAV の fmt チャンクに書く byte rate と block align を検証する。
fn wav_format_fields(rate: u32, channels: u16) -> VdocResult<(u32, u16)> {
    if rate == 0 || channels == 0 {
        return fail(VdocErrorKind::Io, tr!("vdocWrite.wavFormatFields"));
    }
    let block = u32::from(channels) * 4;
    let byte_rate = rate
        .checked_mul(block)
        .ok_or_else(|| VdocError::new(VdocErrorKind::Io, tr!("vdocWrite.wavFormatFields2")))?;
    let block_align = u16::try_from(block)
        .map_err(|_| VdocError::new(VdocErrorKind::Io, tr!("vdocWrite.wavFormatFields3")))?;
    Ok((byte_rate, block_align))
}

/// 32 bit float の WAV のヘッダー（`data` の大きさまで）を作る。
///
/// WAV は大きさを 32 ビットで持つので、`riff_limit`（本番では 4 GB）に収まらない録音は、
/// 64 ビットの大きさを `ds64` に持つ RF64（EBU Tech 3306）にする。収まる録音は今までどおり WAV。
fn wav_header(rate: u32, channels: u16, frames: u64, riff_limit: u32) -> VdocResult<Vec<u8>> {
    const DS64_LEN: u32 = 28;
    let (byte_rate, block_align) = wav_format_fields(rate, channels)?;
    // `RIFF` の大きさに入る、音声より前の部分: WAVE・fmt・fact・data の見出し。
    let before_data: u64 = 4 + 26 + 12 + 8;
    let too_long = || VdocError::new(VdocErrorKind::Io, tr!("vdocWrite.ds64Len"));
    let data = frames
        .checked_mul(u64::from(block_align))
        .ok_or_else(too_long)?;
    let riff = data.checked_add(before_data).ok_or_else(too_long)?;
    let small = u32::try_from(riff).ok().filter(|r| *r <= riff_limit);
    let mut header = Vec::with_capacity(94);
    if let Some(riff) = small {
        header.extend_from_slice(b"RIFF");
        header.extend_from_slice(&riff.to_le_bytes());
        header.extend_from_slice(b"WAVE");
    } else {
        let riff = riff
            .checked_add(8 + u64::from(DS64_LEN))
            .ok_or_else(too_long)?;
        header.extend_from_slice(b"RF64");
        header.extend_from_slice(&u32::MAX.to_le_bytes());
        header.extend_from_slice(b"WAVEds64");
        header.extend_from_slice(&DS64_LEN.to_le_bytes());
        header.extend_from_slice(&riff.to_le_bytes());
        header.extend_from_slice(&data.to_le_bytes());
        header.extend_from_slice(&frames.to_le_bytes());
        header.extend_from_slice(&0u32.to_le_bytes()); // ほかに 4 GB を超えるチャンクは無い
    }
    header.extend_from_slice(b"fmt ");
    header.extend_from_slice(&18u32.to_le_bytes());
    header.extend_from_slice(&3u16.to_le_bytes()); // IEEE float
    header.extend_from_slice(&channels.to_le_bytes());
    header.extend_from_slice(&rate.to_le_bytes());
    header.extend_from_slice(&byte_rate.to_le_bytes());
    header.extend_from_slice(&block_align.to_le_bytes());
    header.extend_from_slice(&32u16.to_le_bytes());
    header.extend_from_slice(&0u16.to_le_bytes());
    header.extend_from_slice(b"fact");
    header.extend_from_slice(&4u32.to_le_bytes());
    header.extend_from_slice(&u32::try_from(frames).unwrap_or(u32::MAX).to_le_bytes());
    header.extend_from_slice(b"data");
    let data32 = small.and(u32::try_from(data).ok()).unwrap_or(u32::MAX);
    header.extend_from_slice(&data32.to_le_bytes());
    Ok(header)
}

/// 録音の進み具合の単位: 16 bit で数えた大きさ。
pub(crate) fn pcm16_bytes(frames: u64, channels: u16) -> u64 {
    frames.saturating_mul(u64::from(channels) * 2)
}

impl AudioPayload {
    /// この音声を書く仕事の大きさ（[`progress`] の単位。調べられなければ 0）。
    pub fn work(&self) -> u64 {
        match self {
            Self::Original { source, .. } | Self::Imported { source, .. } => {
                source.slice.map_or_else(
                    || std::fs::metadata(&source.path).map_or(0, |m| m.len()),
                    |slice| slice.len,
                )
            }
            Self::Recording { source } => audio::open_source(source)
                .map_or(0, |reader| pcm16_bytes(reader.frames(), reader.channels())),
            Self::Trimmed { source, keep, .. } => audio::open_source(source)
                .map_or(0, |reader| pcm16_bytes(keep.len(), reader.channels())),
        }
    }
}

fn open_reader(source: &AudioSource) -> VdocResult<Box<dyn AudioReader>> {
    audio::open_source(source)
        .map_err(|e| VdocError::new(VdocErrorKind::Io, tr!("vdocWrite.openReader", e = e)))
}

/// 音声の `keep` だけを 1 つの音声として読ませる。
struct Cut {
    inner: Box<dyn AudioReader>,
    keep: SampleRange,
}

impl AudioReader for Cut {
    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }
    fn channels(&self) -> u16 {
        self.inner.channels()
    }
    fn frames(&self) -> u64 {
        self.keep.len()
    }
    fn read_at(&mut self, start: u64, max: usize, out: &mut Vec<f32>) -> Result<usize, AudioError> {
        let left = self.keep.len().saturating_sub(start);
        let max = usize::try_from(left).map_or(max, |left| left.min(max));
        if max == 0 {
            return Ok(0);
        }
        self.inner.read_at(self.keep.start().0 + start, max, out)
    }
}

/// 録音を 32 bit float の WAV（4 GB を超えるなら RF64）で書く。書いたフレーム数を返す。
pub(crate) fn write_wav(source: &AudioSource, out: &mut dyn Write) -> VdocResult<(u32, u16, u64)> {
    write_wav_within(open_reader(source)?.as_mut(), out, u32::MAX)
}

fn write_wav_within(
    reader: &mut dyn AudioReader,
    out: &mut dyn Write,
    riff_limit: u32,
) -> VdocResult<(u32, u16, u64)> {
    let (rate, channels, frames) = (reader.sample_rate(), reader.channels(), reader.frames());
    let header = wav_header(rate, channels, frames, riff_limit)?;
    let failed = io_error(tr!("vdocWrite.writeWavWithin"));
    out.write_all(&header).map_err(&failed)?;
    let (mut position, mut pcm, mut bytes) = (0u64, Vec::new(), Vec::new());
    while position < frames {
        pcm.clear();
        let n = reader
            .read_at(position, 1 << 15, &mut pcm)
            .map_err(|e| VdocError::new(VdocErrorKind::Io, tr!("vdocWrite.openReader", e = e)))?;
        if n == 0 {
            return fail(VdocErrorKind::Io, tr!("vdocWrite.writeWavWithin2"));
        }
        bytes.clear();
        for sample in &pcm {
            bytes.extend_from_slice(&sample.to_le_bytes());
        }
        out.write_all(&bytes).map_err(&failed)?;
        position += n as u64;
        progress::advance(pcm16_bytes(n as u64, channels));
    }
    Ok((rate, channels, frames))
}

/// 保存先のフォルダに作る、名前の残らない作業用のファイル。強制終了しても OS が片付ける。
fn scratch_file(target: &Path) -> io::Result<File> {
    let path = temp_path(target);
    let mut options = OpenOptions::new();
    options.read(true).write(true).create_new(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
        options.custom_flags(FILE_FLAG_DELETE_ON_CLOSE);
    }
    let file = options.open(&path)?;
    #[cfg(not(windows))]
    std::fs::remove_file(&path)?;
    Ok(file)
}

/// 動画 `source` の音声だけを作業用のファイルに取り出し、拡張子と一緒に返す（ADR-0003 V-4a）。
///
/// 動画でない・取り出せない・小さくならないときは `None`（元のファイルのまま入れる）。
fn extract_audio(
    source: &AudioSource,
    frames: u64,
    target: &Path,
) -> VdocResult<Option<(File, &'static str)>> {
    if !audio::has_video(source).unwrap_or(false) {
        return Ok(None);
    }
    let whole = std::fs::metadata(&source.path).map_or(0, |m| m.len());
    let failed = io_error(tr!("vdocWrite.extractAudio"));
    let mut file = scratch_file(target).map_err(&failed)?;
    let copied = audio::copy_audio(source, frames, &file, &mut progress::advance)
        .map_err(|e| VdocError::new(VdocErrorKind::Io, e.to_string()))?;
    let extension = if copied {
        "m4a"
    } else {
        // そのまま移せない音声（Vorbis・PCM など）は、復号して録音と同じ形にする。
        file.set_len(0).map_err(&failed)?;
        file.seek(SeekFrom::Start(0)).map_err(&failed)?;
        let mut reader = Clamped(open_reader(source)?);
        progress::release(whole);
        progress::reserve(pcm16_bytes(reader.frames(), reader.channels()));
        let mut out = BufWriter::new(&file);
        // 壊れていて復号できない動画は、元のまま残す。
        if !matches!(crate::flac::write(&mut reader, &mut out), Ok(Encoded::Done)) {
            return Ok(None);
        }
        out.flush().map_err(&failed)?;
        drop(out);
        "flac"
    };
    let size = file.seek(SeekFrom::End(0)).map_err(&failed)?;
    file.seek(SeekFrom::Start(0)).map_err(&failed)?;
    if size >= whole {
        return Ok(None);
    }
    progress::reserve(size);
    Ok(Some((file, extension)))
}

/// 原本音声を無圧縮で書く。`target` は保存先（作業用のファイルを同じフォルダに作る）。
fn write_audio(w: &mut Writer, payload: &AudioPayload, target: &Path) -> VdocResult<AudioMeta> {
    Ok(match payload {
        AudioPayload::Original {
            source,
            extension,
            sample_rate,
            channels,
            frames,
            original_name,
        }
        | AudioPayload::Imported {
            source,
            extension,
            sample_rate,
            channels,
            frames,
            original_name,
        } => {
            let extracted = match payload {
                AudioPayload::Imported { .. } => extract_audio(source, *frames, target)?,
                _ => None,
            };
            let entry = audio_entry_name(extracted.as_ref().map_or(extension, |(_, e)| e));
            w.put(&entry, Compression::Stored, |out| match extracted {
                Some((file, _)) => io::copy(&mut Counted(file), out)
                    .map(drop)
                    .map_err(io_error(tr!("vdocWrite.extractAudio"))),
                None => copy_original(source, out),
            })?;
            AudioMeta {
                entry,
                sample_rate: *sample_rate,
                channels: *channels,
                frames: *frames,
                original_name: original_name.clone(),
            }
        }
        AudioPayload::Recording { source } => {
            write_recording(w, open_reader(source)?.as_mut(), None)?
        }
        AudioPayload::Trimmed {
            source,
            keep,
            original_name,
        } => {
            let inner = open_reader(source)?;
            if keep.end().0 > inner.frames() {
                return fail(VdocErrorKind::Io, tr!("vdocWrite.writeAudio"));
            }
            let cut = Box::new(Cut { inner, keep: *keep });
            write_recording(w, &mut Clamped(cut), original_name.clone())?
        }
    })
}

/// 録音を FLAC で書く。FLAC で表せない音なら、書きかけを捨てて WAV（4 GB を超えるなら RF64）で書く。
fn write_recording(
    w: &mut Writer,
    reader: &mut dyn AudioReader,
    original_name: Option<String>,
) -> VdocResult<AudioMeta> {
    let mut entry = audio_entry_name("flac");
    let mut encoded = Encoded::Unsupported;
    w.put(&entry, Compression::Stored, |out| {
        encoded = crate::flac::write(reader, out)?;
        Ok(())
    })?;
    if encoded == Encoded::Unsupported {
        w.discard_last()?;
        entry = audio_entry_name("wav");
        w.put(&entry, Compression::Stored, |out| {
            write_wav_within(reader, out, u32::MAX).map(drop)
        })?;
    }
    Ok(AudioMeta {
        entry,
        sample_rate: reader.sample_rate(),
        channels: reader.channels(),
        frames: reader.frames(),
        original_name,
    })
}

/// 前のファイルのエントリを写す。
///
/// ふだんは圧縮済みのまま写す。ZIP の 4 GB より後ろへ圧縮済みのまま写すと、zip クレート（7.3.0）が
/// 大きさ 0 の ZIP64 の欄を残し、読み直しの検査で保存が失敗する。その範囲では展開して書き直す。
fn copy_entry(
    w: &mut Writer,
    old: &mut ZipArchive<io::BufReader<File>>,
    index: usize,
    entry: ManifestEntry,
) -> VdocResult<()> {
    if w.fits_before(w.raw_copy_limit) {
        let raw = old.by_index_raw(index).map_err(zip_error)?;
        w.zip.raw_copy_file(raw).map_err(zip_error)?;
        w.entries.push(entry);
        return Ok(());
    }
    let mut source = old.by_index(index).map_err(zip_error)?;
    let sha256 = w.put_entry(&entry.path, entry.compression, entry.required, |out| {
        io::copy(&mut source, out)
            .map(drop)
            .map_err(io_error(tr!("vdocWrite.copyEntry")))
    })?;
    if sha256 != entry.sha256 {
        return fail(
            VdocErrorKind::Corrupt,
            tr!("vdocWrite.copyEntry2", path = entry.path),
        );
    }
    // 未知の項目も含めて、元の Manifest の記録を残す。
    *w.entries.last_mut().expect("直前で書いた") = entry;
    Ok(())
}

/// このアプリが知らないエントリを、前のファイルからそのまま写す。
fn copy_unknown(w: &mut Writer, preserved: &Preserved) -> VdocResult<()> {
    if preserved.unknown_entries.is_empty() {
        return Ok(());
    }
    {
        let Some(source) = &preserved.source else {
            return fail(VdocErrorKind::Io, tr!("vdocWrite.copyUnknown"));
        };
        let file = File::open(source).map_err(io_error(tr!("vdocWrite.copyUnknown2")))?;
        let mut old = ZipArchive::new(io::BufReader::new(file)).map_err(zip_error)?;
        for entry in &preserved.unknown_entries {
            let Some(index) = old.index_for_name(&entry.path) else {
                return fail(
                    VdocErrorKind::Corrupt,
                    tr!("vdocWrite.copyUnknown3", path = entry.path),
                );
            };
            copy_entry(w, &mut old, index, entry.clone())?;
        }
    }
    Ok(())
}

/// 残す Revision の中身のうち、今回の文書と同じもの（`written`。もう書いてある）以外を前のファイルから写す。
fn copy_blobs(
    w: &mut Writer,
    history: &History,
    written: &HashSet<String>,
    source: Option<&Path>,
) -> VdocResult<()> {
    let mut blobs: Vec<&str> = history.blobs().into_iter().collect();
    blobs.sort_unstable();
    let mut old: Option<ZipArchive<io::BufReader<File>>> = None;
    for sha in blobs {
        if written.contains(sha) {
            continue;
        }
        let name = blob_name(sha);
        if old.is_none() {
            let Some(source) = source else {
                return fail(VdocErrorKind::Io, tr!("vdocWrite.copyBlobs"));
            };
            let file = File::open(source).map_err(io_error(tr!("vdocWrite.copyUnknown2")))?;
            old = Some(ZipArchive::new(io::BufReader::new(file)).map_err(zip_error)?);
        }
        let archive = old.as_mut().expect("直前で開いた");
        let Some(index) = archive.index_for_name(&name) else {
            return fail(
                VdocErrorKind::Corrupt,
                tr!("vdocWrite.copyBlobs2", name = name),
            );
        };
        let raw = archive.by_index_raw(index).map_err(zip_error)?;
        let compression = match raw.compression() {
            CompressionMethod::Stored => Compression::Stored,
            _ => Compression::Deflated,
        };
        let size = raw.size();
        drop(raw);
        let entry = ManifestEntry {
            path: name,
            size,
            sha256: sha.to_owned(),
            compression,
            required: false,
            extra: serde_json::Map::new(),
        };
        copy_entry(w, archive, index, entry)?;
    }
    Ok(())
}

fn write_container(
    file: File,
    snapshot: &ProjectSnapshot,
    target: &Path,
) -> VdocResult<(File, Manifest, History)> {
    let mut w = Writer {
        zip: ZipWriter::new(BufWriter::new(file)),
        entries: Vec::new(),
        raw_copy_limit: RAW_COPY_LIMIT,
    };
    let rate = snapshot.document.sample_rate().hertz();

    let audio_meta = match &snapshot.audio {
        Some(payload) => Some(write_audio(&mut w, payload, target)?),
        None => None,
    };

    let preserved = &snapshot.preserved;
    let project = ProjectFile {
        project_id: snapshot.meta.project_id.to_string(),
        title: snapshot.meta.title.clone(),
        sample_rate: rate,
        audio: audio_meta,
        asr_settings: snapshot.settings.clone(),
        metadata: snapshot.metadata.clone(),
        extra: preserved.project_extra.clone(),
    };
    w.json(PROJECT, &project)?;
    let extra = |name: &str| preserved.file_extra.get(name);
    let mut shas = BTreeMap::new();
    let mut add_document = |name: &str, bytes: Vec<u8>| -> VdocResult<()> {
        let sha = w.bytes(name, true, &bytes)?;
        // 今回の文書は必ず Revision の中身になる。中身を持ち続けないよう、続けて書く。
        if !shas.values().any(|written| *written == sha) {
            w.bytes(&blob_name(&sha), false, &bytes)?;
        }
        shas.insert(name.to_owned(), sha);
        Ok(())
    };
    let (document, speakers) = (&snapshot.document, &snapshot.speakers);
    // 1 つずつ作って書き、次を作る前に手放す。
    add_document(
        CHUNKS,
        document_json(CHUNKS, &chunks_file(document), extra(CHUNKS))?,
    )?;
    add_document(
        TRANSCRIPT,
        document_json(TRANSCRIPT, &transcript_file(document), extra(TRANSCRIPT))?,
    )?;
    add_document(
        ALIGNMENT,
        document_json(ALIGNMENT, &alignment_file(document), extra(ALIGNMENT))?,
    )?;
    add_document(
        SPEAKERS,
        document_json(SPEAKERS, &speakers_file(speakers), extra(SPEAKERS))?,
    )?;
    add_document(
        LINEAGE,
        document_json(LINEAGE, &lineage_file(document), extra(LINEAGE))?,
    )?;
    debug_assert_eq!(DOCUMENT_FILES.len(), shas.len());

    copy_unknown(&mut w, preserved)?;

    let now = now_iso8601();
    let written: HashSet<String> = shas.values().cloned().collect();
    let history = history::next(&snapshot.revision, shas, now.clone(), &snapshot.app);
    debug_assert!(
        written
            .iter()
            .all(|sha| history.blobs().contains(sha.as_str()))
    );
    copy_blobs(&mut w, &history, &written, preserved.source.as_deref())?;
    let revisions = history::to_file(&history, extra(REVISIONS).cloned().unwrap_or_default());
    w.bytes(REVISIONS, false, &to_json(REVISIONS, &revisions)?)?;
    if !snapshot.changes.is_empty() {
        let name = crate::changes::CHANGES;
        w.bytes(name, false, &to_json(name, &snapshot.changes)?)?;
    }
    let manifest = Manifest {
        format: FORMAT_NAME.into(),
        // Opening a newer compatible Minor must not downgrade its marker on save.
        // Unknown fields/entries may rely on semantics introduced by that version.
        format_version: format!(
            "{FORMAT_MAJOR}.{}",
            FORMAT_MINOR.max(preserved.source_format_minor.unwrap_or_default())
        ),
        created_by: snapshot.meta.created_by.clone(),
        updated_by: snapshot.app.clone(),
        created_at: snapshot.meta.created_at.clone(),
        updated_at: now,
        entries: w.entries.clone(),
        extra: preserved.manifest_extra.clone(),
    };
    w.json(MANIFEST, &manifest)?;
    let file = w
        .zip
        .finish()
        .map_err(zip_error)?
        .into_inner()
        .map_err(|e| VdocError::io(tr!("vdocWrite.zipError"), e.error()))?;
    Ok((file, manifest, history))
}

fn temp_path(target: &Path) -> PathBuf {
    let dir = target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let tag: u64 = rand::random();
    dir.join(format!("{TEMP_PREFIX}{tag:016x}.tmp"))
}

fn parent_dir(target: &Path) -> &Path {
    target
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

#[cfg(unix)]
fn sync_dir(target: &Path) -> std::io::Result<()> {
    File::open(parent_dir(target))?.sync_all()
}

/// フォルダを開いて `FlushFileBuffers` する。バックアップ特権が無いと拒否される。
#[cfg(windows)]
fn sync_dir(target: &Path) -> std::io::Result<()> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(parent_dir(target))?
        .sync_all()
}

#[cfg(not(any(unix, windows)))]
fn sync_dir(_target: &Path) -> std::io::Result<()> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        tr!("vdocWrite.syncDir"),
    ))
}

/// `target` を置いたフォルダを同期する（置いた名前が電源断で失われないように）。
pub fn sync_parent_dir(target: &Path) -> SaveDurability {
    durability(sync_dir(target))
}

fn durability(synced: io::Result<()>) -> SaveDurability {
    match synced {
        Ok(()) => SaveDurability::Confirmed,
        Err(error) if directory_sync_unavailable(&error) => {
            SaveDurability::DirectorySyncUnavailable(error.to_string())
        }
        Err(error) => SaveDurability::Unconfirmed(error.to_string()),
    }
}

/// フォルダの同期を OS か保存先が受け付けない、という拒否か。ファイル本体の失敗とは分ける。
/// Unix では、フォルダの同期に対応しないファイルシステム（一部のネットワーク・FUSE）の EINVAL などと、
/// 書けるが一覧は読めないフォルダ。Windows では
/// 1 = 機能が無い、5 = 拒否、50 = 要求に対応していない、87 = 引数が正しくない
/// （ファイルサーバーが、フォルダへの同期の要求そのものを断ったとき）。
fn directory_sync_unavailable(error: &io::Error) -> bool {
    #[cfg(windows)]
    {
        matches!(
            error.kind(),
            io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied
        ) || matches!(error.raw_os_error(), Some(1 | 5 | 50 | 87))
    }
    #[cfg(not(windows))]
    {
        matches!(
            error.kind(),
            io::ErrorKind::Unsupported
                | io::ErrorKind::InvalidInput
                | io::ErrorKind::PermissionDenied
        )
    }
}

/// 保存先が開いたときのままか（16.34.14）。
fn check_unchanged(target: &Path, expected: Option<FileStamp>) -> VdocResult<()> {
    let Some(expected) = expected else {
        return Ok(());
    };
    match FileStamp::of(target) {
        Ok(now) if now == expected => Ok(()),
        Ok(_) => fail(VdocErrorKind::Conflict, tr!("vdocWrite.checkUnchanged")),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            fail(VdocErrorKind::Conflict, tr!("vdocWrite.checkUnchanged2"))
        }
        // 開いたときは読めた ZIP が、今は ZIP として読めない: 外で書き換えられている。
        Err(e) if e.kind() == io::ErrorKind::InvalidData => {
            fail(VdocErrorKind::Conflict, tr!("vdocWrite.checkUnchanged3"))
        }
        Err(e) => Err(VdocError::io(tr!("vdocWrite.checkUnchanged4"), &e)),
    }
}

/// `temp` で `target` を置き換える。
///
/// Windows は、置き換え先を他のプログラムが開いているときも「アクセスが拒否されました」(5) を返し、
/// 権限が無いときと区別できない。削除の権利で開いてみて、共有違反 (32) ならそちらを返す。
fn replace_file(temp: &Path, target: &Path) -> io::Result<()> {
    let result = std::fs::rename(temp, target);
    #[cfg(windows)]
    if let Err(error) = &result
        && error.kind() == io::ErrorKind::PermissionDenied
    {
        use std::os::windows::fs::OpenOptionsExt;
        const DELETE: u32 = 0x0001_0000;
        const ERROR_SHARING_VIOLATION: i32 = 32;
        // 開くだけで、ファイルは変えない（共有は既定の読み・書き・削除すべて可）。
        if let Err(probe) = OpenOptions::new().access_mode(DELETE).open(target)
            && probe.raw_os_error() == Some(ERROR_SHARING_VIOLATION)
        {
            return Err(probe);
        }
    }
    result
}

/// 保存の原子的置き換え境界。テストでは各境界に障害を注入する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SaveStage {
    TempSynced,
    TempValidated,
    BeforeReplace,
    AfterReplace,
}

/// 本番では常に成功する no-op hook を使い、テストでは保存境界の障害を再現する。
fn save_with_stage_hook(
    target: &Path,
    snapshot: &ProjectSnapshot,
    mut stage_hook: impl FnMut(SaveStage) -> io::Result<()>,
) -> VdocResult<SaveOutcome> {
    check_unchanged(target, snapshot.expected)?;
    // 音声を書く分と、読み直して確かめる分（大きさは書き終えたら分かるので、それまでは見積もり）。
    let work = snapshot.audio.as_ref().map_or(0, AudioPayload::work);
    progress::reserve(work.saturating_mul(2));
    let temp = temp_path(target);
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(io_error(tr!("vdocWrite.saveWithStageHook")))?;
    let cleanup = |e: VdocError| {
        let _ = std::fs::remove_file(&temp);
        e
    };
    let (file, manifest, history) = write_container(file, snapshot, target).map_err(|e| {
        let written = std::fs::metadata(&temp).map_or(0, |m| m.len());
        cleanup(match crate::storage_error::single_file_limit(written) {
            Some(reason) if e.kind == VdocErrorKind::Io => {
                VdocError::new(VdocErrorKind::Io, reason)
            }
            _ => e,
        })
    })?;
    progress::stage(ProgressStage::Syncing);
    file.sync_all()
        .map_err(|e| cleanup(VdocError::io(tr!("vdocWrite.saveWithStageHook2"), &e)))?;
    drop(file);
    stage_hook(SaveStage::TempSynced)
        .map_err(|e| cleanup(VdocError::io(tr!("vdocWrite.saveWithStageHook3"), &e)))?;

    progress::stage(ProgressStage::Verifying);
    progress::release(work);
    let mut project = open_with_limits(&temp, &Limits::default()).map_err(|e| {
        cleanup(VdocError::new(
            e.kind,
            tr!("vdocWrite.saveWithStageHook4", message = e.message),
        ))
    })?;
    if !same_files(
        (&snapshot.document, &snapshot.speakers),
        (&project.document, &project.speakers),
    ) || project.manifest.entries != manifest.entries
        || project.history != history
    {
        return Err(cleanup(VdocError::new(
            VdocErrorKind::Corrupt,
            tr!("vdocWrite.saveWithStageHook5"),
        )));
    }

    stage_hook(SaveStage::TempValidated)
        .map_err(|e| cleanup(VdocError::io(tr!("vdocWrite.saveWithStageHook6"), &e)))?;
    // 置き換えの直前にもう一度確かめる（書いている間の外部更新）。
    check_unchanged(target, snapshot.expected).map_err(cleanup)?;
    stage_hook(SaveStage::BeforeReplace)
        .map_err(|e| cleanup(VdocError::io(tr!("vdocWrite.saveWithStageHook7"), &e)))?;
    crate::storage_error::retry_transient(|| replace_file(&temp, target))
        .map_err(|e| cleanup(VdocError::io(tr!("vdocWrite.saveWithStageHook8"), &e)))?;
    // rename が成功した時点で保存先は新しい内容になっている。ここから先の失敗を
    // Err として返すと、呼び出し側が旧 stamp のままになり次回保存が Conflict する。
    // 検証済み temp の stamp は rename で保持されるため、それをそのまま採用する。
    project.path = target.to_path_buf();
    project.preserved.source = Some(target.to_path_buf());
    // rename 後は新しい保存先が既に見えている。ここで失敗しても Err に戻さず、
    // 新しい stamp と Unconfirmed を返して呼び出し側の状態を一致させる。
    let durability =
        durability(stage_hook(SaveStage::AfterReplace).and_then(|()| sync_dir(target)));
    Ok(SaveOutcome {
        project,
        durability,
    })
}

/// 保存する（一時ファイル → 検証 → 置き換え）。
/// rename 前の失敗では `target` を変えず、rename 後の同期失敗は durability warning として返す。
pub fn save(target: &Path, snapshot: &ProjectSnapshot) -> VdocResult<SaveOutcome> {
    save_with_stage_hook(target, snapshot, |_| Ok(()))
}

#[cfg(test)]
mod document_json_tests {
    use super::*;
    use domain::SpeakerId;
    use domain::testing::{aligned, chunk, doc};

    fn check<T: Serialize>(name: &str, value: &T) {
        let sorted = to_json(name, &serde_json::to_value(value).unwrap()).unwrap();
        let written = document_json(name, value, None).unwrap();
        assert_eq!(
            String::from_utf8(written).unwrap(),
            String::from_utf8(sorted).unwrap()
        );
    }

    /// 前の版は並びを名前の順にそろえてから書いていた。同じバイト列でないと、中身の変わらない
    /// 保存でも保存履歴が増える。
    #[test]
    fn keys_are_written_in_name_order_like_older_versions() {
        let speaker = SpeakerId(domain::Id16::parse("s000000000000001").unwrap());
        let segment = aligned(3, 0, 1_600, "はい。そうです", Some(speaker));
        let marked = std::sync::Arc::new(
            domain::Segment::clone(&segment)
                .mark_edited(true)
                .with_marks(domain::SegmentMarks {
                    reviewed: true,
                    heading: Some("見出し".into()),
                    note: Some("メモ".into()),
                    paragraph: true,
                })
                .with_paragraph_starts(&[3]),
        );
        let document = doc(vec![chunk(1, 0, 16_000)], vec![marked]);
        let speakers = [Speaker {
            id: speaker,
            name: "佐藤".into(),
            role: Some("司会".into()),
        }];
        check(CHUNKS, &chunks_file(&document));
        check(TRANSCRIPT, &transcript_file(&document));
        check(ALIGNMENT, &alignment_file(&document));
        check(SPEAKERS, &speakers_file(&speakers));
        check(
            LINEAGE,
            &crate::model::LineageDto {
                kind: crate::model::LineageKindDto::SegmentMerge,
                source_ids: vec!["a".into()],
                result_ids: vec!["b".into()],
            },
        );
    }

    #[test]
    fn a_value_that_cannot_be_serialized_is_an_error_not_an_empty_file() {
        let extra = serde_json::Map::from_iter([("later".to_owned(), true.into())]);
        // JSON のキーにできない。
        let broken = std::collections::HashMap::from([((1, 2), 3)]);
        for extra in [None, Some(&extra)] {
            let error = document_json(CHUNKS, &broken, extra).unwrap_err();
            assert_eq!(error.kind, VdocErrorKind::Schema);
        }
    }
}

#[cfg(test)]
mod wav_format_tests {
    use super::*;

    #[test]
    fn wav_format_fields_calculates_valid_stereo_float_format() {
        assert_eq!(wav_format_fields(48_000, 2).unwrap(), (384_000, 8));
    }

    #[test]
    fn header_stays_riff_up_to_4gb_and_becomes_rf64_beyond() {
        // 48 kHz ステレオで約 3 時間 6 分。RIFF の大きさ（音声 + 50 バイト）が 32 ビットに収まる最後。
        let last = u64::from(u32::MAX - 50) / 8;
        let riff = wav_header(48_000, 2, last, u32::MAX).unwrap();
        assert_eq!(riff.len(), 58);
        assert_eq!(&riff[..4], b"RIFF");
        let data = u32::try_from(last * 8).unwrap();
        assert_eq!(riff[4..8], (data + 50).to_le_bytes());
        assert_eq!(riff[54..58], data.to_le_bytes());

        let rf64 = wav_header(48_000, 2, last + 1, u32::MAX).unwrap();
        assert_eq!(rf64.len(), 94);
        assert_eq!(&rf64[..4], b"RF64");
        assert_eq!(rf64[4..8], u32::MAX.to_le_bytes());
        assert_eq!(&rf64[12..16], b"ds64");
        // 全体の大きさは、先頭の 8 バイトを除いたファイルの長さ。
        let bytes = (last + 1) * 8;
        assert_eq!(rf64[20..28], (bytes + 94 - 8).to_le_bytes());
        assert_eq!(rf64[28..36], bytes.to_le_bytes());
        assert_eq!(rf64[36..44], (last + 1).to_le_bytes());
        assert_eq!(rf64[90..94], u32::MAX.to_le_bytes());

        assert!(wav_header(48_000, 2, u64::MAX / 8, u32::MAX).is_err());
    }

    #[test]
    fn wav_format_fields_rejects_byte_rate_overflow() {
        assert!(wav_format_fields(u32::MAX, 2).is_err());
    }

    #[test]
    fn wav_format_fields_rejects_block_align_overflow() {
        assert!(wav_format_fields(1, 16_384).is_err());
    }

    #[test]
    fn wav_format_fields_rejects_zero_rate_or_channels() {
        assert!(wav_format_fields(0, 2).is_err());
        assert!(wav_format_fields(48_000, 0).is_err());
    }
}

#[cfg(test)]
mod crash_boundary_tests {
    use super::*;
    use crate::{AppStamp, History, Preserved, ProjectMeta, ProjectSettings, RevisionPlan};
    use domain::Id16;
    use domain::testing::{aligned, chunk, rate};

    fn snapshot(title: &str, expected: Option<FileStamp>) -> ProjectSnapshot {
        let document = domain::TranscriptDocument::new(
            rate(),
            vec![chunk(1, 0, 16_000)],
            vec![aligned(1, 0, 16_000, title, None)],
            Vec::new(),
        )
        .unwrap();
        let app = AppStamp {
            app: "desktop-asr-app".into(),
            version: "test".into(),
        };
        ProjectSnapshot {
            meta: ProjectMeta {
                project_id: Id16::parse("p00000000000000a").unwrap(),
                title: Some(title.into()),
                created_at: "2026-12-14T00:00:00Z".into(),
                created_by: app.clone(),
            },
            document,
            speakers: Vec::new(),
            audio: None,
            settings: ProjectSettings::default(),
            metadata: crate::ProjectMetadata::default(),
            preserved: Preserved::default(),
            app,
            expected,
            revision: RevisionPlan {
                note: None,
                history: History::default(),
                parent: None,
                new_id: Id16::parse("r000000000000001").unwrap(),
            },
            changes: crate::ChangeLog::default(),
        }
    }

    fn test_dir(name: &str) -> PathBuf {
        let path =
            std::env::temp_dir().join(format!("vdoc-save-boundary-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    /// Windows: 他のアプリが開いているための失敗を「権限なし」と案内しない（P0-07 S-04）。
    #[cfg(windows)]
    #[test]
    fn a_target_held_by_another_program_is_busy_not_denied() {
        use crate::storage_error::StorageProblem;
        use std::os::windows::fs::OpenOptionsExt;
        const FILE_SHARE_READ: u32 = 1;
        let dir = test_dir("held");
        let target = dir.join("held.vdoc");
        let first = save(&target, &snapshot("前", None)).unwrap();
        let stamp = first.project.stamp;
        let before = std::fs::read(&target).unwrap();

        let holder = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&target)
            .unwrap();
        let held = save(&target, &snapshot("後", Some(stamp))).unwrap_err();
        assert_eq!(held.storage, Some(StorageProblem::Busy), "{held}");
        assert_eq!(std::fs::read(&target).unwrap(), before);
        drop(holder);

        // 読み取り専用は、これまでどおり権限の問題として伝える。
        let writable = std::fs::metadata(&target).unwrap().permissions();
        let mut read_only = writable.clone();
        read_only.set_readonly(true);
        std::fs::set_permissions(&target, read_only).unwrap();
        let denied = save(&target, &snapshot("後", Some(stamp)));
        std::fs::set_permissions(&target, writable).unwrap();
        assert_eq!(denied.unwrap_err().storage, Some(StorageProblem::Denied));

        save(&target, &snapshot("後", Some(stamp))).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn failure_before_replace_preserves_old_snapshot_and_cleans_temp_file() {
        let directory = test_dir("before");
        let target = directory.join("project.vdoc");
        save(&target, &snapshot("before", None)).unwrap();
        let old_bytes = std::fs::read(&target).unwrap();
        let opened = open_with_limits(&target, &Limits::default()).unwrap();
        let next = snapshot("after", Some(opened.stamp));

        let result = save_with_stage_hook(&target, &next, |stage| {
            if stage == SaveStage::BeforeReplace {
                Err(io::Error::other("injected pre-replace crash"))
            } else {
                Ok(())
            }
        });

        assert!(result.is_err());
        assert_eq!(std::fs::read(&target).unwrap(), old_bytes);
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn failures_after_temp_sync_and_validation_preserve_the_previous_generation() {
        for stage in [SaveStage::TempSynced, SaveStage::TempValidated] {
            let label = match stage {
                SaveStage::TempSynced => "temp-synced",
                SaveStage::TempValidated => "temp-validated",
                SaveStage::BeforeReplace | SaveStage::AfterReplace => unreachable!(),
            };
            let directory = test_dir(label);
            let target = directory.join("project.vdoc");
            save(&target, &snapshot("previous", None)).unwrap();
            let previous_bytes = std::fs::read(&target).unwrap();
            let opened = open_with_limits(&target, &Limits::default()).unwrap();
            let next = snapshot("candidate", Some(opened.stamp));

            let result = save_with_stage_hook(&target, &next, |current| {
                if current == stage {
                    Err(io::Error::other(format!("injected failure at {stage:?}")))
                } else {
                    Ok(())
                }
            });

            assert!(result.is_err(), "{stage:?} must fail before publication");
            assert_eq!(
                std::fs::read(&target).unwrap(),
                previous_bytes,
                "{stage:?} must preserve the previous complete snapshot"
            );
            assert_eq!(
                std::fs::read_dir(&directory).unwrap().count(),
                1,
                "{stage:?} must clean its unpublished temporary file"
            );
            assert_eq!(
                open_with_limits(&target, &Limits::default())
                    .unwrap()
                    .meta
                    .title
                    .as_deref(),
                Some("previous"),
                "{stage:?} must leave the previous generation readable"
            );
            let _ = std::fs::remove_dir_all(directory);
        }
    }

    /// 実際の共有フォルダー（CI の Windows が作る）で、フォルダの同期の結果を確かめる。
    #[cfg(windows)]
    #[test]
    fn 共有フォルダーのフォルダの同期は入出力の失敗にならない() {
        let Some(share) = std::env::var_os("DESKTOP_ASR_TEST_SHARE") else {
            return;
        };
        let result = sync_dir(&Path::new(&share).join("target.vdoc"));
        eprintln!("共有フォルダーの同期: {result:?}");
        if let Err(error) = result {
            assert!(directory_sync_unavailable(&error), "{error:?}");
        }
    }

    #[test]
    fn failure_after_replace_reports_uncertain_durability_and_keeps_new_snapshot() {
        let directory = test_dir("after");
        let target = directory.join("project.vdoc");
        save(&target, &snapshot("before", None)).unwrap();
        let opened = open_with_limits(&target, &Limits::default()).unwrap();
        let next = snapshot("after", Some(opened.stamp));

        let outcome = save_with_stage_hook(&target, &next, |stage| {
            if stage == SaveStage::AfterReplace {
                Err(io::Error::other("injected post-replace crash"))
            } else {
                Ok(())
            }
        })
        .unwrap();

        assert!(matches!(outcome.durability, SaveDurability::Unconfirmed(_)));
        assert_eq!(
            open_with_limits(&target, &Limits::default())
                .unwrap()
                .meta
                .title
                .as_deref(),
            Some("after")
        );
        assert_eq!(std::fs::read_dir(&directory).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(directory);
    }
}

#[cfg(test)]
mod export_wav_tests {
    use super::*;
    use audio::ByteSlice;

    /// 原本が WAV ならそのまま、ほかは WAV に直す（`export_audio` と同じ分け方）。
    fn export_wav(source: &AudioSource, out: &mut dyn Write) -> VdocResult<()> {
        if source.extension().is_some_and(|e| e == "wav") {
            copy_original(source, out)
        } else {
            write_wav(source, out).map(drop)
        }
    }

    fn pcm16_wav(rate: u32, samples: &[i16]) -> Vec<u8> {
        let data = u32::try_from(samples.len() * 2).unwrap();
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + data).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * 2).to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&data.to_le_bytes());
        for s in samples {
            b.extend_from_slice(&s.to_le_bytes());
        }
        b
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("vdoc-export-wav-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn samples() -> Vec<i16> {
        (0..1600i32)
            .map(|i| i16::try_from((i * 37) % 2000 - 1000).unwrap())
            .collect()
    }

    #[test]
    fn wavの原本はバイト単位でそのまま写す() {
        let dir = scratch("copy");
        let wav = pcm16_wav(16_000, &samples());
        let path = dir.join("a.wav");
        std::fs::write(&path, &wav).unwrap();
        let mut out = Vec::new();
        export_wav(&AudioSource::file(&path), &mut out).unwrap();
        assert_eq!(out, wav);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn vdoc内の一部のwavもその範囲だけを写す() {
        let dir = scratch("slice");
        let wav = pcm16_wav(16_000, &samples());
        let mut container = b"PK-header-junk".to_vec();
        let offset = container.len() as u64;
        container.extend_from_slice(&wav);
        container.extend_from_slice(b"trailing");
        let path = dir.join("p.vdoc");
        std::fs::write(&path, &container).unwrap();
        let source = AudioSource::slice(
            &path,
            ByteSlice {
                offset,
                len: wav.len() as u64,
            },
            "wav",
        );
        let mut out = Vec::new();
        export_wav(&source, &mut out).unwrap();
        assert_eq!(out, wav);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn wav以外はfloatのwavに直し中身のサンプルが一致する() {
        let dir = scratch("convert");
        let original = samples();
        // 中身は WAV だが拡張子が違う（変換の経路を通す）。
        let path = dir.join("a.raw-in");
        std::fs::write(&path, pcm16_wav(16_000, &original)).unwrap();
        let source = AudioSource::slice(
            &path,
            ByteSlice {
                offset: 0,
                len: std::fs::metadata(&path).unwrap().len(),
            },
            "flac",
        );
        let mut out = Vec::new();
        match export_wav(&source, &mut out) {
            Ok(()) => {}
            // デコーダが拡張子どおりに扱って読めないなら、この経路の検査はできない。
            Err(e) => panic!("変換に失敗: {e}"),
        }
        assert_eq!(&out[..4], b"RIFF");
        assert_eq!(u16::from_le_bytes([out[20], out[21]]), 3, "IEEE float");
        let exported = dir.join("out.wav");
        std::fs::write(&exported, &out).unwrap();
        let mut reader = audio::open_audio(&exported).unwrap();
        assert_eq!(reader.frames(), original.len() as u64);
        assert_eq!(reader.sample_rate(), 16_000);
        let read = audio::read_all(reader.as_mut()).unwrap();
        #[allow(clippy::cast_possible_truncation)] // 試験: 16 bit の値を戻すだけ
        let decoded: Vec<i16> = read.iter().map(|v| (v * 32768.0).round() as i16).collect();
        assert_eq!(decoded, original);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 上限を超える録音はrf64で書き_どの位置からも同じ値を読める() {
        let dir = scratch("rf64");
        let path = dir.join("a.wav");
        std::fs::write(&path, pcm16_wav(16_000, &samples())).unwrap();
        let source = AudioSource::file(&path);
        // 上限を小さくして、短い録音で 4 GB を超えたときの経路を通す。
        let (mut small, mut large) = (Vec::new(), Vec::new());
        write_wav_within(open_reader(&source).unwrap().as_mut(), &mut small, u32::MAX).unwrap();
        write_wav_within(open_reader(&source).unwrap().as_mut(), &mut large, 1_000).unwrap();
        assert_eq!((&small[..4], &large[..4]), (&b"RIFF"[..], &b"RF64"[..]));
        assert_eq!(small[58..], large[94..]);

        let written = dir.join("large.wav");
        std::fs::write(&written, &large).unwrap();
        let mut expected = audio::open_source(&source).unwrap();
        let mut actual = audio::open_audio(&written).unwrap();
        assert_eq!(actual.frames(), expected.frames());
        for start in [0, 777, 1_599] {
            let (mut a, mut b) = (Vec::new(), Vec::new());
            assert_eq!(
                actual.read_at(start, 300, &mut a).unwrap(),
                expected.read_at(start, 300, &mut b).unwrap()
            );
            assert_eq!(a, b);
        }
        // もう一度書き出しても、RF64 のまま同じバイト列になる。
        let mut again = Vec::new();
        export_wav(&AudioSource::file(&written), &mut again).unwrap();
        assert_eq!(again, large);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod copy_tests {
    use super::*;

    fn writer(path: &Path, raw_copy_limit: u64) -> Writer {
        Writer {
            zip: ZipWriter::new(BufWriter::new(File::create(path).unwrap())),
            entries: Vec::new(),
            raw_copy_limit,
        }
    }

    /// 展開して書き直しても、圧縮済みのまま写しても、中身と Manifest の記録は同じ。
    #[test]
    fn 前のファイルのエントリをどちらの写し方でも同じ中身で写す() {
        let path = |name: &str| {
            std::env::temp_dir().join(format!("vdoc-copy-{}-{name}.zip", std::process::id()))
        };
        let old = path("old");
        let mut w = writer(&old, RAW_COPY_LIMIT);
        w.bytes("a.json", false, b"{\"x\":true}").unwrap();
        w.entries[0].extra.insert("future".into(), true.into());
        let entry = w.entries[0].clone();
        w.zip.finish().unwrap().into_inner().unwrap();

        for limit in [0, RAW_COPY_LIMIT] {
            let new = path(&format!("new-{limit}"));
            let open =
                |p: &Path| ZipArchive::new(io::BufReader::new(File::open(p).unwrap())).unwrap();
            let mut w = writer(&new, limit);
            copy_entry(&mut w, &mut open(&old), 0, entry.clone()).unwrap();
            if limit == 0 {
                let mut wrong = entry.clone();
                wrong.path = "b.json".into();
                wrong.sha256 = "0".repeat(64);
                let error = copy_entry(&mut w, &mut open(&old), 0, wrong).unwrap_err();
                assert_eq!(error.kind, VdocErrorKind::Corrupt);
            }
            assert_eq!(w.entries[0], entry);
            w.zip.finish().unwrap().into_inner().unwrap();
            let mut text = String::new();
            let mut archive = open(&new);
            let mut copied = archive.by_name("a.json").unwrap();
            assert_eq!(copied.size(), entry.size);
            copied.read_to_string(&mut text).unwrap();
            assert_eq!(text, "{\"x\":true}");
            drop(copied);
            std::fs::remove_file(&new).unwrap();
        }
        std::fs::remove_file(&old).unwrap();
    }
}
