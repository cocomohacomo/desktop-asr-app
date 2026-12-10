//! アプリ管理 DB のバックアップの作成・復元（ファイルとスレッド, [`crate::db_backup`]）。

use std::path::Path;
use std::sync::Arc;
use std::thread;

use contract::{CommandResult, CoreEvent, NoticeLevel, RejectCode};

use super::{Actor, Message};
use crate::db_backup::{
    DB_BACKUP_INTERVAL, DbBackupInfo, DbBackups, InterruptedRestore, Sealer,
    finish_interrupted_restore, losses,
};

type Outcome = (CommandResult, Vec<CoreEvent>);

/// DB のバックアップの置き場（アプリ管理領域の中）。
const APP_DB_BACKUP_DIR: &str = "backups/app-db";

fn notice(level: NoticeLevel, code: &str, message: String) -> CoreEvent {
    CoreEvent::Notice {
        level,
        code: code.into(),
        message,
    }
}

fn rejected(code: RejectCode, message: impl Into<String>) -> Outcome {
    (CommandResult::rejected(code, message), Vec::new())
}

/// アクターが持つ DB のバックアップの状態。
#[derive(Debug, Default)]
pub(super) struct AppDb {
    backups: Option<DbBackups>,
    path: Option<std::path::PathBuf>,
    unavailable: Option<String>,
    working: bool,
}

impl Actor {
    fn app_db_changed(&mut self) -> Option<CoreEvent> {
        let items = self
            .app_db
            .backups
            .as_ref()
            .map_or_else(Vec::new, DbBackups::list);
        self.core
            .set_app_db(self.app_db.unavailable.clone(), self.app_db.working, &items)
    }

    /// アプリ管理 DB を開く。壊れていて有効なバックアップがあれば、壊れたファイルを残して
    /// 新しい世代から復元する。古ければ起動時のバックアップを作る。
    pub(super) fn open_app_db(
        &mut self,
        data_dir: &Path,
        db: &Path,
        sealer: Option<Arc<dyn Sealer>>,
    ) -> Vec<CoreEvent> {
        self.app_db.path = Some(db.to_owned());
        match sealer {
            Some(sealer) => match DbBackups::open(&data_dir.join(APP_DB_BACKUP_DIR), sealer) {
                Ok(backups) => self.app_db.backups = Some(backups),
                Err(reason) => self.app_db.unavailable = Some(reason),
            },
            None => {
                self.app_db.unavailable = Some(
                    "この環境ではバックアップを暗号化できないため、設定・辞書のバックアップを作りません。"
                        .into(),
                );
            }
        }
        let mut events = Vec::new();
        // 前回、DB の置き換え（復元）の途中で止まっていたら、開く前に揃える。揃えられなければ
        // DB を開かない（無い DB を空で作り直して、退避した元の DB を見失わないため）。
        match finish_interrupted_restore(&data_dir.join(APP_DB_BACKUP_DIR)) {
            Ok(InterruptedRestore::None) => {}
            Ok(InterruptedRestore::Completed { aside }) => events.push(notice(
                NoticeLevel::Warning,
                "appDbRestoreFinished",
                format!(
                    "前回、設定・辞書の復元の途中で終了していましたが、復元は終わっていました。\
                     戻す前のデータベースは {} に残しています。",
                    aside.display()
                ),
            )),
            Ok(InterruptedRestore::RolledBack) => events.push(notice(
                NoticeLevel::Warning,
                "appDbRestoreRolledBack",
                "前回、設定・辞書の復元の途中で終了したため、復元する前のデータベースに戻しました。"
                    .into(),
            )),
            Err(reason) => {
                events.push(notice(NoticeLevel::Error, "appDbRestoreStuck", reason.clone()));
                self.app_db.unavailable = Some(reason);
                events.extend(self.app_db_changed());
                return events;
            }
        }
        if db.exists()
            && matches!(store::Store::open(db), Err(store::StoreError::Corrupt(_)))
            && let Some(backups) = self.app_db.backups.clone()
        {
            events.extend(Self::recover_app_db(&backups, db));
        }
        events.extend(self.core.attach_settings(db));
        if self
            .app_db
            .backups
            .as_ref()
            .is_some_and(|b| b.due(DB_BACKUP_INTERVAL))
            && self.core.settings_attached()
        {
            events.extend(self.start_app_db_backup(false).1);
        }
        events.extend(self.app_db_changed());
        events
    }

    /// 壊れた DB を新しい有効な世代から戻す（読めない世代は飛ばす）。
    fn recover_app_db(backups: &DbBackups, db: &Path) -> Vec<CoreEvent> {
        let scratch = backups.scratch("recover");
        let mut problems = Vec::new();
        for info in backups.list() {
            match backups.extract(&info.id, &scratch) {
                Ok(_) => match backups.replace(db, &scratch, "corrupt") {
                    Ok(aside) => {
                        return vec![notice(
                            NoticeLevel::Warning,
                            "appDbRecovered",
                            format!(
                                "設定・辞書のデータベースが壊れていたため、{} のバックアップから復元しました。\
                                 それより後の設定・辞書の変更は失われています。壊れたファイルは {} に残しています。",
                                info.created_at,
                                aside.display()
                            ),
                        )];
                    }
                    Err(e) => {
                        problems.push(e);
                        break;
                    }
                },
                Err(e) => problems.push(format!("{}: {e}", info.created_at)),
            }
        }
        if problems.is_empty() {
            return Vec::new();
        }
        vec![notice(
            NoticeLevel::Error,
            "appDbRecoveryFailed",
            format!(
                "壊れた設定・辞書のデータベースをバックアップから戻せません: {}",
                problems.join(" / ")
            ),
        )]
    }

    /// バックアップを別スレッドで作る。
    pub(super) fn start_app_db_backup(&mut self, manual: bool) -> Outcome {
        if let Some(reason) = &self.app_db.unavailable {
            return rejected(RejectCode::FeatureUnavailable, reason.clone());
        }
        let (Some(backups), Some(db)) = (self.app_db.backups.clone(), self.app_db.path.clone())
        else {
            return rejected(
                RejectCode::FeatureUnavailable,
                "アプリ管理領域が設定されていません。",
            );
        };
        if !self.core.settings_attached() {
            return rejected(
                RejectCode::FeatureUnavailable,
                "設定・辞書のデータベースを開けていないため、バックアップを作れません。",
            );
        }
        if self.app_db.working {
            return (CommandResult::Accepted, Vec::new());
        }
        self.app_db.working = true;
        self.core.settings.db_written = false;
        let sender = self.sender.clone();
        let spawned = thread::Builder::new()
            .name("app-db-backup".into())
            .spawn(move || {
                let result = backups.create(&db);
                let _ = sender.send(Message::AppDbBackedUp(Box::new(result), manual));
            });
        if let Err(e) = spawned {
            self.app_db.working = false;
            return rejected(
                RejectCode::FileAccess,
                format!("バックアップを始められません: {e}"),
            );
        }
        (
            CommandResult::Accepted,
            self.app_db_changed().into_iter().collect(),
        )
    }

    pub(super) fn app_db_backup_finished(
        &mut self,
        result: &Result<DbBackupInfo, String>,
        manual: bool,
    ) -> Vec<CoreEvent> {
        self.app_db.working = false;
        let mut events: Vec<CoreEvent> = self.app_db_changed().into_iter().collect();
        match result {
            Ok(info) if manual => events.push(notice(
                NoticeLevel::Info,
                "appDbBackedUp",
                format!("設定・辞書をバックアップしました（{}）。", info.created_at),
            )),
            Ok(_) => {}
            Err(reason) => {
                // 次の終了時・周期で作り直す。
                self.core.settings.db_written = true;
                events.push(notice(
                    NoticeLevel::Warning,
                    "appDbBackupFailed",
                    format!("設定・辞書のバックアップを作れません: {reason}"),
                ));
            }
        }
        events
    }

    /// 周期の合図: 1 日たっていれば作る。
    pub(super) fn app_db_tick(&mut self) -> Vec<CoreEvent> {
        if !self.app_db.working
            && self.core.settings_attached()
            && self
                .app_db
                .backups
                .as_ref()
                .is_some_and(|b| b.due(DB_BACKUP_INTERVAL))
        {
            self.start_app_db_backup(false).1
        } else {
            Vec::new()
        }
    }

    /// 終了時: 設定・辞書が変わっていれば作る（作成中なら待たない）。
    pub(super) fn app_db_backup_on_exit(&mut self) {
        if self.app_db.working || !self.core.settings.db_written || !self.core.settings_attached() {
            return;
        }
        if let (Some(backups), Some(db)) = (&self.app_db.backups, &self.app_db.path)
            && let Err(e) = backups.create(db)
        {
            eprintln!("desktop-asr: 終了時の設定・辞書のバックアップを作れません: {e}");
        }
    }

    /// `RestoreAppDb`。
    pub(super) fn restore_app_db(&mut self, id: &str) -> Outcome {
        let (Some(backups), Some(db)) = (self.app_db.backups.clone(), self.app_db.path.clone())
        else {
            return rejected(
                RejectCode::FeatureUnavailable,
                self.app_db
                    .unavailable
                    .clone()
                    .unwrap_or_else(|| "アプリ管理領域が設定されていません。".into()),
            );
        };
        if self.app_db.working {
            return rejected(
                RejectCode::Locked,
                "バックアップの作成中です。終わってから戻してください。",
            );
        }
        let Some(info) = backups.list().into_iter().find(|b| b.id == id) else {
            return rejected(
                RejectCode::UnknownItem,
                "そのバックアップはありません。一覧を読み直してください。",
            );
        };
        let scratch = backups.scratch("restore");
        let restored = match backups.extract(id, &scratch) {
            Ok(summary) => summary,
            Err(e) => return rejected(RejectCode::FileAccess, e),
        };
        let current = self.core.release_settings_store();
        let aside = match backups.replace(&db, &scratch, "before-restore") {
            Ok(aside) => aside,
            Err(e) => {
                let mut events = self.core.attach_settings(&db);
                events.push(notice(NoticeLevel::Error, "appDbRestoreFailed", e.clone()));
                return (CommandResult::rejected(RejectCode::FileAccess, e), events);
            }
        };
        let mut events = self.core.attach_settings(&db);
        let lost = current
            .as_ref()
            .map(|c| losses(c, &restored))
            .unwrap_or_default();
        let mut message = format!(
            "設定・辞書を {} のバックアップへ戻しました。戻す前のデータベースは {} に残しています。",
            info.created_at,
            aside.display()
        );
        if !lost.is_empty() {
            message.push_str("失われたもの: ");
            message.push_str(&lost.join("、"));
            message.push('。');
        }
        events.push(notice(
            if lost.is_empty() {
                NoticeLevel::Info
            } else {
                NoticeLevel::Warning
            },
            "appDbRestored",
            message,
        ));
        events.extend(self.app_db_changed());
        (CommandResult::Accepted, events)
    }
}
