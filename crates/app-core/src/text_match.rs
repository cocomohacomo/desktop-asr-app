//! 2 つの文の、変わっていない文字の対応（文字の時刻・話者を引き継ぐ。基本仕様 16.34.6・16.37.1）。

/// DP 表の確保セル数の上限（境界行・列を含む）。超えたら前後の同じ部分だけを対応させる。
const MAX_CELLS: usize = 4_000_000;

/// DP 表の境界行・列を含む実際の確保セル数を制限する。
fn within_cell_budget(rows: usize, columns: usize) -> bool {
    rows.saturating_add(1)
        .saturating_mul(columns.saturating_add(1))
        <= MAX_CELLS
}

/// `to` の各要素に当たる `from` の位置。順序を保って最も多く一致する対応で、変わったものは `None`。
///
/// 1 か所の変更として前後だけを見ると、フィラーの削除と文末の句点のように離れた 2 か所が
/// 変わったときに、間の変わっていない文字まで対応を失う。
pub(crate) fn unchanged<A, B>(
    from: &[A],
    to: &[B],
    same: impl Fn(&A, &B) -> bool,
) -> Vec<Option<usize>> {
    let head = from.iter().zip(to).take_while(|(a, b)| same(a, b)).count();
    let tail = from[head..]
        .iter()
        .rev()
        .zip(to[head..].iter().rev())
        .take_while(|(a, b)| same(a, b))
        .count();
    let mut found: Vec<Option<usize>> = (0..to.len())
        .map(|i| {
            if i < head {
                Some(i)
            } else if i >= to.len() - tail {
                Some(from.len() - (to.len() - i))
            } else {
                None
            }
        })
        .collect();
    let a = &from[head..from.len() - tail];
    let b = &to[head..to.len() - tail];
    if a.is_empty() || b.is_empty() || !within_cell_budget(a.len(), b.len()) {
        return found;
    }
    // longest[i][j] = a[i..] と b[j..] の最長の一致。
    let width = b.len() + 1;
    let mut longest = vec![0u32; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            longest[i * width + j] = if same(&a[i], &b[j]) {
                longest[(i + 1) * width + j + 1] + 1
            } else {
                longest[(i + 1) * width + j].max(longest[i * width + j + 1])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < a.len() && j < b.len() {
        if same(&a[i], &b[j]) {
            found[head + j] = Some(head + i);
            i += 1;
            j += 1;
        } else if longest[(i + 1) * width + j] >= longest[i * width + j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kept(from: &str, to: &str) -> String {
        let (from, to): (Vec<char>, Vec<char>) = (from.chars().collect(), to.chars().collect());
        let found = unchanged(&from, &to, |a, b| a == b);
        assert!(found.iter().flatten().is_sorted(), "{found:?}");
        to.iter()
            .zip(&found)
            .map(|(c, at)| match at {
                Some(at) => {
                    assert_eq!(from[*at], *c);
                    *c
                }
                None => '_',
            })
            .collect()
    }

    #[test]
    fn 離れた所が変わっても間の文字は対応する() {
        assert_eq!(kept("あの今日は晴れ", "今日は、晴れ。"), "今日は_晴れ_");
        assert_eq!(
            kept("二千二十五年度の予算は三億円", "2025年度の予算は3億円"),
            "____年度の予算は_億円"
        );
    }

    #[test]
    fn DP表は境界行と列を含めて上限を守る() {
        assert!(within_cell_budget(1_999, 1_999));
        assert!(!within_cell_budget(2_000, 1_999));
        assert!(!within_cell_budget(usize::MAX, 1));
    }

    #[test]
    fn 繰り返し文字でも順序を保って対応する() {
        let from: Vec<char> = "あいあい".chars().collect();
        let to: Vec<char> = "ああい".chars().collect();
        let found = unchanged(&from, &to, |a, b| a == b);
        assert_eq!(found, [Some(0), Some(2), Some(3)]);
    }

    #[test]
    fn 同じ文と空の文() {
        assert_eq!(kept("はい", "はい"), "はい");
        assert_eq!(kept("", "はい"), "__");
        assert_eq!(kept("はい", ""), "");
        assert_eq!(kept("ああ", "あ"), "あ");
        assert_eq!(kept("あ", "ああ"), "あ_");
    }
}
