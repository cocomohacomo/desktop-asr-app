//! 共有 .vdoc の編集ロック（基本仕様 16.17.7・16.18・16.18.7, ADR-0008）。
//!
//! projectId ごとのロックファイルを文書ディレクトリの外に永続配置し、OS の advisory exclusive lock で排他する。
//! 所有者 JSON は診断・旧バージョンとの移行判定用メタデータであり、排他の根拠にはしない。
//! ロックファイルを削除・置換しないことで、確認後の unlink による TOCTOU と inode 分裂を防ぎ、文書フォルダの移動を妨げない。
//! 同じアプリ実行内の再入は弱参照レジストリで同一ハンドルを共有する。

use std::collections::HashMap;
use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use domain::Id16;
use fs2::FileExt;
use serde::{Deserialize, Serialize};

/// ロックの所有者（この実行）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Owner {
    pub host: String,
    pub user: String,
    pub pid: u32,
    /// アプリの実行ごとの ID（PID の再利用と区別する）。
    pub instance: String,
    pub acquired_at: String,
    /// 0 は旧来の PID ベース形式、1 は OS 排他ロック形式。
    #[serde(default)]
    pub protocol: u8,
}

impl Owner {
    /// この実行の所有者。
    pub fn current() -> Self {
        Self {
            host: host_name(),
            user: user_name(),
            pid: std::process::id(),
            instance: format!("{:016x}", rand::random::<u64>()),
            acquired_at: vdoc::now_iso8601(),
            protocol: 1,
        }
    }

    fn describe(&self) -> String {
        format!("{}（{}）", self.host, self.user)
    }
}

#[derive(Debug)]
struct LockInner {
    path: PathBuf,
    _file: File,
    instance: String,
}

/// OS ロックを保持するハンドル。同じアプリ実行の同一パス取得では共有される。
#[derive(Debug, Clone)]
pub struct LockGuard(Arc<LockInner>);

impl LockGuard {
    pub fn path(&self) -> &Path {
        &self.0.path
    }
}

fn registry() -> &'static Mutex<HashMap<PathBuf, Weak<LockInner>>> {
    static REGISTRY: OnceLock<Mutex<HashMap<PathBuf, Weak<LockInner>>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 取得の結果。
#[derive(Debug)]
pub enum Acquired {
    /// 編集権を持つ（OS ロックを保持するハンドル）。
    Owned(LockGuard),
    /// 読み取り専用（理由）。
    ReadOnly(String),
    /// ロックファイルを作れない（保存先に書けない。理由は OS のエラー）。
    Unwritable(String),
}

/// 旧版が使っていた .vdoc 隣接ロック。移行期間中は存在するだけで安全側に倒す。
fn legacy_lock_path(vdoc: &Path) -> PathBuf {
    let mut name = vdoc
        .file_name()
        .map(std::ffi::OsStr::to_os_string)
        .unwrap_or_default();
    name.push(".lock");
    vdoc.with_file_name(name)
}

/// プロジェクト ID に紐づく永続ロックファイル。
/// 文書フォルダの 1 階層上に置くため、文書フォルダの移動・切断を妨げない。
fn lock_root(parent: &Path) -> PathBuf {
    let Some(ancestor) = parent.parent().filter(|path| !path.as_os_str().is_empty()) else {
        return parent.to_path_buf();
    };

    // Unix の mount point 直下に文書がある場合、ロックも同じ mount 内に置く。
    // そうしないと /mnt/share/file.vdoc のロックが /mnt 側へ出て共有されない。
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if let (Ok(current), Ok(parent_meta)) =
            (std::fs::metadata(parent), std::fs::metadata(ancestor))
            && current.dev() != parent_meta.dev()
        {
            return parent.to_path_buf();
        }
    }

    ancestor.to_path_buf()
}

/// プロジェクト ID に紐づく永続ロックファイル。
/// 文書ディレクトリの 1 階層上を基点にするが、mount point 直下なら mount 内に置く。
pub fn lock_path(vdoc: &Path, project_id: Id16) -> PathBuf {
    let parent = vdoc
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    lock_root(parent)
        .join(".vdoc-locks")
        .join(format!("{project_id}.lock"))
}

fn legacy_lock_reason(vdoc: &Path, me: &Owner) -> Option<String> {
    let path = legacy_lock_path(vdoc);
    match std::fs::symlink_metadata(&path) {
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            return None;
        }
        Err(_) => {
            return Some("旧形式の編集ロックを確認できないため、読み取り専用で開きました。".into());
        }
        Ok(metadata) if !metadata.file_type().is_file() => {
            return Some(
                "旧形式の編集ロックが通常ファイルではないため、読み取り専用で開きました。".into(),
            );
        }
        Ok(_) => {}
    }
    let Ok(bytes) = std::fs::read(path) else {
        return Some("旧形式の編集ロックを確認できないため、読み取り専用で開きました。".into());
    };
    let Ok(owner) = serde_json::from_slice::<Owner>(&bytes) else {
        return Some("旧形式の編集ロックを確認できないため、読み取り専用で開きました。".into());
    };
    if owner.host != me.host || process_alive(owner.pid) != Some(false) {
        Some(other_owner_reason(&owner, me))
    } else {
        Some("旧形式の編集ロックが残っています。旧バージョンが終了していることを確認し、ロックファイルを片付けてから開き直してください。".into())
    }
}

const MAX_OWNER_BYTES: usize = 64 * 1024;

fn read_owner(file: &mut File) -> std::io::Result<Option<Owner>> {
    file.seek(SeekFrom::Start(0))?;
    let mut bytes = Vec::with_capacity(128);
    file.take((MAX_OWNER_BYTES + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_OWNER_BYTES {
        return Err(std::io::Error::other(
            "編集ロックの所有者情報が大きすぎます",
        ));
    }
    if bytes.is_empty() {
        return Ok(None);
    }
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(std::io::Error::other)
}

fn write_owner(file: &mut File, owner: &Owner) -> std::io::Result<()> {
    let body = serde_json::to_vec_pretty(owner).map_err(std::io::Error::other)?;
    file.set_len(0)?;
    file.seek(SeekFrom::Start(0))?;
    file.write_all(&body)?;
    file.sync_all()
}

fn other_owner_reason(owner: &Owner, me: &Owner) -> String {
    if owner.host == me.host {
        format!(
            "この PC の別のアプリ（{}）が編集中のため、読み取り専用で開きました。",
            owner.user
        )
    } else {
        format!(
            "{} が編集中のため、読み取り専用で開きました。",
            owner.describe()
        )
    }
}

/// 編集権を取る。ロックファイルは削除せず、OS ロックを保持した File を返す。
pub fn acquire(vdoc: &Path, project_id: Id16, me: &Owner) -> Acquired {
    let document_dir = vdoc
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    match std::fs::metadata(document_dir) {
        Ok(metadata) if metadata.is_dir() => {}
        Ok(_) => {
            return Acquired::Unwritable("保存先の親がフォルダーではありません。".into());
        }
        Err(error) => return Acquired::Unwritable(error.to_string()),
    }
    if let Some(reason) = legacy_lock_reason(vdoc, me) {
        return Acquired::ReadOnly(reason);
    }
    let path = lock_path(vdoc, project_id);
    if let Some(parent) = path.parent()
        && let Err(error) = std::fs::create_dir_all(parent)
    {
        return Acquired::Unwritable(error.to_string());
    }

    // 同一プロセス内で同じ文書を再度開いた場合、既存の OS ロックを共有する。
    if let Ok(mut entries) = registry().lock() {
        entries.retain(|_, weak| weak.strong_count() > 0);
        if let Some(inner) = entries.get(&path).and_then(Weak::upgrade)
            && inner.instance == me.instance
        {
            return Acquired::Owned(LockGuard(inner));
        }
    }

    let mut file = match OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(&path)
    {
        Ok(file) => file,
        Err(error) => return Acquired::Unwritable(error.to_string()),
    };

    if let Err(error) = file.try_lock_exclusive() {
        if error.kind() == std::io::ErrorKind::WouldBlock {
            let owner = read_owner(&mut file).ok().flatten();
            return Acquired::ReadOnly(owner.map_or_else(
                || "別のアプリが編集ロックを保持しています。".into(),
                |owner| other_owner_reason(&owner, me),
            ));
        }
        return Acquired::ReadOnly(format!(
            "編集ロックを確認できないため、読み取り専用で開きました（{error}）。"
        ));
    }

    // 旧バージョンは OS ロックを使わないため、旧メタデータの PID が生存中なら
    // 移行期間中は安全側に倒して編集を許可しない。新バージョン同士の排他は OS ロックが担う。
    match read_owner(&mut file) {
        Ok(Some(owner)) if owner.instance != me.instance => {
            let legacy_owner_active = owner.protocol == 0
                && (owner.host != me.host || process_alive(owner.pid) != Some(false));
            if legacy_owner_active {
                let _ = FileExt::unlock(&file);
                return Acquired::ReadOnly(other_owner_reason(&owner, me));
            }
        }
        Ok(None | Some(_)) => {}
        Err(_) => {
            let _ = FileExt::unlock(&file);
            return Acquired::ReadOnly(
                "編集ロックの所有者情報を確認できないため、読み取り専用で開きました。".into(),
            );
        }
    }

    if let Err(error) = write_owner(&mut file, me) {
        let _ = FileExt::unlock(&file);
        return Acquired::Unwritable(error.to_string());
    }

    let inner = Arc::new(LockInner {
        path: path.clone(),
        _file: file,
        instance: me.instance.clone(),
    });
    if let Ok(mut entries) = registry().lock() {
        entries.insert(path, Arc::downgrade(&inner));
    }
    Acquired::Owned(LockGuard(inner))
}

/// 他の実行が編集中か。OS ロックを一時取得して確認し、ファイルを変更せず解放する。
/// 取得できない場合は他者が編集中。取得できた場合のみ旧ロックの PID を移行判定に使う。
pub(crate) fn held_by_other(vdoc: &Path, me: &Owner) -> Option<String> {
    if let Some(reason) = legacy_lock_reason(vdoc, me) {
        return Some(reason);
    }
    let project_id = vdoc::project_id(vdoc).ok()?;
    let path = lock_path(vdoc, project_id);
    let mut file = OpenOptions::new().read(true).write(true).open(path).ok()?;
    match file.try_lock_exclusive() {
        Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
            let owner = read_owner(&mut file).ok().flatten();
            match owner {
                Some(owner) if owner.instance == me.instance => None,
                Some(owner) => Some(format!("{} が編集中です", owner.describe())),
                None => Some("所有者を確認できない編集ロックがあります".into()),
            }
        }
        Err(_) => Some("編集ロックの状態を確認できません".into()),
        Ok(()) => {
            let result = match read_owner(&mut file) {
                Ok(Some(owner)) if owner.instance != me.instance => {
                    if owner.protocol == 0
                        && (owner.host != me.host || process_alive(owner.pid) != Some(false))
                    {
                        Some(format!("{} が編集中です", owner.describe()))
                    } else {
                        None
                    }
                }
                Ok(_) => None,
                Err(_) => Some("所有者の分からない編集ロックがあります".into()),
            };
            let _ = FileExt::unlock(&file);
            result
        }
    }
}

/// 手放す。ファイルは削除せず、最後のハンドルが破棄されたとき OS がロックを解放する。
pub fn release(lock: LockGuard, me: &Owner) {
    if lock.0.instance == me.instance {
        drop(lock);
    }
}

pub(crate) fn host_name() -> String {
    std::env::var("COMPUTERNAME")
        .ok()
        .or_else(|| {
            std::fs::read_to_string("/proc/sys/kernel/hostname")
                .ok()
                .map(|s| s.trim().to_owned())
        })
        .or_else(|| std::env::var("HOSTNAME").ok())
        .or_else(|| {
            std::process::Command::new("hostname")
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

/// OS のログインユーザー名（取れなければ unknown, 16.18）。
fn user_name() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

/// 同じ PC のプロセスが生きているか。旧バージョンのロック移行時だけ使う。
pub(crate) fn process_alive(pid: u32) -> Option<bool> {
    if pid == std::process::id() {
        return Some(true);
    }
    if cfg!(target_os = "linux") {
        return Some(Path::new(&format!("/proc/{pid}")).exists());
    }
    if cfg!(windows) {
        let output = std::process::Command::new("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        return Some(String::from_utf8_lossy(&output.stdout).contains(&format!("\"{pid}\"")));
    }
    let status = std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .ok()?;
    Some(status.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_project_id(n: u8) -> Id16 {
        Id16::parse(&format!("{:015x}{n:x}", std::process::id())).unwrap()
    }

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vdoc-lock-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn first_opener_owns_and_other_process_instance_is_read_only() {
        let dir = dir("owner");
        let vdoc = dir.join("会議.vdoc");
        let me = Owner::current();
        let Acquired::Owned(lock) = acquire(&vdoc, test_project_id(1), &me) else {
            panic!("取れる");
        };
        assert_eq!(lock.path(), lock_path(&vdoc, test_project_id(1)));
        assert!(matches!(
            acquire(&vdoc, test_project_id(1), &me),
            Acquired::Owned(_)
        ));

        let other = Owner {
            host: "other-pc".into(),
            instance: "x".into(),
            ..Owner::current()
        };
        assert!(matches!(
            acquire(&vdoc, test_project_id(1), &other),
            Acquired::ReadOnly(_)
        ));
        release(lock, &me);
        // ロックファイルを残すことで、全プロセスが同じ file identity をロックする。
        assert!(lock_path(&vdoc, test_project_id(1)).exists());
        let next_result = acquire(&vdoc, test_project_id(1), &other);
        let Acquired::Owned(next) = next_result else {
            panic!("解放後に再取得できる: {next_result:?}");
        };
        release(next, &other);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn simultaneous_acquire_has_exactly_one_winner() {
        let dir = dir("race");
        let vdoc = dir.join("race.vdoc");
        let barrier = Arc::new(std::sync::Barrier::new(3));
        let mut joins = Vec::new();
        for n in 0..2 {
            let path = vdoc.clone();
            let barrier = barrier.clone();
            joins.push(std::thread::spawn(move || {
                let owner = Owner {
                    instance: format!("instance-{n}"),
                    ..Owner::current()
                };
                barrier.wait();
                let result = acquire(&path, test_project_id(2), &owner);
                (owner, result)
            }));
        }
        barrier.wait();
        let results: Vec<_> = joins.into_iter().map(|j| j.join().unwrap()).collect();
        assert_eq!(
            results
                .iter()
                .filter(|(_, result)| matches!(result, Acquired::Owned(_)))
                .count(),
            1
        );
        for (owner, result) in results {
            if let Acquired::Owned(lock) = result {
                release(lock, &owner);
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_os_lock_metadata_is_recovered_but_corrupt_metadata_fails_closed() {
        let dir = dir("stale");
        let vdoc = dir.join("会議.vdoc");
        let me = Owner::current();
        let mut child = std::process::Command::new(if cfg!(windows) { "cmd" } else { "true" })
            .args(if cfg!(windows) {
                &["/C", "exit"][..]
            } else {
                &[][..]
            })
            .spawn()
            .unwrap();
        let dead = child.id();
        child.wait().unwrap();
        let stale = Owner {
            pid: dead,
            instance: "dead".into(),
            protocol: 0,
            ..me.clone()
        };
        let stale_path = lock_path(&vdoc, test_project_id(3));
        std::fs::create_dir_all(stale_path.parent().unwrap()).unwrap();
        std::fs::write(&stale_path, serde_json::to_vec(&stale).unwrap()).unwrap();
        let Acquired::Owned(lock) = acquire(&vdoc, test_project_id(3), &me) else {
            panic!("終了済みの OS ロック情報は回収できる");
        };
        release(lock, &me);

        std::fs::write(lock_path(&vdoc, test_project_id(3)), b"broken").unwrap();
        assert!(matches!(
            acquire(&vdoc, test_project_id(3), &me),
            Acquired::ReadOnly(_)
        ));
        assert_eq!(
            std::fs::read(lock_path(&vdoc, test_project_id(3))).unwrap(),
            b"broken"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
