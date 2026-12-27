//! 中断した認識の復旧（耐久ジャーナルの検査済みの記録を、保存を挟みながら文書へ戻す）。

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
            return reject(RejectCode::Locked, "別のASR復旧処理が進行中です。".into());
        }
        let project = self.core.project_state();
        let Some(project_path) = project.path().map(Path::to_path_buf) else {
            return reject(
                RejectCode::ProjectUnreadable,
                "保存済みプロジェクトを開いてください。".into(),
            );
        };
        if self.held_lock.as_ref().map(|(path, _)| path) != Some(&project_path) {
            return reject(
                RejectCode::Locked,
                "プロジェクトの編集ロックを保持していないため復旧できません。".into(),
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
                "復旧には、書き込み可能で未変更かつ録音・認識・保存中でないプロジェクトが必要です。".into(),
            );
        }
        let Some(directory) = self
            .maintenance
            .asr_dir()
            .map(|dir| engine::journal_dir(&dir))
        else {
            return reject(
                RejectCode::FileAccess,
                "ASRジャーナルの保存場所を利用できません。".into(),
            );
        };
        let project_id = project.project_id().to_string();
        let candidates =
            match asr_adapter::discover_owned_journals_for_project(&directory, &project_id) {
                Ok(candidates) => candidates,
                Err(error) => {
                    return reject(
                        RejectCode::FileAccess,
                        format!("復旧候補を検査できません: {error}"),
                    );
                }
            };
        let Some(candidate) = candidates
            .into_iter()
            .find(|candidate| candidate.journal_id == journal_id)
        else {
            return reject(
                RejectCode::StaleRevision,
                "指定された復旧候補は見つからないか、既に変更されています。".into(),
            );
        };
        let bindings = match project.journal_recovery_bindings() {
            Ok(bindings) => bindings,
            Err(error) => {
                return reject(
                    RejectCode::ProjectUnreadable,
                    format!("復旧バインディングを読み取れません: {error}"),
                );
            }
        };
        let Some(binding) = bindings
            .into_iter()
            .find(|binding| binding.journal_id == journal_id)
        else {
            return reject(
                RejectCode::ProjectUnreadable,
                "このジャーナルはプロジェクトに永続化された所有情報と結び付いていません。安全のため復旧しません。".into(),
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
                "ジャーナルの所有者・セッション情報がプロジェクトの復旧情報と一致しません。".into(),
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
                "文書世代・復旧方式・Lifecycleが復旧条件を満たしません。".into(),
            );
        }
        let cursor = match project.applied_event_sequence(journal_id) {
            Ok(cursor) => cursor,
            Err(error) => {
                return reject(
                    RejectCode::ProjectUnreadable,
                    format!("適用済みカーソルを読み取れません: {error}"),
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
                        format!("ジャーナルの再検証に失敗しました: {error}"),
                    );
                }
            };
        if cursor >= reader.last_sequence() {
            return reject(
                RejectCode::StaleRevision,
                "指定されたジャーナルの全レコードは既に適用済みです。再適用しません。".into(),
            );
        }
        if reader.journal_id() != journal_id
            || reader.session_id() != Some(binding.session_id.as_str())
            || reader.snapshot_applied_sequence() != cursor
        {
            return reject(
                RejectCode::StaleRevision,
                "検査後にジャーナルの識別情報またはカーソルが変化しました。".into(),
            );
        }
        // Invalidate any project-open worker that started before this transaction.
        self.opening.generation = self.opening.generation.wrapping_add(1);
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
                        format!("中断境界を確定できません: {error}"),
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
                        format!("復旧計画を再検証できません: {error}"),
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
                "復旧中にプロジェクトが切り替わったため処理を中止しました。元ジャーナルは保持しています。".into(),
            )];
        }
        let mut events = Vec::new();
        if let Some(pending) = self.pending_recovery.as_mut()
            && let Err(error) = self.core.restore_recovery_context(&mut pending.plan)
        {
            self.pending_recovery = None;
            return vec![restart_recovery_notice(
                "asrRecoveryFailed",
                format!(
                    "ASRジャーナルの読み取りを中止しました: {error}。元ジャーナルは保持しています。"
                ),
            )];
        }
        let mut processed = 0_usize;
        loop {
            let next = if let Some(pending) = self.pending_recovery.as_mut() {
                pending.plan.next_record()
            } else {
                events.push(restart_recovery_notice(
                    "asrRecoveryFailed",
                    "復旧計画が失われたため処理を中止しました。元ジャーナルは保持しています。"
                        .into(),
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
                                        "復旧処理を継続できませんでした。元ジャーナルは保持しています。".into(),
                                    ));
                                }
                                return events;
                            }
                        }
                        Err(error) => {
                            self.pending_recovery = None;
                            events.push(restart_recovery_notice(
                                "asrRecoveryFailed",
                                format!(
                                    "ASRジャーナルの再適用を中止しました: {error}。未確定データと元ジャーナルは保持しています。"
                                ),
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
                        format!("ASRジャーナルの読み取りを中止しました: {error}。元ジャーナルは保持しています。"),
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
                "再適用した内容を保存できませんでした。元ジャーナルは保持しています。".into(),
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
            .ok_or_else(|| "復旧トランザクションがありません。".to_owned())?;
        if pending.token != token
            || pending.project_id != self.core.project_state().project_id().to_string()
            || pending.boundary_save != boundary
        {
            return Err("復旧トランザクションの識別情報が一致しません。".into());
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
                let mut message = "ASRジャーナルの再適用と最終スナップショットの永続化・再検証が完了しました。元ジャーナルは保全のため保持しています。".to_owned();
                if self.core.resume_position().is_some() {
                    message.push_str("残りの音声は「続きから文字起こし」で文字にできます。");
                }
                vec![restart_recovery_completed("asrRecoveryCompleted", message)]
            }
            Err(reason) => {
                self.pending_recovery = None;
                vec![restart_recovery_notice(
                    "asrRecoveryFailed",
                    format!(
                        "復旧スナップショットの検証に失敗しました: {reason}。元ジャーナルは保持しています。"
                    ),
                )]
            }
        }
    }
}
