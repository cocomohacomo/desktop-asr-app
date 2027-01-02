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

use messages::tr;
use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use fs4::FileExt;

use contract::{AppDbBackupView, AppDbBackupsView, CoreEvent};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use store::StoreSummary;

use crate::core::Core;
use crate::lock::{self, Owner};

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

/// Serialize backup creation/pruning, extraction and database replacement across processes.
/// The kernel releases this lock after a crash; it is never reclaimed by elapsed time.
fn backup_operation_lock(dir: &Path) -> Result<File, String> {
    let path = dir.join(".operations.guard");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
        .map_err(|e| tr!("appDbBackup.backupOperationLock", e = e))?;
    FileExt::lock(&file).map_err(|e| tr!("appDbBackup.backupOperationLock2", e = e))?;
    Ok(file)
}

fn remove_file_if_exists(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

fn remove_db_checked(path: &Path) -> std::io::Result<()> {
    for suffix in DB_PARTS {
        remove_file_if_exists(&db_part(path, suffix))?;
    }
    Ok(())
}

/// DB と一緒にできるファイル（WAL など）。本体は最後（空の接尾辞）。
const DB_PARTS: [&str; 4] = ["-wal", "-shm", "-journal", ""];

fn db_part(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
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
    for suffix in DB_PARTS {
        let target = db_part(to, suffix);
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
    for suffix in DB_PARTS {
        let source = db_part(from, suffix);
        if !source.exists() {
            continue;
        }
        let target = db_part(to, suffix);
        if let Err(error) = crate::fault::point("db_backup.move_part")
            .map_err(std::io::Error::other)
            .and_then(|()| std::fs::rename(&source, &target))
        {
            let mut rollback_errors = Vec::new();
            for (moved_to, moved_from) in moves.iter().rev() {
                if let Err(rollback) = std::fs::rename(moved_to, moved_from) {
                    rollback_errors.push(format!("{}: {rollback}", moved_to.display()));
                }
            }
            if rollback_errors.is_empty() {
                return Err(error);
            }
            return Err(std::io::Error::other(tr!(
                "appDbBackup.moveDb",
                error = error,
                join = rollback_errors.join(", ")
            )));
        }
        moves.push((target, source));
    }
    Ok(())
}

fn remove_db(path: &Path) {
    for suffix in DB_PARTS {
        let _ = std::fs::remove_file(db_part(path, suffix));
    }
}

impl DbBackups {
    /// 置き場を用意する（作れなければ理由）。
    pub fn open(dir: &Path, sealer: Arc<dyn Sealer>) -> Result<Self, String> {
        std::fs::create_dir_all(dir)
            .map_err(|e| tr!("appDbBackup.open", dir = dir.display(), e = e))?;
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

    /// Clean staging files only after acquiring the OS-managed claim of a verifiably
    /// terminated owner. Age alone is not proof that a backup operation has stopped.
    fn sweep_stale_creations(&self) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let me = Owner::current();
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(id) = path
                .file_name()
                .and_then(|n| n.to_str())
                .and_then(|n| n.strip_suffix(".claim"))
                .map(str::to_owned)
            else {
                continue;
            };
            if lock::acquire_claim(&path, &me).is_err() {
                // Live, remote, malformed, or unverifiable owners fail closed.
                continue;
            }
            let committed = self.meta(&id).exists();
            // Remove the plaintext staging DB and temporary manifest in either case.
            // A committed manifest/sealed generation is preserved.
            let cleanup = remove_db_checked(&self.dir.join(format!("{id}.creating.db")))
                .and_then(|()| remove_file_if_exists(&self.dir.join(format!("{id}.json.tmp"))))
                .and_then(|()| {
                    if committed {
                        Ok(())
                    } else {
                        remove_file_if_exists(&self.sealed(&id))
                    }
                });
            if let Err(error) = cleanup {
                eprintln!("app-core: stale backup cleanup incomplete for {id}: {error}");
                // Keep our claim until process exit; a later sweep can then retry safely.
                continue;
            }
            lock::release_claim(&path, &me);
        }
    }
    /// 世代を作る。成功したら古い世代を消す。
    pub fn create(&self, db: &Path) -> Result<DbBackupInfo, String> {
        let _operations = backup_operation_lock(&self.dir)?;
        self.sweep_stale_creations();
        let owner = Owner::current();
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
            match lock::acquire_claim(&claim, &owner) {
                Ok(()) => break (candidate, claim),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(tr!("appDbBackup.create", error = error)),
            }
        };
        let plain = self.dir.join(format!("{id}.creating.db"));
        remove_db(&plain);
        let result = self.create_from(db, &id, &plain, created_ms);
        if let Err(error) = remove_db_checked(&plain) {
            // Keep the claim until process exit; the next startup sweep will only
            // remove this plaintext staging file after proving the owner is dead.
            return Err(match result {
                Ok(_) => tr!("appDbBackup.create2", error = error),
                Err(reason) => tr!("appDbBackup.create3", reason = reason, error = error),
            });
        }
        if result.is_err() {
            // A manifest may have been published before a directory-sync error.
            // Preserve that potentially valid generation instead of deleting it.
            if !self.meta(&id).exists() {
                let cleanup = remove_db_checked(&plain)
                    .and_then(|()| remove_file_if_exists(&self.sealed(&id)))
                    .and_then(|()| remove_file_if_exists(&self.dir.join(format!("{id}.json.tmp"))));
                if let Err(error) = cleanup {
                    eprintln!("app-core: failed backup cleanup for {id}: {error}");
                    // Keep the owner claim until process exit so cleanup can be retried safely.
                    return result;
                }
            }
        } else {
            self.prune(&id);
        }
        lock::release_claim(&claim, &owner);
        result
    }

    fn create_from(
        &self,
        db: &Path,
        id: &str,
        plain: &Path,
        created_ms: u64,
    ) -> Result<DbBackupInfo, String> {
        store::backup_file(db, plain).map_err(|e| tr!("appDbBackup.createFrom", e = e))?;
        let summary =
            store::verify_file(plain).map_err(|e| tr!("appDbBackup.createFrom2", e = e))?;
        let bytes = std::fs::read(plain).map_err(|e| tr!("appDbBackup.createFrom3", e = e))?;
        let size = u64::try_from(bytes.len()).unwrap_or(u64::MAX);
        let sha256 = sha256_hex(&bytes);
        let sealed = self.sealed(id);
        self.sealer
            .seal(&sealed, &bytes)
            .map_err(|e| tr!("appDbBackup.createFrom4", e = e))?;
        // Do not keep the plaintext snapshot alive while unsealing the verification
        // copy. Both buffers scale with the full database size; overlapping them
        // would unnecessarily double the backup's peak resident memory.
        drop(bytes);
        let back = self
            .sealer
            .unseal(&sealed)
            .map_err(|e| tr!("appDbBackup.createFrom5", e = e))?;
        if back.len() as u64 != size || sha256_hex(&back) != sha256 {
            return Err(tr!("appDbBackup.createFrom6").into());
        }
        drop(back);
        crate::fault::point("db_backup.create_sealed")?;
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
            .map_err(|e| tr!("appDbBackup.createFrom7", e = e))?;
        file.write_all(&json)
            .and_then(|()| file.sync_all())
            .map_err(|e| tr!("appDbBackup.createFrom8", e = e))?;
        drop(file);
        crate::fault::point("db_backup.create_meta")?;
        std::fs::rename(&temp, self.meta(id)).map_err(|e| tr!("appDbBackup.createFrom9", e = e))?;
        sync_directory(&self.dir).map_err(|e| tr!("appDbBackup.createFrom10", e = e))?;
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
            if old.id != keep && !self.dir.join(format!("{}.claim", old.id)).exists() {
                if crate::fault::point("db_backup.prune_remove").is_err() {
                    return;
                }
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
        let _operations = backup_operation_lock(&self.dir)?;
        crate::fault::point("db_backup.extract_locked")?;
        let meta: Meta = std::fs::read(self.meta(id))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or_else(|| tr!("appDbBackup.extract").to_owned())?;
        if meta.schema != store::SCHEMA_VERSION {
            return Err(tr!(
                "appDbBackup.extract2",
                schema = meta.schema,
                schema_version = store::SCHEMA_VERSION
            ));
        }
        let bytes = self
            .sealer
            .unseal(&self.sealed(id))
            .map_err(|e| tr!("appDbBackup.extract3", e = e))?;
        if bytes.len() as u64 != meta.size || sha256_hex(&bytes) != meta.sha256 {
            return Err(tr!("appDbBackup.extract4").into());
        }
        remove_db(out);
        std::fs::write(out, &bytes).map_err(|e| tr!("appDbBackup.extract5", e = e))?;
        store::verify_file(out).map_err(|e| {
            remove_db(out);
            tr!("appDbBackup.extract6", e = e)
        })
    }

    /// 今の DB を退避して、検査済みの `restored` に置き換える。退避したファイルを返す。
    ///
    /// 置き換えは複数の rename なので、始める前に「復元の途中」の記録（[`RESTORE_INTENT`]）を
    /// 永続化し、終わってから消す。途中でプロセスが止まっても、次の起動で
    /// [`finish_interrupted_restore`] が元の DB か置き換えた DB のどちらかに揃える
    /// （空の DB を作って元の DB を見失わない）。
    pub fn replace(&self, db: &Path, restored: &Path, kind: &str) -> Result<PathBuf, String> {
        let _operations = backup_operation_lock(&self.dir)?;
        let aside = self.dir.join(format!("{kind}-{:013}.db", now_ms()));
        let intent = RestoreIntent {
            db: db.to_owned(),
            aside: aside.clone(),
            restored: restored.to_owned(),
        };
        write_intent(&self.dir, &intent).map_err(|e| tr!("appDbBackup.replace", e = e))?;
        if db.exists()
            && let Err(e) = move_db(db, &aside)
        {
            // move_db は自分で巻き戻す。巻き戻せず退避先に一部（WAL など）が残ったときは
            // 記録を残し、次の起動で DB の隣へ戻す。
            if db.exists()
                && DB_PARTS
                    .iter()
                    .all(|suffix| !db_part(&aside, suffix).exists())
            {
                let _ = clear_intent(&self.dir);
            }
            return Err(tr!("appDbBackup.replace2", e = e));
        }
        crate::fault::point("db_backup.replace_aside_done")?;
        if let Err(e) = move_db(restored, db) {
            // Preserve the original DB even when the replacement itself only partly moved.
            let rollback = if aside.exists() {
                move_db(&aside, db)
                    .err()
                    .map(|rollback| tr!("appDbBackup.replace3", rollback = rollback))
            } else {
                None
            };
            if rollback.is_none() {
                let _ = clear_intent(&self.dir);
            }
            return Err(tr!(
                "appDbBackup.replace4",
                e = e,
                rollback = rollback.unwrap_or_default()
            ));
        }
        crate::fault::point("db_backup.replace_parent_sync")?;
        sync_directory(db.parent().unwrap_or_else(|| Path::new(".")))
            .map_err(|e| tr!("appDbBackup.replace5", e = e))?;
        crate::fault::point("db_backup.replace_done")?;
        clear_intent(&self.dir).map_err(|e| tr!("appDbBackup.replace6", e = e))?;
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

/// DB の置き換えの途中の記録（置き場の中）。
pub const RESTORE_INTENT: &str = "restore-intent.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RestoreIntent {
    db: PathBuf,
    aside: PathBuf,
    restored: PathBuf,
}

fn write_intent(dir: &Path, intent: &RestoreIntent) -> std::io::Result<()> {
    let body = serde_json::to_vec_pretty(intent).map_err(std::io::Error::other)?;
    let target = dir.join(RESTORE_INTENT);
    let temp = dir.join(format!("{RESTORE_INTENT}.{}.tmp", std::process::id()));
    let _ = std::fs::remove_file(&temp);
    let result = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(&body)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, &target)?;
        sync_directory(dir)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

fn clear_intent(dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(dir.join(RESTORE_INTENT)) {
        Ok(()) => sync_directory(dir),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// 途中で止まった DB の置き換えを揃えた結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InterruptedRestore {
    /// 途中の記録は無い。
    None,
    /// 置き換えは終わっていた（今の DB は復元したもの。元の DB は `aside`）。
    Completed { aside: PathBuf },
    /// 置き換えの前に止まっていたので元の DB に戻した。
    RolledBack,
}

/// 起動時（DB を開く前）に、前回止まった DB の置き換えを揃える。
///
/// - DB の本体があれば、置き換えは終わっている（本体は最後に動かす）か始まっていない。
///   退避の途中で WAL などだけ動いていれば DB の隣へ戻す。
/// - DB の本体が無く退避した本体があれば、元の DB に戻す（復元途中のファイルは復元用の
///   一時ファイルへ戻す）。
/// - どちらも無ければ揃えられない: 記録を残して失敗を返す（空の DB で上書きしない）。
pub fn finish_interrupted_restore(dir: &Path) -> Result<InterruptedRestore, String> {
    if !dir.exists() {
        return Ok(InterruptedRestore::None);
    }
    let _operations = backup_operation_lock(dir)?;
    let path = dir.join(RESTORE_INTENT);
    let intent: RestoreIntent = match std::fs::read(&path) {
        Ok(body) => serde_json::from_slice(&body).map_err(|e| {
            tr!(
                "appDbBackup.finishInterruptedRestore",
                path = path.display(),
                e = e
            )
        })?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(InterruptedRestore::None);
        }
        Err(error) => return Err(tr!("appDbBackup.finishInterruptedRestore2", error = error)),
    };
    let RestoreIntent {
        db,
        aside,
        restored,
    } = &intent;
    let outcome = if db.is_file() {
        if aside.is_file() {
            InterruptedRestore::Completed {
                aside: aside.clone(),
            }
        } else {
            // 退避の途中（WAL などだけ先に動いた）なら、本体の隣へ戻す。
            for suffix in &DB_PARTS[..3] {
                let (moved, home) = (db_part(aside, suffix), db_part(db, suffix));
                if moved.exists() && !home.exists() {
                    std::fs::rename(&moved, &home)
                        .map_err(|e| tr!("appDbBackup.finishInterruptedRestore3", e = e))?;
                }
            }
            InterruptedRestore::RolledBack
        }
    } else if aside.is_file() {
        // 置き換えの途中: DB の場所にある付随ファイルは復元したもの。復元用の一時ファイルへ戻す。
        for suffix in &DB_PARTS[..3] {
            let (stray, back) = (db_part(db, suffix), db_part(restored, suffix));
            if stray.exists() {
                if back.exists() {
                    return Err(tr!(
                        "appDbBackup.finishInterruptedRestore4",
                        stray = stray.display(),
                        back = back.display(),
                        aside = aside.display()
                    ));
                }
                std::fs::rename(&stray, &back)
                    .map_err(|e| tr!("appDbBackup.finishInterruptedRestore5", e = e))?;
            }
        }
        move_db(aside, db).map_err(|e| {
            tr!(
                "appDbBackup.finishInterruptedRestore6",
                aside = aside.display(),
                e = e
            )
        })?;
        InterruptedRestore::RolledBack
    } else {
        return Err(tr!(
            "appDbBackup.finishInterruptedRestore7",
            path = path.display()
        ));
    };
    crate::fault::point("db_backup.recovery_parent_sync")?;
    sync_directory(db.parent().unwrap_or_else(|| Path::new(".")))
        .map_err(|e| tr!("appDbBackup.finishInterruptedRestore8", e = e))?;
    clear_intent(dir).map_err(|e| tr!("appDbBackup.finishInterruptedRestore9", e = e))?;
    Ok(outcome)
}

/// 復元で失われる範囲（今の DB にあってバックアップに無い、または語が減る辞書）。
pub fn losses(current: &StoreSummary, restored: &StoreSummary) -> Vec<String> {
    current
        .dictionaries
        .iter()
        .filter_map(
            |(name, count)| match restored.dictionaries.iter().find(|(n, _)| n == name) {
                None => Some(tr!("appDbBackup.losses", name = name, count = count)),
                Some((_, after)) if after < count => Some(tr!(
                    "appDbBackup.losses2",
                    name = name,
                    after = count - after
                )),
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

    struct PlainSealer;
    impl Sealer for PlainSealer {
        fn seal(&self, path: &Path, data: &[u8]) -> Result<(), String> {
            std::fs::write(path, data).map_err(|e| e.to_string())
        }
        fn unseal(&self, path: &Path) -> Result<Vec<u8>, String> {
            std::fs::read(path).map_err(|e| e.to_string())
        }
    }

    /// 復元の置き換えの試験用の置き場（今の DB と WAL、復元する DB と WAL）。
    fn restore_fixture(label: &str) -> (PathBuf, DbBackups, PathBuf, PathBuf) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "db-restore-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let backups = DbBackups::open(&dir.join("backups"), Arc::new(PlainSealer)).unwrap();
        let db = dir.join("app.db");
        std::fs::write(&db, b"old").unwrap();
        std::fs::write(db_part(&db, "-wal"), b"old-wal").unwrap();
        let restored = backups.scratch("restore");
        std::fs::write(&restored, b"new").unwrap();
        std::fs::write(db_part(&restored, "-wal"), b"new-wal").unwrap();
        (dir, backups, db, restored)
    }

    fn read(path: &Path) -> Option<Vec<u8>> {
        std::fs::read(path).ok()
    }

    fn aside_of(backups: &DbBackups) -> Option<PathBuf> {
        std::fs::read_dir(&backups.dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .find(|p| {
                p.extension().is_some_and(|e| e == "db")
                    && p.file_name()
                        .and_then(|n| n.to_str())
                        .is_some_and(|n| n.starts_with("before-restore-"))
            })
    }

    /// 置き換えのどの段で止まっても、次の起動で「元の DB と WAL」か「復元した DB と WAL
    /// （元の DB と WAL は退避先）」のどちらかに揃う（R22-B1）。
    #[test]
    fn restore_interrupted_at_any_step_is_settled_on_next_start() {
        let (dir, backups, db, restored) = restore_fixture("probe");
        let points = crate::fault::record(|| {
            backups.replace(&db, &restored, "before-restore").unwrap();
        });
        let _ = std::fs::remove_dir_all(dir);
        assert!(points.len() >= 5, "故障注入点: {points:?}");

        for (index, point) in points.iter().enumerate() {
            let nth = points[..=index].iter().filter(|p| *p == point).count();
            let (dir, backups, db, restored) = restore_fixture("crash");
            crate::fault::arm_crash(point, nth);
            let crashed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                backups.replace(&db, &restored, "before-restore")
            }));
            assert!(crashed.is_err(), "{point}#{nth} で止まる");

            let settled = finish_interrupted_restore(&backups.dir).unwrap();
            assert!(
                !backups.dir.join(RESTORE_INTENT).exists(),
                "{point}#{nth}: 記録を消す"
            );
            let current = (read(&db), read(&db_part(&db, "-wal")));
            if current == (Some(b"old".to_vec()), Some(b"old-wal".to_vec())) {
                assert_eq!(settled, InterruptedRestore::RolledBack, "{point}#{nth}");
                // 復元する DB も失われていない（もう一度復元できる）。
                assert_eq!(
                    read(&restored).as_deref(),
                    Some(&b"new"[..]),
                    "{point}#{nth}"
                );
            } else {
                assert_eq!(
                    current,
                    (Some(b"new".to_vec()), Some(b"new-wal".to_vec())),
                    "{point}#{nth}: 元か復元のどちらかに揃う"
                );
                let aside = aside_of(&backups).expect("元の DB は退避先に残る");
                assert_eq!(
                    settled,
                    InterruptedRestore::Completed {
                        aside: aside.clone()
                    }
                );
                assert_eq!(read(&aside).as_deref(), Some(&b"old"[..]));
                assert_eq!(
                    read(&db_part(&aside, "-wal")).as_deref(),
                    Some(&b"old-wal"[..])
                );
            }
            // もう一度呼んでも何もしない（冪等）。
            assert_eq!(
                finish_interrupted_restore(&backups.dir),
                Ok(InterruptedRestore::None)
            );
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn failed_restore_step_rolls_back_and_clears_the_record() {
        let (dir, backups, db, restored) = restore_fixture("fail");
        // 復元する WAL を動かした直後の 2 つ目の移動（復元の本体）を失敗させる。
        crate::fault::arm("db_backup.move_part", 4);
        assert!(backups.replace(&db, &restored, "before-restore").is_err());
        assert_eq!(read(&db).as_deref(), Some(&b"old"[..]));
        assert_eq!(
            read(&db_part(&db, "-wal")).as_deref(),
            Some(&b"old-wal"[..])
        );
        assert_eq!(read(&restored).as_deref(), Some(&b"new"[..]));
        assert!(!backups.dir.join(RESTORE_INTENT).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn restore_record_without_any_database_is_kept_and_reported() {
        let (dir, backups, db, restored) = restore_fixture("lost");
        write_intent(
            &backups.dir,
            &RestoreIntent {
                db: db.clone(),
                aside: backups.dir.join("before-restore-1.db"),
                restored: restored.clone(),
            },
        )
        .unwrap();
        std::fs::remove_file(&db).unwrap();
        assert!(finish_interrupted_restore(&backups.dir).is_err());
        assert!(backups.dir.join(RESTORE_INTENT).exists(), "記録は残す");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// CODE-04: 置き換えに失敗し、ロールバックも失敗したら記録を残し、次の起動で元の DB に戻す。
    #[test]
    fn failed_rollback_keeps_the_record_and_next_start_restores_the_old_database() {
        let (dir, backups, db, restored) = restore_fixture("rollback");
        // 退避の 2 回の移動は通し、3 回目（復元する WAL）以降の移動を全て失敗させる
        // （置き換えもロールバックも失敗する）。
        crate::fault::fail_from("db_backup.move_part", 3);
        let result = backups.replace(&db, &restored, "before-restore");
        crate::fault::disarm();
        let error = result.unwrap_err();
        assert!(error.contains("元の DB の復元にも失敗"), "{error}");
        assert!(backups.dir.join(RESTORE_INTENT).exists(), "記録を残す");
        assert!(!db.exists(), "元の DB は退避先にある");
        // 次の起動: 元の DB と WAL に戻し、復元する DB も残す。
        assert_eq!(
            finish_interrupted_restore(&backups.dir),
            Ok(InterruptedRestore::RolledBack)
        );
        assert_eq!(read(&db).as_deref(), Some(&b"old"[..]));
        assert_eq!(
            read(&db_part(&db, "-wal")).as_deref(),
            Some(&b"old-wal"[..])
        );
        assert_eq!(read(&restored).as_deref(), Some(&b"new"[..]));
        assert_eq!(
            read(&db_part(&restored, "-wal")).as_deref(),
            Some(&b"new-wal"[..])
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn replace_parent_sync_failure_keeps_restore_intent_until_restart_reconciles() {
        let (dir, backups, db, restored) = restore_fixture("replace-parent-sync");
        crate::fault::arm("db_backup.replace_parent_sync", 1);
        assert!(backups.replace(&db, &restored, "before-restore").is_err());
        crate::fault::disarm();
        assert!(backups.dir.join(RESTORE_INTENT).exists());
        assert_eq!(read(&db).as_deref(), Some(&b"new"[..]));
        assert_eq!(
            finish_interrupted_restore(&backups.dir),
            Ok(InterruptedRestore::Completed {
                aside: aside_of(&backups).unwrap(),
            })
        );
        assert!(!backups.dir.join(RESTORE_INTENT).exists());
        assert_eq!(read(&db).as_deref(), Some(&b"new"[..]));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn recovery_parent_sync_failure_keeps_restore_intent_for_retry() {
        let (dir, backups, db, restored) = restore_fixture("recovery-parent-sync");
        let aside = backups.dir.join("before-restore-recovery-sync.db");
        move_db(&db, &aside).unwrap();
        move_db(&restored, &db).unwrap();
        write_intent(
            &backups.dir,
            &RestoreIntent {
                db: db.clone(),
                aside: aside.clone(),
                restored: restored.clone(),
            },
        )
        .unwrap();
        crate::fault::arm("db_backup.recovery_parent_sync", 1);
        assert!(finish_interrupted_restore(&backups.dir).is_err());
        crate::fault::disarm();
        assert!(backups.dir.join(RESTORE_INTENT).exists());
        assert_eq!(read(&db).as_deref(), Some(&b"new"[..]));
        assert_eq!(
            finish_interrupted_restore(&backups.dir),
            Ok(InterruptedRestore::Completed {
                aside: aside.clone()
            })
        );
        assert!(!backups.dir.join(RESTORE_INTENT).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// CODE-04: 壊れた記録は揃え方が分からないので、DB に触らず記録も残す。
    #[test]
    fn corrupt_restore_record_leaves_everything_untouched() {
        let (dir, backups, db, _restored) = restore_fixture("corrupt-intent");
        std::fs::write(backups.dir.join(RESTORE_INTENT), b"{not json").unwrap();
        assert!(finish_interrupted_restore(&backups.dir).is_err());
        assert!(backups.dir.join(RESTORE_INTENT).exists());
        assert_eq!(read(&db).as_deref(), Some(&b"old"[..]));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// CODE-04: 退避の途中で失敗し、巻き戻しも失敗して WAL だけ退避先に残ったら、記録を残し、
    /// 次の起動で WAL を DB の隣へ戻す（WAL の中身を失わない）。
    #[test]
    fn stranded_wal_from_a_failed_aside_move_is_returned_on_next_start() {
        let (dir, backups, db, restored) = restore_fixture("stranded");
        // 退避の 1 回目（WAL）は通し、2 回目（本体）と巻き戻しを失敗させる。
        crate::fault::fail_from("db_backup.move_part", 2);
        let result = backups.replace(&db, &restored, "before-restore");
        crate::fault::disarm();
        assert!(result.is_err());
        // 巻き戻しは move_db の中の rename なので故障点を通らず成功する。WAL は戻っている。
        assert_eq!(
            read(&db_part(&db, "-wal")).as_deref(),
            Some(&b"old-wal"[..])
        );
        assert_eq!(
            finish_interrupted_restore(&backups.dir),
            Ok(InterruptedRestore::None)
        );
        // 巻き戻しも失敗した状態（WAL だけ退避先）を作り、次の起動で戻ることを確かめる。
        let aside = backups.dir.join("before-restore-0000000000002.db");
        write_intent(
            &backups.dir,
            &RestoreIntent {
                db: db.clone(),
                aside: aside.clone(),
                restored: restored.clone(),
            },
        )
        .unwrap();
        std::fs::rename(db_part(&db, "-wal"), db_part(&aside, "-wal")).unwrap();
        assert_eq!(
            finish_interrupted_restore(&backups.dir),
            Ok(InterruptedRestore::RolledBack)
        );
        assert_eq!(read(&db).as_deref(), Some(&b"old"[..]));
        assert_eq!(
            read(&db_part(&db, "-wal")).as_deref(),
            Some(&b"old-wal"[..])
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn backup_operation_lock_serializes_restore_and_backup_mutation_paths() {
        let dir = std::env::temp_dir().join(format!("db-operation-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let held = backup_operation_lock(&dir).unwrap();
        let other_dir = dir.clone();
        let (started_tx, started_rx) = std::sync::mpsc::channel();
        let (acquired_tx, acquired_rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            started_tx.send(()).unwrap();
            let _guard = backup_operation_lock(&other_dir).unwrap();
            acquired_tx.send(()).unwrap();
        });
        started_rx.recv_timeout(Duration::from_secs(1)).unwrap();
        assert!(
            acquired_rx
                .recv_timeout(Duration::from_millis(100))
                .is_err(),
            "a concurrent restore/backup mutation must wait for the shared OS lock"
        );
        drop(held);
        acquired_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        worker.join().unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stale_age_does_not_reclaim_a_live_backup_claim() {
        let dir = std::env::temp_dir().join(format!("db-live-claim-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let backups = DbBackups::open(&dir, Arc::new(PlainSealer)).unwrap();
        let id = "appdb-live-test";
        let claim = backups.dir.join(format!("{id}.claim"));
        let owner = Owner::current();
        lock::acquire_claim(&claim, &owner).unwrap();
        let old = SystemTime::now() - Duration::from_secs(24 * 60 * 60);
        std::fs::File::options()
            .write(true)
            .open(&claim)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let plain = backups.dir.join(format!("{id}.creating.db"));
        let sealed = backups.sealed(id);
        let temp_meta = backups.dir.join(format!("{id}.json.tmp"));
        std::fs::write(&plain, b"in-progress plaintext").unwrap();
        std::fs::write(&sealed, b"in-progress sealed").unwrap();
        std::fs::write(&temp_meta, b"in-progress metadata").unwrap();
        backups.sweep_stale_creations();
        assert!(claim.exists());
        assert_eq!(std::fs::read(&plain).unwrap(), b"in-progress plaintext");
        assert_eq!(std::fs::read(&sealed).unwrap(), b"in-progress sealed");
        assert_eq!(std::fs::read(&temp_meta).unwrap(), b"in-progress metadata");
        lock::release_claim(&claim, &owner);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// CODE-19: 作成のどの段で止まっても、作りかけの世代は一覧に出ず、既存の世代は残る。
    /// 止まった作成の残り（平文の複製を含む）は、予約が古くなった後の作成で片付く。
    #[test]
    fn interrupted_backup_creation_is_invisible_and_swept_later() {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "db-create-crash-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("app.db");
        drop(store::Store::open(&db).unwrap());
        let backups = DbBackups::open(&dir.join("backups"), Arc::new(PlainSealer)).unwrap();
        let good = backups.create(&db).unwrap();
        for point in ["db_backup.create_sealed", "db_backup.create_meta"] {
            crate::fault::arm_crash(point, 1);
            let crashed =
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| backups.create(&db)));
            assert!(crashed.is_err(), "{point}");
            let listed: Vec<String> = backups.list().into_iter().map(|b| b.id).collect();
            assert_eq!(
                listed,
                std::slice::from_ref(&good.id),
                "{point}: 作りかけは出ない"
            );
        }
        // A verifiably dead owner can be reclaimed; elapsed time alone is not proof.
        let mut child = std::process::Command::new(if cfg!(windows) { "cmd" } else { "true" })
            .args(if cfg!(windows) {
                &["/C", "exit"][..]
            } else {
                &[][..]
            })
            .spawn()
            .unwrap();
        let dead_pid = child.id();
        child.wait().unwrap();
        let dead_owner = Owner {
            pid: dead_pid,
            process_start: Some("dead-process-start".into()),
            instance: "deadc1a1dead0001".into(),
            ..Owner::current()
        };
        for entry in std::fs::read_dir(&backups.dir).unwrap().flatten() {
            if entry.path().extension().is_some_and(|e| e == "claim") {
                std::fs::write(entry.path(), serde_json::to_vec(&dead_owner).unwrap()).unwrap();
            }
        }
        backups.create(&db).unwrap();
        let names: Vec<String> = std::fs::read_dir(&backups.dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(
            names.iter().all(|n| {
                let extension = Path::new(n).extension().and_then(|e| e.to_str());
                !n.contains(".creating.") && !matches!(extension, Some("claim" | "tmp"))
            }),
            "{names:?}"
        );
        assert_eq!(backups.list().len(), 2);
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// CODE-03/20: 別プロセスのバックアップ・復元・整理の競合と、強制終了後の回復。
///
/// 子プロセスを故障注入点で止めて操作のロックを持たせたまま、親が別の操作を始める。
/// 親の操作は子が続くか終わる（強制終了でも OS がロックを外す）まで進まないこと、
/// 終わった後に DB・世代・予約・復元の記録がそろっていることを確かめる。
#[cfg(test)]
mod multiprocess_tests {
    use std::sync::mpsc;

    use super::*;
    use crate::child_process::{self, Child};

    const TEST: &str = "db_backup::multiprocess_tests::child_entry";
    const MARK: &str = "mark";

    struct PlainSealer;
    impl Sealer for PlainSealer {
        fn seal(&self, path: &Path, data: &[u8]) -> Result<(), String> {
            std::fs::write(path, data).map_err(|e| e.to_string())
        }
        fn unseal(&self, path: &Path) -> Result<Vec<u8>, String> {
            std::fs::read(path).map_err(|e| e.to_string())
        }
    }

    fn backups(work: &Path) -> DbBackups {
        DbBackups::open(&work.join("backups"), Arc::new(PlainSealer)).unwrap()
    }

    fn set_mark(db: &Path, value: &str) {
        store::Store::open(db)
            .unwrap()
            .set_setting(MARK, &value)
            .unwrap();
    }

    fn mark(db: &Path) -> String {
        store::Store::open(db)
            .unwrap()
            .setting::<String>(MARK)
            .unwrap()
            .unwrap()
    }

    #[derive(Clone, Copy, Debug)]
    enum Op {
        Backup,
        Restore,
        /// 上限を超えた世代がある状態での作成（作成の後に古い世代を消す）。
        Prune,
    }

    /// 1 つの操作を実行する（親でも子でも同じ手順）。
    fn run(op: Op, work: &Path) -> Result<(), String> {
        let backups = backups(work);
        let db = work.join("app.db");
        match op {
            Op::Backup | Op::Prune => backups.create(&db).map(|_| ()),
            Op::Restore => {
                let id = backups
                    .list()
                    .last()
                    .map(|b| b.id.clone())
                    .ok_or("世代がありません")?;
                let scratch = backups.scratch(&format!("restore-{}", std::process::id()));
                remove_db(&scratch);
                backups.extract(&id, &scratch)?;
                backups.replace(&db, &scratch, "before-restore").map(|_| ())
            }
        }
    }

    /// 子として起動されたときの入口。親として走るときは何もしない。
    #[test]
    fn child_entry() {
        let Some((scenario, work)) = child_process::scenario() else {
            return;
        };
        let op = match scenario.as_str() {
            "backup" => Op::Backup,
            "restore" => Op::Restore,
            "prune" => Op::Prune,
            other => panic!("知らない筋書き: {other}"),
        };
        run(op, &work).unwrap();
    }

    /// 最も古い世代は印 "gen-0"、今の DB は印 "current"。`generations` 個の世代を持つ。
    fn fixture(label: &str, generations: usize) -> PathBuf {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let work = std::env::temp_dir().join(format!(
            "db-multiprocess-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).unwrap();
        let db = work.join("app.db");
        let backups = backups(&work);
        for n in 0..generations {
            set_mark(&db, &format!("gen-{n}"));
            backups.create(&db).unwrap();
            // 作成時刻（ミリ秒）で世代を並べるので、同じ時刻にしない。
            std::thread::sleep(Duration::from_millis(3));
        }
        set_mark(&db, "current");
        work
    }

    /// 操作の後に揃っているべきこと。`marks` は DB の印として許す値（空なら今の DB か
    /// どれかの世代の印）。
    fn assert_consistent(work: &Path, marks: &[&str]) {
        let backups = backups(work);
        let db = work.join("app.db");
        store::verify_file(&db).expect("DB は検査を通る");
        let mark = mark(&db);
        let allowed = if marks.is_empty() {
            mark == "current" || mark.starts_with("gen-")
        } else {
            marks.contains(&mark.as_str())
        };
        assert!(allowed, "DB の印 {mark} は {marks:?} のどれか");
        assert!(
            !backups.dir.join(RESTORE_INTENT).exists(),
            "復元の途中の記録が残っていない"
        );
        let list = backups.list();
        assert!(!list.is_empty() && list.len() <= DB_BACKUP_GENERATIONS + 1);
        for info in &list {
            let out = backups.scratch(&format!("verify-{}", info.id));
            remove_db(&out);
            backups
                .extract(&info.id, &out)
                .expect("一覧の世代は全て読み戻せる");
            remove_db(&out);
        }
        for entry in std::fs::read_dir(&backups.dir).unwrap().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            assert!(
                !name.ends_with(".creating.db") && !name.ends_with(".json.tmp"),
                "作りかけが残っている: {name}"
            );
            if let Some(id) = name.strip_suffix(".sealed") {
                assert!(list.iter().any(|b| b.id == id), "目録の無い本体: {name}");
            }
        }
    }

    fn start_parent(op: Op, work: &Path) -> mpsc::Receiver<Result<(), String>> {
        let (tx, rx) = mpsc::channel();
        let work = work.to_path_buf();
        std::thread::spawn(move || {
            let _ = tx.send(run(op, &work));
        });
        rx
    }

    fn pause_point(op: Op) -> &'static str {
        match op {
            Op::Backup => "db_backup.create_sealed",
            Op::Restore => "db_backup.replace_aside_done",
            Op::Prune => "db_backup.prune_remove",
        }
    }

    fn scenario(op: Op) -> &'static str {
        match op {
            Op::Backup => "backup",
            Op::Restore => "restore",
            Op::Prune => "prune",
        }
    }

    /// 子が `first` の途中でロックを持っている間、親の `second` は進まない。
    /// 子を続けさせる（`kill == false`）か強制終了すると、親の操作が終わり、全体が揃う。
    fn race(first: Op, second: Op, kill: bool) {
        let generations = if matches!(first, Op::Prune) || matches!(second, Op::Prune) {
            DB_BACKUP_GENERATIONS + 1
        } else {
            1
        };
        let work = fixture(&format!("{first:?}-{second:?}-{kill}"), generations);
        let mut child: Child =
            child_process::spawn(TEST, scenario(first), &work, Some(pause_point(first)));
        assert!(child.wait_reached(), "{first:?}: 子が途中の点に来ない");
        let done = start_parent(second, &work);
        assert!(
            done.recv_timeout(Duration::from_millis(300)).is_err(),
            "{first:?} の途中で {second:?} が進んだ（ロックで待つはず）"
        );
        if kill {
            child.kill();
        } else {
            child.release();
            child.wait_success();
        }
        let result = done
            .recv_timeout(Duration::from_secs(60))
            .expect("親の操作が終わらない");
        // 安全な失敗として許すのは次の 2 つだけ（どちらも何も壊さず理由を返す）:
        // - 子が復元の置き換えの途中で落ちた: DB が揃うのは再起動時の揃え直しの後。
        //   動いている別プロセスは、開いている DB の下で揃え直さない。
        // - 親が選んだ世代を、先に走った子の整理が消した: 「その世代はありません」。
        let tolerated = match (&result, first, second) {
            (Ok(()), ..) => true,
            (Err(_), Op::Restore, _) if kill => true,
            (Err(e), Op::Prune, Op::Restore) => e.contains("そのバックアップはありません"),
            _ => false,
        };
        assert!(tolerated, "{first:?} の後の {second:?} が失敗: {result:?}");
        // 強制終了した復元は、起動時の揃え直しで旧 DB か復元した DB のどちらかに揃う。
        finish_interrupted_restore(&backups(&work).dir).unwrap();
        // 強制終了した作成の残り（予約・平文の複製）は、次の作成で片付く。
        backups(&work).create(&work.join("app.db")).unwrap();
        assert_consistent(&work, &[]);
        let _ = std::fs::remove_dir_all(work);
    }

    #[test]
    fn backup_vs_backup() {
        race(Op::Backup, Op::Backup, false);
        race(Op::Backup, Op::Backup, true);
    }

    #[test]
    fn backup_vs_restore() {
        race(Op::Backup, Op::Restore, false);
        race(Op::Restore, Op::Backup, false);
        race(Op::Backup, Op::Restore, true);
        race(Op::Restore, Op::Backup, true);
    }

    #[test]
    fn backup_vs_prune() {
        race(Op::Backup, Op::Prune, false);
        race(Op::Prune, Op::Backup, false);
        race(Op::Prune, Op::Backup, true);
    }

    #[test]
    fn restore_vs_restore() {
        race(Op::Restore, Op::Restore, false);
        race(Op::Restore, Op::Restore, true);
    }

    #[test]
    fn restore_vs_prune() {
        race(Op::Restore, Op::Prune, false);
        race(Op::Prune, Op::Restore, false);
        race(Op::Prune, Op::Restore, true);
    }

    #[test]
    fn prune_vs_prune() {
        race(Op::Prune, Op::Prune, false);
        race(Op::Prune, Op::Prune, true);
    }

    /// 復元が抽出の途中（ロックを持って世代を読んでいる間）に、別プロセスの整理は
    /// その世代を消さない（整理はロックを待つ）。
    #[test]
    fn prune_waits_for_a_generation_being_extracted() {
        let work = fixture("extract-vs-prune", DB_BACKUP_GENERATIONS);
        let oldest = backups(&work).list().last().unwrap().id.clone();
        let mut child =
            child_process::spawn(TEST, "restore", &work, Some("db_backup.extract_locked"));
        assert!(child.wait_reached());
        let done = start_parent(Op::Prune, &work);
        assert!(done.recv_timeout(Duration::from_millis(300)).is_err());
        assert!(
            backups(&work).sealed(&oldest).exists(),
            "抽出中の世代は残る"
        );
        child.release();
        child.wait_success();
        done.recv_timeout(Duration::from_secs(60)).unwrap().unwrap();
        assert_consistent(&work, &["gen-0"]);
        let _ = std::fs::remove_dir_all(work);
    }

    /// CODE-20: 復元・作成の各段で子プロセスを強制終了しても、再起動後の揃え直しで
    /// 旧 DB か復元した DB のどちらかに揃い、正常な世代を失わない。
    #[test]
    fn killed_at_every_restore_and_backup_phase_recovers_on_restart() {
        let restore_points = [
            "db_backup.extract_locked",
            "db_backup.move_part",
            "db_backup.replace_aside_done",
            "db_backup.replace_parent_sync",
            "db_backup.replace_done",
        ];
        let backup_points = [
            "db_backup.create_sealed",
            "db_backup.create_meta",
            "db_backup.prune_remove",
        ];
        let cases = restore_points
            .iter()
            .map(|p| ("restore", *p))
            .chain(backup_points.iter().map(|p| ("prune", *p)));
        for (scenario, point) in cases {
            let work = fixture(point, DB_BACKUP_GENERATIONS + 1);
            let before: Vec<String> = backups(&work).list().into_iter().map(|b| b.id).collect();
            let mut child = child_process::spawn(TEST, scenario, &work, Some(point));
            assert!(child.wait_reached(), "{point}: 子が来ない");
            child.kill();
            // 再起動: 起動時の揃え直しの後、DB は旧か復元済みのどちらか。
            let outcome = finish_interrupted_restore(&backups(&work).dir)
                .unwrap_or_else(|e| panic!("{point}: 揃え直しに失敗: {e}"));
            let db = work.join("app.db");
            let now = mark(&db);
            assert!(
                now == "current" || now.starts_with("gen-"),
                "{point}: DB の印 {now}（{outcome:?}）"
            );
            if matches!(outcome, InterruptedRestore::RolledBack) {
                assert_eq!(now, "current", "{point}: 戻したなら旧 DB");
            }
            // 強制終了した作成の世代は一覧に出ないか、出るなら完全。既存の世代は失わない
            // （整理の途中なら、上限を超えた分だけが消えうる）。
            let after: Vec<String> = backups(&work).list().into_iter().map(|b| b.id).collect();
            let lost = before.iter().filter(|id| !after.contains(id)).count();
            assert!(lost <= 1, "{point}: 失った世代 {lost}");
            // 次の操作が通り、作りかけが片付く。
            backups(&work).create(&db).unwrap();
            assert_consistent(&work, &[]);
            let _ = std::fs::remove_dir_all(work);
        }
    }
}
