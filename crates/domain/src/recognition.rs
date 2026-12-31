//! 3チャンク再認識（16.2, 16.18.3, 16.19.6, 7章）。
//!
//! - [`plan_recognition`] は対象区間から「前・対象・後」の認識コンテキストを決め、置き換える
//!   Chunk・Segment を求める（ADR-0002 I-11〜I-13）。
//! - [`apply_recognition`] は再認識の結果でそれらを一括で置き換える（正常完了時だけ呼ぶ）。
//!   Chunk は前・対象・後の 3 つ（音声の無い側は作らない）に再構成し、ID は常に新規。

use messages::tr;
use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use crate::error::{DomainResult, ErrorKind, fail};
use crate::ids::{ChunkId, Id16, IdSource, SegmentId, SpeakerId};
use crate::timeline::{SamplePosition, SampleRange};
use crate::transcript::{
    Chunk, LineageKind, LineageRecord, Segment, TimePrecision, TranscriptChar, TranscriptDocument,
};

/// 再認識コンテキストの前後の要素。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextSlot {
    /// 音声を持たない空要素（Null Chunk）。再生・デコード・ASR入力の対象にしない。
    Null,
    /// 音声範囲を持つ要素。
    Audio(SampleRange),
}

impl ContextSlot {
    pub fn has_audio(&self) -> bool {
        matches!(self, Self::Audio(_))
    }
}

/// 再認識の「前・対象・後」3区間。保存済みの物理Chunk構造とは区別する認識コンテキスト。
/// 対象区間は必ず音声を持つ。前後は対象と隙間なく接し、音声がない側は `Null`。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecognitionWindow {
    before: ContextSlot,
    target: SampleRange,
    after: ContextSlot,
}

impl RecognitionWindow {
    /// 前後が対象区間に接していなければ `None`。
    pub fn new(before: ContextSlot, target: SampleRange, after: ContextSlot) -> Option<Self> {
        if let ContextSlot::Audio(b) = before {
            if b.end() != target.start() {
                return None;
            }
        }
        if let ContextSlot::Audio(a) = after {
            if a.start() != target.end() {
                return None;
            }
        }
        Some(Self {
            before,
            target,
            after,
        })
    }

    pub fn before(&self) -> ContextSlot {
        self.before
    }

    pub fn target(&self) -> SampleRange {
        self.target
    }

    pub fn after(&self) -> ContextSlot {
        self.after
    }

    /// ASRへ入力する音声範囲（Null要素は含まない）。
    pub fn input_range(&self) -> SampleRange {
        let start = match self.before {
            ContextSlot::Audio(b) => b.start(),
            ContextSlot::Null => self.target.start(),
        };
        let end = match self.after {
            ContextSlot::Audio(a) => a.end(),
            ContextSlot::Null => self.target.end(),
        };
        SampleRange::from_positions(start, end).expect("対象区間を含むため有効")
    }
}

/// 再認識の計画: 認識コンテキストと、結果で置き換える Chunk・Segment。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecognitionPlan {
    pub window: RecognitionWindow,
    /// 置き換える Chunk（コンテキストの範囲に含まれるもの）。
    pub chunks: Vec<ChunkId>,
    /// 置き換える Segment（コンテキストの範囲と交差するもの。文書順）。再認識中はロックする。
    pub segments: Vec<SegmentId>,
}

/// 再認識コンテキストを決める（16.2）。
///
/// - 前・後は、対象の端から直前・直後の境界（Chunk の端、音声の先頭・末尾）まで。
///   音声の先頭・末尾に接する側は Null（ADR-0002 I-11）。
/// - 対象・前・後のどれかが `min_len` より短ければ、隣の音声区間へ広げる
///   （対象は音声の範囲内で後ろ、次に前へ。前・後は次の境界まで, I-11）。
/// - コンテキストの端をまたぐ Segment があれば、それを含む境界まで広げる
///   （Segment を途中で切って置き換えない, I-12）。
pub fn plan_recognition(
    document: &TranscriptDocument,
    audio_frames: u64,
    target: SampleRange,
    min_len: u64,
) -> DomainResult<RecognitionPlan> {
    if audio_frames == 0 || target.end().0 > audio_frames {
        return fail(
            ErrorKind::InvalidRange,
            tr!("domainRecognition.planRecognition", target = target),
        );
    }
    // 短い対象は音声の範囲内で広げる。
    let (mut start, mut end) = (target.start().0, target.end().0);
    if end - start < min_len {
        end = (start + min_len).min(audio_frames);
        start = end.saturating_sub(min_len);
    }

    let mut boundaries: BTreeSet<u64> = BTreeSet::from([0, audio_frames]);
    for chunk in document.chunks() {
        for edge in [chunk.range.start().0, chunk.range.end().0] {
            if edge <= audio_frames {
                boundaries.insert(edge);
            }
        }
    }
    let previous = |x: u64| boundaries.range(..x).next_back().copied().unwrap_or(0);
    let at_or_before = |x: u64| boundaries.range(..=x).next_back().copied().unwrap_or(0);
    let following = |x: u64| {
        boundaries
            .range(x + 1..)
            .next()
            .copied()
            .unwrap_or(audio_frames)
    };
    let at_or_after = |x: u64| boundaries.range(x..).next().copied().unwrap_or(x);

    let mut lo = start;
    if start > 0 {
        lo = previous(start);
        while start - lo < min_len && lo > 0 {
            lo = previous(lo);
        }
    }
    let mut hi = end;
    if end < audio_frames {
        hi = following(end);
        while hi - end < min_len && hi < audio_frames {
            hi = following(hi);
        }
    }
    // 端をまたぐ Segment を含める。
    loop {
        let outer = SampleRange::new(lo, hi).expect("対象を含む");
        let mut changed = false;
        for segment in document.segments() {
            let range = segment.range();
            if !range.intersects(&outer) {
                continue;
            }
            if range.start().0 < lo {
                lo = at_or_before(range.start().0);
                changed = true;
            }
            if range.end().0 > hi {
                hi = at_or_after(range.end().0);
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    let target = SampleRange::new(start, end).expect("長さがある");
    let before = SampleRange::new(lo, start).map_or(ContextSlot::Null, ContextSlot::Audio);
    let after = SampleRange::new(end, hi).map_or(ContextSlot::Null, ContextSlot::Audio);
    let window = RecognitionWindow::new(before, target, after).expect("接している");
    let outer = window.input_range();
    Ok(RecognitionPlan {
        window,
        chunks: document
            .chunks()
            .iter()
            .filter(|c| c.range.intersects(&outer))
            .map(|c| c.id)
            .collect(),
        segments: document
            .segments()
            .iter()
            .filter(|s| s.range().intersects(&outer))
            .map(|s| s.id())
            .collect(),
    })
}

/// 再認識で得た 1 つの Segment（時間は原本音声のサンプル位置）。
#[derive(Debug, Clone, PartialEq)]
pub struct RecognizedSegment {
    pub range: SampleRange,
    pub chars: Vec<TranscriptChar>,
    pub precision: TimePrecision,
    pub language: Option<String>,
}

/// 計画の Chunk・Segment がすべて文書にあるか。
fn check_plan(document: &TranscriptDocument, plan: &RecognitionPlan) -> DomainResult<()> {
    if let Some(id) = plan.chunks.iter().find(|id| document.chunk(**id).is_none()) {
        return fail(
            ErrorKind::UnknownChunk,
            tr!("domainRecognition.checkPlan", id = id),
        );
    }
    if let Some(id) = plan.segments.iter().find(|id| !document.contains(**id)) {
        return fail(
            ErrorKind::UnknownSegment,
            tr!("domainRecognition.checkPlan2", id = id),
        );
    }
    Ok(())
}

/// 発話の無い `range` に新しい Chunk と、`results` の発話を入れる（ADR-0002 I-26）。
///
/// 発話の無い所まで広がっていた Chunk は `range` で切り、発話の残らない切れ端は外す。発話は時刻順の
/// 位置に入れ、範囲に収まらないものは使わない。入れるものが無い・`range` に発話が掛かれば失敗する。
pub fn insert_chunk(
    document: &TranscriptDocument,
    range: SampleRange,
    results: Vec<RecognizedSegment>,
    ids: &mut dyn IdSource,
) -> DomainResult<(TranscriptDocument, Vec<SegmentId>)> {
    let segments = document.segments();
    if segments.iter().any(|s| s.range().intersects(&range)) {
        return fail(
            ErrorKind::InvalidRange,
            tr!("domainRecognition.insertChunkOverlap"),
        );
    }
    let cut = CutOut {
        segments: segments.to_vec(),
        removed: Vec::new(),
        sources: Vec::new(),
    };
    fill_chunk(document, range, cut, results, ids)
}

/// `range` の文字を抜いた本文。
struct CutOut {
    /// 残る発話（文書順）。`range` に掛かっていた発話は、前後の文字だけになっている。
    segments: Vec<Arc<Segment>>,
    /// 抜いた文字（文書順）。
    removed: Vec<TranscriptChar>,
    /// 文字を抜いた・範囲を縮めた発話。
    sources: Vec<Id16>,
}

/// 発話 `segment` の文字を、時刻で `range` の前・中・後ろに分ける位置（前の終わり、後ろの始まり）。
///
/// 時刻の無い文字は、すぐ前の文字と同じ側とみなす。ひとつも時刻が無ければ、長さの割合で見積もる。
/// 頭の文字の時刻は発話の始まりより早いことがあるので、発話の始まりより前にはしない。
fn cut_places(segment: &Segment, range: SampleRange) -> (usize, usize) {
    let own = segment.range();
    let chars = segment.chars();
    let first = chars
        .iter()
        .find_map(|c| c.alignment.map(|a| a.start.max(own.start())));
    let count = chars.len() as u64;
    let mut last = first;
    let times: Vec<SamplePosition> = chars
        .iter()
        .zip(0_u64..)
        .map(|(c, i)| match last {
            Some(at) => {
                let at = c.alignment.map_or(at, |a| a.start).max(own.start());
                last = Some(at);
                at
            }
            None => SamplePosition(own.start().0 + own.len() * (2 * i + 1) / (2 * count)),
        })
        .collect();
    let before = times
        .iter()
        .position(|at| *at >= range.start())
        .unwrap_or(times.len());
    let mut after = times
        .iter()
        .rposition(|at| *at < range.end())
        .map_or(0, |i| i + 1)
        .max(before);
    // 前の文の終わりの句読点を、後ろの発話の頭に残さない。
    if after > 0 {
        let is_word = |c: &TranscriptChar| c.text.chars().any(char::is_alphanumeric);
        after += chars[after..].iter().take_while(|c| !is_word(c)).count();
    }
    (before, after)
}

/// `range` を抜いた後の、発話 `own` の前と後ろに残る音の範囲。0.1 秒に満たない切れ端は残さない。
fn sides_left(
    own: SampleRange,
    range: SampleRange,
    rate: u64,
) -> (Option<SampleRange>, Option<SampleRange>) {
    let long = |side: &SampleRange| side.len() * 10 >= rate;
    (
        SampleRange::from_positions(own.start(), range.start()).filter(long),
        SampleRange::from_positions(range.end(), own.end()).filter(long),
    )
}

/// 発話 `segment` の文字のうち、`range` を抜いた後に残る前の終わりと、後ろの始まり。
/// 音の範囲が残らない側の文字は、抜く方に入れる。
fn kept_places(segment: &Segment, range: SampleRange, rate: u64) -> (usize, usize) {
    let (before, after) = cut_places(segment, range);
    let (left, right) = sides_left(segment.range(), range, rate);
    (
        if left.is_some() { before } else { 0 },
        right.map_or(segment.chars().len(), |_| after),
    )
}

/// 句読点を除いた文字と、その時刻。
struct TimedWord<'a> {
    /// 発話の何文字目か。
    index: usize,
    text: &'a str,
    /// 認識の出した時刻。
    raw: SamplePosition,
    /// 始まりと終わり。発話の始まりより前にはしない。
    start: SamplePosition,
    end: SamplePosition,
}

/// 1 つのまとまりで認識された文字は、頭の文字だけが時刻を持つ。時刻の無い文字は直前の文字と、頭から
/// 無ければ発話の始まりと同じとみなす。
fn timed_words(chars: &[TranscriptChar], own: SampleRange) -> Vec<TimedWord<'_>> {
    let mut last = (own.start(), own.start(), own.start());
    let mut words = Vec::new();
    for (index, c) in chars.iter().enumerate() {
        if let Some(a) = c.alignment {
            let start = a.start.max(own.start());
            last = (a.start, start, a.end.map_or(start, |end| end.max(start)));
        }
        if is_word(c) {
            let (raw, start, end) = last;
            words.push(TimedWord {
                index,
                text: &c.text,
                raw,
                start,
                end,
            });
        }
    }
    words
}

fn is_word(c: &TranscriptChar) -> bool {
    c.text.chars().any(char::is_alphanumeric)
}

/// `range` の頭で、範囲の中のものなのに時刻が少し早い文字を、範囲の始まりの時刻にする。
///
/// 認識の文字の時刻は声より早めで、前後の音も聞かせるので、範囲を発話の始まりに合わせると頭の文字の
/// 時刻が範囲の前になる。差し替える元の文字の頭と同じ並びになる所からを、範囲の中とみなす。元の文字と
/// 違えば、発話の始まりに合わせた範囲に限り、前に残る文字の終わりより後ろを中とみなす。
pub fn settle_head(
    document: &TranscriptDocument,
    range: SampleRange,
    results: &mut [RecognizedSegment],
) {
    results.sort_by_key(|r| (r.range.start(), r.range.end()));
    for result in results.iter_mut() {
        // 前の文字より戻った時刻（聞かせた音の先頭になることがある）は、前の文字と同じとみなす。
        let mut from = result.range.start();
        for c in &mut result.chars {
            if let Some(a) = c.alignment.as_mut() {
                a.start = a.start.max(from);
                a.end = a.end.map(|end| end.max(a.start));
                from = a.start;
            }
        }
    }
    let half = u64::from(document.sample_rate().hertz()) / 2;
    let start = range.start().0;
    // 範囲より前に始まる文字（聞かせた前の音の分）と、その後ろの文字。
    let mut early: Vec<(usize, usize)> = Vec::new();
    let mut near = 0;
    let mut words: Vec<&str> = Vec::new();
    let mut follow = 0;
    for (i, result) in results.iter().enumerate() {
        let mut at = result.range.start().0;
        for (j, c) in result.chars.iter().enumerate() {
            at = c.alignment.map_or(at, |a| a.start.0);
            if !is_word(c) {
                continue;
            }
            if at < start && follow == 0 {
                early.push((i, j));
                near += usize::from(at + half >= start);
            } else {
                follow += 1;
            }
            words.push(&c.text);
        }
    }
    let mut own: Vec<&str> = Vec::new();
    let mut kept: Option<&str> = None;
    let mut begins = false;
    for segment in document.segments() {
        let (chars, at) = (segment.chars(), segment.range());
        if !at.intersects(&range) {
            if at.end() <= range.start() {
                kept = chars.iter().rfind(|c| is_word(c)).map(|c| c.text.as_str());
            }
            continue;
        }
        let (from, to) = kept_places(segment, range, 2 * half);
        if let Some(c) = chars[..from].iter().rfind(|c| is_word(c)) {
            kept = Some(c.text.as_str());
        }
        begins |= at.start().0.abs_diff(start) <= half / 2;
        let inside = &chars[from..to.max(from)];
        own.extend(
            inside
                .iter()
                .filter(|c| is_word(c))
                .map(|c| c.text.as_str()),
        );
    }
    let count = early.len();
    let agreed = |n: &usize| {
        let same = words[count - n..].iter().zip(&own);
        same.take_while(|(a, b)| a == b).count()
    };
    // いちばん長く合う所。同じなら、時刻のとおりに近い方。
    let best = (0..=count)
        .filter(|n| agreed(n) >= *n)
        .max_by_key(|n| (agreed(n), std::cmp::Reverse(*n)))
        .unwrap_or(0);
    let taken = if agreed(&best) > 0 {
        best
    } else if begins {
        let last = words[..count].iter().rposition(|w| Some(*w) == kept);
        (count - last.map_or(0, |i| i + 1)).min(near)
    } else {
        0
    };
    for (i, j) in early.split_off(count - taken) {
        results[i].chars[j].alignment = Some(crate::CharAlignment {
            start: range.start(),
            end: None,
        });
    }
}

/// 範囲の前・中・後ろ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Side {
    Before,
    Inside,
    After,
}

impl Side {
    fn of(range: SampleRange, at: SamplePosition) -> Self {
        if at < range.start() {
            Self::Before
        } else if at < range.end() {
            Self::Inside
        } else {
            Self::After
        }
    }

    /// `at` を、この側の時刻にする。
    fn place(self, range: SampleRange, at: SamplePosition) -> SamplePosition {
        let (start, end) = (range.start().0, range.end().0);
        SamplePosition(match self {
            Self::Before => at.0.min(start.saturating_sub(1)),
            Self::Inside => at.0.clamp(start, end - 1),
            Self::After => at.0.max(end),
        })
    }
}

/// 聞かせた前後の分も含む `results` の文字を、今の本文と同じ並びの所では、本文の文字と同じ側に置く。
///
/// 認識し直すと文字の時刻は 1〜2 秒ずれることがあり（チャンネルごとに認識するときに多い）、時刻だけで
/// 分けると、本文に残る文字が範囲の中にもう一度出たり、抜いた文字が範囲の外とみなされて消えたりする。
/// 本文の 1 文字は 1 か所だけに合わせ、合わない文字は、前後の合う文字と食い違わない限り時刻のまま。
/// 頭の文字が本文の発話の頭と合えば、その発話の始まりより前へは広げない。
pub fn place_by_text(
    document: &TranscriptDocument,
    range: SampleRange,
    results: &mut [RecognizedSegment],
) {
    let second = u64::from(document.sample_rate().hertz());
    let edges = [range.start(), range.end()];
    let close = |w: &TimedWord, seconds: u64| {
        let from = |at: SamplePosition| at.0.abs_diff(w.raw.0).min(at.0.abs_diff(w.start.0));
        edges.iter().any(|at| from(*at) <= seconds * second)
    };
    let mut written: Vec<(TimedWord, Side)> = Vec::new();
    // 発話の頭の文字（`written` の何番目か）と、発話の始まり。
    let mut heads: Vec<(usize, SamplePosition)> = Vec::new();
    for segment in document.segments() {
        let own = segment.range();
        let (before, after) = if own.end() <= range.start() {
            (usize::MAX, usize::MAX)
        } else if own.start() >= range.end() {
            (0, 0)
        } else {
            kept_places(segment, range, second)
        };
        let words = timed_words(segment.chars(), own);
        if words.first().is_some_and(|w| close(w, 7)) {
            heads.push((written.len(), own.start()));
        }
        let words = words.into_iter();
        written.extend(words.filter(|w| close(w, 7)).map(|w| {
            let side = match w.index {
                i if i < before => Side::Before,
                i if i < after => Side::Inside,
                _ => Side::After,
            };
            (w, side)
        }));
    }
    let mut runs: Vec<(usize, TextRun)> = Vec::new();
    for (i, result) in results.iter().enumerate() {
        if result.chars.iter().any(|c| c.alignment.is_some()) {
            let mut heard = timed_words(&result.chars, result.range);
            heard.retain(|w| close(w, 4));
            runs.extend(
                text_runs(&heard, &written, second)
                    .into_iter()
                    .map(|r| (i, r)),
            );
        }
    }
    runs.sort_by_key(|(_, r)| (std::cmp::Reverse(r.pairs.len()), r.apart));
    let mut used = vec![false; written.len()];
    let mut sides: Vec<Vec<Option<Side>>> =
        results.iter().map(|r| vec![None; r.chars.len()]).collect();
    for (i, run) in runs {
        if run.pairs.iter().any(|(_, w)| used[*w]) {
            continue;
        }
        let result = &mut results[i];
        let head = result.chars.iter().position(is_word);
        for (index, w) in run.pairs {
            used[w] = true;
            if let Some((_, start)) = heads.iter().find(|h| h.0 == w && head == Some(index)) {
                let later = result.range.start().max(*start);
                result.range =
                    SampleRange::from_positions(later, result.range.end()).unwrap_or(result.range);
            }
            sides[i][index] = Some(written[w].1);
        }
    }
    for (result, sides) in results.iter_mut().zip(sides) {
        move_to_sides(result, &sides, range);
    }
}

/// `sides` の決まった文字と、それと食い違う文字の時刻を直す。
fn move_to_sides(result: &mut RecognizedSegment, sides: &[Option<Side>], range: SampleRange) {
    if sides.iter().all(Option::is_none) {
        return;
    }
    // 後ろにある決まった文字のうち、いちばん前の側。
    let mut ahead = vec![Side::After; sides.len()];
    let mut limit = Side::After;
    for (at, side) in ahead.iter_mut().zip(sides).rev() {
        limit = side.map_or(limit, |s| s.min(limit));
        *at = limit;
    }
    let mut behind = Side::Before;
    let mut time = result.range.start();
    let mut last = Side::of(range, time);
    for ((c, side), ahead) in result.chars.iter_mut().zip(sides).zip(ahead) {
        behind = side.map_or(behind, |s| s.max(behind));
        time = c.alignment.map_or(time, |a| a.start);
        let by_time = Side::of(range, time);
        let wanted = if is_word(c) {
            side.unwrap_or_else(|| by_time.max(behind).min(ahead.max(behind)))
        } else {
            last // 句読点は前の文字と同じ側。
        };
        if wanted != by_time {
            time = wanted.place(range, time);
            c.alignment = Some(crate::CharAlignment {
                start: time,
                end: None,
            });
        }
        last = wanted;
    }
}

/// 認識した文字（発話の何文字目か）と本文の文字（`written` の何番目か）が、続けて同じ所。
struct TextRun {
    pairs: Vec<(usize, usize)>,
    /// 時刻のずれの平均。
    apart: u64,
}

/// `heard` と `written` を並びの順に合わせ、3 文字以上（時刻が近ければ 2 文字以上）続けて同じ所を返す。
fn text_runs(heard: &[TimedWord], written: &[(TimedWord, Side)], second: u64) -> Vec<TextRun> {
    let apart = |a: &TimedWord, b: &TimedWord| {
        let raw = a.raw.0.abs_diff(b.raw.0);
        raw.min(a.start.0.abs_diff(b.start.0))
            .min(a.raw.0.abs_diff(b.start.0))
    };
    let limit = second * 5 / 2;
    let width = written.len() + 1;
    // 続けて合うほど高い。同じなら時刻の近い方。`ends` はその組で終わる点、`best` はそこまでの最高点。
    let mut best = vec![0_i64; (heard.len() + 1) * width];
    let mut ends: Vec<Option<i64>> = vec![None; best.len()];
    for (i, h) in heard.iter().enumerate() {
        for (j, (w, _)) in written.iter().enumerate() {
            let at = (i + 1) * width + j + 1;
            let previous = i * width + j;
            let gap = apart(h, w);
            if h.text == w.text && gap <= limit {
                let off = i64::try_from(gap * 100 / limit).unwrap_or(100);
                let run = ends[previous].map_or(i64::MIN, |score| score + 300);
                ends[at] = Some(run.max(best[previous]) - off);
            }
            let skipped = best[at - 1].max(best[at - width]);
            best[at] = skipped.max(ends[at].unwrap_or(0));
        }
    }
    let mut runs = Vec::new();
    let (mut i, mut j) = (heard.len(), written.len());
    while i > 0 && j > 0 {
        let at = i * width + j;
        if best[at] == best[at - 1] {
            j -= 1;
        } else if best[at] == best[at - width] {
            i -= 1;
        } else {
            // ここで終わる続きを、頭までたどる。
            let mut pairs = Vec::new();
            let mut total = 0;
            loop {
                let (h, w) = (&heard[i - 1], &written[j - 1].0);
                pairs.push((h.index, j - 1));
                total += apart(h, w);
                i -= 1;
                j -= 1;
                let previous = i * width + j;
                match ends[previous] {
                    Some(score) if score + 300 >= best[previous] => {}
                    _ => break,
                }
            }
            let apart = total / pairs.len() as u64;
            if pairs.len() >= 3 || (pairs.len() == 2 && apart <= second * 3 / 5) {
                runs.push(TextRun { pairs, apart });
            }
        }
    }
    runs
}

/// 範囲の端で音が切れたために、範囲のすぐ外の文字がもう一度出たものを `results` から除く。
///
/// 外の文字の続きと同じ並びで、どの文字も端から 0.2 秒の内か、外の同じ文字と 0.4 秒の内にあるもの
/// だけを除く。
pub fn without_repeats(
    document: &TranscriptDocument,
    range: SampleRange,
    mut results: Vec<RecognizedSegment>,
) -> Vec<RecognizedSegment> {
    type Word<'a> = TimedWord<'a>;
    let rate = u64::from(document.sample_rate().hertz());
    let edge = rate / 5;
    // 切れ端が残らず、全部が抜かれる発話は、外の発話ではない。
    let stays = |s: &Segment, left: bool| {
        let (before, after) = sides_left(s.range(), range, rate);
        !s.range().intersects(&range) || if left { before } else { after }.is_some()
    };
    let close_to = |a: SamplePosition, b: SamplePosition| a.0.abs_diff(b.0) <= edge;
    let near = |w: &Word, at: SamplePosition| close_to(at.clamp(w.start, w.end), at);
    // どちらも端に近い順。端をまたいで同じ並びが 2 度続く、最も長い文字数を返す。
    // `touches`: 外の発話そのものが端に接している（頭の文字の時刻は、発話の始まりより遅いことがある）。
    let repeated = |inside: &[Word], outside: &[Word], at, touches: bool| {
        if !touches && !outside.first().is_some_and(|c| near(c, at)) {
            return 0;
        }
        let same = |inside: &Word, outside: &Word| {
            let apart = (inside.raw.0.abs_diff(outside.raw.0))
                .min(inside.start.0.abs_diff(outside.start.0));
            inside.text == outside.text && (near(inside, at) || apart <= 2 * edge)
        };
        (1..=inside.len().min(outside.len()))
            .rev()
            .find(|n| {
                let turned = inside[..*n].iter().rev();
                turned.zip(outside).all(|(a, b)| same(a, b))
            })
            .unwrap_or(0)
    };
    results.sort_by_key(|r| (r.range.start(), r.range.end()));
    let after = document
        .segments()
        .iter()
        .filter(|s| s.range().end() > range.end() && stays(s, false))
        .min_by_key(|s| s.range().start());
    if let (Some(after), Some(last)) = (after, results.last_mut()) {
        // 範囲に掛からない発話は、頭の文字の時刻が範囲の中でも、全部が外の文字。
        let from = if after.range().intersects(&range) {
            kept_places(after, range, rate).1
        } else {
            0
        };
        let outside = timed_words(&after.chars()[from..], after.range());
        let mut inside = timed_words(&last.chars, last.range);
        inside.reverse();
        let touches = close_to(after.range().start(), range.end());
        let mut drop = repeated(&inside, &outside, range.end(), touches);
        while drop > 0 {
            drop -= usize::from(last.chars.pop().is_some_and(|c| is_word(&c)));
        }
    }
    let before = document
        .segments()
        .iter()
        .rfind(|s| s.range().start() < range.start() && stays(s, true));
    if let (Some(before), Some(first)) = (before, results.first_mut()) {
        let to = if before.range().intersects(&range) {
            kept_places(before, range, rate).0
        } else {
            before.chars().len()
        };
        let mut outside = timed_words(&before.chars()[..to], before.range());
        outside.reverse();
        let inside = timed_words(&first.chars, first.range);
        let touches = close_to(before.range().end(), range.start());
        let mut drop = repeated(&inside, &outside, range.start(), touches);
        while drop > 0 {
            drop -= usize::from(is_word(&first.chars.remove(0)));
        }
    }
    results.retain(|r| r.chars.iter().any(is_word));
    results
}

/// 本文から `range` の文字を抜く。`range` に掛かる発話は、前後に残る文字だけにする。
fn cut_out(
    document: &TranscriptDocument,
    range: SampleRange,
    fresh: &mut dyn FnMut() -> Id16,
) -> DomainResult<CutOut> {
    let mut cut = CutOut {
        segments: Vec::new(),
        removed: Vec::new(),
        sources: Vec::new(),
    };
    let mut rest = Vec::new();
    let rate = u64::from(document.sample_rate().hertz());
    for segment in document.segments() {
        let own = segment.range();
        if !own.intersects(&range) {
            cut.segments.push(Arc::clone(segment));
            continue;
        }
        cut.sources.push(segment.id().0);
        let (left, right) = sides_left(own, range, rate);
        let (from, to) = kept_places(segment, range, rate);
        let chars = segment.chars();
        cut.removed.extend_from_slice(&chars[from..to]);
        if from == 0 && to > 0 && segment.marks().paragraph {
            let first = cut.removed.len() - to;
            cut.removed[first].paragraph = true;
        }
        let part = |id, range, chars: &[TranscriptChar]| {
            let marks = segment.marks().clone();
            Segment::new(
                id,
                range,
                chars.to_vec(),
                segment.precision(),
                segment.language().map(str::to_owned),
            )
            .map(|s| {
                let paragraph = s.marks().paragraph;
                s.mark_edited(segment.is_edited())
                    .with_marks(crate::SegmentMarks { paragraph, ..marks })
            })
        };
        let keeps_left = from > 0;
        if let Some(left) = left.filter(|_| keeps_left) {
            let kept = part(segment.id(), left, &chars[..from])?;
            let marks = segment.marks().clone();
            cut.segments.push(Arc::new(kept.with_marks(marks)));
        }
        if let Some(right) = right.filter(|_| to < chars.len()) {
            // 見出し・メモは前に残る側だけが持つ。
            let id = if keeps_left {
                SegmentId(fresh())
            } else {
                segment.id()
            };
            let mut kept = part(id, right, &chars[to..])?;
            if keeps_left {
                let marks = kept.marks().clone();
                kept = kept.with_marks(crate::SegmentMarks {
                    heading: None,
                    note: None,
                    ..marks
                });
            }
            rest.push(Arc::new(kept));
        }
    }
    for segment in rest {
        let at = cut
            .segments
            .iter()
            .position(|s| s.range().start() > segment.range().start())
            .unwrap_or(cut.segments.len());
        cut.segments.insert(at, segment);
    }
    Ok(cut)
}

/// [`recut_chunk`] の結果。
#[derive(Debug)]
pub struct Recut {
    pub document: TranscriptDocument,
    /// 新しい Chunk の発話。
    pub created: Vec<SegmentId>,
    /// 差し替えた文字の話者（どれも同じなら）。
    pub speaker: Option<SpeakerId>,
}

/// `range` をちょうど 1 つの Chunk にし、その中の文字を `results` に差し替える（ADR-0002 I-28）。
///
/// `range` に掛かっていた発話・Chunk は、外に残る文字だけにする。文字の無い所も含められる。
/// 差し替える文字の話者がひとりなら、話者の無い結果に引き継ぐ。段落の始まりは同じ文字へ移す。
pub fn recut_chunk(
    document: &TranscriptDocument,
    range: SampleRange,
    mut results: Vec<RecognizedSegment>,
    carry: impl FnOnce(&[TranscriptChar], &mut [RecognizedSegment]),
    ids: &mut dyn IdSource,
) -> DomainResult<Recut> {
    let mut reserved: Vec<Id16> = Vec::new();
    let cut = cut_out(document, range, &mut || {
        let id = ids.new_id(&|id| document.is_id_taken(id) || reserved.contains(&id));
        reserved.push(id);
        id
    })?;
    let mut speakers = cut.removed.iter().map(|c| c.speaker);
    let speaker = speakers
        .next()
        .flatten()
        .filter(|first| speakers.all(|s| s == Some(*first)));
    results.sort_by_key(|r| (r.range.start(), r.range.end()));
    carry(&cut.removed, &mut results);
    let (document, created) = fill_chunk(document, range, cut, results, ids)?;
    Ok(Recut {
        document,
        created,
        speaker,
    })
}

/// 時刻が `range` の中の文字を消す（音声は残す, ADR-0002 I-28）。
pub fn clear_range(
    document: &TranscriptDocument,
    range: SampleRange,
    ids: &mut dyn IdSource,
) -> DomainResult<TranscriptDocument> {
    let mut reserved: Vec<Id16> = Vec::new();
    let cut = cut_out(document, range, &mut || {
        let id = ids.new_id(&|id| document.is_id_taken(id) || reserved.contains(&id));
        reserved.push(id);
        id
    })?;
    if cut.removed.is_empty() {
        return fail(
            ErrorKind::InvalidRange,
            tr!("domainRecognition.clearRangeEmpty"),
        );
    }
    // 消した所が段落の頭なら、次に残る発話を段落の頭にする。
    let mut segments = cut.segments;
    let mut starts = false;
    for old in document.segments() {
        starts |= old.marks().paragraph;
        let Some(kept) = segments.iter_mut().find(|s| s.id() == old.id()) else {
            continue;
        };
        if starts && !kept.marks().paragraph {
            let marks = crate::SegmentMarks {
                paragraph: true,
                ..kept.marks().clone()
            };
            *kept = Arc::new(kept.as_ref().clone().with_marks(marks));
        }
        starts = false;
    }
    document.with_segments(segments)
}

/// 発話の無い `range`（`cut` で抜いた後）に、新しい Chunk と `results` の発話を入れる。
fn fill_chunk(
    document: &TranscriptDocument,
    range: SampleRange,
    cut: CutOut,
    results: Vec<RecognizedSegment>,
    ids: &mut dyn IdSource,
) -> DomainResult<(TranscriptDocument, Vec<SegmentId>)> {
    let CutOut {
        segments, sources, ..
    } = cut;
    let mut reserved: Vec<Id16> = Vec::new();
    let mut fresh = |ids: &mut dyn IdSource| {
        let id = ids.new_id(&|id| {
            document.is_id_taken(id)
                || reserved.contains(&id)
                || segments.iter().any(|s| s.id().0 == id)
        });
        reserved.push(id);
        id
    };
    let mut results = results;
    results.sort_by_key(|r| (r.range.start(), r.range.end()));
    let mut added = Vec::new();
    for result in results {
        let clamp = |p: SamplePosition| p.0.clamp(range.start().0, range.end().0);
        let Some(own) = SampleRange::new(clamp(result.range.start()), clamp(result.range.end()))
        else {
            continue;
        };
        let id = SegmentId(fresh(ids));
        let segment = Segment::new(id, own, result.chars, result.precision, result.language)?;
        added.push(Arc::new(segment));
    }
    if added.is_empty() {
        return fail(
            ErrorKind::SegmentEmpty,
            tr!("domainRecognition.insertChunkEmpty"),
        );
    }

    let mut chunks = Vec::new();
    let mut lineage = document.lineage().to_vec();
    for chunk in document.chunks() {
        if !chunk.range.intersects(&range) {
            chunks.push(*chunk);
            continue;
        }
        let mut left_over = Vec::new();
        let sides = [
            SampleRange::from_positions(chunk.range.start(), range.start()),
            SampleRange::from_positions(range.end(), chunk.range.end()),
        ];
        for side in sides.into_iter().flatten() {
            if segments.iter().any(|s| s.range().intersects(&side)) {
                let id = fresh(ids);
                left_over.push(id);
                chunks.push(Chunk {
                    id: ChunkId(id),
                    range: side,
                });
            }
        }
        lineage.push(Arc::new(LineageRecord {
            kind: LineageKind::SegmentSplit,
            source_ids: vec![chunk.id.0],
            result_ids: left_over,
        }));
    }
    let id = fresh(ids);
    chunks.push(Chunk {
        id: ChunkId(id),
        range,
    });
    let new: Vec<SegmentId> = added.iter().map(|s| s.id()).collect();

    let at = segments
        .iter()
        .position(|s| s.range().start() >= range.end())
        .unwrap_or(segments.len());
    let mut all = segments;
    all.splice(at..at, added);
    // 元になったものが無いことで、ここで作ったものと分かる（`created_ids`）。
    lineage.push(Arc::new(LineageRecord {
        kind: LineageKind::ReRecognition,
        source_ids: sources,
        result_ids: std::iter::once(id).chain(new.iter().map(|s| s.0)).collect(),
    }));
    Ok((document.with_parts(chunks, all, lineage)?, new))
}

/// 利用者が発話の無い所に作った Chunk・発話（[`insert_chunk`]）と、それだけから分けた・つなげたもの。
pub fn created_ids(document: &TranscriptDocument) -> HashSet<Id16> {
    let mut created = HashSet::new();
    for record in document.lineage() {
        let from_created = if record.source_ids.is_empty() {
            record.kind == LineageKind::ReRecognition
        } else {
            record.source_ids.iter().all(|id| created.contains(id))
        };
        if from_created {
            created.extend(record.result_ids.iter().copied());
        }
    }
    created
}

/// 再認識の結果で計画の Chunk・Segment を一括で置き換える（16.18.3, 7章）。
///
/// 結果の時間はコンテキストの範囲に収める（外れて長さが無くなるものは使わない）。
/// 計画の Chunk・Segment が文書に無ければ何も変えずに失敗する。
pub fn apply_recognition(
    document: &TranscriptDocument,
    plan: &RecognitionPlan,
    results: Vec<RecognizedSegment>,
    ids: &mut dyn IdSource,
) -> DomainResult<TranscriptDocument> {
    check_plan(document, plan)?;
    let outer = plan.window.input_range();
    let mut reserved: Vec<Id16> = Vec::new();
    let mut fresh = |ids: &mut dyn IdSource| {
        let id = ids.new_id(&|id| document.is_id_taken(id) || reserved.contains(&id));
        reserved.push(id);
        id
    };

    // Chunk: 前・対象・後（音声の無い側は作らない）。
    let mut new_chunks = Vec::new();
    for slot in [
        plan.window.before(),
        ContextSlot::Audio(plan.window.target()),
        plan.window.after(),
    ] {
        if let ContextSlot::Audio(range) = slot {
            new_chunks.push(Chunk {
                id: ChunkId(fresh(ids)),
                range,
            });
        }
    }
    let mut new_segments = Vec::new();
    let mut results = results;
    results.sort_by_key(|r| (r.range.start(), r.range.end()));
    for result in results {
        let clamp = |p: SamplePosition| p.0.clamp(outer.start().0, outer.end().0);
        let Some(range) = SampleRange::new(clamp(result.range.start()), clamp(result.range.end()))
        else {
            continue;
        };
        let segment = Segment::new(
            SegmentId(fresh(ids)),
            range,
            result.chars,
            result.precision,
            result.language,
        )?;
        new_segments.push(Arc::new(segment));
    }

    let replaced: Vec<&Arc<Segment>> = document
        .segments()
        .iter()
        .filter(|s| plan.segments.contains(&s.id()))
        .collect();
    let insert_at = document
        .segments()
        .iter()
        .position(|s| plan.segments.contains(&s.id()))
        .unwrap_or_else(|| {
            document
                .segments()
                .iter()
                .position(|s| s.range().start() >= outer.end())
                .unwrap_or(document.segments().len())
        });
    let mut segments: Vec<Arc<Segment>> = Vec::new();
    for (i, segment) in document.segments().iter().enumerate() {
        if i == insert_at {
            segments.extend(new_segments.iter().cloned());
        }
        if !plan.segments.contains(&segment.id()) {
            segments.push(Arc::clone(segment));
        }
    }
    if insert_at >= document.segments().len() {
        segments.extend(new_segments.iter().cloned());
    }
    let mut chunks: Vec<Chunk> = document
        .chunks()
        .iter()
        .filter(|c| !plan.chunks.contains(&c.id))
        .copied()
        .collect();
    chunks.extend(new_chunks.iter().copied());

    let mut lineage = document.lineage().to_vec();
    lineage.push(Arc::new(LineageRecord {
        kind: LineageKind::ReRecognition,
        source_ids: plan
            .chunks
            .iter()
            .map(|c| c.0)
            .chain(replaced.iter().map(|s| s.id().0))
            .collect(),
        result_ids: new_chunks
            .iter()
            .map(|c| c.id.0)
            .chain(new_segments.iter().map(|s| s.id().0))
            .collect(),
    }));
    document.with_parts(chunks, segments, lineage)
}
