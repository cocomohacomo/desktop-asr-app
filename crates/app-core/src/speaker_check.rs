//! 改段落で分かれた発話の話者を、声から判定する（ADR-0002 I-25）。
//!
//! ライブラリには 2 つの声を比べる操作が無いので、文書の各話者の見本の音と、分かれた両側の音を、
//! 無音を挟んでつないで 1 回のセッションで聞かせる。同じセッションの中では話者 ID が比べられるので、
//! 両側の話者 ID と同じ ID の付いた見本の話者にする。文字は使わない。
//!
//! - 操作を妨げない裏の仕事として、文字の再認識の後に行う（順番の譲り方も同じ）。
//! - 利用者が決めた話者・確認済みの発話・Web会議のマイクの話者は変えない。話者識別を切った文書では行わない。
//! - 短い・ラベルが割れる・見本と比べられないときは、元の話者のまま。
//! - 変えた話者は、発話を分けた操作と一緒に元に戻る。

use messages::tr;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use asr_adapter::AsrEvent;
use contract::{CoreEvent, NoticeLevel};
use domain::{SampleRange, Segment, SegmentId, SpeakerId, TranscriptDocument};
use editing::DocumentChange;

use crate::core::{Core, SpeakerEntry};
use crate::recognition::{ActiveJob, RecognitionInput};
use crate::speaker_fix::SpokenFinals;
use crate::speakers::{SpeakerOp, number_taken};

/// 判定に要る、話者 ID の付いた声の長さ（秒）。
const MIN_SECONDS: f64 = 1.0;
/// 文書にいない人とするのに要る長さ（秒）。短い声は別の人に聞こえやすい。
const MIN_NEW_SECONDS: f64 = 1.5;
/// 発話の話者とみなす、いちばん長い話者 ID の割合。
const MAJORITY: f64 = 0.6;
/// 見本に使う発話の、いちばん短い長さ（ミリ秒）。
const MIN_SAMPLE_MS: u64 = 1500;
/// 1 人の見本の長さ・両側それぞれの長さの上限（ミリ秒）。
const SAMPLE_MS: u64 = 6000;
const SIDE_MS: u64 = 10_000;
/// 見本に使う、1 人の発話の数と、人数。
const SAMPLES_PER_SPEAKER: usize = 2;
const MAX_SPEAKERS: usize = 4;
/// つなぐ音の間に入れる無音（秒）。
pub(crate) const GAP_SECONDS: usize = 1;

/// 話者の判定の状態。
#[derive(Debug, Default)]
pub(crate) struct SpeakerChecks {
    waiting: VecDeque<Check>,
    running: Option<Running>,
    /// 利用者が話者を決めた発話。保存しないので、開き直した文書では分からない。
    chosen: HashSet<SegmentId>,
}

/// 分かれた 2 つの発話（前、後ろ）と、分ける前の話者。新しく作った発話は 1 つだけで、元の話者は無い。
#[derive(Debug, Clone)]
struct Check {
    sides: Vec<Side>,
    origin: Option<SpeakerId>,
}

#[derive(Debug, Clone, Copy)]
struct Side {
    id: SegmentId,
    range: SampleRange,
    /// 待ち始めたときの話者（待つ間に変わったら、利用者が決めたもの）。
    speaker: Uniform,
}

/// 発話の話者（割り当てが無ければ中が `None`、混ざっていれば外が `None`）。
type Uniform = Option<Option<SpeakerId>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Voice {
    Sample(SpeakerId),
    Side(usize),
}

/// つないだ音の 1 つ（セッション軸の秒）。
type Part = (Voice, f64, f64);

#[derive(Debug)]
struct Running {
    check: Check,
    parts: Vec<Part>,
    spoken: SpokenFinals,
    /// 声紋で識別した話者 ID と、その名前。
    names: HashMap<String, String>,
}

/// 聞き取った話者 ID と長さ（秒）。
type Heard = Option<(String, f64)>;

#[derive(Debug, Clone, PartialEq, Eq)]
enum Verdict {
    Keep,
    Same(SpeakerId),
    /// 見本のどれとも違う声。
    Other(String),
}

impl SpeakerChecks {
    pub(crate) fn is_running(&self) -> bool {
        self.running.is_some()
    }

    pub(crate) fn has_next(&self) -> bool {
        !self.waiting.is_empty()
    }

    pub(crate) fn clear(&mut self) {
        self.waiting.clear();
        self.chosen.clear();
    }

    /// `segments` の判定をやめる（待っているものは外し、動いているものの結果は使わない）。
    pub(crate) fn forget(&mut self, segments: &[SegmentId]) {
        let ours = |side: &Side| segments.contains(&side.id);
        self.waiting.retain(|check| !check.sides.iter().any(ours));
        if let Some(running) = &mut self.running
            && running.check.sides.iter().any(ours)
        {
            for side in &mut running.check.sides {
                side.speaker = None;
            }
        }
    }

    /// 利用者が話者を決めた。
    pub(crate) fn choose(&mut self, segments: impl IntoIterator<Item = SegmentId>) {
        self.chosen.extend(segments);
    }

    /// 話者を決めた発話を分けた・つなげたら、できた発話も利用者が決めたものとする。
    pub(crate) fn carry_chosen(&mut self, change: &DocumentChange) {
        for block in &change.segment_blocks {
            for new in &block.after {
                let from_chosen = |old: &Arc<Segment>| {
                    self.chosen.contains(&old.id()) && old.range().intersects(&new.range())
                };
                if block.before.iter().any(from_chosen) {
                    self.chosen.insert(new.id());
                }
            }
        }
    }

    /// 実行中なら Final を預かる。
    pub(crate) fn keep_final(&mut self, event: &AsrEvent, label: Option<&str>) -> bool {
        let Some(running) = &mut self.running else {
            return false;
        };
        // 発話の ID は使わない。
        let segment = running.check.sides[0].id;
        running.spoken.record(event, segment, label);
        running.remember_name(event);
        true
    }

    /// 実行中なら話者の付け直しを当てる。
    pub(crate) fn keep_relabel(&mut self, event: &AsrEvent) -> bool {
        let Some(running) = &mut self.running else {
            return false;
        };
        running.spoken.replay(event);
        running.remember_name(event);
        true
    }
}

impl Running {
    fn remember_name(&mut self, event: &AsrEvent) {
        if let (Some(label), Some(name)) = (&event.speaker, &event.speaker_name) {
            self.names.insert(label.clone(), name.clone());
        }
    }

    /// `parts` のそれぞれで聞こえた話者 ID。
    fn heard(&self) -> Vec<(Voice, Heard)> {
        self.parts
            .iter()
            .map(|&(voice, start, end)| {
                let mut seconds: Vec<(&str, f64)> = Vec::new();
                for (label, (from, to)) in self.spoken.voices() {
                    let covered = to.min(end) - from.max(start);
                    if covered <= 0.0 {
                        continue;
                    }
                    match seconds.iter_mut().find(|(l, _)| *l == label) {
                        Some((_, sum)) => *sum += covered,
                        None => seconds.push((label, covered)),
                    }
                }
                let total: f64 = seconds.iter().map(|(_, s)| s).sum();
                let longest = seconds.into_iter().max_by(|a, b| a.1.total_cmp(&b.1));
                let heard = longest
                    .filter(|&(_, s)| s >= MIN_SECONDS && s >= total * MAJORITY)
                    .map(|(label, s)| (label.to_owned(), s));
                (voice, heard)
            })
            .collect()
    }
}

/// `count` 個の側の話者。
fn decide(origin: Option<SpeakerId>, count: usize, heard: &[(Voice, Heard)]) -> Vec<Verdict> {
    let samples: Vec<(SpeakerId, &str)> = heard
        .iter()
        .filter_map(|(voice, heard)| match voice {
            Voice::Sample(speaker) => Some((*speaker, heard.as_ref()?.0.as_str())),
            Voice::Side(_) => None,
        })
        .collect();
    let has_sample = heard
        .iter()
        .any(|(v, _)| matches!(v, Voice::Sample(s) if Some(*s) == origin));
    // 元の話者が無い: どの見本の声も分かれば、どれとも違う声を別の人とみなせる。
    let all_known = !samples.is_empty()
        && heard
            .iter()
            .all(|(v, h)| matches!(v, Voice::Side(_)) || h.is_some());
    // 元の話者の声の ID。見本が無ければ、前から見て、どの見本とも違う最初の側の声とする。
    let mut own: Option<&str> = samples
        .iter()
        .find(|(speaker, _)| Some(*speaker) == origin)
        .map(|(_, label)| *label);
    let mut verdicts = vec![Verdict::Keep; count];
    for (index, verdict) in verdicts.iter_mut().enumerate() {
        let side = heard.iter().find(|(v, _)| *v == Voice::Side(index));
        let Some((label, seconds)) = side.and_then(|(_, h)| h.as_ref()) else {
            continue;
        };
        let mut owners: Vec<SpeakerId> = samples
            .iter()
            .filter(|(_, l)| l == label)
            .map(|(speaker, _)| *speaker)
            .collect();
        owners.dedup();
        *verdict = match (owners.as_slice(), own) {
            ([one], _) if Some(*one) != origin => Verdict::Same(*one),
            ([], Some(own)) if own != label && *seconds >= MIN_NEW_SECONDS => {
                Verdict::Other(label.clone())
            }
            ([], None) if origin.is_none() => {
                if all_known && *seconds >= MIN_NEW_SECONDS {
                    Verdict::Other(label.clone())
                } else {
                    Verdict::Keep
                }
            }
            ([], None) if !has_sample && *seconds >= MIN_NEW_SECONDS => {
                own = Some(label);
                Verdict::Keep
            }
            _ => Verdict::Keep,
        };
    }
    verdicts
}

fn uniform_speaker(segment: &Segment) -> Uniform {
    let mut chars = segment.chars().iter();
    let first = chars.next()?.speaker;
    chars.all(|c| c.speaker == first).then_some(first)
}

/// `range` の先頭から `limit` ミリ秒まで。
fn head(range: SampleRange, rate: u64, limit: u64) -> SampleRange {
    let start = range.start().0;
    SampleRange::new(start, range.end().0.min(start + rate * limit / 1000)).unwrap_or(range)
}

impl Core {
    /// 発話が分かれたら、両側の話者の判定を順番に並べる。`left`・`right` は分かれた後の発話。
    pub(crate) fn queue_speaker_check(
        &mut self,
        before: &TranscriptDocument,
        left: &Segment,
        right: &Segment,
    ) {
        if !self.recognizes_speakers()
            || [left, right]
                .iter()
                .any(|s| before.index_of(s.id()).is_some())
        {
            return;
        }
        let at = right.range().start();
        let Some(source) = before
            .segments()
            .iter()
            .filter(|s| self.document().index_of(s.id()).is_none())
            .find(|s| s.range().contains(at))
        else {
            return;
        };
        let Some(origin) = uniform_speaker(source).flatten() else {
            return;
        };
        let checks = &self.recognition.text.speaker;
        if source.marks().reviewed
            || checks.chosen.contains(&source.id())
            || Some(origin) == self.microphone_speaker()
        {
            return;
        }
        let side = |s: &Segment| Side {
            id: s.id(),
            range: s.range(),
            speaker: uniform_speaker(s),
        };
        let sides = vec![side(left), side(right)];
        let checks = &mut self.recognition.text.speaker;
        checks.waiting.push_back(Check {
            sides,
            origin: Some(origin),
        });
    }

    /// 新しく作った発話のうち、話者がまだ無い（`origin` を引き継いだだけの）ものの判定を順番に並べる
    /// （ADR-0002 I-26・I-28）。
    pub(crate) fn queue_new_speaker_checks(
        &mut self,
        segments: &[SegmentId],
        origin: Option<SpeakerId>,
    ) {
        if !self.recognizes_speakers() {
            return;
        }
        let document = self.document();
        let checks: Vec<Check> = segments
            .iter()
            .filter_map(|id| document.segment(*id))
            .filter(|s| uniform_speaker(s) == Some(origin))
            .map(|s| Check {
                sides: vec![Side {
                    id: s.id(),
                    range: s.range(),
                    speaker: Some(origin),
                }],
                origin,
            })
            .collect();
        self.recognition.text.speaker.waiting.extend(checks);
    }

    /// 判定した話者を付けてよい、今の文書の発話。
    fn checkable(&self, side: &Side) -> Option<Arc<Segment>> {
        let document = self.document();
        let segment = &document.segments()[document.index_of(side.id)?];
        (segment.range() == side.range
            && side.speaker.is_some()
            && uniform_speaker(segment) == side.speaker
            && !segment.marks().reviewed
            && !self.recognition.text.speaker.chosen.contains(&side.id))
        .then(|| Arc::clone(segment))
    }

    /// 次の判定を始める。
    pub(crate) fn start_speaker_check(&mut self) -> Option<(ActiveJob, RecognitionInput)> {
        while let Some(check) = self.recognition.text.speaker.waiting.pop_front() {
            if !self.recognizes_speakers() {
                continue;
            }
            let Some((ranges, input)) = self.voices_to_hear(&check) else {
                continue;
            };
            let rate = f64::from(self.document().sample_rate().hertz());
            let mut at = 0.0;
            let mut parts = Vec::new();
            for (voice, range) in ranges {
                #[allow(clippy::cast_precision_loss)] // 数秒分
                let end = at + range.len() as f64 / rate;
                parts.push((voice, at, end));
                #[allow(clippy::cast_precision_loss)]
                let gap = GAP_SECONDS as f64;
                at = end + gap;
            }
            let job = self.new_job();
            self.recognition.text.speaker.running = Some(Running {
                check,
                parts,
                spoken: SpokenFinals::default(),
                names: HashMap::new(),
            });
            return Some((job, input));
        }
        None
    }

    /// 聞かせる音。比べるものが無ければ `None`。
    fn voices_to_hear(
        &self,
        check: &Check,
    ) -> Option<(Vec<(Voice, SampleRange)>, RecognitionInput)> {
        let audio = self.recognition.audio.as_ref()?;
        let rate = u64::from(self.document().sample_rate().hertz());
        let sides: Vec<(Voice, SampleRange)> = check
            .sides
            .iter()
            .enumerate()
            .filter(|(_, side)| self.checkable(side).is_some())
            .filter(|(_, side)| side.range.len() >= rate)
            .map(|(i, side)| (Voice::Side(i), head(side.range, rate, SIDE_MS)))
            .collect();
        let mut ranges = self.samples_of(check, rate);
        if sides.is_empty() || (ranges.is_empty() && sides.len() < 2) {
            return None;
        }
        ranges.extend(sides);
        let inputs = ranges
            .iter()
            .map(|(_, r)| audio.input_range(r.start().0, r.end().0))
            .collect();
        Some((ranges, RecognitionInput::Joined(inputs)))
    }

    /// 各話者の見本の音（長い発話から）。分ける前の話者、声の長い話者の順。
    fn samples_of(&self, check: &Check, rate: u64) -> Vec<(Voice, SampleRange)> {
        let microphone = self.microphone_speaker();
        let pending = |id: SegmentId| {
            let checks = self.recognition.text.speaker.waiting.iter();
            checks
                .chain([check])
                .any(|c| c.sides.iter().any(|s| s.id == id))
        };
        let mut found: Vec<(SpeakerId, Vec<SampleRange>)> = Vec::new();
        for segment in self.document().segments() {
            let range = segment.range();
            let Some(speaker) = uniform_speaker(segment)
                .flatten()
                .filter(|s| Some(*s) != microphone)
            else {
                continue;
            };
            if range.len() * 1000 < rate * MIN_SAMPLE_MS || pending(segment.id()) {
                continue;
            }
            match found.iter_mut().find(|(s, _)| *s == speaker) {
                Some((_, ranges)) => ranges.push(range),
                None => found.push((speaker, vec![range])),
            }
        }
        for (_, ranges) in &mut found {
            ranges.sort_by_key(|r| std::cmp::Reverse(r.len()));
            ranges.truncate(SAMPLES_PER_SPEAKER);
        }
        found.sort_by_key(|(speaker, ranges)| {
            (
                Some(*speaker) != check.origin,
                std::cmp::Reverse(ranges.iter().map(SampleRange::len).sum::<u64>()),
            )
        });
        found.truncate(MAX_SPEAKERS);
        let mut parts = Vec::new();
        for (speaker, ranges) in found {
            let mut left = SAMPLE_MS;
            for range in ranges {
                // 短い切れ端は足さない。
                if left < MIN_SAMPLE_MS {
                    break;
                }
                let range = head(range, rate, left);
                left = left.saturating_sub(range.len() * 1000 / rate);
                parts.push((Voice::Sample(speaker), range));
            }
        }
        parts
    }

    /// 判定の終わり。
    pub(crate) fn finish_speaker_check(&mut self, error: Option<String>) -> Vec<CoreEvent> {
        let Some(running) = self.recognition.text.speaker.running.take() else {
            return Vec::new();
        };
        let cancelled = self.recognition.job.take().is_some_and(|j| j.cancelling);
        if cancelled {
            let waiting = &mut self.recognition.text.speaker.waiting;
            waiting.push_front(running.check);
            return Vec::new();
        }
        if let Some(message) = error {
            return vec![CoreEvent::Notice {
                level: NoticeLevel::Warning,
                code: "splitRecognitionFailed".into(),
                message: tr!("appSpeakerCheck.finishSpeakerCheck", message = message),
            }];
        }
        let (origin, count) = (running.check.origin, running.check.sides.len());
        let verdicts = decide(origin, count, &running.heard());
        let mut created: Vec<(String, SpeakerId)> = Vec::new();
        let mut events = Vec::new();
        for (side, verdict) in running.check.sides.iter().zip(verdicts) {
            let (speaker, new) = match verdict {
                Verdict::Keep => continue,
                Verdict::Same(speaker) => (speaker, None),
                Verdict::Other(label) => {
                    let name = running.names.get(&label).map(String::as_str);
                    let known = created
                        .iter()
                        .find(|(l, _)| *l == label)
                        .map(|(_, id)| *id)
                        .or_else(|| self.identified_speaker(&label, name));
                    if let Some(speaker) = known {
                        (speaker, None)
                    } else {
                        let entry = self.unknown_speaker(name);
                        created.push((label, entry.id));
                        (entry.id, Some(entry))
                    }
                }
            };
            // 声紋で、分ける前の話者だと分かった。
            if Some(speaker) != origin {
                events.extend(self.set_checked_speaker(side, speaker, new));
            }
        }
        events
    }

    /// 声紋で識別した話者のうち、文書にいる人。
    fn identified_speaker(&self, label: &str, name: Option<&str>) -> Option<SpeakerId> {
        let name = name?;
        self.recognition.speaker_of(label).or_else(|| {
            let mut speakers = self.speakers().iter();
            speakers.find(|s| s.name == name).map(|s| s.id)
        })
    }

    fn unknown_speaker(&mut self, name: Option<&str>) -> SpeakerEntry {
        let taken: Vec<SpeakerId> = self.speakers().iter().map(|s| s.id).collect();
        let id = SpeakerId(self.ids.new_id(&|id| taken.iter().any(|t| t.0 == id)));
        let microphone = self.microphone_speaker();
        let mut number = taken.iter().filter(|id| Some(**id) != microphone).count() + 1;
        while number_taken(self.speakers(), number) {
            number += 1;
        }
        SpeakerEntry {
            id,
            name: name.map_or_else(
                || tr!("appSpeakerCheck.unknownSpeaker", number = number),
                str::to_owned,
            ),
            role: None,
        }
    }

    /// 発話の話者を変える。発話を分けた操作の Undo に含める。
    fn set_checked_speaker(
        &mut self,
        side: &Side,
        speaker: SpeakerId,
        new: Option<SpeakerEntry>,
    ) -> Vec<CoreEvent> {
        // 待つ間に消した話者には付けない。
        if new.is_none() && !self.speakers().iter().any(|s| s.id == speaker) {
            return Vec::new();
        }
        let Some(old) = self
            .checkable(side)
            .filter(|s| uniform_speaker(s) != Some(Some(speaker)))
        else {
            return Vec::new();
        };
        let chars = old.chars().iter().cloned();
        let chars = chars.map(|c| c.with_speaker(Some(speaker))).collect();
        let Ok(fixed) = old.with_chars(chars) else {
            return Vec::new();
        };
        let replaced = [(Arc::clone(&old), Arc::new(fixed))];
        let Some(document) = self.with_replaced(&replaced) else {
            return Vec::new();
        };
        let ops: Vec<SpeakerOp> = new.map(SpeakerOp::Created).into_iter().collect();
        let change = DocumentChange::compute(self.document(), &document);
        let events = self.with_history_op(|core| {
            core.apply_speaker_ops(&ops);
            let [(old, new)] = &replaced;
            if core.history.amend_segment(old, new) {
                if let Some(extra) = core.history.extra_of_mut(new.id()) {
                    extra.extend(ops);
                }
            } else {
                let label = tr!("appSpeakerCheck.setCheckedSpeaker");
                core.history.record_result(label, change, ops, &replaced);
            }
            core.commit(document)
        });
        self.remember_replaced(replaced);
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domain::IdSource;
    use domain::testing::SequentialIdSource;

    fn heard(voice: Voice, label: &str, seconds: f64) -> (Voice, Heard) {
        (voice, Some((label.into(), seconds)))
    }

    #[test]
    fn 見本と同じ声ならその話者にし_比べられなければ元のまま() {
        let mut ids = SequentialIdSource::default();
        let [a, b] = [(); 2].map(|()| SpeakerId(ids.new_id(&|_| false)));
        let sample = |s, label| heard(Voice::Sample(s), label, 5.0);
        let side = |i, label, seconds| heard(Voice::Side(i), label, seconds);
        let keep = Verdict::Keep;
        let other = |label: &str| Verdict::Other(label.into());
        let cases = [
            // 後ろだけ別の話者の声。
            (
                vec![
                    sample(a, "0"),
                    sample(b, "1"),
                    side(0, "0", 2.0),
                    side(1, "1", 1.0),
                ],
                [keep.clone(), Verdict::Same(b)],
            ),
            // 2 人の見本が同じ声に聞こえたら、決めない。
            (
                vec![
                    sample(a, "0"),
                    sample(b, "0"),
                    side(0, "0", 2.0),
                    side(1, "0", 2.0),
                ],
                [keep.clone(), keep.clone()],
            ),
            // 知らない声は新しい話者。短ければ元のまま。
            (
                vec![sample(a, "0"), side(0, "2", 1.2), side(1, "3", 2.0)],
                [keep.clone(), other("3")],
            ),
            // 元の話者の見本が無ければ、前を元の話者とする。
            (
                vec![side(0, "0", 2.0), side(1, "1", 2.0)],
                [keep.clone(), other("1")],
            ),
            (
                vec![side(0, "0", 2.0), side(1, "0", 2.0)],
                [keep.clone(), keep.clone()],
            ),
            // 前が別の話者なら、後ろが元の話者。
            (
                vec![sample(b, "1"), side(0, "1", 2.0), side(1, "0", 2.0)],
                [Verdict::Same(b), keep.clone()],
            ),
            // 前が分からなければ、違うとも言えない。見本の声が分からないときも同じ。
            (
                vec![(Voice::Side(0), None), side(1, "1", 2.0)],
                [keep.clone(), keep.clone()],
            ),
            (
                vec![
                    (Voice::Sample(a), None),
                    side(0, "0", 2.0),
                    side(1, "1", 2.0),
                ],
                [keep.clone(), keep],
            ),
        ];
        for (heard, expected) in cases {
            assert_eq!(decide(Some(a), 2, &heard), expected, "{heard:?}");
        }
        // 新しく作った発話（元の話者が無い）。
        let lone = |heard: &[(Voice, Heard)]| decide(None, 1, heard).remove(0);
        let samples = [sample(a, "0"), sample(b, "1")];
        let with = |last| [&samples[..], &[last]].concat();
        assert_eq!(lone(&with(side(0, "1", 1.0))), Verdict::Same(b));
        assert_eq!(lone(&with(side(0, "5", 2.0))), other("5"));
        assert_eq!(lone(&with(side(0, "5", 1.2))), Verdict::Keep);
        let unclear = [(Voice::Sample(a), None), side(0, "5", 2.0)];
        assert_eq!(lone(&unclear), Verdict::Keep);
    }
}
