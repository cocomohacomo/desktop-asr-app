//! .vdoc の安全な読み込み（16.9, 16.34.4, 16.34.17）。
//!
//! 何も書き換えない。検査の順: ZIP の中央ディレクトリ（件数・名前・重複・暗号化・圧縮方式・
//! サイズ・圧縮率）→ Manifest（形式・版）→ 全エントリの展開（CRC・サイズ・SHA-256）→
//! JSON（深さ・文字列長・形）→ 参照整合性（ID・話者・文字時刻・時間範囲・音声長）。

use std::collections::{HashMap, HashSet};
use std::fs::File;
use std::io::{BufReader, Read};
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
/// - 末尾 [`TAIL_BYTES`] の SHA-256。.vdoc は ZIP で、末尾の中央ディレクトリに全エントリの CRC32・
///   大きさ・位置があるので、どのエントリが変わってもここが変わる。ファイル全体は読まない（音声が大きい）。
/// - ファイルの実体（Unix の device と inode）。別のファイルへの置き換え（一時ファイル + rename）を見つける。
///   Windows では取れないので `None`（大きさ・日時・末尾で見る）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FileStamp {
    pub len: u64,
    pub modified: Option<SystemTime>,
    pub tail_sha256: [u8; 32],
    pub identity: Option<(u64, u64)>,
}

/// [`FileStamp`] が中身を確かめる末尾の長さ。
pub const TAIL_BYTES: u64 = 64 * 1024;

impl FileStamp {
    pub(crate) fn of(path: &Path) -> std::io::Result<Self> {
        use std::io::{Seek, SeekFrom};
        let mut file = File::open(path)?;
        let meta = file.metadata()?;
        let len = meta.len();
        let mut tail = Vec::with_capacity(usize::try_from(len.min(TAIL_BYTES)).unwrap_or(0));
        file.seek(SeekFrom::Start(len.saturating_sub(TAIL_BYTES)))?;
        file.take(TAIL_BYTES).read_to_end(&mut tail)?;
        Ok(Self {
            len,
            // A missing timestamp must not silently weaken optimistic concurrency
            // checks into length-only comparisons.
            modified: Some(meta.modified()?),
            tail_sha256: Sha256::digest(&tail).into(),
            identity: identity(&meta),
        })
    }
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
    pub preserved: Preserved,
    pub stamp: FileStamp,
    /// 保存履歴（版 1.0 のファイルなら空）。
    pub history: History,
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
        return unsafe_("エントリ名が UTF-8 ではありません。");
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
        return unsafe_(format!("安全でないエントリ名です: {name:?}"));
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
                return unsafe_(format!("{name}: 文字列が長すぎます。"));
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
                    return unsafe_(format!("{name}: 入れ子が深すぎます。"));
                }
            }
            b']' | b'}' => depth = depth.saturating_sub(1),
            _ => {}
        }
    }
    Ok(())
}

fn parse_json<T: DeserializeOwned>(bytes: &[u8], limits: &Limits, name: &str) -> VdocResult<T> {
    check_json_shape(bytes, limits, name)?;
    serde_json::from_slice(bytes)
        .map_err(|e| VdocError::new(VdocErrorKind::Schema, format!("{name} の形が不正です: {e}")))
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
        let file = File::open(path).map_err(|e| VdocError::io("ファイルを開けません", &e))?;
        let mut zip = ZipArchive::new(BufReader::new(file)).map_err(|e| match e {
            zip::result::ZipError::Io(io) => VdocError::io("ファイルを読めません", &io),
            other => VdocError::new(
                VdocErrorKind::NotVdoc,
                format!(".vdoc（ZIP）として読めません: {other}"),
            ),
        })?;
        if zip.len() > limits.max_entries {
            return unsafe_(format!("エントリが多すぎます（{} 件）。", zip.len()));
        }
        let mut entries = HashMap::new();
        let mut folded = HashSet::new();
        for index in 0..zip.len() {
            let f = zip
                .by_index_raw(index)
                .map_err(|e| zip_error("エントリを読めません", &e))?;
            let name = check_name(f.name_raw(), limits)?;
            if !folded.insert(name.to_lowercase()) {
                return unsafe_(format!("エントリ名が重複しています: {name}"));
            }
            if f.encrypted() {
                return unsafe_(format!("暗号化されたエントリは扱えません: {name}"));
            }
            if f.is_dir() || f.is_symlink() {
                return unsafe_(format!("フォルダ・リンクのエントリは扱えません: {name}"));
            }
            let compression = match f.compression() {
                CompressionMethod::Stored => Compression::Stored,
                CompressionMethod::Deflated => Compression::Deflated,
                other => return unsafe_(format!("対応していない圧縮方式です（{other}）: {name}")),
            };
            let size = f.size();
            if compression == Compression::Stored && f.compressed_size() != size {
                return corrupt(format!("無圧縮エントリの大きさが合いません: {name}"));
            }
            if compression == Compression::Deflated
                && size > limits.ratio_floor_bytes
                && size / f.compressed_size().max(1) > limits.max_ratio
            {
                return unsafe_(format!("圧縮率が異常です（展開爆弾の疑い）: {name}"));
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
            return unsafe_(format!("{name} が大きすぎます（{} バイト）。", info.size));
        }
        let mut f = self
            .zip
            .by_index(info.index)
            .map_err(|e| zip_error(&format!("{name} を読めません"), &e))?;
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
                return corrupt(format!("{name} の大きさが宣言と違います。"));
            }
            hasher.update(&buffer[..n]);
            if let Some(kept) = &mut kept {
                kept.extend_from_slice(&buffer[..n]);
            }
        }
        if total != info.size {
            return corrupt(format!("{name} の大きさが宣言と違います。"));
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
                return unsafe_("Manifest が大きすぎます。");
            }
            continue;
        }
        if Some(name) == audio_entry {
            if size > limits.max_audio_bytes {
                return unsafe_("音声が大きすぎます。");
            }
            continue;
        }
        non_audio_total = non_audio_total
            .checked_add(size)
            .ok_or_else(|| VdocError::new(VdocErrorKind::Unsafe, "展開後の合計が大きすぎます。"))?;
        if non_audio_total > limits.max_total_bytes {
            return unsafe_("音声以外の展開後の合計が大きすぎます。");
        }
    }
    Ok(())
}

fn check_manifest(manifest: &Manifest, container: &Container) -> VdocResult<()> {
    if manifest.format != FORMAT_NAME {
        return fail(
            VdocErrorKind::NotVdoc,
            format!("形式が .vdoc ではありません: {:?}", manifest.format),
        );
    }
    let Some((major, _)) = parse_version(&manifest.format_version) else {
        return fail(
            VdocErrorKind::Schema,
            format!("版の形式が不正です: {:?}", manifest.format_version),
        );
    };
    if major != FORMAT_MAJOR {
        return fail(
            VdocErrorKind::UnsupportedVersion,
            format!(
                "この .vdoc の版（{}）には対応していません。新しいアプリで開いてください。",
                manifest.format_version
            ),
        );
    }
    let mut listed = HashSet::new();
    for entry in &manifest.entries {
        if entry.path == MANIFEST || !listed.insert(entry.path.as_str()) {
            return corrupt(format!("Manifest のエントリが不正です: {}", entry.path));
        }
        let Some(info) = container.entries.get(&entry.path) else {
            return corrupt(format!("{} がありません。", entry.path));
        };
        if info.size != entry.size || info.compression != entry.compression {
            return corrupt(format!(
                "{} の大きさ・圧縮方式が Manifest と違います。",
                entry.path
            ));
        }
        if entry.sha256.len() != 64 || !entry.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return corrupt(format!("{} のチェックサムの形式が不正です。", entry.path));
        }
    }
    if let Some(stray) = container
        .entries
        .keys()
        .find(|n| *n != MANIFEST && !listed.contains(n.as_str()))
    {
        return unsafe_(format!("Manifest に無いエントリがあります: {stray}"));
    }
    for required in REQUIRED {
        if !listed.contains(required) {
            return corrupt(format!("必須のエントリ {required} がありません。"));
        }
    }
    Ok(())
}

/// 上限を指定して開く。
pub fn open_with_limits(path: &Path, limits: &Limits) -> VdocResult<OpenedProject> {
    let stamp = FileStamp::of(path).map_err(|e| VdocError::io("ファイルを開けません", &e))?;
    let mut container = Container::open(path, limits)?;
    if !container.entries.contains_key(MANIFEST) {
        return fail(VdocErrorKind::NotVdoc, "manifest.json がありません。");
    }
    let bytes = container.digest(MANIFEST, Some(MAX_MANIFEST_BYTES))?.bytes;
    let manifest: Manifest = parse_json(&bytes.unwrap_or_default(), limits, MANIFEST)?;
    check_manifest(&manifest, &container)?;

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
        return fail(VdocErrorKind::Reference, "プロジェクトIDが不正です。");
    };
    crate::recovery_binding::validate_project_identity(&project.extra, &project_id.to_string())?;
    check_settings(&project.asr_settings)?;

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
    let files = read_document_files(&mut container, &manifest, limits, &mut total)?;
    let (history, revisions_extra) = read_history(&mut container, &manifest, limits, &mut total)?;
    let known: HashSet<&str> = [
        MANIFEST, PROJECT, CHUNKS, TRANSCRIPT, ALIGNMENT, SPEAKERS, LINEAGE, REVISIONS,
    ]
    .into_iter()
    .chain(audio.as_ref().map(|a| a.meta.entry.as_str()))
    .chain(
        manifest
            .entries
            .iter()
            .map(|e| e.path.as_str())
            .filter(|p| p.starts_with(BLOB_PREFIX)),
    )
    .collect();
    let unknown_entries = unknown_entries(&mut container, &manifest, &known, limits)?;

    let (document, speakers) = from_files(
        &files,
        project.sample_rate,
        audio.as_ref().map(|a| a.meta.frames),
        limits,
    )?;

    let file_extra = [
        (CHUNKS, files.chunks.extra),
        (TRANSCRIPT, files.transcript.extra),
        (ALIGNMENT, files.alignment.extra),
        (SPEAKERS, files.speakers.extra),
        (LINEAGE, files.lineage.extra),
        (REVISIONS, revisions_extra),
    ]
    .into_iter()
    .filter(|(_, extra)| !extra.is_empty())
    .map(|(name, extra)| (name.to_owned(), extra))
    .collect();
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
    })
}

/// プロジェクトの ASR 設定の検査（数・長さ・制御文字・重複）。
fn check_settings(settings: &crate::ProjectSettings) -> VdocResult<()> {
    let bad = |message: &str| {
        fail(
            VdocErrorKind::Schema,
            format!("ASR 設定が不正です: {message}"),
        )
    };
    if settings.dictionaries.len() > crate::MAX_PROJECT_DICTIONARIES {
        return bad("辞書が多すぎます。");
    }
    if let Some(known) = &settings.known_speakers {
        if known.len() > crate::MAX_PROJECT_DICTIONARIES {
            return bad("既知話者が多すぎます。");
        }
        let mut seen = HashSet::new();
        for person in known {
            for text in [&person.id, &person.name] {
                if text.is_empty()
                    || text.chars().count() > 64
                    || text.chars().any(char::is_control)
                {
                    return bad("既知話者の ID・名前が不正です。");
                }
            }
            if !seen.insert(person.id.as_str()) {
                return bad("同じ既知話者が 2 回あります。");
            }
        }
    }
    let mut seen = HashSet::new();
    for dictionary in &settings.dictionaries {
        for text in [&dictionary.id, &dictionary.name] {
            if text.is_empty() || text.chars().count() > 64 || text.chars().any(char::is_control) {
                return bad("辞書の ID・名前が不正です。");
            }
        }
        if !seen.insert(dictionary.id.as_str()) {
            return bad("同じ辞書が 2 回あります。");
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
            return corrupt(format!("{} の名前と中身が合いません。", entry.path));
        }
        if entry.size > limits.max_entry_bytes {
            return unsafe_(format!("{} が大きすぎます。", entry.path));
        }
        *total += entry.size;
        if *total > limits.max_total_bytes {
            return unsafe_("展開後の合計が大きすぎます。");
        }
        if container.digest(&entry.path, None)?.sha256 != entry.sha256 {
            return corrupt(format!("{} のチェックサムが合いません。", entry.path));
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
        return fail(VdocErrorKind::NotVdoc, "manifest.json がありません。");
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
            "このファイルには保存履歴がありません。",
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
            format!("保存履歴 {id} がありません。"),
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
        &files,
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
        return corrupt(format!("音声 {} がありません。", meta.entry));
    };
    if entry.compression != Compression::Stored || !entry.required {
        return corrupt("音声は必須・無圧縮のエントリでなければなりません。");
    }
    if entry.size > limits.max_audio_bytes {
        return unsafe_("音声が大きすぎます。");
    }
    if meta.sample_rate != project.sample_rate || meta.channels == 0 {
        return fail(
            VdocErrorKind::Reference,
            "音声の形式が文書の時間軸と合いません。",
        );
    }
    let Digested {
        sha256,
        size,
        start,
        ..
    } = container.digest(&meta.entry, None)?;
    if sha256 != entry.sha256 {
        return corrupt(format!("{} のチェックサムが合いません。", meta.entry));
    }
    let Some(offset) = start else {
        return corrupt("音声の位置を決められません。");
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
            return unsafe_(format!("{} が大きすぎます。", entry.path));
        }
        if container.digest(&entry.path, None)?.sha256 != entry.sha256 {
            return corrupt(format!("{} のチェックサムが合いません。", entry.path));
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
        return corrupt(format!("必須のエントリ {name} がありません。"));
    };
    let Digested {
        sha256,
        size,
        bytes,
        ..
    } = container.digest(name, Some(limits.max_entry_bytes))?;
    if sha256 != entry.sha256 {
        return corrupt(format!("{name} のチェックサムが合いません。"));
    }
    *total += size;
    if *total > limits.max_total_bytes {
        return unsafe_("展開後の合計が大きすぎます。");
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
