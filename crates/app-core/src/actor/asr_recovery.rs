//! 中断した認識の復旧（耐久ジャーナルの検査済みの記録を、保存を挟みながら文書へ戻す）。

use messages::tr;
use std::path::Path;

use contract::{Command, CommandResult, CoreEvent, RejectCode};

use super::{Actor, Message, SavePurpose, engine};

pub(super) struct PendingJournalRecovery {
    pub(super) token: u64,
    pub(super) project_id: String,
    pub(super) plan: crate::project::JournalRecoveryPlan,
    pub(super) boundary_save: bool,
}

const MAX_RECORDS_PER_TURN: usize = 128;

fn restart_recovery_notice(code: &str, message: String) -> CoreEvent {
    CoreEvent::Notice {
        level: contract::NoticeLevel::Warning,
        code: code.into(),
        message,
    }
}

fn restart_recovery_completed(code: &str, message: String) -> CoreEvent {
    CoreEvent::Notice {
        level: contract::NoticeLevel::Info,
        code: code.into(),
        message,
    }
}

impl Actor {
    /// Start a user-confirmed restart recovery for one exact journal ID from the
    /// current project's read-only inspection catalog. The actor remains the sole writer.
    #[allow(clippy::too_many_lines)] // Identity checks and lifecycle-specific setup stay adjacent.
    pub(super) fn recover_asr_journal(
        &mut self,
        journal_id: &str,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let reject = |code, message: String| (CommandResult::rejected(code, message), Vec::new());
        if self.pending_recovery.is_some() {
            return reject(
                RejectCode::Locked,
                tr!("appActorAsrRecovery.recoverAsrJournal").into(),
            );
        }
        let project = self.core.project_state();
        let Some(project_path) = project.path().map(Path::to_path_buf) else {
            return reject(
                RejectCode::ProjectUnreadable,
                tr!("appActorAsrRecovery.recoverAsrJournal2").into(),
            );
        };
        if self.held_lock.as_ref().map(|(path, _)| path) != Some(&project_path) {
            return reject(
                RejectCode::Locked,
                tr!("appActorAsrRecovery.recoverAsrJournal3").into(),
            );
        }
        if self.core.read_only_rejection(&Command::Save).is_some()
            || project.is_dirty()
            || project.is_saving()
            || self.core.recording.is_some()
            || self.core.recognition.job.is_some()
            || self.core.recognition.rerecognition.is_some()
            || self.pending_terminal.is_some()
            || self.pending_start.is_some()
            || self.core.audio_tail_rejection().is_some()
        {
            return reject(
                RejectCode::Locked,
                tr!("appActorAsrRecovery.recoverAsrJournal4").into(),
            );
        }
        let Some(directory) = self
            .maintenance
            .asr_dir()
            .map(|dir| engine::journal_dir(&dir))
        else {
            return reject(
                RejectCode::FileAccess,
                tr!("appActorAsrRecovery.recoverAsrJournal5").into(),
            );
        };
        let project_id = project.project_id().to_string();
        let candidates =
            match asr_adapter::discover_owned_journals_for_project(&directory, &project_id) {
                Ok(candidates) => candidates,
                Err(error) => {
                    return reject(
                        RejectCode::FileAccess,
                        tr!("appActorAsrRecovery.recoverAsrJournal6", error = error),
                    );
                }
            };
        let Some(candidate) = candidates
            .into_iter()
            .find(|candidate| candidate.journal_id == journal_id)
        else {
            return reject(
                RejectCode::StaleRevision,
                tr!("appActorAsrRecovery.recoverAsrJournal7").into(),
            );
        };
        let bindings = match project.journal_recovery_bindings() {
            Ok(bindings) => bindings,
            Err(error) => {
                return reject(
                    RejectCode::ProjectUnreadable,
                    tr!("appActorAsrRecovery.recoverAsrJournal8", error = error),
                );
            }
        };
        let Some(binding) = bindings
            .into_iter()
            .find(|binding| binding.journal_id == journal_id)
        else {
            return reject(
                RejectCode::ProjectUnreadable,
                tr!("appActorAsrRecovery.recoverAsrJournal9").into(),
            );
        };
        if candidate.session_id.as_deref() != Some(binding.session_id.as_str())
            || candidate.owner.project_id != binding.project_id
            || candidate.owner.job_id != binding.job_id
            || candidate.owner.generation != binding.generation
            || binding.project_id != project_id
        {
            return reject(
                RejectCode::ProjectUnreadable,
                tr!("appActorAsrRecovery.recoverAsrJournal10").into(),
            );
        }
        if binding.content_epoch.as_deref().is_none()
            || project
                .content_epoch()
                .ok()
                .flatten()
                .map(|epoch| epoch.to_string())
                != binding.content_epoch
            || binding.replay_policy != vdoc::RecoveryReplayPolicy::AppendOnly
            || !matches!(
                binding.lifecycle,
                vdoc::RecoveryLifecycle::Active
                    | vdoc::RecoveryLifecycle::Interrupted
                    | vdoc::RecoveryLifecycle::Completed
            )
        {
            return reject(
                RejectCode::StaleRevision,
                tr!("appActorAsrRecovery.recoverAsrJournal11").into(),
            );
        }
        let cursor = match project.applied_event_sequence(journal_id) {
            Ok(cursor) => cursor,
            Err(error) => {
                return reject(
                    RejectCode::ProjectUnreadable,
                    tr!("appActorAsrRecovery.recoverAsrJournal12", error = error),
                );
            }
        };
        let reader =
            match asr_adapter::open_owned_journal_reader(&candidate.path, &candidate.owner, cursor)
            {
                Ok(reader) => reader,
                Err(error) => {
                    return reject(
                        RejectCode::FileAccess,
                        tr!("appActorAsrRecovery.recoverAsrJournal13", error = error),
                    );
                }
            };
        if cursor >= reader.last_sequence() {
            return reject(
                RejectCode::StaleRevision,
                tr!("appActorAsrRecovery.recoverAsrJournal14").into(),
            );
        }
        if reader.journal_id() != journal_id
            || reader.session_id() != Some(binding.session_id.as_str())
            || reader.snapshot_applied_sequence() != cursor
        {
            return reject(
                RejectCode::StaleRevision,
                tr!("appActorAsrRecovery.recoverAsrJournal15").into(),
            );
        }
        // Invalidate any project-open worker that started before this transaction.
        self.opening.supersede();
        if std::mem::take(&mut self.opening.running) {
            // 読み終えても結果は捨てるので、進み具合もここで消す。
            self.broadcast(&[super::file_progress(contract::FileOperation::Open, None)]);
        }
        let plan = if binding.lifecycle == vdoc::RecoveryLifecycle::Active {
            match self.core.stage_interrupted_journal_plan(&binding, reader) {
                Ok(plan) => plan,
                Err(error) => {
                    return reject(
                        RejectCode::ProjectUnreadable,
                        tr!("appActorAsrRecovery.recoverAsrJournal16", error = error),
                    );
                }
            }
        } else {
            drop(reader);
            match self
                .core
                .open_journal_recovery_plan(&candidate.path, &binding)
            {
                Ok(plan) => plan,
                Err(error) => {
                    return reject(
                        RejectCode::ProjectUnreadable,
                        tr!("appActorAsrRecovery.recoverAsrJournal17", error = error),
                    );
                }
            }
        };
        let token = self.next_recovery_token;
        self.next_recovery_token = self.next_recovery_token.wrapping_add(1).max(1);
        let boundary_save = binding.lifecycle == vdoc::RecoveryLifecycle::Active;
        self.pending_recovery = Some(PendingJournalRecovery {
            token,
            project_id,
            plan,
            boundary_save,
        });
        if boundary_save {
            let (result, events) =
                self.save_with_purpose(None, SavePurpose::RecoveryBoundary(token));
            if !matches!(result, CommandResult::Accepted) {
                self.pending_recovery = None;
                return (result, events);
            }
            (CommandResult::Accepted, events)
        } else {
            (CommandResult::Accepted, self.replay_pending_journal(token))
        }
    }

    /// Replay records sequentially while the plan retains the validated shared journal lock.
    /// Any failure leaves the source journal and owner sidecar untouched.
    pub(super) fn replay_pending_journal(&mut self, token: u64) -> Vec<CoreEvent> {
        let Some(pending) = self.pending_recovery.as_ref() else {
            return Vec::new();
        };
        if pending.token != token
            || pending.project_id != self.core.project_state().project_id().to_string()
        {
            self.pending_recovery = None;
            return vec![restart_recovery_notice(
                "asrRecoveryFailed",
                tr!("appActorAsrRecovery.replayPendingJournal").into(),
            )];
        }
        let mut events = Vec::new();
        if let Some(pending) = self.pending_recovery.as_mut()
            && let Err(error) = self.core.restore_recovery_context(&mut pending.plan)
        {
            self.pending_recovery = None;
            return vec![restart_recovery_notice(
                "asrRecoveryFailed",
                tr!("appActorAsrRecovery.replayPendingJournal2", error = error),
            )];
        }
        let mut processed = 0_usize;
        loop {
            let next = if let Some(pending) = self.pending_recovery.as_mut() {
                pending.plan.next_record()
            } else {
                events.push(restart_recovery_notice(
                    "asrRecoveryFailed",
                    tr!("appActorAsrRecovery.replayPendingJournal3").into(),
                ));
                return events;
            };
            match next {
                Ok(Some(record)) => {
                    let result = {
                        let pending = self
                            .pending_recovery
                            .as_ref()
                            .expect("pending recovery remains present");
                        self.core
                            .apply_recovered_journal_record(&pending.plan, record)
                    };
                    match result {
                        Ok((_, mut applied_events)) => {
                            events.append(&mut applied_events);
                            processed += 1;
                            if processed >= MAX_RECORDS_PER_TURN {
                                if self.sender.send(Message::ContinueRecovery(token)).is_err() {
                                    self.pending_recovery = None;
                                    events.push(restart_recovery_notice(
                                        "asrRecoveryFailed",
                                        tr!("appActorAsrRecovery.replayPendingJournal4").into(),
                                    ));
                                }
                                return events;
                            }
                        }
                        Err(error) => {
                            self.pending_recovery = None;
                            events.push(restart_recovery_notice(
                                "asrRecoveryFailed",
                                tr!("appActorAsrRecovery.replayPendingJournal5", error = error),
                            ));
                            return events;
                        }
                    }
                }
                Ok(None) => break,
                Err(error) => {
                    self.pending_recovery = None;
                    events.push(restart_recovery_notice(
                        "asrRecoveryFailed",
                        tr!("appActorAsrRecovery.replayPendingJournal2", error = error),
                    ));
                    return events;
                }
            }
        }
        let (result, mut save_events) =
            self.save_with_purpose(None, SavePurpose::RecoveryFinal(token));
        events.append(&mut save_events);
        if !matches!(result, CommandResult::Accepted) {
            self.pending_recovery = None;
            events.push(restart_recovery_notice(
                "asrRecoveryFailed",
                tr!("appActorAsrRecovery.replayPendingJournal6").into(),
            ));
        }
        events
    }

    pub(super) fn verify_pending_recovery_save(
        &mut self,
        token: u64,
        boundary: bool,
        result: &Result<vdoc::SaveOutcome, vdoc::VdocError>,
    ) -> Result<(), String> {
        let pending = self
            .pending_recovery
            .as_mut()
            .ok_or_else(|| tr!("appActorAsrRecovery.verifyPendingRecoverySave").to_owned())?;
        if pending.token != token
            || pending.project_id != self.core.project_state().project_id().to_string()
            || pending.boundary_save != boundary
        {
            return Err(tr!("appActorAsrRecovery.verifyPendingRecoverySave2").into());
        }
        let outcome = result.as_ref().map_err(std::string::ToString::to_string)?;
        if boundary {
            self.core
                .verify_interrupted_recovery_save(outcome, &mut pending.plan)
                .map_err(|error| error.to_string())
        } else {
            self.core
                .verify_recovered_journal_save(outcome, &pending.plan)
                .map_err(|error| error.to_string())
        }
    }

    pub(super) fn finish_recovery_save(
        &mut self,
        token: u64,
        boundary: bool,
        verified: Result<(), String>,
    ) -> Vec<CoreEvent> {
        match verified {
            Ok(()) if boundary => {
                if let Some(pending) = self.pending_recovery.as_mut()
                    && pending.token == token
                {
                    pending.boundary_save = false;
                }
                self.replay_pending_journal(token)
            }
            Ok(()) => {
                self.pending_recovery = None;
                self.inspect_startup_asr_recovery();
                let mut message = tr!("appActorAsrRecovery.finishRecoverySave").to_owned();
                if self.core.resume_position().is_some() {
                    message.push_str(tr!("appActorAsrRecovery.finishRecoverySave2"));
                }
                vec![restart_recovery_completed("asrRecoveryCompleted", message)]
            }
            Err(reason) => {
                self.pending_recovery = None;
                vec![restart_recovery_notice(
                    "asrRecoveryFailed",
                    tr!("appActorAsrRecovery.finishRecoverySave3", reason = reason),
                )]
            }
        }
    }
}
