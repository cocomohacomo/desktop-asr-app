//! 認識し直した結果に出なかった文字を、元の本文から残す（ADR-0002 I-29）。
//!
//! 同じ音でも、聞かせる範囲や雑音しだいで、話した言葉がまるごと結果に出ないことがある。言い換えや
//! 表記の違いは結果を使い、前後は同じで間だけが抜けた所は、元の文字に戻す。

use domain::{CharAlignment, TranscriptChar};

use crate::text_match::unchanged;

/// 残す文字数の下限。これより短いものは、言い直しや表記の違いと区別できない。
const MIN_LOST: usize = 3;
/// たまたま 1 文字だけ同じだった所を「同じ所」としないための、続きの長さ。
const MIN_RUN: usize = 2;

fn is_word(text: &str) -> bool {
    text.chars().any(char::is_alphanumeric)
}

/// 結果の一部。`kept` なら元の本文から残した文字。
pub(crate) struct Heard {
    /// 結果の何番目の発話か。
    pub owner: usize,
    pub char: TranscriptChar,
    pub kept: bool,
}

/// `old` を差し替える結果 `new`（発話の番号と文字。時刻順）に、抜けた文字を補う。
///
/// `around` は差し替えない前後の本文。そこや結果の別の所に出ている文字は、移っただけなので補わない。
pub(crate) fn keep_unheard(
    old: &[TranscriptChar],
    new: Vec<(usize, TranscriptChar)>,
    around: &[&str],
) -> Vec<Heard> {
    let old_at: Vec<usize> = (0..old.len()).filter(|&i| is_word(&old[i].text)).collect();
    let new_at: Vec<usize> = (0..new.len())
        .filter(|&i| is_word(&new[i].1.text))
        .collect();
    let old_words: Vec<&str> = old_at.iter().map(|&i| old[i].text.as_str()).collect();
    let new_words: Vec<&str> = new_at.iter().map(|&i| new[i].1.text.as_str()).collect();
    let missing = lost_parts(&old_words, &new_words, around);
    if missing.is_empty() {
        return new.into_iter().map(heard).collect();
    }

    let mut out = Vec::with_capacity(old.len().max(new.len()));
    let mut rest = new.into_iter().enumerate().peekable();
    for Lost { from, to, at, next } in missing {
        // 前の同じ文字まではそのまま。間の句読点は、元の文字と一緒に差し替える。
        let head = at.checked_sub(1).map_or(0, |i| new_at[i] + 1);
        let tail = new_at.get(next).copied().unwrap_or(usize::MAX);
        while let Some((_, item)) = rest.next_if(|(i, _)| *i < head) {
            out.push(heard(item));
        }
        while rest.next_if(|(i, _)| *i < tail).is_some() {}
        let first = from.checked_sub(1).map_or(0, |i| old_at[i] + 1);
        let last = old_at.get(to).copied().unwrap_or(old.len());

        let time = |c: &TranscriptChar| c.alignment.map(|a| a.start.0);
        let before = out.last().map(|h: &Heard| (h.owner, time(&h.char)));
        let after = rest.peek().map(|(_, (owner, c))| (*owner, time(c)));
        let part = &old[first..last];
        let starts = part.iter().find_map(time);
        let ends = part.iter().rev().find_map(time);
        // 2 つの発話の間なら、時刻の近い方に付ける。
        let owner = match (before, after) {
            (Some((a, at_a)), Some((b, at_b))) if a != b => {
                let gap = |x: Option<u64>, y: Option<u64>| Some(x?.saturating_sub(y?));
                match (gap(starts, at_a), gap(at_b, ends)) {
                    (Some(left), Some(right)) if right < left => b,
                    _ => a,
                }
            }
            (Some((owner, _)), _) | (None, Some((owner, _))) => owner,
            (None, None) => 0,
        };
        let low = before.and_then(|(_, at)| at).unwrap_or(0);
        let high = after.and_then(|(_, at)| at).unwrap_or(u64::MAX).max(low);
        out.extend(part.iter().map(|c| {
            Heard {
                owner,
                char: TranscriptChar {
                    alignment: c
                        .alignment
                        .map(|a| CharAlignment::at(a.start.0.clamp(low, high))),
                    paragraph: false,
                    ..c.clone()
                },
                kept: true,
            }
        }));
    }
    out.extend(rest.map(|(_, item)| heard(item)));
    out
}

fn heard((owner, char): (usize, TranscriptChar)) -> Heard {
    Heard {
        owner,
        char,
        kept: false,
    }
}

/// 抜けた所: 元の `from..to` が、結果の `at..next` の代わりに入る（句読点を除いた文字の番号）。
struct Lost {
    from: usize,
    to: usize,
    at: usize,
    next: usize,
}

fn lost_parts(old: &[&str], new: &[&str], around: &[&str]) -> Vec<Lost> {
    let same = unchanged(old, new, |a, b| a == b);
    let pairs: Vec<(usize, usize)> = same
        .iter()
        .enumerate()
        .filter_map(|(n, o)| o.map(|o| (o, n)))
        .collect();
    let next_to = |a: (usize, usize), b: (usize, usize)| a.0 + 1 == b.0 && a.1 + 1 == b.1;
    let mut solid: Vec<(usize, usize)> = Vec::new();
    let mut start = 0;
    for i in 1..=pairs.len() {
        if i == pairs.len() || !next_to(pairs[i - 1], pairs[i]) {
            if i - start >= MIN_RUN {
                solid.extend(&pairs[start..i]);
            }
            start = i;
        }
    }
    let mut lost = Vec::new();
    let (mut from, mut at) = (0, 0);
    for &(to, next) in solid.iter().chain(&[(old.len(), new.len())]) {
        let part = &old[from..to];
        // 代わりの文字が出ていれば言い換えや表記の違い。ずっと少なければ、抜けた所にたまたま出たもの。
        if part.len() >= MIN_LOST && (next - at) * 4 <= part.len() {
            let elsewhere = shared(part, new).max(shared(part, around));
            if elsewhere * 3 < part.len() * 2 {
                lost.push(Lost { from, to, at, next });
            }
        }
        (from, at) = (to + 1, next + 1);
    }
    lost
}

/// `a` と `b` に続けて同じ並びで出る、いちばん長い文字数。
fn shared(a: &[&str], b: &[&str]) -> usize {
    let mut runs = vec![0_usize; a.len() + 1];
    let mut longest = 0;
    for word in b {
        for i in (0..a.len()).rev() {
            runs[i + 1] = if a[i] == *word { runs[i] + 1 } else { 0 };
            longest = longest.max(runs[i + 1]);
        }
    }
    longest
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars(text: &str, from: u64) -> Vec<TranscriptChar> {
        (from..)
            .zip(text.chars())
            .map(|(at, c)| TranscriptChar {
                alignment: Some(CharAlignment::at(at * 1000)),
                ..TranscriptChar::new(c.to_string())
            })
            .collect()
    }

    fn kept(old: &str, new: &[&str], around: &str) -> Vec<String> {
        let items = new.iter().enumerate().flat_map(|(owner, text)| {
            let at = old.find(text.chars().next().unwrap()).unwrap_or(0) as u64 / 3;
            chars(text, at).into_iter().map(move |c| (owner, c))
        });
        let around: Vec<String> = around.chars().map(String::from).collect();
        let around: Vec<&str> = around.iter().map(String::as_str).collect();
        let mut out = vec![String::new(); new.len()];
        for c in keep_unheard(&chars(old, 0), items.collect(), &around) {
            out[c.owner].push_str(&c.char.text);
        }
        out
    }

    #[test]
    fn 頭と間と終わりの抜けを元の文字で補う() {
        let old = "看板もなぎ倒されてしまった。";
        assert_eq!(kept(old, &["ぎ倒されてしまった。"], ""), [old]);
        assert_eq!(kept(old, &["はぎ倒されてしまった。"], ""), [old]);
        let old = "注意するよう呼びかけています。早くおじいさんに。";
        assert_eq!(kept(old, &["注意するよう。早くおじいさんに。"], ""), [old]);
        let old = "大きな課題となっていました。";
        assert_eq!(kept(old, &["大きな課題"], ""), [old]);
    }

    #[test]
    fn 同じ所の無いごく短い結果では_長い文を消さない() {
        let old = "来週の月曜日に短い打ち合わせをお願いします。";
        assert_eq!(kept(old, &["うん。"], ""), [old]);
    }

    #[test]
    fn 二つの発話の間の抜けは時刻の近い方に付ける() {
        let old = "今日は晴れ明日は雨でしょう";
        assert_eq!(
            kept(old, &["今日は晴れ", "でしょう"], ""),
            ["今日は晴れ明日は雨", "でしょう"]
        );
    }

    #[test]
    fn 言い換えと短い違いは結果のまま() {
        for (old, new) in [
            ("はやくあのおとこのはなしを聞く", "早くあの男の話を聞く"),
            ("費用はひゃくおくえんです", "費用は100億円です"),
            ("えっ今日は晴れ", "今日は晴れ"),
            ("まったく違う言葉", "別の認識結果"),
            ("そうですね", "はい"),
        ] {
            assert_eq!(kept(old, &[new], ""), [new]);
        }
    }

    #[test]
    fn 別の所に出ている文字は二重にしない() {
        // 元が二重だったもの。
        let new = "課題となっていました。次です";
        assert_eq!(
            kept("課題となっていました。待っていました。次です", &[new], ""),
            [new]
        );
        // 隣の発話へ移ったもの。
        let new = "費用は高額";
        assert_eq!(
            kept("費用は高額であること", &[new], "であることが課題"),
            [new]
        );
    }
}
