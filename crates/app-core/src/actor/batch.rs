//! バッチ文字起こしの受け付け・状態・実行の管理（ADR-0006）。Job の実行は [`crate::batch`]。

use messages::tr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};

use batch::{IdentityCheck, InputIdentity, Job, JobDb, JobState, NewJob, Stage};
use contract::{
    BatchJobState, BatchJobView, BatchStage, BatchView, Command, CommandResult, CoreEvent,
    NoticeLevel, Progress, RejectCode,
};

use super::{Actor, Message};
use crate::batch::{BatchProgress, Governor, JobContext, JobOutcome, run_job};
use crate::recognition::{AudioTrack, EngineAvailability};

type Outcome = (CommandResult, Vec<CoreEvent>);

/// Job の記録の置き場（アプリ管理領域の中）。
const BATCH_DB: &str = "batch.db";
const META_PAUSED: &str = "paused";
const META_OUTPUT_DIR: &str = "lastOutputDir";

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

/// 処理中の Job を止める理由（止まった後の状態を決める）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopReason {
    Cancel,
    Pause,
    Shutdown,
}

struct Running {
    id: String,
    stop: Arc<AtomicBool>,
    reason: Option<StopReason>,
    handle: Option<JoinHandle<JobOutcome>>,
}

/// アクターが持つバッチの状態。
#[derive(Default)]
pub(super) struct BatchRun {
    db: Option<JobDb>,
    db_path: Option<PathBuf>,
    unavailable: Option<String>,
    paused: bool,
    running: Option<Running>,
    /// 処理中の Job の段階と実測の進捗。
    progress: Option<BatchProgress>,
    pub(super) governor: Arc<Governor>,
    /// Job をまたいで使い回すエンジン。
    engines: Arc<crate::batch::EngineCache>,
    /// この起動で Job を処理した（キューが空になったら知らせる）。
    worked: bool,
}

impl std::fmt::Debug for BatchRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BatchRun")
            .field("db_path", &self.db_path)
            .field("paused", &self.paused)
            .field("running", &self.running.as_ref().map(|r| &r.id))
            .finish_non_exhaustive()
    }
}

fn job_state(state: JobState) -> BatchJobState {
    match state {
        JobState::Queued => BatchJobState::Queued,
        JobState::Running => BatchJobState::Running,
        JobState::Publishing => BatchJobState::Publishing,
        JobState::Completed => BatchJobState::Completed,
        JobState::Unconfirmed => BatchJobState::Unconfirmed,
        JobState::Failed => BatchJobState::Failed,
        JobState::Interrupted => BatchJobState::Interrupted,
        JobState::Cancelled => BatchJobState::Cancelled,
        JobState::NeedsInput => BatchJobState::NeedsInput,
    }
}

fn stage_view(stage: Stage) -> BatchStage {
    match stage {
        Stage::Checking => BatchStage::Checking,
        Stage::Recognizing => BatchStage::Recognizing,
        Stage::Saving => BatchStage::Saving,
    }
}

fn partial_copy(paths: &str) -> String {
    tr!("appActorBatch.partialCopy", paths = paths)
}

/// 待機中の Job を取り消す。公開の続きを待つものは、できている成果物の記録を失わないよう元へ戻す。
fn cancel(db: &JobDb, job: &Job) -> batch::BatchResult<()> {
    if job.resumes_publish() {
        db.mark_unconfirmed(&job.id, tr!("appActorBatch.cancel"))
    } else {
        db.set_state(&job.id, JobState::Cancelled, None)
    }
}

impl BatchRun {
    fn view(&self) -> BatchView {
        let jobs = self
            .db
            .as_ref()
            .and_then(|db| db.jobs().ok())
            .unwrap_or_default();
        let live = self.progress.as_ref();
        let views: Vec<BatchJobView> = jobs
            .iter()
            .map(|job| {
                let running = matches!(job.state, JobState::Running | JobState::Publishing);
                let measured = live.filter(|p| running && p.id == job.id);
                let (stage, done, total) = measured.map_or((job.stage, job.done, job.total), |p| {
                    (Some(p.stage), p.done, p.total)
                });
                let progress = match job.state {
                    JobState::Completed => Progress::Determinate { done: 1, total: 1 },
                    _ if running && stage == Some(Stage::Recognizing) && total > 0 => {
                        Progress::Determinate {
                            done: done.min(total),
                            total,
                        }
                    }
                    _ if running => Progress::Indeterminate,
                    _ => Progress::None,
                };
                BatchJobView {
                    id: job.id.clone(),
                    input_path: job.input.path.clone(),
                    input_name: job.input_name(),
                    output_dir: job.output_dir.clone(),
                    output_path: (job.state == JobState::Completed)
                        .then(|| job.output_path.clone())
                        .flatten(),
                    state: job_state(job.state),
                    stage: if running { stage.map(stage_view) } else { None },
                    progress,
                    error: job.error.clone(),
                    attempts: job.attempts,
                }
            })
            .collect();
        let count = |pred: &dyn Fn(&Job) -> bool| {
            u32::try_from(jobs.iter().filter(|j| pred(j)).count()).unwrap_or(u32::MAX)
        };
        BatchView {
            unavailable: self.unavailable.clone(),
            paused: self.paused,
            throttle: self.governor.throttle(),
            last_output_dir: self
                .db
                .as_ref()
                .and_then(|db| db.meta(META_OUTPUT_DIR).ok().flatten()),
            completed: count(&|j| j.state == JobState::Completed),
            total: count(&|j| j.state != JobState::Cancelled),
            jobs: views,
        }
    }
}

impl Actor {
    fn batch_changed(&mut self) -> Vec<CoreEvent> {
        let view = self.batch.view();
        self.core.set_batch(view)
    }

    /// アプリ管理領域の Job の記録を開き、前回の状態を回復して、残りを再開する（16.17.5）。
    pub(super) fn attach_batch(&mut self, data_dir: Option<&Path>) -> Vec<CoreEvent> {
        let mut events = Vec::new();
        let Some(data_dir) = data_dir else {
            self.batch.unavailable = Some(tr!("appActorBatch.attachBatch").into());
            events.extend(self.batch_changed());
            return events;
        };
        if self.services.engines.is_none() {
            self.batch.unavailable = Some(tr!("appActorBatch.attachBatch2").into());
        }
        let path = data_dir.join(BATCH_DB);
        let opened = std::fs::create_dir_all(data_dir)
            .map_err(|e| batch::BatchError(tr!("appActorBatch.attachBatch3", e = e)))
            .and_then(|()| JobDb::open(&path));
        match opened {
            Ok(db) => {
                match batch::recover(&db) {
                    Ok(report) => {
                        let mut parts = Vec::new();
                        if !report.interrupted.is_empty() {
                            parts.push(tr!(
                                "appActorBatch.attachBatch4",
                                count = report.interrupted.len()
                            ));
                        }
                        if !report.completed.is_empty() {
                            parts.push(tr!(
                                "appActorBatch.attachBatch5",
                                count = report.completed.len()
                            ));
                        }
                        if !report.lost.is_empty() {
                            parts
                                .push(tr!("appActorBatch.attachBatch6", count = report.lost.len()));
                        }
                        if !report.unconfirmed.is_empty() {
                            parts.push(tr!(
                                "appActorBatch.attachBatch7",
                                count = report.unconfirmed.len()
                            ));
                        }
                        if !report.partial.is_empty() {
                            parts.push(partial_copy(&report.partial.join("、")));
                        }
                        parts.extend(
                            report
                                .kept
                                .iter()
                                .map(|note| note.trim_end_matches('。').to_owned()),
                        );
                        if !parts.is_empty() {
                            events.push(notice(
                                if report.lost.is_empty()
                                    && report.unconfirmed.is_empty()
                                    && report.partial.is_empty()
                                    && report.kept.is_empty()
                                {
                                    NoticeLevel::Info
                                } else {
                                    NoticeLevel::Warning
                                },
                                "batchRestored",
                                tr!("appActorBatch.attachBatch8", join = parts.join("、")),
                            ));
                        }
                    }
                    Err(e) => events.push(notice(
                        NoticeLevel::Error,
                        "batchRecoveryFailed",
                        tr!("appActorBatch.attachBatch9", e = e),
                    )),
                }
                self.batch.paused = db.meta(META_PAUSED).ok().flatten().as_deref() == Some("true");
                self.batch.db = Some(db);
                self.batch.db_path = Some(path);
            }
            Err(e) => self.batch.unavailable = Some(e.0),
        }
        events.extend(self.batch_changed());
        events
    }

    /// リアルタイム処理の状態を制御へ伝え、空いていれば次の Job を始める。
    pub(super) fn maintain_batch(&mut self) {
        let realtime = self.recorder.is_some() || self.feeding.is_some();
        self.batch
            .governor
            .set_realtime(realtime, self.services.recognizer.clone());
        let events = self.batch_schedule();
        self.broadcast(&events);
    }

    fn batch_schedule(&mut self) -> Vec<CoreEvent> {
        if self.batch.running.is_some() {
            return Vec::new();
        }
        if self.batch.paused
            || self.batch.unavailable.is_some()
            // 画面のエンジンの準備中は、もう 1 つのモデルを同時に読み込まない。
            || self.core.engine_availability() == &EngineAvailability::Preparing
        {
            // 次の Job をすぐには始めない: 使い回し用に残したエンジンを捨てる。
            self.batch.engines.clear_in_background();
            return Vec::new();
        }
        let (Some(db), Some(db_path), Some(factory)) = (
            self.batch.db.as_ref(),
            self.batch.db_path.clone(),
            self.services.engines.clone(),
        ) else {
            return Vec::new();
        };
        let Some(job) = db.next_runnable().ok().flatten() else {
            self.batch.engines.clear_in_background();
            return Vec::new();
        };
        let started = if job.resumes_publish() {
            db.resume_publish(&job.id)
        } else {
            db.start(&job.id)
        };
        if let Err(e) = started {
            return vec![notice(NoticeLevel::Error, "batchJobFailed", e.0)];
        }
        let Ok(Some(job)) = db.job(&job.id) else {
            return Vec::new();
        };
        let (job, db_path, factory) = (job, db_path, factory);
        let (dictionary, mut events) = self.engine_dictionary();
        let config = self.core.wanted_engine_config(dictionary);
        let stop = Arc::new(AtomicBool::new(false));
        let sender = self.sender.clone();
        let done_sender = self.sender.clone();
        let id = job.id.clone();
        let resuming = job.state == JobState::Publishing;
        let ctx = JobContext {
            job,
            db_path,
            factory,
            config,
            hotwords: self.core.hotwords().1,
            governor: Arc::clone(&self.batch.governor),
            engines: Arc::clone(&self.batch.engines),
            stop: Arc::clone(&stop),
            report: Box::new(move |progress| {
                let _ = sender.send(Message::BatchProgress(progress));
            }),
        };
        let spawned = thread::Builder::new().name("batch-job".into()).spawn({
            let id = id.clone();
            move || {
                let outcome = run_job(&ctx);
                let _ = done_sender.send(Message::BatchDone(id));
                outcome
            }
        });
        match spawned {
            Ok(handle) => {
                self.batch.worked = true;
                self.batch.progress = None;
                self.batch.running = Some(Running {
                    id,
                    stop,
                    reason: None,
                    handle: Some(handle),
                });
            }
            Err(e) => {
                let Some(db) = self.batch.db.as_ref() else {
                    return events;
                };
                let message = tr!("appActorBatch.batchSchedule", e = e);
                let _ = if resuming {
                    db.mark_unconfirmed(&id, &message)
                } else {
                    db.set_state(&id, JobState::Failed, Some(&message))
                };
            }
        }
        events.extend(self.batch_changed());
        events
    }

    pub(super) fn batch_progress(&mut self, progress: BatchProgress) -> Vec<CoreEvent> {
        if self
            .batch
            .running
            .as_ref()
            .is_some_and(|r| r.id == progress.id)
        {
            self.batch.progress = Some(progress);
        }
        self.batch_changed().into_iter().collect()
    }

    /// Job のスレッドが終わった。
    pub(super) fn batch_done(&mut self, id: &str) -> Vec<CoreEvent> {
        let Some(mut running) = self.batch.running.take().filter(|r| r.id == id) else {
            return Vec::new();
        };
        self.batch.progress = None;
        let outcome = running
            .handle
            .take()
            .and_then(|h| h.join().ok())
            .unwrap_or_else(|| JobOutcome::Failed(tr!("appActorBatch.batchDone").into()));
        let mut events = self.record_outcome(id, &outcome, running.reason);
        events.extend(self.batch_schedule());
        events.extend(self.batch_changed());
        if self.batch.running.is_none() && self.batch.worked {
            let jobs = self
                .batch
                .db
                .as_ref()
                .and_then(|db| db.jobs().ok())
                .unwrap_or_default();
            if !self.batch.paused && !jobs.iter().any(|j| j.state.runnable()) {
                self.batch.worked = false;
                let completed = jobs
                    .iter()
                    .filter(|j| j.state == JobState::Completed)
                    .count();
                let failed = jobs
                    .iter()
                    .filter(|j| {
                        matches!(
                            j.state,
                            JobState::Failed | JobState::Unconfirmed | JobState::NeedsInput
                        )
                    })
                    .count();
                events.push(notice(
                    if failed == 0 {
                        NoticeLevel::Info
                    } else {
                        NoticeLevel::Warning
                    },
                    "batchFinished",
                    tr!(
                        "appActorBatch.batchDone2",
                        completed = completed,
                        failed = failed
                    ),
                ));
            }
        }
        events
    }

    fn record_outcome(
        &mut self,
        id: &str,
        outcome: &JobOutcome,
        reason: Option<StopReason>,
    ) -> Vec<CoreEvent> {
        let Some(db) = self.batch.db.as_ref() else {
            return Vec::new();
        };
        let name = db
            .job(id)
            .ok()
            .flatten()
            .map(|j| j.input_name())
            .unwrap_or_default();
        let written = match outcome {
            JobOutcome::Completed(_, damage) => {
                Ok(damage.notice(Some(&name)).into_iter().collect())
            }
            JobOutcome::Resumed(partial) => Ok(partial
                .iter()
                .map(|path| notice(NoticeLevel::Warning, "batchRestored", partial_copy(path)))
                .collect()),
            JobOutcome::Unconfirmed(message, damage) => {
                let mut events: Vec<_> = damage.notice(Some(&name)).into_iter().collect();
                events.push(notice(
                    NoticeLevel::Warning,
                    "batchJobFailed",
                    tr!(
                        "appActorBatch.recordOutcome",
                        name = name,
                        message = message
                    ),
                ));
                Ok(events)
            }
            JobOutcome::Failed(message) => {
                db.set_state(id, JobState::Failed, Some(message)).map(|()| {
                    vec![notice(
                        NoticeLevel::Warning,
                        "batchJobFailed",
                        tr!(
                            "appActorBatch.recordOutcome2",
                            name = name,
                            message = message
                        ),
                    )]
                })
            }
            JobOutcome::NeedsInput(message) => db
                .set_state(id, JobState::NeedsInput, Some(message))
                .map(|()| {
                    vec![notice(
                        NoticeLevel::Warning,
                        "batchJobNeedsInput",
                        tr!(
                            "appActorBatch.recordOutcome3",
                            name = name,
                            message = message
                        ),
                    )]
                }),
            JobOutcome::Stopped => {
                let (state, message) = match reason {
                    Some(StopReason::Cancel) => (JobState::Cancelled, None),
                    Some(StopReason::Shutdown) => (
                        JobState::Interrupted,
                        Some(tr!("appActorBatch.recordOutcome4")),
                    ),
                    Some(StopReason::Pause) | None => (
                        JobState::Interrupted,
                        Some(tr!("appActorBatch.recordOutcome5")),
                    ),
                };
                db.set_state(id, state, message).map(|()| Vec::new())
            }
        };
        match written {
            Ok(events) => events,
            Err(e) => vec![notice(
                NoticeLevel::Error,
                "batchStateNotSaved",
                tr!("appActorBatch.recordOutcome6", e = e),
            )],
        }
    }

    fn stop_running(&mut self, reason: StopReason) {
        if let Some(running) = &mut self.batch.running {
            running.reason.get_or_insert(reason);
            running.stop.store(true, Ordering::Release);
        }
    }

    /// 終了時: 処理中の Job を止めて中断と記録する（記録してから終える, 16.16）。
    pub(super) fn batch_on_exit(&mut self, deadline: std::time::Instant) {
        self.stop_running(StopReason::Shutdown);
        if let Some(mut running) = self.batch.running.take() {
            let outcome = running
                .handle
                .take()
                .and_then(|handle| super::shutdown::join_worker_result_within(handle, deadline));
            if let Some(outcome) = outcome {
                self.record_outcome(&running.id, &outcome, running.reason);
            } else {
                // Keep the durable DB state as Running. Startup recovery can mark it
                // Interrupted after the detached worker has stopped; do not race its writes.
                eprintln!(
                    "app-core: batch job {} exceeded the shutdown deadline; leaving it for startup recovery",
                    running.id
                );
            }
        }
    }

    fn batch_ready(&self) -> Result<&JobDb, CommandResult> {
        if let Some(reason) = &self.batch.unavailable {
            return Err(CommandResult::rejected(
                RejectCode::FeatureUnavailable,
                reason.clone(),
            ));
        }
        self.batch.db.as_ref().ok_or_else(|| {
            CommandResult::rejected(
                RejectCode::FeatureUnavailable,
                tr!("appActorBatch.batchReady"),
            )
        })
    }

    fn batch_job(&self, id: &str) -> Result<Job, CommandResult> {
        let db = self.batch_ready()?;
        db.job(id).ok().flatten().ok_or_else(|| {
            CommandResult::rejected(RejectCode::UnknownItem, tr!("appActorBatch.batchJob"))
        })
    }

    pub(super) fn execute_batch(&mut self, command: &Command) -> Outcome {
        let outcome = match command {
            Command::EnqueueBatch { paths, output_dir } => self.enqueue_batch(paths, output_dir),
            Command::PauseBatch => self.set_batch_paused(true),
            Command::ResumeBatch => self.set_batch_paused(false),
            Command::CancelBatchJob { job_id } => self.cancel_batch_job(job_id),
            Command::CancelBatch => self.cancel_batch(),
            Command::RetryBatchJob { job_id } => self.retry_batch_job(job_id),
            Command::RetryFailedBatch => self.retry_failed_batch(),
            Command::RelocateBatchInput { job_id, path } => self.relocate_batch_input(job_id, path),
            Command::RemoveBatchJob {
                job_id,
                discard_result,
            } => self.remove_batch_job(job_id, discard_result.unwrap_or(false)),
            _ => {
                return rejected(
                    RejectCode::NotImplemented,
                    tr!("appActorBatch.executeBatch"),
                );
            }
        };
        let (result, mut events) = outcome;
        if matches!(result, CommandResult::Accepted) {
            events.extend(self.batch_schedule());
            events.extend(self.batch_changed());
        }
        (result, events)
    }

    fn enqueue_batch(&mut self, paths: &[String], output_dir: &str) -> Outcome {
        if let Err(r) = self.batch_ready() {
            return (r, Vec::new());
        }
        let dir = Path::new(output_dir);
        if output_dir.trim().is_empty() || !dir.is_dir() {
            return rejected(
                RejectCode::InvalidSetting,
                tr!("appActorBatch.enqueueBatch"),
            );
        }
        if paths.is_empty() {
            return rejected(
                RejectCode::InvalidSetting,
                tr!("appActorBatch.enqueueBatch2"),
            );
        }
        let mut jobs = Vec::new();
        let mut skipped = Vec::new();
        for path in paths {
            let name = Path::new(path)
                .file_name()
                .map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned());
            // 形式だけを調べる（中身は処理のときに読む）。
            if let Err(e) = AudioTrack::open(path) {
                skipped.push(format!("「{name}」: {e}"));
                continue;
            }
            match InputIdentity::capture(Path::new(path)) {
                Ok(input) => jobs.push(NewJob {
                    input,
                    output_dir: output_dir.to_owned(),
                }),
                Err(e) => skipped.push(format!("「{name}」: {e}")),
            }
        }
        if jobs.is_empty() {
            return rejected(
                RejectCode::InvalidSetting,
                tr!("appActorBatch.enqueueBatch3", join = skipped.join(" / ")),
            );
        }
        let Some(db) = self.batch.db.as_mut() else {
            return rejected(
                RejectCode::FeatureUnavailable,
                tr!("appActorBatch.batchReady"),
            );
        };
        if let Err(e) = db.enqueue(&jobs) {
            return rejected(RejectCode::FileAccess, e.0);
        }
        let _ = db.set_meta(META_OUTPUT_DIR, output_dir);
        let message = if skipped.is_empty() {
            tr!("appActorBatch.enqueueBatch4", count = jobs.len())
        } else {
            tr!(
                "appActorBatch.enqueueBatch5",
                count = jobs.len(),
                join = skipped.join(" / ")
            )
        };
        (
            CommandResult::Accepted,
            vec![notice(
                if skipped.is_empty() {
                    NoticeLevel::Info
                } else {
                    NoticeLevel::Warning
                },
                "batchEnqueued",
                message,
            )],
        )
    }

    fn set_batch_paused(&mut self, paused: bool) -> Outcome {
        let db = match self.batch_ready() {
            Ok(db) => db,
            Err(r) => return (r, Vec::new()),
        };
        if let Err(e) = db.set_meta(META_PAUSED, if paused { "true" } else { "false" }) {
            return rejected(RejectCode::FileAccess, e.0);
        }
        self.batch.paused = paused;
        if paused {
            self.stop_running(StopReason::Pause);
        }
        (CommandResult::Accepted, Vec::new())
    }

    fn cancel_batch_job(&mut self, id: &str) -> Outcome {
        let job = match self.batch_job(id) {
            Ok(job) => job,
            Err(r) => return (r, Vec::new()),
        };
        if self.batch.running.as_ref().is_some_and(|r| r.id == id) {
            self.stop_running(StopReason::Cancel);
            return (CommandResult::Accepted, Vec::new());
        }
        if !job.state.runnable() {
            return rejected(
                RejectCode::InvalidSetting,
                tr!("appActorBatch.cancelBatchJob"),
            );
        }
        Self::written(self.batch.db.as_ref().map(|db| cancel(db, &job)))
    }

    fn cancel_batch(&mut self) -> Outcome {
        let db = match self.batch_ready() {
            Ok(db) => db,
            Err(r) => return (r, Vec::new()),
        };
        let jobs = db.jobs().unwrap_or_default();
        for job in jobs.iter().filter(|j| j.state.runnable()) {
            if let Err(e) = cancel(db, job) {
                return rejected(RejectCode::FileAccess, e.0);
            }
        }
        self.stop_running(StopReason::Cancel);
        (CommandResult::Accepted, Vec::new())
    }

    fn write_state(&self, id: &str, state: JobState, error: Option<&str>) -> Outcome {
        Self::written(
            self.batch
                .db
                .as_ref()
                .map(|db| db.set_state(id, state, error)),
        )
    }

    fn written(result: Option<batch::BatchResult<()>>) -> Outcome {
        match result {
            Some(Ok(())) => (CommandResult::Accepted, Vec::new()),
            Some(Err(e)) => rejected(RejectCode::FileAccess, e.0),
            None => rejected(
                RejectCode::FeatureUnavailable,
                tr!("appActorBatch.batchReady"),
            ),
        }
    }

    fn retry_batch_job(&mut self, id: &str) -> Outcome {
        let job = match self.batch_job(id) {
            Ok(job) => job,
            Err(r) => return (r, Vec::new()),
        };
        match job.state {
            JobState::Completed => rejected(
                RejectCode::InvalidSetting,
                tr!("appActorBatch.retryBatchJob"),
            ),
            JobState::Queued | JobState::Running | JobState::Publishing => rejected(
                RejectCode::InvalidSetting,
                tr!("appActorBatch.retryBatchJob2"),
            ),
            JobState::Unconfirmed => {
                Self::written(self.batch.db.as_ref().map(|db| db.queue_publish(id)))
            }
            JobState::Failed
            | JobState::Cancelled
            | JobState::Interrupted
            | JobState::NeedsInput => self.write_state(id, JobState::Queued, None),
        }
    }

    fn retry_failed_batch(&mut self) -> Outcome {
        let db = match self.batch_ready() {
            Ok(db) => db,
            Err(r) => return (r, Vec::new()),
        };
        for job in db.jobs().unwrap_or_default() {
            let queued = match job.state {
                JobState::Failed => db.set_state(&job.id, JobState::Queued, None),
                JobState::Unconfirmed => db.queue_publish(&job.id),
                _ => Ok(()),
            };
            if let Err(e) = queued {
                return rejected(RejectCode::FileAccess, e.0);
            }
        }
        (CommandResult::Accepted, Vec::new())
    }

    fn relocate_batch_input(&mut self, id: &str, path: &str) -> Outcome {
        let job = match self.batch_job(id) {
            Ok(job) => job,
            Err(r) => return (r, Vec::new()),
        };
        if !matches!(
            job.state,
            JobState::NeedsInput | JobState::Failed | JobState::Cancelled | JobState::Interrupted
        ) || self.batch.running.as_ref().is_some_and(|r| r.id == id)
        {
            return rejected(
                RejectCode::InvalidSetting,
                tr!("appActorBatch.relocateBatchInput"),
            );
        }
        let new_path = Path::new(path);
        let mismatch = || {
            rejected(
                RejectCode::InvalidSetting,
                tr!("appActorBatch.relocateBatchInput2"),
            )
        };
        match job.input.check_at(new_path) {
            IdentityCheck::Same => {}
            IdentityCheck::Missing(reason) => return rejected(RejectCode::FileAccess, reason),
            IdentityCheck::Changed(_) => return mismatch(),
        }
        if let Some(recorded) = &job.content_sha256 {
            match batch::file_sha256(new_path) {
                Ok((sha, _)) if sha == *recorded => {}
                Ok(_) => return mismatch(),
                Err(e) => return rejected(RejectCode::FileAccess, e.to_string()),
            }
        }
        let input = match InputIdentity::capture(new_path) {
            Ok(input) => input,
            Err(e) => return rejected(RejectCode::FileAccess, e.0),
        };
        let Some(db) = self.batch.db.as_ref() else {
            return rejected(
                RejectCode::FeatureUnavailable,
                tr!("appActorBatch.batchReady"),
            );
        };
        if let Err(e) = db
            .relocate(id, &input)
            .and_then(|()| db.set_state(id, JobState::Queued, None))
        {
            return rejected(RejectCode::FileAccess, e.0);
        }
        (CommandResult::Accepted, Vec::new())
    }

    fn remove_batch_job(&mut self, id: &str, discard_result: bool) -> Outcome {
        let job = match self.batch_job(id) {
            Ok(job) => job,
            Err(r) => return (r, Vec::new()),
        };
        if !job.state.finished() {
            return rejected(
                RejectCode::InvalidSetting,
                tr!("appActorBatch.removeBatchJob"),
            );
        }
        if job.state == JobState::Unconfirmed && !discard_result {
            return rejected(
                RejectCode::InvalidSetting,
                tr!("appActorBatch.removeBatchJob2"),
            );
        }
        // 一時成果物を先に消す。残ったなら記録も残し（再試行と片付けの手掛かり）、そのファイルが無くなれば
        // 外せることを知らせる。
        let left = if job.state == JobState::Unconfirmed {
            batch::discard_staging(&job).note()
        } else {
            None
        };
        if let Some(message) = left {
            return rejected(
                RejectCode::FileAccess,
                tr!("appActorBatch.removeBatchJob3", message = message),
            );
        }
        Self::written(self.batch.db.as_ref().map(|db| db.remove(id)))
    }
}
