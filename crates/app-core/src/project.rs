//! プロジェクト（.vdoc）の新規・開く・保存・閉じる（4章・16.9・16.34.14・16.34.16, AT-011〜013, AT-017）。
//!
//! - 保存はコアが不変の写し（文書・話者・音声の読み出し元）を作り、別スレッドで書いて検証し、
//!   原子的に置き換える（`vdoc::save`）。保存中は編集を `Saving` で拒否する。
//! - 保存中に届いた ASR の Final は文書へ反映し、次の保存の対象にする（写しには入らない）。
//! - 保存していない変更がある状態で文書を捨てる操作（新規・開く・閉じる・取り込み・録音開始）は
//!   `UnsavedChanges` で拒否する。利用者が確認したら `discardUnsaved` で送り直す。
//! - 録音中は保存しない（録音の音声はジャーナルで保全している。止めてから保存する）。

use messages::tr;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use asr_adapter::{AsrEvent, Delivery, EventKind};
use audio::AudioSource;
use contract::{
    Command, CommandResult, CoreEvent, NoticeLevel, ProjectView, RejectCode, RevisionPart,
    RevisionView, SaveState, SaveStatus,
};
use domain::{Id16, SampleRange, SampleRate, TranscriptDocument};
use vdoc::{
    AppStamp, AudioEntry, AudioPayload, History, ProjectMeta, ProjectSnapshot, RestoredRevision,
    RevisionPlan, SaveDurability, SaveOutcome, VdocError, VdocErrorKind,
};

use crate::core::{Core, SpeakerEntry};
use crate::recognition::AudioTrack;

type Outcome = (CommandResult, Vec<CoreEvent>);

/// 録音ジャーナルの拡張子（保存時に WAV にする）。
const JOURNAL_EXTENSION: &str = "jrn";

/// このアプリ（Manifest の `createdBy`・`updatedBy`）。
pub fn app_stamp() -> AppStamp {
    AppStamp {
        app: "desktop-asr-app".into(),
        version: env!("CARGO_PKG_VERSION").into(),
    }
}

fn rejected(code: RejectCode, message: impl Into<String>) -> CommandResult {
    CommandResult::rejected(code, message)
}

/// 実行中の保存。
#[derive(Debug, Clone)]
struct SaveJob {
    /// Unique identity for this save operation, including across project switches.
    id: u64,
    /// 写しを作った時点の変更回数。
    edits: u64,
    target: PathBuf,
    /// 写しに入れた音声の読み出し元（保存後に新しいファイル内の位置へ移すため）。
    audio: Option<AudioSource>,
    /// 音声の前後を切り取って保存している。
    trimmed: bool,
    /// 前と後ろから切り取った長さ（秒）。
    cut: (u64, u64),
}

/// 保存の依頼（アクターが別スレッドで `vdoc::save` する）。
#[derive(Debug, Clone)]
pub struct SaveRequest {
    pub target: PathBuf,
    pub snapshot: ProjectSnapshot,
    /// Monotonic within this Core, so delayed/duplicate completions cannot finish a newer save.
    pub save_id: u64,
}

/// A restart-recovery transaction that owns the validated shared journal lock.
#[derive(Debug)]
pub struct JournalRecoveryPlan {
    binding: vdoc::JournalRecoveryBinding,
    reader: asr_adapter::OwnedJournalReader,
    starting_cursor: u64,
    terminal_record: bool,
    boundary_verified: bool,
    /// 反映済みの Final のうち、本文のどの話者か決められなかった話者 ID。まだ調べていなければ `None`。
    unplaced_labels: Option<HashSet<String>>,
}

impl JournalRecoveryPlan {
    pub fn binding(&self) -> &vdoc::JournalRecoveryBinding {
        &self.binding
    }

    fn reader(&self) -> &asr_adapter::OwnedJournalReader {
        &self.reader
    }

    fn has_terminal_record(&self) -> bool {
        self.terminal_record
    }

    /// 初めて現れた話者 ID に、新しい話者を作ってよいか。
    /// 保存前に使われていたのに相手が分からない ID に作ると、同じ人が 2 人に分かれる。
    fn is_new_speaker(&self, label: &str) -> bool {
        self.starting_cursor == 0
            || self
                .unplaced_labels
                .as_ref()
                .is_some_and(|unplaced| !unplaced.contains(label))
    }

    pub fn next_record(&mut self) -> vdoc::VdocResult<Option<asr_adapter::JournalRecord>> {
        self.reader
            .next_record()
            .map_err(|error| recovery_journal_error(&error))
    }
}

fn documents_match(left: &TranscriptDocument, right: &TranscriptDocument) -> bool {
    left.sample_rate() == right.sample_rate()
        && left.chunks() == right.chunks()
        && left.segments() == right.segments()
        && left.lineage() == right.lineage()
}

/// 保存失敗の Notice コード。入出力の失敗は種類ごとに分け、画面が次の操作を型で選べるようにする。
fn save_failure_code(error: &VdocError) -> &'static str {
    use vdoc::storage_error::StorageProblem as P;
    match (error.kind, error.storage) {
        (VdocErrorKind::Conflict, _) => "saveConflict",
        (_, Some(P::Full)) => "saveFailedFull",
        (_, Some(P::Denied)) => "saveFailedDenied",
        (_, Some(P::Busy)) => "saveFailedBusy",
        (_, Some(P::Missing)) => "saveFailedMissing",
        _ => "saveFailed",
    }
}

fn recovery_journal_error(error: &asr_adapter::JournalError) -> VdocError {
    use asr_adapter::JournalError;
    match &error {
        JournalError::OwnerMismatch | JournalError::InvalidOwner => {
            VdocError::new(VdocErrorKind::Reference, error.to_string())
        }
        JournalError::CursorAheadOfJournal { .. } => {
            VdocError::new(VdocErrorKind::Conflict, error.to_string())
        }
        JournalError::Io(io) => VdocError::new(
            VdocErrorKind::Io,
            format!("ASR journal recovery could not read the journal: {io}"),
        ),
        _ => VdocError::new(VdocErrorKind::Corrupt, error.to_string()),
    }
}

/// 開いているプロジェクトの状態。
#[derive(Debug, Clone)]
pub struct ProjectState {
    path: Option<PathBuf>,
    pub(crate) meta: ProjectMeta,
    preserved: vdoc::Preserved,
    /// 開いた・保存したときのファイルの状態（外部での更新を検出する）。
    stamp: Option<vdoc::FileStamp>,
    /// 取り込んだ音声のファイル名（表示名・`originalName`）。
    original_name: Option<String>,
    /// 保存する前に付けた名前（保存すると、ファイルの名前になる）。
    unsaved_name: Option<String>,
    /// 内容の変更回数。保存した時点の値と違えば未保存。
    pub(crate) edits: u64,
    saved_edits: u64,
    /// 保存した内容に当たる Undo 履歴の位置。元に戻す・やり直しでここへ戻ったら未保存でなくなる。
    /// 履歴に残らない変更（ASR の追記・設定など）をしたら `None`（もう戻れない）。
    saved_position: Option<u64>,
    /// Undo 履歴を動かす操作の最中（その中の変更では `saved_position` を消さない）。
    in_history_op: bool,
    saving: Option<SaveJob>,
    /// Never reset when the active project changes.
    next_save_id: u64,
    /// 最後の保存の失敗（次の保存を始めるか成功すると消える）。状態と理由を一緒に持つ（R-14）。
    failed: Option<contract::SaveFailure>,
    last_saved_at: Option<String>,
    /// 開いた・保存した .vdoc の保存履歴。
    history: History,
    /// 発話単位の変更履歴（保存のたびに .vdoc へ書く）。
    pub(crate) changes: vdoc::ChangeLog,
    /// 今の文書の元の Revision（次の保存の親, 16.4）。
    pub(crate) base: Option<Id16>,
    /// プロジェクトの ASR 設定（上書きと追加辞書の選択）。
    pub(crate) settings: vdoc::ProjectSettings,
    /// プロジェクトのメタ情報（題名は `meta.title`）。
    pub(crate) metadata: vdoc::ProjectMetadata,
    /// 開いた .vdoc を最後に保存した時刻（保存すると今の時刻）。
    updated_at: Option<String>,
    /// 読み取り専用の理由（編集ロックを取れなかった, 16.17.7）。
    read_only: Option<String>,
    /// 次に作る Revision の注記（復旧した内容のとき。保存できたら消す, 16.26.4）。
    pub(crate) pending_note: Option<String>,
}

impl ProjectState {
    pub(crate) fn new(project_id: Id16) -> Self {
        Self {
            path: None,
            meta: ProjectMeta {
                project_id,
                title: None,
                created_at: vdoc::now_iso8601(),
                created_by: app_stamp(),
            },
            preserved: vdoc::Preserved::default(),
            stamp: None,
            original_name: None,
            unsaved_name: None,
            edits: 0,
            saved_edits: 0,
            saved_position: None,
            in_history_op: false,
            saving: None,
            next_save_id: 1,
            failed: None,
            last_saved_at: None,
            history: History::default(),
            changes: vdoc::ChangeLog::default(),
            base: None,
            settings: vdoc::ProjectSettings::default(),
            metadata: vdoc::ProjectMetadata::default(),
            updated_at: None,
            read_only: None,
            pending_note: None,
        }
    }

    pub fn path(&self) -> Option<&Path> {
        self.path.as_deref()
    }

    pub fn is_dirty(&self) -> bool {
        self.edits != self.saved_edits
    }

    pub fn is_saving(&self) -> bool {
        self.saving.is_some()
    }

    pub(crate) fn updated_at(&self) -> Option<&str> {
        self.updated_at.as_deref()
    }

    /// 保存できた時刻（Manifest の `updatedAt`）を覚える。
    fn saved_at(&mut self, at: &str) {
        self.last_saved_at = Some(at.to_owned());
        self.updated_at = Some(at.to_owned());
    }

    pub fn project_id(&self) -> Id16 {
        self.meta.project_id
    }

    pub fn history(&self) -> &History {
        &self.history
    }

    /// 次の保存の親にする Revision。
    pub fn base_revision(&self) -> Option<Id16> {
        self.base
    }

    /// Highest contiguous ASR event sequence persisted for this journal in the project metadata.
    pub fn applied_event_sequence(&self, journal_id: &str) -> vdoc::VdocResult<u64> {
        self.preserved.applied_event_sequence(journal_id)
    }

    /// Return the durable recovery bindings attached to this project's snapshot metadata.
    pub fn journal_recovery_bindings(&self) -> vdoc::VdocResult<Vec<vdoc::JournalRecoveryBinding>> {
        self.preserved.journal_recovery_bindings()
    }

    /// Semantic content epoch, independent of save Revision history.
    pub fn content_epoch(&self) -> vdoc::VdocResult<Option<Id16>> {
        self.preserved.content_epoch()
    }
}

fn revision_part(name: &str) -> Option<RevisionPart> {
    Some(match name {
        "chunks/chunks.json" => RevisionPart::Chunks,
        "transcript/transcript.json" => RevisionPart::Transcript,
        "transcript/alignment.json" => RevisionPart::Alignment,
        "speakers/speakers.json" => RevisionPart::Speakers,
        "history/lineage.json" => RevisionPart::Lineage,
        _ => return None,
    })
}

fn revision_view(revision: &vdoc::Revision) -> RevisionView {
    RevisionView {
        id: revision.id.as_str().into(),
        parent: revision.parent.map(|p| p.as_str().into()),
        created_at: revision.created_at.clone(),
        generation: revision.generation,
        changed: revision
            .changed
            .iter()
            .filter_map(|c| revision_part(c))
            .collect(),
        note: revision.note.clone(),
    }
}

fn file_name(path: &str) -> Option<String> {
    Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_owned)
}

/// 音声の読み出し元から、保存する原本の拡張子（`audio/original.<ext>`）。
fn original_extension(source: &AudioSource) -> String {
    source
        .extension()
        .filter(|e| !e.is_empty() && e.len() <= 16 && e.bytes().all(|b| b.is_ascii_alphanumeric()))
        .map_or_else(|| "bin".into(), str::to_owned)
}

impl Core {
    pub fn project_state(&self) -> &ProjectState {
        &self.project
    }

    /// Update a journal's recovery binding in the same preserved metadata that is written
    /// with the project snapshot. The caller must persist a snapshot before treating this
    /// in-memory update as crash-durable.
    pub fn upsert_journal_recovery_binding(
        &mut self,
        binding: vdoc::JournalRecoveryBinding,
    ) -> vdoc::VdocResult<()> {
        if self.project.read_only.is_some() {
            return Err(VdocError::new(
                VdocErrorKind::Conflict,
                "ASR recovery metadata cannot be changed in a read-only project.",
            ));
        }
        if self.project.saving.is_some() {
            return Err(VdocError::new(
                VdocErrorKind::Conflict,
                "ASR recovery metadata cannot change while a project snapshot is being saved.",
            ));
        }
        if binding.project_id != self.project.project_id().to_string() {
            return Err(VdocError::new(
                VdocErrorKind::Reference,
                "ASR recovery binding belongs to a different project.",
            ));
        }
        let mut preserved = self.project.preserved.clone();
        preserved.upsert_journal_recovery_binding(binding)?;
        self.project.preserved = preserved;
        self.mark_changed();
        Ok(())
    }

    /// Restore Active after a terminal-binding snapshot could not be durably confirmed.
    pub fn rollback_journal_recovery_binding(
        &mut self,
        journal_id: &str,
        terminal_sequence: u64,
    ) -> vdoc::VdocResult<bool> {
        if self.project.saving.is_some() {
            return Err(VdocError::new(
                VdocErrorKind::Conflict,
                "ASR recovery metadata cannot roll back while a project snapshot is being saved.",
            ));
        }
        let mut preserved = self.project.preserved.clone();
        let restored =
            preserved.restore_active_journal_recovery_binding(journal_id, terminal_sequence)?;
        if restored {
            self.project.preserved = preserved;
            self.mark_changed();
        }
        Ok(restored)
    }

    /// Apply one durable ASR event and advance its journal cursor as one in-memory Core mutation.
    ///
    /// The returned state is not crash-durable until a `ProjectSnapshot` containing both the
    /// document and `preserved` metadata has been successfully committed with `vdoc::save`.
    /// The caller must validate that the journal belongs to the active recognition session.
    /// The record generation is checked against the active job to reject stale replay.
    /// Partial events are rejected because they are deliberately not durable journal records.
    pub fn apply_journaled_event(
        &mut self,
        journal_id: &str,
        generation: u64,
        sequence: u64,
        event: AsrEvent,
    ) -> vdoc::VdocResult<(bool, Vec<CoreEvent>)> {
        if event.kind == EventKind::Partial {
            return Err(VdocError::new(
                VdocErrorKind::Reference,
                "Partial ASR events cannot advance a durable journal cursor.",
            ));
        }

        // Validate the identity and contiguous sequence on a copy before mutating the document.
        // This makes all expected cursor errors fail before the event can change Core state.
        let mut next_preserved = self.project.preserved.clone();
        if !next_preserved.advance_applied_event_cursor(journal_id, sequence)? {
            return Ok((false, Vec::new()));
        }
        // A journaled callback may be delivered by the feeder's final drain after
        // CancelJob has marked the owning job as cancelling. It remains valid until
        // JobFinished, unlike a late non-journal callback.
        let Some(job) = self.current_job_for_journal() else {
            return Err(VdocError::new(
                VdocErrorKind::Reference,
                "A journaled ASR event requires the owning recognition job to be active.",
            ));
        };
        if job.generation.0 != generation {
            return Err(VdocError::new(
                VdocErrorKind::Conflict,
                "A journaled ASR event belongs to a stale recognition generation.",
            ));
        }
        // A save already in flight owns an immutable older snapshot. Applying to the
        // live Core remains safe: the journal is retained, and this newer cursor stays dirty
        // for the next snapshot rather than being acknowledged by the older save.
        if self.project.read_only.is_some() {
            return Err(VdocError::new(
                VdocErrorKind::Conflict,
                "A journaled ASR event cannot be applied to a read-only project.",
            ));
        }
        if self.recognition.rerecognition.is_some() {
            return Err(VdocError::new(
                VdocErrorKind::Conflict,
                "Journaled events are not supported during staged re-recognition.",
            ));
        }

        let edits_before = self.project.edits;
        let shown_before = self.shown_state();
        // apply_final intentionally ignores ordinary callbacks once cancellation starts.
        // This path is narrower: the durable receipt proves the callback was accepted
        // before cancellation, so temporarily expose the still-owned job while applying it.
        let was_cancelling = self
            .recognition
            .job
            .is_some_and(|active| active.id == job.id && active.cancelling);
        if was_cancelling && let Some(active) = self.recognition.job.as_mut() {
            active.cancelling = false;
        }
        let mut events = self.apply_delivery(Delivery::Event(event));
        if was_cancelling
            && let Some(active) = self.recognition.job.as_mut()
            && active.id == job.id
        {
            active.cancelling = true;
        }
        self.project.preserved = next_preserved;
        // Even an intentionally ignored/invalid semantic event changes durable cursor metadata.
        if self.project.edits == edits_before {
            self.mark_changed();
        }
        self.settle_shown_state(&shown_before, &mut events);
        Ok((true, events))
    }

    fn shown_state(&self) -> [CoreEvent; 2] {
        [self.status_event(), self.project_event()]
    }

    /// 記録 1 件の反映の終わりに、変わっていれば今の状態とプロジェクトの情報を 1 度だけ知らせる。
    ///
    /// 話者・計測など、画面に何も変わらない記録が 1 発話に何件も届く。そのたびに送ると、
    /// 受けた画面が全体を描き直す。
    fn settle_shown_state(&self, before: &[CoreEvent; 2], events: &mut Vec<CoreEvent>) {
        let sent = events.len();
        events.retain(|event| {
            !matches!(
                event,
                CoreEvent::StatusChanged { .. } | CoreEvent::ProjectChanged { .. }
            )
        });
        let shown = self.shown_state();
        if events.len() < sent || shown != *before {
            events.extend(shown);
        }
    }

    /// Open a restart plan only for the exact persisted binding and semantic content epoch.
    /// The returned plan owns the shared lock through record streaming and snapshot verification.
    pub fn open_journal_recovery_plan(
        &self,
        path: &Path,
        binding: &vdoc::JournalRecoveryBinding,
    ) -> vdoc::VdocResult<JournalRecoveryPlan> {
        let fail = |message: &str| VdocError::new(VdocErrorKind::Conflict, message);
        if self.project.path.is_none()
            || self.project.read_only.is_some()
            || self.project.is_dirty()
        {
            return Err(fail(
                "Restart recovery requires a clean, durably opened writable .vdoc project.",
            ));
        }
        let bindings = self.project.preserved.journal_recovery_bindings()?;
        if !bindings.iter().any(|stored| stored == binding) {
            return Err(fail(
                "Restart recovery binding no longer matches the project snapshot.",
            ));
        }
        if binding.project_id != self.project.project_id().to_string()
            || binding.content_epoch.as_deref().is_none()
            || binding.content_epoch
                != self
                    .project
                    .preserved
                    .content_epoch()?
                    .map(|value| value.to_string())
        {
            return Err(fail("Restart recovery content epoch is stale."));
        }
        if !matches!(
            binding.lifecycle,
            vdoc::RecoveryLifecycle::Completed | vdoc::RecoveryLifecycle::Interrupted
        ) || binding.replay_policy != vdoc::RecoveryReplayPolicy::AppendOnly
        {
            return Err(fail(
                "Restart recovery lifecycle or replay policy is unsupported.",
            ));
        }
        let terminal_sequence = binding
            .terminal_sequence
            .ok_or_else(|| fail("Restart recovery has no durable terminal boundary."))?;
        let owner = asr_adapter::JournalOwner::new(
            binding.project_id.clone(),
            binding.job_id.clone(),
            binding.generation,
        )
        .map_err(|error| recovery_journal_error(&error))?;
        let cursor = self
            .project
            .preserved
            .applied_event_sequence(&binding.journal_id)?;
        let reader = asr_adapter::open_owned_journal_reader(path, &owner, cursor)
            .map_err(|error| recovery_journal_error(&error))?;
        let boundary_matches = match binding.lifecycle {
            vdoc::RecoveryLifecycle::Completed => {
                reader.terminal_sequence() == Some(terminal_sequence)
                    && reader.last_sequence() == terminal_sequence
            }
            vdoc::RecoveryLifecycle::Interrupted => {
                reader.last_sequence() == terminal_sequence
                    && reader
                        .terminal_sequence()
                        .is_none_or(|sequence| sequence == terminal_sequence)
            }
            vdoc::RecoveryLifecycle::Active | vdoc::RecoveryLifecycle::Cancelled => false,
        };
        if reader.journal_id() != binding.journal_id
            || reader.session_id() != Some(binding.session_id.as_str())
            || reader.snapshot_applied_sequence() != cursor
            || !boundary_matches
        {
            return Err(fail(
                "Restart recovery journal identity or terminal boundary changed.",
            ));
        }
        let terminal_record = reader.terminal_sequence().is_some();
        Ok(JournalRecoveryPlan {
            binding: binding.clone(),
            reader,
            starting_cursor: cursor,
            terminal_record,
            boundary_verified: true,
            unplaced_labels: None,
        })
    }

    /// Freeze a crash-interrupted Active binding at the validated end of its journal.
    /// The returned plan retains the shared lock; its boundary snapshot must be saved and
    /// verified before any record is applied.
    pub fn stage_interrupted_journal_plan(
        &mut self,
        binding: &vdoc::JournalRecoveryBinding,
        reader: asr_adapter::OwnedJournalReader,
    ) -> vdoc::VdocResult<JournalRecoveryPlan> {
        let fail = |message: &str| VdocError::new(VdocErrorKind::Conflict, message);
        let bindings = self.project.preserved.journal_recovery_bindings()?;
        if !bindings.iter().any(|stored| stored == binding)
            || binding.project_id != self.project.project_id().to_string()
            || binding.content_epoch.as_deref().is_none()
            || binding.content_epoch
                != self
                    .project
                    .preserved
                    .content_epoch()?
                    .map(|value| value.to_string())
        {
            return Err(fail(
                "Interrupted recovery binding or content epoch is stale.",
            ));
        }
        if binding.lifecycle != vdoc::RecoveryLifecycle::Active
            || binding.replay_policy != vdoc::RecoveryReplayPolicy::AppendOnly
            || binding.terminal_sequence.is_some()
            || reader.journal_id() != binding.journal_id
            || reader.owner().project_id != binding.project_id
            || reader.owner().job_id != binding.job_id
            || reader.owner().generation != binding.generation
            || reader.session_id() != Some(binding.session_id.as_str())
            || reader
                .terminal_sequence()
                .is_some_and(|sequence| sequence != reader.last_sequence())
            || reader.last_sequence() == 0
        {
            return Err(fail(
                "Active journal cannot be safely frozen as an interrupted recovery.",
            ));
        }
        if self.project.path.is_none()
            || self.project.read_only.is_some()
            || self.project.saving.is_some()
            || self.project.is_dirty()
            || self.recording.is_some()
            || self.recognition.job.is_some()
            || self.recognition.rerecognition.is_some()
        {
            return Err(fail(
                "Project state is not available to stage interrupted recovery.",
            ));
        }

        let starting_cursor = self
            .project
            .preserved
            .applied_event_sequence(&binding.journal_id)?;
        if starting_cursor > reader.last_sequence()
            || reader.snapshot_applied_sequence() != starting_cursor
        {
            return Err(fail(
                "Interrupted recovery cursor does not match the validated reader.",
            ));
        }
        let mut interrupted = binding.clone();
        interrupted.lifecycle = vdoc::RecoveryLifecycle::Interrupted;
        interrupted.terminal_sequence = Some(reader.last_sequence());
        self.upsert_journal_recovery_binding(interrupted.clone())?;
        let terminal_record = reader.terminal_sequence().is_some();
        Ok(JournalRecoveryPlan {
            binding: interrupted,
            reader,
            starting_cursor,
            terminal_record,
            boundary_verified: false,
            unplaced_labels: None,
        })
    }

    /// Verify the durable Interrupted boundary before replay starts.
    pub fn verify_interrupted_recovery_save(
        &self,
        outcome: &SaveOutcome,
        plan: &mut JournalRecoveryPlan,
    ) -> vdoc::VdocResult<()> {
        let fail = |message: &str| VdocError::new(VdocErrorKind::Conflict, message);
        let binding = plan.binding();
        if binding.lifecycle != vdoc::RecoveryLifecycle::Interrupted
            || !outcome.durability.is_usable_boundary()
        {
            return Err(fail(
                "Interrupted recovery boundary is not durably confirmed.",
            ));
        }
        let saved = &outcome.project;
        if saved.meta.project_id.to_string() != binding.project_id
            || !documents_match(&saved.document, self.document())
            || !saved
                .preserved
                .journal_recovery_bindings()?
                .iter()
                .any(|stored| stored == binding)
            || saved
                .preserved
                .content_epoch()?
                .map(|value| value.to_string())
                != binding.content_epoch
            || saved
                .preserved
                .applied_event_sequence(&binding.journal_id)?
                != plan.starting_cursor
        {
            return Err(fail(
                "Reopened snapshot does not contain the exact Interrupted boundary.",
            ));
        }
        plan.boundary_verified = true;
        Ok(())
    }

    /// Apply one record from a validated, lock-holding restart reader.
    ///
    /// The reader reference is required so callers cannot accidentally separate record
    /// validation from the shared-lock lifetime. The caller must retain the reader through
    /// the subsequent atomic snapshot save and reopen verification.
    fn validate_recovery_binding(&self, plan: &JournalRecoveryPlan) -> vdoc::VdocResult<u64> {
        let binding = plan.binding();
        let reader = plan.reader();
        let reject = |message: &str| VdocError::new(VdocErrorKind::Conflict, message);
        if !plan.boundary_verified {
            return Err(reject(
                "Interrupted recovery boundary has not been durably verified.",
            ));
        }
        let bindings = self.project.preserved.journal_recovery_bindings()?;
        if !bindings.iter().any(|stored| stored == binding) {
            return Err(reject(
                "Restart recovery binding no longer matches the project snapshot.",
            ));
        }
        let epoch = self
            .project
            .preserved
            .content_epoch()?
            .map(|value| value.to_string());
        if binding.project_id != self.project.project_id().to_string()
            || binding.content_epoch.as_deref().is_none()
            || binding.content_epoch != epoch
        {
            return Err(reject("Restart recovery content epoch is stale."));
        }
        if reader.journal_id() != binding.journal_id
            || reader.owner().project_id != binding.project_id
            || reader.owner().job_id != binding.job_id
            || reader.owner().generation != binding.generation
            || reader.session_id() != Some(binding.session_id.as_str())
        {
            return Err(reject(
                "Restart recovery reader identity does not match its binding.",
            ));
        }
        if !matches!(
            binding.lifecycle,
            vdoc::RecoveryLifecycle::Completed | vdoc::RecoveryLifecycle::Interrupted
        ) || binding.replay_policy != vdoc::RecoveryReplayPolicy::AppendOnly
        {
            return Err(reject(
                "Restart recovery lifecycle or replay policy is unsupported.",
            ));
        }
        let terminal_sequence = binding
            .terminal_sequence
            .ok_or_else(|| reject("Restart recovery has no durable terminal boundary."))?;
        let boundary_matches = if plan.has_terminal_record() {
            reader.terminal_sequence() == Some(terminal_sequence)
        } else {
            binding.lifecycle == vdoc::RecoveryLifecycle::Interrupted
                && reader.terminal_sequence().is_none()
        };
        if !boundary_matches || reader.last_sequence() != terminal_sequence {
            return Err(reject(
                "Restart recovery journal terminal boundary changed.",
            ));
        }

        Ok(terminal_sequence)
    }

    fn validate_recovery_record(
        &self,
        plan: &JournalRecoveryPlan,
        record: asr_adapter::JournalRecord,
        terminal_sequence: u64,
    ) -> vdoc::VdocResult<(Option<AsrEvent>, bool, u64)> {
        let binding = plan.binding();
        let reject = |message: &str| VdocError::new(VdocErrorKind::Conflict, message);
        if record.generation != binding.generation {
            return Err(reject(
                "Restart recovery record belongs to a stale generation.",
            ));
        }
        if record.terminal {
            if !plan.has_terminal_record()
                || record.sequence != terminal_sequence
                || record.event.is_some()
            {
                return Err(reject(
                    "Restart recovery terminal record does not match its boundary.",
                ));
            }
            let expected_cursor = terminal_sequence - 1;
            if self
                .project
                .preserved
                .applied_event_sequence(&binding.journal_id)?
                != expected_cursor
            {
                return Err(reject(
                    "Restart recovery reached its terminal boundary before all events were applied.",
                ));
            }
            return Ok((None, false, record.sequence));
        }
        let outside_boundary = if plan.has_terminal_record() {
            record.sequence >= terminal_sequence
        } else {
            record.sequence > terminal_sequence
        };
        if outside_boundary {
            return Err(reject(
                "Restart recovery record is outside the terminal boundary.",
            ));
        }
        let event = record
            .event
            .ok_or_else(|| reject("Restart recovery event record has no event payload."))?;
        if record.stream != event.stream {
            return Err(reject(
                "Restart recovery stream identity does not match its event payload.",
            ));
        }
        // These event kinds are intentionally no-ops in the live Core event path.
        // Consume them to preserve journal sequence continuity, but never materialize them
        // as transcript content during restart recovery.
        if !matches!(
            event.kind,
            EventKind::Partial
                | EventKind::Final
                | EventKind::Speaker
                | EventKind::Polished
                | EventKind::Metrics
                | EventKind::Error
                | EventKind::Turn
                | EventKind::Overlap
                | EventKind::Relabel
                | EventKind::LlmContext
                | EventKind::Correction
                | EventKind::Normalized
        ) {
            return Err(reject(
                "Unknown ASR event kinds cannot be acknowledged during restart recovery.",
            ));
        }
        if matches!(event.kind, EventKind::Normalized | EventKind::Correction)
            && !self.text_stage.has_final(&event)
        {
            return Err(reject(
                "Restart recovery cannot apply a normalized/correction event without its persisted Final target.",
            ));
        }
        let final_has_text = event.kind == EventKind::Final
            && !event
                .text
                .chars()
                .filter(|character| !domain::text::is_line_break(*character))
                .collect::<String>()
                .trim()
                .is_empty();
        if final_has_text && self.recognition.audio.is_none() {
            return Err(reject(
                "Restart recovery has no audio timeline for a non-empty Final event.",
            ));
        }
        if self.project.read_only.is_some()
            || self.project.saving.is_some()
            || self.recording.is_some()
            || self.recognition.job.is_some()
            || self.recognition.rerecognition.is_some()
        {
            return Err(reject(
                "Project state is not available for restart recovery.",
            ));
        }

        Ok((Some(event), final_has_text, record.sequence))
    }

    /// 保存前に反映済みの記録から、話者 ID と文の段の対応を戻す。続きを反映する前に呼ぶ。
    ///
    /// 対応はメモリにしか無いので、途中で保存した後に落ちると、続きの話者も正文化の相手も分からない。
    pub fn restore_recovery_context(
        &mut self,
        plan: &mut JournalRecoveryPlan,
    ) -> vdoc::VdocResult<()> {
        if plan.unplaced_labels.is_some() {
            return Ok(());
        }
        // 同じ ID でも、前の認識の話者とは別の人かもしれない。
        self.recognition.forget_session_speakers();
        self.recognition.start_lanes(0);
        let mut unplaced = HashSet::new();
        let mut chunk = 0;
        while let Some(record) = plan
            .reader
            .next_applied_record()
            .map_err(|error| recovery_journal_error(&error))?
        {
            let Some(event) = record.event else {
                continue;
            };
            if event.kind == EventKind::Relabel {
                self.recognition.spoken.replay(&event);
                continue;
            }
            if event.kind != EventKind::Final || crate::text_stage::clean(&event.text).is_empty() {
                continue;
            }
            if !self.restore_applied_final(&event, &mut chunk) {
                unplaced.extend(event.speaker);
            }
        }
        unplaced.extend(self.restore_speaker_labels());
        plan.unplaced_labels = Some(unplaced);
        Ok(())
    }

    pub fn apply_recovered_journal_record(
        &mut self,
        plan: &JournalRecoveryPlan,
        record: asr_adapter::JournalRecord,
    ) -> vdoc::VdocResult<(bool, Vec<CoreEvent>)> {
        let binding = plan.binding();
        let terminal_sequence = self.validate_recovery_binding(plan)?;
        let (event, final_has_text, record_sequence) =
            self.validate_recovery_record(plan, record, terminal_sequence)?;
        let Some(mut event) = event else {
            return Ok((false, Vec::new()));
        };
        if event.kind == EventKind::Relabel
            && event.speaker.as_deref().is_some_and(|label| {
                self.recognition.speaker_of(label).is_none() && !plan.is_new_speaker(label)
            })
        {
            // 相手の分からない話者へは付け直さない（確定時の話者のまま残す）。
            event.speaker = None;
        }
        let reject = |message: &str| VdocError::new(VdocErrorKind::Conflict, message);
        let mut next_preserved = self.project.preserved.clone();
        if !next_preserved.advance_applied_event_cursor(&binding.journal_id, record_sequence)? {
            return Ok((false, Vec::new()));
        }
        let job_id = domain::JobId::parse(&binding.job_id)
            .ok_or_else(|| reject("Restart recovery job ID is invalid."))?;
        let speaker_map_before = self.recognition.speakers.clone();
        if event.kind == EventKind::Final
            && let Some(label) = event.speaker.as_deref()
            && !self
                .recognition
                .speakers
                .iter()
                .any(|(known, _)| known == label)
        {
            // 声紋で識別した話者は、名前がただ 1 人に一致すれば保存済みの話者に合わせる。
            let mut matching = self
                .speakers
                .iter()
                .filter(|speaker| Some(speaker.name.as_str()) == event.speaker_name.as_deref());
            match (matching.next(), matching.next()) {
                (Some(existing), None) => self
                    .recognition
                    .speakers
                    .push((label.to_owned(), existing.id)),
                (Some(_), Some(_)) => {
                    return Err(reject(
                        "Restart recovery cannot safely map a speaker label to a unique persisted speaker.",
                    ));
                }
                // 認識中と同じく、反映するときに新しい話者を作る。
                (None, _) if self.speakers.is_empty() || plan.is_new_speaker(label) => {}
                (None, _) => {
                    return Err(reject(
                        "Restart recovery cannot safely reconstruct the previous speaker mapping.",
                    ));
                }
            }
        }
        self.recognition.job = Some(crate::recognition::ActiveJob {
            id: job_id,
            generation: domain::Generation(binding.generation),
            cancelling: false,
        });
        let edits_before = self.project.edits;
        let shown_before = self.shown_state();
        let document_revision_before = self.document_revision();
        let speakers_before = self.speakers.clone();
        let mut events = self.apply_delivery(Delivery::Event(event));
        self.recognition.job = None;
        if final_has_text && self.document_revision() == document_revision_before {
            // A malformed/unapplicable Final must not advance its durable cursor or
            // leave a speculative speaker entry behind.
            self.speakers = speakers_before;
            self.recognition.speakers = speaker_map_before;
            self.project.edits = edits_before;
            return Err(reject(
                "Restart recovery could not apply a non-empty Final event.",
            ));
        }
        self.project.preserved = next_preserved;
        if self.project.edits == edits_before {
            self.mark_changed();
        }
        self.settle_shown_state(&shown_before, &mut events);
        Ok((true, events))
    }

    /// Verify the reopened .vdoc snapshot before treating recovered records as durable.
    ///
    /// The plan owns the validated journal reader until this check succeeds.
    /// A replacement whose directory sync failed with an I/O error is not an acknowledgement.
    pub fn verify_recovered_journal_save(
        &self,
        outcome: &SaveOutcome,
        plan: &JournalRecoveryPlan,
    ) -> vdoc::VdocResult<()> {
        let binding = plan.binding();
        let fail = |message: &str| VdocError::new(VdocErrorKind::Conflict, message);
        if !plan.boundary_verified || !outcome.durability.is_usable_boundary() {
            return Err(fail(
                "Restart recovery snapshot durability is not confirmed.",
            ));
        }
        let saved = &outcome.project;
        if saved.meta.project_id.to_string() != binding.project_id
            || !documents_match(&saved.document, self.document())
        {
            return Err(fail(
                "Reopened recovery snapshot does not match the applied project state.",
            ));
        }
        let saved_bindings = saved.preserved.journal_recovery_bindings()?;
        if !saved_bindings.iter().any(|stored| stored == binding) {
            return Err(fail(
                "Reopened recovery snapshot does not contain the exact journal binding.",
            ));
        }
        if saved
            .preserved
            .content_epoch()?
            .map(|value| value.to_string())
            != binding.content_epoch
        {
            return Err(fail(
                "Reopened recovery snapshot content epoch does not match.",
            ));
        }
        let terminal_sequence = binding
            .terminal_sequence
            .ok_or_else(|| fail("Recovery binding has no terminal sequence."))?;
        let expected_cursor = if plan.has_terminal_record() {
            terminal_sequence - 1
        } else if binding.lifecycle == vdoc::RecoveryLifecycle::Interrupted {
            terminal_sequence
        } else {
            return Err(fail(
                "Recovery lifecycle is not eligible for durable replay.",
            ));
        };
        if saved
            .preserved
            .applied_event_sequence(&binding.journal_id)?
            != expected_cursor
        {
            return Err(fail(
                "Reopened recovery snapshot does not cover the journal terminal boundary.",
            ));
        }
        Ok(())
    }

    fn new_content_epoch(&mut self) -> Id16 {
        let mut used = HashSet::<Id16>::new();
        if let Ok(Some(epoch)) = self.project.preserved.content_epoch() {
            used.insert(epoch);
        }
        if let Ok(bindings) = self.project.preserved.journal_recovery_bindings() {
            used.extend(
                bindings
                    .into_iter()
                    .filter_map(|binding| binding.content_epoch)
                    .filter_map(|value| Id16::parse(&value)),
            );
        }
        self.ids.new_id(&|candidate| used.contains(&candidate))
    }

    /// Ensure a legacy project receives a fresh epoch before a durable recognition binding is created.
    /// The epoch is saved atomically with that binding by the recognition-start barrier.
    pub(crate) fn ensure_content_epoch(&mut self) -> vdoc::VdocResult<Id16> {
        if let Some(epoch) = self.project.preserved.content_epoch()? {
            return Ok(epoch);
        }
        let epoch = self.new_content_epoch();
        self.project.preserved.set_content_epoch(epoch);
        Ok(epoch)
    }

    /// Rotate the semantic content epoch after a user-originated document mutation.
    /// Checkpoint saves and owning-journal ASR appends must not call this method.
    pub(crate) fn advance_content_epoch(&mut self) -> Id16 {
        let epoch = self.new_content_epoch();
        self.project.preserved.set_content_epoch(epoch);
        self.mark_changed();
        epoch
    }

    /// 内容が変わった（未保存にする）。
    pub(crate) fn mark_changed(&mut self) {
        self.project.edits += 1;
        if !self.project.in_history_op {
            self.project.saved_position = None;
        }
    }

    /// 写しを作った時点の変更回数 `edits` までを保存した。写しを作ってから変更が無ければ、
    /// 今の履歴の位置が保存した内容（元に戻す・やり直しでここへ戻れば未保存でなくなる）。
    fn mark_saved(&mut self, edits: u64) {
        self.project.saved_edits = edits;
        self.project.saved_position =
            (edits == self.project.edits).then(|| self.history.position());
    }

    /// Undo 履歴を動かす操作（記録・元に戻す・やり直し）を包む。保存した位置へ戻ったら未保存を外す。
    pub(crate) fn with_history_op<T>(&mut self, operation: impl FnOnce(&mut Self) -> T) -> T {
        if !self.project.is_dirty() {
            self.project.saved_position = Some(self.history.position());
        }
        self.project.in_history_op = true;
        let result = operation(self);
        self.project.in_history_op = false;
        if self.project.saved_position == Some(self.history.position()) {
            self.project.saved_edits = self.project.edits;
        }
        result
    }

    /// まだ保存していない文書に名前を付ける（保存するときの名前の初めの値になる）。
    pub(crate) fn name_unsaved(&mut self, file_name: String) -> Vec<CoreEvent> {
        self.project.unsaved_name = Some(file_name);
        vec![self.project_event()]
    }

    /// ファイルの名前が変わった（中身と更新日時はそのまま）。次の保存で写す保存履歴なども新しい場所から読む。
    pub(crate) fn set_project_path(&mut self, path: PathBuf) {
        if let Some(source) = &mut self.project.preserved.source {
            source.clone_from(&path);
        }
        self.project.path = Some(path);
    }

    pub(crate) fn project_event(&self) -> CoreEvent {
        let project = &self.project;
        let name = project
            .path
            .as_deref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .or_else(|| project.unsaved_name.clone())
            .or_else(|| project.original_name.clone())
            .unwrap_or_else(|| tr!("appProject.projectEvent").into());
        CoreEvent::ProjectChanged {
            project: ProjectView {
                path: project.path.as_ref().map(|p| p.display().to_string()),
                name,
                dirty: project.is_dirty() || self.audio_tail.is_some(),
                revisions: project
                    .history
                    .revisions
                    .iter()
                    .map(revision_view)
                    .collect(),
                base_revision: project.base.map(|b| b.as_str().into()),
                read_only: project.read_only.clone(),
                metadata: self.metadata_view(),
                info: self.info_view(),
            },
        }
    }

    /// 読み取り専用にする・やめる（アクターが編集ロックの結果で決める）。
    pub fn set_read_only(&mut self, reason: Option<String>) -> Vec<CoreEvent> {
        if self.project.read_only == reason {
            return Vec::new();
        }
        self.project.read_only = reason;
        vec![self.project_event()]
    }

    pub fn read_only(&self) -> Option<&str> {
        self.project.read_only.as_deref()
    }

    /// 読み取り専用のときに拒否するコマンド（文書を変える操作と、開いている .vdoc への保存）。
    pub fn read_only_rejection(&self, command: &Command) -> Option<CommandResult> {
        let reason = self.project.read_only.as_deref()?;
        let blocked = match command {
            Command::CommitSegmentEdit { .. }
            | Command::SplitSegment { .. }
            | Command::SplitAt { .. }
            | Command::BreakParagraph { .. }
            | Command::JoinParagraph { .. }
            | Command::MergeSegments { .. }
            | Command::MoveSegmentBoundary { .. }
            | Command::SetSegmentsReviewed { .. }
            | Command::SetSegmentNote { .. }
            | Command::ReplaceInSegments { .. }
            | Command::MergeChunks { .. }
            | Command::AssignSpeaker { .. }
            | Command::CreateSpeaker { .. }
            | Command::RenameSpeaker { .. }
            | Command::MergeSpeakers { .. }
            | Command::DeleteSpeaker { .. }
            | Command::SetSpeakerRole { .. }
            | Command::ApplySuggestion { .. }
            | Command::Undo
            | Command::Redo
            | Command::Save
            | Command::RenameProject { .. }
            | Command::RecoverAsrJournal { .. }
            | Command::RestoreRevision { .. }
            | Command::StartRecognition
            | Command::RequestReRecognition { .. }
            | Command::ReRecognizeRange { .. }
            | Command::ReRecognizeSelection { .. }
            | Command::MoveChunkBoundary { .. }
            | Command::JoinIntoChunk { .. }
            | Command::ExtractChunk { .. }
            | Command::CreateChunk { .. }
            | Command::RecutChunk { .. }
            | Command::ClearRange { .. }
            | Command::TrimAudio { .. }
            | Command::SetProjectAsrSetting { .. }
            | Command::SetProjectRecognitionMode { .. }
            | Command::SetProjectKnownSpeakers { .. }
            | Command::SetProjectDictionaries { .. }
            | Command::SetProjectMetadata { .. } => true,
            Command::SaveAs { path } => self.project.path.as_deref() == Some(Path::new(path)),
            _ => false,
        };
        blocked.then(|| {
            rejected(
                RejectCode::Locked,
                tr!("appProject.readOnlyRejection", reason = reason),
            )
        })
    }

    pub(crate) fn save_status(&self) -> SaveStatus {
        let project = &self.project;
        SaveStatus {
            state: if project.saving.is_some() {
                SaveState::Saving
            } else if project.failed.is_some() {
                SaveState::Failed
            } else if project.is_dirty() || self.audio_tail.is_some() {
                SaveState::Dirty
            } else {
                SaveState::Saved
            },
            last_saved_at: project.last_saved_at.clone(),
            failure: if project.saving.is_some() {
                None
            } else {
                project.failed.clone()
            },
        }
    }

    /// 保存中は文書を変えない（4.5）。
    pub(crate) fn saving_rejection(&self) -> Option<CommandResult> {
        self.project
            .saving
            .is_some()
            .then(|| rejected(RejectCode::Saving, tr!("appProject.savingRejection")))
    }

    /// 今の文書を捨てて別の文書にしてよいか。
    pub fn check_project_switch(&self, discard_unsaved: bool) -> Result<(), CommandResult> {
        if self.recording.is_some() || self.recognition.job.is_some() {
            return Err(rejected(
                RejectCode::Locked,
                tr!("appProject.checkProjectSwitch"),
            ));
        }
        if let Some(rejection) = self.saving_rejection() {
            return Err(rejection);
        }
        if (self.project.is_dirty() || self.audio_tail.is_some()) && !discard_unsaved {
            return Err(rejected(
                RejectCode::UnsavedChanges,
                tr!("appProject.checkProjectSwitch2"),
            ));
        }
        Ok(())
    }

    /// 新しいプロジェクトの状態にする（文書は呼び出し側が作り直す）。
    pub(crate) fn start_new_project(&mut self, original_name: Option<String>) {
        let id = self.ids.new_id(&|_| false);
        let next_save_id = self.project.next_save_id;
        self.project = ProjectState::new(id);
        self.project.next_save_id = next_save_id;
        self.project.original_name = original_name;
        self.project_settings_changed();
    }

    /// 空のプロジェクト（`NewProject`・`CloseProject`）。
    pub fn new_project(&mut self, discard_unsaved: bool) -> Outcome {
        if let Err(rejection) = self.check_project_switch(discard_unsaved) {
            return (rejection, Vec::new());
        }
        self.set_audio(None);
        let rate = SampleRate::new(audio::TARGET_RATE).expect("16 kHz");
        let mut events = self.start_new_document(rate);
        self.start_new_project(None);
        events.push(self.status_event());
        events.push(self.project_event());
        (CommandResult::Accepted, events)
    }

    /// 取り込んだ音声のファイル名を記録する（新しいプロジェクトの表示名）。
    pub(crate) fn imported(&mut self, track: &AudioTrack) {
        let name = track.source.path.to_str().and_then(file_name);
        self.start_new_project(name);
    }

    /// 開いた .vdoc にする。`audio` は .vdoc 内の音声を開いたもの。
    pub fn open_project(
        &mut self,
        opened: vdoc::OpenedProject,
        audio: Option<AudioTrack>,
        discard_unsaved: bool,
    ) -> Outcome {
        if let Err(rejection) = self.check_project_switch(discard_unsaved) {
            return (rejection, Vec::new());
        }
        let speakers = opened
            .speakers
            .iter()
            .map(|s| SpeakerEntry {
                id: s.id,
                name: s.name.clone(),
                role: s.role.clone(),
            })
            .collect();
        self.set_audio(audio);
        self.recognition.clear_speaker_map();
        self.reset_playback();
        let mut events = self.reset(opened.document, speakers);
        let next_save_id = self.project.next_save_id;
        self.project = ProjectState {
            path: Some(opened.path),
            unsaved_name: None,
            original_name: opened.audio.and_then(|a| a.meta.original_name),
            meta: opened.meta,
            preserved: opened.preserved,
            stamp: Some(opened.stamp),
            edits: 0,
            saved_edits: 0,
            saved_position: None,
            in_history_op: false,
            saving: None,
            next_save_id,
            failed: None,
            last_saved_at: None,
            base: opened.history.current,
            history: opened.history,
            changes: opened.changes,
            settings: opened.settings,
            metadata: opened.metadata,
            updated_at: Some(opened.manifest.updated_at.clone()),
            read_only: None,
            pending_note: None,
        };
        // 変更回数は 0 から数え直す。同じ文書（開き直し・ファイルの写し）では前に記録した鍵と
        // 同じになりうるので、忘れて、最初の編集から記録する。
        self.recovery.journaled = None;
        self.project_settings_changed();
        // `reset` で作った射影は前の音声のものなので作り直す。
        events.push(self.refresh_view());
        events.push(self.status_event());
        events.push(self.playback_event());
        events.push(self.project_event());
        (CommandResult::Accepted, events)
    }

    /// 保存先（`target` が無ければ開いているファイル）。
    fn save_target(&self, target: Option<&str>) -> Result<PathBuf, CommandResult> {
        match target {
            Some(path) if !path.trim().is_empty() => Ok(PathBuf::from(path)),
            Some(_) => Err(rejected(
                RejectCode::SaveLocationRequired,
                tr!("appProject.saveTarget"),
            )),
            None => match &self.project.path {
                Some(path) => Ok(path.clone()),
                None => Err(rejected(
                    RejectCode::SaveLocationRequired,
                    tr!("appProject.saveTarget2"),
                )),
            },
        }
    }

    /// 保存する音声。`trim` があれば、その範囲だけ。
    fn audio_payload(&self, trim: Option<SampleRange>) -> Option<AudioPayload> {
        self.recognition.audio.as_ref().map(|track| {
            let source = track.source.clone();
            if let Some(keep) = trim {
                return AudioPayload::Trimmed {
                    source,
                    keep,
                    original_name: self.project.original_name.clone(),
                };
            }
            if is_journal(&source) {
                AudioPayload::Recording { source }
            } else if self.project.path.is_none() {
                // まだ保存していない文書の音声は、取り込んだファイル（動画なら音声だけを入れる）。
                AudioPayload::Imported {
                    extension: original_extension(&source),
                    source,
                    sample_rate: track.sample_rate,
                    channels: track.channels,
                    frames: track.frames,
                    original_name: self.project.original_name.clone(),
                }
            } else {
                AudioPayload::Original {
                    extension: original_extension(&source),
                    source,
                    sample_rate: track.sample_rate,
                    channels: track.channels,
                    frames: track.frames,
                    original_name: self.project.original_name.clone(),
                }
            }
        })
    }

    /// 保存を始める。写しを作って保存中にする（書き込みはアクターが別スレッドで行う）。
    pub fn begin_save(
        &mut self,
        target: Option<&str>,
    ) -> Result<(SaveRequest, Vec<CoreEvent>), CommandResult> {
        if self.project.saving.is_some() {
            return Err(rejected(RejectCode::Saving, tr!("appProject.beginSave")));
        }
        if self.recording.is_some() {
            return Err(rejected(RejectCode::Locked, tr!("appProject.beginSave2")));
        }
        if self.trim.is_some() && self.recognition.job.is_some() {
            return Err(rejected(RejectCode::Locked, tr!("appProject.beginSave3")));
        }
        let target = self.save_target(target)?;
        // 開いているファイルへの保存なら、開いた後の外部での更新を確かめる。
        let expected = (self.project.path.as_ref() == Some(&target))
            .then_some(self.project.stamp)
            .flatten();
        let trim = self.trim;
        let document = match trim {
            None => self.document().clone(),
            // 時刻を数え直した文書は、前の保存履歴の文書とは別の音声のもの。
            Some(keep) => domain::trim::trimmed(self.document(), keep)
                .map_err(|e| rejected(crate::core::reject_code(e.kind), e.message))?,
        };
        let snapshot = ProjectSnapshot {
            meta: self.project.meta.clone(),
            document,
            speakers: self
                .speakers()
                .iter()
                .map(|s| vdoc::Speaker {
                    id: s.id,
                    name: s.name.clone(),
                    role: s.role.clone(),
                })
                .collect(),
            audio: self.audio_payload(trim),
            settings: self.project.settings.clone(),
            metadata: crate::project_metadata::trimmed_times(
                &self.project.metadata,
                self.trimmed_seconds(),
            ),
            preserved: self.project.preserved.clone(),
            app: app_stamp(),
            expected,
            revision: RevisionPlan {
                note: self.project.pending_note.clone(),
                history: trim.map_or_else(|| self.project.history.clone(), |_| History::default()),
                parent: self.project.base.filter(|_| trim.is_none()),
                new_id: self.ids.new_id(&|_| false),
            },
            changes: self.project.changes.clone(),
        };
        let save_id = self.project.next_save_id;
        self.project.next_save_id = self
            .project
            .next_save_id
            .checked_add(1)
            .expect("project save operation identity exhausted");
        self.project.saving = Some(SaveJob {
            id: save_id,
            edits: self.project.edits,
            target: target.clone(),
            audio: self.recognition.audio.as_ref().map(|a| a.source.clone()),
            trimmed: trim.is_some(),
            cut: self.trimmed_seconds(),
        });
        Ok((
            SaveRequest {
                target,
                snapshot,
                save_id,
            },
            vec![self.status_event()],
        ))
    }

    /// 保存が終わった。
    pub fn save_finished(&mut self, result: Result<SaveOutcome, VdocError>) -> Vec<CoreEvent> {
        self.save_finished_with(result, None)
    }

    /// 保存が終わった。`cached` は保存した音声の手元の写し（あればそこから読む, AT-018）。
    pub fn save_finished_with(
        &mut self,
        result: Result<SaveOutcome, VdocError>,
        cached: Option<AudioSource>,
    ) -> Vec<CoreEvent> {
        let Some(save_id) = self.project.saving.as_ref().map(|job| job.id) else {
            return Vec::new();
        };
        self.save_finished_with_id(save_id, result, cached)
            .unwrap_or_default()
    }

    /// Check a completion's identity before any dependent transaction state is mutated.
    pub(crate) fn is_current_save(&self, save_id: u64) -> bool {
        self.project
            .saving
            .as_ref()
            .is_some_and(|job| job.id == save_id)
    }

    /// Apply a completion only to the exact save operation that produced it.
    /// `None` means stale or duplicate; in that case the current save remains untouched.
    pub fn save_finished_with_id(
        &mut self,
        save_id: u64,
        result: Result<SaveOutcome, VdocError>,
        cached: Option<AudioSource>,
    ) -> Option<Vec<CoreEvent>> {
        if self
            .project
            .saving
            .as_ref()
            .is_none_or(|job| job.id != save_id)
        {
            return None;
        }
        let job = self
            .project
            .saving
            .take()
            .expect("save identity was checked");
        Some(match result {
            Ok(outcome) => {
                let durability = outcome.durability;
                let saved = outcome.project;
                // The immutable snapshot may predate journaled events applied while its
                // write was in flight. Keep the snapshot's other preserved metadata, but
                // merge forward the live monotonic cursors so save completion cannot roll
                // back the in-memory replay checkpoint.
                let mut preserved = saved.preserved.clone();
                if let Err(error) =
                    preserved.merge_applied_event_cursors_from(&self.project.preserved)
                {
                    eprintln!("app-core: 保存完了時にASRカーソルを統合できません: {error}");
                    preserved = self.project.preserved.clone();
                }
                self.project.failed = None;
                let mut events = Vec::new();
                let mut edits = job.edits;
                if job.trimmed {
                    let unchanged = edits == self.project.edits;
                    self.project.metadata =
                        crate::project_metadata::trimmed_times(&self.project.metadata, job.cut);
                    events = self.adopt_trimmed(saved.document);
                    if unchanged {
                        edits = self.project.edits;
                    }
                }
                self.mark_saved(edits);
                self.project.path = Some(job.target);
                self.project.stamp = Some(saved.stamp);
                self.project.preserved = preserved;
                self.project.base = saved.history.current;
                self.project.history = saved.history;
                self.project.saved_at(&saved.manifest.updated_at);
                self.project.pending_note = None;
                self.backups.last_save = std::time::Instant::now();
                if let Some(entry) = &saved.audio {
                    self.read_saved_audio(
                        job.audio.as_ref(),
                        job.trimmed,
                        entry,
                        &saved.path,
                        cached,
                    );
                }
                if job.trimmed {
                    events.extend(self.audio_snapshot());
                    events.push(self.playback_event());
                }
                events.extend([
                    self.status_event(),
                    self.project_event(),
                    saved_notice(&durability, self.project.is_dirty(), job.trimmed),
                ]);
                events
            }
            Err(error) => {
                let failure = contract::SaveFailure {
                    code: save_failure_code(&error).into(),
                    message: tr!("appProject.saveFinishedWithId", message = error.message),
                };
                self.project.failed = Some(failure.clone());
                vec![
                    self.status_event(),
                    self.project_event(),
                    CoreEvent::Notice {
                        level: NoticeLevel::Error,
                        code: failure.code,
                        message: failure.message,
                    },
                ]
            }
        })
    }

    /// 音声を保存したファイルの中から読むようにする（元のファイル・ジャーナルが無くなっても読める）。
    /// `before` は保存を始めたときの読み出し元。その後に音声が替わっていたら何もしない。
    fn read_saved_audio(
        &mut self,
        before: Option<&AudioSource>,
        trimmed: bool,
        entry: &AudioEntry,
        saved: &Path,
        cached: Option<AudioSource>,
    ) {
        let Some(track) = &mut self.recognition.audio else {
            return;
        };
        if before != Some(&track.source) || !(trimmed || entry.meta.frames == track.frames) {
            return;
        }
        // 録音ファイルは .vdoc に入ったので、もう要らない（録音中でなければ）。
        let journal = is_journal(&track.source);
        let released = (journal && self.recording.is_none()).then(|| track.source.path.clone());
        track.source = cached.unwrap_or_else(|| entry.source(saved));
        if trimmed {
            track.frames = entry.meta.frames;
            track.asr_samples = None;
        }
        if let Some(path) = released {
            self.release_journal(path);
        }
    }

    /// 音声の前後を切り取って保存した文書に替える（時刻が変わったので、元に戻す履歴・再生位置・
    /// 再認識の待ちは捨てる）。
    fn adopt_trimmed(&mut self, document: TranscriptDocument) -> Vec<CoreEvent> {
        self.recognition.text.clear();
        self.reset_playback();
        let speakers = std::mem::take(&mut self.speakers);
        self.reset(document, speakers)
    }

    /// 戻す Revision を確かめる（読み込みはアクターが行う）。読み出し元の .vdoc を返す。
    pub fn check_revision_restore(
        &self,
        revision: &str,
        discard_unsaved: bool,
    ) -> Result<(PathBuf, Id16), CommandResult> {
        self.check_project_switch(discard_unsaved)?;
        let found = Id16::parse(revision).filter(|id| self.project.history.get(*id).is_some());
        let (Some(id), Some(path)) = (found, self.project.path.clone()) else {
            return Err(rejected(
                RejectCode::UnknownItem,
                tr!("appProject.checkRevisionRestore"),
            ));
        };
        Ok((path, id))
    }

    /// Revision `id` の文書に置き換える（16.4）。新しい Revision は作らず、次の保存の親にする。
    /// 音声・保存先・保存履歴はそのまま。置き換えた文書は未保存になる。
    pub fn restore_revision(&mut self, id: Id16, restored: RestoredRevision) -> Outcome {
        let speakers = restored
            .speakers
            .into_iter()
            .map(|s| SpeakerEntry {
                id: s.id,
                name: s.name,
                role: s.role,
            })
            .collect();
        self.recognition.clear_speaker_map();
        self.reset_playback();
        let mut events = self.reset(restored.document, speakers);
        self.project.base = Some(id);
        self.project.failed = None;
        events.push(self.refresh_view());
        events.push(self.status_event());
        events.push(self.playback_event());
        events.push(self.project_event());
        events.push(CoreEvent::Notice {
            level: NoticeLevel::Info,
            code: "revisionRestored".into(),
            message: tr!("appProject.restoreRevision").into(),
        });
        (CommandResult::Accepted, events)
    }
}

/// 録音ファイル（ジャーナル）をそのまま読んでいる。
fn is_journal(source: &AudioSource) -> bool {
    source.slice.is_none()
        && source
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case(JOURNAL_EXTENSION))
}

/// 保存できた知らせ。`dirty` は、保存中に届いた変更がまだ残っている。
fn saved_notice(durability: &SaveDurability, dirty: bool, trimmed: bool) -> CoreEvent {
    let level = match durability {
        SaveDurability::Unconfirmed(_) => NoticeLevel::Warning,
        _ => NoticeLevel::Info,
    };
    let message = match durability {
        SaveDurability::Unconfirmed(reason) => tr!("appProject.savedNotice", reason = reason),
        _ if dirty => tr!("appProject.savedNotice2").into(),
        _ if trimmed => tr!("appProject.savedNotice3").into(),
        _ => tr!("appProject.savedNotice4").into(),
    };
    // Keep the stable saved event code for existing clients; the warning level and
    // message carry the durability distinction.
    CoreEvent::Notice {
        level,
        code: "saved".into(),
        message,
    }
}

#[cfg(test)]
mod cancelled_terminal_snapshot_tests {
    use super::*;
    use domain::{TranscriptDocument, testing::SequentialIdSource};

    fn core() -> Core {
        Core::new(
            TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
            Vec::new(),
            Box::new(SequentialIdSource::default()),
        )
    }

    fn save_initial_project(core: &mut Core, path: &std::path::Path) {
        let (request, _) = core.begin_save(path.to_str()).unwrap();
        let outcome = vdoc::save(&request.target, &request.snapshot).unwrap();
        core.save_finished_with_id(request.save_id, Ok(outcome), None)
            .unwrap();
    }

    #[test]
    fn content_epoch_is_stable_for_external_checkpoint_work_and_rotates_for_user_edits() {
        let mut core = core();
        let initial = core.ensure_content_epoch().unwrap();
        assert_eq!(core.project_state().content_epoch().unwrap(), Some(initial));

        // External ASR/checkpoint work does not change the semantic lineage.
        let document = core.document().clone();
        core.commit_external(document);
        assert_eq!(core.project_state().content_epoch().unwrap(), Some(initial));

        // A user-originated speaker operation rotates the semantic lineage.
        let (result, _) = core.execute(&contract::Command::CreateSpeaker {
            name: "Speaker 1".into(),
        });
        assert_eq!(result, contract::CommandResult::Accepted);
        let next = core.project_state().content_epoch().unwrap().unwrap();
        assert_ne!(next, initial);
    }

    #[test]
    fn restart_apply_requires_exact_epoch_and_advances_cursor_idempotently() {
        use asr_adapter::{AsrEvent, DurableEventJournal, EventKind, JournalOwner};

        let mut core = core();
        let project_id = core.project_state().project_id().to_string();
        let job_id = "job0000000000001";
        let generation = 7;
        let epoch = core.ensure_content_epoch().unwrap();
        let directory =
            std::env::temp_dir().join(format!("app-core-restart-apply-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        save_initial_project(&mut core, &directory.join("project.vdoc"));
        let path = directory.join("owned.journal");
        let owner = JournalOwner::new(project_id.clone(), job_id, generation).unwrap();
        let (journal_id, session_id, terminal_sequence) = {
            let mut journal = DurableEventJournal::open_owned(&path, &owner).unwrap();
            journal
                .append(generation, &AsrEvent::new(EventKind::Final, ""))
                .unwrap();
            let terminal_sequence = journal.append_terminal(generation).unwrap();
            (
                journal.journal_id().unwrap().to_owned(),
                journal.session_id().unwrap().to_owned(),
                terminal_sequence,
            )
        };
        let binding = vdoc::JournalRecoveryBinding::new(vdoc::JournalRecoveryBindingInput {
            journal_id: journal_id.clone(),
            project_id,
            job_id: job_id.into(),
            generation,
            session_id,
            document_revision: "cccccccccccccccc".into(),
            lifecycle: vdoc::RecoveryLifecycle::Completed,
            replay_policy: vdoc::RecoveryReplayPolicy::AppendOnly,
            terminal_sequence: Some(terminal_sequence),
        })
        .unwrap()
        .with_content_epoch(epoch);
        core.upsert_journal_recovery_binding(binding.clone())
            .unwrap();
        save_initial_project(&mut core, &directory.join("bound.vdoc"));

        let mut plan = core.open_journal_recovery_plan(&path, &binding).unwrap();
        let record = plan.next_record().unwrap().unwrap();
        assert!(
            core.apply_recovered_journal_record(&plan, record.clone())
                .unwrap()
                .0
        );
        assert_eq!(
            core.project_state()
                .applied_event_sequence(&journal_id)
                .unwrap(),
            1
        );
        assert!(
            !core
                .apply_recovered_journal_record(&plan, record)
                .unwrap()
                .0,
            "duplicate recovery records must be idempotent"
        );
        let terminal = plan.next_record().unwrap().unwrap();
        assert!(
            !core
                .apply_recovered_journal_record(&plan, terminal)
                .unwrap()
                .0
        );

        let snapshot_path = directory.join("recovered.vdoc");
        let (request, _) = core.begin_save(snapshot_path.to_str()).unwrap();
        let outcome = vdoc::save(&request.target, &request.snapshot).unwrap();
        if outcome.durability.is_usable_boundary() {
            core.verify_recovered_journal_save(&outcome, &plan).unwrap();
        } else {
            assert!(core.verify_recovered_journal_save(&outcome, &plan).is_err());
        }
        assert!(
            core.save_finished_with_id(request.save_id, Ok(outcome), None)
                .is_some()
        );
        drop(plan);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn interrupted_journal_is_frozen_saved_replayed_and_verified_without_terminal_record() {
        use asr_adapter::{AsrEvent, DurableEventJournal, EventKind, JournalOwner};

        let mut core = core();
        let project_id = core.project_state().project_id().to_string();
        let job_id = "job0000000000001";
        let generation = 7;
        let epoch = core.ensure_content_epoch().unwrap();
        let directory = std::env::temp_dir().join(format!(
            "app-core-interrupted-replay-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        save_initial_project(&mut core, &directory.join("project.vdoc"));
        let path = directory.join("owned.journal");
        let owner = JournalOwner::new(project_id.clone(), job_id, generation).unwrap();
        let (journal_id, session_id, last_sequence) = {
            let mut journal = DurableEventJournal::open_owned(&path, &owner).unwrap();
            journal
                .append(generation, &AsrEvent::new(EventKind::Final, ""))
                .unwrap();
            (
                journal.journal_id().unwrap().to_owned(),
                journal.session_id().unwrap().to_owned(),
                journal.last_sequence(),
            )
        };
        let active = vdoc::JournalRecoveryBinding::new(vdoc::JournalRecoveryBindingInput {
            journal_id: journal_id.clone(),
            project_id,
            job_id: job_id.into(),
            generation,
            session_id,
            document_revision: "cccccccccccccccc".into(),
            lifecycle: vdoc::RecoveryLifecycle::Active,
            replay_policy: vdoc::RecoveryReplayPolicy::AppendOnly,
            terminal_sequence: None,
        })
        .unwrap()
        .with_content_epoch(epoch);
        core.upsert_journal_recovery_binding(active.clone())
            .unwrap();
        save_initial_project(&mut core, &directory.join("active-bound.vdoc"));

        let reader = asr_adapter::open_owned_journal_reader(&path, &owner, 0).unwrap();
        let mut plan = core
            .stage_interrupted_journal_plan(&active, reader)
            .unwrap();
        let boundary_path = directory.join("interrupted-boundary.vdoc");
        let (boundary_request, _) = core.begin_save(boundary_path.to_str()).unwrap();
        let boundary_outcome =
            vdoc::save(&boundary_request.target, &boundary_request.snapshot).unwrap();
        if boundary_outcome.durability.is_usable_boundary() {
            core.verify_interrupted_recovery_save(&boundary_outcome, &mut plan)
                .unwrap();
        } else {
            assert!(
                core.verify_interrupted_recovery_save(&boundary_outcome, &mut plan)
                    .is_err()
            );
            core.save_finished_with_id(boundary_request.save_id, Ok(boundary_outcome), None)
                .unwrap();
            drop(plan);
            let _ = std::fs::remove_dir_all(directory);
            return;
        }
        core.save_finished_with_id(boundary_request.save_id, Ok(boundary_outcome), None)
            .unwrap();

        let record = plan.next_record().unwrap().unwrap();
        assert!(
            core.apply_recovered_journal_record(&plan, record)
                .unwrap()
                .0
        );
        assert!(plan.next_record().unwrap().is_none());

        let final_path = directory.join("interrupted-replayed.vdoc");
        let (final_request, _) = core.begin_save(final_path.to_str()).unwrap();
        let final_outcome = vdoc::save(&final_request.target, &final_request.snapshot).unwrap();
        if final_outcome.durability.is_usable_boundary() {
            core.verify_recovered_journal_save(&final_outcome, &plan)
                .unwrap();
        } else {
            assert!(
                core.verify_recovered_journal_save(&final_outcome, &plan)
                    .is_err()
            );
        }
        core.save_finished_with_id(final_request.save_id, Ok(final_outcome), None)
            .unwrap();
        assert_eq!(
            core.project_state()
                .applied_event_sequence(&journal_id)
                .unwrap(),
            last_sequence
        );
        drop(plan);
        let _ = std::fs::remove_dir_all(directory);
    }

    fn write_silence(path: &std::path::Path, seconds: u32) {
        let bytes = 16_000 * 2 * seconds;
        let mut wav = Vec::new();
        wav.extend_from_slice(b"RIFF");
        wav.extend_from_slice(&(36 + bytes).to_le_bytes());
        wav.extend_from_slice(b"WAVEfmt ");
        wav.extend_from_slice(&16_u32.to_le_bytes());
        wav.extend_from_slice(&[1, 0, 1, 0]);
        wav.extend_from_slice(&16_000_u32.to_le_bytes());
        wav.extend_from_slice(&32_000_u32.to_le_bytes());
        wav.extend_from_slice(&[2, 0, 16, 0]);
        wav.extend_from_slice(b"data");
        wav.extend_from_slice(&bytes.to_le_bytes());
        wav.resize(wav.len() + bytes as usize, 0);
        std::fs::write(path, wav).unwrap();
    }

    /// 同時発話（別チャンネルの発話に完全に重なる Final）と話者の付け直しは、認識中に反映しても、
    /// どの記録まで保存してから復旧しても、同じ本文と話者になる。
    #[test]
    #[allow(clippy::too_many_lines)] // 認識中の反映と、保存位置ごとの復旧を同じ記録で比べる
    fn overlapping_finals_and_relabels_survive_recovery_at_every_cursor() {
        use asr_adapter::{AsrEvent, Delivery, DurableEventJournal, EventKind, JournalOwner};

        let spoken = |channel, label: &str, text: &str, t0: f64, t1: f64| AsrEvent {
            channel,
            t0,
            t1,
            speech_t0: t0,
            speech_t1: t1,
            speaker: Some(label.into()),
            ..AsrEvent::new(EventKind::Final, text)
        };
        let relabel = |label: &str, turn_index, t0: f64, t1: f64| AsrEvent {
            t0,
            t1,
            speaker: Some(label.into()),
            turn_index,
            speaker_count: 2,
            ..AsrEvent::new(EventKind::Relabel, "")
        };
        let events = [
            spoken(0, "spk_0", "長い話", 1.0, 6.0),
            spoken(1, "spk_1", "相づち", 2.0, 3.0),
            spoken(0, "spk_2", "続きの話", 6.0, 8.0),
            relabel("spk_1", 0, 2.0, 3.0),
            relabel("spk_0", 1, 6.0, 8.0),
            spoken(1, "spk_1", "返事", 7.0, 9.0),
        ];
        let directory =
            std::env::temp_dir().join(format!("app-core-overlap-replay-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let wav = directory.join("silence.wav");
        write_silence(&wav, 10);
        let start = || {
            let mut core = core();
            core.set_engine(crate::EngineAvailability::Ready);
            let samples = vec![0.0_f32; 16_000 * 10];
            core.import_audio(crate::AudioTrack::from_16k_mono(
                wav.to_str().unwrap(),
                samples.into(),
            ));
            core
        };
        let result = |core: &Core| -> Vec<(String, u64, Option<String>)> {
            core.document()
                .segments()
                .iter()
                .map(|s| {
                    let id = s.chars()[0].speaker;
                    let name = core.speakers().iter().find(|e| Some(e.id) == id);
                    (
                        s.text().to_owned(),
                        s.range().start().0,
                        name.map(|e| e.name.clone()),
                    )
                })
                .collect()
        };

        let mut live = start();
        live.start_recognition().unwrap();
        for event in &events {
            live.apply_delivery(Delivery::Event(event.clone()));
        }
        let expected = result(&live);
        let texts: Vec<&str> = expected.iter().map(|(text, ..)| text.as_str()).collect();
        assert_eq!(texts, ["長い話", "相づち", "続きの話", "返事"]);
        assert_eq!(expected[0].2, expected[2].2);
        assert_eq!(expected[1].2, expected[3].2);
        assert_ne!(expected[0].2, expected[1].2);
        assert_eq!(live.speakers().len(), 2, "使われなくなった話者は残さない");

        for saved in 0..=events.len() {
            let mut core = start();
            let project_id = core.project_state().project_id().to_string();
            let epoch = core.ensure_content_epoch().unwrap();
            let path = directory.join(format!("owned-{saved}.journal"));
            let owner = JournalOwner::new(project_id.clone(), "job0000000000001", 7).unwrap();
            let mut journal = DurableEventJournal::open_owned(&path, &owner).unwrap();
            for event in &events {
                journal.append(7, event).unwrap();
            }
            let active = vdoc::JournalRecoveryBinding::new(vdoc::JournalRecoveryBindingInput {
                journal_id: journal.journal_id().unwrap().to_owned(),
                project_id,
                job_id: "job0000000000001".into(),
                generation: 7,
                session_id: journal.session_id().unwrap().to_owned(),
                document_revision: "cccccccccccccccc".into(),
                lifecycle: vdoc::RecoveryLifecycle::Active,
                replay_policy: vdoc::RecoveryReplayPolicy::AppendOnly,
                terminal_sequence: None,
            })
            .unwrap()
            .with_content_epoch(epoch);
            drop(journal);
            core.upsert_journal_recovery_binding(active.clone())
                .unwrap();
            save_initial_project(&mut core, &directory.join(format!("{saved}.vdoc")));
            let reader = asr_adapter::open_owned_journal_reader(&path, &owner, 0).unwrap();
            let mut plan = core
                .stage_interrupted_journal_plan(&active, reader)
                .unwrap();
            plan.boundary_verified = true;
            core.restore_recovery_context(&mut plan).unwrap();
            for _ in 0..saved {
                let record = plan.next_record().unwrap().unwrap();
                core.apply_recovered_journal_record(&plan, record).unwrap();
            }
            // ここまで保存した文書を開き直した: 対応はメモリに残っていない。
            let sequence = core
                .project_state()
                .applied_event_sequence(&active.journal_id)
                .unwrap();
            plan.reader = asr_adapter::open_owned_journal_reader(&path, &owner, sequence).unwrap();
            plan.starting_cursor = sequence;
            plan.unplaced_labels = None;
            core.recognition.speakers.clear();
            core.restore_recovery_context(&mut plan).unwrap();
            while let Some(record) = plan.next_record().unwrap() {
                core.apply_recovered_journal_record(&plan, record).unwrap();
            }
            let recovered = result(&core);
            let same = |rows: &[(String, u64, Option<String>)]| {
                let rows: Vec<_> = rows.iter().map(|(t, at, _)| (t.clone(), *at)).collect();
                rows
            };
            assert_eq!(same(&recovered), same(&expected), "saved={saved}");
            assert_eq!(recovered[0].2, recovered[2].2, "saved={saved}");
            assert_eq!(recovered[1].2, recovered[3].2, "saved={saved}");
            assert_ne!(recovered[0].2, recovered[1].2, "saved={saved}");
            assert_eq!(core.speakers().len(), 2, "saved={saved}");
        }
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn restart_apply_fails_closed_when_normalization_target_was_not_persisted() {
        use asr_adapter::{AsrEvent, DurableEventJournal, EventKind, JournalOwner};

        let mut core = core();
        let project_id = core.project_state().project_id().to_string();
        let job_id = "job0000000000001";
        let generation = 7;
        let epoch = core.ensure_content_epoch().unwrap();
        let directory = std::env::temp_dir().join(format!(
            "app-core-recovery-text-stage-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("owned.journal");
        let owner = JournalOwner::new(project_id.clone(), job_id, generation).unwrap();
        let (journal_id, session_id, terminal_sequence) = {
            let mut journal = DurableEventJournal::open_owned(&path, &owner).unwrap();
            journal
                .append(generation, &AsrEvent::new(EventKind::Final, "raw"))
                .unwrap();
            journal
                .append(
                    generation,
                    &AsrEvent::new(EventKind::Normalized, "normalized"),
                )
                .unwrap();
            let terminal_sequence = journal.append_terminal(generation).unwrap();
            (
                journal.journal_id().unwrap().to_owned(),
                journal.session_id().unwrap().to_owned(),
                terminal_sequence,
            )
        };
        assert!(
            core.project
                .preserved
                .advance_applied_event_cursor(&journal_id, 1)
                .unwrap()
        );
        core.mark_changed();
        save_initial_project(&mut core, &directory.join("project.vdoc"));
        let binding = vdoc::JournalRecoveryBinding::new(vdoc::JournalRecoveryBindingInput {
            journal_id: journal_id.clone(),
            project_id,
            job_id: job_id.into(),
            generation,
            session_id,
            document_revision: "cccccccccccccccc".into(),
            lifecycle: vdoc::RecoveryLifecycle::Completed,
            replay_policy: vdoc::RecoveryReplayPolicy::AppendOnly,
            terminal_sequence: Some(terminal_sequence),
        })
        .unwrap()
        .with_content_epoch(epoch);
        core.upsert_journal_recovery_binding(binding.clone())
            .unwrap();
        save_initial_project(&mut core, &directory.join("bound.vdoc"));

        let mut plan = core.open_journal_recovery_plan(&path, &binding).unwrap();
        let normalized = plan.next_record().unwrap().unwrap();
        assert!(
            core.apply_recovered_journal_record(&plan, normalized)
                .is_err()
        );
        assert_eq!(
            core.project_state()
                .applied_event_sequence(&journal_id)
                .unwrap(),
            1
        );
        drop(plan);
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn restart_apply_rejects_a_stale_content_epoch_before_cursor_mutation() {
        use asr_adapter::{AsrEvent, DurableEventJournal, EventKind, JournalOwner};

        let mut core = core();
        let project_id = core.project_state().project_id().to_string();
        let job_id = "job0000000000001";
        let generation = 7;
        let epoch = core.ensure_content_epoch().unwrap();
        let directory = std::env::temp_dir().join(format!(
            "app-core-restart-stale-epoch-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        save_initial_project(&mut core, &directory.join("project.vdoc"));
        let path = directory.join("owned.journal");
        let owner = JournalOwner::new(project_id.clone(), job_id, generation).unwrap();
        let (journal_id, session_id, terminal_sequence) = {
            let mut journal = DurableEventJournal::open_owned(&path, &owner).unwrap();
            journal
                .append(generation, &AsrEvent::new(EventKind::Final, "stale"))
                .unwrap();
            let terminal_sequence = journal.append_terminal(generation).unwrap();
            (
                journal.journal_id().unwrap().to_owned(),
                journal.session_id().unwrap().to_owned(),
                terminal_sequence,
            )
        };
        let binding = vdoc::JournalRecoveryBinding::new(vdoc::JournalRecoveryBindingInput {
            journal_id: journal_id.clone(),
            project_id,
            job_id: job_id.into(),
            generation,
            session_id,
            document_revision: "cccccccccccccccc".into(),
            lifecycle: vdoc::RecoveryLifecycle::Completed,
            replay_policy: vdoc::RecoveryReplayPolicy::AppendOnly,
            terminal_sequence: Some(terminal_sequence),
        })
        .unwrap()
        .with_content_epoch(epoch);
        core.upsert_journal_recovery_binding(binding.clone())
            .unwrap();
        save_initial_project(&mut core, &directory.join("bound.vdoc"));
        let mut plan = core.open_journal_recovery_plan(&path, &binding).unwrap();
        let record = plan.next_record().unwrap().unwrap();
        core.advance_content_epoch();
        assert!(core.apply_recovered_journal_record(&plan, record).is_err());
        assert_eq!(
            core.project_state()
                .applied_event_sequence(&journal_id)
                .unwrap(),
            0
        );
        drop(plan);
        let _ = std::fs::remove_dir_all(directory);
    }

    fn terminal_binding(core: &Core) -> vdoc::JournalRecoveryBinding {
        vdoc::JournalRecoveryBinding::new(vdoc::JournalRecoveryBindingInput {
            journal_id: "0123456789abcdef0123456789abcdef".into(),
            project_id: core.project_state().project_id().to_string(),
            job_id: "job0000000000001".into(),
            generation: 7,
            session_id: "fedcba9876543210fedcba9876543210".into(),
            document_revision: "cccccccccccccccc".into(),
            lifecycle: vdoc::RecoveryLifecycle::Cancelled,
            replay_policy: vdoc::RecoveryReplayPolicy::AppendOnly,
            terminal_sequence: Some(9),
        })
        .unwrap()
    }

    fn install_active_then_cancelled(core: &mut Core) {
        let terminal = terminal_binding(core);
        let mut active = terminal.clone();
        active.lifecycle = vdoc::RecoveryLifecycle::Active;
        active.terminal_sequence = None;
        core.upsert_journal_recovery_binding(active).unwrap();
        core.upsert_journal_recovery_binding(terminal).unwrap();
    }

    #[test]
    fn failed_terminal_snapshot_can_roll_back_exact_cancelled_binding() {
        let mut core = core();
        install_active_then_cancelled(&mut core);
        let path = std::env::temp_dir().join(format!(
            "app-core-cancelled-save-failure-{}.vdoc",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let _request = core.begin_save(path.to_str()).unwrap().0;
        core.save_finished(Err(VdocError::new(
            VdocErrorKind::Io,
            "injected terminal snapshot failure",
        )));

        assert!(
            core.rollback_journal_recovery_binding("0123456789abcdef0123456789abcdef", 9,)
                .unwrap()
        );
        let bindings = core.project_state().journal_recovery_bindings().unwrap();
        assert_eq!(bindings.len(), 1);
        assert_eq!(bindings[0].lifecycle, vdoc::RecoveryLifecycle::Active);
        assert_eq!(bindings[0].terminal_sequence, None);
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn terminal_binding_cannot_be_rolled_back_while_snapshot_is_in_flight() {
        let mut core = core();
        install_active_then_cancelled(&mut core);
        let path = std::env::temp_dir().join(format!(
            "app-core-cancelled-save-in-flight-{}.vdoc",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let _request = core.begin_save(path.to_str()).unwrap().0;
        assert!(
            core.rollback_journal_recovery_binding("0123456789abcdef0123456789abcdef", 9,)
                .is_err()
        );
        core.save_finished(Err(VdocError::new(VdocErrorKind::Io, "finish test save")));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn stale_save_completion_cannot_finish_a_save_after_project_switch() {
        let mut core = core();
        let path = std::env::temp_dir().join(format!(
            "app-core-stale-save-completion-{}.vdoc",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);

        let first = core.begin_save(path.to_str()).unwrap().0;
        assert!(core.is_current_save(first.save_id));
        assert!(
            core.save_finished_with_id(
                first.save_id,
                Err(VdocError::new(VdocErrorKind::Io, "finish first save")),
                None,
            )
            .is_some()
        );
        assert!(!core.is_current_save(first.save_id));

        assert_eq!(core.new_project(true).0, CommandResult::Accepted);
        let second = core.begin_save(path.to_str()).unwrap().0;
        assert_ne!(first.save_id, second.save_id);
        assert!(!core.is_current_save(first.save_id));
        assert!(core.is_current_save(second.save_id));
        assert!(
            core.save_finished_with_id(
                first.save_id,
                Err(VdocError::new(
                    VdocErrorKind::Io,
                    "delayed first completion"
                )),
                None,
            )
            .is_none(),
            "a stale completion must be ignored"
        );
        assert!(
            core.project_state().is_saving(),
            "the newer save must remain in flight"
        );

        assert!(
            core.save_finished_with_id(
                second.save_id,
                Err(VdocError::new(VdocErrorKind::Io, "finish second save")),
                None,
            )
            .is_some()
        );
        assert!(!core.project_state().is_saving());
        let _ = std::fs::remove_file(path);
    }
}

#[cfg(test)]
mod save_failure_code_tests {
    use super::*;

    #[test]
    fn io_failures_carry_their_storage_kind_to_the_notice_code() {
        use vdoc::storage_error::StorageProblem as P;
        let io = |kind| {
            let mut e = VdocError::new(VdocErrorKind::Io, "x");
            e.storage = Some(kind);
            e
        };
        assert_eq!(save_failure_code(&io(P::Full)), "saveFailedFull");
        assert_eq!(save_failure_code(&io(P::Denied)), "saveFailedDenied");
        assert_eq!(save_failure_code(&io(P::Other)), "saveFailed");
        assert_eq!(
            save_failure_code(&VdocError::new(VdocErrorKind::Conflict, "x")),
            "saveConflict"
        );
    }
}
