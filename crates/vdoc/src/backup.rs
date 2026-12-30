//! プロジェクトのバックアップ（10.3・16.5・16.18.9・16.18.10・16.19.14, AT-015）。
//!
//! - アプリ管理領域の `<root>/<プロジェクトID>/` に置く。音声は世代の間で 1 つを共有する
//!   （`<音声の SHA-256>.audio`）。世代ごとには、.vdoc から音声のバイト範囲を除いた残り（`<ID>.part`）と、
//!   作成日時・元プロジェクトID・保存世代・大きさ・SHA-256・元の場所・音声の位置の記録（`<ID>.json`）を持つ。
//!   残りの間に音声を戻すと、元の .vdoc とバイト単位で同じになる。大きさと SHA-256 は戻した全体のもの。
//! - 音声の無い .vdoc と、前の版のアプリが作った世代は `<ID>.vdoc`（完全な複製）。前の版の世代は
//!   [`BackupStore::compact`] が 1 つずつ今の形へ直す。
//! - 作成: 元を検査し（[`crate::open`]） → 残りを一時ファイルへ写して fsync → 置き場から読み直して組み立てた
//!   全体が元と 1 バイトも違わないことを確かめる → 名前を付ける → 記録を書く。SHA-256 は長い録音では
//!   1 回に数秒かかるので、元の検査と記録のための 2 回だけにする。共有の音声が無い・壊れて
//!   いるときは、検査に通った元のファイルから書き直す。検証に通ったものだけを有効な世代にする。
//! - 世代は 1 プロジェクトにつき最大 [`MAX_BACKUPS`] 件。新しい世代の検証が済んでから古い世代を消す。
//!   容量不足で書けないときだけ、最古の検証済み世代を先に消してやり直す（16.18.9）。
//!   元の .vdoc は消さない。
//! - 元のファイルが前回のバックアップから変わっていなければ（大きさ・更新時刻）作らない。
//! - 復元: 同じフォルダの一時ファイルに組み立てて検査してから、原子的に置き換える。共有の音声が壊れて
//!   いれば、復元先か元の .vdoc に同じ音声（SHA-256）が残っているときはそれを使う。
//!   置き換える前のファイルは別名で残す（16.18.10, 16.19.15）。

use messages::tr;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use domain::Id16;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::TEMP_PREFIX;
use crate::error::{VdocError, VdocErrorKind, VdocResult, fail};
use crate::read::{FileStamp, OpenedProject, hex, open};
use crate::time::now_iso8601;

/// 1 プロジェクトのバックアップの最大世代数（16.19.14）。
pub const MAX_BACKUPS: usize = 10;

/// 作成中のバックアップの名前の先頭。
const BACKUP_TEMP_PREFIX: &str = ".backup-";

/// バックアップ 1 世代の記録（`<ID>.json`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    /// 作成時刻のミリ秒と乱数（並べると作成順）。
    pub id: String,
    pub project_id: String,
    pub created_at: String,
    /// 保存世代（バックアップした .vdoc の今の Revision の世代。履歴が無ければ 0）。
    pub generation: u64,
    pub size: u64,
    pub sha256: String,
    /// バックアップした .vdoc の場所。
    pub source: String,
    /// 元のファイルの大きさと更新時刻（変わっていなければ次のバックアップを作らない）。
    pub source_len: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_modified_ms: Option<u64>,
    /// 世代の間で共有する音声。無ければ `<ID>.vdoc` が完全な複製。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub audio: Option<SharedAudio>,
}

/// 共有の音声と、.vdoc の中での位置。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedAudio {
    pub sha256: String,
    pub offset: u64,
    pub len: u64,
}

impl BackupInfo {
    /// 記録の値だけで分かる正しさ（ファイル名に使う値・範囲）。
    fn is_sound(&self) -> bool {
        self.id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            && self.audio.as_ref().is_none_or(|a| {
                a.sha256.len() == 64
                    && a.sha256.bytes().all(|b| b.is_ascii_hexdigit())
                    && a.offset
                        .checked_add(a.len)
                        .is_some_and(|end| end <= self.size)
            })
    }

    /// この世代だけのファイルの大きさ。
    fn own_len(&self) -> u64 {
        self.size - self.audio.as_ref().map_or(0, |a| a.len)
    }
}

/// バックアップの結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BackupOutcome {
    /// 新しい世代を作った。`pruned` は消した古い世代、`made_room` はそのうち容量を空けるために先に消したもの。
    Created {
        info: BackupInfo,
        pruned: Vec<BackupInfo>,
        made_room: Vec<BackupInfo>,
    },
    /// 前回のバックアップから元のファイルが変わっていない。
    Unchanged(BackupInfo),
}

/// 復元の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RestoreOutcome {
    pub path: PathBuf,
    /// 置き換える前のファイルを残した場所（元が無ければ無し）。
    pub kept: Option<PathBuf>,
}

/// アプリ管理領域のバックアップ置き場。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupStore {
    root: PathBuf,
}

fn io_error(context: &str) -> impl Fn(io::Error) -> VdocError + '_ {
    move |e| VdocError::io(context, &e)
}

fn millis(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// `input` をすべて `output` へ写し、大きさと SHA-256 を求める。
fn copy_hashing(mut input: impl Read, output: &mut dyn Write) -> io::Result<(u64, String)> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    let mut size = 0u64;
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        output.write_all(&buffer[..n])?;
        hasher.update(&buffer[..n]);
        size += n as u64;
    }
    Ok((size, hex(&hasher.finalize())))
}

fn digest(input: impl Read) -> io::Result<(u64, String)> {
    copy_hashing(input, &mut io::sink())
}

/// `input` を `dest`（新規）へ写し、fsync して大きさと SHA-256 を返す。失敗したら `dest` を残さない。
fn copy_new(input: impl Read, dest: &Path) -> io::Result<(u64, String)> {
    let mut output = OpenOptions::new().write(true).create_new(true).open(dest)?;
    let result = copy_hashing(input, &mut output).and_then(|r| output.sync_all().map(|()| r));
    drop(output);
    if result.is_err() {
        let _ = fs::remove_file(dest);
    }
    result
}

/// 止める合図が来たら、次の読み取りで失敗する。
struct Stoppable<'a, R> {
    input: R,
    stop: &'a AtomicBool,
}

impl<R: Read> Read for Stoppable<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.stop.load(Ordering::Relaxed) {
            return Err(io::Error::other(tr!("vdocBackup.read")));
        }
        self.input.read(buf)
    }
}

/// `input` を `dest`（新規）へ写して fsync する。失敗したら `dest` を残さない。
fn copy_plain(mut input: impl Read, dest: &Path) -> io::Result<()> {
    let mut output = OpenOptions::new().write(true).create_new(true).open(dest)?;
    let result = io::copy(&mut input, &mut output).and_then(|_| output.sync_all());
    drop(output);
    if result.is_err() {
        let _ = fs::remove_file(dest);
    }
    result
}

/// 2 つの中身が終わりまで同じか。
fn same_bytes(a: impl Read, b: impl Read) -> io::Result<bool> {
    const CHUNK: u64 = 1 << 20;
    let (mut a, mut b) = (a, b);
    let (mut left, mut right) = (Vec::new(), Vec::new());
    loop {
        left.clear();
        right.clear();
        a.by_ref().take(CHUNK).read_to_end(&mut left)?;
        b.by_ref().take(CHUNK).read_to_end(&mut right)?;
        if left != right {
            return Ok(false);
        }
        if left.is_empty() {
            return Ok(true);
        }
    }
}

/// 作っている途中で終了して残った一時ファイルを消す。ほかの実行が作っているものを消さないよう、
/// 長く書かれていないものだけにする。
fn drop_stale_temps(dir: &Path) {
    const STALE: Duration = Duration::from_secs(60 * 60);
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let old = || {
            let modified = entry.metadata().ok()?.modified().ok()?;
            modified.elapsed().ok().filter(|age| *age > STALE)
        };
        if entry
            .file_name()
            .to_string_lossy()
            .starts_with(BACKUP_TEMP_PREFIX)
            && old().is_some()
        {
            let _ = fs::remove_file(entry.path());
        }
    }
}

/// `path` の `offset` から `len` バイト。
fn range(path: &Path, offset: u64, len: u64) -> io::Result<impl Read + use<>> {
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    Ok(BufReader::new(file).take(len))
}

/// 音声を除いた残り（`part`）の間に、`audio` の `start` からの音声を戻した全体。
fn assembled(
    part: &Path,
    shared: &SharedAudio,
    audio: &Path,
    start: u64,
) -> io::Result<impl Read + use<>> {
    Ok(range(part, 0, shared.offset)?
        .chain(range(audio, start, shared.len)?)
        .chain(range(part, shared.offset, u64::MAX)?))
}

fn temp_in(dir: &Path) -> PathBuf {
    dir.join(format!(
        "{BACKUP_TEMP_PREFIX}{:016x}.tmp",
        rand::random::<u64>()
    ))
}

/// 検査に通ったファイルと、それを読み続けるための開いたハンドル。
/// 開いている間に保存で置き換わっても、ハンドルは検査したものを読み続ける。
fn open_checked(path: &Path) -> VdocResult<(File, OpenedProject)> {
    for _ in 0..3 {
        let file = File::open(path).map_err(io_error(tr!("vdocBackup.openChecked")))?;
        let opened = open(path)?;
        let meta = file
            .metadata()
            .map_err(io_error(tr!("vdocBackup.openChecked")))?;
        if meta.len() == opened.stamp.len && meta.modified().ok() == opened.stamp.modified {
            return Ok((file, opened));
        }
    }
    fail(VdocErrorKind::Io, tr!("vdocBackup.openChecked2"))
}

/// 開いたハンドルを `offset` から読む。
fn from(mut file: &File, offset: u64) -> io::Result<&File> {
    file.seek(SeekFrom::Start(offset))?;
    Ok(file)
}

/// .vdoc から音声の範囲を除いて読む。
struct WithoutAudio<'a> {
    file: &'a File,
    /// 音声までの残り。0 になったら音声の後ろへ移る。
    before: u64,
    after: Option<u64>,
}

impl<'a> WithoutAudio<'a> {
    fn of(file: &'a File, audio: &SharedAudio) -> io::Result<Self> {
        Ok(Self {
            file: from(file, 0)?,
            before: audio.offset,
            after: Some(audio.offset + audio.len),
        })
    }
}

impl Read for WithoutAudio<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.before > 0 {
            let n = self.file.take(self.before).read(buf)?;
            self.before -= n as u64;
            return Ok(n);
        }
        if let Some(after) = self.after.take() {
            self.file.seek(SeekFrom::Start(after))?;
        }
        self.file.read(buf)
    }
}

/// `file` の音声を、共有の音声として置く（あれば置き換える）。
fn write_shared(file: &File, audio: &SharedAudio, dir: &Path, stop: &AtomicBool) -> io::Result<()> {
    let temp = temp_in(dir);
    let input = from(file, audio.offset)?.take(audio.len);
    copy_plain(Stoppable { input, stop }, &temp)?;
    let same = File::open(&temp).and_then(|input| {
        same_bytes(
            Stoppable { input, stop },
            from(file, audio.offset)?.take(audio.len),
        )
    });
    let result = if matches!(same, Ok(true)) {
        fs::rename(&temp, shared_path(dir, &audio.sha256))
    } else {
        Err(io::Error::other(tr!("vdocBackup.writeShared")))
    };
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// どの世代の記録にも出てこない音声を消す。読めない記録があれば、使っているかもしれないので消さない。
fn drop_unused_audio(dir: &Path, audio: Option<&SharedAudio>) {
    let Some(audio) = audio else {
        return;
    };
    let used = || -> io::Result<bool> {
        for entry in fs::read_dir(dir)? {
            let path = entry?.path();
            if path.extension().is_some_and(|e| e == "json")
                && String::from_utf8_lossy(&fs::read(&path)?).contains(&audio.sha256)
            {
                return Ok(true);
            }
        }
        Ok(false)
    };
    if matches!(used(), Ok(false)) {
        let _ = fs::remove_file(shared_path(dir, &audio.sha256));
    }
}

/// 置き場に写した 1 つの .vdoc（記録はまだ書いていない）。
struct Stored {
    /// この世代だけのファイル（一時ファイル）。
    temp: PathBuf,
    size: u64,
    sha256: String,
    audio: Option<SharedAudio>,
}

#[cfg(unix)]
fn sync_dir(dir: &Path) {
    if let Ok(dir) = File::open(dir) {
        let _ = dir.sync_all();
    }
}

#[cfg(not(unix))]
fn sync_dir(_dir: &Path) {}

/// 記録を一時ファイル経由で書く。
fn write_json_atomic(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
    let temp = path.with_extension(format!("json.{:08x}.tmp", rand::random::<u32>()));
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// 同じフォルダに無い名前（`<stem><suffix>.vdoc`、重なれば番号を付ける）。
pub(crate) fn unused_name(dir: &Path, stem: &str, suffix: &str) -> PathBuf {
    let mut path = dir.join(format!("{stem}{suffix}.vdoc"));
    let mut n = 2;
    while path.exists() {
        path = dir.join(format!("{stem}{suffix} ({n}).vdoc"));
        n += 1;
    }
    path
}

fn shared_path(dir: &Path, sha256: &str) -> PathBuf {
    dir.join(format!("{sha256}.audio"))
}

impl BackupStore {
    /// 置き場を用意し、書き込めることを確かめる（10.3: 起動時に権限を検証）。
    pub fn open(root: &Path) -> VdocResult<Self> {
        fs::create_dir_all(root).map_err(io_error(tr!("vdocBackup.open")))?;
        let probe = root.join(format!(
            "{BACKUP_TEMP_PREFIX}probe-{:08x}.tmp",
            rand::random::<u32>()
        ));
        File::create(&probe)
            .and_then(|f| f.sync_all())
            .map_err(io_error(tr!("vdocBackup.open2")))?;
        let _ = fs::remove_file(&probe);
        Ok(Self {
            root: root.to_path_buf(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    fn project_dir(&self, project: Id16) -> PathBuf {
        self.root.join(project.as_str())
    }

    /// 世代ごとのファイル（音声を除いた残り、または完全な複製）。
    pub fn path_of(&self, info: &BackupInfo) -> PathBuf {
        let extension = if info.audio.is_some() { "part" } else { "vdoc" };
        self.root
            .join(&info.project_id)
            .join(format!("{}.{extension}", info.id))
    }

    /// 世代の間で共有する音声のファイル。
    pub fn audio_path(&self, info: &BackupInfo) -> Option<PathBuf> {
        let audio = info.audio.as_ref()?;
        let dir = self.root.join(&info.project_id);
        Some(shared_path(&dir, &audio.sha256))
    }

    fn record_of(&self, info: &BackupInfo) -> PathBuf {
        self.root
            .join(&info.project_id)
            .join(format!("{}.json", info.id))
    }

    /// プロジェクトの有効な世代（記録があり、ファイルの大きさが合うもの）。古い順。
    pub fn list(&self, project: Id16) -> Vec<BackupInfo> {
        let Ok(entries) = fs::read_dir(self.project_dir(project)) else {
            return Vec::new();
        };
        let mut list: Vec<BackupInfo> = entries
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "json"))
            .filter_map(|p| {
                let bytes = fs::read(&p).ok()?;
                let info: BackupInfo = serde_json::from_slice(&bytes).ok()?;
                let valid_id = info.is_sound()
                    && p.file_stem().and_then(|s| s.to_str()) == Some(info.id.as_str());
                (valid_id && info.project_id == project.as_str()).then_some(info)
            })
            .filter(|info| {
                fs::metadata(self.path_of(info)).is_ok_and(|m| m.len() == info.own_len())
            })
            .collect();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        list
    }

    /// バックアップを検査する（組み立てた全体の大きさ・SHA-256。中身は作るときに .vdoc として検査済み）。
    pub fn verify(&self, info: &BackupInfo) -> VdocResult<()> {
        let found = match (&info.audio, self.audio_path(info)) {
            (Some(shared), Some(audio)) => {
                assembled(&self.path_of(info), shared, &audio, 0).and_then(digest)
            }
            _ => File::open(self.path_of(info)).and_then(digest),
        }
        .map_err(io_error(tr!("vdocBackup.verify")))?;
        if found != (info.size, info.sha256.clone()) {
            return fail(VdocErrorKind::Corrupt, tr!("vdocBackup.verify2"));
        }
        Ok(())
    }

    /// `source`（プロジェクト `project` の .vdoc）のバックアップを作る。
    pub fn create(&self, source: &Path, project: Id16) -> VdocResult<BackupOutcome> {
        self.create_until(source, project, &AtomicBool::new(false))
    }

    /// [`Self::create`] と同じ。`stop` を立てると途中でやめ、何も残さずに失敗する。
    /// Windows の共有フォルダーでは、読んでいる間は .vdoc を置き換えられないので、保存の前に止める。
    pub fn create_until(
        &self,
        source: &Path,
        project: Id16,
        stop: &AtomicBool,
    ) -> VdocResult<BackupOutcome> {
        let stamp = FileStamp::of(source).map_err(io_error(tr!("vdocBackup.openChecked")))?;
        let modified_ms = stamp.modified.map(millis);
        let existing = self.list(project);
        if let Some(last) = existing.last()
            && last.source == source.display().to_string()
            && last.source_len == stamp.len
            && modified_ms.is_some()
            && last.source_modified_ms == modified_ms
            && self.has_audio(last)
        {
            return Ok(BackupOutcome::Unchanged(last.clone()));
        }
        let (file, opened) = open_checked(source)?;
        if opened.meta.project_id != project {
            return fail(VdocErrorKind::Reference, tr!("vdocBackup.createUntil"));
        }
        let dir = self.project_dir(project);
        fs::create_dir_all(&dir).map_err(io_error(tr!("vdocBackup.open")))?;
        drop_stale_temps(&dir);
        let mut made_room = Vec::new();
        let stored = self.store(&file, &opened, &dir, project, &mut made_room, stop)?;
        let info = BackupInfo {
            id: format!(
                "{:013}-{:08x}",
                millis(SystemTime::now()),
                rand::random::<u32>()
            ),
            project_id: project.to_string(),
            created_at: now_iso8601(),
            generation: opened
                .history
                .current
                .and_then(|c| opened.history.get(c))
                .map_or(0, |r| r.generation),
            size: stored.size,
            sha256: stored.sha256,
            source: source.display().to_string(),
            source_len: opened.stamp.len,
            source_modified_ms: opened.stamp.modified.map(millis),
            audio: stored.audio,
        };
        if let Err(e) = self.publish(&stored.temp, &info) {
            drop_unused_audio(&dir, info.audio.as_ref());
            return Err(e);
        }

        // 新しい世代が有効になってから古い世代を消す。
        let mut list = self.list(project);
        let mut pruned = Vec::new();
        while list.len() > MAX_BACKUPS {
            let oldest = list.remove(0);
            self.remove(&oldest, None);
            pruned.push(oldest);
        }
        Ok(BackupOutcome::Created {
            info,
            pruned,
            made_room,
        })
    }

    /// 前の版のアプリが作った完全な複製を、新しいものから 1 つだけ、音声を共有する形へ直す。
    /// 直したら `true`。組み立てた全体が記録の SHA-256 と一致することを確かめてから、元の複製を消す。
    /// 容量が足りなければ、ほかの世代は消さずに失敗する。
    pub fn compact(&self, project: Id16) -> VdocResult<bool> {
        self.compact_until(project, &AtomicBool::new(false))
    }

    /// [`Self::compact`] と同じ。`stop` を立てると途中でやめる（元の複製は残る）。
    pub fn compact_until(&self, project: Id16, stop: &AtomicBool) -> VdocResult<bool> {
        let dir = self.project_dir(project);
        for old in self.list(project).into_iter().rev() {
            let full = dir.join(format!("{}.vdoc", old.id));
            if old.audio.is_some() {
                // 直した直後に終了して残った複製（記録は組み立てを確かめてから書き換えている）。
                let _ = fs::remove_file(&full);
                continue;
            }
            // 壊れた世代はそのまま残す（一覧と復元で今までどおり扱う）。
            let Ok((file, opened)) = open_checked(&full) else {
                continue;
            };
            if opened.audio.is_none() {
                continue;
            }
            let stored = Self::write_parts(&file, &opened, &dir, stop, |_, write| {
                write().map_err(|e| VdocError::io(tr!("vdocBackup.compactUntil"), &e))
            })?;
            let info = BackupInfo {
                audio: stored.audio,
                ..old.clone()
            };
            if (stored.size, &stored.sha256) != (old.size, &old.sha256) {
                let _ = fs::remove_file(&stored.temp);
                drop_unused_audio(&dir, info.audio.as_ref());
                continue;
            }
            if let Err(e) = self.publish(&stored.temp, &info) {
                drop_unused_audio(&dir, info.audio.as_ref());
                return Err(e);
            }
            fs::remove_file(&full).map_err(io_error(tr!("vdocBackup.compactUntil2")))?;
            return Ok(true);
        }
        Ok(false)
    }

    /// 一時ファイルに名前を付け、記録を書いて有効にする。失敗したら一時ファイルを残さない。
    fn publish(&self, temp: &Path, info: &BackupInfo) -> VdocResult<()> {
        let path = self.path_of(info);
        fs::rename(temp, &path).map_err(|e| {
            let _ = fs::remove_file(temp);
            VdocError::io(tr!("vdocBackup.publish"), &e)
        })?;
        if let Err(e) = write_json_atomic(&self.record_of(info), info) {
            let _ = fs::remove_file(&path);
            return Err(VdocError::io(tr!("vdocBackup.publish2"), &e));
        }
        if let Some(dir) = path.parent() {
            sync_dir(dir);
        }
        Ok(())
    }

    /// 検査に通った `file` を置き場へ写す。容量不足のときだけ、最古の検証済み世代を消してやり直す（16.18.9）。
    fn store(
        &self,
        file: &File,
        opened: &OpenedProject,
        dir: &Path,
        project: Id16,
        made_room: &mut Vec<BackupInfo>,
        stop: &AtomicBool,
    ) -> VdocResult<Stored> {
        let sha256 = opened.audio.as_ref().map(|a| a.sha256.as_str());
        Self::write_parts(file, opened, dir, stop, |writes_audio, write| {
            loop {
                let Err(e) = write() else {
                    return Ok(());
                };
                let full = e.kind() == io::ErrorKind::StorageFull;
                // 音声を書くための場所は、同じ音声を使う世代を消しても空かない。
                let oldest = self.list(project).into_iter().find(|b| {
                    let shares = b.audio.as_ref().map(|a| a.sha256.as_str()) == sha256;
                    !(made_room.contains(b) || writes_audio && shares)
                });
                match oldest {
                    Some(oldest) if full => {
                        self.remove(&oldest, sha256);
                        made_room.push(oldest);
                    }
                    _ => {
                        return Err(VdocError::io(
                            if full {
                                tr!("vdocBackup.store")
                            } else {
                                tr!("vdocBackup.store2")
                            },
                            &e,
                        ));
                    }
                }
            }
        })
    }

    /// `file` を、共有の音声と残りに分けて書き、置き場から読み直した全体が `file` と一致することを確かめる。
    /// `attempt(音声を書くか, 書く処理)` は、書く処理を実行し、失敗したときの扱いを決める。
    fn write_parts(
        file: &File,
        opened: &OpenedProject,
        dir: &Path,
        stop: &AtomicBool,
        mut attempt: impl FnMut(bool, &mut dyn FnMut() -> io::Result<()>) -> VdocResult<()>,
    ) -> VdocResult<Stored> {
        let audio = opened.audio.as_ref().map(|a| SharedAudio {
            sha256: a.sha256.clone(),
            offset: a.slice.offset,
            len: a.slice.len,
        });
        let temp = temp_in(dir);
        let result = (|| {
            let whole = from(file, 0)
                .and_then(|input| digest(Stoppable { input, stop }))
                .map_err(io_error(tr!("vdocBackup.openChecked")))?;
            let Some(shared) = &audio else {
                attempt(false, &mut || {
                    let input = from(file, 0)?;
                    copy_plain(Stoppable { input, stop }, &temp)
                })?;
                let same = File::open(&temp).and_then(|copy| same_bytes(copy, from(file, 0)?));
                return Ok((matches!(same, Ok(true)), whole));
            };
            let blob = shared_path(dir, &shared.sha256);
            let existed = fs::metadata(&blob).is_ok_and(|m| m.len() == shared.len);
            if !existed {
                attempt(true, &mut || write_shared(file, shared, dir, stop))?;
            }
            attempt(false, &mut || {
                let input = WithoutAudio::of(file, shared)?;
                copy_plain(Stoppable { input, stop }, &temp)
            })?;
            let reread = || {
                assembled(&temp, shared, &blob, 0)
                    .and_then(|input| same_bytes(Stoppable { input, stop }, from(file, 0)?))
                    .unwrap_or(false)
            };
            let mut same = reread();
            if !same && existed {
                // 前からある音声が壊れていた: 検査に通った元のファイルから書き直す。
                attempt(true, &mut || write_shared(file, shared, dir, stop))?;
                same = reread();
            }
            Ok((same, whole))
        })();
        let error = match result {
            Ok((true, (size, sha256))) => {
                return Ok(Stored {
                    temp,
                    size,
                    sha256,
                    audio,
                });
            }
            Ok((false, _)) => VdocError::new(VdocErrorKind::Corrupt, tr!("vdocBackup.writeParts")),
            Err(e) => e,
        };
        let _ = fs::remove_file(&temp);
        drop_unused_audio(dir, audio.as_ref());
        Err(error)
    }

    /// 世代の音声がそろっているか（大きさだけ。中身は次に作るときと復元で確かめる）。
    fn has_audio(&self, info: &BackupInfo) -> bool {
        match (&info.audio, self.audio_path(info)) {
            (Some(shared), Some(path)) => fs::metadata(path).is_ok_and(|m| m.len() == shared.len),
            _ => true,
        }
    }

    /// 1 世代を消す（記録を先に消し、無効にしてから本体を消す）。どの世代も使わなくなった音声も消す
    /// （これから使う `keep` は残す）。
    fn remove(&self, info: &BackupInfo, keep: Option<&str>) {
        if fs::remove_file(self.record_of(info)).is_ok() {
            let _ = fs::remove_file(self.path_of(info));
            let unused = info
                .audio
                .as_ref()
                .filter(|a| Some(a.sha256.as_str()) != keep);
            drop_unused_audio(&self.root.join(&info.project_id), unused);
        }
    }

    /// `source` の .vdoc から作った世代をすべて消す（音声の前後を切り取って保存した後、切り取る前の
    /// 音声を残さないため）。
    pub fn forget_source(&self, project: Id16, source: &Path) {
        let source = source.display().to_string();
        for info in self.list(project) {
            if info.source == source {
                self.remove(&info, None);
            }
        }
    }

    /// 組み立てに使う音声の場所と開始位置。共有の音声が壊れていれば、`others` の .vdoc から同じ音声を探す。
    fn find_audio(&self, info: &BackupInfo, others: &[&Path]) -> Option<(PathBuf, u64)> {
        let shared = info.audio.as_ref()?;
        let path = self.audio_path(info)?;
        let intact = File::open(&path)
            .and_then(digest)
            .is_ok_and(|(_, sha)| sha == shared.sha256);
        if intact {
            return Some((path, 0));
        }
        others.iter().find_map(|other| {
            let audio = open(other).ok()?.audio?;
            (audio.sha256 == shared.sha256 && audio.slice.len == shared.len)
                .then(|| (other.to_path_buf(), audio.slice.offset))
        })
    }

    /// バックアップを検査しながら `target` へ復元する。`target` に既にあるファイルは別名で残す。
    pub fn restore(&self, info: &BackupInfo, target: &Path) -> VdocResult<RestoreOutcome> {
        // 一覧を読んだ後で、音声を共有する形に直していることがある。
        let current = fs::read(self.record_of(info))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<BackupInfo>(&bytes).ok())
            .filter(|now| now.is_sound() && now.id == info.id && now.sha256 == info.sha256);
        let info = current.as_ref().unwrap_or(info);
        let dir = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let temp = dir.join(format!("{TEMP_PREFIX}{:016x}.tmp", rand::random::<u64>()));
        let cleanup = |e: VdocError| {
            let _ = fs::remove_file(&temp);
            e
        };
        let read = io_error(tr!("vdocBackup.verify"));
        let whole: Box<dyn Read> = if let Some(shared) = &info.audio {
            let Some((audio, start)) = self.find_audio(info, &[target, Path::new(&info.source)])
            else {
                return fail(VdocErrorKind::Corrupt, tr!("vdocBackup.restore"));
            };
            Box::new(assembled(&self.path_of(info), shared, &audio, start).map_err(&read)?)
        } else {
            Box::new(File::open(self.path_of(info)).map_err(&read)?)
        };
        let written = copy_new(whole, &temp)
            .map_err(|e| cleanup(VdocError::io(tr!("vdocBackup.restore2"), &e)))?;
        if written != (info.size, info.sha256.clone()) {
            return Err(cleanup(VdocError::new(
                VdocErrorKind::Corrupt,
                tr!("vdocBackup.verify2"),
            )));
        }
        let opened = open(&temp).map_err(cleanup)?;
        if opened.meta.project_id.as_str() != info.project_id {
            return Err(cleanup(VdocError::new(
                VdocErrorKind::Reference,
                tr!("vdocBackup.restore3"),
            )));
        }
        let kept = if target.exists() {
            let stem = target
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("project");
            let kept = unused_name(dir, stem, tr!("vdocBackup.restore4"));
            fs::copy(target, &kept)
                .map_err(|e| cleanup(VdocError::io(tr!("vdocBackup.restore5"), &e)))?;
            Some(kept)
        } else {
            None
        };
        fs::rename(&temp, target)
            .map_err(|e| cleanup(VdocError::io(tr!("vdocBackup.restore6"), &e)))?;
        sync_dir(dir);
        Ok(RestoreOutcome {
            path: target.to_path_buf(),
            kept,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 中身の比較は長さの違いと後ろの違いも見つける() {
        let long = vec![7u8; (1 << 20) + 5];
        let mut changed = long.clone();
        *changed.last_mut().unwrap() = 8;
        assert!(same_bytes(&long[..], &long[..]).unwrap());
        assert!(!same_bytes(&long[..], &changed[..]).unwrap());
        assert!(!same_bytes(&long[..], &long[..1 << 20]).unwrap());
    }

    #[test]
    fn 残った一時ファイルは古いものだけ消す() {
        let dir = std::env::temp_dir().join(format!("vdoc-stale-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        let old = SystemTime::now() - Duration::from_secs(2 * 60 * 60);
        for (name, time) in [
            (".backup-old.tmp", old),
            (".backup-new.tmp", SystemTime::now()),
            ("a.json", old),
        ] {
            File::create(dir.join(name))
                .unwrap()
                .set_modified(time)
                .unwrap();
        }
        drop_stale_temps(&dir);
        assert!(!dir.join(".backup-old.tmp").exists());
        assert!(dir.join(".backup-new.tmp").exists());
        assert!(dir.join("a.json").exists());
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn 記録の音声の名前と範囲を確かめる() {
        let info = |sha256: &str, offset, len| BackupInfo {
            id: "0001-ab".into(),
            project_id: "p".into(),
            created_at: String::new(),
            generation: 1,
            size: 100,
            sha256: String::new(),
            source: String::new(),
            source_len: 100,
            source_modified_ms: None,
            audio: Some(SharedAudio {
                sha256: sha256.into(),
                offset,
                len,
            }),
        };
        let sha = "a".repeat(64);
        assert!(info(&sha, 40, 60).is_sound());
        assert_eq!(info(&sha, 40, 60).own_len(), 40);
        assert!(!info(&sha, 41, 60).is_sound());
        assert!(!info(&sha, u64::MAX, 2).is_sound());
        assert!(!info("../x", 0, 1).is_sound());
        assert!(!info(&"/".repeat(64), 0, 1).is_sound());
    }
}
