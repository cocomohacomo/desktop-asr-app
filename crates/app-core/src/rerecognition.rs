//! 再認識（ロードマップ P3-02, 基本仕様 7章・16.2・16.8・16.18.3）。
//!
//! - 対象（隣接する Chunk、または波形で指定した範囲）から前・対象・後の認識コンテキストを決め
//!   （`domain::recognition::plan_recognition`）、その範囲の音声だけを認識器へ渡す。
//! - 実行中は範囲の Segment・Chunk をロックし、編集・Undo・再生を拒否する。範囲外は使える。
//! - 途中の Partial・Final は文書へ反映しない。正常に終わったときだけ一括で置き換え、
//!   1 つの Undo 単位にする。本文は、全体の文字起こしと同じく正文化・採用された補正の後の文にする。失敗・取り消しでは開始前の本文・Chunk・話者・時刻をそのまま残す。
//! - 認識器は 1 つ（ライブ用）を共有するので、録音中・ほかの認識中は始めない。
//!   新しいセッションで認識するため、話者は既存の話者へ対応づけず未割り当てにする（ADR-0002 I-13）。

use std::sync::Arc;

use contract::{
    CommandResult, ContextSlotView, CoreEvent, Id16, NoticeLevel, Progress, RecognitionLock,
    RecognitionLockState, RecognitionWindowView, RejectCode, SamplePos, SampleSpan,
};
use domain::recognition::{
    ContextSlot, RecognitionPlan, RecognizedSegment, apply_recognition, plan_recognition_moving,
};
use domain::{ChunkId, ErrorKind, SampleRange, SegmentId, TimePrecision, TranscriptDocument, text};
use editing::DocumentChange;

use asr_adapter::{AsrEvent, EventKind};

use crate::core::{Core, reject_code};
use crate::recognition::{EngineAvailability, StartedJob, final_chars, to_sample};
use crate::text_match::unchanged;
use crate::text_stage::{clean, key, moved_starts, rewritten};

/// 前・対象・後の各区間の最短の長さ（秒）。短ければ隣の音声区間へ広げる（16.2, ADR-0002 I-11）。
pub const MIN_CONTEXT_SECONDS: u32 = 1;

/// 実行中の再認識。
#[derive(Debug, Clone)]
pub struct ReRecognition {
    pub plan: RecognitionPlan,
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
        self.rerecognize_chunks(chunk_ids, "再認識")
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
        self.rerecognize_chunks(chunk_ids, "チャンク結合・再認識")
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
                        format!("チャンクがありません: {}", value.0),
                    ));
                }
            }
        }
        chunks.sort_by_key(|c| c.range.start());
        let (Some(first), Some(last)) = (chunks.first(), chunks.last()) else {
            return Err(rejected(
                RejectCode::InvariantViolation,
                "再認識するチャンクを選んでください。",
            ));
        };
        if chunks
            .windows(2)
            .any(|w| w[0].range.end() != w[1].range.start())
        {
            return Err(rejected(
                RejectCode::ChunksNotAdjacent,
                "隣接していないチャンクはまとめて再認識できません。",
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
                "再認識する範囲がありません。",
            ));
        };
        self.start_rerecognition(target, "チャンク分割・再認識")
    }

    /// 既存の Chunk 境界（`chunk_id` の終わり＝隣の Chunk の始まり）を `to` へ動かして再認識する。
    pub fn move_chunk_boundary(
        &mut self,
        chunk_id: &Id16,
        to: SamplePos,
    ) -> Result<StartedJob, CommandResult> {
        let document = self.document();
        let Some(chunk) = ChunkId::parse(&chunk_id.0).and_then(|id| document.chunk(id).copied())
        else {
            return Err(rejected(
                RejectCode::InvariantViolation,
                format!("チャンクがありません: {}", chunk_id.0),
            ));
        };
        let boundary = chunk.range.end();
        let Some(next) = document
            .chunks()
            .iter()
            .find(|c| c.range.start() == boundary)
            .copied()
        else {
            return Err(rejected(
                RejectCode::ChunksNotAdjacent,
                "隣に接したチャンクが無いため、境界を動かせません。",
            ));
        };
        let rate = self.recognition.audio.as_ref().map_or(0, |a| a.sample_rate);
        let min_len = u64::from(rate) * u64::from(MIN_CONTEXT_SECONDS);
        let (start, end) = (chunk.range.start().0, next.range.end().0);
        if to.0 == boundary.0 {
            return Err(rejected(RejectCode::NoValidTime, "境界が動いていません。"));
        }
        if to.0 < start + min_len || to.0 + min_len > end {
            return Err(rejected(
                RejectCode::NoValidTime,
                format!(
                    "動かした後のチャンクが短すぎます（{MIN_CONTEXT_SECONDS} 秒以上にしてください）。"
                ),
            ));
        }
        let Some(target) = SampleRange::new(start, to.0) else {
            return Err(rejected(RejectCode::NoValidTime, "境界の位置が不正です。"));
        };
        self.start_rerecognition_moving(target, "チャンク境界の変更・再認識", Some(boundary.0))
    }

    fn start_rerecognition(
        &mut self,
        target: SampleRange,
        label: &'static str,
    ) -> Result<StartedJob, CommandResult> {
        self.start_rerecognition_moving(target, label, None)
    }

    fn start_rerecognition_moving(
        &mut self,
        target: SampleRange,
        label: &'static str,
        moved: Option<u64>,
    ) -> Result<StartedJob, CommandResult> {
        match &self.recognition.engine {
            EngineAvailability::Unavailable(reason) | EngineAvailability::Failed(reason) => {
                return Err(rejected(
                    RejectCode::FeatureUnavailable,
                    format!("音声認識を使えません: {reason}"),
                ));
            }
            EngineAvailability::Preparing | EngineAvailability::Ready => {}
        }
        if self.recognition.job.is_some() || self.recording.is_some() {
            return Err(rejected(
                RejectCode::Locked,
                "録音中・認識中は再認識できません。終わってからやり直してください。",
            ));
        }
        let Some(audio) = &self.recognition.audio else {
            return Err(rejected(
                RejectCode::FeatureUnavailable,
                "再認識する音声がありません。",
            ));
        };
        let min_len = u64::from(audio.sample_rate) * u64::from(MIN_CONTEXT_SECONDS);
        let plan = plan_recognition_moving(self.document(), audio.frames, target, min_len, moved)
            .map_err(|e| {
            let code = if e.kind == ErrorKind::InvalidRange {
                RejectCode::NoValidTime
            } else {
                reject_code(e.kind)
            };
            rejected(code, e.message)
        })?;
        let range = plan.window.input_range();
        let input = audio.input_range(range.start().0, range.end().0);
        let job = self.new_job();
        self.recognition.rerecognition = Some(ReRecognition {
            plan,
            label,
            finals: Vec::new(),
            texts: Vec::new(),
        });
        let events = vec![self.status_event(), self.lock_event(), self.refresh_view()];
        Ok((job, input, events))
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
        let kept = "元の本文・話者・時刻を保持しています。";
        let failure = if cancelled {
            Some((
                NoticeLevel::Info,
                "reRecognitionCancelled",
                format!("再認識を取り消しました。{kept}"),
            ))
        } else {
            error.map(|message| {
                (
                    NoticeLevel::Error,
                    "reRecognitionFailed",
                    format!("再認識が失敗しました: {message}。{kept}"),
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

        let ReRecognition {
            plan,
            label,
            finals,
            texts,
        } = rerecognition;
        let rate = self.document().sample_rate().hertz();
        let mut results = recognized(&finals, &texts, rate, plan.window.input_range());
        let current = self.document().clone();
        carry_paragraphs(&current, &plan, &mut results);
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
                        message: format!(
                            "再認識の結果を反映できませんでした: {}。{kept}",
                            e.message
                        ),
                    },
                ];
            }
        };
        let change = DocumentChange::compute(&current, &next);
        let segment_ids: Vec<Id16> = change
            .segments_after()
            .map(|s| Id16(s.to_string()))
            .collect();
        let count = segment_ids.len();
        let mut events = vec![self.status_event(), self.lock_event()];
        events.extend(self.commit_recorded(label, change, next));
        events.extend(self.suggest_for_rerecognized(&finals, &texts, &segment_ids));
        events.push(CoreEvent::FinalCommitted {
            doc_revision: self.revision(),
            segment_ids,
        });
        events.push(CoreEvent::Notice {
            level: NoticeLevel::Info,
            code: "reRecognitionDone".into(),
            message: format!("再認識しました（{count} 件）。元に戻すと再認識前に戻ります。"),
        });
        events
    }
}

impl Core {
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
    if starts.is_empty() {
        return;
    }
    results.sort_by_key(|r| (r.range.start(), r.range.end()));
    let after: Vec<&str> = results
        .iter()
        .flat_map(|r| r.chars.iter().map(|c| c.text.as_str()))
        .collect();
    let kept = unchanged(&before, &after, |a, b| a == b);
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

/// Final を原本音声の時間軸の Segment にする（セッションの 0 秒 = 入力範囲の先頭）。
/// 本文は、届いた正文化・採用された補正（`texts`）の後の文にする。
pub(crate) fn recognized(
    finals: &[AsrEvent],
    texts: &[AsrEvent],
    rate: u32,
    input: SampleRange,
) -> Vec<RecognizedSegment> {
    let (offset, length) = (input.start().0, input.len());
    let at = |seconds: f64| offset + to_sample(seconds, rate, length);
    finals
        .iter()
        .filter_map(|event| {
            let body: String = event
                .text
                .chars()
                .filter(|c| !text::is_line_break(*c))
                .collect();
            let body = body.trim();
            if body.is_empty() {
                return None;
            }
            let mut chars = final_chars(event, body, (rate, offset, length), None);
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
