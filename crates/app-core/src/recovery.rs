//! 異常終了で残った録音の復旧（基本仕様 16.26.1・16.26.4・16.26.5, AT-002, APP-17）。
//!
//! - 録音ファイル（`.jrn`）は、保存した .vdoc に音声が入ったことを確かめた後で消す（保存の成功後）。
//!   それより前に落ちると残るので、起動時に録音の置き場を調べ、最後の永続化境界まで戻して一覧にする。
//! - 起動時に調べるのは、その時点で置き場にあったファイルだけ（起動後に始めた録音は対象外）。
//! - 復旧は新しいプロジェクトとして開くだけ（録音ファイルはそのまま。保存した後に消す）。
//!   一覧から外す（今回だけ）・利用者が選んだ削除はできるが、自動では消さない。

use messages::tr;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use contract::{CommandResult, CoreEvent, RecoveryView, RejectCode};

use crate::core::{Core, Outcome, reject};
use crate::edit_journal::EditRecovery;
use crate::lock::{self, Owner};
use crate::recognition::AudioTrack;

/// 録音ファイルの拡張子。
pub const JOURNAL_EXTENSION: &str = "jrn";

/// 残っていた録音 1 件。
#[derive(Debug, Clone)]
pub struct Recovery {
    pub id: String,
    pub path: PathBuf,
    /// 検査の結果（戻した範囲）。開けなければ理由。
    pub info: Result<audio::Recovered, String>,
}

/// 復旧の状態（Core が持つ）。
#[derive(Debug, Default)]
pub struct RecoveryState {
    items: Vec<Recovery>,
    /// 残っていた未保存の編集（16.26.3）。
    pub(crate) edits: Vec<crate::edit_journal::EditRecovery>,
    /// 組にできたが音声を開けなかった編集（録音と別々に出し、文字だけでも戻せるようにする）。
    split: Vec<String>,
    /// 最後に記録した（プロジェクト ID, 変更回数）。
    pub(crate) journaled: Option<(domain::Id16, u64)>,
    /// 保存で .vdoc に入り、もう要らなくなった録音ファイル（アクターが消す）。
    released: Option<PathBuf>,
}

/// 録音中（このプロセスが使っている）録音ファイルの占有印。ほかのプロセスの起動時の検査が、
/// 使用中の録音ファイルを切り詰めたり復旧候補にしたりしないようにする。
pub(crate) fn active_marker_path(journal: &Path) -> PathBuf {
    journal.with_extension("active.json")
}

/// 占有印を作る（排他。所有者を書いて `fsync`）。残存印は所有者の死亡を
/// 確認し、世代固有のclaimを取得できた場合に限って回収する。
pub(crate) fn create_active_marker(journal: &Path, owner: &Owner) -> io::Result<PathBuf> {
    if let Some(parent) = journal.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let marker = active_marker_path(journal);
    let body = serde_json::to_vec(owner).map_err(io::Error::other)?;
    for _ in 0..2 {
        match publish_marker(&marker, &body) {
            Ok(()) => return Ok(marker),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                if !reclaim_stale_active_marker(&marker, owner)? {
                    return Err(error);
                }
            }
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "active marker could not be acquired",
    ))
}

/// 占有印を中身ごと一度に公開する（R24-2）。一時ファイルに書いて `fsync` してから、
/// 既にあれば失敗するハードリンクで印の名前を付ける。作りかけ（空・途中）の印が見える
/// 瞬間が無いので、途中で止まっても「読めない印」で録音が永久に使用中扱いにならない。
/// ハードリンクを作れないファイルシステムでは、排他作成して書く（従来の方法）。
fn publish_marker(marker: &Path, body: &[u8]) -> io::Result<()> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let mut name = marker.as_os_str().to_os_string();
    name.push(format!(
        ".{}.{}.tmp",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let temp = PathBuf::from(name);
    let staged = (|| -> io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(body)?;
        file.sync_all()?;
        crate::fault::point("recovery.marker_staged").map_err(io::Error::other)
    })();
    if let Err(error) = staged {
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    if let Err(error) =
        crate::fault::point("recovery.marker_before_publish").map_err(io::Error::other)
    {
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    let linked = std::fs::hard_link(&temp, marker);
    match linked {
        Ok(()) => {
            // At this point the public marker is complete and durable. If the process
            // stops now, recovery must treat it as an owned marker, not a partial file.
            let published =
                crate::fault::point("recovery.marker_published").map_err(io::Error::other);
            let _ = std::fs::remove_file(&temp);
            published
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
            let _ = std::fs::remove_file(&temp);
            Err(error)
        }
        Err(_) => {
            // ハードリンクに対応しない置き場。排他作成して書く。
            let _ = std::fs::remove_file(&temp);
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(marker)?;
            if let Err(error) = file.write_all(body).and_then(|()| file.sync_all()) {
                drop(file);
                let _ = std::fs::remove_file(marker);
                return Err(error);
            }
            crate::fault::point("recovery.marker_fallback_published").map_err(io::Error::other)
        }
    }
}

/// 読めない（空・途中の）占有印は、これより古ければ止まった実行の残りとして回収する。
/// 今の版は中身ごと公開するので読めない印は作らない。古い版が書いている途中の印を
/// 誤って回収しないための猶予。
const UNREADABLE_MARKER_GRACE: std::time::Duration = std::time::Duration::from_secs(60);

fn unreadable_marker_is_stale(marker: &Path) -> bool {
    std::fs::metadata(marker)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|age| age >= UNREADABLE_MARKER_GRACE)
}

fn reclaim_stale_active_marker(marker: &Path, me: &Owner) -> io::Result<bool> {
    let observed = match std::fs::read(marker) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(true),
        Err(error) => return Err(error),
    };
    match serde_json::from_slice::<Owner>(&observed).ok() {
        Some(owner) => {
            if owner.host != me.host || lock::owner_process_alive(&owner) != Some(false) {
                return Ok(false);
            }
        }
        None if unreadable_marker_is_stale(marker) => {}
        None => return Ok(false),
    }

    let mut claim_name = marker.as_os_str().to_os_string();
    claim_name.push(".takeover");
    let claim_path = PathBuf::from(claim_name);
    lock::acquire_claim(&claim_path, me)?;
    let result = (|| -> io::Result<bool> {
        let current = std::fs::read(marker)?;
        if current != observed {
            return Ok(false);
        }
        let stale = match serde_json::from_slice::<Owner>(&current).ok() {
            Some(value) => {
                value.host == me.host && lock::owner_process_alive(&value) == Some(false)
            }
            None => unreadable_marker_is_stale(marker),
        };
        if !stale {
            return Ok(false);
        }
        crate::fault::point("recovery.marker_reclaim").map_err(io::Error::other)?;
        std::fs::remove_file(marker)?;
        Ok(true)
    })();
    lock::release_claim(&claim_path, me);
    result
}

fn remove_active_marker_owned(marker: &Path, owner: &Owner) -> io::Result<()> {
    let current = match std::fs::read(marker) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error),
    };
    if serde_json::from_slice::<Owner>(&current).ok().as_ref() != Some(owner) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "active marker is no longer owned by this process",
        ));
    }
    remove_active_marker(marker)
}

/// 占有印を外す（無ければ何もしない）。
pub(crate) fn remove_active_marker(marker: &Path) -> io::Result<()> {
    crate::fault::point("recovery.marker_remove").map_err(io::Error::other)?;
    match std::fs::remove_file(marker) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// 録音ファイルがほかで使用中か。所有者が動いている・ほかの端末・判断できない
/// （印が読めない・壊れている）ときは使用中として扱い、触らない。
pub(crate) fn recording_is_active(journal: &Path) -> bool {
    let bytes = match std::fs::read(active_marker_path(journal)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return false,
        Err(_) => return true,
    };
    let Ok(owner) = serde_json::from_slice::<Owner>(&bytes) else {
        return !unreadable_marker_is_stale(&active_marker_path(journal));
    };
    if owner.host != lock::host_name() {
        return true;
    }
    !matches!(lock::owner_process_alive(&owner), Some(false))
}

/// 置き場にある録音ファイル（起動時の一覧）。使用中のものは除く。
pub fn journals_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case(JOURNAL_EXTENSION))
                && !recording_is_active(p)
        })
        .collect();
    found.sort();
    found
}

/// 録音先に書けないときの退避先の既定（OS の一時フォルダ。録音先とは別の場所）。
pub fn default_emergency_dir() -> PathBuf {
    std::env::temp_dir().join("desktop-asr-emergency")
}

/// 起動時: 退避した続きを、元の録音ファイル（`recording_dir` にあれば）へ統合する。
/// 統合できたら退避を消す。元が無い・統合できない退避は、単独の録音として返す（消さない）。
pub fn merge_emergency_parts(emergency_dir: &Path, recording_dir: &Path) -> Vec<PathBuf> {
    let mut left = Vec::new();
    for (part, stem, start) in audio::emergency_parts(emergency_dir) {
        let main = recording_dir.join(format!("{stem}.{JOURNAL_EXTENSION}"));
        // 使用中の録音の退避は、その録音のプロセスが統合する。
        if recording_is_active(&main) {
            continue;
        }
        // Claim the main journal with the same exclusive active marker used by
        // recording startup. This serializes recovery against another merger and
        // prevents a new recorder from opening the journal during the merge.
        let owner = Owner::current();
        let Ok(marker) = create_active_marker(&main, &owner) else {
            left.push(part);
            continue;
        };
        let merged = main.is_file()
            && audio::JournalWriter::open_append(&main)
                .and_then(|mut writer| audio::merge_part(&mut writer, &part, start))
                .is_ok()
            && part_is_in_journal(&main, &part, start);
        let removed = merged
            && crate::fault::point("recovery.remove_merged_part").is_ok()
            && std::fs::remove_file(&part).is_ok();
        let _ = remove_active_marker(&marker);
        if !removed {
            // Keep the source part if merge or cleanup did not complete. A retry
            // is safe because merge_part skips frames already present in main.
            left.push(part);
        }
    }
    left
}

/// 統合した退避が録音ファイルに全て入っているかを、開き直した録音ファイルで確かめる
/// （R23-A4: 退避を消す前の検証）。退避の全フレームを録音ファイルの同じ位置と照合し、
/// 足りなければ（照合で何かを書き足す必要があれば）入っていないとみなす。
fn part_is_in_journal(main: &Path, part: &Path, start: u64) -> bool {
    let Ok(mut writer) = audio::JournalWriter::open_append(main) else {
        return false;
    };
    let before = writer.persisted_frames();
    audio::merge_part(&mut writer, part, start).is_ok() && writer.persisted_frames() == before
}

/// 録音ファイルを検査し、壊れた末尾を切り詰める（最後の永続化境界まで戻す）。
pub fn inspect(paths: Vec<PathBuf>) -> Vec<Recovery> {
    paths
        .into_iter()
        .enumerate()
        .map(|(n, path)| {
            // Reacquire the active marker around the destructive tail repair. This
            // closes the scan-to-inspect race with a recorder starting in between.
            let owner = Owner::current();
            let info = match create_active_marker(&path, &owner) {
                Ok(marker) => {
                    let result = audio::recover(&path).map_err(|error| error.to_string());
                    if let Err(error) = remove_active_marker_owned(&marker, &owner) {
                        return Recovery {
                            id: format!("rec-{n}"),
                            path,
                            info: Err(tr!("appRecovery.inspect", error = error)),
                        };
                    }
                    result
                }
                Err(error) => Err(tr!("appRecovery.inspect2", error = error)),
            };
            Recovery {
                id: format!("rec-{n}"),
                path,
                info,
            }
        })
        .collect()
}

fn view(item: &Recovery) -> RecoveryView {
    let path = item.path.to_string_lossy().into_owned();
    match &item.info {
        Ok(info) => RecoveryView {
            id: item.id.clone(),
            kind: Some(contract::RecoveryKind::Recording),
            path,
            project_path: None,
            title: None,
            created_at: (info.created_ms > 0).then(|| iso8601(info.created_ms)),
            sample_rate: info.format.sample_rate,
            channels: info.format.channels,
            frames: info.frames,
            discarded_bytes: info.discarded_bytes,
            problem: (info.frames == 0).then(|| tr!("appRecovery.view").to_owned()),
        },
        Err(problem) => RecoveryView {
            id: item.id.clone(),
            kind: Some(contract::RecoveryKind::Recording),
            path,
            project_path: None,
            title: None,
            created_at: None,
            sample_rate: 0,
            channels: 0,
            frames: 0,
            discarded_bytes: 0,
            problem: Some(problem.clone()),
        },
    }
}

/// 記録に録音ファイルの名前が無い（古い版の）とき、録音の終わりから記録までに許す遅れ。
/// 記録は最大 5 秒ごとなので、その 2 回分。
const LINK_SLACK_MS: u64 = 10_000;

/// 編集の記録と録音ファイルが、同じ録音から来たものか。
///
/// 録音は必ず新しい文書を先頭から始めるので、同じ録音なら時間軸はそのまま合う。
/// サンプルレートが違う・文字が録音の長さを超えるものは組にしない（時刻がずれるため）。
fn same_recording(edit: &EditRecovery, item: &Recovery) -> bool {
    let (Ok(meta), Ok(info)) = (&edit.meta, &item.info) else {
        return false;
    };
    if meta.vdoc_path.is_some()
        || info.frames == 0
        || edit.timeline.sample_rate != info.format.sample_rate
        || edit.timeline.text_end > info.frames
    {
        return false;
    }
    let is_journal = |path: &&PathBuf| {
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(JOURNAL_EXTENSION))
    };
    if let Some(path) = &meta.recording {
        return path.file_name() == item.path.file_name();
    }
    if let Some(audio) = &meta.audio {
        // 録音を止めた後の記録（まだ保存していない音声は録音ファイルから読んでいる）。
        return Some(&audio.path)
            .filter(is_journal)
            .is_some_and(|path| path.file_name() == item.path.file_name());
    }
    // 古い記録: 音声が無いのに時刻つきの文字があるのは録音中の文書だけ。記録した日時が
    // その録音の間なら、同じ録音から来たもの（録音は同時に 1 つしかできない）。
    let length_ms = info.frames.saturating_mul(1000) / u64::from(info.format.sample_rate);
    edit.timeline.text_end > 0
        && info.created_ms > 0
        && iso8601(info.created_ms) <= meta.saved_at
        && meta.saved_at <= iso8601(info.created_ms + length_ms + LINK_SLACK_MS)
}

/// 残った録音の開始・終了時刻。終わりは録音ファイルに最後に書いた時刻（休止していた時間も入る）。
/// 読めない・音声の長さより短いときは、開始時刻に音声の長さを足す。
fn recorded_times(item: &Recovery) -> (Option<String>, Option<String>) {
    let Some(info) = item.info.as_ref().ok().filter(|info| info.created_ms > 0) else {
        return (None, None);
    };
    let start = UNIX_EPOCH + Duration::from_millis(info.created_ms);
    let length = info.frames.saturating_mul(1000) / u64::from(info.format.sample_rate.max(1));
    let written = std::fs::metadata(&item.path).and_then(|m| m.modified());
    let end = (start + Duration::from_millis(length)).max(written.unwrap_or(start));
    let text = crate::project_metadata::local_time;
    (Some(text(start)), Some(text(end)))
}

/// 組にした録音と編集を、1 件として見せる。
fn linked_view(edit: &EditRecovery, item: &Recovery) -> RecoveryView {
    RecoveryView {
        id: edit.id.clone(),
        kind: Some(contract::RecoveryKind::RecordingWithEdits),
        title: edit.meta.as_ref().ok().and_then(|m| m.title.clone()),
        ..view(item)
    }
}

/// UNIX ミリ秒 → ISO 8601（UTC）。
fn iso8601(ms: u64) -> String {
    let secs = ms / 1000;
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rem = secs % 86_400;
    // 1970-01-01 からの日数 → 年月日（Howard Hinnant の civil_from_days）。
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

impl Core {
    pub(crate) fn recoveries_event(&self) -> CoreEvent {
        let state = &self.recovery;
        let linked: Vec<(&EditRecovery, &Recovery)> = state
            .edits
            .iter()
            .filter_map(|edit| Some((edit, self.linked_recording(&edit.id)?)))
            .collect();
        let recordings = state
            .items
            .iter()
            .filter(|item| linked.iter().all(|(_, used)| used.id != item.id))
            .map(view);
        let edits = state.edits.iter().map(|edit| {
            linked
                .iter()
                .find(|(used, _)| used.id == edit.id)
                .map_or_else(
                    || crate::edit_journal::view(edit),
                    |(edit, item)| linked_view(edit, item),
                )
        });
        CoreEvent::RecoveriesChanged {
            recoveries: recordings.chain(edits).collect(),
        }
    }

    /// 編集の記録と同じ録音から来た録音ファイル。無い・決められないときは `None`。
    pub(crate) fn linked_recording(&self, edit_id: &str) -> Option<&Recovery> {
        let state = &self.recovery;
        let edit = state.edits.iter().find(|edit| edit.id == edit_id)?;
        if state.split.iter().any(|id| id == edit_id) {
            return None;
        }
        let mut found = state.items.iter().filter(|item| same_recording(edit, item));
        let item = found.next()?;
        if found.next().is_some() {
            return None;
        }
        // 復旧して保存しないまま落ちると、同じ録音の記録が 2 つになる。新しい方を組にする。
        let saved_at = |edit: &EditRecovery| {
            let meta = edit.meta.as_ref().ok()?;
            Some((meta.saved_at.clone(), meta.seq, edit.id.clone()))
        };
        let newest = state
            .edits
            .iter()
            .filter(|other| same_recording(other, item))
            .max_by_key(|other| saved_at(other))?;
        (newest.id == edit.id).then_some(item)
    }

    /// 組の音声を開けなかった: 録音と編集を別々に出す。
    pub(crate) fn split_recovery(&mut self, edit_id: &str) -> Vec<CoreEvent> {
        self.recovery.split.push(edit_id.to_owned());
        vec![self.recoveries_event()]
    }

    /// 残った録音の欠落の知らせと、履歴に残す説明。
    fn recovered_recording_notes(item: &Recovery) -> (Option<CoreEvent>, String) {
        let path = &item.path;
        // Validate gap metadata against the exact recovered PCM prefix. A sidecar
        // from another generation or a truncated journal must not claim gaps beyond EOF.
        let unreadable = |error: &dyn std::fmt::Display| CoreEvent::Notice {
            level: contract::NoticeLevel::Error,
            code: "recordingGapMetadataUnreadable".into(),
            message: tr!("appRecovery.recoveredRecordingNotes", error = error),
        };
        match &item.info {
            Ok(info) => (
                match audio::read_gaps_within_frames(path, info.frames) {
                    Ok(gaps) => crate::recording::gaps_notice(&gaps, info.format.sample_rate),
                    Err(error) => Some(unreadable(&error)),
                },
                tr!(
                    "appRecovery.recoveredRecordingNotes2",
                    path = path.display(),
                    frames = info.frames,
                    discarded_bytes = info.discarded_bytes
                ),
            ),
            Err(error) => (Some(unreadable(error)), String::new()),
        }
    }

    /// 編集の記録に続けて、組の録音も戻した（[`Core::apply_edit_recovery`] の後）。
    pub(crate) fn linked_recording_applied(&mut self, item: &Recovery) -> Vec<CoreEvent> {
        let (gaps, note) = Self::recovered_recording_notes(item);
        self.project.pending_note = Some(match self.project.pending_note.take() {
            Some(edits) => format!("{edits}\n{note}"),
            None => note,
        });
        self.recovery.items.retain(|r| r.id != item.id);
        let (start, end) = recorded_times(item);
        self.fill_recorded_times(start, end);
        let mut events = vec![self.recoveries_event(), self.project_event()];
        events.extend(gaps);
        events
    }

    /// 起動時の検査の結果。
    pub fn set_recoveries(&mut self, items: Vec<Recovery>) -> Vec<CoreEvent> {
        self.recovery.items = items;
        vec![self.recoveries_event()]
    }

    /// 復旧できる録音ファイルの場所。
    pub fn recovery_path(&self, id: &str) -> Result<PathBuf, CommandResult> {
        let Some(item) = self.recovery.items.iter().find(|r| r.id == id) else {
            return Err(reject(RejectCode::UnknownItem, tr!("appRecovery.recoveryPath")).0);
        };
        match &item.info {
            Ok(info) if info.frames > 0 => Ok(item.path.clone()),
            Ok(_) => Err(reject(RejectCode::InvalidSetting, tr!("appRecovery.recoveryPath2")).0),
            Err(problem) => Err(reject(
                RejectCode::FileAccess,
                tr!("appRecovery.recoveryPath3", problem = problem),
            )
            .0),
        }
    }

    /// 残った録音を新しいプロジェクトとして開く（`track` はアクターが開いた録音ファイル）。
    pub fn apply_recovery(
        &mut self,
        id: &str,
        track: AudioTrack,
        discard_unsaved: bool,
    ) -> Outcome {
        if let Err(rejection) = self.check_project_switch(discard_unsaved) {
            return (rejection, Vec::new());
        }
        let Some(rate) = domain::SampleRate::new(track.sample_rate) else {
            return reject(
                RejectCode::FeatureUnavailable,
                tr!("appRecovery.applyRecovery"),
            );
        };
        // 検査したときの長さと、開いた録音ファイルの長さが合わなければ開かない（S1-005）。
        // 黙って開くと、本文・時間軸と音声の長さがずれたまま編集が始まる。ファイルは残す。
        let inspected = self
            .recovery
            .items
            .iter()
            .find(|recovery| recovery.id == id)
            .and_then(|recovery| recovery.info.as_ref().ok())
            .map(|info| info.frames);
        if let Some(frames) = inspected
            && frames != track.frames
        {
            return reject(
                RejectCode::InvariantViolation,
                tr!(
                    "appRecovery.applyRecovery2",
                    frames = frames,
                    frames2 = track.frames
                ),
            );
        }
        self.set_audio(None);
        self.start_new_project(None);
        let mut events = self.start_new_document(rate);
        self.set_audio(Some(track));
        events.extend(self.audio_snapshot());
        let mut gaps = None;
        if let Some(item) = self.recovery.items.iter().find(|r| r.id == id) {
            let (notice, note) = Self::recovered_recording_notes(item);
            gaps = notice;
            self.project.pending_note = Some(note);
            let (start, end) = recorded_times(item);
            self.fill_recorded_times(start, end);
        }
        // 保存していない（復旧した音声はまだ .vdoc に無い）。
        self.mark_changed();
        self.recovery.items.retain(|r| r.id != id);
        events.extend([
            self.status_event(),
            self.project_event(),
            self.recoveries_event(),
            CoreEvent::Notice {
                level: contract::NoticeLevel::Info,
                code: "recoveryOpened".into(),
                message: tr!("appRecovery.applyRecovery3").into(),
            },
        ]);
        events.extend(gaps);
        (CommandResult::Accepted, events)
    }

    /// 今回は一覧から外す（ファイルは残す）。
    pub fn hide_recovery(&mut self, id: &str) -> Outcome {
        let before = self.recovery.items.len() + self.recovery.edits.len();
        if let Some(recording) = self.linked_recording(id).map(|item| item.id.clone()) {
            self.recovery.items.retain(|r| r.id != recording);
        }
        self.recovery.items.retain(|r| r.id != id);
        self.recovery.edits.retain(|r| r.id != id);
        if self.recovery.items.len() + self.recovery.edits.len() == before {
            return reject(RejectCode::UnknownItem, tr!("appRecovery.recoveryPath"));
        }
        (CommandResult::Accepted, vec![self.recoveries_event()])
    }

    /// 削除できる録音ファイル（今開いている音声のものは消させない）。
    pub fn deletable_recovery(&self, id: &str) -> Result<PathBuf, CommandResult> {
        let Some(item) = self.recovery.items.iter().find(|r| r.id == id) else {
            return Err(reject(RejectCode::UnknownItem, tr!("appRecovery.recoveryPath")).0);
        };
        if self.audio_source().is_some_and(|s| s.path == item.path) {
            return Err(reject(RejectCode::Locked, tr!("appRecovery.deletableRecovery")).0);
        }
        Ok(item.path.clone())
    }

    /// 削除した（アクターがファイルを消した）。
    pub fn recovery_deleted(&mut self, id: &str) -> Vec<CoreEvent> {
        self.recovery.items.retain(|r| r.id != id);
        vec![self.recoveries_event()]
    }

    /// 保存で .vdoc に入った録音ファイル（もう要らない）。
    pub(crate) fn release_journal(&mut self, path: PathBuf) {
        self.recovery.released = Some(path);
    }

    /// アクターが消す録音ファイル。
    pub fn take_released_journal(&mut self) -> Option<PathBuf> {
        self.recovery.released.take()
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    /// 復旧して開いた文書に音声の情報が載る（無いと UI は「音声がありません」になる）。
    #[test]
    fn opened_recovery_sends_its_audio_to_the_ui() {
        let mut core = crate::Core::new(
            domain::TranscriptDocument::empty(domain::SampleRate::new(16_000).unwrap()),
            Vec::new(),
            Box::new(domain::testing::SequentialIdSource::default()),
        );
        let track = crate::AudioTrack {
            source: audio::AudioSource::file("rec.journal"),
            sample_rate: 48_000,
            channels: 2,
            frames: 48_000 * 70,
            asr_samples: None,
        };
        let (result, events) = core.apply_recovery("missing", track, true);
        assert_eq!(result, contract::CommandResult::Accepted);
        let audio = events
            .iter()
            .rev()
            .find_map(|e| match e {
                contract::CoreEvent::DocumentSnapshot { document } => Some(document.audio.clone()),
                _ => None,
            })
            .flatten()
            .expect("復旧した音声");
        assert_eq!(
            (audio.sample_rate, audio.total_samples.0),
            (48_000, 48_000 * 70)
        );
    }

    /// 検査のあとで録音ファイルの長さが変わっていたら、黙って開かない（S1-005）。
    #[test]
    fn recovery_whose_length_changed_since_inspection_is_not_opened() {
        let dir = std::env::temp_dir().join(format!("recovery-len-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("rec.jrn");
        let format = audio::JournalFormat {
            sample_rate: 16_000,
            channels: 1,
        };
        let mut writer = audio::JournalWriter::create(&journal, format, 0).unwrap();
        writer.append(&[0.1; 16]);
        writer.finish().unwrap();
        let mut core = crate::Core::new(
            domain::TranscriptDocument::empty(domain::SampleRate::new(16_000).unwrap()),
            Vec::new(),
            Box::new(domain::testing::SequentialIdSource::default()),
        );
        let found = super::inspect(vec![journal.clone()]);
        let id = found[0].id.clone();
        let _ = core.set_recoveries(found);
        let track = |frames| crate::AudioTrack {
            source: audio::AudioSource::file(&journal),
            sample_rate: 16_000,
            channels: 1,
            frames,
            asr_samples: None,
        };
        let (result, events) = core.apply_recovery(&id, track(32), true);
        assert!(
            matches!(result, contract::CommandResult::Rejected { .. }),
            "{result:?}"
        );
        assert!(events.is_empty(), "文書を切り替えない");
        let (result, _) = core.apply_recovery(&id, track(16), true);
        assert_eq!(result, contract::CommandResult::Accepted);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn startup_scan_skips_recordings_in_use() {
        let dir = std::env::temp_dir().join(format!("active-marker-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("recording-1.jrn");
        std::fs::write(&journal, b"x").unwrap();
        // 動いているプロセス（自分）の印: 使用中として除く。
        let marker = super::create_active_marker(&journal, &crate::lock::Owner::current()).unwrap();
        assert_eq!(super::journals_in(&dir), Vec::<std::path::PathBuf>::new());
        // 二重には作らない。
        assert!(super::create_active_marker(&journal, &crate::lock::Owner::current()).is_err());
        // 壊れた印: 判断できないので触らない。
        std::fs::write(&marker, b"not-json").unwrap();
        assert_eq!(super::journals_in(&dir), Vec::<std::path::PathBuf>::new());
        // 外したら復旧候補に戻る。
        super::remove_active_marker(&marker).unwrap();
        super::remove_active_marker(&marker).unwrap();
        assert_eq!(super::journals_in(&dir), [journal]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn dead_active_marker_is_reclaimed_and_journal_is_inspected() {
        let dir = std::env::temp_dir().join(format!("dead-active-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("recording-dead.jrn");
        let mut writer = audio::JournalWriter::create(
            &journal,
            audio::JournalFormat {
                sample_rate: 16_000,
                channels: 1,
            },
            0,
        )
        .unwrap();
        writer.append(&[0.25; 16]);
        writer.finish().unwrap();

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
        let stale = crate::lock::Owner {
            pid: dead,
            process_start: None,
            instance: "dead-active-owner".into(),
            ..crate::lock::Owner::current()
        };
        let marker = super::active_marker_path(&journal);
        std::fs::write(&marker, serde_json::to_vec(&stale).unwrap()).unwrap();
        // The previous process may also have crashed while holding the marker
        // takeover claim. Its owner identity allows safe one-winner reclamation.
        let mut claim_name = marker.as_os_str().to_os_string();
        claim_name.push(".takeover");
        let stale_claim = crate::lock::Owner {
            pid: dead,
            process_start: None,
            instance: "deadbeef00000001".into(),
            ..crate::lock::Owner::current()
        };
        std::fs::write(
            std::path::PathBuf::from(claim_name),
            serde_json::to_vec(&stale_claim).unwrap(),
        )
        .unwrap();

        let recovered = super::inspect(vec![journal.clone()]);
        assert_eq!(recovered.len(), 1);
        assert!(recovered[0].info.is_ok());
        assert!(!marker.exists());
        assert_eq!(audio::recover(&journal).unwrap().frames, 16);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn separate_process_marker_is_preserved_until_that_process_exits() {
        const CHILD_ENV: &str = "APP_CORE_ACTIVE_MARKER_CHILD";
        if let Some(path) = std::env::var_os(CHILD_ENV) {
            let journal = std::path::PathBuf::from(path);
            let marker =
                super::create_active_marker(&journal, &crate::lock::Owner::current()).unwrap();
            let ready = journal.with_extension("ready");
            std::fs::write(&ready, b"ready").unwrap();
            loop {
                if journal.with_extension("stop").exists() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            super::remove_active_marker(&marker).unwrap();
            return;
        }

        let dir = std::env::temp_dir().join(format!("process-marker-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("recording-process.jrn");
        let mut writer = audio::JournalWriter::create(
            &journal,
            audio::JournalFormat {
                sample_rate: 16_000,
                channels: 1,
            },
            0,
        )
        .unwrap();
        writer.append(&[0.125; 8]);
        writer.finish().unwrap();
        let mut child = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "recovery::tests::separate_process_marker_is_preserved_until_that_process_exits",
                "--nocapture",
            ])
            .env(CHILD_ENV, &journal)
            .spawn()
            .unwrap();
        let ready = journal.with_extension("ready");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !ready.exists() && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            ready.exists(),
            "child process must publish its active marker"
        );
        assert!(super::recording_is_active(&journal));
        assert_eq!(super::journals_in(&dir), Vec::<std::path::PathBuf>::new());
        child.kill().unwrap();
        child.wait().unwrap();

        let recovered = super::inspect(vec![journal.clone()]);
        assert!(recovered[0].info.is_ok());
        assert!(!super::active_marker_path(&journal).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// CODE-10: 複数のプロセスが同じ録音ファイルの占有印を同時に取りに行っても、取れるのは
    /// 1 つだけ。勝ったプロセスが落ちた後は、別のプロセスが回収して検査できる。
    #[test]
    fn processes_racing_for_one_recording_get_exactly_one_marker() {
        const RACE_ENV: &str = "APP_CORE_MARKER_RACE_CHILD";
        let name = "recovery::tests::processes_racing_for_one_recording_get_exactly_one_marker";
        if let Some(path) = std::env::var_os(RACE_ENV) {
            let journal = std::path::PathBuf::from(path);
            let go = journal.with_extension("go");
            while !go.exists() {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let won = super::create_active_marker(&journal, &crate::lock::Owner::current()).is_ok();
            let result = journal.with_extension(format!(
                "{}.{}",
                std::process::id(),
                if won { "won" } else { "lost" }
            ));
            std::fs::write(result, b"").unwrap();
            if won {
                // 印を持ったまま止められる（異常終了）のを待つ。
                loop {
                    std::thread::sleep(std::time::Duration::from_millis(50));
                }
            }
            return;
        }
        let dir = std::env::temp_dir().join(format!("marker-race-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("recording-race.jrn");
        let mut writer = audio::JournalWriter::create(
            &journal,
            audio::JournalFormat {
                sample_rate: 16_000,
                channels: 1,
            },
            0,
        )
        .unwrap();
        writer.append(&[0.25; 8]);
        writer.finish().unwrap();
        let children: Vec<_> = (0..4)
            .map(|_| {
                std::process::Command::new(std::env::current_exe().unwrap())
                    .args(["--exact", name, "--nocapture"])
                    .env(RACE_ENV, &journal)
                    .spawn()
                    .unwrap()
            })
            .collect();
        std::fs::write(journal.with_extension("go"), b"").unwrap();
        let results = || -> Vec<String> {
            std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|n| {
                    std::path::Path::new(n)
                        .extension()
                        .is_some_and(|e| e == "won" || e == "lost")
                })
                .collect()
        };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while results().len() < 4 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let results = results();
        let won = results
            .iter()
            .filter(|n| {
                std::path::Path::new(n)
                    .extension()
                    .is_some_and(|e| e == "won")
            })
            .count();
        // 勝ったプロセスが生きている間は、使用中として触らない。
        assert!(super::recording_is_active(&journal));
        for mut child in children {
            let _ = child.kill();
            let _ = child.wait();
        }
        assert_eq!(results.len(), 4, "{results:?}");
        assert_eq!(won, 1, "占有印を取れたプロセスはちょうど 1 つ: {results:?}");
        // 勝ったプロセスが落ちた後は回収して検査できる。
        let recovered = super::inspect(vec![journal.clone()]);
        assert!(recovered[0].info.is_ok(), "{:?}", recovered[0].info);
        assert_eq!(recovered[0].info.as_ref().unwrap().frames, 8);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn inspect_does_not_modify_journal_when_another_process_owns_marker() {
        let dir = std::env::temp_dir().join(format!("busy-inspect-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("recording-busy.jrn");
        std::fs::write(&journal, b"must-remain-byte-identical").unwrap();
        let marker = super::create_active_marker(&journal, &crate::lock::Owner::current()).unwrap();
        let before = std::fs::read(&journal).unwrap();

        let recovered = super::inspect(vec![journal.clone()]);
        assert!(recovered[0].info.is_err());
        assert_eq!(std::fs::read(&journal).unwrap(), before);
        assert!(marker.exists());
        let _ = super::remove_active_marker(&marker);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn emergency_part_is_merged_into_its_recording_at_startup() {
        let root = std::env::temp_dir().join(format!("emergency-merge-{}", std::process::id()));
        let (rec, emergency) = (root.join("rec"), root.join("emergency"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&rec).unwrap();
        std::fs::create_dir_all(&emergency).unwrap();
        let format = audio::JournalFormat {
            sample_rate: 16_000,
            channels: 1,
        };
        let main = rec.join("recording-1.jrn");
        let mut writer = audio::JournalWriter::create(&main, format, 0).unwrap();
        writer.append(&[0.1; 100]);
        writer.finish().unwrap();
        let part = audio::emergency_part_path(&emergency, &main, 100);
        let mut writer = audio::JournalWriter::create(&part, format, 0).unwrap();
        writer.append(&[0.2; 40]);
        writer.finish().unwrap();
        // 元の無い退避は単独の録音として残す。
        let orphan = audio::emergency_part_path(&emergency, &rec.join("gone.jrn"), 0);
        std::fs::copy(&part, &orphan).unwrap();
        let left = super::merge_emergency_parts(&emergency, &rec);
        assert_eq!(left, [orphan]);
        assert!(!part.exists());
        assert_eq!(audio::recover(&main).unwrap().frames, 140);
        let _ = std::fs::remove_dir_all(&root);
    }

    /// R23-A1/A4: 複数の退避・削除前の停止・内容の違う重複を、元の音声を失わずに扱う。
    #[test]
    fn emergency_parts_merge_in_order_survive_crash_and_keep_conflicts() {
        let root = std::env::temp_dir().join(format!("emergency-multi-{}", std::process::id()));
        let (rec, emergency) = (root.join("rec"), root.join("emergency"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&rec).unwrap();
        std::fs::create_dir_all(&emergency).unwrap();
        let format = audio::JournalFormat {
            sample_rate: 16_000,
            channels: 1,
        };
        let write = |path: &std::path::Path, samples: &[f32]| {
            let mut writer = audio::JournalWriter::create(path, format, 0).unwrap();
            writer.append(samples);
            writer.finish().unwrap();
        };
        let main = rec.join("recording-multi.jrn");
        write(&main, &[0.1; 100]);
        // 2 つの続く退避（名前の順と位置の順を逆にしても、位置の順に統合する）と、
        // 既にある範囲に重なるのに中身が違う退避。
        let first = audio::emergency_part_path(&emergency, &main, 100);
        let second = audio::emergency_part_path(&emergency, &main, 150);
        let conflict = audio::emergency_part_path(&emergency, &main, 50);
        write(&second, &[0.3; 30]);
        write(&first, &[0.2; 50]);
        write(&conflict, &[0.9; 20]);

        // 1 つ目を統合した後、退避を消す前に止まる。
        crate::fault::arm_crash("recovery.remove_merged_part", 1);
        let crashed = std::panic::catch_unwind(|| super::merge_emergency_parts(&emergency, &rec));
        assert!(crashed.is_err());
        // 止まった時点の占有印は（別プロセスの停止なら）古いものとして回収される。ここでは
        // 同じプロセスの試験なので手で外す。
        let _ = std::fs::remove_file(super::active_marker_path(&main));

        let left = super::merge_emergency_parts(&emergency, &rec);
        assert_eq!(
            left,
            std::slice::from_ref(&conflict),
            "内容の違う退避は消さずに残す"
        );
        assert!(!first.exists() && !second.exists());
        let recovered = audio::recover(&main).unwrap();
        assert_eq!(recovered.frames, 180, "二重に入らない");
        let mut reader =
            audio::JournalReader::new(std::io::BufReader::new(std::fs::File::open(&main).unwrap()))
                .unwrap();
        let mut samples = Vec::new();
        while let Some(block) = reader.next_block().unwrap() {
            samples.extend_from_slice(&block);
        }
        let expected: Vec<f32> = [vec![0.1; 100], vec![0.2; 50], vec![0.3; 30]].concat();
        assert_eq!(samples, expected, "元の音声と退避が位置どおりに並ぶ");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// R24-2: 占有印の作成の途中で止まっても、録音ファイルが永久に使用中扱いにならない。
    #[test]
    fn marker_creation_interrupted_never_hides_the_recording() {
        use super::{
            Owner, UNREADABLE_MARKER_GRACE, active_marker_path, create_active_marker,
            recording_is_active, remove_active_marker_owned,
        };
        let dir = std::env::temp_dir().join(format!("marker-crash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("recording-m.jrn");
        std::fs::write(&journal, b"x").unwrap();
        let owner = Owner::current();

        // 中身を書いた後、名前を付ける前に止まる → 印は無い（一時ファイルだけ残る）。
        crate::fault::arm_crash("recovery.marker_staged", 1);
        let crashed = std::panic::catch_unwind(|| create_active_marker(&journal, &owner));
        assert!(crashed.is_err());
        assert!(!active_marker_path(&journal).exists());
        assert!(!recording_is_active(&journal));

        // Before publication, failure leaves no public marker.
        crate::fault::arm("recovery.marker_before_publish", 1);
        assert!(create_active_marker(&journal, &owner).is_err());
        crate::fault::disarm();
        assert!(!active_marker_path(&journal).exists());

        // After the atomic link, a crash leaves a complete owner marker that protects the journal.
        crate::fault::arm_crash("recovery.marker_published", 1);
        let published_crash = std::panic::catch_unwind(|| create_active_marker(&journal, &owner));
        assert!(published_crash.is_err());
        assert!(recording_is_active(&journal));
        let published: Owner =
            serde_json::from_slice(&std::fs::read(active_marker_path(&journal)).unwrap()).unwrap();
        assert_eq!(published, owner);
        remove_active_marker_owned(&active_marker_path(&journal), &owner).unwrap();
        for entry in std::fs::read_dir(&dir).unwrap().flatten() {
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with("recording-m.active.json.")
            {
                let _ = std::fs::remove_file(entry.path());
            }
        }

        // 古い版が残した空の印: 新しいうちは使用中として扱い、古くなれば回収できる。
        let marker = active_marker_path(&journal);
        std::fs::write(&marker, b"").unwrap();
        assert!(recording_is_active(&journal));
        assert!(create_active_marker(&journal, &owner).is_err());
        let old = std::time::SystemTime::now() - UNREADABLE_MARKER_GRACE * 2;
        std::fs::File::options()
            .write(true)
            .open(&marker)
            .unwrap()
            .set_modified(old)
            .unwrap();
        assert!(!recording_is_active(&journal));
        let marker = create_active_marker(&journal, &owner).unwrap();
        assert_eq!(
            serde_json::from_slice::<Owner>(&std::fs::read(&marker).unwrap()).unwrap(),
            owner
        );
        remove_active_marker_owned(&marker, &owner).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn marker_remove_failure_preserves_active_marker() {
        let dir = std::env::temp_dir().join(format!("marker-remove-fault-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("recording.jrn");
        std::fs::write(&journal, b"recording").unwrap();
        let owner = crate::lock::Owner::current();
        let marker = super::create_active_marker(&journal, &owner).unwrap();
        crate::fault::arm("recovery.marker_remove", 1);
        assert!(super::remove_active_marker(&marker).is_err());
        crate::fault::disarm();
        assert!(marker.exists());
        assert!(super::recording_is_active(&journal));
        super::remove_active_marker_owned(&marker, &owner).unwrap();
        assert!(!marker.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn marker_reclaim_failure_preserves_the_stale_marker_for_retry() {
        let dir = std::env::temp_dir().join(format!("marker-reclaim-fault-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("recording.jrn");
        std::fs::write(&journal, b"recording").unwrap();
        let marker = super::active_marker_path(&journal);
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
        let me = crate::lock::Owner::current();
        let stale = crate::lock::Owner {
            pid: dead_pid,
            process_start: Some("dead-process-start".into()),
            instance: "deadc1a1dead0001".into(),
            ..me.clone()
        };
        let bytes = serde_json::to_vec(&stale).unwrap();
        std::fs::write(&marker, &bytes).unwrap();
        crate::fault::arm("recovery.marker_reclaim", 1);
        assert!(super::reclaim_stale_active_marker(&marker, &me).is_err());
        crate::fault::disarm();
        assert_eq!(std::fs::read(&marker).unwrap(), bytes);
        assert!(super::reclaim_stale_active_marker(&marker, &me).unwrap());
        assert!(!marker.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn emergency_merge_respects_active_recording_claim() {
        let root = std::env::temp_dir().join(format!("emergency-claim-{}", std::process::id()));
        let (rec, emergency) = (root.join("rec"), root.join("emergency"));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&rec).unwrap();
        std::fs::create_dir_all(&emergency).unwrap();
        let format = audio::JournalFormat {
            sample_rate: 16_000,
            channels: 1,
        };
        let main = rec.join("recording-claim.jrn");
        let mut writer = audio::JournalWriter::create(&main, format, 0).unwrap();
        writer.append(&[0.1; 10]);
        writer.finish().unwrap();
        let part = audio::emergency_part_path(&emergency, &main, 10);
        let mut writer = audio::JournalWriter::create(&part, format, 0).unwrap();
        writer.append(&[0.2; 5]);
        writer.finish().unwrap();

        let marker = super::create_active_marker(&main, &crate::lock::Owner::current()).unwrap();
        assert_eq!(
            super::merge_emergency_parts(&emergency, &rec),
            Vec::<std::path::PathBuf>::new()
        );
        assert!(
            part.exists(),
            "active recording's emergency part must remain untouched"
        );
        assert_eq!(audio::recover(&main).unwrap().frames, 10);

        super::remove_active_marker(&marker).unwrap();
        assert_eq!(
            super::merge_emergency_parts(&emergency, &rec),
            Vec::<std::path::PathBuf>::new()
        );
        assert!(!part.exists());
        assert_eq!(audio::recover(&main).unwrap().frames, 15);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn iso8601_from_unix_ms() {
        assert_eq!(super::iso8601(0), "1970-01-01T00:00:00Z");
        assert_eq!(super::iso8601(1_765_065_600_000), "2025-12-07T00:00:00Z");
    }

    fn kill_fixture(label: &str) -> (std::path::PathBuf, std::path::PathBuf, std::path::PathBuf) {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "recovery-kill-{label}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        let _ = std::fs::remove_dir_all(&root);
        let (rec, emergency) = (root.join("rec"), root.join("emergency"));
        std::fs::create_dir_all(&rec).unwrap();
        std::fs::create_dir_all(&emergency).unwrap();
        (root, rec, emergency)
    }

    const KILL_TEST: &str = "recovery::tests::killed_processes_never_hide_or_duplicate_recordings";
    const FORMAT: audio::JournalFormat = audio::JournalFormat {
        sample_rate: 16_000,
        channels: 1,
    };

    fn write_journal(path: &std::path::Path, samples: &[f32]) {
        let mut writer = audio::JournalWriter::create(path, FORMAT, 0).unwrap();
        writer.append(samples);
        writer.finish().unwrap();
    }

    /// 録音ファイルの PCM を全て読む（フレームの範囲と中身の照合用）。
    fn samples(path: &std::path::Path) -> Vec<f32> {
        let file = std::fs::File::open(path).unwrap();
        let mut reader = audio::JournalReader::new(std::io::BufReader::new(file)).unwrap();
        let mut all = Vec::new();
        while let Some(block) = reader.next_block().unwrap() {
            all.extend(block);
        }
        all
    }

    fn run_child_scenario() -> bool {
        let Some((scenario, work)) = crate::child_process::scenario() else {
            return false;
        };
        let (rec, emergency) = (work.join("rec"), work.join("emergency"));
        let journal = rec.join("recording-kill.jrn");
        match scenario.as_str() {
            "marker" => {
                let marker =
                    super::create_active_marker(&journal, &crate::lock::Owner::current()).unwrap();
                super::remove_active_marker(&marker).unwrap();
            }
            "merge" => {
                let _ = super::merge_emergency_parts(&emergency, &rec);
            }
            "reclaim" => {
                let marker = super::active_marker_path(&journal);
                let owner = crate::lock::Owner::current();
                assert!(super::reclaim_stale_active_marker(&marker, &owner).unwrap());
            }
            other => panic!("知らない筋書き: {other}"),
        }
        true
    }

    fn marker_kill_matrix() {
        let points = [
            "recovery.marker_staged",
            "recovery.marker_before_publish",
            "recovery.marker_published",
            "recovery.marker_remove",
        ];
        for point in points {
            let (root, rec, _) = kill_fixture("marker");
            let journal = rec.join("recording-kill.jrn");
            write_journal(&journal, &[0.25; 8]);
            let mut child = crate::child_process::spawn(KILL_TEST, "marker", &root, Some(point));
            assert!(child.wait_reached(), "{point}: 子が来ない");
            child.kill();
            assert!(
                !super::recording_is_active(&journal),
                "{point}: 使用中に見える"
            );
            let recovered = super::inspect(vec![journal.clone()]);
            assert_eq!(recovered[0].info.as_ref().unwrap().frames, 8, "{point}");
            let marker = super::create_active_marker(&journal, &crate::lock::Owner::current())
                .unwrap_or_else(|e| panic!("{point}: 印を取り直せない: {e}"));
            super::remove_active_marker(&marker).unwrap();
            let _ = std::fs::remove_dir_all(root);
        }
    }

    fn marker_reclaim_kill_case() {
        let (root, rec, _) = kill_fixture("marker-reclaim");
        let journal = rec.join("recording-kill.jrn");
        write_journal(&journal, &[0.5; 8]);
        let mut dead = std::process::Command::new(if cfg!(windows) { "cmd" } else { "true" })
            .args(if cfg!(windows) {
                &["/C", "exit"][..]
            } else {
                &[][..]
            })
            .spawn()
            .unwrap();
        let dead_pid = dead.id();
        dead.wait().unwrap();
        let me = crate::lock::Owner::current();
        let stale = crate::lock::Owner {
            pid: dead_pid,
            process_start: None,
            instance: "deadc1a1dead0001".into(),
            ..me.clone()
        };
        let marker = super::active_marker_path(&journal);
        let stale_bytes = serde_json::to_vec(&stale).unwrap();
        std::fs::write(&marker, &stale_bytes).unwrap();

        let mut child = crate::child_process::spawn(
            KILL_TEST,
            "reclaim",
            &root,
            Some("recovery.marker_reclaim"),
        );
        assert!(child.wait_reached(), "marker reclaim: 子が来ない");
        let claim = PathBuf::from(format!("{}.takeover", marker.display()));
        assert!(
            claim.is_file(),
            "reclaim claim must be published before pause"
        );
        child.kill();
        assert_eq!(std::fs::read(&marker).unwrap(), stale_bytes);
        assert!(
            claim.is_file(),
            "killed reclaimer leaves its claim for restart"
        );

        let new_owner = crate::lock::Owner::current();
        let published = super::create_active_marker(&journal, &new_owner)
            .unwrap_or_else(|error| panic!("restart cannot reclaim marker: {error}"));
        assert_eq!(published, marker);
        let actual: crate::lock::Owner =
            serde_json::from_slice(&std::fs::read(&marker).unwrap()).unwrap();
        assert_eq!(actual, new_owner);
        assert!(!claim.exists(), "dead takeover claim is reclaimed");
        assert!(!PathBuf::from(format!("{}.pending", claim.display())).exists());
        assert!(PathBuf::from(format!("{}.guard", claim.display())).is_file());
        super::remove_active_marker_owned(&marker, &new_owner).unwrap();
        let _ = std::fs::remove_dir_all(root);
    }

    fn emergency_merge_kill_matrix() {
        let points = [
            "recovery.marker_published",
            "recovery.remove_merged_part",
            "recovery.marker_remove",
        ];
        let head: Vec<f32> = (0..100u16).map(|i| f32::from(i) / 1000.0).collect();
        let tail: Vec<f32> = (100..160u16).map(|i| f32::from(i) / 1000.0).collect();
        for point in points {
            let (root, rec, emergency) = kill_fixture("merge");
            let journal = rec.join("recording-kill.jrn");
            write_journal(&journal, &head);
            let part = audio::emergency_part_path(&emergency, &journal, 100);
            write_journal(&part, &tail);
            let mut child = crate::child_process::spawn(KILL_TEST, "merge", &root, Some(point));
            assert!(child.wait_reached(), "{point}: 子が来ない");
            child.kill();
            let in_main = samples(&journal);
            assert!(
                part.exists() || in_main.len() == 160,
                "{point}: 退避を消したのに録音ファイルに入っていない"
            );
            let left = super::merge_emergency_parts(&emergency, &rec);
            assert!(left.is_empty(), "{point}: 残った退避 {left:?}");
            assert!(!part.exists(), "{point}: 統合済みの退避が消えない");
            let all = samples(&journal);
            let expected: Vec<f32> = head.iter().chain(&tail).copied().collect();
            assert_eq!(all, expected, "{point}: 欠落・重複・順序の逆転");
            assert!(!super::recording_is_active(&journal));
            let _ = std::fs::remove_dir_all(root);
        }
    }

    /// CODE-20: 占有印の公開・回収・削除と、退避の統合の各段で子プロセスを OS に強制終了
    /// させても、録音が永久に使用中に見えたり、退避の音声が失われ・重複したりしない。
    #[test]
    fn killed_processes_never_hide_or_duplicate_recordings() {
        if run_child_scenario() {
            return;
        }
        marker_kill_matrix();
        marker_reclaim_kill_case();
        emergency_merge_kill_matrix();
    }
}
