//! アプリ管理 DB のバックアップ（P7, 基本仕様 16.18.10・16.19.10・16.19.14・16.19.15）。
//!
//! - 置き場はアプリ管理領域の `backups/app-db/`。1 世代は暗号化した DB（`<id>.sealed`）と
//!   目録（`<id>.json`: 作成日時・大きさ・SHA-256・版・中身の概要）。
//! - 暗号化は ASR ライブラリの封印（この PC・この利用者だけが開ける。Windows は DPAPI）。
//!   封印できない環境ではバックアップを作らず理由を示す（暗号化しないで作らない, 16.19.10）。
//! - 作成: `VACUUM INTO` で一貫した複製を作り、SQLite として検査し、封印して書き、
//!   読み戻して SHA-256 が合うことを確かめてから目録を書く（目録の無い世代は有効としない）。
//!   有効な世代ができてから、古い世代を 7 つを超える分だけ消す。
//! - 時期: 起動時（前の世代から 1 日以上たっていれば）、1 日ごと、アプリ終了時（設定・辞書が
//!   変わっていれば）、手動。DB の形の版を上げる移行の前にも作る（今は移行が無い）。
//! - 復元: 世代を読み戻して検査し、今の DB を `before-restore-*.db` として残してから置き換える。
//!   失われる辞書・語を知らせる。起動時に DB が壊れていれば、壊れたファイルを残して新しい
//!   世代から自動で復元する（空の DB で黙って上書きしない）。
//! - 作成と検査は別スレッドで行う（アクター）。ここはファイルの読み書きだけ。

use std::fs::OpenOptions;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use contract::{AppDbBackupView, AppDbBackupsView, CoreEvent};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use store::StoreSummary;

use crate::core::Core;

/// 保つ世代の数（16.19.14）。
pub const DB_BACKUP_GENERATIONS: usize = 7;
/// 自動バックアップの周期（1 日, 16.19.14）。
pub const DB_BACKUP_INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
/// 残す「復元前・壊れていた DB」の数。
const KEPT_ASIDE: usize = 3;

/// この PC・この利用者だけが開ける形でファイルを書く・読む部品（製品は ASR ライブラリの封印）。
pub trait Sealer: Send + Sync {
    fn seal(&self, path: &Path, data: &[u8]) -> Result<(), String>;
    fn unseal(&self, path: &Path) -> Result<Vec<u8>, String>;
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    created_at: String,
    created_ms: u64,
    size: u64,
    sha256: String,
    schema: u32,
    summary: StoreSummary,
}

/// 有効な世代。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DbBackupInfo {
    pub id: String,
    pub created_at: String,
    pub created_ms: u64,
    pub summary: StoreSummary,
}

/// 置き場。
#[derive(Clone)]
pub struct DbBackups {
    dir: PathBuf,
    sealer: Arc<dyn Sealer>,
}

impl std::fmt::Debug for DbBackups {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DbBackups")
            .field("dir", &self.dir)
            .finish_non_exhaustive()
    }
}

pub(crate) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

/// Persist a directory entry after publishing a new backup manifest.
#[allow(clippy::unnecessary_wraps)]
fn sync_directory(path: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        std::fs::File::open(path)?.sync_all()
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

/// SQLite の DB と一緒にできるファイル（WAL など）も含めて動かす。
fn move_db(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("SQLite database does not exist: {}", from.display()),
        ));
    }
    // Never let platform-specific rename semantics overwrite an unrelated target
    // database or sidecar. Validate the complete destination set before moving any file.
    for suffix in ["-wal", "-shm", "-journal", ""] {
        let target = if suffix.is_empty() {
            to.to_path_buf()
        } else {
            let mut name = to.as_os_str().to_owned();
            name.push(suffix);
            PathBuf::from(name)
        };
        if target.exists() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                format!("SQLite restore target already exists: {}", target.display()),
            ));
        }
    }
    // Move sidecars first and the database last. If any rename fails, roll every
    // completed move back in reverse order so callers never receive a half-moved DB.
    let mut moves: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(4);
    for suffix in ["-wal", "-shm", "-journal", ""] {
        let source = if suffix.is_empty() {
            from.to_path_buf()
        } else {
            let mut name = from.as_os_str().to_owned();
            name.push(suffix);
            PathBuf::from(name)
        };
        if !source.exists() {
            continue;
        }
        let target = if suffix.is_empty() {
            to.to_path_buf()
        } else {
            let mut name = to.as_os_str().to_owned();
            name.push(suffix);
            PathBuf::from(name)
        };
        if let Err(error) = std::fs::rename(&source, &target) {
            let mut rollback_errors = Vec::new();
            for (moved_to, moved_from) in moves.iter().rev() {
                if let Err(rollback) = std::fs::rename(moved_to, moved_from) {
                    rollback_errors.push(format!("{}: {rollback}", moved_to.display()));
                }
            }
            if rollback_errors.is_empty() {
                return Err(error);
            }
            return Err(std::io::Error::other(format!(
                "移動に失敗しました: {error}; ロールバックにも失敗しました: {}",
                rollback_errors.join(", ")
            )));
        }
        moves.push((target, source));
    }
    Ok(())
}

fn remove_db(path: &Path) {
    let _ = std::fs::remove_file(path);
    for suffix in ["-wal", "-shm", "-journal"] {
        let mut side = path.as_os_str().to_owned();
        side.push(suffix);
        let _ = std::fs::remove_file(PathBuf::from(side));
    }
}

impl DbBackups {
    /// 置き場を用意する（作れなければ理由）。
    pub fn open(dir: &Path, sealer: Arc<dyn Sealer>) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| {
            format!(
                "DB のバックアップの置き場を作れません（{}）: {e}",
                dir.display()
            )
        })?;
        Ok(Self {
            dir: dir.to_owned(),
            sealer,
        })
    }

    fn sealed(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.sealed"))
    }

    fn meta(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    /// 有効な世代（目録と本体がそろったもの）。新しい順。
    pub fn list(&self) -> Vec<DbBackupInfo> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut found: Vec<DbBackupInfo> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let id = name.strip_prefix("appdb-")?.strip_suffix(".json")?;
                let id = format!("appdb-{id}");
                if !self.sealed(&id).is_file() {
                    return None;
                }
                let meta: Meta = serde_json::from_slice(&std::fs::read(entry.path()).ok()?).ok()?;
                Some(DbBackupInfo {
                    id,
                    created_at: meta.created_at,
                    created_ms: meta.created_ms,
                    summary: meta.summary,
                })
            })
            .collect();
        found.sort_by(|a, b| b.created_ms.cmp(&a.created_ms).then(b.id.cmp(&a.id)));
        found
    }

    /// 一番新しい世代から `interval` 以上たっているか（世代が無ければ `true`）。
    pub fn due(&self, interval: Duration) -> bool {
        self.list().first().is_none_or(|newest| {
            now_ms().saturating_sub(newest.created_ms)
                >= u64::try_from(interval.as_millis()).unwrap_or(u64::MAX)
        })
    }

    /// 世代を作る。成功したら古い世代を消す。
    pub fn create(&self, db: &Path) -> Result<DbBackupInfo, String> {
        let created_ms = now_ms();
        let mut n = 1;
        let (id, claim) = loop {
            let candidate = if n == 1 {
                format!("appdb-{created_ms:013}")
            } else {
                format!("appdb-{created_ms:013}-{n}")
            };
            n += 1;
            let claim = self.dir.join(format!("{candidate}.claim"));
            let temp_meta = self.dir.join(format!("{candidate}.json.tmp"));
            if self.meta(&candidate).exists()
                || self.sealed(&candidate).exists()
                || temp_meta.exists()
            {
                continue;
            }
            match OpenOptions::new().write(true).create_new(true).open(&claim) {
                Ok(file) => {
                    drop(file);
                    break (candidate, claim);
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(format!("バックアップ世代を予約できません: {error}")),
            }
        };
        let plain = self.dir.join(format!("{id}.creating.db"));
        remove_db(&plain);
        let result = self.create_from(db, &id, &plain, created_ms);
        remove_db(&plain);
        if result.is_err() {
            let _ = std::fs::remove_file(self.sealed(&id));
            let _ = std::fs::remove_file(self.meta(&id));
            let _ = std::fs::remove_file(self.dir.join(format!("{id}.json.tmp")));
        } else {
            self.prune(&id);
        }
        // Release the reservation only after success is fully published or failure
        // cleanup has completed. This prevents another creator from reusing the ID
        // while this operation is still deleting its staging files.
        let _ = std::fs::remove_file(&claim);
        result
    }

    fn create_from(
        &self,
        db: &Path,
        id: &str,
        plain: &Path,
        created_ms: u64,
    ) -> Result<DbBackupInfo, String> {
        store::backup_file(db, plain).map_err(|e| format!("DB を複製できません: {e}"))?;
        let summary = store::verify_file(plain)
            .map_err(|e| format!("複製した DB を確かめられません: {e}"))?;
        let bytes = std::fs::read(plain).map_err(|e| format!("複製した DB を読めません: {e}"))?;
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let sha256 = sha256_hex(&bytes);
        let sealed = self.sealed(id);
        self.sealer
            .seal(&sealed, &bytes)
            .map_err(|e| format!("DB のバックアップを暗号化できません: {e}"))?;
        // Do not keep the plaintext snapshot alive while unsealing the verification
        // copy. Both buffers scale with the full database size; overlapping them
        // would unnecessarily double the backup's peak resident memory.
        drop(bytes);
        let back = self
            .sealer
            .unseal(&sealed)
            .map_err(|e| format!("暗号化したバックアップを読み戻せません: {e}"))?;
        if back.len() as u64 != size || sha256_hex(&back) != sha256 {
            return Err("暗号化したバックアップが元の DB と一致しません。".into());
        }
        drop(back);
        let meta = Meta {
            created_at: vdoc::now_iso8601(),
            created_ms,
            size,
            sha256,
            schema: store::SCHEMA_VERSION,
            summary: summary.clone(),
        };
        let json = serde_json::to_vec_pretty(&meta).map_err(|e| e.to_string())?;
        let temp = self.dir.join(format!("{id}.json.tmp"));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|e| format!("バックアップの目録一時ファイルを作れません: {e}"))?;
        file.write_all(&json)
            .and_then(|()| file.sync_all())
            .map_err(|e| format!("バックアップの目録を書けません: {e}"))?;
        drop(file);
        std::fs::rename(&temp, self.meta(id))
            .map_err(|e| format!("バックアップの目録を確定できません: {e}"))?;
        sync_directory(&self.dir)
            .map_err(|e| format!("バックアップの目録を永続化できません: {e}"))?;
        Ok(DbBackupInfo {
            id: id.to_owned(),
            created_at: meta.created_at,
            created_ms,
            summary,
        })
    }

    /// 新しい世代ができた後に、古い世代を上限を超える分だけ消す。目録の無い作りかけも消す。
    fn prune(&self, keep: &str) {
        for old in self.list().iter().skip(DB_BACKUP_GENERATIONS) {
            if old.id != keep {
                let _ = std::fs::remove_file(self.meta(&old.id));
                let _ = std::fs::remove_file(self.sealed(&old.id));
            }
        }
        let valid: Vec<String> = self.list().into_iter().map(|b| b.id).collect();
        if let Ok(entries) = std::fs::read_dir(&self.dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if let Some(id) = name.strip_suffix(".sealed")
                    && !valid.iter().any(|v| v == id)
                    && !self.dir.join(format!("{id}.claim")).exists()
                {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
    }

    /// 世代を読み戻して検査し、平文の DB を `out` に書く。中身の概要を返す。
    pub fn extract(&self, id: &str, out: &Path) -> Result<StoreSummary, String> {
        let meta: Meta = std::fs::read(self.meta(id))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or_else(|| "そのバックアップはありません。".to_owned())?;
        if meta.schema != store::SCHEMA_VERSION {
            return Err(format!(
                "このバックアップのDB schema {} は現在の版 {} と互換性がありません。",
                meta.schema,
                store::SCHEMA_VERSION
            ));
        }
        let bytes = self.sealer.unseal(&self.sealed(id)).map_err(|e| {
            format!("バックアップを読めません（別の PC・利用者の鍵か、壊れています）: {e}")
        })?;
        if bytes.len() as u64 != meta.size || sha256_hex(&bytes) != meta.sha256 {
            return Err("バックアップが目録と一致しません（壊れています）。".into());
        }
        remove_db(out);
        std::fs::write(out, &bytes).map_err(|e| format!("復元する DB を書けません: {e}"))?;
        store::verify_file(out).map_err(|e| {
            remove_db(out);
            format!("バックアップの DB を確かめられません: {e}")
        })
    }

    /// 今の DB を退避して、検査済みの `restored` に置き換える。退避したファイルを返す。
    pub fn replace(&self, db: &Path, restored: &Path, kind: &str) -> Result<PathBuf, String> {
        let aside = self.dir.join(format!("{kind}-{:013}.db", now_ms()));
        if db.exists() {
            move_db(db, &aside).map_err(|e| format!("今の DB を退避できません: {e}"))?;
        }
        if let Err(e) = move_db(restored, db) {
            // Preserve the original DB even when the replacement itself only partly moved.
            let rollback = if aside.exists() {
                move_db(&aside, db)
                    .err()
                    .map(|rollback| format!("; 元の DB の復元にも失敗しました: {rollback}"))
            } else {
                None
            };
            return Err(format!(
                "DB を置き換えられません: {e}{}",
                rollback.unwrap_or_default()
            ));
        }
        self.trim_aside(kind);
        Ok(aside)
    }

    /// 退避した DB は新しいものだけ残す。
    fn trim_aside(&self, kind: &str) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let mut aside: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with(&format!("{kind}-")))
                    && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("db"))
            })
            .collect();
        aside.sort();
        let excess = aside.len().saturating_sub(KEPT_ASIDE);
        for old in &aside[..excess] {
            remove_db(old);
        }
    }

    /// 一時ファイルの置き場（復元する DB を書く）。
    pub fn scratch(&self, name: &str) -> PathBuf {
        self.dir.join(format!("{name}.restoring.db"))
    }
}

/// 復元で失われる範囲（今の DB にあってバックアップに無い、または語が減る辞書）。
pub fn losses(current: &StoreSummary, restored: &StoreSummary) -> Vec<String> {
    current
        .dictionaries
        .iter()
        .filter_map(
            |(name, count)| match restored.dictionaries.iter().find(|(n, _)| n == name) {
                None => Some(format!("辞書「{name}」（{count} 語）")),
                Some((_, after)) if after < count => {
                    Some(format!("辞書「{name}」の {} 語", count - after))
                }
                Some(_) => None,
            },
        )
        .collect()
}

fn view(info: &DbBackupInfo) -> AppDbBackupView {
    let terms: usize = info.summary.dictionaries.iter().map(|(_, n)| n).sum();
    AppDbBackupView {
        id: info.id.clone(),
        created_at: info.created_at.clone(),
        dictionaries: u32::try_from(info.summary.dictionaries.len()).unwrap_or(u32::MAX),
        terms: u32::try_from(terms).unwrap_or(u32::MAX),
    }
}

impl Core {
    pub(crate) fn app_db_event(&self) -> CoreEvent {
        CoreEvent::AppDbBackupsChanged {
            backups: self.app_db.clone(),
        }
    }

    /// バックアップの表示を更新する（変わったときだけイベント）。
    pub(crate) fn set_app_db(
        &mut self,
        unavailable: Option<String>,
        working: bool,
        items: &[DbBackupInfo],
    ) -> Option<CoreEvent> {
        let next = AppDbBackupsView {
            unavailable,
            working,
            items: items.iter().map(view).collect(),
        };
        if next == self.app_db {
            return None;
        }
        self.app_db = next;
        Some(self.app_db_event())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn move_db_rejects_existing_target_sidecar_without_moving_source() {
        let dir = std::env::temp_dir().join(format!("db-move-collision-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let from = dir.join("source.db");
        let to = dir.join("target.db");
        let from_wal = PathBuf::from(format!("{}-wal", from.display()));
        let to_wal = PathBuf::from(format!("{}-wal", to.display()));
        std::fs::write(&from, b"db").unwrap();
        std::fs::write(&from_wal, b"source-wal").unwrap();
        std::fs::write(&to_wal, b"target-wal").unwrap();

        let error = move_db(&from, &to).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&from).unwrap(), b"db");
        assert_eq!(std::fs::read(&from_wal).unwrap(), b"source-wal");
        assert_eq!(std::fs::read(&to_wal).unwrap(), b"target-wal");
        assert!(!to.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn move_db_preflights_all_sidecars_before_moving_anything() {
        let dir = std::env::temp_dir().join(format!("db-move-preflight-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let from = dir.join("source.db");
        let to = dir.join("target.db");
        let from_wal = PathBuf::from(format!("{}-wal", from.display()));
        let from_shm = PathBuf::from(format!("{}-shm", from.display()));
        let to_wal = PathBuf::from(format!("{}-wal", to.display()));
        let to_shm = PathBuf::from(format!("{}-shm", to.display()));
        std::fs::write(&from, b"db").unwrap();
        std::fs::write(&from_wal, b"wal").unwrap();
        std::fs::write(&from_shm, b"shm").unwrap();
        // An existing destination sidecar must be rejected before any source member moves.
        std::fs::create_dir(&to_shm).unwrap();

        assert!(move_db(&from, &to).is_err());
        assert_eq!(std::fs::read(&from).unwrap(), b"db");
        assert_eq!(std::fs::read(&from_wal).unwrap(), b"wal");
        assert_eq!(std::fs::read(&from_shm).unwrap(), b"shm");
        assert!(!to.exists());
        assert!(!to_wal.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
