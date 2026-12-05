//! プロジェクトのバックアップ（10.3・16.5・16.18.9・16.18.10・16.19.14, AT-015）。
//!
//! - バックアップは .vdoc の完全な複製（音声を含む）。アプリ管理領域の
//!   `<root>/<プロジェクトID>/<ID>.vdoc` に置き、同じ名前の `.json` に作成日時・元プロジェクトID・
//!   保存世代・大きさ・SHA-256・元の場所を記録する。
//! - 作成: 一時ファイルへ写し（SHA-256 を求めながら）→ fsync → 読み直して大きさ・SHA-256・
//!   ZIP 構造・CRC・Manifest・必須エントリ・JSON・参照整合性を検査（[`crate::open`] と同じ）→
//!   名前を付けて有効にする → 記録を書く。検証に通ったものだけを有効な世代にする。
//! - 世代は 1 プロジェクトにつき最大 [`MAX_BACKUPS`] 件。新しい世代の検証が済んでから古い世代を消す。
//!   容量不足で書けないときだけ、最古の検証済み世代を先に消してやり直す（16.18.9）。
//!   元の .vdoc は消さない。
//! - 元のファイルが前回のバックアップから変わっていなければ（大きさ・更新時刻）作らない。
//! - 復元: バックアップを検査し直してから、同じフォルダの一時ファイル経由で原子的に置き換える。
//!   置き換える前のファイルは別名で残す（16.18.10, 16.19.15）。

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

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

/// `path` をすべて読んで大きさと SHA-256 を求める。
fn digest_file(path: &Path) -> io::Result<(u64, String)> {
    let mut file = BufReader::new(File::open(path)?);
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    let mut size = 0u64;
    loop {
        let n = file.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        size += n as u64;
    }
    Ok((size, hex(&hasher.finalize())))
}

/// `source` を `dest`（新規）へ写し、fsync して大きさと SHA-256 を返す。
fn copy_new(source: &Path, dest: &Path) -> io::Result<(u64, String)> {
    let mut input = BufReader::new(File::open(source)?);
    let mut output = OpenOptions::new().write(true).create_new(true).open(dest)?;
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
    output.sync_all()?;
    Ok((size, hex(&hasher.finalize())))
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

impl BackupStore {
    /// 置き場を用意し、書き込めることを確かめる（10.3: 起動時に権限を検証）。
    pub fn open(root: &Path) -> VdocResult<Self> {
        fs::create_dir_all(root).map_err(io_error("バックアップの置き場を作れません"))?;
        let probe = root.join(format!(
            "{BACKUP_TEMP_PREFIX}probe-{:08x}.tmp",
            rand::random::<u32>()
        ));
        File::create(&probe)
            .and_then(|f| f.sync_all())
            .map_err(io_error("バックアップの置き場に書き込めません"))?;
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

    /// バックアップの .vdoc。
    pub fn path_of(&self, info: &BackupInfo) -> PathBuf {
        self.root
            .join(&info.project_id)
            .join(format!("{}.vdoc", info.id))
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
                let valid_id = info
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    && p.file_stem().and_then(|s| s.to_str()) == Some(info.id.as_str());
                (valid_id && info.project_id == project.as_str()).then_some(info)
            })
            .filter(|info| fs::metadata(self.path_of(info)).is_ok_and(|m| m.len() == info.size))
            .collect();
        list.sort_by(|a, b| a.id.cmp(&b.id));
        list
    }

    /// バックアップを検査する（大きさ・SHA-256、続けて .vdoc としての全検査）。
    pub fn verify(&self, info: &BackupInfo) -> VdocResult<OpenedProject> {
        let path = self.path_of(info);
        let (size, sha256) = digest_file(&path).map_err(io_error("バックアップを読めません"))?;
        if size != info.size || sha256 != info.sha256 {
            return fail(
                VdocErrorKind::Corrupt,
                "バックアップの大きさ・チェックサムが記録と違います。",
            );
        }
        let opened = open(&path)?;
        if opened.meta.project_id.as_str() != info.project_id {
            return fail(
                VdocErrorKind::Reference,
                "バックアップのプロジェクトIDが記録と違います。",
            );
        }
        Ok(opened)
    }

    /// `source`（プロジェクト `project` の .vdoc）のバックアップを作る。
    pub fn create(&self, source: &Path, project: Id16) -> VdocResult<BackupOutcome> {
        let stamp = FileStamp::of(source).map_err(io_error("元のファイルを読めません"))?;
        let modified_ms = stamp.modified.map(millis);
        let existing = self.list(project);
        if let Some(last) = existing.last()
            && last.source == source.display().to_string()
            && last.source_len == stamp.len
            && modified_ms.is_some()
            && last.source_modified_ms == modified_ms
        {
            return Ok(BackupOutcome::Unchanged(last.clone()));
        }
        let dir = self.project_dir(project);
        fs::create_dir_all(&dir).map_err(io_error("バックアップの置き場を作れません"))?;

        let (temp, size, sha256, made_room) = self.copy_making_room(source, &dir, project)?;
        let cleanup = |e: VdocError| {
            let _ = fs::remove_file(&temp);
            e
        };
        // 読み直して検査する（書いた中身・.vdoc として正しいこと）。
        let reread = digest_file(&temp)
            .map_err(|e| cleanup(VdocError::io("バックアップを読み直せません", &e)))?;
        if reread != (size, sha256.clone()) {
            return Err(cleanup(VdocError::new(
                VdocErrorKind::Corrupt,
                "バックアップを読み直した中身が一致しません。",
            )));
        }
        let opened = open(&temp).map_err(|e| {
            cleanup(VdocError::new(
                e.kind,
                format!("バックアップを検証できません: {}", e.message),
            ))
        })?;
        if opened.meta.project_id != project {
            return Err(cleanup(VdocError::new(
                VdocErrorKind::Reference,
                "バックアップしたファイルが別のプロジェクトです。",
            )));
        }
        let now = SystemTime::now();
        let info = BackupInfo {
            id: format!("{:013}-{:08x}", millis(now), rand::random::<u32>()),
            project_id: project.to_string(),
            created_at: now_iso8601(),
            generation: opened
                .history
                .current
                .and_then(|c| opened.history.get(c))
                .map_or(0, |r| r.generation),
            size,
            sha256,
            source: source.display().to_string(),
            source_len: stamp.len,
            source_modified_ms: modified_ms,
        };
        fs::rename(&temp, self.path_of(&info))
            .map_err(|e| cleanup(VdocError::io("バックアップに名前を付けられません", &e)))?;
        if let Err(e) = write_json_atomic(&self.record_of(&info), &info) {
            let _ = fs::remove_file(self.path_of(&info));
            return Err(VdocError::io("バックアップの記録を書けません", &e));
        }
        sync_dir(&dir);

        // 新しい世代が有効になってから古い世代を消す。
        let mut list = self.list(project);
        let mut pruned = Vec::new();
        while list.len() > MAX_BACKUPS {
            let oldest = list.remove(0);
            self.remove(&oldest);
            pruned.push(oldest);
        }
        Ok(BackupOutcome::Created {
            info,
            pruned,
            made_room,
        })
    }

    /// `source` を置き場の一時ファイルへ写す。容量不足のときだけ、最古の検証済み世代を消して
    /// やり直す（16.18.9）。一時ファイル・大きさ・SHA-256・先に消した世代を返す。
    fn copy_making_room(
        &self,
        source: &Path,
        dir: &Path,
        project: Id16,
    ) -> VdocResult<(PathBuf, u64, String, Vec<BackupInfo>)> {
        // 容量不足のときだけ、最古の検証済み世代を消してやり直す（16.18.9）。
        let mut made_room = Vec::new();
        loop {
            let temp = dir.join(format!(
                "{BACKUP_TEMP_PREFIX}{:016x}.tmp",
                rand::random::<u64>()
            ));
            match copy_new(source, &temp) {
                Ok((size, sha)) => return Ok((temp, size, sha, made_room)),
                Err(e) => {
                    let _ = fs::remove_file(&temp);
                    let oldest = self
                        .list(project)
                        .into_iter()
                        .find(|b| !made_room.contains(b));
                    match oldest {
                        Some(oldest) if e.kind() == io::ErrorKind::StorageFull => {
                            self.remove(&oldest);
                            made_room.push(oldest);
                        }
                        _ => {
                            return Err(VdocError::io(
                                if e.kind() == io::ErrorKind::StorageFull {
                                    "容量が足りずバックアップを作れません"
                                } else {
                                    "バックアップを作れません"
                                },
                                &e,
                            ));
                        }
                    }
                }
            }
        }
    }

    /// 1 世代を消す（記録を先に消し、無効にしてから本体を消す）。
    fn remove(&self, info: &BackupInfo) {
        if fs::remove_file(self.record_of(info)).is_ok() {
            let _ = fs::remove_file(self.path_of(info));
        }
    }

    /// バックアップを検査してから `target` へ復元する。`target` に既にあるファイルは別名で残す。
    pub fn restore(&self, info: &BackupInfo, target: &Path) -> VdocResult<RestoreOutcome> {
        self.verify(info)?;
        let dir = target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        let kept = if target.exists() {
            let stem = target
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("project");
            let kept = unused_name(dir, stem, " (復元前)");
            fs::copy(target, &kept).map_err(io_error("復元前のファイルを残せません"))?;
            Some(kept)
        } else {
            None
        };
        let temp = dir.join(format!("{TEMP_PREFIX}{:016x}.tmp", rand::random::<u64>()));
        let cleanup = |e: VdocError| {
            let _ = fs::remove_file(&temp);
            e
        };
        let (size, sha256) = copy_new(&self.path_of(info), &temp)
            .map_err(|e| cleanup(VdocError::io("復元するファイルを書けません", &e)))?;
        if size != info.size || sha256 != info.sha256 {
            return Err(cleanup(VdocError::new(
                VdocErrorKind::Corrupt,
                "復元したファイルの中身がバックアップと一致しません。",
            )));
        }
        open(&temp).map_err(cleanup)?;
        fs::rename(&temp, target).map_err(|e| cleanup(VdocError::io("置き換えられません", &e)))?;
        sync_dir(dir);
        Ok(RestoreOutcome {
            path: target.to_path_buf(),
            kept,
        })
    }
}
