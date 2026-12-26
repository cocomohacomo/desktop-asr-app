//! 本文の修正からの用語の候補（P7, 基本仕様 16.19.6）。
//!
//! - 確定した本文の修正 1 回ごとに、修正前後の Segment の本文を比べ、変わった所を
//!   漢字・カタカナ・英数字の続きまで広げた語を候補にする。
//! - 候補は `TermSuggested` で知らせるだけで、辞書・ホットワードへは登録しない
//!   （登録はユーザーの `AddDictionaryTerm`）。編集内容を無条件に学習しない。
//! - ひらがなを含む修正（送り仮名・助詞の直し）、1 文字の語、すでに辞書・ホットワードに
//!   ある語は候補にしない。

use std::collections::{HashMap, HashSet};

use contract::{CoreEvent, Id16};
use domain::TranscriptDocument;
use store::{COMMON_DICTIONARY, MAX_TEXT_CHARS};

use crate::core::Core;

/// 用語になりうる文字（漢字・カタカナ・英数字）。
fn is_term_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(c,
            '\u{3400}'..='\u{4DBF}'   // CJK 拡張 A
            | '\u{4E00}'..='\u{9FFF}' // CJK 統合漢字
            | '\u{F900}'..='\u{FAFF}' // CJK 互換漢字
            | '々' | '〆' | 'ヶ'
            | '\u{30A1}'..='\u{30FA}' // カタカナ
            | 'ー' | 'ヽ' | 'ヾ'
            | '\u{31F0}'..='\u{31FF}' // カタカナ拡張
            | '\u{FF10}'..='\u{FF19}' // 全角数字
            | '\u{FF21}'..='\u{FF3A}' // 全角英大文字
            | '\u{FF41}'..='\u{FF5A}' // 全角英小文字
        )
}

/// 修正前後の本文から用語の候補 `(用語, 修正前の表記)` を見つける。
pub(crate) fn suggest(before: &str, after: &str) -> Option<(String, String)> {
    let b: Vec<char> = before.chars().collect();
    let a: Vec<char> = after.chars().collect();
    let mut start = b.iter().zip(&a).take_while(|(x, y)| x == y).count();
    let max_suffix = b.len().min(a.len()) - start;
    let mut suffix = b
        .iter()
        .rev()
        .zip(a.iter().rev())
        .take(max_suffix)
        .take_while(|(x, y)| x == y)
        .count();
    // 変わった所は前後とも用語の文字だけ（送り仮名・助詞・句読点の直しは候補にしない）。
    let changed = |text: &[char]| {
        text[start..text.len() - suffix]
            .iter()
            .all(|c| is_term_char(*c))
    };
    if !changed(&a) || !changed(&b) {
        return None;
    }
    // 変わった所を、前後に続く用語の文字まで広げる（共通部分なので前後とも同じ文字）。
    while start > 0 && is_term_char(a[start - 1]) {
        start -= 1;
    }
    while suffix > 0 && is_term_char(a[a.len() - suffix]) {
        suffix -= 1;
    }
    let term: String = a[start..a.len() - suffix].iter().collect();
    let wrong: String = b[start..b.len() - suffix].iter().collect();
    let length = term.chars().count();
    if !(2..=MAX_TEXT_CHARS).contains(&length)
        || term == wrong
        // 文字を足しただけでは、直した語が分からない。
        || wrong.trim().is_empty()
        || wrong.chars().count() > MAX_TEXT_CHARS
        || wrong.chars().any(char::is_control)
    {
        return None;
    }
    Some((term, wrong))
}

impl Core {
    /// 修正の前後の文書から候補を知らせる（設定が無効、または既に知っている語なら何もしない）。
    pub(crate) fn term_suggestions(
        &self,
        before: &TranscriptDocument,
        segment_ids: &[Id16],
    ) -> Vec<CoreEvent> {
        if !self.settings.suggest_terms {
            return Vec::new();
        }
        let mut events = Vec::new();
        let mut seen: HashSet<&Id16> = HashSet::new();
        // 一括置換では同じ候補が発話の数だけ出る。辞書を読むのは候補ごとに 1 回にする。
        let mut known: HashMap<(String, String), bool> = HashMap::new();
        for id in segment_ids {
            if !seen.insert(id) {
                continue;
            }
            let Some(segment_id) = domain::SegmentId::parse(&id.0) else {
                continue;
            };
            let (Some(old), Some(new)) = (
                before.segment(segment_id),
                self.document().segment(segment_id),
            ) else {
                continue;
            };
            let Some(candidate) = suggest(old.text(), new.text()) else {
                continue;
            };
            let is_known = *known
                .entry(candidate.clone())
                .or_insert_with(|| self.knows_term(&candidate.0, &candidate.1));
            if !is_known {
                let (term, wrong) = candidate;
                events.push(CoreEvent::TermSuggested {
                    segment_id: id.clone(),
                    term,
                    wrong,
                });
            }
        }
        events
    }

    /// 共通辞書・選んだ追加辞書・ホットワードに、その用語（または同じ誤記の別名）があるか。
    fn knows_term(&self, term: &str, wrong: &str) -> bool {
        if self.settings.hotwords.iter().any(|h| h == term) {
            return true;
        }
        let Some(store) = self.settings.store.as_ref() else {
            return false;
        };
        std::iter::once(COMMON_DICTIONARY)
            .chain(
                self.project
                    .settings
                    .dictionaries
                    .iter()
                    .map(|r| r.id.as_str()),
            )
            .filter_map(|id| store.terms(id).ok())
            .flatten()
            .any(|t| t.term == term && (wrong.is_empty() || t.aliases.iter().any(|a| a == wrong)))
    }
}

#[cfg(test)]
mod tests {
    use super::suggest;

    fn s(before: &str, after: &str) -> Option<(String, String)> {
        suggest(before, after)
    }

    #[test]
    fn widens_to_the_word() {
        assert_eq!(
            s("クーバネティスを使う", "クバネティスを使う"),
            Some(("クバネティス".into(), "クーバネティス".into()))
        );
        assert_eq!(
            s("今日は線形代数の話", "今日は占星学の話"),
            Some(("占星学".into(), "線形代数".into()))
        );
        assert_eq!(
            s("kube を入れる", "Kubernetes を入れる"),
            Some(("Kubernetes".into(), "kube".into()))
        );
        assert_eq!(
            s("会議は終わり", "会議は東京本社で終わり"),
            None,
            "ひらがなを含む"
        );
        assert_eq!(
            s("担当は山田", "担当は山田太郎"),
            Some(("山田太郎".into(), "山田".into()))
        );
    }

    #[test]
    fn ignores_kana_punctuation_and_deletions() {
        assert_eq!(s("行きました", "行った"), None);
        assert_eq!(s("はい、そう", "はい。そう"), None);
        assert_eq!(s("今日はの話", "今日は数学の話"), None, "書き足し");
        assert_eq!(s("えー会議", "会議"), None, "言いよどみの削除");
        assert_eq!(s("同じ", "同じ"), None);
        assert_eq!(s("ア", "イ"), None, "1 文字");
    }
}
