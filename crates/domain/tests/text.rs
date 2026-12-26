//! 16.25 / AT-009: Unicode書記素クラスタ単位の編集。

use domain::text;

#[test]
fn graphemes_は書記素クラスタ単位に分割する() {
    let cases: &[(&str, &[&str])] = &[
        ("あいう", &["あ", "い", "う"]),
        ("e\u{0301}x", &["e\u{0301}", "x"]),     // 結合アクセント
        ("か\u{3099}き", &["か\u{3099}", "き"]), // 結合濁点
        ("\u{20BB7}野家", &["\u{20BB7}", "野", "家"]), // BMP外の文字
        (
            "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}!",
            &[
                "\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}\u{200D}\u{1F466}",
                "!",
            ],
        ), // ZWJ絵文字シーケンス
        (
            "\u{1F1EF}\u{1F1F5}\u{1F1FA}\u{1F1F8}",
            &["\u{1F1EF}\u{1F1F5}", "\u{1F1FA}\u{1F1F8}"],
        ), // 国旗
        ("\u{1F44D}\u{1F3FD}", &["\u{1F44D}\u{1F3FD}"]), // 肌色修飾
        ("", &[]),
    ];
    for (input, expected) in cases {
        assert_eq!(text::graphemes(input), *expected, "{input:?}");
        assert_eq!(text::grapheme_count(input), expected.len(), "{input:?}");
    }
}

#[test]
fn graphemes_は正規化しない() {
    let nfd = "e\u{0301}";
    let clusters = text::graphemes(nfd);
    assert_eq!(clusters.concat(), nfd);
    assert_eq!(clusters[0].chars().count(), 2);
}

#[test]
fn is_boundary_はクラスタ途中を境界としない() {
    let s = "e\u{0301}x"; // e(1バイト) + U+0301(2バイト) + x
    assert!(text::is_boundary(s, 0));
    assert!(!text::is_boundary(s, 1)); // 基底文字と結合文字の間
    assert!(text::is_boundary(s, 3));
    assert!(text::is_boundary(s, 4));
    assert!(!text::is_boundary("\u{20BB7}", 1)); // UTF-8の途中
}

#[test]
fn is_stable_sequence_は隣接クラスタが結合する並びを検出する() {
    assert!(text::is_stable_sequence(&["e\u{0301}", "x"]));
    assert!(!text::is_stable_sequence(&["e", "\u{0301}"]));
    assert!(!text::is_stable_sequence(&["\u{1F1EF}", "\u{1F1F5}"]));
}

#[test]
fn 改行で行に分け空の行を除く() {
    assert_eq!(text::lines("a\r\nb\n\nc\rd\n"), ["a", "b", "c", "d"]);
    assert_eq!(
        text::lines("a\u{2028}b\u{2029}c\u{0085}d"),
        ["a", "b", "c", "d"]
    );
    assert_eq!(text::lines("改行なし"), ["改行なし"]);
    assert_eq!(text::lines("a\n \u{3000}\n b"), ["a", " b"]);
    assert_eq!(text::lines(" "), [" "]); // 1 行だけなら空白も本文
    assert_eq!(text::lines("\r\n\n"), [] as [&str; 0]);
}
