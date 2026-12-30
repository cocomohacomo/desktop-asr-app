//! プロジェクトのバックアップと、残った保存の一時ファイル（10.3・16.5・16.19.14・16.26.4, AT-012, AT-015）。
//!
//! - 置き場（`vdoc::BackupStore`）とファイルの読み書きはアクターが持ち、ここは受け付けの判断と状態だけ。
//! - 自動バックアップは保存と独立した周期（既定 30 分、10〜60 分の 10 分単位）。開いている .vdoc
//!   （保存済みの中身）を複製する。前回から変わっていなければ作らない。アプリ終了時にも作る。
//! - 作成は別スレッド。保存中でも作れる（置き換えの前に開いたファイルを読み続けるので、
//!   複製は前の版か新しい版のどちらかで、混ざらない）。
//! - 残った一時ファイルは起動時に検査して一覧にする。回収・削除は利用者の操作だけで行う。

use messages::tr;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use contract::{
    BackupView, BackupsView, CommandResult, CoreEvent, LeftoverView, NoticeLevel, RejectCode,
};
use domain::Id16;
use vdoc::{BackupInfo, BackupOutcome, VdocError};

use crate::core::Core;

/// 自動バックアップの既定の周期（分, 16.19.14）。
pub const DEFAULT_BACKUP_MINUTES: u32 = 30;
/// バックアップの周期と、自動保存の間隔に選べる範囲（分）。どちらも [`MINUTES_STEP`] 分単位。
pub const BACKUP_RANGE: std::ops::RangeInclusive<u32> = 10..=60;
pub const AUTOSAVE_RANGE: std::ops::RangeInclusive<u32> = 10..=120;
pub const MINUTES_STEP: u32 = 10;

/// 設定できる周期（分）。
pub fn valid_backup_minutes(minutes: u32) -> bool {
    BACKUP_RANGE.contains(&minutes) && minutes % MINUTES_STEP == 0
}

fn rejected(code: RejectCode, message: impl Into<String>) -> CommandResult {
    CommandResult::rejected(code, message)
}

/// バックアップの状態。
#[derive(Debug, Clone)]
pub struct BackupState {
    /// 置き場を使えない理由（`None` なら使える）。用意する前は「未設定」。
    unavailable: Option<String>,
    pub(crate) interval_minutes: u32,
    /// 作成中（利用者の指示なら `true`）。
    running: Option<bool>,
    /// 開いているプロジェクトの世代。
    items: Vec<BackupInfo>,
    /// 前回の自動バックアップの判断の時刻（周期の起点）。
    last_attempt: Instant,
    /// 自動保存の間隔（分）。無ければしない（10.2）。
    pub(crate) autosave_minutes: Option<u32>,
    /// 前回の保存（自動・手動）の時刻（自動保存の起点）。
    pub(crate) last_save: Instant,
}

impl Default for BackupState {
    fn default() -> Self {
        Self {
            unavailable: Some(tr!("appBackup.default").into()),
            interval_minutes: DEFAULT_BACKUP_MINUTES,
            running: None,
            items: Vec::new(),
            last_attempt: Instant::now(),
            autosave_minutes: None,
            last_save: Instant::now(),
        }
    }
}

impl BackupState {
    pub fn items(&self) -> &[BackupInfo] {
        &self.items
    }

    pub fn is_running(&self) -> bool {
        self.running.is_some()
    }

    /// 自動のバックアップを作っている（利用者の指示ではない）。
    pub fn is_automatic(&self) -> bool {
        self.running == Some(false)
    }

    pub fn interval(&self) -> Duration {
        Duration::from_secs(u64::from(self.interval_minutes) * 60)
    }
}

/// 自動保存の間隔として受け付ける値（10〜120 分の 10 分単位）。
pub fn valid_autosave_minutes(minutes: u32) -> bool {
    AUTOSAVE_RANGE.contains(&minutes) && minutes % MINUTES_STEP == 0
}

/// 残った保存の一時ファイル。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Leftover {
    pub id: String,
    pub temp: PathBuf,
    /// 保存しようとしていた .vdoc。
    pub target: PathBuf,
    /// 検査に通らなかった理由（通れば `None`）。
    pub problem: Option<String>,
    pub updated_at: Option<String>,
}

impl Core {
    pub fn backup_state(&self) -> &BackupState {
        &self.backups
    }

    pub(crate) fn backups_event(&self) -> CoreEvent {
        let b = &self.backups;
        CoreEvent::BackupsChanged {
            backups: BackupsView {
                available: b.unavailable.is_none(),
                reason: b.unavailable.clone(),
                interval_minutes: b.interval_minutes,
                autosave_minutes: b.autosave_minutes,
                running: b.running.is_some(),
                items: b
                    .items
                    .iter()
                    .map(|i| BackupView {
                        id: i.id.clone(),
                        created_at: i.created_at.clone(),
                        generation: i.generation,
                        size: i.size,
                        source: i.source.clone(),
                    })
                    .collect(),
            },
        }
    }

    /// 置き場を用意できた・できなかった。
    pub fn set_backup_store(&mut self, result: Result<(), String>) -> Vec<CoreEvent> {
        let mut events = Vec::new();
        if let Err(reason) = &result {
            events.push(CoreEvent::Notice {
                level: NoticeLevel::Warning,
                code: "backupUnavailable".into(),
                message: tr!("appBackup.setBackupStore", reason = reason),
            });
        }
        self.backups.unavailable = result.err();
        self.backups.last_attempt = Instant::now();
        events.push(self.backups_event());
        events
    }

    /// 開いているプロジェクトの世代を差し替える（アクターが置き場から読んだもの）。
    pub fn set_backup_items(&mut self, items: Vec<BackupInfo>) -> Option<CoreEvent> {
        (self.backups.items != items).then(|| {
            self.backups.items = items;
            self.backups_event()
        })
    }

    pub fn set_backup_interval(&mut self, minutes: u32) -> (CommandResult, Vec<CoreEvent>) {
        if !valid_backup_minutes(minutes) {
            return (
                rejected(
                    RejectCode::InvalidSetting,
                    tr!(
                        "appBackup.setBackupInterval",
                        min = BACKUP_RANGE.start(),
                        max = BACKUP_RANGE.end(),
                        step = MINUTES_STEP
                    ),
                ),
                Vec::new(),
            );
        }
        self.backups.interval_minutes = minutes;
        let mut events = vec![self.backups_event()];
        events.extend(self.persist_setting(crate::settings::BACKUP_MINUTES, &minutes));
        (CommandResult::Accepted, events)
    }

    pub fn set_autosave_interval(
        &mut self,
        minutes: Option<u32>,
    ) -> (CommandResult, Vec<CoreEvent>) {
        if minutes.is_some_and(|m| !valid_autosave_minutes(m)) {
            return (
                rejected(
                    RejectCode::InvalidSetting,
                    tr!(
                        "appBackup.setAutosaveInterval",
                        min = AUTOSAVE_RANGE.start(),
                        max = AUTOSAVE_RANGE.end(),
                        step = MINUTES_STEP
                    ),
                ),
                Vec::new(),
            );
        }
        if self.backups.autosave_minutes.is_none() {
            // 有効にしたときから数える。
            self.backups.last_save = Instant::now();
        }
        self.backups.autosave_minutes = minutes;
        let mut events = vec![self.backups_event()];
        events
            .extend(self.persist_setting(crate::settings::AUTOSAVE_MINUTES, &minutes.unwrap_or(0)));
        (CommandResult::Accepted, events)
    }

    /// 自動保存の時期か（保存先があり、変更があり、保存中でない）。
    pub fn autosave_due(&self, now: Instant) -> bool {
        let Some(minutes) = self.backups.autosave_minutes else {
            return false;
        };
        self.project.path().is_some()
            && self.project.is_dirty()
            && !self.project.is_saving()
            // 切り取った音声は戻せないので、利用者が保存するまで待つ（編集は記録に残る）。
            && self.trim.is_none()
            && now.saturating_duration_since(self.backups.last_save)
                >= Duration::from_secs(u64::from(minutes) * 60)
    }

    /// バックアップを始めてよいか。よければ作成中にして、複製元とプロジェクトIDを返す。
    pub fn begin_backup(&mut self, manual: bool) -> Result<(PathBuf, Id16), CommandResult> {
        if let Some(reason) = &self.backups.unavailable {
            return Err(rejected(RejectCode::FeatureUnavailable, reason.clone()));
        }
        if self.backups.running.is_some() {
            return Err(rejected(RejectCode::Locked, tr!("appBackup.beginBackup")));
        }
        let Some(path) = self.project.path() else {
            return Err(rejected(
                RejectCode::SaveLocationRequired,
                tr!("appBackup.beginBackup2"),
            ));
        };
        let path = path.to_path_buf();
        self.backups.running = Some(manual);
        self.backups.last_attempt = Instant::now();
        Ok((path, self.project.project_id()))
    }

    /// 自動バックアップの時期か（周期が過ぎ、保存済みのファイルがあり、作成中でない）。
    pub fn backup_due(&self, now: Instant) -> bool {
        let b = &self.backups;
        b.unavailable.is_none()
            && b.running.is_none()
            && self.project.path().is_some()
            && now.saturating_duration_since(b.last_attempt) >= b.interval()
    }

    /// 保存のために自動バックアップを止めた（後で作り直すので知らせない）。
    pub fn backup_stopped(&mut self, items: Vec<BackupInfo>) -> Vec<CoreEvent> {
        self.backups.running = None;
        self.backups.items = items;
        vec![self.backups_event()]
    }

    /// バックアップが終わった。`items` は終わった後の世代。
    pub fn backup_finished(
        &mut self,
        result: &Result<BackupOutcome, VdocError>,
        items: Vec<BackupInfo>,
    ) -> Vec<CoreEvent> {
        let manual = self.backups.running.take().unwrap_or(false);
        self.backups.items = items;
        let mut events = vec![self.backups_event()];
        let notice = |level, code: &str, message: String| CoreEvent::Notice {
            level,
            code: code.into(),
            message,
        };
        match result {
            Ok(BackupOutcome::Created { made_room, .. }) if !made_room.is_empty() => {
                events.push(notice(
                    NoticeLevel::Warning,
                    "backupMadeRoom",
                    tr!("appBackup.backupFinished", count = made_room.len()),
                ));
            }
            Ok(BackupOutcome::Created { .. }) if manual => {
                events.push(notice(
                    NoticeLevel::Info,
                    "backupCreated",
                    tr!("appBackup.backupFinished2").into(),
                ));
            }
            Ok(BackupOutcome::Unchanged(_)) if manual => {
                events.push(notice(
                    NoticeLevel::Info,
                    "backupUnchanged",
                    tr!("appBackup.backupFinished3").into(),
                ));
            }
            Ok(_) => {}
            Err(error) => events.push(notice(
                NoticeLevel::Error,
                "backupFailed",
                tr!(
                    "appBackup.backupFinished5",
                    message = error.message,
                    value = if error.kind == vdoc::VdocErrorKind::Io {
                        tr!("appBackup.backupFinished4")
                    } else {
                        ""
                    }
                ),
            )),
        }
        events
    }

    /// 復元するバックアップを確かめる。
    pub fn check_backup_restore(
        &self,
        backup_id: &str,
        path: Option<&str>,
        discard_unsaved: bool,
    ) -> Result<(BackupInfo, PathBuf), CommandResult> {
        if let Some(reason) = &self.backups.unavailable {
            return Err(rejected(RejectCode::FeatureUnavailable, reason.clone()));
        }
        self.check_project_switch(discard_unsaved)?;
        let Some(info) = self.backups.items.iter().find(|i| i.id == backup_id) else {
            return Err(rejected(
                RejectCode::UnknownItem,
                tr!("appBackup.checkBackupRestore"),
            ));
        };
        let target = match path {
            Some(p) if !p.trim().is_empty() => PathBuf::from(p),
            Some(_) => {
                return Err(rejected(
                    RejectCode::SaveLocationRequired,
                    tr!("appBackup.checkBackupRestore2"),
                ));
            }
            None => PathBuf::from(&info.source),
        };
        Ok((info.clone(), target))
    }

    // ---- 残った保存の一時ファイル

    pub(crate) fn leftovers_event(&self) -> CoreEvent {
        CoreEvent::LeftoversChanged {
            leftovers: self
                .leftovers
                .iter()
                .map(|l| LeftoverView {
                    id: l.id.clone(),
                    path: l.temp.display().to_string(),
                    target: l.target.display().to_string(),
                    verified: l.problem.is_none(),
                    problem: l.problem.clone(),
                    updated_at: l.updated_at.clone(),
                })
                .collect(),
        }
    }

    pub fn leftovers(&self) -> &[Leftover] {
        &self.leftovers
    }

    /// 起動時の検査の結果。
    pub fn set_leftovers(&mut self, leftovers: Vec<Leftover>) -> Vec<CoreEvent> {
        let mut events = Vec::new();
        if !leftovers.is_empty() {
            events.push(CoreEvent::Notice {
                level: NoticeLevel::Warning,
                code: "leftoversFound".into(),
                message: tr!("appBackup.setLeftovers", count = leftovers.len()),
            });
        }
        self.leftovers = leftovers;
        events.push(self.leftovers_event());
        events
    }

    pub fn find_leftover(&self, id: &str) -> Result<Leftover, CommandResult> {
        self.leftovers
            .iter()
            .find(|l| l.id == id)
            .cloned()
            .ok_or_else(|| rejected(RejectCode::UnknownItem, tr!("appBackup.findLeftover")))
    }

    /// 回収・削除した。
    pub fn leftover_done(&mut self, id: &str) -> CoreEvent {
        self.leftovers.retain(|l| l.id != id);
        self.leftovers_event()
    }
}
