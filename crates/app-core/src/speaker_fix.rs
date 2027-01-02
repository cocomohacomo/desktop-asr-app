//! 話者の付け直し（ライブラリの `RELABEL`）を本文へ反映する。
//!
//! ライブラリは約 30 秒ごとと認識の最後に、それまでの声をまとめて見直し、確定のときに付けた話者を
//! 直して送る（確定のときは、その先の声をまだ聞いていない）。
//!
//! - まとまり（`turn_index` が最後まで届くまで）ごとに 1 つの Undo 単位で反映する。
//! - 直すのは、機械が付けた話者のままの文字だけ。利用者が話者を変えた文字と、確認済みの発話は変えない。
//! - 機械が作った話者のうち、付け直しで発話が無くなったものは、名前を付けていなければ一覧から外す。
//! - 再認識の結果には使わない（話者を付けない, ADR-0002 I-13）。

use messages::tr;
use std::collections::HashSet;
use std::sync::Arc;

use asr_adapter::{AsrEvent, MICROPHONE_SPEAKER};
use contract::CoreEvent;
use domain::{SegmentId, SpeakerId};
use editing::DocumentChange;

use crate::core::{Core, SpeakerEntry};
use crate::speakers::SpeakerOp;

/// 反映した Final。
#[derive(Debug, Clone)]
pub(crate) struct SpokenFinal {
    stream: u64,
    /// 発話の区間（セッション軸の秒）。
    span: (f64, f64),
    pub(crate) channel: i32,
    pub(crate) segment: SegmentId,
    /// 機械が最後に付けた話者 ID（ライブラリの `spk_0` など）。
    pub(crate) label: Option<String>,
    pub(crate) named: bool,
}

/// 今の認識で反映した Final と、届いている途中の付け直し。
#[derive(Debug, Default)]
pub(crate) struct SpokenFinals {
    pub(crate) finals: Vec<SpokenFinal>,
    pending: Vec<AsrEvent>,
}

/// 話者の変わる Final（`finals` の位置と新しい話者）。
struct Relabeled {
    index: usize,
    label: String,
    name: Option<String>,
}

impl SpokenFinals {
    pub(crate) fn record(&mut self, event: &AsrEvent, segment: SegmentId, label: Option<&str>) {
        self.finals.push(SpokenFinal {
            stream: event.stream,
            span: (event.speech_t0, event.speech_t1),
            channel: event.channel,
            segment,
            label: label.map(str::to_owned),
            named: event.speaker_name.is_some(),
        });
    }

    /// 話者 ID の付いた声と、その区間（秒）。Web会議のマイクの声は含めない。
    pub(crate) fn voices(&self) -> impl Iterator<Item = (&str, (f64, f64))> {
        self.finals.iter().filter_map(|f| {
            let label = f.label.as_deref().filter(|l| *l != MICROPHONE_SPEAKER)?;
            Some((label, f.span))
        })
    }

    pub(crate) fn channel_of(&self, segment: SegmentId) -> Option<i32> {
        self.finals
            .iter()
            .rev()
            .find(|f| f.segment == segment)
            .map(|f| f.channel)
    }

    /// 付け直しの 1 件を受け取り、まとまりの最後なら話者の変わる Final を返す。
    /// ライブラリの書き出しと同じく、発話の半分以上を覆う区間の話者にする。
    fn accept(&mut self, event: &AsrEvent) -> Vec<Relabeled> {
        if event.turn_index <= 0
            || self
                .pending
                .last()
                .is_some_and(|last| last.stream != event.stream)
        {
            self.pending.clear();
        }
        self.pending.push(event.clone());
        if event.turn_index.saturating_add(1) < event.speaker_count {
            return Vec::new();
        }
        let pieces = std::mem::take(&mut self.pending);
        self.finals
            .iter()
            .enumerate()
            .filter_map(|(index, spoken)| {
                // Web会議のマイクの話者は、声によらず決まっている。
                let current = spoken
                    .label
                    .as_ref()
                    .filter(|label| *label != MICROPHONE_SPEAKER)?;
                let (start, end) = spoken.span;
                let piece = pieces.iter().find(|piece| {
                    let covered = piece.t1.min(end) - piece.t0.max(start);
                    piece.stream == spoken.stream
                        && covered > 0.0
                        && covered * 2.0 >= end - start
                        && !self.is_microphone_piece(piece, spoken.span)
                })?;
                let label = piece.speaker.as_ref().filter(|label| *label != current)?;
                Some(Relabeled {
                    index,
                    label: label.clone(),
                    name: piece.speaker_name.clone(),
                })
            })
            .collect()
    }

    /// `piece` が、`span` の発話と同時に話していたマイクの話者のものか（付け直しはチャンネルを持たない）。
    fn is_microphone_piece(&self, piece: &AsrEvent, span: (f64, f64)) -> bool {
        let apart = |(start, end): (f64, f64)| (piece.t0 - start).abs() + (piece.t1 - end).abs();
        self.finals.iter().any(|f| {
            f.stream == piece.stream
                && f.label.as_deref() == Some(MICROPHONE_SPEAKER)
                && apart(f.span) < apart(span)
        })
    }

    /// 付け直しを話者 ID にだけ当てる（本文へは反映済み。復旧で対応を戻すとき）。
    pub(crate) fn replay(&mut self, event: &AsrEvent) {
        for change in self.accept(event) {
            let spoken = &mut self.finals[change.index];
            spoken.label = Some(change.label);
            spoken.named = change.name.is_some();
        }
    }
}

impl Core {
    /// 付け直しの 1 件。まとまりの最後が届いたら、変わった分をまとめて反映する。
    pub(crate) fn apply_relabel(&mut self, event: &AsrEvent) -> Vec<CoreEvent> {
        if self.current_job().is_some() && self.recognition.text.speaker.keep_relabel(event) {
            return Vec::new();
        }
        if self.current_job().is_none()
            || self.recognition.rerecognition.is_some()
            || self.recognition.text.is_running()
        {
            return Vec::new();
        }
        let changes = self.recognition.spoken.accept(event);
        let before = self.document().clone();
        let mut segments = before.segments().to_vec();
        for Relabeled { index, label, name } in changes {
            // 名前は声紋で識別した話者にだけ付く。この文書で使わない話者には付け直さない。
            let status = name.as_ref().map(|_| "identified");
            if self.allowed_speaker(Some(&label), status).is_none() {
                continue;
            }
            let spoken = &mut self.recognition.spoken.finals[index];
            let previous = spoken.label.replace(label.clone());
            spoken.named = name.is_some();
            let id = spoken.segment;
            let Some(from) = previous.and_then(|p| self.recognition.speaker_of(&p)) else {
                // 利用者がその話者を消した。
                continue;
            };
            let Some(at) = before.index_of(id) else {
                continue;
            };
            let segment = Arc::clone(&segments[at]);
            if segment.marks().reviewed || !segment.chars().iter().any(|c| c.speaker == Some(from))
            {
                continue;
            }
            let Some(to) = self.speaker_for(Some(&label), name.as_deref()) else {
                continue;
            };
            if to == from {
                continue;
            }
            let chars = segment
                .chars()
                .iter()
                .cloned()
                .map(|c| {
                    if c.speaker == Some(from) {
                        c.with_speaker(Some(to))
                    } else {
                        c
                    }
                })
                .collect();
            if let Ok(fixed) = segment.with_chars(chars) {
                segments[at] = Arc::new(fixed);
            }
        }
        let Ok(after) = before.with_segments(segments) else {
            return Vec::new();
        };
        let change = DocumentChange::compute(&before, &after);
        if change.is_empty() {
            return Vec::new();
        }
        let used: HashSet<SpeakerId> = after
            .segments()
            .iter()
            .flat_map(|s| s.chars().iter().filter_map(|c| c.speaker))
            .collect();
        let vacated: HashSet<SpeakerId> = change
            .segment_blocks
            .iter()
            .flat_map(|block| &block.before)
            .flat_map(|s| s.chars().iter().filter_map(|c| c.speaker))
            .filter(|id| !used.contains(id))
            .collect();
        let ops = self.remove_unused_speakers(&vacated);
        self.commit_with_speakers(tr!("appSpeakerFix.applyRelabel"), change, ops, after)
    }

    /// `vacated` のうち、機械が作って利用者が手を付けていない話者を外す操作。
    fn remove_unused_speakers(&self, vacated: &HashSet<SpeakerId>) -> Vec<SpeakerOp> {
        let untouched = |speaker: &SpeakerEntry| {
            speaker.role.is_none()
                && speaker
                    .name
                    .strip_prefix(tr!("appSpeakerFix.removeUnusedSpeakers"))
                    .is_some_and(|n| n.parse::<usize>().is_ok())
        };
        // 後ろから外すので、前の話者の位置は変わらない。
        self.speakers()
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, speaker)| vacated.contains(&speaker.id) && untouched(speaker))
            .map(|(index, speaker)| SpeakerOp::Deleted {
                removed: speaker.clone(),
                index,
                labels: self.labels_of(speaker.id),
            })
            .collect()
    }
}
