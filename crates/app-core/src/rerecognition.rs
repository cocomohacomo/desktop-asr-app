//! 再認識（ロードマップ P3-02, 基本仕様 7章・16.2・16.8・16.18.3）。
//!
//! - 対象（隣接する Chunk、または波形で指定した範囲）から前・対象・後の認識コンテキストを決め
//!   （`domain::recognition::plan_recognition`）、その範囲の音声だけを認識器へ渡す。
//! - 実行中は範囲の Segment・Chunk をロックし、編集・Undo・再生を拒否する。範囲外は使える。
//! - 途中の Partial・Final は文書へ反映しない。正常に終わったときだけ一括で置き換え、
//!   1 つの Undo 単位にする。本文は、全体の文字起こしと同じく正文化・採用された補正の後の文にする。失敗・取り消しでは開始前の本文・Chunk・話者・時刻をそのまま残す。
//! - 認識器は 1 つ（ライブ用）を共有するので、録音中・ほかの認識中は始めない。
//!   新しいセッションの話者番号は既存の話者へ対応づけず、置き換える本文の話者を同じ文字・時刻の所へ
//!   引き継ぐ（ADR-0002 I-13）。引き継ぐ話者が無い発話は、後で声から判定する。

use messages::tr;
use std::sync::Arc;

use contract::{
    CommandResult, ContextSlotView, CoreEvent, Id16, NoticeLevel, Progress, RecognitionLock,
    RecognitionLockState, RecognitionWindowView, RejectCode, SamplePos, SampleSpan,
};
use domain::recognition::{
    ContextSlot, RecognitionPlan, RecognitionWindow, RecognizedSegment, apply_recognition,
    clear_range, insert_chunk, place_by_text, plan_recognition, recut_chunk, settle_head,
    without_repeats,
};
use domain::{
    ChunkId, ErrorKind, SamplePosition, SampleRange, Segment, SegmentId, SpeakerId, TimePrecision,
    TranscriptChar, TranscriptDocument, text,
};
use editing::DocumentChange;

use asr_adapter::{AsrEvent, EventKind, MICROPHONE_SPEAKER};

use crate::core::{Core, Outcome, reject_code};
use crate::recognition::{EngineAvailability, StartedJob, final_chars, to_sample};
use crate::text_match::unchanged;
use crate::text_stage::{clean, key, moved_starts, rewritten};

/// 前・対象・後の各区間の最短の長さ（秒）。短ければ隣の音声区間へ広げる（16.2, ADR-0002 I-11）。
pub const MIN_CONTEXT_SECONDS: u32 = 1;
/// 新しく作る Chunk のいちばん短い長さ（ミリ秒）。
const MIN_NEW_CHUNK_MS: u64 = 500;
/// 発話の終わりまで聞かせるために、範囲の後ろへ足す長さの上限（秒）。
const MAX_TAIL_SECONDS: u64 = 10;

/// 再認識の結果の入れ方。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReRecognitionKind {
    /// 前・対象・後の Chunk を置き換える。
    Replace,
    /// 発話の無い所に新しい Chunk を作る（ADR-0002 I-26）。
    Create,
    /// 選んだ時刻の範囲を 1 つの Chunk に切り出す（ADR-0002 I-28）。
    Recut,
}

/// 実行中の再認識。
#[derive(Debug, Clone)]
pub struct ReRecognition {
    pub plan: RecognitionPlan,
    /// 認識器へ渡した音の範囲。
    pub input: SampleRange,
    pub kind: ReRecognitionKind,
    /// Undo の表示名。
    pub label: &'static str,
    /// 届いた Final（完了まで文書へ反映しない）。
    pub finals: Vec<AsrEvent>,
    /// `finals` への正文化・補正（届いた順）。
    pub texts: Vec<AsrEvent>,
}

impl ReRecognition {
    /// この再認識の Final への正文化・補正なら預かる。
    pub(crate) fn keep_text_event(&mut self, event: &AsrEvent) -> bool {
        let ours = self.finals.iter().any(|f| key(f) == key(event));
        if ours {
            self.texts.push(event.clone());
        }
        ours
    }
}

/// 本文を置き換える正文化・補正の文（提案だけのものは `None`）。
fn settled_text(event: &AsrEvent) -> Option<String> {
    let settles = match event.kind {
        EventKind::Normalized => true,
        EventKind::Correction => event.correction_applied,
        _ => false,
    };
    settles
        .then(|| clean(&event.text))
        .filter(|text| !text.is_empty())
}

fn rejected(code: RejectCode, message: impl Into<String>) -> CommandResult {
    CommandResult::rejected(code, message)
}

fn span(range: SampleRange) -> SampleSpan {
    SampleSpan {
        start: SamplePos(range.start().0),
        end: SamplePos(range.end().0),
    }
}

fn slot(slot: ContextSlot) -> ContextSlotView {
    match slot {
        ContextSlot::Null => ContextSlotView::Null,
        ContextSlot::Audio(range) => ContextSlotView::Audio {
            start: SamplePos(range.start().0),
            end: SamplePos(range.end().0),
        },
    }
}

impl Core {
    /// 隣接する Chunk の再認識を始める。
    pub fn request_rerecognition(
        &mut self,
        chunk_ids: &[Id16],
    ) -> Result<StartedJob, CommandResult> {
        self.rerecognize_chunks(chunk_ids, tr!("appRerecognition.requestRerecognition"))
    }

    /// Chunk の結合を再認識つきで行うか（音声認識が使え、文書に音声がある）。
    /// 使えなければ構造だけを結合する（ADR-0002 I-14）。
    pub fn merge_rerecognizes(&self) -> bool {
        self.engine_usable() && self.recognition.audio.is_some()
    }

    /// 隣接する Chunk を 1 つに結合して再認識する（6.5・9.1: 結合と再認識で 1 つの Undo 単位）。
    pub fn merge_chunks_and_rerecognize(
        &mut self,
        chunk_ids: &[Id16],
    ) -> Result<StartedJob, CommandResult> {
        self.rerecognize_chunks(chunk_ids, tr!("appRerecognition.mergeChunksAndRerecognize"))
    }

    fn rerecognize_chunks(
        &mut self,
        chunk_ids: &[Id16],
        label: &'static str,
    ) -> Result<StartedJob, CommandResult> {
        let mut chunks = Vec::new();
        for value in chunk_ids {
            let chunk = ChunkId::parse(&value.0).and_then(|id| self.document().chunk(id).copied());
            match chunk {
                Some(chunk) if !chunks.contains(&chunk) => chunks.push(chunk),
                Some(_) => {}
                None => {
                    return Err(rejected(
                        RejectCode::InvariantViolation,
                        tr!("appRerecognition.str", value = value.0),
                    ));
                }
            }
        }
        chunks.sort_by_key(|c| c.range.start());
        let (Some(first), Some(last)) = (chunks.first(), chunks.last()) else {
            return Err(rejected(
                RejectCode::InvariantViolation,
                tr!("appRerecognition.str2"),
            ));
        };
        if chunks
            .windows(2)
            .any(|w| w[0].range.end() != w[1].range.start())
        {
            return Err(rejected(
                RejectCode::ChunksNotAdjacent,
                tr!("appRerecognition.str3"),
            ));
        }
        let target = first.range.hull(&last.range);
        self.start_rerecognition(target, label)
    }

    /// 波形で指定した範囲を対象に、Chunk を分割して再認識する。
    pub fn rerecognize_range(
        &mut self,
        from: SamplePos,
        to: SamplePos,
    ) -> Result<StartedJob, CommandResult> {
        let Some(target) = SampleRange::new(from.0, to.0) else {
            return Err(rejected(
                RejectCode::NoValidTime,
                tr!("appRerecognition.rerecognizeRange"),
            ));
        };
        self.start_rerecognition(target, tr!("appRerecognition.rerecognizeRange2"))
    }

    /// 認識器と音声を使えるか。
    fn check_rerecognition(&self) -> Result<(), CommandResult> {
        match &self.recognition.engine {
            EngineAvailability::Unavailable(reason) | EngineAvailability::Failed(reason) => {
                return Err(rejected(
                    RejectCode::FeatureUnavailable,
                    tr!("appRerecognition.str4", reason = reason),
                ));
            }
            EngineAvailability::Preparing | EngineAvailability::Ready => {}
        }
        if self.recognition.job.is_some() || self.recording.is_some() || self.saving_trim() {
            return Err(rejected(RejectCode::Locked, tr!("appRerecognition.str5")));
        }
        if self.recognition.audio.is_none() {
            return Err(rejected(
                RejectCode::FeatureUnavailable,
                tr!("appRerecognition.str6"),
            ));
        }
        Ok(())
    }

    fn start_rerecognition(
        &mut self,
        target: SampleRange,
        label: &'static str,
    ) -> Result<StartedJob, CommandResult> {
        self.check_rerecognition()?;
        let audio = self.recognition.audio.as_ref().expect("音声を確かめた後");
        let min_len = u64::from(audio.sample_rate) * u64::from(MIN_CONTEXT_SECONDS);
        let plan =
            plan_recognition(self.document(), audio.frames, target, min_len).map_err(|e| {
                let code = if e.kind == ErrorKind::InvalidRange {
                    RejectCode::NoValidTime
                } else {
                    reject_code(e.kind)
                };
                rejected(code, e.message)
            })?;
        let range = plan.window.input_range();
        Ok(self.begin_rerecognition(plan, range, ReRecognitionKind::Replace, label))
    }

    fn begin_rerecognition(
        &mut self,
        plan: RecognitionPlan,
        input: SampleRange,
        kind: ReRecognitionKind,
        label: &'static str,
    ) -> StartedJob {
        let audio = self.recognition.audio.as_ref().expect("音声を確かめた後");
        let samples = audio.input_range(input.start().0, input.end().0);
        let job = self.new_job();
        self.recognition.rerecognition = Some(ReRecognition {
            plan,
            input,
            kind,
            label,
            finals: Vec::new(),
            texts: Vec::new(),
        });
        let events = vec![self.status_event(), self.lock_event(), self.refresh_view()];
        (job, samples, events)
    }

    /// 発話の無い `[from, to)` を認識し、新しい Chunk にする（ADR-0002 I-26）。
    pub fn create_chunk(
        &mut self,
        base: u64,
        from: SamplePos,
        to: SamplePos,
    ) -> Result<StartedJob, CommandResult> {
        self.check_rerecognition()?;
        let range = self.new_chunk_range(base, from, to)?;
        self.check_empty(range)?;
        let label = tr!("appRerecognition.createChunk");
        Ok(self.recognize_only(range, ReRecognitionKind::Create, label))
    }

    /// `[from, to)` を認識し、ちょうど 1 つの Chunk に切り出す（ADR-0002 I-28）。
    pub fn recut_chunk(
        &mut self,
        base: u64,
        from: SamplePos,
        to: SamplePos,
    ) -> Result<StartedJob, CommandResult> {
        self.check_rerecognition()?;
        let range = self.new_chunk_range(base, from, to)?;
        let label = tr!("appRerecognition.recutChunk");
        Ok(self.recognize_only(range, ReRecognitionKind::Recut, label))
    }

    /// 時刻が `[from, to)` の中の文字を消す。
    pub(crate) fn clear_range(&mut self, base: u64, from: SamplePos, to: SamplePos) -> Outcome {
        let Some(range) = SampleRange::new(from.0, to.0) else {
            let message = tr!("domainRecognition.clearRangeEmpty");
            return (rejected(RejectCode::NoValidTime, message), Vec::new());
        };
        self.edit(base, tr!("appRerecognition.clearRange"), |doc, ids| {
            clear_range(doc, range, ids)
        })
    }

    /// `range` だけを対象に認識を始める。
    fn recognize_only(
        &mut self,
        range: SampleRange,
        kind: ReRecognitionKind,
        label: &'static str,
    ) -> StartedJob {
        let audio = self.recognition.audio.as_ref().expect("範囲を確かめた後");
        // 短い範囲でも文字が欠けないよう、前後の音も聞かせる（使うのは範囲の中の文字だけ）。
        let input = audio.with_context(range).unwrap_or(range);
        // 話の途中で音が切れると、範囲の中の文字まで変わる。本文にある発話の途中なら、その終わりまで聞かせる。
        let second = u64::from(audio.sample_rate);
        let end = self
            .document()
            .segments()
            .iter()
            .map(|s| s.range())
            .filter(|s| s.start() < input.end() && input.end() < s.end())
            .map(|s| s.end().0 + second / 2)
            .filter(|end| *end <= range.end().0 + MAX_TAIL_SECONDS * second)
            .fold(input.end().0, u64::max)
            .min(audio.frames);
        let input = SampleRange::new(input.start().0, end).unwrap_or(input);
        let window = RecognitionWindow::new(ContextSlot::Null, range, ContextSlot::Null)
            .expect("前後が無い");
        let plan = RecognitionPlan {
            window,
            chunks: self
                .document()
                .chunks_intersecting(range)
                .iter()
                .map(|c| c.id)
                .collect(),
            segments: self
                .document()
                .segments()
                .iter()
                .filter(|s| s.range().intersects(&range))
                .map(|s| s.id())
                .collect(),
        };
        self.begin_rerecognition(plan, input, kind, label)
    }

    /// 発話の無い `[from, to)` に、打った文字 `text` の発話を持つ新しい Chunk を作る。
    pub(crate) fn create_chunk_with_text(
        &mut self,
        base: u64,
        from: SamplePos,
        to: SamplePos,
        text: &str,
    ) -> Outcome {
        let range = self.new_chunk_range(base, from, to);
        let range = match range.and_then(|range| self.check_empty(range).map(|()| range)) {
            Ok(range) => range,
            Err(rejection) => return (rejection, Vec::new()),
        };
        let line: String = text
            .chars()
            .map(|c| if text::is_line_break(c) { ' ' } else { c })
            .collect();
        let chars: Vec<TranscriptChar> = text::graphemes(line.trim())
            .into_iter()
            .map(TranscriptChar::new)
            .collect();
        let mut created = Vec::new();
        let outcome = self.edit(base, tr!("appRerecognition.createChunk"), |doc, ids| {
            let typed = RecognizedSegment {
                range,
                chars,
                precision: TimePrecision::Segment,
                language: None,
            };
            let (doc, new) = insert_chunk(doc, range, vec![typed], ids)?;
            created.clone_from(&new);
            // 認識の結果で上書きしない。
            let segments = doc.segments().iter().map(|s| {
                if new.contains(&s.id()) {
                    Arc::new(s.as_ref().clone().mark_edited(true))
                } else {
                    Arc::clone(s)
                }
            });
            doc.with_segments(segments.collect())
        });
        if outcome.0 == CommandResult::Accepted && self.engine_usable() {
            self.queue_new_speaker_checks(&created, None);
        }
        outcome
    }

    /// 新しい Chunk を作れる範囲か。
    fn new_chunk_range(
        &self,
        base: u64,
        from: SamplePos,
        to: SamplePos,
    ) -> Result<SampleRange, CommandResult> {
        if self.recording.is_some() || self.saving_trim() {
            return Err(rejected(RejectCode::Locked, tr!("appRerecognition.str5")));
        }
        let Some(audio) = &self.recognition.audio else {
            return Err(rejected(
                RejectCode::FeatureUnavailable,
                tr!("appRerecognition.str6"),
            ));
        };
        if base != self.revision() {
            return Err(rejected(
                RejectCode::StaleRevision,
                tr!("appTextRecognition.rerecognizeSelection3"),
            ));
        }
        let shortest = u64::from(audio.sample_rate) * MIN_NEW_CHUNK_MS / 1000;
        let range = SampleRange::new(from.0, to.0.min(audio.frames))
            .filter(|range| range.len() >= shortest)
            .ok_or_else(|| {
                rejected(
                    RejectCode::NoValidTime,
                    tr!(
                        "appRerecognition.newChunkShort",
                        seconds = format_args!(
                            "{}.{}",
                            MIN_NEW_CHUNK_MS / 1000,
                            MIN_NEW_CHUNK_MS % 1000 / 100
                        )
                    ),
                )
            })?;
        Ok(range)
    }

    fn check_empty(&self, range: SampleRange) -> Result<(), CommandResult> {
        let mut segments = self.document().segments().iter();
        if segments.any(|s| s.range().intersects(&range)) {
            return Err(rejected(
                RejectCode::NoValidTime,
                tr!("domainRecognition.insertChunkOverlap"),
            ));
        }
        Ok(())
    }

    /// 新しい Chunk の認識の終了。文字が出なければ何も変えない。
    fn finish_new_chunk(&mut self, done: &ReRecognition) -> Vec<CoreEvent> {
        let mut events = vec![self.status_event(), self.lock_event()];
        let range = done.plan.window.target();
        let rate = self.document().sample_rate().hertz();
        let speakers: Vec<Option<SpeakerId>> = done
            .finals
            .iter()
            .map(|event| self.channel_speaker(event))
            .collect();
        let mut heard = recognized(&done.finals, &speakers, &done.texts, rate, done.input);
        settle_head(self.document(), range, &mut heard);
        place_by_text(self.document(), range, &mut heard);
        let results: Vec<_> = heard.into_iter().filter_map(|r| within(r, range)).collect();
        let results = without_repeats(self.document(), range, results);
        if results.is_empty() {
            events.extend([
                self.refresh_view(),
                CoreEvent::Notice {
                    level: NoticeLevel::Info,
                    code: "chunkNotHeard".into(),
                    message: tr!("appRerecognition.chunkNotHeard").into(),
                },
            ]);
            return events;
        }
        let current = self.document().clone();
        let recut = done.kind == ReRecognitionKind::Recut;
        let made = if recut {
            self.recut(&current, range, results)
        } else {
            insert_chunk(&current, range, results, self.ids.as_mut())
                .map(|(next, created)| (next, created, None))
        };
        let (next, created, speaker) = match made {
            Ok(inserted) => inserted,
            Err(e) => {
                events.extend([
                    self.refresh_view(),
                    CoreEvent::Notice {
                        level: NoticeLevel::Error,
                        code: "reRecognitionRejected".into(),
                        message: tr!("appRerecognition.newChunkRejected", message = e.message),
                    },
                ]);
                return events;
            }
        };
        let segment_ids: Vec<Id16> = created.iter().map(|s| Id16(s.to_string())).collect();
        let change = DocumentChange::compute(&current, &next);
        self.recognition.text.speaker.carry_chosen(&change);
        events.extend(self.commit_recorded(done.label, change, next));
        events.extend(self.suggest_for_rerecognized(&done.finals, &done.texts, &segment_ids));
        self.queue_new_speaker_checks(&created, speaker);
        events.push(CoreEvent::FinalCommitted {
            doc_revision: self.revision(),
            segment_ids,
        });
        events.push(CoreEvent::Notice {
            level: NoticeLevel::Info,
            code: "reRecognitionDone".into(),
            message: if recut {
                tr!("appRerecognition.recutDone")
            } else {
                tr!("appRerecognition.newChunkDone")
            }
            .into(),
        });
        events
    }

    /// `range` を 1 つの Chunk に切り出した文書と、できた発話、元の話者。
    fn recut(
        &mut self,
        current: &TranscriptDocument,
        range: SampleRange,
        results: Vec<RecognizedSegment>,
    ) -> domain::DomainResult<(TranscriptDocument, Vec<SegmentId>, Option<SpeakerId>)> {
        let microphone = self.microphone_speaker();
        let recut = recut_chunk(current, range, results, move_paragraphs, self.ids.as_mut())?;
        // 話者の決まらなかった発話は元の話者のままにし、後で声から判定する（マイクの話者は、
        // チャンネルで決まるので引き継がない）。
        let speaker = recut.speaker.filter(|s| Some(*s) != microphone);
        // 何人かの文字を差し替えたときは、同じ文字・時刻の所の話者を引き継ぐ。
        let replaced = current.segments().iter();
        let replaced = replaced.filter(|s| s.range().intersects(&range));
        let old = self.spoken_chars(replaced, |at| range.contains(at));
        let segments = recut.document.segments().iter().map(|s| {
            if speaker.is_none() && recut.created.contains(&s.id()) {
                let mut chars = s.chars().to_vec();
                carry_speakers(&old, std::iter::once((s.range(), &mut chars)));
                return s.with_chars(chars).map(Arc::new);
            }
            let unknown = s.chars().iter().all(|c| c.speaker.is_none());
            if speaker.is_none() || !unknown || !recut.created.contains(&s.id()) {
                return Ok(Arc::clone(s));
            }
            let chars = s.chars().iter().cloned();
            s.with_chars(chars.map(|c| c.with_speaker(speaker)).collect())
                .map(Arc::new)
        });
        let segments = segments.collect::<domain::DomainResult<Vec<_>>>()?;
        Ok((
            recut.document.with_segments(segments)?,
            recut.created,
            speaker,
        ))
    }

    /// 実行中の再認識のロック（画面向け）。
    pub(crate) fn recognition_lock(&self) -> Option<RecognitionLock> {
        let rerecognition = self.recognition.rerecognition.as_ref()?;
        let job = self.recognition.job?;
        let window = &rerecognition.plan.window;
        Some(RecognitionLock {
            job_id: Id16(job.id.to_string()),
            state: if job.cancelling {
                RecognitionLockState::Cancelling
            } else {
                RecognitionLockState::Running
            },
            locked_segment_ids: rerecognition
                .plan
                .segments
                .iter()
                .map(|s| Id16(s.to_string()))
                .collect(),
            locked_range: span(window.input_range()),
            window: RecognitionWindowView {
                before: slot(window.before()),
                target: span(window.target()),
                after: slot(window.after()),
            },
            progress: Progress::Indeterminate,
        })
    }

    pub(crate) fn lock_event(&self) -> CoreEvent {
        CoreEvent::RecognitionLockChanged {
            locks: self.recognition_lock().into_iter().collect(),
        }
    }

    /// 再認識の対象（ロック中）の発話か。
    pub(crate) fn is_locked_segment(&self, id: SegmentId) -> bool {
        self.recognition
            .rerecognition
            .as_ref()
            .is_some_and(|r| r.plan.segments.contains(&id))
    }

    /// ロック中の Chunk を射影へ反映する（発話は [`Self::is_locked_segment`]）。
    pub(crate) fn project_locks(&self, view: &mut contract::DocumentView) {
        view.locks = self.recognition_lock().into_iter().collect();
        if let Some(range) = self.text_recognition_range() {
            for chunk in &mut view.chunks {
                if chunk.start.0 < range.end().0 && range.start().0 < chunk.end.0 {
                    Arc::make_mut(chunk).state = contract::ChunkState::Recognizing;
                }
            }
        }
        let Some(rerecognition) = &self.recognition.rerecognition else {
            return;
        };
        let chunks: Vec<String> = rerecognition
            .plan
            .chunks
            .iter()
            .map(ToString::to_string)
            .collect();
        for chunk in &mut view.chunks {
            if chunks.contains(&chunk.id.0) {
                Arc::make_mut(chunk).state = contract::ChunkState::Recognizing;
            }
        }
    }

    /// ロックしている音声範囲（再生の禁止に使う）。
    pub(crate) fn locked_range(&self) -> Option<SampleRange> {
        self.recognition
            .rerecognition
            .as_ref()
            .map(|r| r.plan.window.input_range())
    }

    /// 変更がロック中の Segment・Chunk に触れるか（編集・Undo・Redo を拒否する）。
    pub(crate) fn touches_lock(&self, change: &DocumentChange) -> bool {
        let Some(rerecognition) = &self.recognition.rerecognition else {
            return false;
        };
        let plan = &rerecognition.plan;
        let range = plan.window.input_range();
        change
            .segments_before()
            .chain(change.segments_after())
            .any(|id| plan.segments.contains(&id))
            || change
                .chunks_before
                .iter()
                .chain(&change.chunks_after)
                .any(|c| plan.chunks.contains(&c.id) || c.range.intersects(&range))
    }

    /// 再認識の終了: 正常なら結果で置き換え、そうでなければ何も変えずにロックを外す。
    pub(crate) fn finish_rerecognition(&mut self, error: Option<String>) -> Vec<CoreEvent> {
        let Some(rerecognition) = self.recognition.rerecognition.take() else {
            return Vec::new();
        };
        let cancelled = self.recognition.job.take().is_some_and(|j| j.cancelling);
        let kept = tr!("appRerecognition.finishRerecognition");
        let failure = if cancelled {
            Some((
                NoticeLevel::Info,
                "reRecognitionCancelled",
                tr!("appRerecognition.finishRerecognition2", kept = kept),
            ))
        } else {
            error.map(|message| {
                (
                    NoticeLevel::Error,
                    "reRecognitionFailed",
                    tr!(
                        "appRerecognition.finishRerecognition3",
                        message = message,
                        kept = kept
                    ),
                )
            })
        };
        if let Some((level, code, message)) = failure {
            return vec![
                self.status_event(),
                self.lock_event(),
                self.refresh_view(),
                CoreEvent::Notice {
                    level,
                    code: code.into(),
                    message,
                },
            ];
        }

        if rerecognition.kind != ReRecognitionKind::Replace {
            return self.finish_new_chunk(&rerecognition);
        }
        let ReRecognition {
            plan,
            label,
            finals,
            texts,
            ..
        } = rerecognition;
        let rate = self.document().sample_rate().hertz();
        let speakers: Vec<Option<SpeakerId>> = finals
            .iter()
            .map(|event| self.channel_speaker(event))
            .collect();
        let mut results = recognized(&finals, &speakers, &texts, rate, plan.window.input_range());
        let current = self.document().clone();
        carry_paragraphs(&current, &plan, &mut results);
        let replaced = current.segments().iter();
        let replaced = replaced.filter(|s| plan.segments.contains(&s.id()));
        let old = self.spoken_chars(replaced, |_| true);
        carry_speakers(&old, results.iter_mut().map(|r| (r.range, &mut r.chars)));
        let next = match apply_recognition(&current, &plan, results, self.ids.as_mut()) {
            Ok(next) => next,
            Err(e) => {
                return vec![
                    self.status_event(),
                    self.lock_event(),
                    self.refresh_view(),
                    CoreEvent::Notice {
                        level: NoticeLevel::Error,
                        code: "reRecognitionRejected".into(),
                        message: tr!(
                            "appRerecognition.finishRerecognition4",
                            message = e.message,
                            kept = kept
                        ),
                    },
                ];
            }
        };
        let change = DocumentChange::compute(&current, &next);
        let created: Vec<SegmentId> = change.segments_after().collect();
        self.recognition.text.speaker.carry_chosen(&change);
        let segment_ids: Vec<Id16> = change
            .segments_after()
            .map(|s| Id16(s.to_string()))
            .collect();
        let count = segment_ids.len();
        let mut events = vec![self.status_event(), self.lock_event()];
        events.extend(self.commit_recorded(label, change, next));
        events.extend(self.suggest_for_rerecognized(&finals, &texts, &segment_ids));
        self.queue_new_speaker_checks(&created, None);
        events.push(CoreEvent::FinalCommitted {
            doc_revision: self.revision(),
            segment_ids,
        });
        events.push(CoreEvent::Notice {
            level: NoticeLevel::Info,
            code: "reRecognitionDone".into(),
            message: tr!("appRerecognition.finishRerecognition5", count = count),
        });
        events
    }
}

impl Core {
    /// チャンネルで決まった話者（Web会議のマイク、1 人 1 マイク）。声で決めた話者の番号は、別の
    /// セッションでは別の人かもしれないので使わない（ADR-0002 I-13・I-23）。
    fn channel_speaker(&mut self, event: &AsrEvent) -> Option<SpeakerId> {
        match event.speaker.as_deref()? {
            MICROPHONE_SPEAKER => self.speaker_for(Some(MICROPHONE_SPEAKER), None),
            label if label.starts_with("ch_") => self.recognition.speaker_of(label),
            _ => None,
        }
    }

    /// 差し替える発話 `segments` のうち、始まりが `inside` の文字と話者。
    /// Web会議のマイクの話者はチャンネルで決まるので除く（ADR-0002 I-23）。
    fn spoken_chars<'a>(
        &self,
        segments: impl Iterator<Item = &'a Arc<Segment>>,
        inside: impl Fn(SamplePosition) -> bool,
    ) -> Vec<SpokenChar<'a>> {
        let meeting = self.recognizes_audio_as_meeting();
        let microphone = meeting.then(|| self.microphone_speaker()).flatten();
        let mut old = Vec::new();
        for segment in segments {
            let mut at = segment.range().start();
            for c in segment.chars() {
                at = c.alignment.map_or(at, |a| a.start);
                if inside(at) && (microphone.is_none() || c.speaker != microphone) {
                    old.push(SpokenChar {
                        text: &c.text,
                        speaker: c.speaker,
                        range: segment.range(),
                        at,
                    });
                }
            }
        }
        old
    }

    /// 再認識でできた発話（`ids`）に、同音語・補正の提案を付ける。
    ///
    /// 提案は本文の上の位置で届くので、本文がその文のままの発話にだけ付ける。
    pub(crate) fn suggest_for_rerecognized(
        &mut self,
        finals: &[AsrEvent],
        texts: &[AsrEvent],
        ids: &[Id16],
    ) -> Vec<CoreEvent> {
        let mut free: Vec<(SegmentId, String)> = ids
            .iter()
            .filter_map(|id| {
                let segment = self.document().segment(SegmentId::parse(&id.0)?)?;
                Some((segment.id(), segment.text().to_owned()))
            })
            .collect();
        // Segment は開始の順に並ぶので、同じ文が 2 つあっても順に当てる。
        let mut finals: Vec<&AsrEvent> = finals.iter().collect();
        finals.sort_by(|a, b| a.speech_t0.total_cmp(&b.speech_t0));
        let mut events = Vec::new();
        for event in finals {
            let ours = || texts.iter().filter(|t| key(t) == key(event));
            let settled = ours().filter_map(settled_text).next_back();
            let body = settled.unwrap_or_else(|| clean(&event.text));
            let Some(at) = free.iter().position(|(_, text)| *text == body) else {
                continue;
            };
            let (segment, _) = free.remove(at);
            self.text_stage.record_final(event, segment, &body);
            // 本文は最後の文になっているので、前の文へ戻す出し直しは渡さない。
            let last = ours().rfind(|t| t.kind == EventKind::Normalized);
            let last = last.filter(|t| clean(&t.text) == body);
            let offered =
                ours().filter(|t| t.kind == EventKind::Correction && !t.correction_applied);
            for text in last.into_iter().chain(offered) {
                events.extend(self.apply_text_event(text));
            }
        }
        events
    }
}

/// 前後の音も聞かせて認識した発話のうち、`range` の中の文字だけにしたもの。
/// 時刻の無い文字は、すぐ前の文字と同じ側とみなす。
fn within(result: RecognizedSegment, range: SampleRange) -> Option<RecognizedSegment> {
    let time = |c: &TranscriptChar| c.alignment.map(|a| a.start);
    let chars = if result.chars.iter().any(|c| time(c).is_some()) {
        let mut inside = range.contains(result.range.start());
        let own = result.chars.into_iter().filter(|c| {
            inside = time(c).map_or(inside, |at| range.contains(at));
            inside
        });
        // 前の発話の終わりの句読点を、頭に残さない。
        own.skip_while(|c| !c.text.chars().any(char::is_alphanumeric))
            .collect()
    } else {
        let middle = result.range.start().0.midpoint(result.range.end().0);
        if !range.contains(SamplePosition(middle)) {
            return None;
        }
        result.chars
    };
    let clamp = |at: u64| at.clamp(range.start().0, range.end().0);
    let own = SampleRange::new(clamp(result.range.start().0), clamp(result.range.end().0))?;
    (!Vec::is_empty(&chars)).then_some(RecognizedSegment {
        range: own,
        chars,
        ..result
    })
}

/// 置き換える発話の段落の始まりを、再認識の結果の同じ文字へ移す（時刻は使わない）。
/// 先頭の段落の始まりは、結果の先頭に残す。
fn carry_paragraphs(
    document: &TranscriptDocument,
    plan: &RecognitionPlan,
    results: &mut [RecognizedSegment],
) {
    let mut before: Vec<&str> = Vec::new();
    let mut starts: Vec<usize> = Vec::new();
    for segment in document
        .segments()
        .iter()
        .filter(|s| plan.segments.contains(&s.id()))
    {
        let from = before.len();
        if segment.marks().paragraph {
            starts.push(from);
        }
        starts.extend(segment.paragraph_starts().iter().map(|at| from + at));
        before.extend(segment.chars().iter().map(|c| c.text.as_str()));
    }
    results.sort_by_key(|r| (r.range.start(), r.range.end()));
    place_paragraphs(&before, starts, results);
}

/// 差し替える文字 `before` の段落の始まりを、時刻順の `results` の同じ文字へ移す。
fn move_paragraphs(before: &[TranscriptChar], results: &mut [RecognizedSegment]) {
    let starts = (0..before.len()).filter(|&i| before[i].paragraph).collect();
    let before: Vec<&str> = before.iter().map(|c| c.text.as_str()).collect();
    place_paragraphs(&before, starts, results);
}

fn place_paragraphs(before: &[&str], starts: Vec<usize>, results: &mut [RecognizedSegment]) {
    if starts.is_empty() {
        return;
    }
    let after: Vec<&str> = results
        .iter()
        .flat_map(|r| r.chars.iter().map(|c| c.text.as_str()))
        .collect();
    let kept = unchanged(before, &after, |a, b| a == b);
    let head = starts.first() == Some(&0);
    let mut moved = moved_starts(starts.into_iter().filter(|&at| at > 0), &kept);
    if head {
        moved.push(0);
    }
    let mut chars: Vec<_> = results.iter_mut().flat_map(|r| &mut r.chars).collect();
    for at in moved {
        if let Some(c) = chars.get_mut(at) {
            c.paragraph = true;
        }
    }
}

/// 差し替える前の文字と、その話者・発話の範囲・時刻（無ければ直前の文字の時刻）。
struct SpokenChar<'a> {
    text: &'a str,
    speaker: Option<SpeakerId>,
    range: SampleRange,
    at: SamplePosition,
}

/// 話者の無い結果 `results`（範囲と文字）に、差し替える前の文字 `old` の話者を引き継ぐ。
///
/// 同じ文字が続く所はその話者に、間の変わった文字は直前の話者にする。同じ文字の無い結果は、時刻のいちばん
/// 近い文字の話者にする。もともと話者の無かった所は、無いままにする。
fn carry_speakers<'a>(
    old: &[SpokenChar],
    results: impl Iterator<Item = (SampleRange, &'a mut Vec<TranscriptChar>)>,
) {
    /// たまたま 1 文字だけ同じだった所で話者を変えないための、続きの長さ。
    const MIN_RUN: usize = 2;
    let is_word = |text: &str| text.chars().any(char::is_alphanumeric);
    let old: Vec<&SpokenChar> = old.iter().filter(|c| is_word(c.text)).collect();
    if old.is_empty() {
        return;
    }
    let mut results: Vec<_> = results
        .filter(|(_, chars)| chars.iter().all(|c| c.speaker.is_none()))
        .collect();
    let new: Vec<&str> = results
        .iter()
        .flat_map(|(_, chars)| chars.iter().map(|c| c.text.as_str()))
        .filter(|text| is_word(text))
        .collect();
    let same = unchanged(&old, &new, |a, b| a.text == *b);
    let mut matched = same.into_iter();
    for (range, chars) in &mut results {
        // 同じ話者が続く所: （始まりの文字の位置、話者、同じ文字の数）。
        let mut runs: Vec<(usize, Option<SpeakerId>, usize)> = Vec::new();
        for (i, c) in chars.iter().enumerate() {
            if !is_word(&c.text) {
                continue;
            }
            let Some(speaker) = matched.next().flatten().map(|at| old[at].speaker) else {
                continue;
            };
            match runs.last_mut() {
                Some((_, last, count)) if *last == speaker => *count += 1,
                _ => runs.push((i, speaker, 1)),
            }
        }
        if runs.iter().any(|(_, _, count)| *count >= MIN_RUN) {
            runs.retain(|(_, _, count)| *count >= MIN_RUN);
            // 話者の分かる所があれば、無かった所もその話者にする。
            if runs.iter().any(|(_, speaker, _)| speaker.is_some()) {
                runs.retain(|(_, speaker, _)| speaker.is_some());
            }
        } else {
            let middle = range.start().0.midpoint(range.end().0);
            let near = old.iter().min_by_key(|c| {
                let outside = c.range.start().0.saturating_sub(middle);
                let outside = outside.max(middle.saturating_sub(c.range.end().0));
                (outside, c.at.0.abs_diff(middle))
            });
            runs = near.map(|c| (0, c.speaker, 0)).into_iter().collect();
        }
        for (i, c) in chars.iter_mut().enumerate() {
            let run = runs.iter().rfind(|(start, ..)| *start <= i);
            c.speaker = run.or(runs.first()).and_then(|(_, speaker, _)| *speaker);
        }
    }
}

/// Final を原本音声の時間軸の Segment にする（セッションの 0 秒 = 入力範囲の先頭）。
/// 本文は、届いた正文化・採用された補正（`texts`）の後の文にする。話者は `speakers`（Final ごと。
/// 無ければ未割り当て）。
pub(crate) fn recognized(
    finals: &[AsrEvent],
    speakers: &[Option<SpeakerId>],
    texts: &[AsrEvent],
    rate: u32,
    input: SampleRange,
) -> Vec<RecognizedSegment> {
    let (offset, length) = (input.start().0, input.len());
    let at = |seconds: f64| offset + to_sample(seconds, rate, length);
    finals
        .iter()
        .enumerate()
        .filter_map(|(index, event)| {
            let body: String = event
                .text
                .chars()
                .filter(|c| !text::is_line_break(*c))
                .collect();
            let body = body.trim();
            if body.is_empty() {
                return None;
            }
            let mut chars = final_chars(
                event,
                body,
                (rate, offset, length),
                speakers.get(index).copied().flatten(),
            );
            for text in texts.iter().filter(|t| key(t) == key(event)) {
                if let Some(text) = settled_text(text) {
                    chars = rewritten(&chars, &text);
                }
            }
            let outer = SampleRange::new(at(event.t0), at(event.t1.max(event.speech_t1)))?;
            let clamp = |s: u64| s.clamp(outer.start().0, outer.end().0);
            let (range, precision) =
                match SampleRange::new(clamp(at(event.speech_t0)), clamp(at(event.speech_t1))) {
                    Some(r) => (r, TimePrecision::Segment),
                    None => (outer, TimePrecision::ChunkFallback),
                };
            Some(RecognizedSegment {
                range,
                chars,
                precision,
                language: event.language.clone(),
            })
        })
        .collect()
}
