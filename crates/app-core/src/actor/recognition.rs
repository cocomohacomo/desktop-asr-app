//! アクターの認識（開始の保存、供給スレッド、終了の記録と保存、イベントのジャーナル）。

use messages::tr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, PoisonError};
use std::thread;

use contract::{Command, CommandResult, CoreEvent, RejectCode};
use domain::JobId;

use super::{Actor, Message, SavePurpose, engine, unavailable};
use crate::core::Core;
use crate::playback::PlaybackAction;
use crate::recognition::{RecognitionInput, Recognizer, StartedJob};

/// 実行中の Job の供給を止める合図。
pub(super) struct Feeding {
    pub(super) job: JobId,
    pub(super) stop: Arc<AtomicBool>,
    /// Shutdown drains queued audio into Final; explicit user cancellation does not.
    pub(super) finalize_on_stop: Arc<AtomicBool>,
}

struct RecognitionStartTarget {
    pub(super) project_path: PathBuf,
    pub(super) document_revision: String,
}

pub(super) struct PendingRecognitionStart {
    pub(super) token: u64,
    pub(super) job: JobId,
    pub(super) generation: u64,
    pub(super) engine_generation: u64,
    pub(super) project_id: String,
    pub(super) project_path: PathBuf,
    pub(super) core_revision: u64,
    pub(super) document_revision: String,
    pub(super) journal_id: String,
    pub(super) session_id: String,
    pub(super) input: RecognitionInput,
    pub(super) recognizer: Arc<dyn Recognizer>,
    pub(super) signal: engine::JournalFailureSignal,
}

#[derive(Clone)]
pub(super) struct PendingRecognitionTerminal {
    pub(super) token: u64,
    pub(super) job: JobId,
    pub(super) journal_id: String,
    pub(super) generation: u64,
    pub(super) session_id: String,
    pub(super) terminal_sequence: u64,
    pub(super) binding_staged: bool,
    resume_catchup: bool,
    pub(super) lifecycle: vdoc::RecoveryLifecycle,
}

impl Actor {
    /// 認識（全体・再認識）を始め、供給スレッドを起こす。
    pub(super) fn start_recognition(
        &mut self,
        start: impl FnOnce(&mut Core) -> Result<StartedJob, CommandResult>,
        journal_events: bool,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let Some(recognizer) = self.services.recognizer.clone() else {
            return unavailable(tr!("appActorRecognition.startRecognition"));
        };
        let durable_start = journal_events && self.services.engines.is_some();
        let target = match self.recognition_start_target(durable_start) {
            Ok(target) => target,
            Err(rejected) => return (rejected, Vec::new()),
        };
        let (job, input, mut events) = match start(&mut self.core) {
            Ok(started) => started,
            Err(rejected) => return (rejected, Vec::new()),
        };
        if self.core.stop_playback_in_lock() {
            self.perform(vec![PlaybackAction::Stop]);
            events.push(self.core.playback_event());
        }
        let journal_signal = engine::JournalFailureSignal::default();
        if durable_start {
            return self.begin_durable_recognition_start(
                job,
                input,
                recognizer,
                journal_signal,
                events,
                target.expect("durable start captured project target"),
            );
        }
        self.spawn_recognition_feeder(job, input, recognizer, &journal_signal, events)
    }

    /// 裏の再認識（分けた発話）が動いていて、`command` に認識器か別の文書が要るか。
    pub(super) fn yields_to(&self, command: &Command) -> bool {
        if !self.core.recognition.text.is_background() {
            return false;
        }
        if let Command::ExtractChunk {
            base_doc_revision,
            from,
            to,
        } = command
        {
            return self.core.is_one_chunk(*base_doc_revision, from, to);
        }
        // 切り取る保存は時刻を数え直すので、裏の再認識と並べない。
        if matches!(command, Command::Save | Command::SaveAs { .. }) {
            return self.core.trim().is_some();
        }
        matches!(
            command,
            Command::StartRecognition
                | Command::RequestReRecognition { .. }
                | Command::MergeChunks { .. }
                | Command::ReRecognizeRange { .. }
                | Command::CreateChunk { text: None, .. }
                | Command::RecutChunk { .. }
                | Command::ReRecognizeSelection { .. }
                | Command::StartRecording
                | Command::NewProject { .. }
                | Command::CloseProject { .. }
                | Command::OpenProject { .. }
                | Command::ApplyRecovery { .. }
                | Command::RecoverAsrJournal { .. }
                | Command::RecoverLeftover { .. }
                | Command::RestoreRevision { .. }
                | Command::RestoreBackup { .. }
                | Command::RestoreVoiceprints { .. }
        )
    }

    /// 裏の再認識を止める。操作は、供給が終わってから（`Message::JobFinished`）行う。
    pub(super) fn yield_text_recognition(&mut self) {
        if let Err(error) = cancel_recognizer_and_stop_feeder(
            self.services.recognizer.as_deref(),
            self.feeding.as_ref(),
        ) {
            eprintln!("app-core: 再認識を止められません: {error}");
        }
        self.core.yield_text_recognition();
    }

    /// 認識器が空いていて、文字を差し替える再認識が残っていれば、次を始める。
    pub(super) fn continue_text_recognition(&mut self) {
        if !self.core.recognition.text.has_next()
            || !self.yielded.is_empty()
            || self.core.recognition_busy()
            || self.pending_start.is_some()
            || self.pending_recovery.is_some()
            || self.opening.running
        {
            return;
        }
        let (result, mut events) = self.start_recognition(
            |core| {
                core.start_text_recognition().ok_or_else(|| {
                    CommandResult::rejected(
                        RejectCode::NoTargetSegment,
                        tr!("appActorRecognition.continueTextRecognition"),
                    )
                })
            },
            false,
        );
        if result != CommandResult::Accepted {
            events.extend(self.core.abandon_selection());
        }
        self.broadcast(&events);
    }

    fn recognition_start_target(
        &self,
        durable_start: bool,
    ) -> Result<Option<RecognitionStartTarget>, CommandResult> {
        if !durable_start {
            return Ok(None);
        }
        let project = self.core.project_state();
        let Some(path) = project.path().map(Path::to_path_buf) else {
            return Err(CommandResult::rejected(
                RejectCode::SaveLocationRequired,
                tr!("appActorRecognition.recognitionStartTarget"),
            ));
        };
        if let Some(reason) = self.core.read_only() {
            return Err(CommandResult::rejected(
                RejectCode::Locked,
                tr!(
                    "appActorRecognition.recognitionStartTarget2",
                    reason = reason
                ),
            ));
        }
        if project.is_saving() {
            return Err(CommandResult::rejected(
                RejectCode::Saving,
                tr!("appActorRecognition.recognitionStartTarget3"),
            ));
        }
        let Some(revision) = project.base_revision() else {
            return Err(CommandResult::rejected(
                RejectCode::SaveLocationRequired,
                tr!("appActorRecognition.recognitionStartTarget4"),
            ));
        };
        Ok(Some(RecognitionStartTarget {
            project_path: path,
            document_revision: revision.as_str().to_owned(),
        }))
    }

    #[allow(clippy::too_many_lines)] // 文言の引数を改行して書く分だけ長い
    fn begin_durable_recognition_start(
        &mut self,
        job: crate::recognition::ActiveJob,
        input: RecognitionInput,
        recognizer: Arc<dyn Recognizer>,
        journal_signal: engine::JournalFailureSignal,
        mut events: Vec<CoreEvent>,
        target: RecognitionStartTarget,
    ) -> (CommandResult, Vec<CoreEvent>) {
        if let Err(reason) =
            self.open_event_journal(job.id, job.generation.0, journal_signal.clone())
        {
            events.extend(self.core.finish_job(job.id, Some(reason.clone())));
            return (
                CommandResult::rejected(RejectCode::FileAccess, reason),
                events,
            );
        }
        let (journal_id, session_id) = {
            let active = self
                .engine
                .journal
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(active) = active.as_ref().filter(|active| active.job == job.id) else {
                let reason = tr!("appActorRecognition.beginDurableRecognitionStart").to_owned();
                drop(active);
                self.close_event_journal(job.id);
                events.extend(self.core.finish_job(job.id, Some(reason.clone())));
                return (
                    CommandResult::rejected(RejectCode::FileAccess, reason),
                    events,
                );
            };
            (active.journal_id.clone(), active.session_id.clone())
        };
        let project_id = self.core.project_state().project_id().to_string();
        let content_epoch = match self.core.ensure_content_epoch() {
            Ok(epoch) => epoch,
            Err(error) => {
                let reason = tr!(
                    "appActorRecognition.beginDurableRecognitionStart2",
                    error = error
                );
                self.close_event_journal(job.id);
                events.extend(self.core.finish_job(job.id, Some(reason.clone())));
                return (
                    CommandResult::rejected(RejectCode::FileAccess, reason),
                    events,
                );
            }
        };
        let binding = vdoc::JournalRecoveryBinding::new(vdoc::JournalRecoveryBindingInput {
            journal_id: journal_id.clone(),
            project_id: project_id.clone(),
            job_id: job.id.to_string(),
            generation: job.generation.0,
            session_id: session_id.clone(),
            document_revision: target.document_revision.clone(),
            lifecycle: vdoc::RecoveryLifecycle::Active,
            replay_policy: vdoc::RecoveryReplayPolicy::AppendOnly,
            terminal_sequence: None,
        })
        .map(|binding| binding.with_content_epoch(content_epoch));
        let binding = match binding {
            Ok(binding) => binding,
            Err(error) => {
                let reason = tr!(
                    "appActorRecognition.beginDurableRecognitionStart3",
                    error = error
                );
                self.close_event_journal(job.id);
                events.extend(self.core.finish_job(job.id, Some(reason.clone())));
                return (
                    CommandResult::rejected(RejectCode::FileAccess, reason),
                    events,
                );
            }
        };
        if let Err(error) = self.core.upsert_journal_recovery_binding(binding) {
            let reason = tr!(
                "appActorRecognition.beginDurableRecognitionStart4",
                error = error
            );
            self.close_event_journal(job.id);
            events.extend(self.core.finish_job(job.id, Some(reason.clone())));
            return (
                CommandResult::rejected(RejectCode::FileAccess, reason),
                events,
            );
        }
        let token = self.next_start_token;
        self.next_start_token = self.next_start_token.wrapping_add(1).max(1);
        self.pending_start = Some(PendingRecognitionStart {
            token,
            job: job.id,
            generation: job.generation.0,
            engine_generation: self.engine.generation(),
            project_id,
            project_path: target.project_path,
            core_revision: self.core.revision(),
            document_revision: target.document_revision,
            journal_id,
            session_id,
            input,
            recognizer,
            signal: journal_signal,
        });
        let (result, save_events) = self.save_for_recognition_start(token);
        events.extend(save_events);
        if !matches!(result, CommandResult::Accepted) {
            events.extend(self.abort_pending_recognition_start(
                token,
                tr!("appActorRecognition.beginDurableRecognitionStart5"),
            ));
            return (result, events);
        }
        (CommandResult::Accepted, events)
    }

    fn save_for_recognition_start(&mut self, token: u64) -> (CommandResult, Vec<CoreEvent>) {
        self.save_with_purpose(None, SavePurpose::RecognitionStart(token))
    }

    fn abort_pending_recognition_start(&mut self, token: u64, reason: &str) -> Vec<CoreEvent> {
        let Some(pending) = self.pending_start.take() else {
            return Vec::new();
        };
        if pending.token != token {
            self.pending_start = Some(pending);
            return Vec::new();
        }
        pending.signal.accept_events.store(false, Ordering::Release);
        pending.signal.failed.store(true, Ordering::Release);
        pending.recognizer.drain_events();
        self.close_event_journal(pending.job);
        self.core.finish_job(pending.job, Some(reason.to_owned()))
    }

    pub(super) fn finish_pending_recognition_start(
        &mut self,
        token: u64,
        saved: bool,
    ) -> Vec<CoreEvent> {
        let Some(pending) = self.pending_start.take() else {
            return Vec::new();
        };
        if pending.token != token {
            self.pending_start = Some(pending);
            return Vec::new();
        }
        // 保存中に止められた: 何も渡さずに終える。保存済みの Active の復旧情報も Cancelled にする
        // （残すと、次の起動で中断した認識として復旧を勧めてしまう）。
        if saved
            && self
                .core
                .current_job_for_journal()
                .is_some_and(|job| job.id == pending.job && job.cancelling)
        {
            return self.end_job(pending.job, None, true);
        }
        let job_matches = self
            .core
            .current_job()
            .is_some_and(|job| job.id == pending.job && job.generation.0 == pending.generation);
        let journal_matches = self
            .engine
            .journal
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|active| {
                active.job == pending.job
                    && active.generation == pending.generation
                    && active.engine_generation == pending.engine_generation
                    && active.journal_id == pending.journal_id
                    && active.session_id == pending.session_id
            });
        let binding_matches = self
            .core
            .project_state()
            .journal_recovery_bindings()
            .is_ok_and(|bindings| {
                bindings.iter().any(|binding| {
                    binding.journal_id == pending.journal_id
                        && binding.project_id == pending.project_id
                        && binding.job_id == pending.job.to_string()
                        && binding.generation == pending.generation
                        && binding.session_id == pending.session_id
                        && binding.document_revision == pending.document_revision
                        && binding.lifecycle == vdoc::RecoveryLifecycle::Active
                        && binding.terminal_sequence.is_none()
                })
            });
        let identity_matches = self.core.project_state().project_id().to_string()
            == pending.project_id
            && self.core.project_state().path() == Some(pending.project_path.as_path())
            && self.core.revision() == pending.core_revision
            && self.engine.generation() == pending.engine_generation
            && self.core.engine_usable()
            && job_matches
            && journal_matches
            && binding_matches;
        if !saved || !identity_matches {
            pending.signal.accept_events.store(false, Ordering::Release);
            pending.signal.failed.store(true, Ordering::Release);
            pending.signal.stop.store(true, Ordering::Release);
            pending.recognizer.drain_events();
            self.close_event_journal(pending.job);
            if !saved {
                self.core.mark_changed();
            }
            if saved {
                return self.core.finish_job(
                    pending.job,
                    Some(tr!("appActorRecognition.finishPendingRecognitionStart").into()),
                );
            }
            // 認識の失敗ではなく保存の失敗。認識設定ではなく保存先を見直すよう案内する。
            let mut events = self.core.finish_job(pending.job, None);
            events.push(CoreEvent::Notice {
                level: contract::NoticeLevel::Error,
                code: "asrStartNotSaved".into(),
                message: tr!("appActorRecognition.finishPendingRecognitionStart2").into(),
            });
            return events;
        }
        let signal = pending.signal.clone();
        self.spawn_recognition_feeder(
            crate::recognition::ActiveJob {
                id: pending.job,
                generation: domain::Generation(pending.generation),
                cancelling: false,
            },
            pending.input,
            pending.recognizer,
            &signal,
            Vec::new(),
        )
        .1
    }

    fn spawn_recognition_feeder(
        &mut self,
        job: crate::recognition::ActiveJob,
        input: RecognitionInput,
        recognizer: Arc<dyn Recognizer>,
        journal_signal: &engine::JournalFailureSignal,
        mut events: Vec<CoreEvent>,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let stop = Arc::clone(&journal_signal.stop);
        let finalize_on_stop = Arc::clone(&journal_signal.finalize_on_stop);
        self.feeding = Some(Feeding {
            job: job.id,
            stop: Arc::clone(&stop),
            finalize_on_stop: Arc::clone(&finalize_on_stop),
        });
        let sender = self.sender.clone();
        let generation = self.engine.generation();
        let recognizer_on_spawn_failure = Arc::clone(&recognizer);
        let signal_for_worker = (*journal_signal).clone();
        let input_mode = self.core.rerecognition_input_mode();
        let meeting = self.core.recognizes_audio_as_meeting();
        let spawned = thread::Builder::new()
            .name("asr-feed".into())
            .spawn(move || {
                signal_for_worker
                    .accept_events
                    .store(true, Ordering::Release);
                let result = guarded(&sender, generation, || {
                    let damaged = |damage| {
                        let _ = sender.send(Message::AudioDamaged(damage));
                    };
                    if meeting {
                        recognizer.set_next_meeting();
                    } else if let Some(mode) = &input_mode {
                        recognizer.set_next_input_mode(mode);
                    }
                    let result = feed(
                        recognizer.as_ref(),
                        &input,
                        meeting,
                        &stop,
                        &finalize_on_stop,
                        &damaged,
                    );
                    if signal_for_worker.failed.load(Ordering::Acquire) {
                        let _ = recognizer.finish();
                        Err(tr!("appActorRecognition.spawnRecognitionFeeder").into())
                    } else {
                        result
                    }
                });
                drain_recognizer_before_job_finished(
                    recognizer.as_ref(),
                    &sender,
                    generation,
                    job.id,
                    result,
                );
            });
        match spawned {
            Ok(worker) => self.feed_workers.push(worker),
            Err(error) => {
                journal_signal.accept_events.store(false, Ordering::Release);
                journal_signal.failed.store(true, Ordering::Release);
                self.feeding = None;
                recognizer_on_spawn_failure.drain_events();
                self.close_event_journal(job.id);
                events.extend(self.core.finish_job(job.id, Some(error.to_string())));
                return (CommandResult::Accepted, events);
            }
        }
        (CommandResult::Accepted, events)
    }

    pub(super) fn job_finished(&mut self, job: JobId, error: Option<String>, resume_catchup: bool) {
        let events = self.end_job(job, error, resume_catchup);
        self.broadcast(&events);
    }

    /// Job を終え、耐久ジャーナルの終了境界を保存し始める。
    fn end_job(
        &mut self,
        job: JobId,
        error: Option<String>,
        resume_catchup: bool,
    ) -> Vec<CoreEvent> {
        let cancelled = self
            .core
            .current_job_for_journal()
            .is_some_and(|active| active.id == job && active.cancelling);
        if self
            .feeding
            .as_ref()
            .is_some_and(|feeding| feeding.job == job)
        {
            self.feeding = None;
        }

        // Cancellation is finalized only here, after the feeder has stopped and
        // its recognizer callback drain has completed. Preserve feeder errors: a failed
        // cancellation must not manufacture a durable Cancelled terminal state.
        let mut completion_error = error;
        let terminal = if completion_error.is_none() {
            match self.append_terminal_record(job) {
                Ok(terminal) => terminal,
                Err(reason) => {
                    completion_error = Some(reason);
                    None
                }
            }
        } else {
            None
        };

        let mut events = self.core.finish_job(job, completion_error);
        let (more, actions) = self.core.playback_after_change();
        events.extend(more);
        events.extend(self.perform(actions));

        if let Some((journal_id, generation, session_id, terminal_sequence)) = terminal {
            let token = self.next_start_token;
            self.next_start_token = self.next_start_token.wrapping_add(1).max(1);
            self.pending_terminal = Some(PendingRecognitionTerminal {
                token,
                job,
                journal_id,
                generation,
                session_id,
                terminal_sequence,
                binding_staged: false,
                resume_catchup,
                lifecycle: if cancelled {
                    vdoc::RecoveryLifecycle::Cancelled
                } else {
                    vdoc::RecoveryLifecycle::Completed
                },
            });
            if !self.core.project_state().is_saving() {
                events.extend(self.start_pending_recognition_terminal_save(token));
            }
        } else {
            self.close_event_journal(job);
            if resume_catchup {
                events.extend(self.start_catchup());
            }
        }
        events
    }

    /// Drain every durable semantic record, then append the terminal boundary.
    /// The binding transition is staged separately so an older in-flight save can finish first.
    fn append_terminal_record(
        &mut self,
        job: JobId,
    ) -> Result<Option<(String, u64, String, u64)>, String> {
        let identity = {
            let active = self
                .engine
                .journal
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(session) = active.as_ref() else {
                return Ok(None);
            };
            if session.job != job {
                return Err(tr!("appActorRecognition.appendTerminalRecord").into());
            }
            (
                session.journal_id.clone(),
                session.generation,
                session.session_id.clone(),
            )
        };

        let active_binding = self
            .core
            .project_state()
            .journal_recovery_bindings()
            .map_err(|error| tr!("appActorRecognition.appendTerminalRecord2", error = error))?
            .into_iter()
            .find(|binding| {
                binding.journal_id == identity.0
                    && binding.job_id == job.to_string()
                    && binding.generation == identity.1
                    && binding.session_id == identity.2
                    && binding.lifecycle == vdoc::RecoveryLifecycle::Active
                    && binding.terminal_sequence.is_none()
            })
            .ok_or_else(|| tr!("appActorRecognition.appendTerminalRecord3").to_owned())?;

        // The callback shares this mutex. Closing acceptance under the same lock
        // waits for any in-flight append and prevents a new append between drain and
        // terminal marker, so every accepted durable event is applied before completion.
        {
            let mut active = self
                .engine
                .journal
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(session) = active.as_mut() else {
                return Err(tr!("appActorRecognition.appendTerminalRecord4").into());
            };
            if session.job != job
                || session.journal_id != identity.0
                || session.generation != identity.1
                || session.session_id != identity.2
            {
                return Err(tr!("appActorRecognition.appendTerminalRecord5").into());
            }
            session.stop_accepting_events();
        }

        self.drain_active_event_journal()?;

        let terminal_sequence = {
            let mut active = self
                .engine
                .journal
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(session) = active.as_mut() else {
                return Err(tr!("appActorRecognition.appendTerminalRecord4").into());
            };
            if session.job != job
                || session.journal_id != identity.0
                || session.generation != identity.1
                || session.session_id != identity.2
            {
                return Err(tr!("appActorRecognition.appendTerminalRecord5").into());
            }
            session.append_terminal().map_err(|error| {
                session.fail();
                tr!("appActorRecognition.appendTerminalRecord6", error = error)
            })?
        };

        // Keep the exact Active binding identity available for the later transition.
        debug_assert_eq!(active_binding.session_id, identity.2);
        Ok(Some((
            identity.0,
            identity.1,
            identity.2,
            terminal_sequence,
        )))
    }

    pub(super) fn start_pending_recognition_terminal_save(&mut self, token: u64) -> Vec<CoreEvent> {
        let Some(pending) = self.pending_terminal.as_ref() else {
            return Vec::new();
        };
        if pending.token != token || pending.binding_staged || self.core.project_state().is_saving()
        {
            return Vec::new();
        }
        let pending = pending.clone();
        let binding = match self.core.project_state().journal_recovery_bindings() {
            Ok(bindings) => bindings.into_iter().find(|binding| {
                binding.journal_id == pending.journal_id
                    && binding.job_id == pending.job.to_string()
                    && binding.generation == pending.generation
                    && binding.session_id == pending.session_id
                    && binding.lifecycle == vdoc::RecoveryLifecycle::Active
                    && binding.terminal_sequence.is_none()
            }),
            Err(error) => {
                return self.rollback_pending_recognition_terminal_with_error(
                    token,
                    tr!("appActorRecognition.appendTerminalRecord2", error = error),
                );
            }
        };
        let Some(binding) = binding else {
            return self.rollback_pending_recognition_terminal_with_error(
                token,
                tr!("appActorRecognition.appendTerminalRecord3"),
            );
        };
        // Clone the validated Active binding so immutable ownership metadata,
        // including the semantic content epoch, survives the terminal transition.
        let mut completed = binding;
        completed.lifecycle = pending.lifecycle;
        completed.terminal_sequence = Some(pending.terminal_sequence);
        if let Err(error) = self.core.upsert_journal_recovery_binding(completed) {
            return self.rollback_pending_recognition_terminal_with_error(
                token,
                tr!(
                    "appActorRecognition.startPendingRecognitionTerminalSave",
                    error = error
                ),
            );
        }
        if let Some(pending) = self.pending_terminal.as_mut() {
            if pending.token != token {
                return Vec::new();
            }
            pending.binding_staged = true;
        }
        let (result, events) =
            self.save_with_purpose(None, SavePurpose::RecognitionTerminal(token));
        if !matches!(result, CommandResult::Accepted) {
            let mut rollback = self.rollback_pending_recognition_terminal(token);
            rollback.extend(events);
            return rollback;
        }
        events
    }

    fn rollback_pending_recognition_terminal_with_error(
        &mut self,
        token: u64,
        reason: impl Into<String>,
    ) -> Vec<CoreEvent> {
        let reason = reason.into();
        let mut events = self.rollback_pending_recognition_terminal(token);
        events.push(CoreEvent::Notice {
            level: contract::NoticeLevel::Error,
            code: "asrFailed".into(),
            message: tr!(
                "appActorRecognition.rollbackPendingRecognitionTerminalWithError",
                reason = reason
            ),
        });
        events
    }

    pub(super) fn finish_pending_recognition_terminal(
        &mut self,
        token: u64,
        saved: bool,
    ) -> Vec<CoreEvent> {
        let Some(pending) = self.pending_terminal.take() else {
            return Vec::new();
        };
        if pending.token != token {
            self.pending_terminal = Some(pending);
            return Vec::new();
        }
        let mut events = if saved {
            Vec::new()
        } else {
            self.rollback_pending_recognition_terminal_state(&pending)
        };
        self.close_event_journal(pending.job);
        if pending.resume_catchup {
            events.extend(self.start_catchup());
        }
        events
    }

    fn rollback_pending_recognition_terminal(&mut self, token: u64) -> Vec<CoreEvent> {
        let Some(pending) = self.pending_terminal.take() else {
            return Vec::new();
        };
        if pending.token != token {
            self.pending_terminal = Some(pending);
            return Vec::new();
        }
        let mut events = self.rollback_pending_recognition_terminal_state(&pending);
        self.close_event_journal(pending.job);
        if pending.resume_catchup {
            events.extend(self.start_catchup());
        }
        events
    }

    fn rollback_pending_recognition_terminal_state(
        &mut self,
        pending: &PendingRecognitionTerminal,
    ) -> Vec<CoreEvent> {
        if !pending.binding_staged {
            return vec![CoreEvent::Notice {
                level: contract::NoticeLevel::Error,
                code: "asrFailed".into(),
                message: tr!("appActorRecognition.rollbackPendingRecognitionTerminalState").into(),
            }];
        }
        match self
            .core
            .rollback_journal_recovery_binding(&pending.journal_id, pending.terminal_sequence)
        {
            Ok(true) => vec![CoreEvent::Notice {
                level: contract::NoticeLevel::Warning,
                code: "asrFailed".into(),
                message: tr!("appActorRecognition.rollbackPendingRecognitionTerminalState2").into(),
            }],
            Ok(false) => vec![CoreEvent::Notice {
                level: contract::NoticeLevel::Error,
                code: "asrFailed".into(),
                message: tr!("appActorRecognition.rollbackPendingRecognitionTerminalState3").into(),
            }],
            Err(error) => vec![CoreEvent::Notice {
                level: contract::NoticeLevel::Error,
                code: "asrFailed".into(),
                message: tr!(
                    "appActorRecognition.rollbackPendingRecognitionTerminalState4",
                    error = error
                ),
            }],
        }
    }

    fn drain_active_event_journal(&mut self) -> Result<(), String> {
        loop {
            let next = {
                let mut active = self
                    .engine
                    .journal
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let Some(session) = active.as_mut() else {
                    return Ok(());
                };
                if !self.core.current_job_for_journal().is_some_and(|job| {
                    job.id == session.job && job.generation.0 == session.generation
                }) {
                    session.fail();
                    return Err(tr!("appActorRecognition.drainActiveEventJournal").into());
                }
                let applied = self
                    .core
                    .project_state()
                    .applied_event_sequence(&session.journal_id)
                    .map_err(|error| {
                        session.fail();
                        error.to_string()
                    })?;
                let record = session
                    .journal
                    .next_record_after(applied)
                    .map_err(|error| {
                        session.fail();
                        error.to_string()
                    })?;
                record.map(|record| (session.job, session.journal_id.clone(), record))
            };
            let Some((job, journal_id, record)) = next else {
                break;
            };
            let Some(event) = record.event else {
                self.fail_event_journal(job);
                return Err(tr!("appActorRecognition.drainActiveEventJournal2").into());
            };
            let applied = self.core.apply_journaled_event(
                &journal_id,
                record.generation,
                record.sequence,
                event,
            );
            let (_, events) = applied.map_err(|error| {
                self.fail_event_journal(job);
                error.to_string()
            })?;
            self.broadcast(&events);
        }
        Ok(())
    }

    pub(super) fn fail_event_journal(&mut self, job: JobId) {
        let active = self
            .engine
            .journal
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(session) = active.as_ref().filter(|session| session.job == job) {
            session.fail();
        }
    }

    fn open_event_journal(
        &mut self,
        job: JobId,
        generation: u64,
        signal: engine::JournalFailureSignal,
    ) -> Result<(), String> {
        let asr_dir = self
            .maintenance
            .asr_dir()
            .ok_or_else(|| tr!("appActorRecognition.openEventJournal").to_owned())?;
        let mut active = self
            .engine
            .journal
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if active.is_some() {
            return Err(tr!("appActorRecognition.openEventJournal2").into());
        }
        let project_id = self.core.project_state().project_id().to_string();
        let journal = engine::ActiveJournal::open(
            &asr_dir,
            &project_id,
            job,
            generation,
            self.engine.generation(),
            signal,
        )
        .map_err(|error| tr!("appActorRecognition.openEventJournal3", error = error))?;
        *active = Some(journal);
        Ok(())
    }

    pub(super) fn close_event_journal(&mut self, job: JobId) {
        let mut active = self
            .engine
            .journal
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if active.as_ref().is_some_and(|session| session.job == job) {
            active.take();
        }
    }
}

/// 1 秒ずつ供給する（取り消しを早く反映するため）。最後に確定を待つ。
pub(super) fn feed(
    recognizer: &dyn Recognizer,
    input: &RecognitionInput,
    meeting: bool,
    stop: &AtomicBool,
    finalize_on_stop: &AtomicBool,
    damaged: &dyn Fn(crate::feeding::Damage),
) -> Result<(), String> {
    let mut proceed = |_| !stop.load(Ordering::Acquire);
    let fed =
        crate::feeding::supply(recognizer, input, meeting, &mut proceed, &|_| {}).map(|damage| {
            if damage.message().is_some() {
                damaged(damage);
            }
        });
    if stop.load(Ordering::Acquire) {
        if finalize_on_stop.load(Ordering::Acquire) {
            // Shutdown is not an explicit cancellation. Flush samples already accepted
            // by the engine so their Final events precede JobFinished.
            recognizer.finish()?;
        }
        return fed;
    }
    fed?;
    recognizer.finish()
}

/// 認識器の呼び出しを panic から守る。落ちたらアクターへ知らせ（作り直す）、失敗として返す。
pub(super) fn guarded<T>(
    sender: &Sender<Message>,
    generation: u64,
    call: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(call)).unwrap_or_else(|_| {
        let _ = sender.send(Message::EnginePanicked(generation));
        Err(tr!("appActorRecognition.guarded").into())
    })
}

/// Drain callbacks before publishing the terminal feeder message.
///
/// This preserves FIFO ordering in the Actor mailbox: every callback accepted by
/// the recognizer's drain is enqueued before `JobFinished` can be observed.
fn drain_recognizer_before_job_finished(
    recognizer: &dyn Recognizer,
    sender: &Sender<Message>,
    generation: u64,
    job: JobId,
    result: Result<(), String>,
) {
    let drained = guarded(sender, generation, || {
        recognizer.drain_events();
        Ok(())
    });
    let result = result.and(drained);
    if result.is_ok() {
        let _ = sender.send(Message::InputModeUsed(recognizer.input_mode_used()));
    }
    let _ = sender.send(Message::JobFinished(job, result.err()));
}

/// Cancel the recognizer before releasing the feeder. If cancellation fails, request
/// finalization before publishing stop so accepted samples are not silently discarded.
pub(super) fn cancel_recognizer_and_stop_feeder(
    recognizer: Option<&dyn Recognizer>,
    feeding: Option<&Feeding>,
) -> Result<(), String> {
    let result = recognizer.map_or(Ok(()), Recognizer::cancel);
    if result.is_err()
        && let Some(feeding) = feeding
    {
        feeding.finalize_on_stop.store(true, Ordering::Release);
    }
    if let Some(feeding) = feeding {
        feeding.stop.store(true, Ordering::Release);
    }
    result
}

#[cfg(test)]
mod feeder_stop_tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    struct StopAfterFirstFeed {
        stop: Arc<AtomicBool>,
        feeds: AtomicUsize,
        finishes: AtomicUsize,
    }

    impl Recognizer for StopAfterFirstFeed {
        fn new_session(&self) -> Result<(), String> {
            Ok(())
        }

        fn feed(&self, _samples: Vec<f32>) -> Result<(), String> {
            self.feeds.fetch_add(1, Ordering::Relaxed);
            self.stop.store(true, Ordering::Release);
            Ok(())
        }

        fn finish(&self) -> Result<(), String> {
            self.finishes.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }

        fn cancel(&self) -> Result<(), String> {
            Ok(())
        }
    }

    fn run_stopped_feeder(finalize_on_stop: bool) -> (usize, usize) {
        let stop = Arc::new(AtomicBool::new(false));
        let recognizer = StopAfterFirstFeed {
            stop: Arc::clone(&stop),
            feeds: AtomicUsize::new(0),
            finishes: AtomicUsize::new(0),
        };
        let input = RecognitionInput::Samples(vec![0.0; asr_adapter::SAMPLE_RATE * 2].into());
        let finalize = AtomicBool::new(finalize_on_stop);

        feed(&recognizer, &input, false, &stop, &finalize, &|_| {}).unwrap();
        (
            recognizer.feeds.load(Ordering::Relaxed),
            recognizer.finishes.load(Ordering::Relaxed),
        )
    }

    #[test]
    fn explicit_cancellation_stops_without_flushing_a_final() {
        let (feeds, finishes) = run_stopped_feeder(false);
        assert_eq!(feeds, 1, "the feeder must stop after the in-flight chunk");
        assert_eq!(finishes, 0, "explicit cancellation must not finalize audio");
    }

    #[test]
    fn failed_cancel_fallback_finishes_already_accepted_audio() {
        let (feeds, finishes) = run_stopped_feeder(true);
        assert_eq!(feeds, 1, "the feeder must stop after the in-flight chunk");
        assert_eq!(
            finishes, 1,
            "fallback must finalize accepted audio exactly once"
        );
    }
}

#[cfg(test)]
mod cancellation_mailbox_order_tests {
    use super::super::asr_lane::{AsrMailboxMetrics, send_asr};
    use super::*;
    use asr_adapter::Delivery;
    use std::sync::mpsc;

    struct DrainEmitsFinal {
        sender: Sender<Message>,
        metrics: Arc<AsrMailboxMetrics>,
    }

    impl Recognizer for DrainEmitsFinal {
        fn new_session(&self) -> Result<(), String> {
            Ok(())
        }

        fn feed(&self, _samples: Vec<f32>) -> Result<(), String> {
            Ok(())
        }

        fn finish(&self) -> Result<(), String> {
            Ok(())
        }

        fn cancel(&self) -> Result<(), String> {
            Ok(())
        }

        fn drain_events(&self) {
            let mut event =
                asr_adapter::AsrEvent::new(asr_adapter::EventKind::Final, "drained-final");
            event.seq = 41;
            send_asr(
                &self.sender,
                None,
                Delivery::Event(event),
                None,
                &self.metrics,
            );
        }

        fn input_mode_used(&self) -> Option<String> {
            Some("mock".into())
        }
    }

    #[test]
    fn drained_final_is_enqueued_before_input_mode_and_job_finished() {
        let (sender, receiver) = mpsc::channel();
        let metrics = Arc::new(AsrMailboxMetrics::default());
        let recognizer = DrainEmitsFinal {
            sender: sender.clone(),
            metrics: Arc::clone(&metrics),
        };
        let job = JobId::parse("job0000000000001").unwrap();

        drain_recognizer_before_job_finished(&recognizer, &sender, 3, job, Ok(()));

        let mut messages = receiver.try_iter();
        match messages.next().expect("drained callback must be first") {
            Message::AsrWake => {
                let mut queued = metrics.take_next().expect("drained Final");
                let Some(Delivery::Event(event)) = queued.delivery.as_deref() else {
                    panic!("drain must enqueue the Final callback");
                };
                assert_eq!(event.kind, asr_adapter::EventKind::Final);
                assert_eq!(event.seq, 41);
                queued.mark_applied(false);
            }
            _ => panic!("expected drained ASR callback first"),
        }
        assert!(matches!(
            messages.next(),
            Some(Message::InputModeUsed(Some(mode))) if mode == "mock"
        ));
        assert!(matches!(
            messages.next(),
            Some(Message::JobFinished(finished, None)) if finished == job
        ));
        assert!(messages.next().is_none());
        assert_eq!(metrics.snapshot().pending, 0);
    }
}

#[cfg(test)]
mod cancellation_stop_order_tests {
    use super::*;
    use std::sync::Mutex;

    struct OrderedCancel {
        order: Arc<Mutex<Vec<&'static str>>>,
        fail: bool,
    }

    impl Recognizer for OrderedCancel {
        fn new_session(&self) -> Result<(), String> {
            Ok(())
        }

        fn feed(&self, _samples: Vec<f32>) -> Result<(), String> {
            Ok(())
        }

        fn finish(&self) -> Result<(), String> {
            Ok(())
        }

        fn cancel(&self) -> Result<(), String> {
            self.order.lock().unwrap().push("cancel");
            if self.fail {
                Err("cancel failed".into())
            } else {
                Ok(())
            }
        }
    }

    fn feeding() -> Feeding {
        Feeding {
            job: JobId::parse("job0000000000001").unwrap(),
            stop: Arc::new(AtomicBool::new(false)),
            finalize_on_stop: Arc::new(AtomicBool::new(false)),
        }
    }

    #[test]
    fn successful_cancel_happens_before_feeder_stop_without_finalization() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let recognizer = OrderedCancel {
            order: Arc::clone(&order),
            fail: false,
        };
        let feeding = feeding();
        assert!(cancel_recognizer_and_stop_feeder(Some(&recognizer), Some(&feeding)).is_ok());
        assert_eq!(*order.lock().unwrap(), vec!["cancel"]);
        assert!(feeding.stop.load(Ordering::Acquire));
        assert!(!feeding.finalize_on_stop.load(Ordering::Acquire));
    }

    #[test]
    fn failed_cancel_enables_finalization_before_stopping_feeder() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let recognizer = OrderedCancel {
            order: Arc::clone(&order),
            fail: true,
        };
        let feeding = feeding();
        assert_eq!(
            cancel_recognizer_and_stop_feeder(Some(&recognizer), Some(&feeding)),
            Err("cancel failed".into())
        );
        assert_eq!(*order.lock().unwrap(), vec!["cancel"]);
        assert!(feeding.finalize_on_stop.load(Ordering::Acquire));
        assert!(feeding.stop.load(Ordering::Acquire));
    }
}
