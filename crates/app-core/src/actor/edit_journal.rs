//! 未保存の編集のリカバリジャーナルを書く・片付ける・戻す（16.26.3, ADR-0009）。

use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

use contract::{CommandResult, CoreEvent, RejectCode};

use super::{Actor, Message};
use crate::edit_journal::{self as journal, EditRestore};
use crate::recognition::AudioTrack;

/// Retry a shutdown persistence operation with bounded backoff. The caller retains
/// the source snapshot while this blocks, so a transient storage failure cannot turn into
/// silent data loss. A permanent failure intentionally prevents graceful shutdown.
fn retry_until_durable(mut attempt: impl FnMut() -> Result<(), String>, label: &str) {
    let mut delay = Duration::from_millis(100);
    loop {
        match attempt() {
            Ok(()) => return,
            Err(error) => {
                eprintln!("desktop-asr: {label}を永続化できません。保持して再試行します: {error}");
            }
        }
        thread::sleep(delay);
        delay = (delay * 2).min(Duration::from_secs(5));
    }
}

#[cfg(test)]
mod shutdown_persistence_tests {
    use super::{EditJournalWriterWait, JournalState, retry_until_durable};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, mpsc};
    use std::thread;
    use std::time::{Duration, Instant};

    #[test]
    fn shutdown_persistence_retries_transient_failures_until_success() {
        let mut attempts = 0;
        retry_until_durable(
            || {
                attempts += 1;
                if attempts == 1 {
                    Err("一時的な書き込み失敗".into())
                } else {
                    Ok(())
                }
            },
            "test journal",
        );
        assert_eq!(attempts, 2);
    }

    /// P0-2-02: panic した書き手は期限切れと区別し、書けなかったものとして扱う。
    #[test]
    fn panicked_writer_is_a_failed_write_not_a_pending_one() {
        let writer = thread::spawn(|| -> Result<(), String> { panic!("writer panic") });
        let mut state = JournalState {
            writing: true,
            writer: Some(writer),
            ..JournalState::default()
        };
        assert!(matches!(
            state.wait_for_writer(Instant::now() + Duration::from_secs(5)),
            EditJournalWriterWait::Finished(Err(_))
        ));
        assert!(state.writer.is_none());
    }

    #[test]
    fn timed_out_writer_is_detached_without_clearing_recovery_ownership() {
        let (release_tx, release_rx) = mpsc::channel();
        let finished = Arc::new(AtomicBool::new(false));
        let worker_finished = Arc::clone(&finished);
        let writer = thread::spawn(move || {
            let _ = release_rx.recv();
            worker_finished.store(true, Ordering::Release);
            Ok(())
        });
        let path = std::env::temp_dir().join("edit-journal-timeout-retained.vdoc");
        let mut state = JournalState {
            writing: true,
            writer: Some(writer),
            writing_path: Some(path.clone()),
            ..JournalState::default()
        };

        let started = Instant::now();
        assert!(matches!(
            state.wait_for_writer(Instant::now() + Duration::from_millis(10)),
            EditJournalWriterWait::TimedOut
        ));
        assert!(started.elapsed() < Duration::from_millis(500));
        assert!(state.writer.is_none(), "timed-out handle is detached");
        assert!(state.writing, "in-flight ownership remains pending");
        assert_eq!(state.writing_path.as_ref(), Some(&path));

        release_tx.send(()).unwrap();
        let finished_by = Instant::now() + Duration::from_secs(1);
        while !finished.load(Ordering::Acquire) && Instant::now() < finished_by {
            thread::sleep(Duration::from_millis(2));
        }
        assert!(
            finished.load(Ordering::Acquire),
            "detached writer can finish"
        );
    }
}

/// 記録の間隔（最大 5 秒, 16.26.3）。
pub(super) const JOURNAL_TICK: Duration = Duration::from_secs(5);
/// 記録の置き場（アプリ管理領域の中）。
const JOURNAL_DIR: &str = "recovery";

enum EditJournalWriterWait {
    NoWriter,
    TimedOut,
    Finished(Result<(), String>),
}

/// 記録の状態（アクターが持つ）。
#[derive(Debug, Default)]
pub(super) struct JournalState {
    pub(super) dir: Option<PathBuf>,
    /// 今の実行が書いた記録。
    written: Option<PathBuf>,
    writing: bool,
    /// In-flight writer. Joining it at shutdown prevents a late write from resurrecting a deleted journal.
    writer: Option<thread::JoinHandle<Result<(), String>>>,
    writing_path: Option<PathBuf>,
    writing_key: Option<(domain::Id16, u64)>,
    /// 復旧に使った記録（復旧したものを保存したら片付ける）。
    applied: Vec<PathBuf>,
    /// 記録ファイルごとの再試行の状態（プロジェクトを切り替えても、別の記録の失敗に引きずられない。R-22）。
    retries: JournalRetries,
    /// 周期の間隔（再試行の間隔の単位）。
    tick: Duration,
}

/// 記録ファイルごとの再試行の予定。時刻は呼び出し側が渡す（試験で仮想の時刻を使える, R-25）。
#[derive(Debug, Default)]
struct JournalRetries(std::collections::HashMap<PathBuf, JournalRetry>);

#[derive(Debug)]
struct JournalRetry {
    /// 続けて書けなかった回数。
    failures: u32,
    /// 次に書き始めてよい時刻（失敗が続くほど間隔を広げる。R-17）。
    retry_at: std::time::Instant,
}

impl JournalRetries {
    /// `path` をまだ書き始めてはいけないか（他の記録ファイルの失敗には左右されない, R-22）。
    fn blocked(&self, path: &Path, now: std::time::Instant) -> bool {
        self.0.get(path).is_some_and(|retry| now < retry.retry_at)
    }

    /// `path` が書けなかった。続けて失敗した回数と、次に試すまでの間隔を返す。
    fn failed(&mut self, path: &Path, now: std::time::Instant, tick: Duration) -> (u32, Duration) {
        let retry = self.0.entry(path.to_path_buf()).or_insert(JournalRetry {
            failures: 0,
            retry_at: now,
        });
        retry.failures = retry.failures.saturating_add(1);
        let delay = tick.saturating_mul(1 << (retry.failures - 1).min(MAX_BACKOFF_SHIFT));
        retry.retry_at = now + delay;
        (retry.failures, delay)
    }

    /// 保存で守られたので、`path` の待ちを消す（知らせない）。待ちがあったなら真。
    fn clear(&mut self, path: &Path) -> bool {
        self.0.remove(path).is_some()
    }

    /// `path` が書けた。失敗が続いていたなら真（再開を知らせる）。
    fn recovered(&mut self, path: &Path) -> bool {
        self.0.remove(path).is_some()
    }
}

/// 失敗が続いたときの間隔の上限（周期の 64 倍。既定の 5 秒なら約 5 分）。
const MAX_BACKOFF_SHIFT: u32 = 6;

impl JournalState {
    /// Detach a writer that misses the shared deadline without clearing its recovery ownership.
    /// The caller must keep the pending journal state until the worker outcome is known.
    fn wait_for_writer(&mut self, deadline: std::time::Instant) -> EditJournalWriterWait {
        let Some(writer) = self.writer.take() else {
            return EditJournalWriterWait::NoWriter;
        };
        match super::shutdown::join_worker_outcome_within(writer, deadline) {
            super::shutdown::WorkerOutcome::Finished(result) => {
                EditJournalWriterWait::Finished(result)
            }
            // panic した書き手はもう書かない。失敗として扱い、終了時に書き直させる
            // （期限切れと同じに扱うと、書けていない世代を記録済みと見なしてしまう）。
            super::shutdown::WorkerOutcome::Panicked => {
                EditJournalWriterWait::Finished(Err("編集の記録スレッドが異常終了しました".into()))
            }
            super::shutdown::WorkerOutcome::TimedOut => EditJournalWriterWait::TimedOut,
        }
    }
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
        let timers = self.timers.clone();
        let spawned = thread::Builder::new()
            .name("edit-recovery-scan".into())
            .spawn(move || {
                let found = journal::scan_until(&dir, &skip, &|| timers.is_stopped());
                if !found.is_empty() && !timers.is_stopped() {
                    let _ = sender.send(Message::EditRecoveries(found));
                }
            });
        if let Err(e) = spawned {
            eprintln!("desktop-asr: 残った編集の検査を起動できません: {e}");
        }
        let (sender, every) = (self.sender.clone(), every.unwrap_or(JOURNAL_TICK));
        self.journal.tick = every;
        let spawned = self
            .timers
            .spawn("edit-journal-timer", sender, every, || Message::JournalTick);
        if let Err(e) = spawned {
            eprintln!("desktop-asr: 編集の記録の合図を起動できません: {e}");
        }
    }

    /// 今のプロジェクトの記録の場所。
    fn journal_file(&self, project: domain::Id16) -> Option<PathBuf> {
        let dir = self.journal.dir.as_ref()?;
        Some(dir.join(format!("{}-{project}.vdoc", self.lock_owner.instance)))
    }

    /// A save worker may mark the project clean before its durable write finishes.
    /// During shutdown, keep targeting that project's journal until the save outcome is known.
    fn shutdown_journal_file(&self) -> Option<PathBuf> {
        let project = self
            .core
            .dirty_project()
            .or_else(|| self.unfinished.save.then(|| self.core.edit_key().0))?;
        self.journal_file(project)
    }

    /// 要らなくなった記録を消し、要るなら書き始める。
    pub(super) fn journal_tick(&mut self) {
        if self.journal.writing {
            return;
        }
        let current = self.shutdown_journal_file();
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
        if self
            .journal
            .retries
            .blocked(&path, std::time::Instant::now())
        {
            return;
        }
        if !self.core.edit_journal_due() {
            return;
        }
        let job = self.core.begin_edit_journal();
        let key = job.key;
        self.journal.writing = true;
        self.journal.writing_path = Some(path.clone());
        self.journal.writing_key = Some(key);
        let sender = self.sender.clone();
        // 試験だけ: 書き手の起動失敗を起こす差し込み口（E-01）。
        #[cfg(test)]
        let injected = failed_writes::take_spawn_failure(&path);
        #[cfg(not(test))]
        let injected = false;
        let spawned = if injected {
            Err(std::io::Error::other("injected spawn failure"))
        } else {
            thread::Builder::new()
                .name("edit-journal".into())
                .spawn(move || {
                    let result = journal::write(&path, &job);
                    let _ = sender.send(Message::EditJournaled(key, path, result.clone()));
                    result
                })
        };
        match spawned {
            Ok(writer) => self.journal.writer = Some(writer),
            Err(e) => {
                self.journal.writing = false;
                let path = self.journal.writing_path.take();
                self.journal.writing_key = None;
                self.core.edit_journal_failed(key);
                if let Some(path) = path {
                    self.journal_write_failed(&path, &format!("書き手を起動できません: {e}"));
                }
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
        self.journal.writing = false;
        if let Some(writer) = self.journal.writer.take() {
            if writer.join().is_err() {
                eprintln!("desktop-asr: 編集の記録スレッドが異常終了しました");
                self.core.edit_journal_failed(key);
            }
        }
        self.journal.writing_path = None;
        self.journal.writing_key = None;
        match result {
            Ok(()) => {
                self.journal_write_recovered(&path);
                self.journal.written = Some(path);
            }
            Err(e) => {
                self.core.edit_journal_failed(key);
                self.journal_write_failed(&path, &e);
            }
        }
        // 書いている間に保存・切り替えがあれば片付ける。
        self.journal_tick();
    }

    /// 書けなかった（書き手を起動できなかった場合も同じ, R-23）: その記録ファイルだけ間隔を広げて
    /// 再試行し、最初の 1 回だけ利用者に知らせる（ログも間引く）。すぐ書き直すと、容量不足などが
    /// 続く間に失敗が休みなく繰り返される。
    fn journal_write_failed(&mut self, path: &Path, error: &str) {
        #[cfg(test)]
        failed_writes::record(path);
        let (failures, delay) =
            self.journal
                .retries
                .failed(path, std::time::Instant::now(), self.journal.tick);
        if failures.is_power_of_two() {
            eprintln!(
                "desktop-asr: 編集の記録を書けません（{failures} 回目、{delay:?} 後に再試行）: {error}"
            );
        }
        if failures == 1 {
            self.broadcast(&[CoreEvent::Notice {
                level: contract::NoticeLevel::Warning,
                code: "editJournalFailed".into(),
                message: format!("編集の自動記録を書けません（{error}）。"),
            }]);
        }
    }

    /// 失敗の後に書けた: その記録ファイルの間隔を戻し、再開を知らせる。
    fn journal_write_recovered(&mut self, path: &Path) {
        if self.journal.retries.recovered(path) {
            self.broadcast(&[CoreEvent::Notice {
                level: contract::NoticeLevel::Info,
                code: "editJournalRecovered".into(),
                message: "編集の自動記録を再開しました。".into(),
            }]);
        }
    }

    /// 保存できた: 復旧に使った記録を片付ける。
    /// `durable`: 保存の永続化を確認できた。そのときだけ、このプロジェクトの記録の再試行の待ちを
    /// 消す（保存で守られたので、次の編集の記録を古い待ちで遅らせない, D-01）。確認できない保存では
    /// 待ちを残す（記録だけが頼り）。
    pub(super) fn journal_after_save(&mut self, durable: bool) {
        // 故障注入点: 保存は永続化済み、記録の片付けはまだ（この間の強制終了の試験）。
        let _ = crate::fault::point("edit_journal.after_save_cleanup");
        if durable
            && let Some(path) = self.journal_file(self.core.edit_key().0)
            && self.journal.retries.clear(&path)
        {
            #[cfg(test)]
            failed_writes::record_cleared(&path);
        }
        for path in std::mem::take(&mut self.journal.applied) {
            if let Err(e) = journal::remove(&path) {
                eprintln!("desktop-asr: 復旧に使った編集の記録を片付けられません: {e}");
            }
        }
        self.journal_tick();
    }

    /// Wait for an in-flight writer only until the shared shutdown deadline.
    /// On timeout, retain the writing state and recovery path: a detached writer may still
    /// finish its atomic journal write, and startup recovery must not treat it as disposable.
    pub(super) fn wait_for_edit_journal(&mut self, deadline: std::time::Instant) {
        let joined = match self.journal.wait_for_writer(deadline) {
            EditJournalWriterWait::NoWriter => return,
            EditJournalWriterWait::TimedOut => {
                eprintln!(
                    "desktop-asr: 編集ジャーナルの終了待ちが期限を超えました。復旧記録を保持します"
                );
                return;
            }
            EditJournalWriterWait::Finished(joined) => joined,
        };
        self.journal.writing = false;
        let path = self.journal.writing_path.take();
        let key = self.journal.writing_key.take();
        let write_succeeded = match joined {
            Ok(()) => true,
            Err(e) => {
                eprintln!("desktop-asr: 編集の記録を書けません: {e}");
                if let Some(key) = key {
                    self.core.edit_journal_failed(key);
                }
                false
            }
        };
        if let Some(path) = path {
            let current = self.shutdown_journal_file();
            if Some(&path) == current.as_ref() {
                if write_succeeded {
                    self.journal.written = Some(path);
                }
                // On failure, journal_on_exit sees the dirty key as due and retries synchronously.
            } else if let Err(e) = journal::remove(&path) {
                eprintln!("desktop-asr: 編集の記録を片付けられません: {e}");
            }
        }
    }

    /// Shutdown時にwriterの完了が確認できなかった場合、復旧記録とproject lockを保持する。
    pub(super) fn journal_write_pending(&self) -> bool {
        self.journal.writing
    }

    /// 終了時: 未保存の変更があれば最後の記録を書き（次の起動で戻せる）、無ければ片付ける。
    ///
    /// 期限を過ぎて手放した定期の書き手が残っていても、その後の変更を落とさない。
    /// 書き込みと片付けはプロセス内で直列で、作った順の番号より古い書き込みは公開されない
    /// （`edit_journal::write`）。そのため、ここで最新の世代を書き終えるか、要らない記録を
    /// 片付け終えれば、残った書き手はもう記録を変えられず、待ちは解消したものとして扱う。
    /// 書く必要が無く手放した書き手だけが残るときは、待ちのまま（プロジェクトのロックを保持）。
    /// 保存が期限までに終わらなかったときは、保存中の変更も記録する（保存が永続化されたか
    /// 分からないまま終わると、記録が最後の写しになる）。
    pub(super) fn journal_on_exit(&mut self) {
        let current = self.shutdown_journal_file();
        if let Some(written) = self.journal.written.take()
            && Some(&written) != current.as_ref()
        {
            let _ = journal::remove(&written);
        }
        if self.journal.writing
            && let Some(pending) = self.journal.writing_path.clone()
            && Some(&pending) != current.as_ref()
        {
            // 手放した書き手の記録は要らなくなった（保存・切り替え済み）。片付けは書き手の
            // 完了を待ち、書き手が後で終わっても生き返らない。
            match journal::remove(&pending) {
                Ok(()) => self.resolve_pending_writer(),
                Err(e) => eprintln!("desktop-asr: 編集の記録を片付けられません: {e}"),
            }
        }
        if let Some(path) = current
            && self.core.edit_journal_due_at_exit(self.unfinished.save)
        {
            let mut job = self.core.begin_edit_journal();
            // During an unfinished Save, the Core snapshot may temporarily lack a stable
            // project path even though this actor still owns the authoritative project lock.
            // Preserve the recovery-to-original binding from that lock rather than publishing
            // an otherwise valid journal that startup can only classify as an unbound draft.
            if job.meta.vdoc_path.is_none() {
                job.meta.vdoc_path = self
                    .held_lock
                    .as_ref()
                    .map(|(project_path, _)| project_path.clone());
            }
            // This is the last copy of unsaved user edits. Keep shutdown pending until
            // the recovery journal has a durable generation instead of logging and dropping
            // the only in-memory snapshot after one transient filesystem failure.
            retry_until_durable(|| journal::write(&path, &job), "終了時の編集ジャーナル");
            if self.journal.writing_path.as_ref() == Some(&path) {
                self.resolve_pending_writer();
            }
        }
    }

    /// 手放した書き手がもう記録を変えられなくなった（新しい世代を書いた・片付けた）。
    fn resolve_pending_writer(&mut self) {
        self.journal.writing = false;
        self.journal.writing_path = None;
        self.journal.writing_key = None;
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
        // 同じ録音の音声があれば、1 つの文書として戻す。
        let recording = self.core.linked_recording(id).cloned();
        if let Some(item) = recording {
            return self.apply_linked_recovery(id, path, recovered, &item);
        }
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

    /// 録音とその編集の記録を、1 つの新しい文書として戻す。どちらのファイルも保存が
    /// 終わるまで残す。音声を開けないときは文書を変えず、別々に戻せるようにする。
    fn apply_linked_recovery(
        &mut self,
        id: &str,
        path: PathBuf,
        recovered: vdoc::OpenedProject,
        item: &crate::recovery::Recovery,
    ) -> crate::core::Outcome {
        let expected = item.info.as_ref().map_or(0, |info| info.frames);
        let opened = AudioTrack::open_source(audio::AudioSource::file(&item.path))
            .map_err(|e| e.to_string())
            .and_then(|track| {
                if track.frames == expected {
                    Ok(track)
                } else {
                    Err(format!(
                        "長さが検査したときと違います（検査 {expected}・今 {} フレーム）",
                        track.frames
                    ))
                }
            });
        let track = match opened {
            Ok(track) => track,
            Err(e) => {
                return (
                    CommandResult::rejected(
                        RejectCode::FileAccess,
                        format!(
                            "録音ファイルを開けません: {e}。録音と編集を別々に表示します。ファイルはそのまま残しています。"
                        ),
                    ),
                    self.core.split_recovery(id),
                );
            }
        };
        let (result, mut events) =
            self.core
                .apply_edit_recovery(id, recovered, &EditRestore::AsNew, Some(track));
        if result == CommandResult::Accepted {
            for event in &mut events {
                if let CoreEvent::Notice { code, message, .. } = event
                    && code == "editsRecovered"
                {
                    *message = "残っていた録音と文字を、1 つの文書として開きました。保存すると、録音ファイルと編集の記録は片付けます。".into();
                }
            }
            events.extend(self.core.linked_recording_applied(item));
            self.journal.applied.push(path);
        }
        (result, events)
    }

    /// 編集の記録を消す（利用者が確かめてから）。録音と組なら、録音ファイルも消す。
    pub(super) fn delete_edit_recovery(&mut self, id: &str) -> crate::core::Outcome {
        let Some(path) = self.core.deletable_edit_recovery(id) else {
            return (
                CommandResult::rejected(RejectCode::UnknownItem, "残った編集が見つかりません。"),
                Vec::new(),
            );
        };
        // 編集を先に消す: 途中で失敗しても、音声は録音だけの項目として残る。
        let recording = self.core.linked_recording(id).map(|item| item.id.clone());
        match journal::remove(&path) {
            Ok(()) => {
                let events = self.core.edit_recovery_deleted(id);
                match recording {
                    Some(recording) => {
                        let (result, more) = self.delete_recording_recovery(&recording);
                        (result, events.into_iter().chain(more).collect())
                    }
                    None => (CommandResult::Accepted, events),
                }
            }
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

/// 試験だけ: 書けなかった記録の場所（時間待ちでなく失敗の事実で同期するため）。
#[cfg(test)]
pub(super) mod failed_writes {
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::Instant;

    static FAILED: Mutex<Vec<(PathBuf, Instant)>> = Mutex::new(Vec::new());

    pub(in crate::actor) fn record(path: &Path) {
        FAILED
            .lock()
            .unwrap()
            .push((path.to_path_buf(), Instant::now()));
    }

    /// `dir` の下で失敗した時刻（古い順）。
    pub(in crate::actor) fn times_under(dir: &Path) -> Vec<Instant> {
        FAILED
            .lock()
            .unwrap()
            .iter()
            .filter(|(p, _)| p.starts_with(dir))
            .map(|(_, at)| *at)
            .collect()
    }

    static CLEARED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
    static SPAWN_FAILURES: Mutex<Vec<(PathBuf, usize)>> = Mutex::new(Vec::new());

    /// 保存の後に再試行の待ちを消した。
    pub(in crate::actor) fn record_cleared(path: &Path) {
        CLEARED.lock().unwrap().push(path.to_path_buf());
    }

    pub(in crate::actor) fn cleared_under(dir: &Path) -> usize {
        CLEARED
            .lock()
            .unwrap()
            .iter()
            .filter(|p| p.starts_with(dir))
            .count()
    }

    /// `dir` の下の記録の書き手の起動を、次の `times` 回だけ失敗させる。
    pub(in crate::actor) fn fail_spawns_under(dir: &Path, times: usize) {
        SPAWN_FAILURES
            .lock()
            .unwrap()
            .push((dir.to_path_buf(), times));
    }

    pub(super) fn take_spawn_failure(path: &Path) -> bool {
        let mut armed = SPAWN_FAILURES.lock().unwrap();
        let Some(entry) = armed
            .iter_mut()
            .find(|(dir, left)| *left > 0 && path.starts_with(dir))
        else {
            return false;
        };
        entry.1 -= 1;
        true
    }

    /// `dir` の下で失敗した回数。
    pub(in crate::actor) fn count_under(dir: &Path) -> usize {
        times_under(dir).len()
    }
}

#[cfg(test)]
mod retry_tests {
    use super::*;
    use std::time::Instant;

    /// R-22・R-25: 仮想の時刻で、記録ファイルごとに独立して倍々に間隔を広げ（上限 64 倍）、
    /// 書けたらそのファイルだけ戻ることを確かめる。
    #[test]
    fn retries_back_off_per_journal_file_on_a_virtual_clock() {
        let tick = Duration::from_secs(5);
        let (a, b) = (Path::new("a.vdoc"), Path::new("b.vdoc"));
        let mut retries = JournalRetries::default();
        let t0 = Instant::now();
        let mut now = t0;
        let mut delays = Vec::new();
        for _ in 0..9 {
            let (_, delay) = retries.failed(a, now, tick);
            delays.push(delay.as_secs());
            assert!(retries.blocked(a, now + delay.saturating_sub(Duration::from_millis(1))));
            assert!(!retries.blocked(a, now + delay));
            now += delay;
        }
        assert_eq!(delays, [5, 10, 20, 40, 80, 160, 320, 320, 320]);
        // A が長く待たされていても、B は最初から書ける。B の失敗も 1 回目の間隔から始まる。
        assert!(!retries.blocked(b, t0));
        assert_eq!(retries.failed(b, t0, tick), (1, tick));
        // A が書けても B の予定は変わらない。
        assert!(retries.recovered(a));
        assert!(!retries.recovered(a), "2 回目の回復は知らせない");
        assert!(!retries.blocked(a, t0));
        assert!(retries.blocked(b, t0));
        assert_eq!(retries.failed(b, t0 + tick, tick).0, 2);
    }
}
