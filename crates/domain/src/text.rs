//! Unicode書記素クラスタ（拡張書記素クラスタ, UAX #29）単位の文字列操作（基本仕様16.25）。
//!
//! カーソル移動・選択・削除・分割境界は書記素クラスタ境界に限定する。
//! 暗黙のUnicode正規化（NFC/NFD等）や文字置換は行わない。

use unicode_segmentation::UnicodeSegmentation;

/// 文字列を書記素クラスタ列へ分割する。コードポイント列は変更しない。
pub fn graphemes(text: &str) -> Vec<&str> {
    text.graphemes(true).collect()
}

/// 書記素クラスタ数。
pub fn grapheme_count(text: &str) -> usize {
    text.graphemes(true).count()
}

/// バイト位置が書記素クラスタ境界（先頭・末尾を含む）かどうか。
pub fn is_boundary(text: &str, byte_index: usize) -> bool {
    assert!(byte_index <= text.len(), "位置が文字列の範囲外です");
    byte_index == text.len() || text.grapheme_indices(true).any(|(i, _)| i == byte_index)
}

/// クラスタ列を連結して再分割したとき、同じクラスタ列に戻るかどうか。
/// 挿入・削除・結合で隣接クラスタが結合（例: 基底文字の直後に結合文字が来る）すると false。
pub fn is_stable_sequence<S: AsRef<str>>(clusters: &[S]) -> bool {
    join_stable(clusters).is_some()
}

/// クラスタ列を連結する。再分割して同じクラスタ列に戻らなければ `None`（[`is_stable_sequence`]）。
pub fn join_stable<S: AsRef<str>>(clusters: &[S]) -> Option<String> {
    let joined: String = clusters.iter().map(AsRef::as_ref).collect();
    let mut resplit = joined.graphemes(true);
    let stable =
        clusters.iter().all(|c| resplit.next() == Some(c.as_ref())) && resplit.next().is_none();
    stable.then_some(joined)
}

/// 改行コードとして扱う文字（16.21.1: 発話の本文には残さず、貼り付けでは行ごとの段落にする）。
/// CR, LF, NEL(U+0085), LINE SEPARATOR(U+2028), PARAGRAPH SEPARATOR(U+2029)。
pub fn is_line_break(c: char) -> bool {
    matches!(c, '\r' | '\n' | '\u{0085}' | '\u{2028}' | '\u{2029}')
}

/// 改行で行に分け、空の行を除く（複数行なら空白だけの行も除く）。
pub fn lines(text: &str) -> Vec<&str> {
    let lines: Vec<&str> = text
        .split(is_line_break)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() < 2 {
        return lines;
    }
    lines.into_iter().filter(|l| !l.trim().is_empty()).collect()
}
