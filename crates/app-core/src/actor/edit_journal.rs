//! 未保存の編集のリカバリジャーナルを書く・片付ける・戻す（16.26.3, ADR-0009）。

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use contract::{CommandResult, CoreEvent, RejectCode};

use super::{Actor, Message};
use crate::edit_journal::{self as journal, EditRestore};

/// 記録の間隔（最大 5 秒, 16.26.3）。
pub(super) const JOURNAL_TICK: Duration = Duration::from_secs(5);
/// 記録の置き場（アプリ管理領域の中）。
const JOURNAL_DIR: &str = "recovery";

/// 記録の状態（アクターが持つ）。
#[derive(Debug, Default)]
pub(super) struct JournalState {
    pub(super) dir: Option<PathBuf>,
    /// 今の実行が書いた記録。
    written: Option<PathBuf>,
    writer: Option<thread::JoinHandle<()>>,
    writing_key: Option<(domain::Id16, u64)>,
    writing_path: Option<PathBuf>,
    retry_key: Option<(domain::Id16, u64)>,
    retry_after: Option<Instant>,
    /// 復旧に使った記録（復旧したものを保存したら片付ける）。
    applied: Vec<PathBuf>,
}

impl Actor {
    /// 置き場を用意し、残っていた記録を調べ、周期の合図を始める。
    pub(super) fn attach_edit_journal(&mut self, data_dir: Option<&Path>, every: Option<Duration>) {
        let Some(data_dir) = data_dir else {
            return;
        };
        let dir = data_dir.join(JOURNAL_DIR);
        if let Err(e) = std::fs::create_dir_all(&dir) {
            eprintln!("desktop-asr: 編集の記録の置き場を作れません: {e}");
            return;
        }
        self.journal.dir = Some(dir.clone());
        let (sender, skip) = (self.sender.clone(), self.lock_owner.instance.clone());
        let spawned = thread::Builder::new()
            .name("edit-recovery-scan".into())
            .spawn(move || {
                let found = journal::scan(&dir, &skip);
                if !found.is_empty() {
                    let _ = sender.send(Message::EditRecoveries(found));
                }
            });
        if let Err(e) = spawned {
            eprintln!("desktop-asr: 残った編集の検査を起動できません: {e}");
        }
        let (sender, every) = (self.sender.clone(), every.unwrap_or(JOURNAL_TICK));
        let spawned = thread::Builder::new()
            .name("edit-journal-timer".into())
            .spawn(move || {
                loop {
                    thread::sleep(every);
                    if sender.send(Message::JournalTick).is_err() {
                        break;
                    }
                }
            });
        if let Err(e) = spawned {
            eprintln!("desktop-asr: 編集の記録の合図を起動できません: {e}");
        }
    }

    /// 今のプロジェクトの記録の場所。
    fn journal_file(&self, project: domain::Id16) -> Option<PathBuf> {
        let dir = self.journal.dir.as_ref()?;
        Some(dir.join(format!("{}-{project}.vdoc", self.lock_owner.instance)))
    }

    /// 要らなくなった記録を消し、要るなら書き始める。
    pub(super) fn journal_tick(&mut self) {
        if self.journal.writer.is_some() {
            return;
        }
        let dirty = self.core.dirty_project();
        if self
            .journal
            .retry_key
            .is_some_and(|(project, _)| Some(project) != dirty)
        {
            self.journal.retry_key = None;
            self.journal.retry_after = None;
        }
        if self
            .journal
            .retry_after
            .is_some_and(|retry_after| Instant::now() < retry_after)
        {
            return;
        }
        let current = dirty.and_then(|id| self.journal_file(id));
        if let Some(written) = self.journal.written.take() {
            if Some(&written) == current.as_ref() {
                self.journal.written = Some(written);
            } else if let Err(e) = journal::remove(&written) {
                eprintln!("desktop-asr: 編集の記録を片付けられません: {e}");
            }
        }
        let Some(path) = current else {
            return;
        };
        if !self.core.edit_journal_due() {
            return;
        }
        let job = self.core.begin_edit_journal();
        let key = job.key;
        let worker_path = path.clone();
        let sender = self.sender.clone();
        let spawned = thread::Builder::new()
            .name("edit-journal".into())
            .spawn(move || {
                // panic しても完了通知を必ず返し、アクターの writer 状態を固着させない。
                let result = catch_unwind(AssertUnwindSafe(|| journal::write(&worker_path, &job)))
                    .unwrap_or_else(|_| Err("編集の記録スレッドが異常終了しました。".into()));
                let _ = sender.send(Message::EditJournaled(key, worker_path, result));
            });
        match spawned {
            Ok(worker) => {
                self.journal.writer = Some(worker);
                self.journal.writing_key = Some(key);
                self.journal.writing_path = Some(path);
            }
            Err(e) => {
                self.core.edit_journal_failed(key);
                self.journal.retry_key = Some(key);
                self.journal.retry_after = Some(Instant::now() + JOURNAL_TICK);
                eprintln!("desktop-asr: 編集の記録を起動できません: {e}");
            }
        }
    }

    /// 書き終えた。
    pub(super) fn edit_journaled(
        &mut self,
        key: (domain::Id16, u64),
        path: PathBuf,
        result: Result<(), String>,
    ) {
        if let Some(worker) = self.journal.writer.take() {
            if worker.join().is_err() {
                eprintln!("desktop-asr: 編集の記録スレッドが異常終了しました");
            }
        }
        self.journal.writing_key = None;
        self.journal.writing_path = None;
        match result {
            Ok(()) => {
                self.journal.written = Some(path);
                self.journal.retry_key = None;
                self.journal.retry_after = None;
            }
            Err(e) => {
                eprintln!("desktop-asr: 編集の記録を書けません: {e}");
                self.core.edit_journal_failed(key);
                self.journal.retry_key = Some(key);
                self.journal.retry_after = Some(Instant::now() + JOURNAL_TICK);
            }
        }
        // 書いている間に保存・切り替えがあれば片付ける。
        self.journal_tick();
    }

    /// 保存できた: 復旧に使った記録を片付ける。
    pub(super) fn journal_after_save(&mut self) {
        for path in std::mem::take(&mut self.journal.applied) {
            if let Err(e) = journal::remove(&path) {
                eprintln!("desktop-asr: 復旧に使った編集の記録を片付けられません: {e}");
            }
        }
        self.journal_tick();
    }

    /// 終了時: 未保存の変更があれば最後の記録を書き（次の起動で戻せる）、無ければ片付ける。
    pub(super) fn journal_on_exit(&mut self) {
        // 終了処理では書き込みスレッドの完了を待つ。Windows ではファイルを
        // 開いたまま削除できないため、join 前に片付けると記録が残ることがある。
        if let Some(worker) = self.journal.writer.take()
            && worker.join().is_err()
        {
            eprintln!("desktop-asr: 編集の記録スレッドが異常終了しました");
        }
        let in_flight_path = self.journal.writing_path.take();
        if let Some(key) = self.journal.writing_key.take() {
            // 書き込み中に終了した場合は、完了通知を処理できない。
            // dirty なら最新状態を同期的に書き直すため、鍵を未記録へ戻す。
            if self.core.dirty_project().is_some() {
                self.core.edit_journal_failed(key);
            }
        }

        let current = self
            .core
            .dirty_project()
            .and_then(|id| self.journal_file(id));
        if let Some(written) = self.journal.written.take()
            && Some(&written) != current.as_ref()
        {
            let _ = journal::remove(&written);
        }
        if let Some(path) = in_flight_path
            && Some(&path) != current.as_ref()
            && let Err(e) = journal::remove(&path)
        {
            eprintln!("desktop-asr: 終了時に編集の記録を片付けられません: {e}");
        }
        if let Some(path) = current
            && self.core.edit_journal_due()
        {
            let job = self.core.begin_edit_journal();
            match journal::write(&path, &job) {
                Ok(()) => self.journal.written = Some(path),
                Err(e) => eprintln!("desktop-asr: 終了時に編集の記録を書けません: {e}"),
            }
        }
    }

    /// 残っていた編集を戻す。
    pub(super) fn apply_edit_recovery(
        &mut self,
        id: &str,
        discard_unsaved: bool,
    ) -> crate::core::Outcome {
        if let Err(rejection) = self.core.check_project_switch(discard_unsaved) {
            return (rejection, Vec::new());
        }
        let (path, meta) = match self.core.edit_recovery(id) {
            Ok(found) => found,
            Err(rejected) => return (rejected, Vec::new()),
        };
        let recovered = match vdoc::open(&path) {
            Ok(opened) => opened,
            Err(e) => {
                return (
                    CommandResult::rejected(
                        RejectCode::FileAccess,
                        format!("編集の記録を開けません: {}", e.message),
                    ),
                    Vec::new(),
                );
            }
        };
        let restore = journal::restore_mode(&meta);
        let mut events: Vec<CoreEvent> = Vec::new();
        let track = match &restore {
            EditRestore::OverOriginal(original) => {
                let (result, opened) =
                    self.open_project(&original.to_string_lossy(), discard_unsaved);
                if result != CommandResult::Accepted {
                    return (result, opened);
                }
                events.extend(opened);
                None
            }
            EditRestore::AsNew => journal::open_audio(&meta),
        };
        let (result, applied) = self
            .core
            .apply_edit_recovery(id, recovered, &restore, track);
        events.extend(applied);
        if result == CommandResult::Accepted {
            self.journal.applied.push(path);
        }
        (result, events)
    }

    /// 編集の記録を消す（利用者が確かめてから）。
    pub(super) fn delete_edit_recovery(&mut self, id: &str) -> crate::core::Outcome {
        let Some(path) = self.core.deletable_edit_recovery(id) else {
            return (
                CommandResult::rejected(RejectCode::UnknownItem, "残った編集が見つかりません。"),
                Vec::new(),
            );
        };
        match journal::remove(&path) {
            Ok(()) => (CommandResult::Accepted, self.core.edit_recovery_deleted(id)),
            Err(e) => (
                CommandResult::rejected(
                    RejectCode::FileAccess,
                    format!("編集の記録を消せません: {e}"),
                ),
                Vec::new(),
            ),
        }
    }
}
