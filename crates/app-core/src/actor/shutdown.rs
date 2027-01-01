//! アクターの終了（依存スレッドを待つ期限、保存の完了、編集ロックと録音の占有印の片付け）。

use messages::tr;
use std::path::{Path, PathBuf};
#[cfg(test)]
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use super::{Actor, Message};

/// The UI must not be held indefinitely by a native audio/recognizer worker during exit.
const SHUTDOWN_WAIT_TIMEOUT: Duration = Duration::from_secs(30);

/// 終了の処理の中で依存スレッド（認識の供給・録音の停止・保存）を待つ上限（S1-001 / S2-001）。
/// 呼び出し側の上限（`SHUTDOWN_WAIT_TIMEOUT`）より短くし、残りの時間で最終の記録を書く。
const SHUTDOWN_JOIN_BUDGET: Duration = Duration::from_secs(20);

/// 試験だけが終了の期限を縮める（子プロセスの試験で、期限切れの経路を数十秒待たずに通す）。
/// 0 は既定値。比は本番と同じ（呼び出し側の上限が依存スレッドの待ちより長い）。
#[cfg(test)]
pub(super) static SHUTDOWN_SCALE_MS: AtomicU64 = AtomicU64::new(0);

/// 呼び出し側の上限（`SHUTDOWN_WAIT_TIMEOUT`）。
pub(super) fn shutdown_wait_timeout() -> Duration {
    #[cfg(test)]
    if let ms @ 1.. = SHUTDOWN_SCALE_MS.load(Ordering::Relaxed) {
        return Duration::from_millis(ms * 3 / 2);
    }
    SHUTDOWN_WAIT_TIMEOUT
}

/// 終了の処理の中で依存スレッドを待つ上限（`SHUTDOWN_JOIN_BUDGET`）。
pub(super) fn shutdown_join_budget() -> Duration {
    #[cfg(test)]
    if let ms @ 1.. = SHUTDOWN_SCALE_MS.load(Ordering::Relaxed) {
        return Duration::from_millis(ms);
    }
    SHUTDOWN_JOIN_BUDGET
}

/// Join save workers and apply all completion messages before releasing project ownership.
/// `JobFinished` can enqueue a terminal save, so repeat until the mailbox and worker set are stable.
pub(super) fn drain_shutdown_save_work(actor: &mut Actor, receiver: &mpsc::Receiver<Message>) {
    let deadline = actor
        .shutdown_deadline
        .unwrap_or_else(|| Instant::now() + shutdown_join_budget());
    loop {
        // 保存が期限までに終わらなければ手放す（書き込みは一時ファイルで、置き換えの前に検証する）。
        if join_workers_by(
            &mut actor.save_workers,
            deadline,
            tr!("appActorShutdown.drainShutdownSaveWork"),
        ) > 0
        {
            actor.unfinished.save = true;
        }

        let mut processed = false;
        for message in receiver.try_iter() {
            processed = true;
            match message {
                Message::Recording(event) => {
                    let events = actor.recording_event(*event);
                    actor.broadcast(&events);
                }
                Message::AsrWake => actor.drain_asr_lane(),
                Message::JobFinished(job, error) => {
                    actor.drain_asr_lane();
                    actor.job_finished(job, error, false);
                }
                Message::EnginePanicked(generation) => {
                    actor.engine_panicked(generation);
                }
                Message::Saved(done) => {
                    actor.handle(Message::Saved(done));
                }
                Message::ContinueRecovery(token) => {
                    let events = actor.replay_pending_journal(token);
                    actor.broadcast(&events);
                }
                _ => {}
            }
        }

        if !processed && actor.save_workers.is_empty() {
            break;
        }
    }
    // 以後の ASR 配送は受け付けない（レーンに残さない）。
    actor.asr_metrics.close_lane();
}

/// Join any worker through a waiter thread without extending the caller's shared deadline.
/// Dropping the waiter handle detaches it; the worker may finish later without blocking shutdown.
pub(super) fn join_worker_result_within<T: Send + 'static>(
    worker: JoinHandle<T>,
    deadline: Instant,
) -> Option<T> {
    match join_worker_outcome_within(worker, deadline) {
        WorkerOutcome::Finished(result) => Some(result),
        WorkerOutcome::Panicked | WorkerOutcome::TimedOut => None,
    }
}

/// 期限までに分かった依存スレッドの結果。
#[derive(Debug, PartialEq, Eq)]
pub(super) enum WorkerOutcome<T> {
    Finished(T),
    /// 終わったが panic した（結果は無い。永続化できたとは扱わない）。
    Panicked,
    /// 期限までに終わらなかった（切り離した。後で終わることがある）。
    TimedOut,
}

/// [`join_worker_result_within`] と同じ待ち方で、panic と期限切れを区別する。
/// 期限切れの書き手はまだ書くことがあるが、panic した書き手はもう何も書かない。
pub(super) fn join_worker_outcome_within<T: Send + 'static>(
    worker: JoinHandle<T>,
    deadline: Instant,
) -> WorkerOutcome<T> {
    let timeout = deadline.saturating_duration_since(Instant::now());
    let (done_tx, done_rx) = mpsc::sync_channel(1);
    let waiter = thread::Builder::new()
        .name("core-shutdown-join".into())
        .spawn(move || {
            let _ = done_tx.send(worker.join().ok());
        });

    let Ok(waiter) = waiter else {
        eprintln!("app-core: could not spawn bounded shutdown waiter; worker detached");
        return WorkerOutcome::TimedOut;
    };

    match done_rx.recv_timeout(timeout) {
        Ok(result) => {
            let _ = waiter.join();
            result.map_or(WorkerOutcome::Panicked, WorkerOutcome::Finished)
        }
        Err(mpsc::RecvTimeoutError::Timeout | mpsc::RecvTimeoutError::Disconnected) => {
            WorkerOutcome::TimedOut
        }
    }
}

/// Wait for the actor without making the caller own an unbounded native-worker join.
///
/// The helper thread owns the actor handle after the deadline. If shutdown is blocked in a
/// driver or recognizer, the caller can still return; the actor's normal cleanup continues
/// if the dependency eventually returns. A process exit before then leaves recovery markers
/// in place, so startup recovery can inspect the durable journal instead of assuming success.
pub(super) fn join_worker_within(worker: JoinHandle<()>, timeout: Duration) -> bool {
    join_worker_result_within(worker, Instant::now() + timeout).is_some()
}

pub(super) fn reap_finished_workers(workers: &mut Vec<JoinHandle<()>>, label: &str) {
    let mut running = Vec::with_capacity(workers.len());
    for worker in workers.drain(..) {
        if worker.is_finished() {
            if worker.join().is_err() {
                eprintln!("app-core: {label}が異常終了しました");
            }
        } else {
            running.push(worker);
        }
    }
    *workers = running;
}

/// 終わったスレッドを回収しながら期限まで待つ。期限を過ぎても残ったスレッドは手放し
/// （`JoinHandle` を捨てると切り離される）、その数を返す。
pub(super) fn join_workers_by(
    workers: &mut Vec<JoinHandle<()>>,
    deadline: Instant,
    label: &str,
) -> usize {
    loop {
        reap_finished_workers(workers, label);
        if workers.is_empty() || Instant::now() >= deadline {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let left = workers.len();
    if left > 0 {
        eprintln!("app-core: {label}が期限までに終わりませんでした（{left} 本を切り離します）");
        workers.clear();
    }
    left
}

pub(super) fn reap_finished_recording_workers(workers: &mut Vec<JoinHandle<()>>) {
    let mut running = Vec::with_capacity(workers.len());
    for worker in workers.drain(..) {
        if worker.is_finished() {
            if worker.join().is_err() {
                eprintln!("app-core: 録音停止スレッドが異常終了しました");
            }
        } else {
            running.push(worker);
        }
    }
    *workers = running;
}

/// あれば消す（無ければ何もしない）。
pub(super) fn remove_if_exists(path: &std::path::Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}

/// Remove an active marker from disk before dropping its in-memory ownership record.
/// On failure the record stays tracked so later cleanup can retry it.
pub(super) fn remove_active_marker_from_set(
    markers: &mut Vec<PathBuf>,
    marker: &Path,
) -> std::io::Result<()> {
    crate::recovery::remove_active_marker(marker)?;
    markers.retain(|owned| owned.as_path() != marker);
    Ok(())
}

/// 周期の合図のスレッドの止め方。`sleep` だけだと、アクターが終わった後も最大で合図の
/// 間隔（自動バックアップは 1 分）スレッドが残る（P1-03）。
#[derive(Default)]
pub(super) struct TimerStop {
    pub(super) stopped: Mutex<bool>,
    pub(super) wake: std::sync::Condvar,
}

impl TimerStop {
    /// `every` だけ待つ。止められたら `false`。
    pub(super) fn wait(&self, every: Duration) -> bool {
        let stopped = self.stopped.lock().unwrap_or_else(PoisonError::into_inner);
        let (stopped, _) = self
            .wake
            .wait_timeout_while(stopped, every, |stopped| !*stopped)
            .unwrap_or_else(PoisonError::into_inner);
        !*stopped
    }

    pub(super) fn is_stopped(&self) -> bool {
        *self.stopped.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn stop(&self) {
        *self.stopped.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.wake.notify_all();
    }

    /// 周期の合図のスレッドを起こす（アクターが止まったら、または送れなくなったら終わる）。
    pub(super) fn spawn(
        self: &Arc<Self>,
        name: &str,
        sender: Sender<Message>,
        every: Duration,
        message: fn() -> Message,
    ) -> std::io::Result<()> {
        let stop = Arc::clone(self);
        thread::Builder::new().name(name.into()).spawn(move || {
            while stop.wait(every) && sender.send(message()).is_ok() {}
        })?;
        Ok(())
    }
}

/// 終了の期限までに終わらなかった依存スレッド。
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct ShutdownUnfinished {
    /// 録音の停止（録音ファイルへまだ書くことがある）。
    pub(super) recording: bool,
    /// 保存スレッド（後で .vdoc を置き換えることがある）。
    pub(super) save: bool,
}

/// 終了時に残っている、プロジェクトのファイルを後から変えうる仕事。
///
/// どれかが残る間はプロジェクトロックを外さない（P0-2-02）。外すと別の実行がプロジェクトを
/// 開いた後で、期限切れの書き手が記録・.vdoc を置き換えたり、まだ動いている録音の占有印を
/// 見て復旧を見送ったりする。ロックはこのプロセスが終わった後に、次の起動が古い所有者の
/// ものとして確かめてから取り戻す。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub(super) struct ShutdownLockHold {
    /// 編集ジャーナルの書き手の結果が分からない。
    pub(super) journal_write_pending: bool,
    /// 録音の停止が期限までに終わらなかった（録音ファイルへまだ書くことがある）。
    pub(super) recording_unfinished: bool,
    /// 保存スレッドが期限までに終わらなかった（.vdoc をまだ置き換えることがある）。
    pub(super) save_unfinished: bool,
    /// 外せなかった録音の占有印。
    pub(super) markers_left: usize,
}

impl ShutdownLockHold {
    /// ロックを保持する理由（無ければ外してよい）。
    pub(super) fn reason(self) -> Option<&'static str> {
        if self.journal_write_pending {
            Some(tr!("appActorShutdown.str"))
        } else if self.save_unfinished {
            Some(tr!("appActorShutdown.str2"))
        } else if self.recording_unfinished {
            Some(tr!("appActorShutdown.str3"))
        } else if self.markers_left > 0 {
            Some(tr!("appActorShutdown.str4"))
        } else {
            None
        }
    }
}

/// Keep project ownership until every in-flight writer has a known outcome.
pub(super) fn release_shutdown_project_lock(
    held_lock: &mut Option<(PathBuf, PathBuf)>,
    owner: &crate::lock::Owner,
    hold: ShutdownLockHold,
) {
    if let Some(reason) = hold.reason() {
        if held_lock.is_some() {
            eprintln!("app-core: {reason}ため、プロジェクトロックを復旧用に保持します");
        }
        return;
    }
    if let Some((_, lock)) = held_lock.take() {
        crate::lock::release(&lock, owner);
    }
}

/// Keep the project lock while removing every owned marker. The owner identity is
/// process-scoped, not actor-thread-scoped, so leaving a marker behind and releasing the
/// project lock could make another application instance treat it as live until this whole
/// process exits. Retry with bounded backoff instead; `release_lock` runs only after this
/// function has removed every marker.
pub(super) fn cleanup_active_markers(markers: &mut Vec<PathBuf>) {
    for marker in markers.clone() {
        let mut delay = Duration::from_millis(100);
        loop {
            match remove_active_marker_from_set(markers, &marker) {
                Ok(()) => break,
                Err(error) => {
                    eprintln!(
                        "app-core: 録音ファイルの占有印を外せません。プロジェクトロックを保持して再試行します: {error}"
                    );
                }
            }
            thread::sleep(delay);
            delay = (delay * 2).min(Duration::from_secs(5));
        }
    }
}

/// Do not let shutdown discard an in-memory PCM tail merely because both the primary
/// journal and the first emergency write are temporarily unavailable. Retry with bounded
/// backoff until either the primary journal or an independently recoverable emergency
/// part is durable. Shutdown intentionally keeps retrying while accepted audio has no durable
/// home; the caller's wait is bounded (`SHUTDOWN_WAIT_TIMEOUT`), so a process exit before then
/// leaves the recording marker and journal for startup recovery.
pub(super) fn persist_recording_tail_before_shutdown(
    tail: &audio::UnsavedTail,
    emergency_dir: &Path,
) {
    let mut delay = Duration::from_millis(100);
    loop {
        match tail.retry() {
            Ok(_) => return,
            Err(error) => {
                eprintln!("app-core: 録音先への末尾書き込みに失敗しました: {error}");
            }
        }

        match tail.persist_emergency(emergency_dir) {
            Ok(Some(path)) => {
                eprintln!(
                    "app-core: 未保存の録音末尾を緊急退避しました: {}",
                    path.display()
                );
                return;
            }
            Ok(None) => {
                // An already-spilled part is independently recoverable even when there
                // are no additional in-memory samples to append to it.
                if tail.frames() == 0 || tail.emergency_part().is_some_and(|path| path.is_file()) {
                    return;
                }
                eprintln!("app-core: 緊急退避対象の末尾が残っています。再試行します");
            }
            Err(fallback) => {
                eprintln!(
                    "app-core: 緊急退避にも失敗しました。音声を保持して再試行します: {fallback}"
                );
            }
        }

        thread::sleep(delay);
        delay = (delay * 2).min(Duration::from_secs(5));
    }
}

#[cfg(test)]
mod shutdown_cleanup_tests {
    use super::super::{CoreHandle, Services};
    use super::*;
    use crate::core::Core;
    use crate::recognition::EngineAvailability;
    use std::sync::atomic::AtomicBool;

    fn journal_pending() -> ShutdownLockHold {
        ShutdownLockHold {
            journal_write_pending: true,
            ..ShutdownLockHold::default()
        }
    }

    /// P0-2-02: 後からプロジェクトのファイルを変えうる仕事が 1 つでも残れば、ロックを保持する。
    #[test]
    fn any_unfinished_shutdown_work_keeps_the_project_lock() {
        let dir =
            std::env::temp_dir().join(format!("app-core-shutdown-hold-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let vdoc = dir.join("meeting.vdoc");
        std::fs::write(&vdoc, b"fixture").unwrap();
        let owner = crate::lock::Owner::current();
        let holds = [
            journal_pending(),
            ShutdownLockHold {
                recording_unfinished: true,
                ..ShutdownLockHold::default()
            },
            ShutdownLockHold {
                save_unfinished: true,
                ..ShutdownLockHold::default()
            },
            ShutdownLockHold {
                markers_left: 1,
                ..ShutdownLockHold::default()
            },
        ];
        for hold in holds {
            let crate::lock::Acquired::Owned(lock) = crate::lock::acquire(&vdoc, &owner) else {
                panic!("test must acquire the project lock");
            };
            let mut held_lock = Some((vdoc.clone(), lock.clone()));
            release_shutdown_project_lock(&mut held_lock, &owner, hold);
            assert!(lock.exists(), "{hold:?}: ロックを保持する");
            assert!(held_lock.is_some(), "{hold:?}");
            release_shutdown_project_lock(&mut held_lock, &owner, ShutdownLockHold::default());
            assert!(!lock.exists(), "{hold:?}: 全て終われば外す");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn fixture(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "app-core-shutdown-marker-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("recording.jrn");
        std::fs::write(&journal, b"fixture").unwrap();
        let marker =
            crate::recovery::create_active_marker(&journal, &crate::lock::Owner::current())
                .unwrap();
        (dir, journal, marker)
    }

    #[test]
    fn shutdown_keeps_project_lock_until_edit_journal_writer_is_resolved() {
        let dir =
            std::env::temp_dir().join(format!("app-core-shutdown-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let vdoc = dir.join("meeting.vdoc");
        std::fs::write(&vdoc, b"fixture").unwrap();
        let owner = crate::lock::Owner::current();
        let crate::lock::Acquired::Owned(lock) = crate::lock::acquire(&vdoc, &owner) else {
            panic!("test must acquire the project lock");
        };
        let mut held_lock = Some((vdoc.clone(), lock.clone()));

        release_shutdown_project_lock(&mut held_lock, &owner, journal_pending());
        assert!(
            lock.exists(),
            "pending journal must retain the on-disk lock"
        );
        assert!(
            held_lock.is_some(),
            "pending journal must retain lock ownership"
        );

        release_shutdown_project_lock(&mut held_lock, &owner, ShutdownLockHold::default());
        assert!(!lock.exists(), "resolved journal permits lock release");
        assert!(
            held_lock.is_none(),
            "released lock ownership must be cleared"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn core_handle_restart_discovers_durable_edit_journal() {
        let root = std::env::temp_dir().join(format!(
            "app-core-restart-edit-recovery-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let data_dir = root.join("app-data");
        let recovery_dir = data_dir.join("recovery");
        std::fs::create_dir_all(&recovery_dir).unwrap();

        // Model the durable output left by the previous process after its writer completed.
        let mut previous_core = Core::new(
            domain::TranscriptDocument::empty(domain::SampleRate::new(16_000).unwrap()),
            Vec::new(),
            Box::new(domain::testing::SequentialIdSource::default()),
        );
        let job = previous_core.begin_edit_journal();
        let snapshot = recovery_dir.join(format!("previous-instance-{}.vdoc", job.meta.project_id));
        crate::edit_journal::write(&snapshot, &job)
            .expect("previous process must leave a valid durable edit journal");
        assert!(crate::edit_journal::meta_path(&snapshot).is_file());
        drop(previous_core);

        // A fresh CoreHandle attaches the same app-data directory, just as a new app run does.
        let restarted = CoreHandle::spawn(Core::new(
            domain::TranscriptDocument::empty(domain::SampleRate::new(16_000).unwrap()),
            Vec::new(),
            Box::new(domain::testing::SequentialIdSource::default()),
        ));
        let (event_tx, event_rx) = mpsc::channel();
        restarted.subscribe(Box::new(move |event| event_tx.send(event.clone()).is_ok()));
        restarted.attach(
            Services {
                data_dir: Some(data_dir),
                ..Services::default()
            },
            EngineAvailability::Ready,
        );

        let deadline = Instant::now() + Duration::from_secs(30);
        let recoveries = loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(
                !remaining.is_zero(),
                "restarted CoreHandle must publish startup recovery candidates"
            );
            if let contract::CoreEvent::RecoveriesChanged { recoveries } = event_rx
                .recv_timeout(remaining)
                .expect("restarted CoreHandle must publish startup recovery candidates")
                && !recoveries.is_empty()
            {
                break recoveries;
            }
        };
        assert_eq!(
            recoveries.len(),
            1,
            "one orphaned edit journal must be found"
        );
        assert_eq!(
            recoveries[0].kind,
            Some(contract::RecoveryKind::Edits),
            "the recovered item must be classified as unsaved edits"
        );
        assert_eq!(
            std::fs::read(&snapshot).unwrap(),
            std::fs::read(&recoveries[0].path).unwrap(),
            "startup discovery must reference the exact durable snapshot"
        );

        restarted.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn timed_out_edit_writer_publishes_while_project_lock_remains_held() {
        let dir = std::env::temp_dir().join(format!(
            "app-core-shutdown-writer-lock-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let vdoc = dir.join("meeting.vdoc");
        std::fs::write(&vdoc, b"fixture").unwrap();
        let journal = dir.join("recovery.vdoc");
        let owner = crate::lock::Owner::current();
        let crate::lock::Acquired::Owned(lock) = crate::lock::acquire(&vdoc, &owner) else {
            panic!("test must acquire the project lock");
        };
        let mut held_lock = Some((vdoc, lock.clone()));

        let (release_tx, release_rx) = mpsc::channel();
        let (finished_tx, finished_rx) = mpsc::channel();
        let worker_path = journal.clone();
        let writer = thread::spawn(move || {
            release_rx.recv().unwrap();
            std::fs::write(&worker_path, b"durable edit snapshot").unwrap();
            finished_tx.send(()).unwrap();
        });

        assert!(
            join_worker_result_within(writer, Instant::now() + Duration::from_millis(10)).is_none(),
            "writer must be detached when the shutdown deadline expires"
        );
        release_shutdown_project_lock(&mut held_lock, &owner, journal_pending());
        assert!(
            lock.exists(),
            "late writer must still be protected by project lock"
        );
        assert!(held_lock.is_some(), "in-memory lock ownership must remain");

        release_tx.send(()).unwrap();
        finished_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("detached writer must be able to publish its recovery snapshot");
        assert_eq!(std::fs::read(&journal).unwrap(), b"durable edit snapshot");

        release_shutdown_project_lock(&mut held_lock, &owner, ShutdownLockHold::default());
        assert!(
            !lock.exists(),
            "lock may be released after writer completion"
        );
        assert!(held_lock.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shutdown_wait_returns_at_deadline_and_worker_can_finish_later() {
        let finished = Arc::new(AtomicBool::new(false));
        let worker_finished = Arc::clone(&finished);
        let worker = thread::spawn(move || {
            thread::sleep(Duration::from_millis(150));
            worker_finished.store(true, Ordering::Release);
        });

        let started = Instant::now();
        assert!(!join_worker_within(worker, Duration::from_millis(10)));
        assert!(
            started.elapsed() < Duration::from_millis(100),
            "shutdown caller must not wait for the blocked worker"
        );
        assert!(!finished.load(Ordering::Acquire));

        let deadline = Instant::now() + Duration::from_secs(1);
        while !finished.load(Ordering::Acquire) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(
            finished.load(Ordering::Acquire),
            "detached waiter must allow eventual worker completion"
        );
    }

    #[test]
    fn typed_worker_join_uses_the_shared_deadline_and_detaches_late_results() {
        let finished = Arc::new(AtomicBool::new(false));
        let worker_finished = Arc::clone(&finished);
        let worker = thread::spawn(move || {
            thread::sleep(Duration::from_millis(120));
            worker_finished.store(true, Ordering::Release);
            42_u32
        });

        let started = Instant::now();
        assert_eq!(
            join_worker_result_within(worker, Instant::now() + Duration::from_millis(10)),
            None
        );
        assert!(started.elapsed() < Duration::from_millis(100));
        assert!(!finished.load(Ordering::Acquire));

        let deadline = Instant::now() + Duration::from_secs(1);
        while !finished.load(Ordering::Acquire) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(finished.load(Ordering::Acquire));
    }

    #[test]
    fn workers_past_the_deadline_are_detached_and_counted() {
        let release = Arc::new(AtomicBool::new(false));
        let stuck = Arc::clone(&release);
        let mut workers = vec![
            thread::spawn(|| {}),
            thread::spawn(move || {
                while !stuck.load(Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(5));
                }
            }),
        ];
        let started = Instant::now();
        let left = join_workers_by(
            &mut workers,
            Instant::now() + Duration::from_millis(50),
            "テスト",
        );
        assert_eq!(left, 1, "止まったスレッドだけが残る");
        assert!(workers.is_empty(), "残りは手放す");
        assert!(started.elapsed() < Duration::from_secs(2));
        release.store(true, Ordering::Release);

        let mut done = vec![thread::spawn(|| {})];
        assert_eq!(
            join_workers_by(&mut done, Instant::now() + Duration::from_secs(5), "テスト"),
            0
        );
    }

    #[test]
    fn shutdown_marker_cleanup_retries_a_transient_remove_failure() {
        let (dir, _journal, marker) = fixture("transient");
        let mut markers = vec![marker.clone()];

        crate::fault::arm("recovery.marker_remove", 1);
        cleanup_active_markers(&mut markers);
        crate::fault::disarm();

        assert!(markers.is_empty(), "successful retry releases ownership");
        assert!(!marker.exists(), "marker is removed after retry");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn failed_marker_removal_keeps_the_marker_and_ownership_record() {
        let (dir, journal, marker) = fixture("persistent");
        let mut markers = vec![marker.clone()];

        crate::fault::arm("recovery.marker_remove", 1);
        assert!(remove_active_marker_from_set(&mut markers, &marker).is_err());
        crate::fault::disarm();

        assert_eq!(markers.len(), 1, "failed marker remains tracked");
        assert_eq!(markers[0], marker);
        assert!(marker.exists(), "failed marker remains on disk");
        assert!(
            crate::recovery::recording_is_active(&journal),
            "recovery must not treat a still-owned recording as idle"
        );

        cleanup_active_markers(&mut markers);
        assert_eq!(markers.len(), 0);
        assert!(!marker.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod recording_stop_tests {
    use super::*;

    #[test]
    fn completed_recording_stop_handles_are_joined_and_removed() {
        let (release_tx, release_rx) = mpsc::channel();
        let running = thread::spawn(move || {
            let _ = release_rx.recv();
        });
        let completed = thread::spawn(|| {});
        while !completed.is_finished() {
            thread::yield_now();
        }

        let mut workers = vec![completed, running];
        reap_finished_recording_workers(&mut workers);
        assert_eq!(workers.len(), 1, "only the live worker should remain");

        release_tx.send(()).unwrap();
        while !workers[0].is_finished() {
            thread::yield_now();
        }
        reap_finished_recording_workers(&mut workers);
        assert!(workers.is_empty(), "finished handles must be released");
    }
}
