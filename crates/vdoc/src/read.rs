//! .vdoc の安全な読み込み（16.9, 16.34.4, 16.34.17）。
//!
//! 何も書き換えない。検査の順: ZIP の中央ディレクトリ（件数・名前・重複・暗号化・圧縮方式・
//! サイズ・圧縮率）→ Manifest（形式・版）→ 全エントリの展開（CRC・サイズ・SHA-256）→
//! JSON（深さ・文字列長・形）→ 参照整合性（ID・話者・文字時刻・時間範囲・音声長）。

use messages::tr;
use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use audio::{AudioSource, ByteSlice};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use zip::{CompressionMethod, ZipArchive};

use crate::Speaker;
use crate::convert::{DocumentFiles, from_files};
use crate::error::{VdocError, VdocErrorKind, VdocResult, fail};
use crate::history::{self, BLOB_PREFIX, History, REVISIONS, RevisionsFile, blob_name, blob_sha};
use crate::limits::Limits;
use crate::model::{
    ALIGNMENT, AudioMeta, CHUNKS, Compression, FORMAT_MAJOR, FORMAT_NAME, LINEAGE, MANIFEST,
    Manifest, ManifestEntry, PROJECT, ProjectFile, ProjectMeta, REQUIRED, SPEAKERS, TRANSCRIPT,
};
use domain::{Id16, TranscriptDocument};

/// Manifest 自体の大きさの上限。
const MAX_MANIFEST_BYTES: u64 = 16 << 20;

/// コンテナ内の原本音声。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioEntry {
    pub meta: AudioMeta,
    /// 形式の拡張子（エントリ名から）。
    pub extension: String,
    /// コンテナ内のバイト範囲（無圧縮）。
    pub slice: ByteSlice,
    pub sha256: String,
}

impl AudioEntry {
    /// コンテナ `path` 内のこの音声を読む読み出し元。
    pub fn source(&self, path: &Path) -> AudioSource {
        AudioSource::slice(path, self.slice, self.extension.clone())
    }
}

/// 保存し直すときに戻す、このアプリが解釈しない部分（16.34.4）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Preserved {
    /// 知らないエントリの読み出し元（最後に開いた・保存した .vdoc）。
    pub source: Option<PathBuf>,
    /// 元ファイルの Minor 版。新しい Minor を開いて保存するときに版を後退させない。
    pub source_format_minor: Option<u32>,
    /// Manifest に載っている、このアプリが知らないエントリ（そのまま複製する）。
    pub unknown_entries: Vec<ManifestEntry>,
    pub manifest_extra: Map<String, Value>,
    pub project_extra: Map<String, Value>,
    /// エントリ名 → そのファイルの最上位の知らない項目。
    pub file_extra: HashMap<String, Map<String, Value>>,
}

/// 開いたときのファイルの状態（保存前に外部で更新されていないかを確かめる, 16.34.14）。
///
/// 大きさ・更新日時だけでは、同じ大きさで日時の粒度（FAT の 2 秒など）の内に書き換えられたときや、
/// 日時を保つ複製（`cp -p`・同期ソフト）を見逃す（ROBUST-001）。そこで次も比べる。
/// - ZIP の中央ディレクトリから末尾（ZIP64 の記録・EOCD・コメント）までの SHA-256
///   （GPT-ROBUST-001A）。中央ディレクトリには全エントリの名前・CRC32・大きさ・位置があるので、
///   どのエントリが変わってもここが変わる。位置は EOCD（と ZIP64 の EOCD）から求め、
///   長さ・位置は桁あふれを確かめて検証する。読む量はメタデータの大きさだけ（音声は読まない）。
///   壊れた・途中で切れた ZIP は `InvalidData`。
/// - ファイルの実体（Unix の device と inode）。別のファイルへの置き換え（一時ファイル + rename）・
///   削除して作り直しを見つける。Windows では取れないので `None`（大きさ・日時・中央ディレクトリで見る。
///   日時を戻した同じ大きさの書き換えでも、どれかのエントリの中身が変われば CRC32 が変わる）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub len: u64,
    pub modified: Option<SystemTime>,
    pub directory_sha256: [u8; 32],
    pub identity: Option<(u64, u64)>,
}

/// 中央ディレクトリとして読む大きさの上限（これを超える .vdoc は作らない。壊れたファイルで
/// 大きく読まないため）。
pub const MAX_DIRECTORY_BYTES: u64 = 64 * 1024 * 1024;

impl FileStamp {
    pub(crate) fn of(path: &Path) -> std::io::Result<Self> {
        let mut file = File::open(path)?;
        let meta = file.metadata()?;
        let len = meta.len();
        let start = central_directory_start(&mut file, len)?;
        let mut hasher = Sha256::new();
        file.seek(SeekFrom::Start(start))?;
        std::io::copy(&mut (&mut file).take(len - start), &mut hasher)?;
        Ok(Self {
            len,
            // A missing timestamp must not silently weaken optimistic concurrency
            // checks into length-only comparisons.
            modified: Some(meta.modified()?),
            directory_sha256: hasher.finalize().into(),
            identity: identity(&meta),
        })
    }
}

/// 指紋を取れない: ZIP として読めなければ「.vdoc でない」、それ以外は入出力の失敗。
fn stamp_error(e: &std::io::Error) -> VdocError {
    if e.kind() == std::io::ErrorKind::InvalidData {
        VdocError::new(VdocErrorKind::NotVdoc, tr!("vdocRead.stampError", e = e))
    } else {
        VdocError::io(tr!("vdocRead.stampError2"), e)
    }
}

fn invalid_zip(reason: &str) -> std::io::Error {
    std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        tr!("vdocRead.invalidZip", reason = reason),
    )
}

fn read_at(file: &mut File, offset: u64, buf: &mut [u8]) -> std::io::Result<()> {
    file.seek(SeekFrom::Start(offset))?;
    file.read_exact(buf)
}

fn le_u16(b: &[u8], at: usize) -> u64 {
    u64::from(u16::from_le_bytes([b[at], b[at + 1]]))
}

fn le_u32(b: &[u8], at: usize) -> u64 {
    u64::from(u32::from_le_bytes(
        b[at..at + 4].try_into().expect("4 バイト"),
    ))
}

fn le_u64(b: &[u8], at: usize) -> u64 {
    u64::from_le_bytes(b[at..at + 8].try_into().expect("8 バイト"))
}

const EOCD_LEN: usize = 22;
const EOCD_SIG: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
const ZIP64_LOCATOR_LEN: usize = 20;
const ZIP64_LOCATOR_SIG: [u8; 4] = [0x50, 0x4b, 0x06, 0x07];
const ZIP64_EOCD_LEN: usize = 56;
const ZIP64_EOCD_SIG: [u8; 4] = [0x50, 0x4b, 0x06, 0x06];

/// 中央ディレクトリの始まり（ファイル内の位置）。EOCD を末尾から探し（コメントは最大 64 KiB）、
/// ZIP64 なら ZIP64 の EOCD から読む。中央ディレクトリは EOCD（ZIP64 なら ZIP64 の EOCD）の
/// 直前にあるはずなので、記録された大きさを引いた位置を始まりとする（前に何か付いた ZIP も扱える）。
fn central_directory_start(file: &mut File, len: u64) -> std::io::Result<u64> {
    let max_window = EOCD_LEN + usize::from(u16::MAX);
    let window = usize::try_from(len).map_or(max_window, |len| len.min(max_window));
    if window < EOCD_LEN {
        return Err(invalid_zip(tr!("vdocRead.centralDirectoryStart")));
    }
    let mut tail = vec![0_u8; window];
    let tail_pos = len - window as u64;
    read_at(file, tail_pos, &mut tail)?;
    // 末尾から探し、コメント長が残りとちょうど合う EOCD を採る。
    let eocd_in_tail = (0..=window - EOCD_LEN)
        .rev()
        .find(|&i| {
            tail[i..i + 4] == EOCD_SIG
                && i as u64 + EOCD_LEN as u64 + le_u16(&tail, i + 20) == window as u64
        })
        .ok_or_else(|| invalid_zip(tr!("vdocRead.centralDirectoryStart2")))?;
    let eocd = &tail[eocd_in_tail..];
    let eocd_pos = tail_pos + eocd_in_tail as u64;
    let (mut entries, mut dir_size, mut dir_offset) =
        (le_u16(eocd, 10), le_u32(eocd, 12), le_u32(eocd, 16));
    let mut dir_end = eocd_pos;
    let zip64 = entries == 0xffff || dir_size == 0xffff_ffff || dir_offset == 0xffff_ffff;
    if zip64 {
        let locator_pos = eocd_pos
            .checked_sub(ZIP64_LOCATOR_LEN as u64)
            .ok_or_else(|| invalid_zip(tr!("vdocRead.centralDirectoryStart3")))?;
        let mut locator = [0_u8; ZIP64_LOCATOR_LEN];
        read_at(file, locator_pos, &mut locator)?;
        if locator[..4] != ZIP64_LOCATOR_SIG {
            return Err(invalid_zip(tr!("vdocRead.centralDirectoryStart3")));
        }
        let record_pos = le_u64(&locator, 8);
        if record_pos
            .checked_add(ZIP64_EOCD_LEN as u64)
            .is_none_or(|end| end > locator_pos)
        {
            return Err(invalid_zip(tr!("vdocRead.centralDirectoryStart4")));
        }
        let mut record = [0_u8; ZIP64_EOCD_LEN];
        read_at(file, record_pos, &mut record)?;
        if record[..4] != ZIP64_EOCD_SIG {
            return Err(invalid_zip(tr!("vdocRead.centralDirectoryStart5")));
        }
        entries = le_u64(&record, 32);
        dir_size = le_u64(&record, 40);
        dir_offset = le_u64(&record, 48);
        dir_end = record_pos;
    }
    if dir_size > MAX_DIRECTORY_BYTES {
        return Err(invalid_zip(tr!("vdocRead.centralDirectoryStart6")));
    }
    let start = dir_end
        .checked_sub(dir_size)
        .ok_or_else(|| invalid_zip(tr!("vdocRead.centralDirectoryStart7")))?;
    // 記録された位置は、前に付いたデータの分だけ実際より小さいことはあっても大きくはない。
    if dir_offset > start || (entries == 0) != (dir_size == 0) {
        return Err(invalid_zip(tr!("vdocRead.centralDirectoryStart8")));
    }
    Ok(start)
}

#[cfg(unix)]
#[allow(clippy::unnecessary_wraps)] // Windows 版と同じ形にする
fn identity(meta: &std::fs::Metadata) -> Option<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    Some((meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
#[allow(clippy::unnecessary_wraps)]
fn identity(_meta: &std::fs::Metadata) -> Option<(u64, u64)> {
    None
}

/// 開いたプロジェクト。
#[derive(Debug, Clone)]
pub struct OpenedProject {
    pub path: PathBuf,
    pub manifest: Manifest,
    pub meta: ProjectMeta,
    pub document: TranscriptDocument,
    pub speakers: Vec<Speaker>,
    pub audio: Option<AudioEntry>,
    /// プロジェクトの ASR 設定。
    pub settings: crate::ProjectSettings,
    /// メタ情報（版 1.7 より前のファイルなら空）。
    pub metadata: crate::ProjectMetadata,
    pub preserved: Preserved,
    pub stamp: FileStamp,
    /// 保存履歴（版 1.0 のファイルなら空）。
    pub history: History,
    /// 発話単位の変更履歴（版 1.6 より前のファイル・読めないときは空）。
    pub changes: crate::ChangeLog,
}

/// 既定の上限で開く。
pub fn open(path: &Path) -> VdocResult<OpenedProject> {
    open_with_limits(path, &Limits::default())
}

#[derive(Debug, Clone)]
struct EntryInfo {
    index: usize,
    size: u64,
    compression: Compression,
}

fn unsafe_<T>(message: impl Into<String>) -> VdocResult<T> {
    fail(VdocErrorKind::Unsafe, message)
}

fn corrupt<T>(message: impl Into<String>) -> VdocResult<T> {
    fail(VdocErrorKind::Corrupt, message)
}

fn zip_error(context: &str, error: &zip::result::ZipError) -> VdocError {
    match error {
        zip::result::ZipError::Io(io) => VdocError::io(context, io),
        other => VdocError::new(VdocErrorKind::Corrupt, format!("{context}: {other}")),
    }
}

/// エントリ名の検査（Zip Slip・絶対パス・ドライブ・制御文字を拒否）。
pub(crate) fn check_name(raw: &[u8], limits: &Limits) -> VdocResult<String> {
    let Ok(name) = std::str::from_utf8(raw) else {
        return unsafe_(tr!("vdocRead.checkName"));
    };
    let bad = name.is_empty()
        || raw.len() > limits.max_name_bytes
        || name.starts_with('/')
        || name.ends_with('/')
        || name.contains(['\\', ':'])
        || name.chars().any(char::is_control)
        || name
            .split('/')
            .any(|c| c.is_empty() || c == "." || c == ".." || c.ends_with([' ', '.']));
    if bad {
        return unsafe_(tr!(
            "vdocRead.checkName2",
            name = format_args!("{:?}", name)
        ));
    }
    Ok(name.to_owned())
}

/// JSON の入れ子の深さと文字列の長さを、解析の前に数える。
pub(crate) fn check_json_shape(bytes: &[u8], limits: &Limits, name: &str) -> VdocResult<()> {
    let (mut depth, mut in_string, mut escaped, mut string_len) = (0usize, false, false, 0usize);
    for &b in bytes {
        if in_string {
            string_len += 1;
            if string_len > limits.max_string_bytes {
                return unsafe_(tr!("vdocRead.checkJsonShape", name = name));
            }
            if escaped {
                escaped = false;
            } else if b == b'\\' {
                escaped = true;
            } else if b == b'"' {
                in_string = false;
            }
            continue;
        }
        match b {
            b'"' => {
                in_string = true;
                string_len = 0;
            }
            b'[' | b'{' => {
                depth += 1;
                if depth > limits.max_json_depth {
                    return unsafe_(tr!("vdocRead.checkJsonShape2", name = name));
                }
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Ok(())
}

fn parse_json<T: DeserializeOwned>(bytes: &[u8], limits: &Limits, name: &str) -> VdocResult<T> {
    crate::progress::check()?;
    check_json_shape(bytes, limits, name)?;
    crate::progress::check()?;
    serde_json::from_slice(bytes).map_err(|e| {
        VdocError::new(
            VdocErrorKind::Schema,
            tr!("vdocRead.parseJson", name = name, e = e),
        )
    })
}

/// 「Major.Minor」を読む。
pub(crate) fn parse_version(value: &str) -> Option<(u32, u32)> {
    let (major, minor) = value.split_once('.')?;
    let digits = |s: &str| !s.is_empty() && s.len() <= 9 && s.bytes().all(|b| b.is_ascii_digit());
    if !digits(major) || !digits(minor) {
        return None;
    }
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// 展開して確かめたエントリ。
struct Digested {
    sha256: String,
    size: u64,
    bytes: Option<Vec<u8>>,
    /// コンテナ内のデータの先頭。
    start: Option<u64>,
}

struct Container {
    zip: ZipArchive<BufReader<File>>,
    entries: HashMap<String, EntryInfo>,
}

impl Container {
    fn open(path: &Path, limits: &Limits) -> VdocResult<Self> {
        let file = File::open(path).map_err(|e| VdocError::io(tr!("vdocRead.stampError2"), &e))?;
        let mut zip = ZipArchive::new(BufReader::new(file)).map_err(|e| match e {
            zip::result::ZipError::Io(io) => VdocError::io(tr!("vdocRead.open"), &io),
            other => VdocError::new(VdocErrorKind::NotVdoc, tr!("vdocRead.open2", other = other)),
        })?;
        if zip.len() > limits.max_entries {
            return unsafe_(tr!("vdocRead.open3", count = zip.len()));
        }
        let mut entries = HashMap::new();
        let mut folded = HashSet::new();
        for index in 0..zip.len() {
            let f = zip
                .by_index_raw(index)
                .map_err(|e| zip_error(tr!("vdocRead.open4"), &e))?;
            let name = check_name(f.name_raw(), limits)?;
            if !folded.insert(name.to_lowercase()) {
                return unsafe_(tr!("vdocRead.open5", name = name));
            }
            if f.encrypted() {
                return unsafe_(tr!("vdocRead.open6", name = name));
            }
            if f.is_dir() || f.is_symlink() {
                return unsafe_(tr!("vdocRead.open7", name = name));
            }
            let compression = match f.compression() {
                CompressionMethod::Stored => Compression::Stored,
                CompressionMethod::Deflated => Compression::Deflated,
                other => return unsafe_(tr!("vdocRead.open8", other = other, name = name)),
            };
            let size = f.size();
            if compression == Compression::Stored && f.compressed_size() != size {
                return corrupt(tr!("vdocRead.open9", name = name));
            }
            if compression == Compression::Deflated
                && size > limits.ratio_floor_bytes
                && size / f.compressed_size().max(1) > limits.max_ratio
            {
                return unsafe_(tr!("vdocRead.open10", name = name));
            }
            entries.insert(
                name,
                EntryInfo {
                    index,
                    size,
                    compression,
                },
            );
        }
        Ok(Self { zip, entries })
    }

    /// 展開しながら SHA-256 を求め、展開後の大きさが宣言どおりかを確かめる（CRC は ZIP が検査）。
    /// `keep` が `Some(上限)` なら中身を返す。
    fn digest(&mut self, name: &str, keep: Option<u64>) -> VdocResult<Digested> {
        let info = self.entries[name].clone();
        if let Some(max) = keep
            && info.size > max
        {
            return unsafe_(tr!("vdocRead.digest", name = name, size = info.size));
        }
        let mut f = self
            .zip
            .by_index(info.index)
            .map_err(|e| zip_error(&tr!("vdocRead.digest2", name = name), &e))?;
        let mut hasher = Sha256::new();
        let mut kept = keep.map(|_| Vec::with_capacity(usize::try_from(info.size).unwrap_or(0)));
        let mut buffer = vec![0u8; 1 << 16];
        let mut total = 0u64;
        loop {
            let n = f
                .read(&mut buffer)
                .map_err(|e| VdocError::new(VdocErrorKind::Corrupt, format!("{name}: {e}")))?;
            if n == 0 {
                break;
            }
            total += n as u64;
            if total > info.size {
                return corrupt(tr!("vdocRead.digest3", name = name));
            }
            hasher.update(&buffer[..n]);
            crate::progress::advance(n as u64);
            crate::progress::check()?;
            if let Some(kept) = &mut kept {
                kept.extend_from_slice(&buffer[..n]);
            }
        }
        if total != info.size {
            return corrupt(tr!("vdocRead.digest3", name = name));
        }
        Ok(Digested {
            sha256: hex(&hasher.finalize()),
            size: total,
            bytes: kept,
            start: f.data_start(),
        })
    }
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    bytes.iter().fold(String::with_capacity(64), |mut s, b| {
        let _ = write!(s, "{b:02x}");
        s
    })
}

/// Bound the aggregate expanded size, including opaque entries that are preserved
/// without parsing. Audio has its own larger limit; every other entry shares the
/// document/history budget.
fn check_expanded_totals<'a>(
    entries: impl IntoIterator<Item = (&'a str, u64)>,
    audio_entry: Option<&str>,
    limits: &Limits,
) -> VdocResult<()> {
    let mut non_audio_total = 0u64;
    for (name, size) in entries {
        if name == MANIFEST {
            if size > MAX_MANIFEST_BYTES {
                return unsafe_(tr!("vdocRead.checkExpandedTotals"));
            }
            continue;
        }
        if Some(name) == audio_entry {
            if size > limits.max_audio_bytes {
                return unsafe_(tr!("vdocRead.checkExpandedTotals2"));
            }
            continue;
        }
        non_audio_total = non_audio_total.checked_add(size).ok_or_else(|| {
            VdocError::new(VdocErrorKind::Unsafe, tr!("vdocRead.checkExpandedTotals3"))
        })?;
        if non_audio_total > limits.max_total_bytes {
            return unsafe_(tr!("vdocRead.checkExpandedTotals4"));
        }
    }
    Ok(())
}

fn check_manifest(manifest: &Manifest, container: &Container) -> VdocResult<()> {
    if manifest.format != FORMAT_NAME {
        return fail(
            VdocErrorKind::NotVdoc,
            tr!(
                "vdocRead.checkManifest",
                format = format_args!("{:?}", manifest.format)
            ),
        );
    }
    let Some((major, _)) = parse_version(&manifest.format_version) else {
        return fail(
            VdocErrorKind::Schema,
            tr!(
                "vdocRead.checkManifest2",
                format_version = format_args!("{:?}", manifest.format_version)
            ),
        );
    };
    if major != FORMAT_MAJOR {
        return fail(
            VdocErrorKind::UnsupportedVersion,
            tr!(
                "vdocRead.checkManifest3",
                format_version = manifest.format_version
            ),
        );
    }
    let mut listed = HashSet::new();
    for entry in &manifest.entries {
        if entry.path == MANIFEST || !listed.insert(entry.path.as_str()) {
            return corrupt(tr!("vdocRead.checkManifest4", path = entry.path));
        }
        let Some(info) = container.entries.get(&entry.path) else {
            return corrupt(tr!("vdocRead.checkManifest5", path = entry.path));
        };
        if info.size != entry.size || info.compression != entry.compression {
            return corrupt(tr!("vdocRead.checkManifest6", path = entry.path));
        }
        if entry.sha256.len() != 64 || !entry.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return corrupt(tr!("vdocRead.checkManifest7", path = entry.path));
        }
    }
    if let Some(stray) = container
        .entries
        .keys()
        .find(|n| *n != MANIFEST && !listed.contains(n.as_str()))
    {
        return unsafe_(tr!("vdocRead.checkManifest8", stray = stray));
    }
    for required in REQUIRED {
        if !listed.contains(required) {
            return corrupt(tr!("vdocRead.checkManifest9", required = required));
        }
    }
    Ok(())
}

/// 上限を指定して開く。
/// 読み手が知っている項目（それ以外は未知として保存し直す）。
fn known_entries<'a>(manifest: &'a Manifest, audio: Option<&'a str>) -> HashSet<&'a str> {
    [
        MANIFEST,
        PROJECT,
        CHUNKS,
        TRANSCRIPT,
        ALIGNMENT,
        SPEAKERS,
        LINEAGE,
        REVISIONS,
        crate::changes::CHANGES,
    ]
    .into_iter()
    .chain(audio)
    .chain(
        manifest
            .entries
            .iter()
            .map(|e| e.path.as_str())
            .filter(|p| p.starts_with(BLOB_PREFIX)),
    )
    .collect()
}

pub fn open_with_limits(path: &Path, limits: &Limits) -> VdocResult<OpenedProject> {
    let stamp = FileStamp::of(path).map_err(|e| stamp_error(&e))?;
    let mut container = Container::open(path, limits)?;
    if !container.entries.contains_key(MANIFEST) {
        return fail(VdocErrorKind::NotVdoc, tr!("vdocRead.openWithLimits"));
    }
    let bytes = container.digest(MANIFEST, Some(MAX_MANIFEST_BYTES))?.bytes;
    let manifest: Manifest = parse_json(&bytes.unwrap_or_default(), limits, MANIFEST)?;
    check_manifest(&manifest, &container)?;
    crate::progress::reserve(manifest.entries.iter().map(|e| e.size).sum());

    let project_bytes = verified(&mut container, &manifest, PROJECT, limits, &mut 0)?;
    let project: ProjectFile = parse_json(&project_bytes, limits, PROJECT)?;
    crate::applied::validate_project_extra(&project.extra)?;
    crate::recovery_binding::validate_project_extra(&project.extra)?;
    check_expanded_totals(
        container
            .entries
            .iter()
            .map(|(name, info)| (name.as_str(), info.size)),
        project.audio.as_ref().map(|audio| audio.entry.as_str()),
        limits,
    )?;
    let Some(project_id) = Id16::parse(&project.project_id) else {
        return fail(VdocErrorKind::Reference, tr!("vdocRead.openWithLimits2"));
    };
    crate::recovery_binding::validate_project_identity(&project.extra, &project_id.to_string())?;
    check_settings(&project.asr_settings)?;
    check_project_metadata(&project)?;

    let audio = match &project.audio {
        Some(meta) => Some(audio_entry(
            &mut container,
            &manifest,
            &project,
            meta,
            limits,
        )?),
        None => None,
    };

    let mut total = project_bytes.len() as u64;
    let mut files = read_document_files(&mut container, &manifest, limits, &mut total)?;
    let (history, revisions_extra) = read_history(&mut container, &manifest, limits, &mut total)?;
    let changes = read_changes(&mut container, &manifest, limits, &mut total);
    let known = known_entries(&manifest, audio.as_ref().map(|a| a.meta.entry.as_str()));
    let unknown_entries = unknown_entries(&mut container, &manifest, &known, limits)?;

    let file_extra = [
        (CHUNKS, std::mem::take(&mut files.chunks.extra)),
        (TRANSCRIPT, std::mem::take(&mut files.transcript.extra)),
        (ALIGNMENT, std::mem::take(&mut files.alignment.extra)),
        (SPEAKERS, std::mem::take(&mut files.speakers.extra)),
        (LINEAGE, std::mem::take(&mut files.lineage.extra)),
        (REVISIONS, revisions_extra),
    ]
    .into_iter()
    .filter(|(_, extra)| !extra.is_empty())
    .map(|(name, extra)| (name.to_owned(), extra))
    .collect();
    let (document, speakers) = from_files(
        files,
        project.sample_rate,
        audio.as_ref().map(|a| a.meta.frames),
        limits,
    )?;

    Ok(OpenedProject {
        path: path.to_path_buf(),
        meta: ProjectMeta {
            project_id,
            title: project.title,
            created_at: manifest.created_at.clone(),
            created_by: manifest.created_by.clone(),
        },
        document,
        speakers,
        audio,
        settings: project.asr_settings,
        metadata: project.metadata,
        preserved: Preserved {
            source: Some(path.to_path_buf()),
            source_format_minor: crate::read::parse_version(&manifest.format_version)
                .map(|(_, minor)| minor),
            unknown_entries,
            manifest_extra: manifest.extra.clone(),
            project_extra: project.extra,
            file_extra,
        },
        manifest,
        stamp,
        history,
        changes,
    })
}

/// 題名とメタ情報の検査。
fn check_project_metadata(project: &ProjectFile) -> VdocResult<()> {
    crate::check_title(project.title.as_deref())
        .and_then(|()| crate::check_metadata(&project.metadata))
        .or_else(|message| {
            fail(
                VdocErrorKind::Schema,
                tr!("vdocRead.checkProjectMetadata", message = message),
            )
        })
}

/// プロジェクトの ASR 設定の検査（数・長さ・制御文字・重複）。
fn check_settings(settings: &crate::ProjectSettings) -> VdocResult<()> {
    let bad = |message: &str| {
        fail(
            VdocErrorKind::Schema,
            tr!("vdocRead.checkSettings", message = message),
        )
    };
    if settings.dictionaries.len() > crate::MAX_PROJECT_DICTIONARIES {
        return bad(tr!("vdocRead.checkSettings2"));
    }
    if let Some(known) = &settings.known_speakers {
        if known.len() > crate::MAX_PROJECT_DICTIONARIES {
            return bad(tr!("vdocRead.checkSettings3"));
        }
        let mut seen = HashSet::new();
        for person in known {
            for text in [&person.id, &person.name] {
                if text.is_empty()
                    || text.chars().count() > 64
                    || text.chars().any(char::is_control)
                {
                    return bad(tr!("vdocRead.checkSettings4"));
                }
            }
            if !seen.insert(person.id.as_str()) {
                return bad(tr!("vdocRead.checkSettings5"));
            }
        }
    }
    let mut seen = HashSet::new();
    for dictionary in &settings.dictionaries {
        for text in [&dictionary.id, &dictionary.name] {
            if text.is_empty() || text.chars().count() > 64 || text.chars().any(char::is_control) {
                return bad(tr!("vdocRead.checkSettings6"));
            }
        }
        if !seen.insert(dictionary.id.as_str()) {
            return bad(tr!("vdocRead.checkSettings7"));
        }
    }
    Ok(())
}

/// 保存履歴（`history/revisions.json` と中身）を読んで検査する。無ければ空。
fn read_history(
    container: &mut Container,
    manifest: &Manifest,
    limits: &Limits,
    total: &mut u64,
) -> VdocResult<(History, Map<String, Value>)> {
    // 中身: 名前の SHA-256 と Manifest の SHA-256 が同じで、展開した中身もそれに合うこと。
    let mut blobs = HashSet::new();
    for entry in manifest
        .entries
        .iter()
        .filter(|e| e.path.starts_with(BLOB_PREFIX))
    {
        if blob_sha(&entry.path) != Some(entry.sha256.as_str()) {
            return corrupt(tr!("vdocRead.readHistory", path = entry.path));
        }
        if entry.size > limits.max_entry_bytes {
            return unsafe_(tr!("vdocRead.readHistory2", path = entry.path));
        }
        *total += entry.size;
        if *total > limits.max_total_bytes {
            return unsafe_(tr!("vdocRead.checkExpandedTotals3"));
        }
        if container.digest(&entry.path, None)?.sha256 != entry.sha256 {
            return corrupt(tr!("vdocRead.readHistory3", path = entry.path));
        }
        blobs.insert(entry.sha256.clone());
    }
    if manifest.entry(REVISIONS).is_none() {
        return Ok((History::default(), Map::new()));
    }
    let bytes = verified(container, manifest, REVISIONS, limits, total)?;
    let file: RevisionsFile = parse_json(&bytes, limits, REVISIONS)?;
    let history = history::from_file(&file, limits.max_revisions, |sha| blobs.contains(sha))?;
    Ok((history, file.extra))
}

/// 変更履歴を読む。任意のエントリなので、無い・壊れている・形が違うときは空にする
/// （文書は開ける。次の保存で新しい履歴を書く）。
fn read_changes(
    container: &mut Container,
    manifest: &Manifest,
    limits: &Limits,
    total: &mut u64,
) -> crate::ChangeLog {
    if manifest.entry(crate::changes::CHANGES).is_none() {
        return crate::ChangeLog::default();
    }
    verified(container, manifest, crate::changes::CHANGES, limits, total)
        .and_then(|bytes| parse_json(&bytes, limits, crate::changes::CHANGES))
        .unwrap_or_default()
}

/// 戻した Revision の文書。
#[derive(Debug, Clone)]
pub struct RestoredRevision {
    pub document: TranscriptDocument,
    pub speakers: Vec<Speaker>,
}

/// .vdoc `path` に記録された Revision `id` の文書を読む（16.4）。ファイルは変えない。
///
/// Manifest・`project.json`・保存履歴・その Revision の中身だけを検査して読む
/// （音声は開いたときに検査済みで、Revision の間で変わらない）。
pub fn load_revision(path: &Path, id: Id16) -> VdocResult<RestoredRevision> {
    load_revision_with_limits(path, id, &Limits::default())
}

/// 上限を指定して [`load_revision`]。
pub fn load_revision_with_limits(
    path: &Path,
    id: Id16,
    limits: &Limits,
) -> VdocResult<RestoredRevision> {
    let mut container = Container::open(path, limits)?;
    if !container.entries.contains_key(MANIFEST) {
        return fail(VdocErrorKind::NotVdoc, tr!("vdocRead.openWithLimits"));
    }
    let bytes = container.digest(MANIFEST, Some(MAX_MANIFEST_BYTES))?.bytes;
    let manifest: Manifest = parse_json(&bytes.unwrap_or_default(), limits, MANIFEST)?;
    check_manifest(&manifest, &container)?;
    let mut total = 0;
    let project: ProjectFile = parse_json(
        &verified(&mut container, &manifest, PROJECT, limits, &mut total)?,
        limits,
        PROJECT,
    )?;
    if manifest.entry(REVISIONS).is_none() {
        return fail(
            VdocErrorKind::Reference,
            tr!("vdocRead.loadRevisionWithLimits"),
        );
    }
    let file: RevisionsFile = parse_json(
        &verified(&mut container, &manifest, REVISIONS, limits, &mut total)?,
        limits,
        REVISIONS,
    )?;
    let history = history::from_file(&file, limits.max_revisions, |sha| {
        manifest.entry(&blob_name(sha)).is_some()
    })?;
    let Some(revision) = history.get(id) else {
        return fail(
            VdocErrorKind::Reference,
            tr!("vdocRead.loadRevisionWithLimits2", id = id),
        );
    };
    let mut read = |name: &str| -> VdocResult<Vec<u8>> {
        let sha = &revision.files[name];
        verified(
            &mut container,
            &manifest,
            &blob_name(sha),
            limits,
            &mut total,
        )
    };
    let files = DocumentFiles {
        chunks: parse_json(&read(CHUNKS)?, limits, CHUNKS)?,
        transcript: parse_json(&read(TRANSCRIPT)?, limits, TRANSCRIPT)?,
        alignment: parse_json(&read(ALIGNMENT)?, limits, ALIGNMENT)?,
        speakers: parse_json(&read(SPEAKERS)?, limits, SPEAKERS)?,
        lineage: parse_json(&read(LINEAGE)?, limits, LINEAGE)?,
    };
    let (document, speakers) = from_files(
        files,
        project.sample_rate,
        project.audio.as_ref().map(|a| a.frames),
        limits,
    )?;
    Ok(RestoredRevision { document, speakers })
}

/// 原本音声: Manifest に必須として載り、無圧縮で、`audio/original.<ext>` であること。
fn audio_entry(
    container: &mut Container,
    manifest: &Manifest,
    project: &ProjectFile,
    meta: &AudioMeta,
    limits: &Limits,
) -> VdocResult<AudioEntry> {
    // 音声: Manifest に必須として載り、無圧縮で、`audio/original.<ext>` であること。
    let extension = meta
        .entry
        .strip_prefix("audio/original.")
        .filter(|e| !e.is_empty() && !e.contains(['/', '.']))
        .map(str::to_owned);
    let entry = manifest.entry(&meta.entry);
    let (Some(extension), Some(entry)) = (extension, entry) else {
        return corrupt(tr!("vdocRead.audioEntry", entry = meta.entry));
    };
    if entry.compression != Compression::Stored || !entry.required {
        return corrupt(tr!("vdocRead.audioEntry2"));
    }
    if entry.size > limits.max_audio_bytes {
        return unsafe_(tr!("vdocRead.checkExpandedTotals2"));
    }
    if meta.sample_rate != project.sample_rate || meta.channels == 0 {
        return fail(VdocErrorKind::Reference, tr!("vdocRead.audioEntry3"));
    }
    let Digested {
        sha256,
        size,
        start,
        ..
    } = container.digest(&meta.entry, None)?;
    if sha256 != entry.sha256 {
        return corrupt(tr!("vdocRead.audioEntry4", entry = meta.entry));
    }
    let Some(offset) = start else {
        return corrupt(tr!("vdocRead.audioEntry5"));
    };
    Ok(AudioEntry {
        meta: meta.clone(),
        extension,
        slice: ByteSlice { offset, len: size },
        sha256,
    })
}

/// このアプリが知らないエントリ: 壊れていないことだけ確かめる（中身は解釈しない）。
fn unknown_entries(
    container: &mut Container,
    manifest: &Manifest,
    known: &HashSet<&str>,
    limits: &Limits,
) -> VdocResult<Vec<ManifestEntry>> {
    let mut unknown = Vec::new();
    for entry in &manifest.entries {
        if known.contains(entry.path.as_str()) {
            continue;
        }
        if entry.size > limits.max_entry_bytes {
            return unsafe_(tr!("vdocRead.readHistory2", path = entry.path));
        }
        if container.digest(&entry.path, None)?.sha256 != entry.sha256 {
            return corrupt(tr!("vdocRead.readHistory3", path = entry.path));
        }
        unknown.push(entry.clone());
    }
    Ok(unknown)
}

/// JSON エントリを読み、チェックサムと合計の上限を確かめる。
/// Parse each JSON entry before reading the next so raw payload buffers do not overlap.
fn read_document_files(
    container: &mut Container,
    manifest: &Manifest,
    limits: &Limits,
    total: &mut u64,
) -> VdocResult<DocumentFiles> {
    let mut read = |name: &str| verified(container, manifest, name, limits, total);
    Ok(DocumentFiles {
        chunks: {
            let bytes = read(CHUNKS)?;
            parse_json(&bytes, limits, CHUNKS)?
        },
        transcript: {
            let bytes = read(TRANSCRIPT)?;
            parse_json(&bytes, limits, TRANSCRIPT)?
        },
        alignment: {
            let bytes = read(ALIGNMENT)?;
            parse_json(&bytes, limits, ALIGNMENT)?
        },
        speakers: {
            let bytes = read(SPEAKERS)?;
            parse_json(&bytes, limits, SPEAKERS)?
        },
        lineage: {
            let bytes = read(LINEAGE)?;
            parse_json(&bytes, limits, LINEAGE)?
        },
    })
}

fn verified(
    container: &mut Container,
    manifest: &Manifest,
    name: &str,
    limits: &Limits,
    total: &mut u64,
) -> VdocResult<Vec<u8>> {
    let Some(entry) = manifest.entry(name) else {
        return corrupt(tr!("vdocRead.verified", name = name));
    };
    let Digested {
        sha256,
        size,
        bytes,
        ..
    } = container.digest(name, Some(limits.max_entry_bytes))?;
    if sha256 != entry.sha256 {
        return corrupt(tr!("vdocRead.verified2", name = name));
    }
    *total += size;
    if *total > limits.max_total_bytes {
        return unsafe_(tr!("vdocRead.checkExpandedTotals3"));
    }
    Ok(bytes.unwrap_or_default())
}

#[cfg(test)]
mod aggregate_limit_tests {
    use super::*;

    #[test]
    fn opaque_entries_share_the_aggregate_expansion_budget() {
        let limits = Limits {
            max_total_bytes: 100,
            max_audio_bytes: 1_000,
            ..Limits::default()
        };
        let entries = [
            ("manifest.json", 10),
            ("project.json", 20),
            ("chunks/chunks.json", 40),
            ("vendor/one.bin", 30),
            ("vendor/two.bin", 11),
        ];
        assert!(check_expanded_totals(entries, None, &limits).is_err());
    }

    #[test]
    fn audio_uses_its_own_limit_and_is_excluded_from_document_total() {
        let limits = Limits {
            max_total_bytes: 100,
            max_audio_bytes: 1_000,
            ..Limits::default()
        };
        let entries = [
            ("manifest.json", 10),
            ("audio/original.wav", 900),
            ("project.json", 50),
            ("vendor/opaque.bin", 50),
        ];
        assert!(check_expanded_totals(entries, Some("audio/original.wav"), &limits).is_ok());
        let too_large_audio = [("audio/original.wav", 1_001)];
        assert!(
            check_expanded_totals(too_large_audio, Some("audio/original.wav"), &limits).is_err()
        );
    }
}

/// GPT-ROBUST-001A: 指紋は中央ディレクトリ全体を覆い、壊れた ZIP を拒む。
#[cfg(test)]
mod stamp_tests {
    use super::*;
    use std::io::Write;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("vdoc-stamp-{}-{name}.zip", std::process::id()))
    }

    fn write_zip(path: &Path, entries: &[(String, Vec<u8>)]) {
        let mut zip = zip::ZipWriter::new(File::create(path).unwrap());
        let options =
            zip::write::SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
        for (name, data) in entries {
            zip.start_file(name.as_str(), options).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap();
    }

    fn start_of(bytes: &[u8]) -> std::io::Result<u64> {
        let path = temp(&format!("raw-{}", bytes.len()));
        std::fs::write(&path, bytes).unwrap();
        let mut file = File::open(&path).unwrap();
        let result = central_directory_start(&mut file, bytes.len() as u64);
        let _ = std::fs::remove_file(path);
        result
    }

    /// 中央ディレクトリが 64 KiB を超えても、先頭のエントリの同じ大きさの書き換え
    /// （日時は戻す）を見つける。固定の末尾 64 KiB では見えなかった場合。
    #[test]
    fn same_size_change_to_an_early_entry_is_seen_beyond_64_kib_of_directory() {
        let path = temp("large-dir");
        let long = "n".repeat(200);
        let mut entries: Vec<(String, Vec<u8>)> = (0..600)
            .map(|i| (format!("{long}/{i:04}"), vec![b'a'; 8]))
            .collect();
        write_zip(&path, &entries);
        let before = FileStamp::of(&path).unwrap();
        let start = central_directory_start(&mut File::open(&path).unwrap(), before.len).unwrap();
        assert!(
            before.len - start > 64 * 1024,
            "中央ディレクトリが 64 KiB を超える"
        );
        let modified = std::fs::metadata(&path).unwrap().modified().unwrap();
        entries[0].1 = vec![b'b'; 8];
        write_zip(&path, &entries);
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        let after = FileStamp::of(&path).unwrap();
        assert_eq!(after.len, before.len);
        assert_eq!(after.modified, before.modified);
        assert_ne!(after.directory_sha256, before.directory_sha256);
        let _ = std::fs::remove_file(path);
    }

    fn eocd(entries: u16, size: u32, offset: u32, comment: &[u8]) -> Vec<u8> {
        let mut b = EOCD_SIG.to_vec();
        b.extend_from_slice(&[0; 4]); // ディスク番号
        b.extend_from_slice(&entries.to_le_bytes());
        b.extend_from_slice(&entries.to_le_bytes());
        b.extend_from_slice(&size.to_le_bytes());
        b.extend_from_slice(&offset.to_le_bytes());
        b.extend_from_slice(&u16::try_from(comment.len()).unwrap().to_le_bytes());
        b.extend_from_slice(comment);
        b
    }

    #[test]
    fn eocd_with_comment_and_prefixed_data_is_located() {
        let mut bytes = b"PREFIX".to_vec();
        bytes.extend_from_slice(&[7; 46]); // 中央ディレクトリ（中身は見ない）
        bytes.extend(eocd(1, 46, 0, b"comment"));
        assert_eq!(start_of(&bytes).unwrap(), 6);
    }

    #[test]
    fn zip64_directory_is_located_from_the_zip64_record() {
        let mut bytes = vec![0_u8; 10]; // ローカルのエントリ（見ない）
        let dir_start = bytes.len() as u64;
        bytes.extend_from_slice(&[9; 30]);
        let record_pos = bytes.len() as u64;
        let mut record = ZIP64_EOCD_SIG.to_vec();
        record.extend_from_slice(&44_u64.to_le_bytes()); // 残りの大きさ
        record.extend_from_slice(&[0; 2 + 2 + 4 + 4]); // 版・ディスク番号
        record.extend_from_slice(&1_u64.to_le_bytes()); // このディスクの件数
        record.extend_from_slice(&1_u64.to_le_bytes()); // 件数
        record.extend_from_slice(&30_u64.to_le_bytes()); // 大きさ
        record.extend_from_slice(&dir_start.to_le_bytes()); // 位置
        assert_eq!(record.len(), ZIP64_EOCD_LEN);
        bytes.extend(record);
        bytes.extend_from_slice(&ZIP64_LOCATOR_SIG);
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(&record_pos.to_le_bytes());
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend(eocd(0xffff, 0xffff_ffff, 0xffff_ffff, b""));
        assert_eq!(start_of(&bytes).unwrap(), dir_start);
        // ZIP64 の記録の位置が範囲外。
        let at = bytes.len() - 22 - 20 + 8;
        bytes[at..at + 8].copy_from_slice(&u64::MAX.to_le_bytes());
        assert_eq!(
            start_of(&bytes).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
    }

    #[test]
    fn truncated_or_inconsistent_archives_are_rejected() {
        let invalid = |bytes: &[u8]| {
            assert_eq!(
                start_of(bytes).unwrap_err().kind(),
                std::io::ErrorKind::InvalidData,
                "{bytes:?}"
            );
        };
        invalid(b"short");
        let full = eocd(1, 46, 0, b"");
        invalid(&full[..full.len() - 1]); // EOCD が途中で切れた
        invalid(&eocd(1, 46, 0, b"")); // 大きさが EOCD の前に収まらない
        let mut bytes = vec![0_u8; 46];
        bytes.extend(eocd(1, 46, 10, b"")); // 位置が実際より後ろ
        invalid(&bytes);
        let mut bytes = vec![0_u8; 46];
        bytes.extend(eocd(0, 46, 0, b"")); // 件数 0 なのに大きさがある
        invalid(&bytes);
        let mut bytes = vec![0_u8; 46];
        bytes.extend(eocd(1, 46, 0, b"abc")); // コメント長が合わない（切れた）
        bytes.truncate(bytes.len() - 1);
        invalid(&bytes);
    }
}
