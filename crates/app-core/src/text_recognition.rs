//! 発話の文字だけを差し替える再認識（ADR-0002 I-17〜I-21）。
//!
//! - 分けた発話: 改段落で発話と一緒に Chunk が分かれたら、両側をそれぞれの範囲の音だけで順に
//!   認識し直す。操作を妨げないので状態には出さず、範囲もロックしない。利用者が手で直した発話・
//!   確認済みの発話は対象にしない。利用者が始めた認識・録音には順番を譲る。
//! - 境界を直した・1 つの Chunk にまとめた発話: 分けた発話と同じく裏で認識し直す。利用者が頼んだ
//!   再認識なので、手で直した発話・確認済みの発話も対象にする。
//! - 1 つの Chunk に切り出した範囲: 同じく裏で認識し直すが、短くても文字が欠けないよう、選んだ範囲と
//!   同じく前後の音も聞かせ、切り出した分だけを使う（ADR-0002 I-21）。
//! - 選んだ範囲: 本文で選んだ文字に当たる音を認識し直し、選んだ文字だけを差し替える。発話をまたげば
//!   発話ごとに認識し、全部そろってから 1 回で反映する。
//! - どちらも発話 ID・時間範囲・話者・印を変えない（キャレットと画面の表示位置が動かない）。
//! - 分けた発話の話者は、文字の再認識がすべて済んでから声で判定する（`speaker_check`）。
//! - 待つ間に利用者が直した・元に戻した発話の結果は捨てる。空の結果・失敗では元の文字を残す。

use messages::tr;
use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::sync::Arc;

use contract::{
    ChunkEdge, CommandResult, CoreEvent, Id16, NoticeLevel, RejectCode, SamplePos, TextPos,
};
use domain::{
    CharAlignment, ChunkId, DomainResult, IdSource, SamplePosition, SampleRange, Segment,
    SegmentId, TimePrecision, TranscriptChar, TranscriptDocument, structure,
};
use editing::DocumentChange;

use asr_adapter::{AsrEvent, MICROPHONE_SPEAKER};

use crate::core::{Core, Outcome, chunk_id, position, reject_code, segment_id, speaker_id};
use crate::recognition::{EngineAvailability, StartedJob};
use crate::rerecognition::recognized;
use crate::speaker_check::SpeakerChecks;
use crate::text_match::unchanged;
use crate::text_stage::{key, moved_starts};

/// 分けた発話の音がこれより短ければ認識し直さない（ミリ秒。音が足りず、文字が欠けやすい）。
const MIN_MILLISECONDS: u64 = 500;
/// 境目の向こうの語が重なったとみなす長さの上限（文字）。
const MAX_ECHO_CHARS: usize = 12;
/// 差し替える前の発話を覚えておく数（[`Core::restore_replaced_text`]）。
const KEPT_REPLACED: usize = 64;

/// 文字だけを差し替える再認識の状態。
#[derive(Debug, Default)]
pub(crate) struct TextRecognitions {
    /// 裏で順番を待つ発話。
    waiting: VecDeque<Waiting>,
    /// 選んだ範囲の再認識（終わるまで残る）。
    selection: Option<Selection>,
    running: Option<Running>,
    /// 差し替えた発話（前、後）。
    replaced: VecDeque<Replaced>,
    /// 手で直した文字を残したことを、この文書で知らせた（続けて区切るたびには知らせない）。
    told_kept: bool,
    originals: Originals,
    /// 分けた発話の話者の判定（文字の再認識が済んでから行う）。
    pub(crate) speaker: SpeakerChecks,
}

/// 手で直した発話の、直す前の文字。発話を分けたときに、直していない側を見分けるために使う。
/// 保存しないので、開き直した文書では、直した発話のどこを直したかは分からない（全体を残す）。
type Originals = HashMap<SegmentId, Vec<String>>;

fn char_texts(segment: &Segment) -> Vec<String> {
    segment.chars().iter().map(|c| c.text.clone()).collect()
}

/// `now` の各文字に当たる、直す前の文字 `original` の位置。
fn kept_from(original: &[String], now: &Segment) -> Vec<Option<usize>> {
    unchanged(original, now.chars(), |a, b| *a == b.text)
}

/// 対応 `kept` の `range` の中と両端に、利用者の修正が無いか。
fn untouched(kept: &[Option<usize>], original: usize, range: &Range<usize>) -> bool {
    let own: Option<Vec<usize>> = kept[range.clone()].iter().copied().collect();
    let Some(own) = own.filter(|own| own.windows(2).all(|w| w[1] == w[0] + 1)) else {
        return false;
    };
    let (Some(&first), Some(&last)) = (own.first(), own.last()) else {
        return false;
    };
    // 端の外の文字が直されていれば、足りない分はその文字の修正。直されていないのに足りなければ、
    // ちょうど境目で消していて、どちら側の修正か分からない。
    let clean_start = match range.start.checked_sub(1).map(|i| kept[i]) {
        None => first == 0,
        Some(Some(before)) => before + 1 == first,
        Some(None) => true,
    };
    let clean_end = match kept.get(range.end) {
        None => last + 1 == original,
        Some(Some(after)) => last + 1 == *after,
        Some(None) => true,
    };
    clean_start && clean_end
}

/// 直した発話を分けた `after` のうち、直していない側の「直した」印を外す。
fn unmark_untouched(
    before: &TranscriptDocument,
    after: TranscriptDocument,
    originals: &mut Originals,
) -> DomainResult<TranscriptDocument> {
    let fresh: Vec<usize> = (0..after.segments().len())
        .filter(|&i| before.index_of(after.segments()[i].id()).is_none())
        .collect();
    let mut gone = before
        .segments()
        .iter()
        .filter(|s| after.index_of(s.id()).is_none());
    let (&[left, right], Some(source), None) = (&fresh[..], gone.next(), gone.next()) else {
        return Ok(after);
    };
    let Some(original) = originals.get(&source.id()).filter(|_| source.is_edited()) else {
        return Ok(after);
    };
    let kept = kept_from(original, source);
    let cut = after.segments()[left].len();
    let mut segments = after.segments().to_vec();
    if cut + segments[right].len() != source.len() {
        return Ok(after);
    }
    // 直す前の文字の、分かれ目。
    let at = kept[cut..]
        .iter()
        .flatten()
        .next()
        .copied()
        .unwrap_or(original.len());
    let parts = [
        (left, 0..cut, original[..at].to_vec()),
        (right, cut..source.len(), original[at..].to_vec()),
    ];
    let whole = original.len();
    for (index, range, part) in parts {
        if untouched(&kept, whole, &range) {
            segments[index] = Arc::new(segments[index].as_ref().clone().unmark_edited());
        } else {
            originals.insert(segments[index].id(), part);
        }
    }
    after.with_segments(segments)
}

/// 裏で認識し直す発話（待ち始めたときの内容）。
#[derive(Debug, Clone)]
struct Waiting {
    segment: Arc<Segment>,
    /// 認識し直す文字。`None` なら全部。
    chars: Option<Range<usize>>,
    /// 利用者が頼んだ（手で直した・確かめた文字も置き換える）。
    asked: bool,
    /// 前後の音も聞かせる発話の Chunk（切り出した範囲）。元に戻して無くなったら認識しない。
    extracted: Option<ChunkId>,
}

type Replaced = (Arc<Segment>, Arc<Segment>);

#[derive(Debug)]
struct Selection {
    rest: VecDeque<Target>,
    done: Vec<Replaced>,
}

/// 差し替える文字と、認識器に聞かせる音。
#[derive(Debug, Clone)]
struct Target {
    segment: Arc<Segment>,
    chars: Range<usize>,
    input: SampleRange,
    /// 利用者が頼んだ（[`Waiting::asked`]。選んだ範囲はいつも真）。
    asked: bool,
    /// [`Waiting::extracted`]
    extracted: Option<ChunkId>,
}

#[derive(Debug)]
struct Running {
    target: Target,
    finals: Vec<AsrEvent>,
    texts: Vec<AsrEvent>,
}

impl TextRecognitions {
    pub(crate) fn is_running(&self) -> bool {
        self.running.is_some() || self.speaker.is_running()
    }

    /// 裏で動いている（利用者が始めた認識・録音に順番を譲る）。
    pub(crate) fn is_background(&self) -> bool {
        self.is_running() && self.selection.is_none()
    }

    pub(crate) fn has_next(&self) -> bool {
        !self.is_running()
            && (self.selection.is_some() || !self.waiting.is_empty() || self.speaker.has_next())
    }

    /// 別の文書になった。
    pub(crate) fn clear(&mut self) {
        self.waiting.clear();
        self.replaced.clear();
        self.told_kept = false;
        self.originals.clear();
        self.speaker.clear();
    }

    /// 実行中なら Final を預かる。
    pub(crate) fn keep_final(&mut self, event: &AsrEvent) -> bool {
        let Some(running) = &mut self.running else {
            return false;
        };
        running.finals.push(event.clone());
        true
    }

    /// 預かった Final への正文化・補正なら預かる。
    pub(crate) fn keep_text_event(&mut self, event: &AsrEvent) -> bool {
        let Some(running) = &mut self.running else {
            return false;
        };
        let ours = running.finals.iter().any(|f| key(f) == key(event));
        if ours {
            running.texts.push(event.clone());
        }
        ours
    }
}

/// 利用者が直した・確かめた発話か。
fn is_checked(segment: &Segment) -> bool {
    segment.is_edited() || segment.marks().reviewed
}

/// 自動で認識し直してよい発話か（利用者が直した・確かめた文字は変えない）。
fn is_machine_text(segment: &Segment) -> bool {
    segment.precision() == TimePrecision::Segment && !is_checked(segment)
}

/// 分けた発話 `segment` の音: Chunk に発話が 1 つだけなら Chunk 全体、そうでなければ発話の範囲。
fn sound_of(document: &TranscriptDocument, segment: &Segment) -> SampleRange {
    let range = segment.range();
    document
        .chunks()
        .iter()
        .find(|c| c.range.start() <= range.start() && range.end() <= c.range.end())
        .filter(|chunk| {
            document
                .segments()
                .iter()
                .all(|s| s.id() == segment.id() || !s.range().intersects(&chunk.range))
        })
        .map_or(range, |chunk| chunk.range)
}

/// 発話の文字 `chars` の音。端の文字に時刻が無ければ、近くの時刻のある文字まで広げる。
fn sound_of_chars(segment: &Segment, chars: &Range<usize>) -> Option<SampleRange> {
    let time = |c: &TranscriptChar| c.alignment.map(|a| a.start);
    let all = segment.chars();
    let start = all[..=chars.start].iter().rev().find_map(time);
    let end = all[chars.end..].iter().find_map(time);
    SampleRange::from_positions(
        start.unwrap_or(segment.range().start()),
        end.unwrap_or(segment.range().end()),
    )
}

/// `input` を認識した `heard` のうち、発話の文字 `chars` に当たる所。
///
/// 前後に足して聞かせた分は、選んだ範囲のすぐ外の文字と同じ文字が見つかればそこで、
/// 見つからなければ文字の時刻（隣の文字との中ほど）で切り落とす。
fn heard_part(
    document: &TranscriptDocument,
    target: &Target,
    sound: SampleRange,
    heard: &[TranscriptChar],
) -> Range<usize> {
    let time = |c: &TranscriptChar| c.alignment.map(|a| a.start);
    let (mut before, mut after): (Vec<&TranscriptChar>, Vec<&TranscriptChar>) = Default::default();
    let own = target.segment.chars();
    for segment in document
        .segments()
        .iter()
        .filter(|s| s.range().intersects(&target.input))
    {
        if segment.id() == target.segment.id() {
            before.extend(&own[..target.chars.start]);
            after.extend(&own[target.chars.end..]);
        } else if segment.range().start() < target.segment.range().start() {
            before.extend(segment.chars());
        } else {
            after.extend(segment.chars());
        }
    }
    // 聞かせていない所の文字と取り違えない（時刻の無い文字は残す）。
    let audible = |c: &&TranscriptChar| time(c).is_none_or(|at| target.input.contains(at));
    before.retain(audible);
    after.retain(audible);
    let chosen = &own[target.chars.clone()];
    let old: Vec<&str> = before
        .iter()
        .copied()
        .chain(chosen)
        .chain(after.iter().copied())
        .map(|c| c.text.as_str())
        .collect();
    let new: Vec<&str> = heard.iter().map(|c| c.text.as_str()).collect();
    let kept = unchanged(&old, &new, |a, b| a == b);
    let (from, to) = (before.len(), before.len() + chosen.len());

    let middle = |a: SamplePosition, b: SamplePosition| SamplePosition(a.0.midpoint(b.0));
    let start = if from == 0 {
        0
    } else if let Some(i) = kept.iter().position(|at| *at == Some(from - 1)) {
        i + 1
    } else {
        let near = before.iter().rev().copied().find_map(time);
        let cut = near.map_or(sound.start(), |near| middle(near, sound.start()));
        let matched = kept
            .iter()
            .rposition(|at| at.is_some_and(|at| at < from))
            .map_or(0, |i| i + 1);
        let timed = heard
            .iter()
            .position(|c| time(c).is_some_and(|at| at >= cut));
        matched.max(timed.unwrap_or(heard.len()))
    };
    let end = if to == old.len() {
        heard.len()
    } else if let Some(i) = kept.iter().position(|at| *at == Some(to)) {
        i
    } else {
        let near = chosen.iter().rev().find_map(time);
        let cut = near.map_or(sound.end(), |near| middle(near, sound.end()));
        let matched = kept
            .iter()
            .position(|at| at.is_some_and(|at| at >= to))
            .unwrap_or(heard.len());
        let timed = heard
            .iter()
            .position(|c| time(c).is_some_and(|at| at >= cut));
        matched.min(timed.unwrap_or(heard.len()))
    };
    start..end.max(start)
}

/// 分けた発話を認識した `heard` から、境目の向こうの発話の語が重ねて聞こえた分を除いた範囲。
///
/// 分ける時刻は文字の始まりのおよその位置なので、境目の語が両側に出ることがある。元の本文に無く、
/// 隣の発話の端と 2 文字以上同じなら重なりとみなす（句読点は数えない）。
fn without_echo(
    document: &TranscriptDocument,
    segment: &Segment,
    heard: &[TranscriptChar],
) -> Range<usize> {
    fn plain(chars: &[TranscriptChar]) -> Vec<&str> {
        chars
            .iter()
            .map(|c| c.text.as_str())
            .filter(|c| c.chars().any(char::is_alphanumeric))
            .collect()
    }
    let all = 0..heard.len();
    let Some(index) = document.index_of(segment.id()) else {
        return all;
    };
    let (own, new) = (plain(segment.chars()), plain(heard));
    let segments = document.segments();
    // 句読点を除いた `count` 文字ぶんを、端から数えた元の文字数にする。
    let width = |count: usize, reverse: bool| {
        let mut left = count;
        let is_word = |c: &TranscriptChar| c.text.chars().any(char::is_alphanumeric);
        let taken = |c: &&TranscriptChar| {
            let take = left > 0 || !is_word(c);
            left -= usize::from(left > 0 && is_word(c));
            take
        };
        if reverse {
            heard.iter().rev().take_while(taken).count()
        } else {
            heard.iter().take_while(taken).count()
        }
    };
    let longest = |near: usize| near.min(new.len().saturating_sub(1)).min(MAX_ECHO_CHARS);
    let mut part = all;
    if let Some(before) = index
        .checked_sub(1)
        .map(|i| &segments[i])
        .filter(|s| s.range().end() == segment.range().start())
    {
        let near = plain(before.chars());
        if let Some(count) = (2..=longest(near.len())).rev().find(|&count| {
            let echo = &near[near.len() - count..];
            new.starts_with(echo) && !own.starts_with(echo)
        }) {
            part.start = width(count, false);
        }
    }
    if let Some(after) = segments
        .get(index + 1)
        .filter(|s| s.range().start() == segment.range().end())
    {
        let near = plain(after.chars());
        if let Some(count) = (2..=longest(near.len())).rev().find(|&count| {
            let echo = &near[..count];
            new.ends_with(echo) && !own.ends_with(echo)
        }) {
            part.end = heard.len() - width(count, true);
        }
    }
    part.start.min(part.end)..part.end
}

/// 文字 `range` を `chars` に差し替えた発話。話者と段落の始まりは、同じ文字へ移す。
fn with_result(
    segment: &Segment,
    range: &Range<usize>,
    chars: &[TranscriptChar],
) -> Option<Segment> {
    let span = segment.range();
    let last = SamplePosition(span.end().0.saturating_sub(1)).max(span.start());
    let old = segment.chars();
    let mut speaker = old.get(range.start).or_else(|| old.last())?.speaker;
    let same = unchanged(&old[range.clone()], chars, |a, b| a.text == b.text);
    let new = chars.iter().zip(&same).map(|(c, at)| {
        if let Some(at) = at {
            speaker = old[range.start + at].speaker;
        }
        TranscriptChar {
            speaker,
            alignment: c
                .alignment
                .map(|a| CharAlignment::at(a.start.clamp(span.start(), last).0)),
            ..c.clone()
        }
    });
    let mut all = old[..range.start].to_vec();
    all.extend(new);
    all.extend_from_slice(&old[range.end..]);

    let kept: Vec<Option<usize>> = (0..range.start)
        .map(Some)
        .chain(same.iter().map(|at| at.map(|at| range.start + at)))
        .chain((range.end..old.len()).map(Some))
        .collect();
    let length = all.len();
    let starts: Vec<usize> = moved_starts(segment.paragraph_starts().into_iter(), &kept)
        .into_iter()
        .filter(|&at| at > 0 && at < length)
        .collect();
    let next = segment.with_chars(all).ok()?;
    Some(next.with_paragraph_starts(&starts))
}

impl Core {
    /// 改段落で `before` から分かれた Chunk の両側の発話を、再認識の順番に並べる。
    /// 手で直した発話を並べなかったら、それを知らせる。
    fn queue_split_recognition(&mut self, before: &TranscriptDocument) -> Option<CoreEvent> {
        // 録音中は音声がまだ無いので、録音が終わってから始める。
        if !self.engine_usable() {
            return None;
        }
        let document = self.document();
        let boundary = document
            .chunks()
            .windows(2)
            .find(|w| w.iter().all(|c| before.chunk(c.id).is_none()))
            .map(|w| w[1].range.start())?;
        let segments = document.segments();
        let right = segments
            .iter()
            .position(|s| s.range().start() == boundary)?;
        let sides = segments[right.saturating_sub(1)..=right].to_vec();
        if let [left, right] = &sides[..] {
            self.queue_speaker_check(before, left, right);
        }
        let kept = sides.iter().any(|s| is_checked(s));
        let sides: Vec<_> = sides
            .iter()
            .filter(|s| is_machine_text(s))
            .map(|s| Waiting {
                segment: Arc::clone(s),
                chars: None,
                asked: false,
                extracted: None,
            })
            .collect();
        self.recognition.text.waiting.extend(sides);
        kept.then(|| self.kept_notice()).flatten()
    }

    /// 手で直した文字を残して、区切りだけを変えた（この文書で 1 回だけ知らせる）。
    fn kept_notice(&mut self) -> Option<CoreEvent> {
        // 音声の無い文書では、いつも認識し直さない。
        let first = !std::mem::replace(&mut self.recognition.text.told_kept, true);
        (first && self.recognition.audio.is_some()).then(|| CoreEvent::Notice {
            level: NoticeLevel::Info,
            code: "editedTextKept".into(),
            message: tr!("appTextRecognition.keptNotice").into(),
        })
    }

    /// 直した発話の、直す前の文字を覚える。
    pub(crate) fn remember_originals(&mut self, change: &DocumentChange) {
        self.recognition.text.speaker.carry_chosen(change);
        let blocks = change.segment_blocks.iter();
        for (old, new) in blocks.flat_map(|b| {
            let same = |new: &Arc<Segment>| b.before.iter().find(|old| old.id() == new.id());
            b.after
                .iter()
                .filter_map(move |new| Some((same(new)?, new)))
        }) {
            if new.is_edited() && !old.is_edited() {
                let originals = &mut self.recognition.text.originals;
                originals.insert(new.id(), char_texts(old));
            }
        }
    }

    /// 発話を分け、Chunk も分かれたら、手で直していない側を再認識の順番に並べる。
    pub(crate) fn edit_splitting(
        &mut self,
        base: u64,
        label: &str,
        operation: impl FnOnce(
            &TranscriptDocument,
            &mut dyn IdSource,
        ) -> DomainResult<TranscriptDocument>,
    ) -> Outcome {
        let before = self.document().clone();
        let mut originals = std::mem::take(&mut self.recognition.text.originals);
        let mut outcome = self.edit(base, label, |doc, ids| {
            unmark_untouched(doc, operation(doc, ids)?, &mut originals)
        });
        self.recognition.text.originals = originals;
        if outcome.0 == CommandResult::Accepted {
            outcome.1.extend(self.queue_split_recognition(&before));
        }
        outcome
    }

    /// 段落を前の段落へつなげる。つなぎ目の Chunk も 1 つになったら、再認識の順番に並べる
    /// （ADR-0002 I-24）。片側だけを手で直して（確かめて）いれば、もう片側の文字だけを認識し直す。
    /// マイクと PC の音をまたぐ段落の文字は残す（片方の側だけを認識し直すと、もう片方の文が消える）。
    pub(crate) fn join_paragraph(
        &mut self,
        base: u64,
        segments: &[Id16],
        speaker: Option<&Id16>,
    ) -> Outcome {
        let microphone = self
            .recognizes_audio_as_meeting()
            .then(|| self.microphone_speaker())
            .flatten();
        let mut sides: Option<[Arc<Segment>; 2]> = None;
        let mut merged = None;
        let mut outcome = self.edit(base, tr!("appTextRecognition.joinParagraph"), |doc, ids| {
            let targets = segments
                .iter()
                .map(segment_id)
                .collect::<DomainResult<Vec<_>>>()?;
            let speaker = speaker.map(speaker_id).transpose()?;
            if let Some(first) = targets
                .first()
                .and_then(|id| doc.index_of(*id))
                .filter(|i| *i > 0)
            {
                sides = Some([
                    Arc::clone(&doc.segments()[first - 1]),
                    Arc::clone(&doc.segments()[first]),
                ]);
            }
            let (document, joined) = structure::join_paragraph(doc, &targets, speaker, ids)?;
            merged = joined;
            Ok(document)
        });
        let (Some(id), Some([before, after])) = (merged, sides) else {
            return outcome;
        };
        if outcome.0 != CommandResult::Accepted {
            return outcome;
        }
        let cut = before.len();
        let whole = 0..cut + after.len();
        let chars = match (is_checked(&before), is_checked(&after)) {
            (false, false) => Some(whole),
            (true, false) => Some(cut..whole.end),
            (false, true) => Some(0..cut),
            (true, true) => None,
        };
        if chars.as_ref() != Some(&(0..cut + after.len())) {
            self.join_originals(id, [&before, &after]);
        }
        if !self.engine_usable() {
            return outcome;
        }
        let own = |s: &Segment| s.chars().iter().any(|c| c.speaker == microphone);
        let both_sides = microphone.is_some() && own(&before) != own(&after);
        let document = self.document();
        let segment = document
            .index_of(id)
            .map(|i| Arc::clone(&document.segments()[i]));
        if is_checked(&before) || is_checked(&after) {
            outcome.1.extend(self.kept_notice());
        }
        if let (Some(segment), Some(chars), false) = (segment, chars, both_sides) {
            self.recognition.text.waiting.push_back(Waiting {
                segment,
                chars: Some(chars),
                asked: true,
                extracted: None,
            });
        }
        outcome
    }

    /// つなげた発話 `id` の、直す前の文字。どこを直したか分からない側は、全部を直したことにする。
    fn join_originals(&mut self, id: SegmentId, sides: [&Segment; 2]) {
        let originals = &mut self.recognition.text.originals;
        let joined = sides
            .into_iter()
            .flat_map(|side| match originals.get(&side.id()) {
                _ if !side.is_edited() => char_texts(side),
                Some(original) => original.clone(),
                None => vec![String::new(); side.len()],
            })
            .collect();
        originals.insert(id, joined);
    }

    /// 発話の一部だけを認識し直した: 直す前の文字も同じところを差し替える。
    fn replace_original(&mut self, target: &Target, new: &Segment) {
        let old = &target.segment;
        let Some(original) = self.recognition.text.originals.get_mut(&old.id()) else {
            return;
        };
        let kept = kept_from(original, old);
        let range = &target.chars;
        let (Some(Some(first)), Some(Some(last))) =
            (kept.get(range.start), kept.get(range.end - 1))
        else {
            return;
        };
        let end = new.len() - (old.len() - range.end);
        let heard = char_texts(new)[range.start..end].to_vec();
        original.splice(*first..=*last, heard);
    }

    /// Chunk の端を動かし、変わった発話を再認識の順番に並べる。
    pub(crate) fn move_chunk_boundary(
        &mut self,
        base: u64,
        chunk: &Id16,
        edge: ChunkEdge,
        to: SamplePos,
    ) -> Outcome {
        let frames = self.recognition.audio.as_ref().map_or(0, |a| a.frames);
        let edge = match edge {
            ChunkEdge::Start => structure::ChunkEdge::Start,
            ChunkEdge::End => structure::ChunkEdge::End,
        };
        self.edit_asking(
            base,
            tr!("appTextRecognition.moveChunkBoundary"),
            false,
            |doc, _| {
                let min_len = u64::from(doc.sample_rate().hertz()) * MIN_MILLISECONDS / 1000;
                let to = SamplePosition(to.0);
                structure::move_chunk_edge(doc, chunk_id(chunk)?, edge, to, frames, min_len)
            },
        )
    }

    /// 発話と Chunk をそれぞれ 1 つに結合し、再認識の順番に並べる。
    pub(crate) fn join_into_chunk(&mut self, base: u64, segments: &[Id16]) -> Outcome {
        self.edit_asking(
            base,
            tr!("appTextRecognition.joinIntoChunk"),
            false,
            |doc, ids| {
                let targets = segments
                    .iter()
                    .map(segment_id)
                    .collect::<DomainResult<Vec<_>>>()?;
                let (document, joined) = structure::join_into_chunk(doc, &targets, ids)?;
                Ok((document, vec![joined]))
            },
        )
    }

    /// 発話を 1 つに結合する。Chunk の境目が残れば、Chunk も 1 つにして再認識の順番に並べる。
    pub(crate) fn merge_with_chunks(&mut self, base: u64, segments: &[Id16]) -> Outcome {
        self.edit_asking(
            base,
            tr!("appTextRecognition.mergeWithChunks"),
            false,
            |doc, ids| {
                let targets = segments
                    .iter()
                    .map(segment_id)
                    .collect::<DomainResult<Vec<_>>>()?;
                let (document, joined) = structure::merge_with_chunks(doc, &targets, ids)?;
                Ok((document, joined.into_iter().collect()))
            },
        )
    }

    /// 本文で選んだ範囲を 1 つの Chunk に切り出し、再認識の順番に並べる。
    pub(crate) fn extract_chunk(&mut self, base: u64, from: &TextPos, to: &TextPos) -> Outcome {
        if self.recognition.audio.is_none() && self.recording.is_none() {
            let message = tr!("appTextRecognition.extractChunk");
            return crate::core::reject(RejectCode::FeatureUnavailable, message);
        }
        let mut estimated = false;
        let outcome = self.edit_asking(
            base,
            tr!("appTextRecognition.extractChunk2"),
            true,
            |doc, ids| {
                let (document, chosen, guessed) =
                    structure::extract_chunk(doc, position(from)?, position(to)?, ids)?;
                estimated = guessed;
                Ok((document, chosen))
            },
        );
        crate::core::notice_estimated(outcome, estimated)
    }

    /// 選んだ範囲がすでに 1 つの Chunk で、切り出しても認識し直すだけになるか。
    pub(crate) fn is_one_chunk(&self, base: u64, from: &TextPos, to: &TextPos) -> bool {
        let (Ok(from), Ok(to)) = (position(from), position(to)) else {
            return false;
        };
        base == self.revision() && structure::is_one_chunk(self.document(), from, to)
    }

    /// 編集し、`operation` が返した発話を（手で直した発話も）再認識の順番に並べる。
    /// `extracted` なら、返した発話は切り出した 1 つの Chunk のもので、前後の音も聞かせる。
    fn edit_asking(
        &mut self,
        base: u64,
        label: &str,
        extracted: bool,
        operation: impl FnOnce(
            &TranscriptDocument,
            &mut dyn IdSource,
        ) -> DomainResult<(TranscriptDocument, Vec<SegmentId>)>,
    ) -> Outcome {
        let mut changed = Vec::new();
        let mut outcome = self.edit(base, label, |doc, ids| {
            let (document, segments) = operation(doc, ids)?;
            changed = segments;
            Ok(document)
        });
        if outcome.0 != CommandResult::Accepted || changed.is_empty() {
            return outcome;
        }
        if !self.engine_usable() {
            outcome.1.push(CoreEvent::Notice {
                level: NoticeLevel::Warning,
                code: "boundaryNotRecognized".into(),
                message: tr!("appTextRecognition.editAsking").into(),
            });
            return outcome;
        }
        let document = self.document();
        let segments = changed
            .iter()
            .filter_map(|id| document.segments().get(document.index_of(*id)?))
            .map(|segment| Waiting {
                segment: Arc::clone(segment),
                chars: None,
                asked: true,
                extracted: extracted
                    .then(|| document.chunks().iter())
                    .and_then(|mut all| all.find(|c| c.range.contains(segment.range().start())))
                    .map(|chunk| chunk.id),
            })
            .collect::<Vec<_>>();
        self.recognition.text.waiting.extend(segments);
        outcome
    }

    /// 本文で選んだ `from`〜`to`（版 `base` の位置）を認識し直す。
    pub fn rerecognize_selection(
        &mut self,
        base: u64,
        from: &TextPos,
        to: &TextPos,
    ) -> Result<StartedJob, CommandResult> {
        match &self.recognition.engine {
            EngineAvailability::Unavailable(reason) | EngineAvailability::Failed(reason) => {
                return Err(CommandResult::rejected(
                    RejectCode::FeatureUnavailable,
                    tr!("appTextRecognition.rerecognizeSelection", reason = reason),
                ));
            }
            EngineAvailability::Preparing | EngineAvailability::Ready => {}
        }
        if self.recognition.job.is_some() || self.recording.is_some() || self.saving_trim() {
            return Err(CommandResult::rejected(
                RejectCode::Locked,
                tr!("appTextRecognition.rerecognizeSelection2"),
            ));
        }
        let Some(audio) = &self.recognition.audio else {
            return Err(CommandResult::rejected(
                RejectCode::FeatureUnavailable,
                tr!("appTextRecognition.extractChunk"),
            ));
        };
        if base != self.revision() {
            return Err(CommandResult::rejected(
                RejectCode::StaleRevision,
                tr!("appTextRecognition.rerecognizeSelection3"),
            ));
        }
        let invalid =
            |e: domain::DomainError| CommandResult::rejected(reject_code(e.kind), e.message);
        let (from, to) = (
            position(from).map_err(invalid)?,
            position(to).map_err(invalid)?,
        );
        let document = self.document();
        let (Some(first), Some(last)) = (
            document.index_of(from.segment),
            document.index_of(to.segment),
        ) else {
            return Err(CommandResult::rejected(
                RejectCode::NoTargetSegment,
                tr!("appTextRecognition.rerecognizeSelection4"),
            ));
        };
        let mut rest = VecDeque::new();
        for index in first..=last {
            let segment = &document.segments()[index];
            let start = if index == first { from.offset } else { 0 };
            let end = if index == last {
                to.offset
            } else {
                segment.len()
            };
            let chars = start..end.min(segment.len());
            if chars.is_empty() {
                continue;
            }
            let Some(sound) = sound_of_chars(segment, &chars) else {
                continue;
            };
            rest.extend(audio.with_context(sound).map(|input| Target {
                segment: Arc::clone(segment),
                chars,
                input,
                asked: true,
                extracted: None,
            }));
        }
        self.recognition.text.selection = Some(Selection {
            rest,
            done: Vec::new(),
        });
        let Some((job, input, mut events)) = self.start_text_recognition() else {
            self.recognition.text.selection = None;
            return Err(CommandResult::rejected(
                RejectCode::NoTargetSegment,
                tr!("appTextRecognition.rerecognizeSelection5"),
            ));
        };
        events.push(self.status_event());
        Ok((job, input, events))
    }

    /// 次の発話の再認識を始める（選んだ範囲の続き、無ければ分けた発話）。
    pub fn start_text_recognition(&mut self) -> Option<StartedJob> {
        if self.recognition.job.is_some()
            || self.recording.is_some()
            || self.saving_trim()
            || self.recognition.audio.is_none()
            || !self.engine_usable()
        {
            return None;
        }
        let target = if let Some(selection) = &mut self.recognition.text.selection {
            selection.rest.pop_front()?
        } else if let Some(target) = self.next_split_target() {
            target
        } else {
            let (job, input) = self.start_speaker_check()?;
            return Some((job, input, vec![self.refresh_view()]));
        };
        let audio = self.recognition.audio.as_ref()?;
        let samples = audio.input_range(target.input.start().0, target.input.end().0);
        let job = self.new_job();
        self.recognition.text.running = Some(Running {
            target,
            finals: Vec::new(),
            texts: Vec::new(),
        });
        Some((job, samples, vec![self.refresh_view()]))
    }

    /// 選んだ範囲の続きを始められなかった（認識器が使えなくなった）。元の文字を残して終える。
    pub(crate) fn abandon_selection(&mut self) -> Vec<CoreEvent> {
        match self.recognition.text.selection.take() {
            Some(_) => self.text_recognition_failed(
                true,
                Some(tr!("appTextRecognition.abandonSelection").into()),
            ),
            None => Vec::new(),
        }
    }

    fn next_split_target(&mut self) -> Option<Target> {
        while let Some(waiting) = self.recognition.text.waiting.pop_front() {
            let Some(segment) = self
                .unchanged_since(&waiting.segment)
                .filter(|s| waiting.asked || is_machine_text(s))
            else {
                continue;
            };
            let rate = u64::from(self.document().sample_rate().hertz());
            let all = 0..segment.len();
            let chars = waiting.chars.unwrap_or_else(|| all.clone());
            let input = match waiting.extracted {
                Some(chunk) if self.document().chunk(chunk).is_none() => continue,
                Some(_) => {
                    let audio = self.recognition.audio.as_ref();
                    let Some(input) = audio.and_then(|a| a.with_context(segment.range())) else {
                        continue;
                    };
                    input
                }
                None if chars != all => {
                    let audio = self.recognition.audio.as_ref();
                    let Some(input) = sound_of_chars(&segment, &chars)
                        .and_then(|sound| audio.and_then(|a| a.with_context(sound)))
                    else {
                        continue;
                    };
                    input
                }
                None => sound_of(self.document(), &segment),
            };
            if chars == all
                && waiting.extracted.is_none()
                && input.len() * 1000 < rate * MIN_MILLISECONDS
            {
                continue;
            }
            return Some(Target {
                chars,
                segment,
                input,
                asked: waiting.asked,
                extracted: waiting.extracted,
            });
        }
        None
    }

    /// 待ち始めてから本文と時間が変わっていない、今の文書の同じ発話（話者は変わっていてよい）。
    fn unchanged_since(&self, waiting: &Segment) -> Option<Arc<Segment>> {
        let now = self
            .document()
            .segments()
            .get(self.document().index_of(waiting.id())?)?;
        (now.text() == waiting.text() && now.range() == waiting.range()).then(|| Arc::clone(now))
    }

    /// 裏の再認識を、利用者が始めた操作のために譲る（終わったら順番の先頭に戻す）。
    pub(crate) fn yield_text_recognition(&mut self) {
        if self.recognition.text.is_background()
            && let Some(job) = &mut self.recognition.job
        {
            job.cancelling = true;
        }
    }

    /// 認識中の音の範囲（Chunk の表示に使う）。
    pub(crate) fn text_recognition_range(&self) -> Option<SampleRange> {
        self.recognition.text.running.as_ref().map(|running| {
            let segment = &running.target.segment;
            sound_of_chars(segment, &running.target.chars).unwrap_or(segment.range())
        })
    }

    /// 1 つの発話の再認識の終了。
    pub(crate) fn finish_text_recognition(&mut self, error: Option<String>) -> Vec<CoreEvent> {
        let Some(running) = self.recognition.text.running.take() else {
            return self.finish_speaker_check(error);
        };
        let cancelled = self.recognition.job.take().is_some_and(|j| j.cancelling);
        let selecting = self.recognition.text.selection.is_some();
        if cancelled || error.is_some() {
            self.recognition.text.selection = None;
            if cancelled && !selecting {
                self.recognition.text.waiting.push_front(Waiting {
                    chars: Some(running.target.chars),
                    segment: running.target.segment,
                    asked: running.target.asked,
                    extracted: running.target.extracted,
                });
                return vec![self.refresh_view()];
            }
            return self.text_recognition_failed(selecting, error);
        }
        let result = self.text_result(&running);
        let Some(selection) = &mut self.recognition.text.selection else {
            let Some(result) = result else {
                return vec![self.refresh_view()];
            };
            if running.target.chars.len() < result.0.len() {
                self.replace_original(&running.target, &result.1);
            }
            let mut events = self.commit_text_results(None, std::slice::from_ref(&result));
            let id = Id16(result.1.id().to_string());
            events.extend(self.suggest_for_rerecognized(&running.finals, &running.texts, &[id]));
            return events;
        };
        selection.done.extend(result);
        if !selection.rest.is_empty() {
            return Vec::new();
        }
        let done = std::mem::take(&mut selection.done);
        self.recognition.text.selection = None;
        let mut events = vec![self.status_event()];
        let changed = !done.is_empty();
        if changed {
            events.extend(
                self.commit_text_results(
                    Some(tr!("appTextRecognition.finishTextRecognition")),
                    &done,
                ),
            );
        } else {
            events.push(self.refresh_view());
        }
        events.push(CoreEvent::Notice {
            level: NoticeLevel::Info,
            code: "reRecognitionDone".into(),
            message: if changed {
                tr!("appTextRecognition.finishTextRecognition2")
            } else {
                tr!("appTextRecognition.finishTextRecognition3")
            }
            .into(),
        });
        events
    }

    fn text_recognition_failed(
        &mut self,
        selecting: bool,
        error: Option<String>,
    ) -> Vec<CoreEvent> {
        let kept = tr!("appTextRecognition.textRecognitionFailed");
        let (level, code, message) = match error {
            None => (
                NoticeLevel::Info,
                "reRecognitionCancelled",
                tr!("appTextRecognition.textRecognitionFailed2", kept = kept),
            ),
            Some(message) if selecting => (
                NoticeLevel::Error,
                "reRecognitionFailed",
                tr!(
                    "appTextRecognition.textRecognitionFailed3",
                    message = message,
                    kept = kept
                ),
            ),
            Some(message) => (
                NoticeLevel::Warning,
                "splitRecognitionFailed",
                tr!(
                    "appTextRecognition.textRecognitionFailed4",
                    message = message,
                    kept = kept
                ),
            ),
        };
        vec![
            self.status_event(),
            self.refresh_view(),
            CoreEvent::Notice {
                level,
                code: code.into(),
                message,
            },
        ]
    }

    /// `segment` を話した側の Final。Web会議で同時に話していた、もう片方の側の文を混ぜない。
    fn same_side(&self, segment: &Segment, finals: &[AsrEvent]) -> Vec<AsrEvent> {
        let speaker = segment.chars().iter().find_map(|c| c.speaker);
        let microphone = speaker.is_some() && speaker == self.microphone_speaker();
        let split = speaker.is_some() && self.recognizes_audio_as_meeting();
        finals
            .iter()
            .filter(|event| {
                !split || (event.speaker.as_deref() == Some(MICROPHONE_SPEAKER)) == microphone
            })
            .cloned()
            .collect()
    }

    /// 認識の結果で差し替えた発話（前、後）。結果が空・同じ・発話が変わっていれば `None`。
    fn text_result(&self, running: &Running) -> Option<Replaced> {
        let Running {
            target,
            finals,
            texts,
        } = running;
        let now = self.unchanged_since(&target.segment)?;
        let whole = target.chars == (0..now.len());
        let background = self.recognition.text.selection.is_none();
        if !target.asked && !is_machine_text(&now) {
            return None;
        }
        // 認識している間に切り出しを元に戻した。
        if target
            .extracted
            .is_some_and(|chunk| self.document().chunk(chunk).is_none())
        {
            return None;
        }
        let rate = self.document().sample_rate().hertz();
        let finals = self.same_side(&now, finals);
        let mut results = recognized(&finals, &[], texts, rate, target.input);
        results.sort_by_key(|r| (r.range.start(), r.range.end()));
        let heard: Vec<TranscriptChar> = results.into_iter().flat_map(|r| r.chars).collect();
        let part = if background && whole && target.extracted.is_none() {
            without_echo(self.document(), &now, &heard)
        } else {
            let sound = sound_of_chars(&target.segment, &target.chars)?;
            heard_part(self.document(), target, sound, &heard)
        };
        let chars = &heard[part];
        if chars.is_empty() {
            return None;
        }
        let next = with_result(&now, &target.chars, chars)?;
        (next.text() != now.text()).then(|| (now, Arc::new(next)))
    }

    /// 差し替えた発話を文書へ反映する。`label` が無ければ、発話を作った操作（改段落）の Undo に含める。
    fn commit_text_results(&mut self, label: Option<&str>, results: &[Replaced]) -> Vec<CoreEvent> {
        let Some(document) = self.with_replaced(results) else {
            return vec![self.refresh_view()];
        };
        let change = DocumentChange::compute(self.document(), &document);
        let mut events = self.with_history_op(|core| {
            let amended = label.is_none()
                && results
                    .iter()
                    .all(|(old, new)| core.history.amend_segment(old, new));
            match label {
                Some(label) => core.record(label, change),
                // 利用者の操作ではないので、やり直しを消さない。
                None if !amended && !change.is_empty() => {
                    let label = tr!("appTextRecognition.commitTextResults");
                    core.history
                        .record_result(label, change, Vec::new(), results);
                }
                None => {}
            }
            core.commit(document)
        });
        self.remember_replaced(results.iter().cloned());
        events.push(CoreEvent::FinalCommitted {
            doc_revision: self.revision(),
            segment_ids: results
                .iter()
                .map(|(_, new)| Id16(new.id().to_string()))
                .collect(),
        });
        events
    }

    pub(crate) fn remember_replaced(&mut self, results: impl IntoIterator<Item = Replaced>) {
        let replaced = &mut self.recognition.text.replaced;
        replaced.extend(results);
        while replaced.len() > KEPT_REPLACED {
            replaced.pop_front();
        }
    }

    /// 発話（同じ `Arc`）を差し替えた文書。1 つでも変わっていれば `None`。
    pub(crate) fn with_replaced(&self, results: &[Replaced]) -> Option<TranscriptDocument> {
        let document = self.document();
        let mut segments = document.segments().to_vec();
        for (old, new) in results {
            let slot = &mut segments[document.index_of(old.id())?];
            if !Arc::ptr_eq(slot, old) {
                return None;
            }
            *slot = Arc::clone(new);
        }
        document.with_segments(segments).ok()
    }

    /// 利用者の操作 `change` が、裏の再認識の結果が届く前の発話を見て行ったものなら、その発話を
    /// 差し替える前に戻す（打った文字と操作を優先する）。戻した発話が無ければ `false`。
    pub(crate) fn restore_replaced_text(&mut self, change: &DocumentChange) -> bool {
        let seen: Vec<Replaced> = self
            .recognition
            .text
            .replaced
            .iter()
            .filter(|(old, _)| {
                change
                    .segment_blocks
                    .iter()
                    .flat_map(|b| &b.before)
                    .any(|s| Arc::ptr_eq(s, old))
            })
            .map(|(old, new)| (Arc::clone(new), Arc::clone(old)))
            .collect();
        let Some(document) = self.with_replaced(&seen).filter(|_| !seen.is_empty()) else {
            return false;
        };
        for (new, old) in &seen {
            self.history.amend_segment(new, old);
        }
        self.commit(document);
        true
    }
}
