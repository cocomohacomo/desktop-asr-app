//! 音声の前後の切り取り（`TrimAudio`, ADR-0003 §7.3）。
//!
//! 切り取りは「残す範囲」として持ち、保存するまで音声・本文・時刻は変えない（元に戻せる）。保存では、
//! 残す範囲だけの音声と文書を書き、書けたら開いている文書も書いたものに替える。切り取る前には戻せない
//! ので、利用者が指示した保存でだけ行う（自動保存・認識の前の保存では行わない）。

use contract::{CommandResult, RejectCode, SamplePos, SampleSpan, TrimView, TrimmedText};
use domain::{SampleRange, trim};
use messages::tr;

use crate::core::{Core, Outcome, reject};
use crate::speakers::SpeakerOp;

/// 切り取った後に残す音声の、いちばん短い長さ（ミリ秒）。
const MIN_KEPT_MS: u64 = 500;

fn trim_pending() -> &'static str {
    tr!("appTrim.trimPending")
}

impl Core {
    /// 保存すると切り取る、残す範囲。
    pub fn trim(&self) -> Option<SampleRange> {
        self.trim
    }

    /// 保存で音声の前と後ろから切り取る長さ（秒。録音の開始・終了時刻をその分だけ動かす）。
    pub(crate) fn trimmed_seconds(&self) -> (u64, u64) {
        let audio = self.recognition.audio.as_ref();
        self.trim.zip(audio).map_or((0, 0), |(keep, audio)| {
            let rate = u64::from(audio.sample_rate).max(1);
            let seconds = |frames: u64| (frames + rate / 2) / rate;
            let tail = audio.frames.saturating_sub(keep.end().0);
            (seconds(keep.start().0), seconds(tail))
        })
    }

    /// 切り取りを保存していないので、今の音声の全体を使う操作は断る。
    pub(crate) fn trim_rejection(&self) -> Option<CommandResult> {
        let pending = self.trim.is_some();
        pending.then(|| CommandResult::rejected(RejectCode::UnsavedChanges, trim_pending()))
    }

    /// 切り取った音声を保存している（時刻が変わるので、認識を始めない）。
    pub(crate) fn saving_trim(&self) -> bool {
        self.trim.is_some() && self.project.is_saving()
    }

    /// 利用者が始めた認識・録音の最中か（裏の再認識は含めない）。
    fn listening(&self) -> bool {
        self.recording.is_some()
            || (self.recognition.job.is_some() && !self.recognition.text.is_background())
    }

    /// `ops` に、今は変えられない切り取りが含まれる（元に戻す・やり直し）。
    pub(crate) fn trim_blocked(&self, ops: &[SpeakerOp]) -> bool {
        let trims = ops.iter().any(|op| matches!(op, SpeakerOp::Trimmed { .. }));
        trims && self.listening()
    }

    pub(crate) fn trim_audio(&mut self, keep: Option<SampleSpan>) -> Outcome {
        if let Some(rejection) = self.saving_rejection() {
            return (rejection, Vec::new());
        }
        if self.listening() {
            return reject(RejectCode::Locked, tr!("appTrim.trimAudio"));
        }
        let Some(audio) = &self.recognition.audio else {
            return reject(RejectCode::FeatureUnavailable, tr!("appTrim.trimAudio2"));
        };
        let after = match keep {
            None => None,
            Some(SampleSpan { start, end }) => {
                let shortest = (u64::from(audio.sample_rate) * MIN_KEPT_MS / 1000).max(1);
                let range = SampleRange::new(start.0, end.0.min(audio.frames));
                let Some(range) = range.filter(|r| r.len() >= shortest) else {
                    return reject(
                        RejectCode::NoValidTime,
                        tr!(
                            "appTrim.trimAudio3",
                            seconds =
                                format_args!("{}.{}", MIN_KEPT_MS / 1000, MIN_KEPT_MS % 1000 / 100)
                        ),
                    );
                };
                (range.len() < audio.frames).then_some(range)
            }
        };
        let before = self.trim;
        if after == before {
            return (CommandResult::Accepted, Vec::new());
        }
        let label = if after.is_some() {
            tr!("appTrim.trimAudio4")
        } else {
            tr!("appTrim.trimAudio5")
        };
        self.record_speaker_ops(label, SpeakerOp::Trimmed { before, after })
    }

    /// 画面に見せる切り取り: 残す範囲と、保存すると消える本文。
    pub(crate) fn trim_view(&self) -> Option<TrimView> {
        let keep = self.trim?;
        let text = |segment_id, start: usize, end: usize| TrimmedText {
            segment_id,
            start: u32::try_from(start).unwrap_or(u32::MAX),
            end: u32::try_from(end).unwrap_or(u32::MAX),
        };
        let mut discarded = Vec::new();
        for segment in self.document().segments() {
            let len = segment.len();
            let kept = trim::kept_text(segment, keep).unwrap_or(len..len);
            for part in [0..kept.start, kept.end..len] {
                if !part.is_empty() {
                    let id = contract::Id16(segment.id().to_string());
                    discarded.push(text(id, part.start, part.end));
                }
            }
        }
        Some(TrimView {
            keep: SampleSpan {
                start: SamplePos(keep.start().0),
                end: SamplePos(keep.end().0),
            },
            discarded,
        })
    }
}
