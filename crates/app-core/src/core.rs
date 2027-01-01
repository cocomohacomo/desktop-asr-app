//! コマンド処理と文書状態の保持。

use messages::tr;
use std::collections::{HashMap, HashSet, VecDeque};

use contract::{
    AssignSpeakerTarget, BreakSpeakers, Command, CommandResult, CoreEvent, DocumentView, Id16,
    NoticeLevel, RejectCode, SpeakerView, StatusView, TextOp, TextPos, TextSpan,
};
use domain::structure;
use domain::{
    ChunkId, DomainError, DomainResult, ErrorKind, IdSource, SegmentId, SpeakerId, TextPosition,
    TextRange, TranscriptDocument,
};
use editing::{DocumentChange, EditSession, SegmentReplacements, UndoHistory};

use crate::projector::{Overlay, Projector};
use crate::recognition::RecognitionState;
use crate::speakers::SpeakerOp;

/// 話者の登録情報（表示名）。声紋は ASR ライブラリの声紋ストアが正本（`voiceprint`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeakerEntry {
    pub id: SpeakerId,
    pub name: String,
    /// 役割のラベル（UX-05）。
    pub role: Option<String>,
}

/// `baseDocRevision` からの編集を受け付ける過去の版の数。
/// これより古い版を基準にした操作は `StaleRevision` で拒否する。
const RECENT_REVISIONS: usize = 64;

/// コアの状態。ドメイン状態を変更するのはこの型のメソッドだけ（単一書込者）。
pub struct Core {
    document: TranscriptDocument,
    revision: u64,
    /// 直近の版（`baseDocRevision` を基準にした編集の適用に使う）。
    recent: VecDeque<(u64, TranscriptDocument)>,
    pub(crate) history: UndoHistory<Vec<SpeakerOp>>,
    pub(crate) speakers: Vec<SpeakerEntry>,
    view: DocumentView,
    /// 直前の射影（変わった発話だけ作り直すため）。
    projector: Projector,
    pub(crate) ids: Box<dyn IdSource + Send>,
    pub(crate) recognition: RecognitionState,
    pub(crate) recording: Option<crate::recording::RecordingSession>,
    /// 録音の末尾でまだジャーナルへ書けていないフレーム数（書けるまで保存しない）。
    pub(crate) audio_tail: Option<u64>,
    /// 保存すると切り取る、音声の残す範囲（`trim.rs`）。
    pub(crate) trim: Option<domain::SampleRange>,
    pub(crate) playback: crate::playback::PlaybackState,
    pub(crate) voiceprints: crate::voiceprint::VoiceprintState,
    pub(crate) project: crate::project::ProjectState,
    pub(crate) backups: crate::backup::BackupState,
    pub(crate) leftovers: Vec<crate::backup::Leftover>,
    pub(crate) settings: crate::settings::Settings,
    /// アプリ管理 DB のバックアップの表示（ファイルの操作はアクター）。
    pub(crate) app_db: contract::AppDbBackupsView,
    /// バッチ文字起こしの表示（アクターが入れる）。
    pub(crate) batch: contract::BatchView,
    /// 確定後の自動置き換えと提案（16.37.2）。
    pub(crate) text_stage: crate::text_stage::TextStage,
    /// 異常終了で残った録音（16.26.4）。
    pub(crate) recovery: crate::recovery::RecoveryState,
}

impl std::fmt::Debug for Core {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Core")
            .field("revision", &self.revision)
            .field("segments", &self.document.segments().len())
            .finish_non_exhaustive()
    }
}

pub(crate) type Outcome = (CommandResult, Vec<CoreEvent>);

pub(crate) fn reject(code: RejectCode, message: impl Into<String>) -> Outcome {
    (CommandResult::rejected(code, message), Vec::new())
}

/// 分けられたとき、位置が見積もりなら知らせる（ADR-0002 I-22）。
pub(crate) fn notice_estimated(mut outcome: Outcome, estimated: bool) -> Outcome {
    if estimated && outcome.0 == CommandResult::Accepted {
        outcome.1.push(CoreEvent::Notice {
            level: NoticeLevel::Info,
            code: "splitTimeEstimated".into(),
            message: tr!("appCore.noticeEstimated").into(),
        });
    }
    outcome
}

fn reject_error(error: &DomainError) -> Outcome {
    reject(reject_code(error.kind), error.message.clone())
}

/// ドメインの失敗理由を拒否理由コード（ui-state-contract §6）へ対応づける。
pub(crate) fn reject_code(kind: ErrorKind) -> RejectCode {
    match kind {
        ErrorKind::NoTargetSegment => RejectCode::NoTargetSegment,
        ErrorKind::SplitAtEdge => RejectCode::SplitAtEdge,
        ErrorKind::SplitTimeUndetermined => RejectCode::SplitTimeUndetermined,
        ErrorKind::MergeNotAdjacent => RejectCode::MergeNotAdjacent,
        ErrorKind::ChunksNotAdjacent => RejectCode::ChunksNotAdjacent,
        ErrorKind::SegmentsNotAdjacent => RejectCode::SegmentsNotAdjacent,
        ErrorKind::NoValidTime => RejectCode::NoValidTime,
        ErrorKind::GraphemeBoundary => RejectCode::GraphemeBoundary,
        ErrorKind::PendingEdit => RejectCode::PendingEdit,
        ErrorKind::StaleRevision => RejectCode::StaleRevision,
        ErrorKind::InvalidMark => RejectCode::InvalidSetting,
        ErrorKind::SegmentEmpty
        | ErrorKind::SegmentContainsLineBreak
        | ErrorKind::SegmentWithoutChunk
        | ErrorKind::DuplicateId
        | ErrorKind::ChunksOverlap
        | ErrorKind::UnknownSegment
        | ErrorKind::UnknownChunk
        | ErrorKind::InvalidPosition
        | ErrorKind::InvalidRange
        | ErrorKind::MergeTooFew
        | ErrorKind::NothingToUndo
        | ErrorKind::NothingToRedo => RejectCode::InvariantViolation,
    }
}

fn invalid_id(value: &Id16) -> DomainError {
    DomainError::new(
        ErrorKind::UnknownSegment,
        tr!("appCore.invalidId", value = value.0),
    )
}

/// 本文の操作が触れる Segment（用語の候補を探す所）。
fn edited_segments(ops: &[TextOp]) -> Vec<Id16> {
    ops.iter()
        .flat_map(|op| match op {
            TextOp::Insert { at, .. } => vec![at.segment_id.clone()],
            TextOp::Delete { range } | TextOp::Replace { range, .. } => {
                vec![range.start.segment_id.clone(), range.end.segment_id.clone()]
            }
            TextOp::Paragraphs { .. } => Vec::new(),
        })
        .collect()
}

pub(crate) fn segment_id(value: &Id16) -> DomainResult<SegmentId> {
    SegmentId::parse(&value.0).ok_or_else(|| invalid_id(value))
}

pub(crate) fn chunk_id(value: &Id16) -> DomainResult<ChunkId> {
    ChunkId::parse(&value.0).ok_or_else(|| invalid_id(value))
}

pub(crate) fn speaker_id(value: &Id16) -> DomainResult<SpeakerId> {
    SpeakerId::parse(&value.0).ok_or_else(|| invalid_id(value))
}

pub(crate) fn position(value: &TextPos) -> DomainResult<TextPosition> {
    Ok(TextPosition::new(
        segment_id(&value.segment_id)?,
        value.offset as usize,
    ))
}

fn range(value: &TextSpan) -> DomainResult<TextRange> {
    Ok(TextRange::new(
        position(&value.start)?,
        position(&value.end)?,
    ))
}

/// 本文内の一括置換。操作ごとに 1 発話の中の範囲であることを確かめ、順に適用する。
fn apply_replace_ops(
    document: &TranscriptDocument,
    ops: &[TextOp],
) -> DomainResult<TranscriptDocument> {
    let mut replacements = SegmentReplacements::new(document);
    for op in ops {
        let (r, text) = match op {
            TextOp::Replace { range, text } => (range, Some(text.as_str())),
            TextOp::Delete { range } => (range, None),
            TextOp::Insert { .. } | TextOp::Paragraphs { .. } => {
                return Err(DomainError::new(
                    ErrorKind::InvalidRange,
                    tr!("appCore.applyReplaceOps"),
                ));
            }
        };
        replacements.apply(range(r)?, text)?;
    }
    replacements.finish()
}

/// 未確定編集の操作列を1つの編集セッションで適用する（対象範囲の制限 ADR-0002 I-8 を含む）。
fn apply_text_ops(
    document: &TranscriptDocument,
    ops: &[TextOp],
) -> DomainResult<TranscriptDocument> {
    let first = match &ops[0] {
        TextOp::Insert { at, .. } => position(at)?,
        TextOp::Delete { range } | TextOp::Replace { range, .. } => position(&range.start)?,
        TextOp::Paragraphs { segment_id: id, .. } => TextPosition::new(segment_id(id)?, 0),
    };
    let mut session = EditSession::begin(document, first);
    for op in ops {
        match op {
            TextOp::Insert { at, text } => {
                session.move_caret(position(at)?)?;
                session.insert(text)?;
            }
            TextOp::Delete { range: r } => {
                session.delete(range(r)?)?;
            }
            TextOp::Replace { range: r, text } => {
                session.replace(range(r)?, text)?;
            }
            TextOp::Paragraphs {
                segment_id: id,
                starts,
            } => {
                let starts: Vec<usize> = starts.iter().map(|&at| at as usize).collect();
                session.set_paragraph_starts(segment_id(id)?, &starts)?;
            }
        }
    }
    Ok(session.working().clone())
}

impl Core {
    /// 文書の音声を替える（取り込み・開く・録音の終了・閉じる）。
    pub(crate) fn set_audio(&mut self, track: Option<crate::recognition::AudioTrack>) {
        // 音声が替わったら、前の録音の書けていない末尾は今の文書のものではない。
        self.audio_tail = None;
        self.trim = None;
        self.recognition.audio = track;
        self.recognition.audio_input_mode = None;
        self.recognition.audio_meeting = false;
    }

    pub fn new(
        document: TranscriptDocument,
        speakers: Vec<SpeakerEntry>,
        mut ids: Box<dyn IdSource + Send>,
    ) -> Self {
        let revision = 1;
        let project = crate::project::ProjectState::new(ids.new_id(&|_| false));
        let mut core = Self {
            recent: VecDeque::from([(revision, document.clone())]),
            document,
            revision,
            history: UndoHistory::default(),
            speakers,
            projector: Projector::default(),
            view: DocumentView {
                doc_revision: revision,
                audio: None,
                chunks: Vec::new(),
                segments: Vec::new(),
                speakers: Vec::new(),
                locks: Vec::new(),
                trim: None,
            },
            ids,
            recognition: RecognitionState::default(),
            recording: None,
            audio_tail: None,
            trim: None,
            playback: crate::playback::PlaybackState::default(),
            voiceprints: crate::voiceprint::VoiceprintState::default(),
            project,
            backups: crate::backup::BackupState::default(),
            leftovers: Vec::new(),
            settings: crate::settings::Settings::default(),
            app_db: contract::AppDbBackupsView {
                unavailable: Some(tr!("appCore.coreNew").into()),
                working: false,
                items: Vec::new(),
            },
            batch: contract::BatchView {
                unavailable: Some(tr!("appCore.coreNew").into()),
                paused: false,
                throttle: contract::BatchThrottle::Full,
                last_output_dir: None,
                jobs: Vec::new(),
                completed: 0,
                total: 0,
            },
            text_stage: crate::text_stage::TextStage::default(),
            recovery: crate::recovery::RecoveryState::default(),
        };
        core.view = core.project();
        core
    }

    pub fn speakers(&self) -> &[SpeakerEntry] {
        &self.speakers
    }

    pub(crate) fn add_speaker(&mut self, speaker: SpeakerEntry) {
        // ASR-discovered speakers are part of the owning recognition append, not a user edit.
        self.mark_changed();
        self.speakers.push(speaker);
    }

    /// 認識が付けた名前 `from` のままなら `to` に替える。
    pub(crate) fn replace_speaker_name(&mut self, id: SpeakerId, from: &str, to: &str) {
        if let Some(speaker) = self
            .speakers
            .iter_mut()
            .find(|s| s.id == id && s.name == from)
        {
            to.clone_into(&mut speaker.name);
            self.mark_changed();
        }
    }

    /// 文書を差し替えて新しく始める（Undo 履歴・過去の版は捨てる）。版は進める。
    pub(crate) fn reset(
        &mut self,
        document: TranscriptDocument,
        speakers: Vec<SpeakerEntry>,
    ) -> Vec<CoreEvent> {
        self.revision += 1;
        self.advance_content_epoch();
        self.document = document;
        self.speakers = speakers;
        // 位置を進めて、前の文書で覚えた保存の位置に一致しないようにする。
        self.history.clear();
        self.trim = None;
        self.text_stage.clear();
        self.recent = VecDeque::from([(self.revision, self.document.clone())]);
        self.view = self.project();
        vec![
            CoreEvent::DocumentSnapshot {
                document: self.view.clone(),
            },
            self.undo_state(),
        ]
    }

    /// ユーザー操作以外（ASR の Final 等）による変更を確定する。Undo の対象にしない。
    pub(crate) fn commit_external(&mut self, document: TranscriptDocument) -> Vec<CoreEvent> {
        self.commit(document)
    }

    fn project(&mut self) -> DocumentView {
        let mut projector = std::mem::take(&mut self.projector);
        let (chunks, segments) = projector.project(&self.document, |segment| Overlay {
            locked: self.is_locked_segment(segment.id()),
            ..self.text_stage.overlay(segment)
        });
        self.projector = projector;
        let mut view = DocumentView {
            doc_revision: self.revision,
            audio: self.audio_info(),
            chunks,
            segments,
            speakers: speaker_views(&self.speakers),
            locks: Vec::new(),
            trim: self.trim_view(),
        };
        // 使い回した射影が、全体を作り直したものと違わないこと（試験でいつも確かめる）。
        #[cfg(debug_assertions)]
        self.assert_projection(&view);
        self.project_locks(&mut view);
        view
    }

    #[cfg(debug_assertions)]
    fn assert_projection(&self, view: &DocumentView) {
        let mut full = crate::projection::document_view(
            &self.document,
            self.revision,
            &speaker_views(&self.speakers),
        );
        full.audio = self.audio_info();
        full.trim = self.trim_view();
        for (shown, segment) in full.segments.iter_mut().zip(self.document.segments()) {
            let shown = std::sync::Arc::make_mut(shown);
            let overlay = self.text_stage.overlay(segment);
            shown.locked = self.is_locked_segment(segment.id());
            shown.auto_replaced = overlay.auto_replaced;
            shown.suggestions = overlay.suggestions;
        }
        assert_eq!(*view, full, "差分で求めた射影が全体の射影と違います");
    }

    /// 音声（録音中なら録音）の情報が射影と食い違っていれば、射影を直して文書全体を送り直す。
    /// 差分（`DocumentPatch`）は音声の情報を運ばないので、音声を付け替えたら必ず呼ぶ。
    /// 送らないと UI は「音声がありません」のままになり、時間を既定の 16 kHz で読んで
    /// タイムラインが実際より長くなる（48 kHz の録音で 3 倍）。
    pub(crate) fn audio_snapshot(&mut self) -> Option<CoreEvent> {
        let audio = self.audio_info();
        if self.view.audio == audio {
            return None;
        }
        self.view.audio = audio;
        Some(CoreEvent::DocumentSnapshot {
            document: self.view.clone(),
        })
    }

    /// 文書は変えずに射影だけを作り直す（ロックの開始・終了）。版は進める。
    pub(crate) fn refresh_view(&mut self) -> CoreEvent {
        let document = self.document.clone();
        self.publish(document, false).remove(0)
    }

    /// Undo 単位として記録して確定する。
    pub(crate) fn commit_recorded(
        &mut self,
        label: &str,
        change: DocumentChange,
        document: TranscriptDocument,
    ) -> Vec<CoreEvent> {
        if change.is_empty() {
            return self.commit(document);
        }
        // ASR-owned normalized/correction appends are part of the journal's semantic epoch.
        self.with_history_op(|core| {
            core.record(label, change);
            core.commit(document)
        })
    }

    /// 認識による本文と話者一覧の変更を、1 つの Undo 単位として記録して確定する。
    pub(crate) fn commit_with_speakers(
        &mut self,
        label: &str,
        change: DocumentChange,
        ops: Vec<SpeakerOp>,
        document: TranscriptDocument,
    ) -> Vec<CoreEvent> {
        self.with_history_op(|core| {
            core.apply_speaker_ops(&ops);
            core.history.record_with(label, change, ops);
            core.commit(document)
        })
    }

    /// 本文だけの操作を Undo 単位として記録する（空の変更は記録しない）。
    pub(crate) fn record(&mut self, label: &str, change: DocumentChange) {
        if !change.is_empty() {
            self.history.record_with(label, change, Vec::new());
        }
    }

    pub fn document(&self) -> &TranscriptDocument {
        &self.document
    }

    pub(crate) fn document_revision(&self) -> u64 {
        self.revision
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn view(&self) -> &DocumentView {
        &self.view
    }

    /// 購読開始・再同期時に送るイベント（文書全体と現在の状態）。
    pub fn snapshot_events(&self) -> Vec<CoreEvent> {
        vec![
            CoreEvent::DocumentSnapshot {
                document: self.view.clone(),
            },
            self.undo_state(),
            self.status_event(),
            self.playback_event(),
            self.voiceprint_event(),
            self.project_event(),
            self.backups_event(),
            self.leftovers_event(),
            self.recoveries_event(),
            self.asr_settings_event(),
            self.dictionaries_event(),
            self.key_bindings_event(),
            self.features_event(),
            self.app_db_event(),
            self.batch_event(),
        ]
    }

    /// 現在の状態から作ったステータス。
    pub(crate) fn status_event(&self) -> CoreEvent {
        CoreEvent::StatusChanged {
            status: self.status(),
        }
    }

    pub fn status(&self) -> StatusView {
        use crate::recognition::EngineAvailability;
        use contract::{AsrState, Issue, LiveEngineState, NoticeLevel, Progress};
        let mut status = StatusView::idle();
        status
            .limited_by_memory
            .clone_from(&self.settings.limited_by_memory);
        let (running, queued, completed, total) = crate::batch::batch_counts(&self.batch);
        status.batch = contract::BatchStatus {
            running,
            queued,
            progress: if total > 0 {
                Progress::Determinate {
                    done: u64::from(completed),
                    total: u64::from(total),
                }
            } else {
                Progress::None
            },
        };
        status.engines.live = match &self.recognition.engine {
            EngineAvailability::Preparing => LiveEngineState::Preparing,
            EngineAvailability::Ready => LiveEngineState::Ready,
            EngineAvailability::Unavailable(reason) | EngineAvailability::Failed(reason) => {
                status.issues.push(Issue {
                    level: NoticeLevel::Warning,
                    code: "asrUnavailable".into(),
                    message: tr!("appCore.status", reason = reason),
                });
                LiveEngineState::Error
            }
        };
        // 分けた発話の再認識は、操作を妨げないので状態には出さない（Chunk の表示だけで知らせる）。
        if let Some(job) = self
            .recognition
            .job
            .filter(|_| !self.recognition.text.is_background())
        {
            status.asr.state = if job.cancelling {
                AsrState::Cancelling
            } else {
                AsrState::Running
            };
            status.asr.stage = Some(
                if job.cancelling {
                    tr!("appCore.status2")
                } else if self.recognition.rerecognition.is_some()
                    || self.recognition.text.is_running()
                {
                    tr!("appCore.status3")
                } else {
                    tr!("appCore.status4")
                }
                .into(),
            );
            status.asr.progress = Progress::Indeterminate;
            status.asr.job_id = self.whole_file_job();
        }
        status.asr.resumable = self.resume_position().is_some();
        self.recording_status(&mut status);
        status.save = self.save_status();
        status
    }

    /// コマンドを処理する。拒否した場合は状態を変えない。
    pub fn execute(&mut self, command: &Command) -> (CommandResult, Vec<CoreEvent>) {
        let save_before = self.save_status().state;
        let (result, mut events) = self.execute_command(command);
        // 編集・Undo・Redo で保存状態が変わったら、ヘッダーと閉じる確認が古い表示のまま残らないよう知らせる。
        if self.save_status().state != save_before {
            let has_status = events
                .iter()
                .any(|e| matches!(e, CoreEvent::StatusChanged { .. }));
            if !has_status {
                events.push(self.status_event());
                events.push(self.project_event());
            }
        }
        (result, events)
    }

    /// コマンド以外（認識の結果・Job の終了）による変更で保存状態が変わったら、最後に知らせる。
    /// 途中の `StatusChanged` は変更前の保存状態を運ぶことがある（再認識はロックを外してから反映する）。
    pub(crate) fn with_save_state_events(
        &mut self,
        change: impl FnOnce(&mut Self) -> Vec<CoreEvent>,
    ) -> Vec<CoreEvent> {
        let save_before = self.save_status().state;
        let mut events = change(self);
        if self.save_status().state != save_before {
            events.push(self.status_event());
            events.push(self.project_event());
        }
        events
    }

    #[allow(clippy::too_many_lines)] // コマンドの振り分け
    fn execute_command(&mut self, command: &Command) -> (CommandResult, Vec<CoreEvent>) {
        if let Some(rejected) = self.read_only_rejection(command) {
            return (rejected, Vec::new());
        }
        match command {
            Command::GetDocumentSnapshot => (CommandResult::Accepted, self.snapshot_events()),
            Command::CommitSegmentEdit {
                base_doc_revision,
                ops,
            } => {
                if ops.is_empty() {
                    return (CommandResult::Accepted, Vec::new());
                }
                let before = self.document.clone();
                let only_paragraphs = ops.iter().all(|op| matches!(op, TextOp::Paragraphs { .. }));
                let label = if only_paragraphs {
                    tr!("appCore.executeCommand")
                } else {
                    tr!("appCore.executeCommand2")
                };
                let (result, mut events) =
                    self.edit(*base_doc_revision, label, |doc, _| apply_text_ops(doc, ops));
                if result == CommandResult::Accepted {
                    events.extend(self.term_suggestions(&before, &edited_segments(ops)));
                }
                (result, events)
            }
            Command::ReplaceInSegments {
                base_doc_revision,
                ops,
            } => {
                if ops.is_empty() {
                    return (CommandResult::Accepted, Vec::new());
                }
                let before = self.document.clone();
                let (result, mut events) = self.edit(
                    *base_doc_revision,
                    tr!("appCore.executeCommand3"),
                    |doc, _| apply_replace_ops(doc, ops),
                );
                if result == CommandResult::Accepted {
                    events.extend(self.term_suggestions(&before, &edited_segments(ops)));
                }
                (result, events)
            }
            Command::ApplySuggestion {
                base_doc_revision,
                segment_id,
                suggestion_id,
            } => self.apply_suggestion(*base_doc_revision, segment_id, suggestion_id),
            Command::DiscardRecoveryLater { recovery_id } => self.hide_recovery(recovery_id),
            Command::DismissSuggestion {
                segment_id,
                suggestion_id,
            } => self.dismiss_suggestion(segment_id, suggestion_id),
            Command::SetSegmentsReviewed {
                base_doc_revision,
                segment_ids,
                reviewed,
            } => {
                let label = if *reviewed {
                    tr!("appCore.executeCommand4")
                } else {
                    tr!("appCore.executeCommand5")
                };
                self.edit(*base_doc_revision, label, |doc, _| {
                    let targets = segment_ids
                        .iter()
                        .map(segment_id)
                        .collect::<DomainResult<Vec<_>>>()?;
                    structure::set_reviewed(doc, &targets, *reviewed)
                })
            }
            Command::SetSegmentNote {
                base_doc_revision,
                segment_id: target,
                heading,
                note,
            } => self.edit(
                *base_doc_revision,
                tr!("appCore.executeCommand6"),
                |doc, _| {
                    structure::set_note(doc, segment_id(target)?, heading.clone(), note.clone())
                },
            ),
            Command::SplitSegment {
                base_doc_revision,
                at,
            } => {
                let mut estimated = false;
                let outcome = self.edit_splitting(
                    *base_doc_revision,
                    tr!("appCore.executeCommand7"),
                    |doc, ids| {
                        estimated = structure::needs_estimated_split(doc, position(at)?);
                        Ok(structure::split_segment(doc, position(at)?, ids)?.document)
                    },
                );
                notice_estimated(outcome, estimated)
            }
            Command::SplitAt {
                base_doc_revision,
                at,
            } => {
                let mut estimated = false;
                let outcome =
                    self.edit_splitting(*base_doc_revision, tr!("appCore.splitAt"), |doc, ids| {
                        let (split, guessed) =
                            structure::split_at(doc, domain::SamplePosition(at.0), ids)?;
                        estimated = guessed;
                        Ok(split)
                    });
                notice_estimated(outcome, estimated)
            }
            Command::BreakParagraph {
                base_doc_revision,
                at,
                speakers,
            } => self.break_paragraph(*base_doc_revision, at, speakers.as_ref()),
            Command::JoinParagraph {
                base_doc_revision,
                segment_ids,
                speaker_id: speaker,
            } => self.join_paragraph(*base_doc_revision, segment_ids, speaker.as_ref()),
            Command::MergeSegments {
                base_doc_revision,
                segment_ids,
                join_chunks: Some(true),
            } => self.merge_with_chunks(*base_doc_revision, segment_ids),
            Command::MergeSegments {
                base_doc_revision,
                segment_ids,
                ..
            } => self.edit(
                *base_doc_revision,
                tr!("appCore.executeCommand8"),
                |doc, ids| {
                    let targets = segment_ids
                        .iter()
                        .map(segment_id)
                        .collect::<DomainResult<Vec<_>>>()?;
                    Ok(structure::merge_segments(doc, &targets, ids)?.document)
                },
            ),
            Command::MoveSegmentBoundary {
                base_doc_revision,
                segment_id: target,
                to,
            } => {
                self.edit(
                    *base_doc_revision,
                    tr!("appCore.executeCommand9"),
                    |doc, _| {
                        let target = segment_id(target)?;
                        Ok(structure::move_segment_boundary(
                            doc,
                            target,
                            domain::SamplePosition(to.0),
                        )?
                        .document)
                    },
                )
            }
            Command::MergeChunks {
                base_doc_revision,
                chunk_ids,
            } => self.edit(
                *base_doc_revision,
                tr!("appCore.executeCommand10"),
                |doc, ids| {
                    let targets = chunk_ids
                        .iter()
                        .map(chunk_id)
                        .collect::<DomainResult<Vec<_>>>()?;
                    structure::merge_chunks(doc, &targets, ids)
                },
            ),
            Command::AssignSpeaker {
                base_doc_revision,
                target,
                speaker_id: speaker,
            } => {
                let mut chosen = Vec::new();
                let outcome = self.edit(
                    *base_doc_revision,
                    tr!("appCore.executeCommand11"),
                    |doc, _| {
                        let speaker = speaker.as_ref().map(speaker_id).transpose()?;
                        let result = match target {
                            AssignSpeakerTarget::Segments { segment_ids } => {
                                let targets = segment_ids
                                    .iter()
                                    .map(segment_id)
                                    .collect::<DomainResult<Vec<_>>>()?;
                                chosen.clone_from(&targets);
                                structure::assign_speaker(doc, &targets, speaker)?
                            }
                            AssignSpeakerTarget::SpanAt { at } => {
                                chosen.push(position(at)?.segment);
                                structure::assign_speaker_to_span_at(doc, position(at)?, speaker)?
                            }
                        };
                        Ok(result.document)
                    },
                );
                if outcome.0 == CommandResult::Accepted {
                    self.recognition.text.speaker.choose(chosen);
                }
                outcome
            }
            Command::Undo | Command::Redo if self.saving_rejection().is_some() => {
                (self.saving_rejection().expect("確認済み"), Vec::new())
            }
            Command::Undo | Command::Redo if self.history_locked(command) => {
                reject(RejectCode::Locked, tr!("appCore.executeCommand12"))
            }
            Command::Undo => self.with_history_op(|core| match core.history.undo(&core.document) {
                Ok(document) => {
                    if let Some(entry) = core.history.peek_redo() {
                        let (label, change) = (entry.label.clone(), entry.change.clone());
                        core.log_change(
                            &tr!("appCore.executeCommand13", label = label),
                            &change,
                            true,
                        );
                    }
                    core.advance_content_epoch();
                    let ops = core.history.peek_redo().map(|e| e.extra.clone());
                    core.revert_speaker_ops(&ops.unwrap_or_default());
                    (CommandResult::Accepted, core.commit(document))
                }
                Err(e) => reject_error(&e),
            }),
            Command::Redo => self.with_history_op(|core| match core.history.redo(&core.document) {
                Ok(document) => {
                    if let Some(entry) = core.history.peek_undo() {
                        let (label, change) = (entry.label.clone(), entry.change.clone());
                        core.log_change(
                            &tr!("appCore.executeCommand14", label = label),
                            &change,
                            false,
                        );
                    }
                    core.advance_content_epoch();
                    let ops = core.history.peek_undo().map(|e| e.extra.clone());
                    core.apply_speaker_ops(&ops.unwrap_or_default());
                    (CommandResult::Accepted, core.commit(document))
                }
                Err(e) => reject_error(&e),
            }),
            Command::TrimAudio { keep } => self.trim_audio(*keep),
            Command::CreateSpeaker { name } => self.create_speaker(name),
            Command::RenameSpeaker { speaker_id, name } => self.rename_speaker(speaker_id, name),
            Command::MergeSpeakers {
                base_doc_revision,
                source_id,
                target_id,
            } => self.merge_speakers(*base_doc_revision, source_id, target_id),
            Command::DeleteSpeaker {
                base_doc_revision,
                speaker_id,
            } => self.delete_speaker(*base_doc_revision, speaker_id),
            Command::SetSpeakerRole { speaker_id, role } => {
                self.set_speaker_role(speaker_id, role.as_deref())
            }
            Command::CancelJob { job_id } => self.cancel_job(job_id),
            Command::SetProjectMetadata { metadata } => self.set_project_metadata(metadata),
            Command::SetAsrSettings { .. }
            | Command::SetLivePartials { .. }
            | Command::SetRecognitionOptions { .. }
            | Command::SetKeyBindings { .. }
            | Command::SetHotwords { .. }
            | Command::SetProjectAsrSetting { .. }
            | Command::SetProjectRecognitionMode { .. }
            | Command::SetProjectDictionaries { .. }
            | Command::SetProjectKnownSpeakers { .. }
            | Command::CreateDictionary { .. }
            | Command::RenameDictionary { .. }
            | Command::DeleteDictionary { .. }
            | Command::SetDictionaryTerms { .. }
            | Command::AddDictionaryTerm { .. }
            | Command::UpdateDictionaryTerm { .. }
            | Command::DeleteDictionaryTerm { .. }
            | Command::ExportSettings { .. }
            | Command::ImportSettings { .. }
            | Command::ExportKeyBindings { .. }
            | Command::ImportKeyBindings { .. }
            | Command::SetChangeHistorySettings { .. }
            | Command::SetDictionaryCategories { .. }
            | Command::TransferDictionaryTerms { .. }
            | Command::ImportDictionaryCsv { .. }
            | Command::RequestDictionaryTerms { .. } => self.execute_settings(command.clone()),
            Command::MoveChunkBoundary {
                base_doc_revision,
                chunk_id: target,
                edge,
                to,
            } => self.move_chunk_boundary(*base_doc_revision, target, *edge, *to),
            Command::JoinIntoChunk {
                base_doc_revision,
                segment_ids,
            } => self.join_into_chunk(*base_doc_revision, segment_ids),
            Command::ExtractChunk {
                base_doc_revision,
                from,
                to,
            } => self.extract_chunk(*base_doc_revision, from, to),
            Command::CreateChunk {
                base_doc_revision,
                from,
                to,
                text: Some(text),
            } => self.create_chunk_with_text(*base_doc_revision, *from, *to, text),
            Command::ClearRange {
                base_doc_revision,
                from,
                to,
            } => self.clear_range(*base_doc_revision, *from, *to),
            Command::LocateText { at } => self.locate_text(at),
            Command::GetChangeHistory { segment_id } => (
                CommandResult::Accepted,
                vec![self.change_history_event(segment_id.as_ref())],
            ),
            _ => reject(RejectCode::NotImplemented, tr!("appCore.executeCommand15")),
        }
    }

    /// `base` の版を基準に操作を行い、その差分を最新の文書へ適用する。
    ///
    /// 基準の版より後に届いた変更（ASRのFinal等）は、操作の対象と重ならなければ保持される。
    /// 重なる場合は `StaleRevision` で拒否する（16.29.4）。
    pub(crate) fn edit(
        &mut self,
        base: u64,
        label: &str,
        operation: impl FnOnce(
            &TranscriptDocument,
            &mut dyn IdSource,
        ) -> DomainResult<TranscriptDocument>,
    ) -> Outcome {
        self.edit_inner(base, label, Vec::new(), operation)
    }

    /// 改段落（`speakers` があれば前後の話者も変える）。
    fn break_paragraph(
        &mut self,
        base: u64,
        at: &TextPos,
        speakers: Option<&BreakSpeakers>,
    ) -> Outcome {
        let count = self.document.segments().len();
        let revision = self.revision;
        let mut estimated = false;
        let mut outcome = self.edit_splitting(base, tr!("appCore.breakParagraph"), |doc, ids| {
            let at = position(at)?;
            estimated = structure::needs_estimated_split(doc, at);
            let Some(speakers) = speakers else {
                return Ok(structure::break_paragraph(doc, at, ids)?.0);
            };
            let (doc, after) = if at.offset == 0 {
                // 前の発話と同じ Chunk なら、話者を変えるときも分ける。
                (
                    structure::cut_chunk_before(doc, at.segment, ids)?,
                    at.segment,
                )
            } else {
                let before = speakers.before.as_ref().map(speaker_id).transpose()?;
                let split = structure::split_segment(doc, at, ids)?;
                let right = split.caret.map_or(at.segment, |c| c.segment);
                let index = split.document.index_of(right).unwrap_or_default();
                let left = split.document.segments()[index.saturating_sub(1)].id();
                let doc = structure::assign_speaker(&split.document, &[left], before)?;
                (doc.document, right)
            };
            let mut targets = vec![after];
            for id in &speakers.following {
                targets.push(segment_id(id)?);
            }
            let speaker = speakers.after.as_ref().map(speaker_id).transpose()?;
            Ok(structure::assign_speaker(&doc, &targets, speaker)?.document)
        });
        // 音の長さが足りず、段落の印だけを付けた。
        if at.offset > 0 && revision != self.revision && count == self.document.segments().len() {
            outcome.1.push(CoreEvent::Notice {
                level: NoticeLevel::Info,
                code: "paragraphOnly".into(),
                message: tr!("appCore.breakParagraph2").into(),
            });
            return outcome;
        }
        notice_estimated(outcome, estimated)
    }

    /// 本文の操作と話者一覧の変更を 1 つの Undo 単位として確定する（話者の統合）。
    pub(crate) fn edit_with_speakers(
        &mut self,
        base: u64,
        label: &str,
        ops: Vec<SpeakerOp>,
        operation: impl FnOnce(&TranscriptDocument) -> DomainResult<TranscriptDocument>,
    ) -> Outcome {
        self.edit_inner(base, label, ops, |doc, _| operation(doc))
    }

    fn edit_inner(
        &mut self,
        base: u64,
        label: &str,
        ops: Vec<SpeakerOp>,
        operation: impl FnOnce(
            &TranscriptDocument,
            &mut dyn IdSource,
        ) -> DomainResult<TranscriptDocument>,
    ) -> Outcome {
        if let Some(rejection) = self.saving_rejection() {
            return (rejection, Vec::new());
        }
        let Some(base_document) = self
            .recent
            .iter()
            .find(|(r, _)| *r == base)
            .map(|(_, d)| d.clone())
        else {
            return reject(RejectCode::StaleRevision, tr!("appCore.editInner"));
        };
        let edited = match operation(&base_document, self.ids.as_mut()) {
            Ok(d) => d,
            Err(e) => return reject_error(&e),
        };
        let change = DocumentChange::compute(&base_document, &edited);
        if change.is_empty() && ops.is_empty() {
            return (CommandResult::Accepted, Vec::new());
        }
        if self.touches_lock(&change) {
            return reject(RejectCode::Locked, tr!("appCore.editInner2"));
        }
        let applied = change.apply_to(&self.document).or_else(|e| {
            if self.restore_replaced_text(&change) {
                return change.apply_to(&self.document);
            }
            Err(e)
        });
        match applied {
            Ok(document) => self.with_history_op(|core| {
                core.log_change(label, &change, false);
                core.remember_originals(&change);
                if ops.is_empty() {
                    core.record(label, change);
                } else {
                    core.apply_speaker_ops(&ops);
                    core.history.record_with(label, change, ops);
                }
                // User-originated semantic edits invalidate any in-flight restart-recovery binding.
                core.advance_content_epoch();
                (CommandResult::Accepted, core.commit(document))
            }),
            Err(e) => reject_error(&e),
        }
    }

    /// 発話単位の変更履歴に 1 件足す（設定で切っていれば何もしない）。
    /// `invert` は元に戻すとき（変化の前後を入れ替えて記録する）。
    fn log_change(&mut self, label: &str, change: &DocumentChange, invert: bool) {
        if !self.settings.record_changes {
            return;
        }
        let mut segments: Vec<vdoc::SegmentChangeRecord> = Vec::new();
        for block in &change.segment_blocks {
            let (before, after) = if invert {
                (&block.after, &block.before)
            } else {
                (&block.before, &block.after)
            };
            // 一括の操作では 1 つの範囲に全発話が入るので、ID で引く（総当たりにしない）。
            let texts: HashMap<SegmentId, &str> =
                after.iter().map(|s| (s.id(), s.text())).collect();
            let known: HashSet<SegmentId> = before.iter().map(|s| s.id()).collect();
            for segment in before {
                segments.push(vdoc::SegmentChangeRecord {
                    segment_id: segment.id().to_string(),
                    before: Some(segment.text().to_owned()),
                    after: texts.get(&segment.id()).map(|&text| text.to_owned()),
                });
            }
            for segment in after.iter().filter(|s| !known.contains(&s.id())) {
                segments.push(vdoc::SegmentChangeRecord {
                    segment_id: segment.id().to_string(),
                    before: None,
                    after: Some(segment.text().to_owned()),
                });
            }
        }
        if segments.is_empty() {
            return;
        }
        self.project.changes.append(
            vdoc::now_iso8601(),
            self.settings.editor(),
            label.to_owned(),
            segments,
        );
    }

    /// 変更履歴（新しい順。発話を指定すればその発話に関わる記録だけ）。
    pub(crate) fn change_history_event(&self, segment_id: Option<&Id16>) -> CoreEvent {
        const MAX_SHOWN: usize = 1000;
        let log = &self.project.changes;
        let matching: Vec<&vdoc::ChangeRecord> = log
            .records
            .iter()
            .rev()
            .filter(|r| segment_id.is_none_or(|id| r.segments.iter().any(|s| s.segment_id == id.0)))
            .collect();
        CoreEvent::ChangeHistory {
            segment_id: segment_id.cloned(),
            total: u32::try_from(matching.len()).unwrap_or(u32::MAX),
            verified: log.verify(),
            records: matching
                .into_iter()
                .take(MAX_SHOWN)
                .map(|r| contract::ChangeRecordView {
                    at: r.at.clone(),
                    author: r.author.clone(),
                    label: r.label.clone(),
                    omitted: r.omitted,
                    segments: r
                        .segments
                        .iter()
                        .map(|s| contract::SegmentChangeView {
                            segment_id: Id16(s.segment_id.clone()),
                            before: s.before.clone(),
                            after: s.after.clone(),
                        })
                        .collect(),
                })
                .collect(),
        }
    }

    /// 新しい文書を確定し、版を進め、差分イベントを作る。
    pub(crate) fn commit(&mut self, document: TranscriptDocument) -> Vec<CoreEvent> {
        self.publish(document, true)
    }

    /// 文書を確定する。`changed` なら内容の変更として未保存にする（射影の作り直しだけなら `false`）。
    fn publish(&mut self, document: TranscriptDocument, changed: bool) -> Vec<CoreEvent> {
        if changed {
            self.mark_changed();
        }
        self.revision += 1;
        self.document = document;
        self.recent
            .push_back((self.revision, self.document.clone()));
        if self.recent.len() > RECENT_REVISIONS {
            self.recent.pop_front();
        }
        let view = self.project();
        // 差分は切り取りを運ばない。
        let patch = (self.view.trim == view.trim)
            .then(|| crate::projection::diff(&self.view, &view))
            .flatten();
        let event = match patch {
            Some(patch) => CoreEvent::DocumentPatch { patch },
            None => CoreEvent::DocumentSnapshot {
                document: view.clone(),
            },
        };
        self.view = view;
        vec![event, self.undo_state()]
    }

    fn history_locked(&self, command: &Command) -> bool {
        let entry = if matches!(command, Command::Undo) {
            self.history.peek_undo()
        } else {
            self.history.peek_redo()
        };
        entry.is_some_and(|e| self.touches_lock(&e.change) || self.trim_blocked(&e.extra))
    }

    fn undo_state(&self) -> CoreEvent {
        CoreEvent::UndoStateChanged {
            can_undo: self.history.can_undo(),
            can_redo: self.history.can_redo(),
            undo_label: self.history.peek_undo().map(|e| e.label.clone()),
            redo_label: self.history.peek_redo().map(|e| e.label.clone()),
        }
    }
}

fn speaker_views(speakers: &[SpeakerEntry]) -> Vec<SpeakerView> {
    speakers
        .iter()
        .map(|s| SpeakerView {
            id: Id16(s.id.to_string()),
            name: s.name.clone(),
            role: s.role.clone(),
        })
        .collect()
}
