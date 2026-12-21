//! 共有 .vdoc の編集ロック（基本仕様 16.17.7・16.18・16.18.7, ADR-0008）。
//!
//! - .vdoc の隣に `<名前>.vdoc.lock`（所有者の PC・OS ユーザー・PID・プロセス開始識別子・
//!   アプリの実行ごとの ID・取得日時）を新規作成で置く。作れたら編集権を持つ。
//! - 既にあれば所有者を確かめる。自分の実行のものなら編集できる。同じ PC で所有者のプロセスが
//!   無いと確かめられたら（異常終了の残り）取り直す。ほかの PC・確かめられない・読めないときは
//!   読み取り専用にする（経過時間だけでは解除しない）。
//! - 手放すときは、中身が自分の実行のものであることを確かめてから消す。

use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use fs4::FileExt;
use serde::{Deserialize, Serialize};

/// ロックの所有者（この実行）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Owner {
    pub host: String,
    pub user: String,
    pub pid: u32,
    /// OS が示すプロセス開始識別子（PID 再利用を区別する）。旧ロックには存在しない。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process_start: Option<String>,
    /// アプリの実行ごとの ID。
    pub instance: String,
    pub acquired_at: String,
}

impl Owner {
    /// この実行の所有者。
    pub fn current() -> Self {
        Self {
            host: host_name(),
            user: user_name(),
            pid: std::process::id(),
            process_start: process_start_identity(std::process::id()),
            instance: format!("{:016x}", rand::random::<u64>()),
            acquired_at: vdoc::now_iso8601(),
        }
    }

    fn describe(&self) -> String {
        format!("{}（{}）", self.host, self.user)
    }
}

/// 取得の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Acquired {
    /// 編集権を持つ（ロックファイルの場所）。
    Owned(PathBuf),
    /// 読み取り専用（理由）。
    ReadOnly(String),
    /// ロックファイルを作れない（保存先に書けない。理由は OS のエラー）。
    Unwritable(String),
}

/// .vdoc のロックファイルの場所。
pub fn lock_path(vdoc: &Path) -> PathBuf {
    let mut name = vdoc
        .file_name()
        .map(std::ffi::OsStr::to_os_string)
        .unwrap_or_default();
    name.push(".lock");
    vdoc.with_file_name(name)
}

/// 編集権を取る。
pub fn acquire(vdoc: &Path, me: &Owner) -> Acquired {
    let path = lock_path(vdoc);
    for _ in 0..2 {
        match create(&path, me) {
            Ok(()) => return Acquired::Owned(path),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Acquired::Unwritable(e.to_string()),
        }
        let Some(bytes) = std::fs::read(&path).ok() else {
            return Acquired::ReadOnly(
                "編集ロックの所有者を確かめられないため、読み取り専用で開きました。".into(),
            );
        };
        let Ok(owner) = serde_json::from_slice::<Owner>(&bytes) else {
            return Acquired::ReadOnly(
                "編集ロックの所有者を確かめられないため、読み取り専用で開きました。".into(),
            );
        };
        if owner.instance == me.instance
            && owner.pid == me.pid
            && owner.host == me.host
            && owner.process_start == me.process_start
        {
            return Acquired::Owned(path);
        }
        if owner.host != me.host {
            return Acquired::ReadOnly(format!(
                "{} が編集中のため、読み取り専用で開きました。",
                owner.describe()
            ));
        }
        match owner_process_alive(&owner) {
            Some(false) => {
                // Stale lock takeover must be serialized. Re-read under an exclusive
                // claim before unlinking, otherwise a contender can delete a newly
                // created live lock after observing the old stale contents.
                if !take_over_stale_lock(&path, &bytes, me) {
                    break;
                }
            }
            Some(true) => {
                return Acquired::ReadOnly(format!(
                    "この PC の別のアプリ（{}）が編集中のため、読み取り専用で開きました。",
                    owner.user
                ));
            }
            None => break,
        }
    }
    Acquired::ReadOnly("編集ロックの状態を確かめられないため、読み取り専用で開きました。".into())
}

/// 他の実行が編集中か（ロックファイルを読むだけで、取りも消しもしない）。編集中なら誰かを返す。
/// 同じ PC で所有者のプロセスが無いロック（異常終了の残り）は編集中としない（開けば取り直す）。
pub(crate) fn held_by_other(vdoc: &Path, me: &Owner) -> Option<String> {
    let bytes = std::fs::read(lock_path(vdoc)).ok()?;
    let Ok(owner) = serde_json::from_slice::<Owner>(&bytes) else {
        return Some("所有者の分からない編集ロックがあります".into());
    };
    if owner.instance == me.instance
        && owner.pid == me.pid
        && owner.host == me.host
        && owner.process_start == me.process_start
    {
        return None;
    }
    if owner.host == me.host && owner_process_alive(&owner) == Some(false) {
        return None;
    }
    Some(format!("{} が編集中です", owner.describe()))
}

/// Serialize stale-lock deletion. Claims carry process identity so a crashed
/// claimant can be reclaimed without treating an unknown owner as dead.
fn take_over_stale_lock(path: &Path, observed: &[u8], me: &Owner) -> bool {
    let claim_path = appended_path(path, ".takeover");
    if acquire_claim(&claim_path, me).is_err() {
        return false;
    }
    let result = (|| -> std::io::Result<bool> {
        let current = std::fs::read(path)?;
        if current != observed {
            return Ok(false);
        }
        let owner = serde_json::from_slice::<Owner>(&current).ok();
        if owner.is_none_or(|owner| owner_process_alive(&owner) != Some(false)) {
            return Ok(false);
        }
        std::fs::remove_file(path)?;
        Ok(true)
    })();
    release_claim(&claim_path, me);
    result.unwrap_or(false)
}

/// Serialize every mutation of a takeover claim with an OS-managed lock.
///
/// The guard file is stable and is never removed. The kernel releases its lock
/// when the process exits, including after a crash. Claim contents remain as a
/// compatibility marker for older app versions and to identify stale owners.
fn claim_guard(path: &Path) -> std::io::Result<std::fs::File> {
    let guard_path = appended_path(path, ".guard");
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(guard_path)?;
    FileExt::lock(&file)?;
    Ok(file)
}

/// Acquire a short-lived cross-process claim. Claim writes are staged and linked
/// only after the complete owner record is synced, so a crash cannot leave a
/// partially-written claim at the public path. The OS guard serializes stale
/// claim removal and creation, making recovery idempotent across restarts.
pub(crate) fn acquire_claim(path: &Path, me: &Owner) -> std::io::Result<()> {
    let _guard = claim_guard(path)?;
    let pending = appended_path(path, ".pending");
    // A pending file can only be left by a process that crashed while holding
    // the OS guard. No cooperating writer can still be using it now.
    match std::fs::remove_file(&pending) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }

    let body = serde_json::to_vec(me).map_err(std::io::Error::other)?;
    for _ in 0..2 {
        match create_claim_atomically(path, &pending, &body) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                let observed = std::fs::read(path)?;
                if !reclaim_stale_claim(path, &observed, me) {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::AlreadyExists,
                        "claim is owned by a live or unverifiable process",
                    ));
                }
            }
            Err(error) => return Err(error),
        }
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::AlreadyExists,
        "claim could not be acquired",
    ))
}

/// Publish a complete claim without exposing an empty or partially-written file.
fn create_claim_atomically(path: &Path, pending: &Path, body: &[u8]) -> std::io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(pending)?;
    let staged = file
        .write_all(body)
        .and_then(|()| file.sync_all())
        .and_then(|()| crate::fault::point("lock.claim_staged").map_err(std::io::Error::other));
    if let Err(error) = staged {
        drop(file);
        let _ = std::fs::remove_file(pending);
        return Err(error);
    }
    drop(file);
    if let Err(error) =
        crate::fault::point("lock.claim_before_publish").map_err(std::io::Error::other)
    {
        let _ = std::fs::remove_file(pending);
        return Err(error);
    }

    // hard_link is atomic and does not replace an existing claim. If the
    // filesystem does not support it, fail closed rather than weaken locking.
    if let Err(error) = std::fs::hard_link(pending, path) {
        let _ = std::fs::remove_file(pending);
        return Err(error);
    }
    // If this phase panics (crash simulation), keep the published owner claim.
    // A later process can reclaim it only after verifying that this owner is dead.
    if let Err(error) = crate::fault::point("lock.claim_published").map_err(std::io::Error::other) {
        let _ = std::fs::remove_file(pending);
        return Err(error);
    }
    std::fs::remove_file(pending)?;
    Ok(())
}

/// Called only while the stable OS guard is held. No cooperating contender can
/// replace the claim between the identity check and unlink.
fn reclaim_stale_claim(path: &Path, observed: &[u8], me: &Owner) -> bool {
    let Some(owner) = serde_json::from_slice::<Owner>(observed).ok() else {
        return false;
    };
    if owner.host != me.host
        || owner.instance.len() != 16
        || !owner.instance.bytes().all(|byte| byte.is_ascii_hexdigit())
        || owner_process_alive(&owner) != Some(false)
        || std::fs::read(path).ok().as_deref() != Some(observed)
    {
        return false;
    }
    crate::fault::point("lock.claim_reclaim")
        .and_then(|()| std::fs::remove_file(path).map_err(|e| e.to_string()))
        .is_ok()
}

pub(crate) fn release_claim(path: &Path, me: &Owner) {
    let Ok(_guard) = claim_guard(path) else {
        // Leaving an owned claim behind is safe: the next process can identify
        // it as stale after this process exits.
        return;
    };
    if crate::fault::point("lock.claim_release").is_ok() {
        remove_claim_if_owned(path, me);
    }
}

fn remove_claim_if_owned(path: &Path, me: &Owner) {
    let mine = std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Owner>(&bytes).ok())
        .is_some_and(|owner| owner == *me);
    if mine {
        let _ = std::fs::remove_file(path);
    }
}

fn appended_path(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_os_string();
    name.push(suffix);
    PathBuf::from(name)
}

fn create(path: &Path, me: &Owner) -> std::io::Result<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    let body = serde_json::to_vec_pretty(me).map_err(std::io::Error::other)?;
    let written = file.write_all(&body).and_then(|()| file.sync_all());
    if written.is_err() {
        let _ = std::fs::remove_file(path);
    }
    written
}

/// 手放す（自分の実行のものだけ消す）。
pub fn release(lock: &Path, me: &Owner) {
    let mine = std::fs::read(lock)
        .ok()
        .and_then(|b| serde_json::from_slice::<Owner>(&b).ok())
        .is_some_and(|o| {
            o.instance == me.instance
                && o.pid == me.pid
                && o.host == me.host
                && o.process_start == me.process_start
        });
    if mine {
        let _ = std::fs::remove_file(lock);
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
            background_command("hostname")
                .output()
                .ok()
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_owned())
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

/// OS のログインユーザー名（取れなければ unknown, 16.18）。
pub(crate) fn user_name() -> String {
    std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".into())
}

/// ロック所有者のプロセスが同じ実行のまま生きているか。
/// 古いロック（processStart なし）は PID が存在する限り安全側で「生存」と扱う。
pub(crate) fn owner_process_alive(owner: &Owner) -> Option<bool> {
    match process_alive(owner.pid) {
        Some(false) => Some(false),
        Some(true) => match &owner.process_start {
            Some(expected) => process_start_identity(owner.pid).map(|actual| actual == *expected),
            None => Some(true),
        },
        None => None,
    }
}

fn process_start_identity(pid: u32) -> Option<String> {
    if pid == std::process::id() {
        static CURRENT: OnceLock<Option<String>> = OnceLock::new();
        return CURRENT
            .get_or_init(|| query_process_start_identity(pid))
            .clone();
    }
    query_process_start_identity(pid)
}

#[cfg(target_os = "linux")]
fn query_process_start_identity(pid: u32) -> Option<String> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // comm（field 2）は空白や括弧を含められるため、最後の ')' から field 3 を読む。
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(19)
        .map(str::to_owned) // field 22: starttime ticks
}

#[cfg(windows)]
fn query_process_start_identity(pid: u32) -> Option<String> {
    let script =
        format!("(Get-Process -Id {pid} -ErrorAction Stop).StartTime.ToUniversalTime().Ticks");
    let output = background_command("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command"])
        .arg(script)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!value.is_empty()).then_some(value)
}

#[cfg(target_os = "macos")]
fn query_process_start_identity(pid: u32) -> Option<String> {
    let output = background_command("ps")
        .args(["-o", "lstart=", "-p", &pid.to_string()])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!value.is_empty()).then_some(value)
}

#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
fn query_process_start_identity(_pid: u32) -> Option<String> {
    None
}

/// 補助コマンドを起動する。Windows の GUI アプリから呼んでもコンソール窓を出さない。
fn background_command(program: &str) -> std::process::Command {
    #[allow(unused_mut)]
    let mut command = std::process::Command::new(program);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// 同じ PC のプロセスが生きているか。確かめられなければ `None`。
pub(crate) fn process_alive(pid: u32) -> Option<bool> {
    if pid == std::process::id() {
        return Some(true);
    }
    if cfg!(target_os = "linux") {
        return match std::fs::metadata(format!("/proc/{pid}")) {
            Ok(_) => Some(true),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(false),
            Err(_) => None,
        };
    }
    if cfg!(windows) {
        let output = background_command("tasklist")
            .args(["/FI", &format!("PID eq {pid}"), "/NH", "/FO", "CSV"])
            .output()
            .ok()?;
        if !output.status.success() {
            return None;
        }
        return Some(String::from_utf8_lossy(&output.stdout).contains(&format!("\"{pid}\"")));
    }
    // macOS など: ps で存在を確認する。kill -0 は EPERM と ESRCH を
    // 同じ非ゼロ終了として扱うため、権限不足を「死亡」と誤認しない。
    let output = background_command("ps")
        .args(["-p", &pid.to_string(), "-o", "pid="])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value = String::from_utf8_lossy(&output.stdout);
    Some(
        value
            .split_whitespace()
            .any(|found| found == pid.to_string()),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vdoc-lock-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn first_opener_owns_and_others_are_read_only() {
        let dir = dir("owner");
        let vdoc = dir.join("会議.vdoc");
        let me = Owner::current();
        let Acquired::Owned(lock) = acquire(&vdoc, &me) else {
            panic!("取れる");
        };
        assert_eq!(lock, dir.join("会議.vdoc.lock"));
        assert_eq!(
            acquire(&vdoc, &me),
            Acquired::Owned(lock.clone()),
            "自分の実行は再取得できる"
        );

        // 別の PC。
        let other = Owner {
            host: "other-pc".into(),
            instance: "x".into(),
            ..Owner::current()
        };
        assert!(matches!(acquire(&vdoc, &other), Acquired::ReadOnly(r) if r.contains(&me.host)));
        // ほかの実行は消さない。
        release(&lock, &other);
        assert!(lock.exists());
        release(&lock, &me);
        assert!(!lock.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn reused_pid_with_different_process_start_is_not_treated_as_owner() {
        let current = Owner::current();
        let stale = Owner {
            process_start: Some("different-process-start".into()),
            ..current
        };
        assert_eq!(owner_process_alive(&stale), Some(false));
    }

    #[test]
    fn legacy_lock_with_live_pid_is_kept_as_active() {
        let current = Owner {
            process_start: None,
            ..Owner::current()
        };
        assert_eq!(owner_process_alive(&current), Some(true));
    }

    #[test]
    fn stale_lock_of_a_dead_process_on_this_pc_is_taken_over() {
        let dir = dir("stale");
        let vdoc = dir.join("会議.vdoc");
        let me = Owner::current();
        // 終わったプロセスの PID（子プロセスを起こして終わらせる）。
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
            process_start: None,
            instance: "dead".into(),
            ..me.clone()
        };
        std::fs::write(lock_path(&vdoc), serde_json::to_vec(&stale).unwrap()).unwrap();
        assert!(matches!(acquire(&vdoc, &me), Acquired::Owned(_)));

        // 読めないロックは解除しない。
        std::fs::write(lock_path(&vdoc), b"broken").unwrap();
        assert!(matches!(acquire(&vdoc, &me), Acquired::ReadOnly(_)));
        assert_eq!(std::fs::read(lock_path(&vdoc)).unwrap(), b"broken");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn crashed_takeover_claim_is_reclaimed_even_if_a_legacy_tombstone_exists() {
        let dir = dir("crashed-claim");
        let vdoc = dir.join("meeting.vdoc");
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
        let stale_lock = Owner {
            pid: dead,
            process_start: None,
            instance: "dead-lock".into(),
            ..me.clone()
        };
        std::fs::write(lock_path(&vdoc), serde_json::to_vec(&stale_lock).unwrap()).unwrap();
        let claim_path = appended_path(&lock_path(&vdoc), ".takeover");
        let stale_claim = Owner {
            pid: dead,
            process_start: None,
            instance: "deadc1a1dead0001".into(),
            ..me.clone()
        };
        std::fs::write(&claim_path, serde_json::to_vec(&stale_claim).unwrap()).unwrap();
        // A process may also have died while writing the staged claim.
        std::fs::write(appended_path(&claim_path, ".pending"), b"partial claim").unwrap();
        // Simulate R16's crash window: the old tombstone exists while the
        // original stale claim remains. R17 must not depend on creating it again.
        let legacy_tombstone = appended_path(&claim_path, ".recovered-deadc1a1dead0001");
        std::fs::write(&legacy_tombstone, b"legacy recovery marker").unwrap();

        assert!(matches!(acquire(&vdoc, &me), Acquired::Owned(_)));
        assert!(!claim_path.exists());
        assert!(!appended_path(&claim_path, ".pending").exists());
        assert!(legacy_tombstone.exists());
        assert!(appended_path(&claim_path, ".guard").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn claim_fault_before_publish_leaves_no_public_claim() {
        let dir = dir("claim-before-publish");
        let path = dir.join("recording.claim");
        let owner = Owner::current();
        crate::fault::arm("lock.claim_before_publish", 1);
        assert!(acquire_claim(&path, &owner).is_err());
        crate::fault::disarm();
        assert!(
            !path.exists(),
            "claim must not become visible before publication"
        );
        assert!(!appended_path(&path, ".pending").exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn claim_fault_after_publish_keeps_owned_claim_until_release() {
        let dir = dir("claim-after-publish");
        let path = dir.join("recording.claim");
        let owner = Owner::current();
        crate::fault::arm("lock.claim_published", 1);
        assert!(acquire_claim(&path, &owner).is_err());
        crate::fault::disarm();
        let published: Owner = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(
            published, owner,
            "published claim must contain the complete owner record"
        );
        release_claim(&path, &owner);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn failed_claim_release_leaves_owner_marker_for_safe_recovery() {
        let dir = dir("claim-release-failure");
        let path = dir.join("recording.claim");
        let owner = Owner::current();
        acquire_claim(&path, &owner).unwrap();
        crate::fault::arm("lock.claim_release", 1);
        release_claim(&path, &owner);
        crate::fault::disarm();
        assert_eq!(
            serde_json::from_slice::<Owner>(&std::fs::read(&path).unwrap()).unwrap(),
            owner
        );
        release_claim(&path, &owner);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn stale_claim_reclaim_failure_keeps_the_original_owner_record() {
        let dir = dir("claim-reclaim-failure");
        let path = dir.join("recording.claim");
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
        let me = Owner::current();
        let stale = Owner {
            pid: dead_pid,
            process_start: Some("dead-process-start".into()),
            instance: "deadc1a1dead0001".into(),
            ..me.clone()
        };
        let bytes = serde_json::to_vec(&stale).unwrap();
        std::fs::write(&path, &bytes).unwrap();
        crate::fault::arm("lock.claim_reclaim", 1);
        assert!(acquire_claim(&path, &me).is_err());
        crate::fault::disarm();
        assert_eq!(
            std::fs::read(&path).unwrap(),
            bytes,
            "failed reclaim must not remove the old claim"
        );
        acquire_claim(&path, &me).unwrap();
        release_claim(&path, &me);
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn claim_guard_is_released_after_abrupt_process_exit() {
        const CHILD_ENV: &str = "APP_CORE_CLAIM_GUARD_CHILD";
        if let Some(value) = std::env::var_os(CHILD_ENV) {
            let path = PathBuf::from(value);
            let _guard = claim_guard(&path).unwrap();
            let owner = Owner::current();
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
                .unwrap();
            file.write_all(&serde_json::to_vec(&owner).unwrap())
                .unwrap();
            file.sync_all().unwrap();
            // Bypass Rust destructors to model an abrupt process termination.
            std::process::exit(0);
        }

        let dir = dir("claim-guard-crash");
        let claim_path = dir.join("meeting.takeover");
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "lock::tests::claim_guard_is_released_after_abrupt_process_exit",
                "--nocapture",
            ])
            .env(CHILD_ENV, &claim_path)
            .spawn()
            .unwrap();
        assert!(child.wait().unwrap().success());

        let me = Owner::current();
        acquire_claim(&claim_path, &me).unwrap();
        let recovered = std::fs::read(&claim_path).unwrap();
        assert_eq!(serde_json::from_slice::<Owner>(&recovered).unwrap(), me);
        release_claim(&claim_path, &me);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// P0-2-04: OS-killed claim publishers leave recoverable state at every publication boundary.
    #[test]
    fn killed_claim_publication_is_recovered_after_restart() {
        const TEST: &str = "lock::tests::killed_claim_publication_is_recovered_after_restart";
        if let Some((scenario, work)) = crate::child_process::scenario() {
            let path = work.join("recording.claim");
            match scenario.as_str() {
                "claim" => {
                    let owner = Owner::current();
                    acquire_claim(&path, &owner).unwrap();
                    panic!("claim child must pause at the selected publication point");
                }
                "recover" => {
                    let owner = Owner::current();
                    acquire_claim(&path, &owner).unwrap();
                    let published: Owner =
                        serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
                    assert_eq!(published, owner, "restart owns the recovered claim");
                    release_claim(&path, &owner);
                    assert!(!path.exists(), "restart releases its own claim");
                    assert!(
                        !appended_path(&path, ".pending").exists(),
                        "staged residue is removed under the OS guard"
                    );
                    assert!(
                        appended_path(&path, ".guard").exists(),
                        "the stable guard inode is retained"
                    );
                }
                other => panic!("unknown claim-kill scenario: {other}"),
            }
            return;
        }

        for point in [
            "lock.claim_staged",
            "lock.claim_before_publish",
            "lock.claim_published",
        ] {
            let dir = dir(&format!("claim-kill-{point}"));
            let path = dir.join("recording.claim");
            let mut child = crate::child_process::spawn(TEST, "claim", &dir, Some(point));
            assert!(
                child.wait_reached(),
                "{point}: child did not reach fault point"
            );
            assert!(
                appended_path(&path, ".guard").is_file(),
                "{point}: child must hold the stable OS guard"
            );
            child.kill();

            if point == "lock.claim_published" {
                assert!(path.is_file(), "{point}: complete claim is already public");
            } else {
                assert!(!path.exists(), "{point}: partial claim must not be public");
            }
            assert!(
                appended_path(&path, ".pending").is_file(),
                "{point}: killed process leaves staged residue for guarded recovery"
            );

            crate::child_process::spawn(TEST, "recover", &dir, None).wait_success();
            assert!(!path.exists(), "{point}: recovery child releases the claim");
            assert!(
                !appended_path(&path, ".pending").exists(),
                "{point}: recovery child removes pending residue"
            );
            assert!(
                appended_path(&path, ".guard").is_file(),
                "{point}: stable guard remains after restart"
            );
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn concurrent_takeover_contenders_leave_exactly_one_live_owner() {
        let dir = dir("parallel-takeover");
        let vdoc = dir.join("meeting.vdoc");
        let template = Owner::current();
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
            process_start: None,
            instance: "dead".into(),
            ..template
        };
        std::fs::write(lock_path(&vdoc), serde_json::to_vec(&stale).unwrap()).unwrap();

        let workers: Vec<_> = (0..8)
            .map(|_| {
                let path = vdoc.clone();
                let owner = Owner::current();
                std::thread::spawn(move || acquire(&path, &owner))
            })
            .collect();
        let results: Vec<_> = workers
            .into_iter()
            .map(|worker| worker.join().unwrap())
            .collect();
        assert_eq!(
            results
                .iter()
                .filter(|result| matches!(result, Acquired::Owned(_)))
                .count(),
            1,
            "only one concurrent contender may own the lock"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn separate_processes_compete_for_stale_lock_and_restart_recovers_winner() {
        const CHILD_ENV: &str = "APP_CORE_LOCK_COMPETITOR";
        if let Some(value) = std::env::var_os(CHILD_ENV) {
            let encoded = value.to_string_lossy().into_owned();
            let mut parts = encoded.split('|').map(str::to_owned);
            let lock_target = PathBuf::from(parts.next().unwrap());
            let result_path = PathBuf::from(parts.next().unwrap());
            let stop_path = PathBuf::from(parts.next().unwrap());
            let owner = Owner::current();
            let result = match acquire(&lock_target, &owner) {
                Acquired::Owned(_) => "owned",
                Acquired::ReadOnly(_) => "readonly",
                Acquired::Unwritable(_) => "unwritable",
            };
            std::fs::write(result_path, result).unwrap();
            if result == "owned" {
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
                while !stop_path.exists() && std::time::Instant::now() < deadline {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
            }
            return;
        }

        let dir = dir("multi-process");
        let vdoc = dir.join("meeting.vdoc");
        let mut dead_process =
            std::process::Command::new(if cfg!(windows) { "cmd" } else { "true" })
                .args(if cfg!(windows) {
                    &["/C", "exit"][..]
                } else {
                    &[][..]
                })
                .spawn()
                .unwrap();
        let dead = dead_process.id();
        dead_process.wait().unwrap();
        let stale = Owner {
            pid: dead,
            process_start: None,
            instance: "dead000000000001".into(),
            ..Owner::current()
        };
        std::fs::write(lock_path(&vdoc), serde_json::to_vec(&stale).unwrap()).unwrap();

        let stop = dir.join("stop");
        let children: Vec<_> = (0..6)
            .map(|index| {
                let result = dir.join(format!("result-{index}"));
                let value = format!("{}|{}|{}", vdoc.display(), result.display(), stop.display());
                let child = std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", "lock::tests::separate_processes_compete_for_stale_lock_and_restart_recovers_winner", "--nocapture"])
                    .env(CHILD_ENV, value)
                    .spawn()
                    .unwrap();
                (child, result)
            })
            .collect();

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while children.iter().any(|(_, result)| !result.exists())
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            children.iter().all(|(_, result)| result.exists()),
            "all subprocesses must report"
        );
        let outcomes: Vec<_> = children
            .iter()
            .map(|(_, result)| std::fs::read_to_string(result).unwrap())
            .collect();
        assert_eq!(
            outcomes
                .iter()
                .filter(|value| value.as_str() == "owned")
                .count(),
            1
        );
        assert!(
            outcomes
                .iter()
                .all(|value| value == "owned" || value == "readonly")
        );

        std::fs::write(&stop, b"stop").unwrap();
        for (mut child, _) in children {
            child.wait().unwrap();
        }
        let restarted = Owner::current();
        assert!(matches!(acquire(&vdoc, &restarted), Acquired::Owned(_)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stale_lock_is_not_removed_while_another_takeover_claim_exists() {
        let dir = dir("takeover-claim");
        let vdoc = dir.join("meeting.vdoc");
        let me = Owner::current();
        let stale = Owner {
            pid: u32::MAX,
            process_start: None,
            instance: "dead".into(),
            ..me.clone()
        };
        let lock = lock_path(&vdoc);
        let original = serde_json::to_vec(&stale).unwrap();
        std::fs::write(&lock, &original).unwrap();
        let mut claim_name = lock.as_os_str().to_os_string();
        claim_name.push(".takeover");
        std::fs::write(PathBuf::from(claim_name), b"claimed").unwrap();

        assert!(matches!(acquire(&vdoc, &me), Acquired::ReadOnly(_)));
        assert_eq!(std::fs::read(&lock).unwrap(), original);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
