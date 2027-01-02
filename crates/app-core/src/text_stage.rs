//! 確定後の自動置き換えと提案（基本仕様 16.37.2, ADR-0007）。
//!
//! ASR ライブラリは確定（Final）の後に、正文（`NORMALIZED`）と文脈補正（`CORRECTION`）を
//! 別のイベントで届ける。どの確定のものかは、確定と同じ `t0_unix` / `t1_unix`（同じストリーム）で分かる。
//!
//! - 利用者が編集していない Segment で、本文が機械の出した文のままなら置き換える（1 回 = 1 Undo 単位）。
//!   変わらない文字の時刻と話者は残す。
//! - 編集済み・本文が変わっている Segment、採用されていない補正、同音語の候補は提案にする。
//!   提案は本文の変化に追従して位置を求め直し、求められなくなったら出さない。
//! - 再認識の対象（ロック中）の Segment には何もしない。再認識の結果への分は、再認識の完了まで
//!   預けて一緒に反映する（[`crate::rerecognition`]）。
//! - 提案は文書に保存しない（開き直すと消える）。

use messages::tr;
use std::collections::HashMap;

use asr_adapter::{AsrEvent, EventKind};
use contract::{AutoReplaced, AutoReplacedKind, CoreEvent, SuggestionKind, SuggestionView};
use domain::{Segment, SegmentId, TranscriptChar, text};
use editing::DocumentChange;

use crate::core::Core;
use crate::projector::Overlay;
use crate::text_match::unchanged;

/// 確定を指すキー（ストリーム番号・チャンネル・確定の時刻）。別のチャンネルの発話は時刻が同じことがある。
pub(crate) type FinalKey = (u64, i32, u64, u64);

pub(crate) fn key(event: &AsrEvent) -> FinalKey {
    (
        event.stream,
        event.channel,
        event.t0_unix.to_bits(),
        event.t1_unix.to_bits(),
    )
}

#[derive(Debug, Clone)]
struct Pending {
    id: String,
    /// 同じ箇所の候補（適用・取り下げで一緒に消す）。
    group: u64,
    kind: SuggestionKind,
    /// 提案を作ったときの本文と、その上の範囲（書記素）。
    reference: String,
    from: usize,
    to: usize,
    replacement: String,
}

#[derive(Debug, Clone, Default)]
struct SegmentText {
    /// 機械が最後に出した文（これと本文が同じなら置き換えてよい）。
    machine: String,
    auto: Option<AutoReplaced>,
    pending: Vec<Pending>,
}

/// 確定後の文の段の状態（Core が持つ）。
#[derive(Debug, Default)]
pub struct TextStage {
    finals: HashMap<FinalKey, SegmentId>,
    segments: HashMap<SegmentId, SegmentText>,
    next_id: u64,
}

impl TextStage {
    /// 別の文書になった。
    pub(crate) fn clear(&mut self) {
        self.finals.clear();
        self.segments.clear();
    }

    /// Whether this normalized/correction event still has a corresponding Final target.
    pub(crate) fn has_final(&self, event: &AsrEvent) -> bool {
        self.finals.contains_key(&key(event))
    }

    /// 確定を Segment にした。
    pub(crate) fn record_final(&mut self, event: &AsrEvent, segment: SegmentId, body: &str) {
        self.finals.insert(key(event), segment);
        self.segments.insert(
            segment,
            SegmentText {
                machine: body.to_owned(),
                ..SegmentText::default()
            },
        );
    }

    fn has_suggestions(&self, segment: SegmentId) -> bool {
        self.segments
            .get(&segment)
            .is_some_and(|entry| !entry.pending.is_empty())
    }

    fn next(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    fn add(&mut self, segment: SegmentId, kind: SuggestionKind, reference: &str, change: Diff) {
        let group = self.next();
        self.add_in_group(segment, group, kind, reference, change);
    }

    fn add_in_group(
        &mut self,
        segment: SegmentId,
        group: u64,
        kind: SuggestionKind,
        reference: &str,
        change: Diff,
    ) {
        let id = format!("sg-{}", self.next());
        let entry = self.segments.entry(segment).or_default();
        // 同じ箇所・同じ文の提案は重ねない。
        if entry.pending.iter().any(|p| {
            p.kind == kind
                && p.reference == reference
                && p.from == change.from
                && p.to == change.to
                && p.replacement == change.replacement
        }) {
            return;
        }
        entry.pending.push(Pending {
            id,
            group,
            kind,
            reference: reference.to_owned(),
            from: change.from,
            to: change.to,
            replacement: change.replacement,
        });
    }

    /// 提案の今の本文での範囲（書記素）。
    fn locate(
        &self,
        segment: SegmentId,
        id: &str,
        current: &str,
    ) -> Option<(usize, usize, Pending)> {
        let pending = self
            .segments
            .get(&segment)?
            .pending
            .iter()
            .find(|p| p.id == id)?;
        let (from, to) = resolve(pending, current)?;
        Some((from, to, pending.clone()))
    }

    fn remove_group(&mut self, segment: SegmentId, group: u64) {
        if let Some(entry) = self.segments.get_mut(&segment) {
            entry.pending.retain(|p| p.group != group);
        }
    }

    /// 発話の射影に重ねる、自動置き換えの印と提案。
    pub(crate) fn overlay(&self, segment: &Segment) -> Overlay {
        // 印・提案の無い発話がほとんど。何も無ければ発話ごとに調べない（GPT-REV-005）。
        if self.segments.is_empty() {
            return Overlay::default();
        }
        let Some(entry) = self.segments.get(&segment.id()) else {
            return Overlay::default();
        };
        if entry.auto.is_none() && entry.pending.is_empty() {
            return Overlay::default();
        }
        let current = segment.text();
        Overlay {
            locked: false,
            // 印は、置き換えた文のままで利用者が編集していない間だけ出す（U1）。
            auto_replaced: (!segment.is_edited() && current == entry.machine)
                .then(|| entry.auto.clone())
                .flatten(),
            suggestions: entry
                .pending
                .iter()
                .filter_map(|p| {
                    let (from, to) = resolve(p, current)?;
                    let graphemes = text::graphemes(current);
                    // 今の本文と同じになる提案は出さない。
                    if graphemes[from..to].concat() == p.replacement {
                        return None;
                    }
                    Some(SuggestionView {
                        id: p.id.clone(),
                        kind: p.kind,
                        from: u32::try_from(from).ok()?,
                        to: u32::try_from(to).ok()?,
                        replacement: p.replacement.clone(),
                    })
                })
                .collect(),
        }
    }
}

/// 書記素の上の 1 か所の書き換え（`from..to` を `replacement` に）。
#[derive(Debug, Clone, PartialEq, Eq)]
struct Diff {
    from: usize,
    to: usize,
    replacement: String,
}

/// `before` を `after` にする最小の 1 か所（共通の先頭・末尾を除く）。同じなら `None`。
fn diff(before: &str, after: &str) -> Option<Diff> {
    if before == after {
        return None;
    }
    let a = text::graphemes(before);
    let b = text::graphemes(after);
    let prefix = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let max_suffix = a.len().min(b.len()) - prefix;
    let suffix = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(max_suffix)
        .take_while(|(x, y)| x == y)
        .count();
    Some(Diff {
        from: prefix,
        to: a.len() - suffix,
        replacement: b[prefix..b.len() - suffix].concat(),
    })
}

/// `chars` の文を `replacement` に替える。変わらない文字の時刻と話者は保ち、
/// 新しい文字は時刻なし・前の文字（文頭なら後ろの文字）の話者にする。
/// 段落の始まりは、その文字が替わっても替わった所の先頭に残す。
pub(crate) fn rewritten(chars: &[TranscriptChar], replacement: &str) -> Vec<TranscriptChar> {
    let graphemes = text::graphemes(replacement);
    let kept = unchanged(chars, &graphemes, |c, g| c.text == **g);
    let mut speaker = kept
        .iter()
        .flatten()
        .next()
        .or(Some(&0))
        .and_then(|&at| chars.get(at)?.speaker);
    let mut out: Vec<TranscriptChar> = graphemes
        .into_iter()
        .zip(&kept)
        .map(|(grapheme, at)| {
            if let Some(c) = at.and_then(|at| chars.get(at)) {
                speaker = c.speaker;
                return c.clone();
            }
            TranscriptChar::new(grapheme).with_speaker(speaker)
        })
        .collect();
    let starts = (0..chars.len()).filter(|&i| chars[i].paragraph);
    for at in moved_starts(starts, &kept) {
        out[at].paragraph = true;
    }
    out
}

/// 前の本文の段落の始まり `starts` が、`kept`（[`unchanged`] の対応）の先のどこに当たるか。
/// 始まりの文字が残っていればその文字、替わっていれば、その前の残っている文字の次。
/// どちらも無ければ場所を決められないので含めない。
pub(crate) fn moved_starts(
    starts: impl Iterator<Item = usize>,
    kept: &[Option<usize>],
) -> Vec<usize> {
    starts
        .filter_map(|start| {
            kept.iter()
                .position(|at| *at == Some(start))
                .or_else(|| {
                    let before = kept
                        .iter()
                        .rposition(|at| at.is_some_and(|at| at < start))?;
                    Some(before + 1)
                })
                .filter(|at| *at < kept.len())
        })
        .collect()
}

/// 提案の範囲を今の本文の上で求める。作ったときの本文と同じなら同じ位置。
/// 違えば、前の部分が同じならそのまま、そうでなければ対象の文字列が 1 か所だけある場所。
fn resolve(pending: &Pending, current: &str) -> Option<(usize, usize)> {
    let reference = text::graphemes(&pending.reference);
    let now = text::graphemes(current);
    let target = &reference[pending.from..pending.to];
    let fits = |at: usize| now.get(at..at + target.len()) == Some(target);
    if now.get(..pending.from) == Some(&reference[..pending.from]) && fits(pending.from) {
        return Some((pending.from, pending.from + target.len()));
    }
    if target.is_empty() {
        return None;
    }
    let mut found = (0..=now.len().saturating_sub(target.len())).filter(|&at| fits(at));
    match (found.next(), found.next()) {
        (Some(at), None) => Some((at, at + target.len())),
        _ => None,
    }
}

/// 同音語の選択肢（`correction_options` の `choices`）。`at` / `len` は文字（Unicode スカラー値）の数。
fn homophone_choices(event: &AsrEvent, normalized: &str) -> Vec<(Diff, Vec<String>)> {
    let Some(options) = &event.correction_options else {
        return Vec::new();
    };
    let Ok(json) = serde_json::from_str::<serde_json::Value>(options) else {
        return Vec::new();
    };
    let Some(choices) = json.get("choices").and_then(|c| c.as_array()) else {
        return Vec::new();
    };
    let chars: Vec<char> = normalized.chars().collect();
    let mut out = Vec::new();
    for choice in choices {
        let (Some(at), Some(len)) = (
            choice.get("at").and_then(serde_json::Value::as_u64),
            choice.get("len").and_then(serde_json::Value::as_u64),
        ) else {
            continue;
        };
        let (Ok(at), Ok(len)) = (usize::try_from(at), usize::try_from(len)) else {
            continue;
        };
        if at.checked_add(len).is_none_or(|end| end > chars.len()) {
            continue;
        }
        // 文字の位置を書記素の位置へ（書記素の境界に合わなければ使わない）。
        let head: String = chars[..at].iter().collect();
        let span: String = chars[at..at + len].iter().collect();
        let from = text::graphemes(&head).len();
        let to = from + text::graphemes(&span).len();
        if text::graphemes(normalized)[from..to].concat() != span {
            continue;
        }
        let texts: Vec<String> = choice
            .get("options")
            .and_then(|o| o.as_array())
            .into_iter()
            .flatten()
            .filter_map(|o| o.get("text").and_then(|t| t.as_str()))
            .filter(|t| *t != span)
            .map(str::to_owned)
            .collect();
        if !texts.is_empty() {
            out.push((
                Diff {
                    from,
                    to,
                    replacement: String::new(),
                },
                texts,
            ));
        }
    }
    out
}

/// 補正の選択肢（`correction_options` = `[{text, prob}]`）。無ければ `text` だけ。
fn correction_texts(event: &AsrEvent) -> Vec<String> {
    let parsed: Option<Vec<String>> = event.correction_options.as_deref().and_then(|o| {
        let json: serde_json::Value = serde_json::from_str(o).ok()?;
        Some(
            json.as_array()?
                .iter()
                .filter_map(|v| v.get("text").and_then(|t| t.as_str()).map(str::to_owned))
                .collect(),
        )
    });
    match parsed {
        Some(list) if !list.is_empty() => list,
        _ => vec![event.text.clone()],
    }
}

pub(crate) fn clean(text: &str) -> String {
    text.chars()
        .filter(|c| !text::is_line_break(*c))
        .collect::<String>()
        .trim()
        .to_owned()
}

impl Core {
    /// 正文化・補正のイベントを反映する。
    #[allow(clippy::too_many_lines)] // 正文・採用された補正・提案の 3 つを 1 か所で判断する
    pub(crate) fn apply_text_event(&mut self, event: &AsrEvent) -> Vec<CoreEvent> {
        if let Some(rerecognition) = &mut self.recognition.rerecognition
            && rerecognition.keep_text_event(event)
        {
            return Vec::new();
        }
        if self.recognition.text.keep_text_event(event) {
            return Vec::new();
        }
        let Some(&segment_id) = self.text_stage.finals.get(&key(event)) else {
            return Vec::new();
        };
        let Some(segment) = self.document().segment(segment_id) else {
            return Vec::new();
        };
        let locked = self
            .view()
            .segments
            .iter()
            .any(|s| s.locked && s.id.0 == segment_id.to_string());
        if locked {
            return Vec::new();
        }
        let current = segment.text().to_owned();
        let edited = segment.is_edited();
        let machine = self
            .text_stage
            .segments
            .get(&segment_id)
            .map(|e| e.machine.clone())
            .unwrap_or_default();
        let replaceable = !edited && current == machine;

        match event.kind {
            EventKind::Normalized => {
                let normalized = clean(&event.text);
                let had_suggestions = self.text_stage.has_suggestions(segment_id);
                // 出し直し（補正の後など）は前の正文・同音語の提案を置き換える。
                if let Some(entry) = self.text_stage.segments.get_mut(&segment_id) {
                    entry.pending.retain(|p| {
                        !matches!(
                            p.kind,
                            SuggestionKind::Normalized | SuggestionKind::Homophone
                        )
                    });
                }
                let mut events = Vec::new();
                let mut base = current.clone();
                if !normalized.is_empty() && normalized != current {
                    if replaceable {
                        events = self.auto_replace(
                            segment_id,
                            &normalized,
                            AutoReplacedKind::Normalized,
                        );
                        if !events.is_empty() {
                            base.clone_from(&normalized);
                        }
                    } else if let Some(change) = diff(&machine, &normalized) {
                        self.text_stage.add(
                            segment_id,
                            SuggestionKind::Normalized,
                            &machine,
                            change,
                        );
                    }
                }
                // 同音語の候補は正文の上の位置。正文が本文になっていなければ正文を基準にする。
                let reference = if base == normalized {
                    base
                } else {
                    normalized.clone()
                };
                for (place, texts) in homophone_choices(event, &normalized) {
                    let group = self.text_stage.next();
                    for replacement in texts {
                        self.text_stage.add_in_group(
                            segment_id,
                            group,
                            SuggestionKind::Homophone,
                            &reference,
                            Diff {
                                replacement,
                                ..place.clone()
                            },
                        );
                    }
                }
                // 本文が正文のままで提案も無い（ほとんどの発話）なら、画面に変わるものは無い。
                // 本文を替えた知らせは提案を加える前のものなので、提案があれば改めて知らせる。
                if had_suggestions || self.text_stage.has_suggestions(segment_id) {
                    events.push(self.refresh_view());
                }
                events
            }
            EventKind::Correction if event.correction_applied => {
                let corrected = clean(&event.text);
                if corrected.is_empty() || corrected == current {
                    return Vec::new();
                }
                if replaceable {
                    let events =
                        self.auto_replace(segment_id, &corrected, AutoReplacedKind::Corrected);
                    if !events.is_empty() {
                        return events;
                    }
                }
                if let Some(change) = diff(&machine, &corrected) {
                    self.text_stage
                        .add(segment_id, SuggestionKind::Correction, &machine, change);
                }
                vec![self.refresh_view()]
            }
            EventKind::Correction => {
                // 選択肢の無い結果（【】だけ）は提案にしない。
                if event.correction_options.is_none() {
                    return Vec::new();
                }
                let reference = if event.raw_text.as_deref().map(clean).as_deref() == Some(&current)
                {
                    current
                } else {
                    machine
                };
                let group = self.text_stage.next();
                let mut added = false;
                for option in correction_texts(event) {
                    if let Some(change) = diff(&reference, &clean(&option)) {
                        self.text_stage.add_in_group(
                            segment_id,
                            group,
                            SuggestionKind::Correction,
                            &reference,
                            change,
                        );
                        added = true;
                    }
                }
                if added {
                    vec![self.refresh_view()]
                } else {
                    Vec::new()
                }
            }
            _ => Vec::new(),
        }
    }

    /// 利用者が編集していない Segment の本文を置き換える（1 Undo 単位、編集済みにしない）。
    fn auto_replace(
        &mut self,
        segment_id: SegmentId,
        replacement: &str,
        kind: AutoReplacedKind,
    ) -> Vec<CoreEvent> {
        let before = self.document().clone();
        let Some(segment) = before.segment(segment_id) else {
            return Vec::new();
        };
        if segment.text() == replacement {
            return Vec::new();
        }
        let Ok(replaced) = segment.with_chars(rewritten(segment.chars(), replacement)) else {
            return Vec::new();
        };
        let mut segments = before.segments().to_vec();
        let Some(index) = segments.iter().position(|s| s.id() == segment_id) else {
            return Vec::new();
        };
        segments[index] = std::sync::Arc::new(replaced);
        let Ok(after) = before.with_segments(segments) else {
            return Vec::new();
        };
        if after.segment(segment_id).map(|s| s.text()) != Some(replacement) {
            return Vec::new();
        }
        let label = match kind {
            AutoReplacedKind::Normalized => tr!("appTextStage.autoReplace"),
            AutoReplacedKind::Corrected => tr!("appTextStage.autoReplace2"),
        };
        let document_change = DocumentChange::compute(&before, &after);
        let at = self.revision() + 1;
        let entry = self.text_stage.segments.entry(segment_id).or_default();
        replacement.clone_into(&mut entry.machine);
        entry.auto = Some(AutoReplaced { kind, at });
        self.commit_recorded(label, document_change, after)
    }

    /// 提案の適用（利用者の編集）。
    pub(crate) fn apply_suggestion(
        &mut self,
        base: u64,
        segment: &contract::Id16,
        suggestion: &str,
    ) -> (contract::CommandResult, Vec<CoreEvent>) {
        let Some((segment_id, from, to, pending)) = self.find_suggestion(segment, suggestion)
        else {
            return crate::core::reject(
                contract::RejectCode::UnknownItem,
                tr!("appTextStage.applySuggestion"),
            );
        };
        let range = contract::TextSpan {
            start: contract::TextPos {
                segment_id: segment.clone(),
                offset: u32::try_from(from).unwrap_or(u32::MAX),
            },
            end: contract::TextPos {
                segment_id: segment.clone(),
                offset: u32::try_from(to).unwrap_or(u32::MAX),
            },
        };
        let ops = [contract::TextOp::Replace {
            range,
            text: pending.replacement.clone(),
        }];
        let (result, events) = self.execute(&contract::Command::CommitSegmentEdit {
            base_doc_revision: base,
            ops: ops.to_vec(),
        });
        if result == contract::CommandResult::Accepted {
            self.text_stage.remove_group(segment_id, pending.group);
            let mut events = events;
            events.push(self.refresh_view());
            return (result, events);
        }
        (result, events)
    }

    /// 提案の取り下げ。
    pub(crate) fn dismiss_suggestion(
        &mut self,
        segment: &contract::Id16,
        suggestion: &str,
    ) -> (contract::CommandResult, Vec<CoreEvent>) {
        let Some((segment_id, _, _, pending)) = self.find_suggestion(segment, suggestion) else {
            return crate::core::reject(
                contract::RejectCode::UnknownItem,
                tr!("appTextStage.dismissSuggestion"),
            );
        };
        self.text_stage.remove_group(segment_id, pending.group);
        (contract::CommandResult::Accepted, vec![self.refresh_view()])
    }

    fn find_suggestion(
        &self,
        segment: &contract::Id16,
        suggestion: &str,
    ) -> Option<(SegmentId, usize, usize, Pending)> {
        let segment = self
            .document()
            .segments()
            .iter()
            .find(|s| s.id().to_string() == segment.0)?;
        let (from, to, pending) =
            self.text_stage
                .locate(segment.id(), suggestion, segment.text())?;
        Some((segment.id(), from, to, pending))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diff_is_the_smallest_single_change() {
        assert_eq!(
            diff("あの、今日は", "今日は").unwrap(),
            Diff {
                from: 0,
                to: 3,
                replacement: String::new()
            }
        );
        assert_eq!(
            diff("きょうは晴れ", "今日は晴れ").unwrap(),
            Diff {
                from: 0,
                to: 3,
                replacement: "今日".into()
            }
        );
        assert!(diff("同じ", "同じ").is_none());
    }

    #[test]
    fn 書き換えても段落の始まりが残る() {
        let layout = |before: &str, after: &str| {
            let mut mark = false;
            let mut chars = Vec::new();
            for g in text::graphemes(before) {
                if g == "¶" {
                    mark = true;
                } else {
                    chars.push(TranscriptChar::new(g).with_paragraph(std::mem::take(&mut mark)));
                }
            }
            let marked = rewritten(&chars, after)
                .into_iter()
                .flat_map(|c| [if c.paragraph { "¶" } else { "" }.to_owned(), c.text]);
            marked.collect::<String>()
        };
        assert_eq!(layout("今日は¶晴れ", "今日は、晴れ。"), "今日は、¶晴れ。");
        // 始まりの文字が替わったら、替わった所の先頭。
        assert_eq!(layout("予算は¶三億円", "予算は3億円"), "予算は¶3億円");
        assert_eq!(layout("今日は¶晴れ", "今日は"), "今日は");
    }

    #[test]
    fn finals_of_two_channels_at_the_same_time_are_different() {
        let final_of = |channel| AsrEvent {
            stream: 1,
            channel,
            t0_unix: 10.0,
            t1_unix: 12.0,
            ..AsrEvent::new(asr_adapter::EventKind::Final, "はい")
        };
        assert_ne!(key(&final_of(0)), key(&final_of(1)));
        assert_eq!(key(&final_of(1)), key(&final_of(1)));
    }

    #[test]
    fn suggestions_follow_the_text() {
        let pending = Pending {
            id: "sg-1".into(),
            group: 1,
            kind: SuggestionKind::Homophone,
            reference: "きしゃが来た".into(),
            from: 0,
            to: 3,
            replacement: "記者".into(),
        };
        assert_eq!(resolve(&pending, "きしゃが来た"), Some((0, 3)));
        // 前に文字が増えても、対象が 1 か所なら追う。
        assert_eq!(resolve(&pending, "朝、きしゃが来た"), Some((2, 5)));
        // 対象が消えた・2 か所ある。
        assert_eq!(resolve(&pending, "汽車が来た"), None);
        assert_eq!(resolve(&pending, "朝のきしゃときしゃ"), None);
    }
}
