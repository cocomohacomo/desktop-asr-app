//! 未保存の編集のリカバリジャーナル（基本仕様 16.26.3・16.26.4, ADR-0009）。
//!
//! - 未保存の変更があれば、最大 5 秒ごとに今の文書・話者・プロジェクトの情報を
//!   アプリ管理領域の `recovery/<実行 ID>-<プロジェクト ID>.vdoc`（音声なしの .vdoc。原子的に置き換え、
//!   中身はチェックサムで確かめられる）へ書き、隣の `.json` に順序番号・元の .vdoc・基準 Revision・
//!   音声の読み出し元を書く。
//! - 保存して未保存でなくなった・別のプロジェクトにした・閉じたら消す。異常終了すると残るので、
//!   起動時に一覧にする（`RecoveryView.kind = edits`）。
//! - 復旧: 元の .vdoc が記録の基準 Revision のままなら、それを開いて文書を記録のものに置き換える。
//!   違う・無いときは新しい未保存のプロジェクトとして開く（元の .vdoc は上書きしない）。
//!   記録は復旧したものを保存した後に片付ける（自動では消さない）。

use messages::tr;
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use contract::{CommandResult, CoreEvent, NoticeLevel, RecoveryKind, RecoveryView, RejectCode};
use domain::Id16;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use vdoc::{History, ProjectSnapshot, RevisionPlan};

use crate::core::{Core, Outcome, SpeakerEntry, reject};
use crate::fault;
use crate::recognition::AudioTrack;

/// 記録の中身の版。
const VERSION: u32 = 1;

/// 記録の隣の情報（`.json`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditJournalMeta {
    pub version: u32,
    /// 順序番号（プロジェクトの変更回数）。
    pub seq: u64,
    pub saved_at: String,
    pub project_id: String,
    /// 書いた実行の PC とプロセス（動いている実行の記録は復旧の一覧に出さない）。
    #[serde(default)]
    pub host: Option<String>,
    #[serde(default)]
    pub pid: Option<u32>,
    pub title: Option<String>,
    /// 元の .vdoc（保存したことがあれば）。
    pub vdoc_path: Option<PathBuf>,
    /// 元の .vdoc の基準 Revision（今の文書の元）。
    pub base_revision: Option<String>,
    /// 音声の読み出し元。
    pub audio: Option<JournalAudio>,
    /// 録音中の文書なら、その録音ファイル（音声はまだ文書に付いていない）。古い記録には無い。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recording: Option<PathBuf>,
    /// まだ保存していない、音声の前後の切り取り（残す範囲）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trim: Option<(u64, u64)>,
    /// Hash of the exact snapshot paired with this metadata (legacy journals omit it).
    #[serde(default)]
    pub snapshot_sha256: Option<String>,
}

/// 音声の読み出し元（復旧時に開き直す）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct JournalAudio {
    pub path: PathBuf,
    /// ファイルの一部（.vdoc 内）のとき。
    pub slice: Option<(u64, u64)>,
    pub extension: Option<String>,
    pub frames: u64,
}

impl JournalAudio {
    fn source(&self) -> audio::AudioSource {
        audio::AudioSource {
            path: self.path.clone(),
            slice: self
                .slice
                .map(|(offset, len)| audio::ByteSlice { offset, len }),
            extension: self.extension.clone(),
        }
    }
}

/// 書く記録（アクターが別スレッドで書く）。
#[derive(Debug, Clone)]
pub struct EditJournalWrite {
    pub key: (Id16, u64),
    pub snapshot: ProjectSnapshot,
    pub meta: EditJournalMeta,
    /// 作った順の番号（プロセス内で単調増加）。古い書き手が新しい世代を上書きしないために使う。
    pub ticket: u64,
}

/// 記録を作った順の番号の出どころ。
static NEXT_TICKET: AtomicU64 = AtomicU64::new(1);

fn next_ticket() -> u64 {
    NEXT_TICKET.fetch_add(1, Ordering::Relaxed)
}

/// 書き込みの順を守る表（記録の場所 → 公開済み・片付け済みの番号の上限）。
///
/// 期限を過ぎて手放した定期の書き手が、終了時に書いた新しい世代の後で書き終わると
/// 古い世代へ戻ってしまう。片付けた後に書き終わると消した記録が生き返る。どちらも
/// この表で防ぐ（番号が上限より小さい書き込みは何もせず成功とする: より新しい世代が
/// すでに永続化されているか、片付けが決まっている）。
#[derive(Default)]
struct Published(Vec<(PathBuf, u64)>);

impl Published {
    fn floor(&self, path: &Path) -> u64 {
        self.0
            .iter()
            .find(|(p, _)| p == path)
            .map_or(0, |(_, ticket)| *ticket)
    }

    fn raise(&mut self, path: &Path, ticket: u64) {
        match self.0.iter_mut().find(|(p, _)| p == path) {
            Some(entry) => entry.1 = entry.1.max(ticket),
            None => self.0.push((path.to_path_buf(), ticket)),
        }
    }
}

/// 起動時に見つけた記録 1 件。
#[derive(Debug, Clone)]
pub struct EditRecovery {
    pub id: String,
    /// 音声なしの .vdoc（記録）。
    pub path: PathBuf,
    /// 情報。読めなければ理由。
    pub meta: Result<EditJournalMeta, String>,
    /// 記録した文書の時間軸（記録を読めなければ 0）。
    pub timeline: Timeline,
}

/// 記録した文書の時間軸。録音と組にしてよいかを確かめるために使う。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Timeline {
    pub sample_rate: u32,
    /// 最後の発話の終わり（サンプル。発話が無ければ 0）。
    pub text_end: u64,
}

/// 記録の隣の情報の場所。
pub fn meta_path(snapshot: &Path) -> PathBuf {
    snapshot.with_extension("json")
}

/// 記録を書く（.vdoc を原子的に置き換えてから情報を置き換える）。
///
/// 世代はスナップショットの SHA-256 と順序番号で結ぶ（情報が指すハッシュと中身が違う組は
/// 採らない）。どの段で落ちても、直前の正常な組（primary か backup）が必ず残る:
/// 1. primary の組が正常なら、それを backup へ写す（backup の 2 ファイルの間で落ちても
///    primary は未変更）。
/// 2. primary のスナップショットを置き換える（ここから情報の置き換えまでは primary の組が
///    不一致になり、1 の backup が使われる）。
/// 3. 新しいハッシュを入れた情報を置き換える。
///
/// ディレクトリの永続化を確かめられなかったときは、組を揃えたうえで失敗を返す
/// （書けたことにしない。次の機会に書き直す）。
pub fn write(path: &Path, job: &EditJournalWrite) -> Result<(), String> {
    // 同じプロセスの書き手（定期の書き込みと終了時の書き込み）を直列にする（CODE-01）。
    // 並ぶと、primary の写しを backup へ取る間に primary が置き換わり、両方の組が
    // 食い違う（どちらも正常でなくなる）ことがある。別プロセスは記録の名前が違う。
    let mut published = WRITE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if job.ticket < published.floor(path) {
        // より新しい世代が公開済み、または片付け済み（古い書き手は何も変えない）。
        return Ok(());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| crate::storage_error::describe(&e))?;
    }
    if inspect(path).is_ok() {
        let backup = backup_path(path);
        fault::point("edit_journal.backup_snapshot")?;
        copy_atomic(path, &backup)?;
        fault::point("edit_journal.backup_meta")?;
        copy_atomic(&meta_path(path), &meta_path(&backup))?;
    }
    fault::point("edit_journal.primary_snapshot")?;
    let saved = vdoc::save(path, &job.snapshot).map_err(|e| e.message)?;
    fault::point("edit_journal.primary_snapshot_written")?;
    let mut meta_value = job.meta.clone();
    meta_value.snapshot_sha256 = Some(hash_file(path)?);
    let body = serde_json::to_vec_pretty(&meta_value).map_err(|e| e.to_string())?;
    let meta = meta_path(path);
    let (temp, mut file) = create_temp_file(&meta)?;
    let result = (|| -> Result<(), String> {
        fault::point("edit_journal.primary_meta_write")?;
        file.write_all(&body)
            .map_err(|e| crate::storage_error::describe(&e))?;
        fault::point("edit_journal.primary_meta_sync")?;
        file.sync_all()
            .map_err(|e| crate::storage_error::describe(&e))?;
        drop(file);
        fault::point("edit_journal.primary_meta_file_sync")?;
        fault::point("edit_journal.primary_meta")?;
        replace_file(&temp, &meta)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result?;

    // The atomic metadata replacement makes this generation the visible primary.
    // Advance the ordering floor before any post-publication operation can fail:
    // an older detached writer must never overwrite this newer generation.
    published.raise(path, job.ticket);

    fault::point("edit_journal.primary_meta_written")?;
    sync_parent(&meta)?;
    fault::point("edit_journal.primary_meta_directory_sync")?;

    // Reopen the published pair through the same validation path used at startup.
    // A successful rename alone is not enough: metadata, snapshot bytes and hash
    // must describe one complete generation before the writer reports success.
    let reopened = inspect(path)?;
    if reopened.seq != meta_value.seq || reopened.project_id != meta_value.project_id {
        return Err(tr!("appEditJournal.write").into());
    }
    fault::point("edit_journal.primary_reopen_verification")?;
    match saved.durability {
        // Unix はディレクトリの同期を確かめられる。失敗は書けなかったものとして扱う。
        vdoc::SaveDurability::Unconfirmed(reason) if cfg!(unix) => {
            Err(tr!("appEditJournal.write2", reason = reason))
        }
        // それ以外の OS は標準の手段でディレクトリを同期できない（rename の置き換えまでが
        // 保証の範囲。基本仕様 16.26.3）。
        _ => Ok(()),
    }
}

/// 記録の書き込み・削除を直列にし、世代の順を守る。
static WRITE_LOCK: std::sync::Mutex<Published> = std::sync::Mutex::new(Published(Vec::new()));

fn backup_path(path: &Path) -> PathBuf {
    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{stem}.bak.vdoc"))
}

static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);

/// Create a collision-resistant temporary file beside its destination. Keeping the
/// temporary on the same volume is required for an atomic rename/replace.
fn create_temp_file(target: &Path) -> Result<(PathBuf, File), String> {
    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let name = target.file_name().unwrap_or_default().to_string_lossy();
    for _ in 0..32 {
        let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let temp = parent.join(format!(".{name}.{}.{}.tmp", std::process::id(), sequence));
        match OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(file) => return Ok((temp, file)),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    Err(tr!("appEditJournal.createTempFile").into())
}

fn copy_atomic(source: &Path, target: &Path) -> Result<(), String> {
    let (temp, mut output) = create_temp_file(target)?;
    let result = (|| {
        let mut input = File::open(source).map_err(|e| crate::storage_error::describe(&e))?;
        std::io::copy(&mut input, &mut output).map_err(|e| crate::storage_error::describe(&e))?;
        output
            .sync_all()
            .map_err(|e| crate::storage_error::describe(&e))?;
        drop(output);
        let sync_point = if target
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("vdoc"))
        {
            "edit_journal.backup_snapshot_file_sync"
        } else {
            "edit_journal.backup_meta_file_sync"
        };
        fault::point(sync_point)?;
        // Never delete the last known-good target before the replacement is ready.
        replace_file(&temp, target)?;
        // P0-2-04: exercise the process-crash window after the atomic replacement
        // is visible but before the parent directory entry is synced.
        let point = if target
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("vdoc"))
        {
            "edit_journal.backup_snapshot_atomic_replace"
        } else {
            "edit_journal.backup_meta_atomic_replace"
        };
        fault::point(point)?;
        sync_parent(target)?;
        let directory_point = if target
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("vdoc"))
        {
            "edit_journal.backup_snapshot_directory_sync"
        } else {
            "edit_journal.backup_meta_directory_sync"
        };
        fault::point(directory_point)?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

fn hash_file(path: &Path) -> Result<String, String> {
    use std::io::Read as _;
    let mut file = std::fs::File::open(path).map_err(|e| crate::storage_error::describe(&e))?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1 << 16];
    loop {
        let n = file
            .read(&mut buffer)
            .map_err(|e| crate::storage_error::describe(&e))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    let mut hash = String::with_capacity(64);
    for byte in hasher.finalize() {
        let _ = write!(hash, "{byte:02x}");
    }
    Ok(hash)
}

fn replace_file(temp: &Path, target: &Path) -> Result<(), String> {
    // std::fs::rename maps to the platform replacement primitive (including
    // MOVEFILE_REPLACE_EXISTING on Windows). The staged file is fully written and
    // synced before this call, so the old target remains intact if staging fails.
    crate::storage_error::retry_transient(|| std::fs::rename(temp, target))
        .map_err(|e| crate::storage_error::describe(&e))
}

// On non-Unix platforms the portable standard library exposes no directory-sync
// operation. Keep the common fallible signature so Unix durability failures propagate.
#[allow(clippy::unnecessary_wraps)]
fn sync_parent(path: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        let parent = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        File::open(parent)
            .and_then(|dir| dir.sync_all())
            .map_err(|error| tr!("appEditJournal.syncParent", error = error))
    }
    #[cfg(not(unix))]
    {
        let _ = path;
        // Directory handles are not durably syncable through the portable std API.
        Ok(())
    }
}

#[cfg(test)]
mod atomic_replace_tests {
    use super::*;

    fn temp_path(label: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "desktop-asr-edit-journal-{label}-{}-{}.tmp",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn copy_atomic_replaces_existing_target_without_deleting_it_first() {
        let source = temp_path("source");
        let target = temp_path("target");
        std::fs::write(&source, b"new-good-generation").unwrap();
        std::fs::write(&target, b"old-good-generation").unwrap();

        copy_atomic(&source, &target).unwrap();

        assert_eq!(std::fs::read(&target).unwrap(), b"new-good-generation");
        assert_eq!(std::fs::read(&source).unwrap(), b"new-good-generation");
        let _ = std::fs::remove_file(source);
        let _ = std::fs::remove_file(target);
    }

    #[test]
    fn failed_copy_keeps_existing_target_untouched() {
        let source = temp_path("missing-source");
        let target = temp_path("preserved-target");
        std::fs::write(&target, b"last-known-good").unwrap();

        assert!(copy_atomic(&source, &target).is_err());

        assert_eq!(std::fs::read(&target).unwrap(), b"last-known-good");
        let _ = std::fs::remove_file(target);
    }
}

/// 記録を消す（.vdoc と情報）。
pub fn remove(path: &Path) -> std::io::Result<()> {
    let mut published = WRITE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let primary = if path
        .file_name()
        .is_some_and(|n| n.to_string_lossy().ends_with(".bak.vdoc"))
    {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        path.with_file_name(name.trim_end_matches(".bak.vdoc").to_owned() + ".vdoc")
    } else {
        path.to_path_buf()
    };
    // 片付けより前に作られた記録は、後から書き終わっても生き返らせない。
    published.raise(&primary, NEXT_TICKET.load(Ordering::Relaxed));
    let backup = backup_path(&primary);
    // 途中で落ちても古い世代を採らない順に消す: backup の組を先に消し、primary は情報から。
    // primary が残る間は backup が無く、primary の情報が消えた後は正常な組が残らない
    // （scan は不完全な primary を問題付きで示し、backup の古い世代へ戻らない）。
    let paths = [
        meta_path(&backup),
        backup.clone(),
        meta_path(&primary),
        primary.clone(),
    ];
    let mut first_error = None;
    for candidate in paths {
        let removed = fault::point("edit_journal.remove")
            .map_err(std::io::Error::other)
            .and_then(|()| std::fs::remove_file(candidate));
        if let Err(error) = removed
            && error.kind() != std::io::ErrorKind::NotFound
            && first_error.is_none()
        {
            first_error = Some(error);
        }
    }
    first_error.map_or(Ok(()), Err)
}

/// 終わった実行が残した一時ファイル（`.<名前>.<pid>.<連番>.tmp`）を消す。
///
/// 一時ファイルは置き換えの前の写しで、記録として採ることは無い（拡張子で除外）。書いた
/// プロセスがこの PC に無いと確かめられたものだけを消す。動いている・分からないものは残す
/// （pid の再利用で生きて見えるときも残す安全側）。
fn sweep_orphan_temps(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let _serial = WRITE_LOCK
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let Some(pid) = temp_owner_pid(&name) else {
            continue;
        };
        if crate::lock::process_alive(pid) == Some(false) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

/// `.<名前>.<pid>.<連番>.tmp` の pid。
fn temp_owner_pid(name: &str) -> Option<u32> {
    let body = name.strip_prefix('.')?.strip_suffix(".tmp")?;
    let mut parts = body.rsplitn(3, '.');
    parts.next()?.parse::<u64>().ok()?;
    let pid = parts.next()?.parse().ok()?;
    parts.next().filter(|n| !n.is_empty())?;
    Some(pid)
}

/// 置き場にある記録を調べる（起動時。`skip` で始まるもの＝今回の実行のものは除く）。
#[cfg(test)]
pub fn scan(dir: &Path, skip: &str) -> Vec<EditRecovery> {
    scan_until(dir, skip, &|| false)
}

/// `stop` が真になったら残りを調べずに終わる（終了時に検査のスレッドを残さない）。
pub(crate) fn scan_until(dir: &Path, skip: &str, stop: &dyn Fn() -> bool) -> Vec<EditRecovery> {
    sweep_orphan_temps(dir);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "vdoc"))
        .map(|p| {
            if p.file_name()
                .is_some_and(|n| n.to_string_lossy().ends_with(".bak.vdoc"))
            {
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                p.with_file_name(name.trim_end_matches(".bak.vdoc").to_owned() + ".vdoc")
            } else {
                p
            }
        })
        .filter(|p| {
            !p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(skip))
        })
        .collect();
    found.sort();
    found.dedup();
    found
        .into_iter()
        .take_while(|_| !stop())
        .enumerate()
        .map(|(n, path)| {
            let primary = inspect_pair(&path);
            if primary.is_err() {
                let backup = backup_path(&path);
                if backup.exists()
                    && let Ok((meta, timeline)) = inspect_pair(&backup)
                {
                    return EditRecovery {
                        id: format!("edit-{n}"),
                        path: backup,
                        meta: Ok(meta),
                        timeline,
                    };
                }
            }
            let timeline = primary
                .as_ref()
                .map_or_else(|_| Timeline::default(), |(_, timeline)| *timeline);
            EditRecovery {
                id: format!("edit-{n}"),
                meta: primary.map(|(meta, _)| meta),
                path,
                timeline,
            }
        })
        // 同じ PC でまだ動いている実行（アプリを 2 つ開いている）の記録は、残ったものではない。
        .filter(|item| {
            !item.meta.as_ref().is_ok_and(|m| {
                // 同じプロセスの別の実行（試験）は、ファイル名の実行 ID で区別済み。
                m.host.as_deref() == Some(crate::lock::host_name().as_str())
                    && m.pid.is_some_and(|pid| pid != std::process::id())
                    && m.pid.and_then(crate::lock::process_alive) == Some(true)
            })
        })
        .collect()
}

pub(crate) fn inspect(path: &Path) -> Result<EditJournalMeta, String> {
    inspect_pair(path).map(|(meta, _)| meta)
}

fn inspect_pair(path: &Path) -> Result<(EditJournalMeta, Timeline), String> {
    let meta: EditJournalMeta = std::fs::read(meta_path(path))
        .map_err(|e| format!("記録の情報を読めません: {e}"))
        .and_then(|b| {
            serde_json::from_slice(&b).map_err(|e| format!("記録の情報が壊れています: {e}"))
        })?;
    if meta.version != VERSION {
        return Err(format!("記録の版（{}）に対応していません。", meta.version));
    }
    let opened = vdoc::open(path).map_err(|e| format!("記録を開けません: {}", e.message))?;
    let document = &opened.document;
    let timeline = Timeline {
        sample_rate: document.sample_rate().hertz(),
        text_end: document
            .segments()
            .iter()
            .map(|segment| segment.range().end().0)
            .max()
            .unwrap_or(0),
    };
    if let Some(expected) = &meta.snapshot_sha256
        && hash_file(path)?.ne(expected)
    {
        return Err("記録の情報とスナップショットが一致しません。".into());
    }
    Ok((meta, timeline))
}

pub(crate) fn view(item: &EditRecovery) -> RecoveryView {
    let path = item.path.to_string_lossy().into_owned();
    let (meta, problem) = match &item.meta {
        Ok(meta) => (Some(meta), None),
        Err(problem) => (None, Some(problem.clone())),
    };
    RecoveryView {
        id: item.id.clone(),
        kind: Some(RecoveryKind::Edits),
        path,
        project_path: meta
            .and_then(|m| m.vdoc_path.as_ref())
            .map(|p| p.to_string_lossy().into_owned()),
        title: meta.and_then(|m| m.title.clone()),
        created_at: meta.map(|m| m.saved_at.clone()),
        sample_rate: 0,
        channels: 0,
        frames: meta.and_then(|m| m.audio.as_ref()).map_or(0, |a| a.frames),
        discarded_bytes: 0,
        problem,
    }
}

/// 復旧のしかた。
#[derive(Debug)]
pub enum EditRestore {
    /// 元の .vdoc を開いてから文書を置き換える。
    OverOriginal(PathBuf),
    /// 新しい未保存のプロジェクトとして開く。
    AsNew,
}

impl Core {
    /// 記録が要るか（未保存の変更があり、前に記録してから変わった）。
    pub fn edit_journal_due(&self) -> bool {
        let project = self.project_state();
        project.is_dirty()
            && !project.is_saving()
            && self.recovery.journaled != Some(self.edit_key())
    }

    /// 終了時に記録が要るか。保存が終わらないまま手放したとき（`save_unfinished`）は、
    /// 保存中でも記録する（保存が永続化されたか分からず、記録が最後の写しになりうる）。
    pub fn edit_journal_due_at_exit(&self, save_unfinished: bool) -> bool {
        let project = self.project_state();
        (save_unfinished || (project.is_dirty() && !project.is_saving()))
            && self.recovery.journaled != Some(self.edit_key())
    }

    pub(crate) fn edit_key(&self) -> (Id16, u64) {
        let project = self.project_state();
        (project.project_id(), project.edits)
    }

    /// 今の記録の鍵（プロジェクト ID と変更回数）。未保存の変更が無ければ `None`。
    pub fn dirty_project(&self) -> Option<Id16> {
        self.project_state()
            .is_dirty()
            .then(|| self.project_state().project_id())
    }

    /// 記録する内容（保存と同じ写し。音声・保存履歴は入れない）。
    pub fn begin_edit_journal(&mut self) -> EditJournalWrite {
        let key = self.edit_key();
        let project = self.project_state();
        let changes = project.changes.clone();
        let meta = EditJournalMeta {
            version: VERSION,
            host: Some(crate::lock::host_name()),
            pid: Some(std::process::id()),
            seq: key.1,
            saved_at: vdoc::now_iso8601(),
            project_id: key.0.to_string(),
            title: project.meta.title.clone(),
            vdoc_path: project.path().map(Path::to_path_buf),
            base_revision: project.base.map(|id| id.to_string()),
            audio: self.recognition.audio.as_ref().map(|track| JournalAudio {
                path: track.source.path.clone(),
                slice: track.source.slice.map(|s| (s.offset, s.len)),
                extension: track.source.extension.clone(),
                frames: track.frames,
            }),
            recording: self.recording().map(|session| PathBuf::from(&session.path)),
            trim: self.trim.map(|keep| (keep.start().0, keep.end().0)),
            snapshot_sha256: None,
        };
        let snapshot = ProjectSnapshot {
            meta: project.meta.clone(),
            document: self.document().clone(),
            speakers: self
                .speakers()
                .iter()
                .map(|s| vdoc::Speaker {
                    id: s.id,
                    name: s.name.clone(),
                    role: s.role.clone(),
                })
                .collect(),
            audio: None,
            settings: project.settings.clone(),
            metadata: project.metadata.clone(),
            preserved: vdoc::Preserved::default(),
            app: crate::project::app_stamp(),
            expected: None,
            revision: RevisionPlan {
                note: None,
                history: History::default(),
                parent: None,
                new_id: self.ids.new_id(&|_| false),
            },
            changes,
        };
        self.recovery.journaled = Some(key);
        EditJournalWrite {
            key,
            snapshot,
            meta,
            ticket: next_ticket(),
        }
    }

    /// 書けなかった（次の機会に書き直す）。
    pub fn edit_journal_failed(&mut self, key: (Id16, u64)) {
        if self.recovery.journaled == Some(key) {
            self.recovery.journaled = None;
        }
    }

    /// 起動時に見つけた記録。
    pub fn set_edit_recoveries(&mut self, items: Vec<EditRecovery>) -> Vec<CoreEvent> {
        self.recovery.edits = items;
        vec![self.recoveries_event()]
    }

    /// 編集の記録か。
    pub fn is_edit_recovery(&self, id: &str) -> bool {
        self.recovery.edits.iter().any(|r| r.id == id)
    }

    /// 復旧する記録（記録の場所と情報）。
    pub fn edit_recovery(&self, id: &str) -> Result<(PathBuf, EditJournalMeta), CommandResult> {
        let Some(item) = self.recovery.edits.iter().find(|r| r.id == id) else {
            return Err(reject(RejectCode::UnknownItem, "残った編集が見つかりません。").0);
        };
        match &item.meta {
            Ok(meta) => Ok((item.path.clone(), meta.clone())),
            Err(problem) => {
                Err(reject(RejectCode::FileAccess, format!("復旧できません: {problem}")).0)
            }
        }
    }

    /// 記録の文書に置き換える（元の .vdoc を開いた後、または新しいプロジェクトで）。
    /// 置き換えた文書は未保存になる。`track` は新しいプロジェクトのときの音声。
    pub fn apply_edit_recovery(
        &mut self,
        id: &str,
        recovered: vdoc::OpenedProject,
        restore: &EditRestore,
        track: Option<AudioTrack>,
    ) -> Outcome {
        if matches!(restore, EditRestore::AsNew) {
            self.set_audio(None);
            self.start_new_project(None);
            self.project.meta.title.clone_from(&recovered.meta.title);
            self.project.settings = recovered.settings.clone();
            self.project_settings_changed();
            self.set_audio(track);
        }
        // 記録した写しはプロジェクトの情報（題名・メタ情報・変更履歴）も含む。文書だけを
        // 戻すと、記録の後に変えたメタ情報が復旧で失われる。
        self.project.meta.title.clone_from(&recovered.meta.title);
        self.project.metadata = recovered.metadata;
        self.project.changes = recovered.changes;
        let speakers = recovered
            .speakers
            .into_iter()
            .map(|s| SpeakerEntry {
                id: s.id,
                name: s.name,
                role: s.role,
            })
            .collect();
        self.recognition.clear_speaker_map();
        self.reset_playback();
        let mut events = self.reset(recovered.document, speakers);
        if let Some(item) = self.recovery.edits.iter().find(|r| r.id == id)
            && let Ok(meta) = &item.meta
        {
            // 切り取りの続きは、同じ音声を開けたときだけ戻す。
            let frames = self.recognition.audio.as_ref().map_or(0, |a| a.frames);
            self.trim = meta
                .trim
                .and_then(|(start, end)| domain::SampleRange::new(start, end))
                .filter(|keep| keep.end().0 <= frames);
            self.project.pending_note = Some(format!(
                "編集の復旧: {}（順序番号 {}、記録 {}、基準 Revision {}、{}）",
                item.path.display(),
                meta.seq,
                meta.saved_at,
                meta.base_revision.as_deref().unwrap_or("なし"),
                match restore {
                    EditRestore::OverOriginal(p) => format!("{} に重ねた", p.display()),
                    EditRestore::AsNew => "新しいプロジェクトとして開いた".into(),
                }
            ));
        }
        self.recovery.edits.retain(|r| r.id != id);
        // 戻した内容は保存するまで未保存（閉じる前に確かめ、次の記録の対象にする）。
        self.mark_changed();
        events.extend([
            self.refresh_view(),
            self.status_event(),
            self.playback_event(),
            self.project_event(),
            self.recoveries_event(),
            CoreEvent::Notice {
                level: NoticeLevel::Info,
                code: "editsRecovered".into(),
                message: match restore {
                    EditRestore::OverOriginal(_) => {
                        "残っていた未保存の編集を戻しました。保存すると記録は片付けます。"
                    }
                    EditRestore::AsNew => {
                        "元の .vdoc が記録の後に変わった（または無い）ため、残っていた編集を新しいプロジェクトとして開きました。保存すると記録は片付けます。"
                    }
                }
                .into(),
            },
        ]);
        (CommandResult::Accepted, events)
    }

    /// 編集の記録を一覧から消した（削除した）。
    pub fn edit_recovery_deleted(&mut self, id: &str) -> Vec<CoreEvent> {
        self.recovery.edits.retain(|r| r.id != id);
        vec![self.recoveries_event()]
    }

    /// 削除できる編集の記録。
    pub fn deletable_edit_recovery(&self, id: &str) -> Option<PathBuf> {
        self.recovery
            .edits
            .iter()
            .find(|r| r.id == id)
            .map(|r| r.path.clone())
    }
}

/// 元の .vdoc に重ねて戻せるか（記録の基準 Revision のままか）。
pub fn restore_mode(meta: &EditJournalMeta) -> EditRestore {
    let Some(path) = &meta.vdoc_path else {
        return EditRestore::AsNew;
    };
    match vdoc::open(path) {
        Ok(opened)
            if opened.meta.project_id.to_string() == meta.project_id
                && opened.history.current.map(|id| id.to_string()) == meta.base_revision =>
        {
            EditRestore::OverOriginal(path.clone())
        }
        _ => EditRestore::AsNew,
    }
}

/// 新しいプロジェクトにするときの音声（開けなければ音声なし）。
pub fn open_audio(meta: &EditJournalMeta) -> Option<AudioTrack> {
    let audio = meta.audio.as_ref()?;
    AudioTrack::open_recorded(audio.source(), audio.frames)
        .ok()
        .flatten()
}

/// R22-A: 書き込みのどの段で落ちても、最後の正常な世代が残る（EJ-01〜05, 07）。
#[cfg(test)]
pub(crate) mod crash_tests {
    use super::*;
    use domain::testing::SequentialIdSource;
    use domain::{SampleRate, TranscriptDocument};

    fn dir(label: &str) -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "desktop-asr-ej-crash-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 別プロセスが残した正常な記録を `n` 件書く（起動経路の計測用）。
    pub(crate) fn write_foreign_journals(dir: &Path, n: u64) {
        for i in 0..n {
            write(&dir.join(format!("inst{i:04}-p{i:04}.vdoc")), &job(i)).unwrap();
        }
    }

    /// 世代 `seq` の記録（中身の題名と情報の順序番号で世代が分かる）。
    fn job(seq: u64) -> EditJournalWrite {
        let mut core = Core::new(
            TranscriptDocument::empty(SampleRate::new(48_000).unwrap()),
            Vec::new(),
            Box::new(SequentialIdSource::default()),
        );
        let mut job = core.begin_edit_journal();
        job.snapshot.meta.title = Some(format!("gen{seq}"));
        job.meta.title = Some(format!("gen{seq}"));
        job.meta.seq = seq;
        // 別プロセスの記録に見せる（動いている実行として除外されないように）。
        job.meta.pid = None;
        job
    }

    /// 復旧の一覧が 1 件で、中身と情報が同じ世代の組であること。その世代を返す。
    fn recovered_generation(dir: &Path) -> u64 {
        let found = scan(dir, "never-skip");
        assert_eq!(found.len(), 1, "記録が 1 件に見える");
        let meta = found[0].meta.clone().expect("正常な組が残る");
        let opened = vdoc::open(&found[0].path).unwrap();
        assert_eq!(opened.meta.title, meta.title, "中身と情報が同じ世代");
        meta.seq
    }

    /// Primaryとbackupを別々に検査し、少なくとも片方に完全なsnapshot/meta pairが残る。
    /// Pairの一方だけが新世代へ置換されたkill windowでは、もう一方を採用できなければならない。
    fn assert_complete_generation_pair(path: &Path, point: &str) {
        let primary = inspect(path);
        let backup_path = backup_path(path);
        let backup = inspect(&backup_path);
        assert!(
            primary.is_ok() || backup.is_ok(),
            "{point}: primary/backupの両方が不完全: primary={primary:?}, backup={backup:?}"
        );
        for (label, result) in [("primary", primary), ("backup", backup)] {
            if let Ok(meta) = result {
                let pair_path = if label == "primary" {
                    path
                } else {
                    &backup_path
                };
                let opened = vdoc::open(pair_path)
                    .unwrap_or_else(|error| panic!("{point}: {label} snapshotを開けない: {error}"));
                assert_eq!(
                    opened.meta.title, meta.title,
                    "{point}: {label} snapshot/metaの世代が違う"
                );
            }
        }
    }

    /// 失敗したI/O書き込みが、同じディレクトリに未回収の一時ファイルを残さない。
    fn assert_no_staged_temps(dir: &Path, point: &str) {
        let leftovers = std::fs::read_dir(dir)
            .unwrap()
            .filter_map(Result::ok)
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| {
                Path::new(name)
                    .extension()
                    .is_some_and(|extension| extension.eq_ignore_ascii_case("tmp"))
            })
            .collect::<Vec<_>>();
        assert!(
            leftovers.is_empty(),
            "{point}: 一時ファイルが残っている: {leftovers:?}"
        );
    }

    /// P0-2-02: 期限を過ぎて手放した古い書き手が後から書き終えても、新しい世代へ戻らない。
    #[test]
    fn late_older_writer_cannot_replace_a_newer_generation() {
        let dir = dir("late-older");
        let path = dir.join("run-project.vdoc");
        let older = job(1);
        let newer = job(2);
        assert!(older.ticket < newer.ticket, "作った順に番号が増える");

        write(&path, &newer).unwrap();
        write(&path, &older).expect("古い書き手は何も変えずに終わる");
        assert_eq!(recovered_generation(&dir), 2, "新しい世代が残る");
        assert!(
            !backup_path(&path).exists(),
            "古い書き手は backup も触らない"
        );
    }

    /// Any error after primary metadata replacement must fence off older detached writers.
    #[test]
    fn post_publication_failure_keeps_the_published_ticket_floor() {
        for (index, point) in [
            "edit_journal.primary_meta_written",
            "edit_journal.primary_meta_directory_sync",
            "edit_journal.primary_reopen_verification",
        ]
        .into_iter()
        .enumerate()
        {
            let dir = dir(&format!("publish-floor-{index}"));
            let path = dir.join("run-project.vdoc");
            let older = job(1);
            let newer = job(2);
            assert!(older.ticket < newer.ticket, "tickets follow creation order");

            fault::arm(point, 1);
            assert!(
                write(&path, &newer).is_err(),
                "{point}: post-publication fault is reported"
            );
            assert_eq!(
                recovered_generation(&dir),
                2,
                "{point}: newer generation was already published"
            );

            write(&path, &older).expect("stale writer is ignored after publication");
            assert_eq!(
                recovered_generation(&dir),
                2,
                "{point}: verification failure must not allow regression"
            );
            assert!(
                !backup_path(&path).exists(),
                "{point}: stale writer must not touch backup"
            );
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// P0-2-02: 片付けた記録を、片付けより前に作られた書き手が生き返らせない。
    #[test]
    fn late_writer_cannot_resurrect_a_removed_journal() {
        let dir = dir("resurrect");
        let path = dir.join("run-project.vdoc");
        let stale = job(1);
        remove(&path).unwrap();
        write(&path, &stale).unwrap();
        assert!(!path.exists(), "片付けた記録は戻らない");
        assert!(!meta_path(&path).exists());

        let fresh = job(2);
        write(&path, &fresh).unwrap();
        assert_eq!(
            recovered_generation(&dir),
            2,
            "片付け後に作った記録は書ける"
        );
    }

    /// P0-03/04: 片付けのどの途中で止まっても古い世代へ戻らず、片付けの再実行で消える。
    #[test]
    fn partial_cleanup_never_resurrects_an_older_generation() {
        let probe = dir("cleanup-probe");
        let path = probe.join("run-project.vdoc");
        write(&path, &job(1)).unwrap();
        write(&path, &job(2)).unwrap();
        let order = [
            meta_path(&backup_path(&path)),
            backup_path(&path),
            meta_path(&path),
            path.clone(),
        ];
        let _ = std::fs::remove_dir_all(probe);
        for deleted in 0..=order.len() {
            let dir = dir("cleanup");
            let path = dir.join("run-project.vdoc");
            write(&path, &job(1)).unwrap();
            write(&path, &job(2)).unwrap();
            let names: Vec<_> = order.iter().map(|p| p.file_name().unwrap()).collect();
            for name in &names[..deleted] {
                std::fs::remove_file(dir.join(name)).unwrap();
            }
            for item in scan(&dir, "never-skip") {
                if let Ok(meta) = item.meta {
                    assert_eq!(meta.seq, 2, "{deleted}: 古い世代を採らない");
                }
            }
            remove(&path).unwrap();
            assert!(
                std::fs::read_dir(&dir).unwrap().next().is_none(),
                "{deleted}: 再実行で残りが消える"
            );
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// P1: 終わった実行の一時ファイルだけを起動時に片付ける（記録としては採らない）。
    #[test]
    fn startup_scan_sweeps_only_temps_of_dead_writers() {
        let dir = dir("temps");
        let path = dir.join("run-project.vdoc");
        write(&path, &job(1)).unwrap();
        let mine = dir.join(format!(".run-project.vdoc.{}.9.tmp", std::process::id()));
        let dead = dir.join(format!(".run-project.vdoc.{}.9.tmp", u32::MAX - 1));
        let other = dir.join("notes.tmp");
        for file in [&mine, &dead, &other] {
            std::fs::write(file, b"partial").unwrap();
        }
        assert_eq!(temp_owner_pid(".a.vdoc.12.3.tmp"), Some(12));
        assert_eq!(temp_owner_pid("notes.tmp"), None);
        assert_eq!(recovered_generation(&dir), 1, "一時ファイルは採らない");
        assert!(mine.exists(), "動いている実行の一時ファイルは残す");
        assert!(other.exists(), "形の違うファイルは触らない");
        if crate::lock::process_alive(u32::MAX - 1) == Some(false) {
            assert!(!dead.exists(), "終わった実行の一時ファイルは消す");
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    /// P0-04: 片付けの各削除が I/O エラーで失敗しても、失敗を返し、古い世代を採らず、
    /// 再実行で残りが消える。
    #[test]
    fn failed_cleanup_reports_and_retries_without_resurrecting_older_generations() {
        for nth in 1..=4 {
            let dir = dir("cleanup-fail");
            let path = dir.join("run-project.vdoc");
            write(&path, &job(1)).unwrap();
            write(&path, &job(2)).unwrap();
            fault::fail_from("edit_journal.remove", nth);
            assert!(remove(&path).is_err(), "{nth}: 失敗を返す");
            fault::disarm();
            for item in scan(&dir, "never-skip") {
                if let Ok(meta) = item.meta {
                    assert_eq!(meta.seq, 2, "{nth}: 古い世代を採らない");
                }
            }
            remove(&path).unwrap();
            assert!(
                std::fs::read_dir(&dir).unwrap().next().is_none(),
                "{nth}: 再実行で残りが消える"
            );
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    /// P1-04: 記録の書き込みが失敗したら（空き不足・一時的な I/O）、同じ変更を次の合図で
    /// 書き直す。成功すれば同じ変更を書き直さない。
    #[test]
    fn failed_journal_write_is_retried_on_the_next_tick() {
        let mut core = Core::new(
            TranscriptDocument::empty(SampleRate::new(48_000).unwrap()),
            Vec::new(),
            Box::new(SequentialIdSource::default()),
        );
        let created = core.execute(&contract::Command::CreateSpeaker { name: "A".into() });
        assert_eq!(created.0, CommandResult::Accepted);
        assert!(core.edit_journal_due());
        let job = core.begin_edit_journal();
        assert!(!core.edit_journal_due(), "書いている間は重ねない");
        core.edit_journal_failed(job.key);
        assert!(core.edit_journal_due(), "失敗した変更は次の合図で書き直す");
        let retry = core.begin_edit_journal();
        assert_eq!(retry.key, job.key);
        assert!(
            retry.ticket > job.ticket,
            "書き直しは新しい番号で公開できる"
        );
        assert!(!core.edit_journal_due(), "成功扱いの後は書き直さない");
    }

    #[test]
    fn every_crash_point_keeps_the_last_good_generation() {
        let probe = dir("probe");
        let path = probe.join("run-project.vdoc");
        write(&path, &job(1)).unwrap();
        let points = fault::record(|| write(&path, &job(2)).unwrap());
        assert!(points.len() >= 6, "故障注入点: {points:?}");

        for point in points {
            let dir = dir("point");
            let path = dir.join("run-project.vdoc");
            write(&path, &job(1)).unwrap();
            write(&path, &job(2)).unwrap();
            fault::arm(point, 1);
            assert!(write(&path, &job(3)).is_err(), "{point} で落ちる");
            assert_no_staged_temps(&dir, point);
            let generation = recovered_generation(&dir);
            assert!(
                generation == 2 || generation == 3,
                "{point}: 世代 {generation} は最後の正常な世代ではない"
            );
            if matches!(
                point,
                "edit_journal.backup_snapshot"
                    | "edit_journal.backup_meta"
                    | "edit_journal.backup_snapshot_atomic_replace"
                    | "edit_journal.backup_meta_atomic_replace"
                    | "edit_journal.backup_snapshot_file_sync"
                    | "edit_journal.backup_meta_file_sync"
                    | "edit_journal.backup_snapshot_directory_sync"
                    | "edit_journal.backup_meta_directory_sync"
                    | "edit_journal.primary_meta_file_sync"
                    | "edit_journal.primary_snapshot"
            ) {
                assert_eq!(generation, 2, "{point}: primary は未変更");
            }
            if point == "edit_journal.primary_reopen_verification" {
                assert_eq!(
                    generation, 3,
                    "{point}: reopen verification is after durable publication"
                );
            }
            // 次の書き込み（再試行）で新しい世代になり、一覧は 1 件のまま。
            write(&path, &job(4)).unwrap();
            assert_eq!(recovered_generation(&dir), 4, "{point}: 再試行");
            remove(&path).unwrap();
            assert!(scan(&dir, "never-skip").is_empty(), "{point}: 片付け");
            let _ = std::fs::remove_dir_all(dir);
        }
        let _ = std::fs::remove_dir_all(probe);
    }

    #[test]
    fn crash_on_the_first_generation_is_not_taken_as_good() {
        let dir = dir("first");
        let path = dir.join("run-project.vdoc");
        fault::arm("edit_journal.primary_snapshot_written", 1);
        assert!(write(&path, &job(1)).is_err());
        // 情報のないスナップショットは正常な組として出さない（理由付きで出す）。
        let found = scan(&dir, "never-skip");
        assert_eq!(found.len(), 1);
        assert!(found[0].meta.is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn legacy_metadata_without_hash_is_still_readable() {
        let dir = dir("legacy");
        let path = dir.join("run-project.vdoc");
        write(&path, &job(5)).unwrap();
        let meta_file = meta_path(&path);
        let mut value: serde_json::Value =
            serde_json::from_slice(&std::fs::read(&meta_file).unwrap()).unwrap();
        value.as_object_mut().unwrap().remove("snapshotSha256");
        std::fs::write(&meta_file, serde_json::to_vec(&value).unwrap()).unwrap();
        assert_eq!(recovered_generation(&dir), 5);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn metadata_pointing_at_another_snapshot_is_rejected() {
        let dir = dir("mismatch");
        let path = dir.join("run-project.vdoc");
        write(&path, &job(1)).unwrap();
        let old_meta = std::fs::read(meta_path(&path)).unwrap();
        write(&path, &job(2)).unwrap();
        // primary の情報だけ古い世代に戻す（世代の取り違え）→ backup（世代 1）の組を使う。
        std::fs::write(meta_path(&path), old_meta).unwrap();
        assert_eq!(recovered_generation(&dir), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// CODE-01: 同じ記録へ同時に書いても、一覧には書いたどれかの世代の完全な組が 1 件だけ出る。
    #[test]
    fn concurrent_writers_never_leave_both_pairs_inconsistent() {
        let dir = dir("writers");
        let path = dir.join("run-project.vdoc");
        write(&path, &job(1)).unwrap();
        let jobs: Vec<EditJournalWrite> = (2..10).map(job).collect();
        std::thread::scope(|scope| {
            for job in &jobs {
                let path = path.clone();
                scope.spawn(move || {
                    for _ in 0..3 {
                        write(&path, job).unwrap();
                    }
                });
            }
        });
        let generation = recovered_generation(&dir);
        assert!((2..10).contains(&generation));
        // backup も完全な組（primary を壊したら backup の世代が出る）。
        std::fs::write(&path, b"broken").unwrap();
        let backup = recovered_generation(&dir);
        assert!((1..10).contains(&backup));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// CODE-02: 一覧を何度作っても同じ結果で、記録を変えない（冪等）。読めない情報は理由付きで
    /// 出し、記録は消さない。
    #[test]
    fn scanning_is_idempotent_and_never_deletes_unreadable_records() {
        let dir = dir("scan");
        let path = dir.join("run-project.vdoc");
        write(&path, &job(1)).unwrap();
        write(&path, &job(2)).unwrap();
        let before: Vec<_> = scan(&dir, "never-skip")
            .into_iter()
            .map(|item| (item.path, item.meta.map(|m| m.seq)))
            .collect();
        for _ in 0..3 {
            let again: Vec<_> = scan(&dir, "never-skip")
                .into_iter()
                .map(|item| (item.path, item.meta.map(|m| m.seq)))
                .collect();
            assert_eq!(again, before);
        }
        // primary も backup も情報が壊れている → 理由付きで出し、ファイルは残す。
        std::fs::write(meta_path(&path), b"{").unwrap();
        std::fs::write(meta_path(&backup_path(&path)), b"{").unwrap();
        let found = scan(&dir, "never-skip");
        assert_eq!(found.len(), 1);
        assert!(found[0].meta.is_err());
        assert!(path.exists() && backup_path(&path).exists());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// CODE-20: 書き込みの各段で子プロセスを OS に強制終了させても（後始末も Drop も
    /// 走らない）、再起動後の一覧は直前の正常な世代か新しい世代の完全な組になる。
    /// P0-2-04: journal writer・project lock・recording markerを跨ぐOS kill/restart。
    #[test]
    fn killed_writer_keeps_marker_and_lock_recoverable_together() {
        const TEST: &str =
            "edit_journal::crash_tests::killed_writer_keeps_marker_and_lock_recoverable_together";
        if let Some((scenario, work)) = crate::child_process::scenario() {
            let path = work.join("run-project.vdoc");
            let owner = crate::lock::Owner::current();
            match scenario.as_str() {
                "combined-write" => {
                    crate::recovery::create_active_marker(&path, &owner)
                        .expect("combined writer publishes recording marker");
                    let _lock = match crate::lock::acquire(&path, &owner) {
                        crate::lock::Acquired::Owned(lock) => lock,
                        other => panic!("combined writer must own project lock, got {other:?}"),
                    };
                    write(&path, &job(3)).unwrap();
                }
                "combined-recover" => {
                    let marker = crate::recovery::create_active_marker(&path, &owner)
                        .expect("restart reclaims dead recording marker");
                    let lock = match crate::lock::acquire(&path, &owner) {
                        crate::lock::Acquired::Owned(lock) => lock,
                        other => panic!("restart must own project lock, got {other:?}"),
                    };
                    let generation = recovered_generation(&work);
                    assert!(
                        generation == 2 || generation == 3,
                        "combined recovery found unexpected generation {generation}"
                    );
                    write(&path, &job(4)).unwrap();
                    assert_eq!(recovered_generation(&work), 4);
                    crate::lock::release(&lock, &owner);
                    crate::recovery::remove_active_marker(&marker)
                        .expect("restart removes its marker after durable retry");
                }
                other => panic!("unknown combined child scenario: {other}"),
            }
            return;
        }

        let probe = dir("combined-kill-probe");
        let path = probe.join("run-project.vdoc");
        write(&path, &job(1)).unwrap();
        let points = fault::record(|| write(&path, &job(2)).unwrap());
        let _ = std::fs::remove_dir_all(&probe);

        for point in points {
            let work = dir("combined-kill");
            let path = work.join("run-project.vdoc");
            write(&path, &job(1)).unwrap();
            write(&path, &job(2)).unwrap();
            let marker = crate::recovery::active_marker_path(&path);
            let lock = crate::lock::lock_path(&path);
            let mut child = crate::child_process::spawn(TEST, "combined-write", &work, Some(point));
            assert!(
                child.wait_reached(),
                "{point}: combined writer did not reach fault"
            );
            assert!(marker.is_file(), "{point}: active marker must be published");
            assert!(lock.is_file(), "{point}: project lock must be held");
            let marker_bytes = std::fs::read(&marker).unwrap();
            child.kill();

            assert_eq!(
                std::fs::read(&marker).unwrap(),
                marker_bytes,
                "{point}: kill must not rewrite the marker"
            );
            assert!(
                lock.is_file(),
                "{point}: crashed writer lock remains for takeover"
            );
            assert_complete_generation_pair(&path, point);

            let recovery = crate::child_process::spawn(TEST, "combined-recover", &work, None);
            recovery.wait_success();
            assert_eq!(recovered_generation(&work), 4, "{point}: durable retry");
            assert!(!lock.exists(), "{point}: restart releases project lock");
            assert!(!marker.exists(), "{point}: restart removes owned marker");
            let _ = std::fs::remove_dir_all(work);
        }
    }

    /// Applying an edit recovery must not remove its durable source journal.
    /// The source is the retry point until the recovered project is saved successfully.
    #[test]
    fn applying_edit_recovery_preserves_source_until_save_cleanup() {
        let dir = dir("apply-preserves-source");
        let path = dir.join("run-project.vdoc");
        write(&path, &job(7)).unwrap();

        let found = scan(&dir, "never-skip");
        assert_eq!(found.len(), 1);
        let id = found[0].id.clone();
        let meta = found[0].meta.clone().unwrap();
        let opened = vdoc::open(&path).unwrap();

        let mut core = Core::new(
            TranscriptDocument::empty(SampleRate::new(48_000).unwrap()),
            Vec::new(),
            Box::new(SequentialIdSource::default()),
        );
        core.set_edit_recoveries(found);
        let track = open_audio(&meta);
        let (result, _) = core.apply_edit_recovery(&id, opened, &EditRestore::AsNew, track);
        assert_eq!(result, CommandResult::Accepted);

        assert!(path.is_file(), "apply must preserve the source snapshot");
        assert!(
            meta_path(&path).is_file(),
            "apply must preserve source metadata"
        );
        assert_eq!(
            recovered_generation(&dir),
            7,
            "the source remains a valid retry point until save succeeds"
        );
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn killed_writer_process_leaves_a_complete_generation() {
        const TEST: &str =
            "edit_journal::crash_tests::killed_writer_process_leaves_a_complete_generation";
        if let Some((scenario, work)) = crate::child_process::scenario() {
            let path = work.join("run-project.vdoc");
            match scenario.as_str() {
                "write" => {
                    // Hold the real project lock while the journal writer reaches each
                    // persistence fault point. The parent kills this process without Drop.
                    let owner = crate::lock::Owner::current();
                    let crate::lock::Acquired::Owned(_lock) = crate::lock::acquire(&path, &owner)
                    else {
                        panic!("writer child must acquire the project lock");
                    };
                    write(&path, &job(3)).unwrap();
                }
                "recover" => {
                    // A fresh OS process must reclaim the dead writer's lock, inspect
                    // the journal pair, and successfully publish the next generation.
                    let owner = crate::lock::Owner::current();
                    let crate::lock::Acquired::Owned(lock) = crate::lock::acquire(&path, &owner)
                    else {
                        panic!("recovery process must reclaim the crashed writer lock");
                    };
                    let generation = recovered_generation(&work);
                    assert!(
                        generation == 2 || generation == 3,
                        "recovered generation {generation} is not the last complete generation"
                    );
                    write(&path, &job(4)).unwrap();
                    assert_eq!(recovered_generation(&work), 4, "recovery retry");
                    crate::lock::release(&lock, &owner);
                }
                other => panic!("unknown child scenario: {other}"),
            }
            return;
        }
        let probe = dir("kill-probe");
        let path = probe.join("run-project.vdoc");
        write(&path, &job(1)).unwrap();
        let points = fault::record(|| write(&path, &job(2)).unwrap());
        let _ = std::fs::remove_dir_all(probe);
        for point in points {
            let work = dir("kill");
            let path = work.join("run-project.vdoc");
            write(&path, &job(1)).unwrap();
            write(&path, &job(2)).unwrap();
            let lock = crate::lock::lock_path(&path);
            let mut child = crate::child_process::spawn(TEST, "write", &work, Some(point));
            assert!(child.wait_reached(), "{point}: 子が来ない");
            assert!(lock.is_file(), "{point}: writer must hold the project lock");
            child.kill();
            // The two-file backup pair is not itself atomically renamed. At every
            // kill boundary at least one complete pair (primary or backup) must
            // remain independently inspectable; a half-published backup is ignored.
            assert_complete_generation_pair(&path, point);
            // A process crash does not run Drop: the lock file remains until a new
            // process verifies that its recorded owner is dead and takes it over.
            assert!(
                lock.is_file(),
                "{point}: stale lock must remain for recovery"
            );
            let recovery = crate::child_process::spawn(TEST, "recover", &work, None);
            recovery.wait_success();
            assert!(
                !lock.exists(),
                "{point}: recovery process must release its lock"
            );
            assert_eq!(recovered_generation(&work), 4, "{point}: recovered retry");
            let _ = std::fs::remove_dir_all(work);
        }
    }

    /// R-08: 起動時の検査を 200 件の正常な記録と 20 件の壊れた記録で測り、目標（1 秒）内に
    /// 全件を正しく分類する。止める合図で残りを調べずに戻ることも確かめる。
    #[test]
    fn startup_scan_of_200_journals_meets_the_slo_and_can_be_cancelled() {
        let dir = dir("scan-200");
        write_foreign_journals(&dir, 200);
        for i in 0..20 {
            std::fs::write(dir.join(format!("broken{i:02}-p.vdoc")), b"not a vdoc").unwrap();
        }
        let mut worst = std::time::Duration::ZERO;
        for _ in 0..3 {
            let started = std::time::Instant::now();
            let found = scan(&dir, "never-skip");
            worst = worst.max(started.elapsed());
            assert_eq!(found.len(), 220);
            assert_eq!(found.iter().filter(|f| f.meta.is_ok()).count(), 200);
        }
        eprintln!("scan 220 件: 最悪 {worst:?}");
        assert!(
            worst < std::time::Duration::from_secs(1),
            "目標超過: {worst:?}"
        );
        let checked = std::cell::Cell::new(0);
        let started = std::time::Instant::now();
        let found = scan_until(&dir, "never-skip", &|| {
            checked.set(checked.get() + 1);
            checked.get() > 1
        });
        assert!(found.len() <= 1, "止めた後も調べ続けた: {}", found.len());
        assert!(started.elapsed() < std::time::Duration::from_millis(100));
        let _ = std::fs::remove_dir_all(dir);
    }
}
