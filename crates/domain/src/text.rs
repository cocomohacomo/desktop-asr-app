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
    let joined: String = clusters.iter().map(AsRef::as_ref).collect();
    let mut resplit = joined.graphemes(true);
    clusters.iter().all(|c| resplit.next() == Some(c.as_ref())) && resplit.next().is_none()
}

/// 改行コードとして除去する文字（16.21.1: 貼り付けの複数行は改行を除去して単一行で挿入）。
/// CR, LF, NEL(U+0085), LINE SEPARATOR(U+2028), PARAGRAPH SEPARATOR(U+2029)。
pub fn is_line_break(c: char) -> bool {
    matches!(c, '\r' | '\n' | '\u{0085}' | '\u{2028}' | '\u{2029}')
}

/// 改行コードだけを除去する。それ以外の文字は変更しない。
pub fn strip_line_breaks(text: &str) -> String {
    text.chars().filter(|&c| !is_line_break(c)).collect()
}
