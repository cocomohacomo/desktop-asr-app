using DesktopAsr.Text;

namespace DesktopAsr.Text.Tests;

/// <summary>基本仕様16.25 / AT-009: Unicode書記素クラスタ単位の編集。</summary>
public class GraphemesTests
{
    public static TheoryData<string, string[]> SplitCases => new()
    {
        { "あいう", ["あ", "い", "う"] },
        { "e\u0301x", ["e\u0301", "x"] },                                     // 結合アクセント
        { "か\u3099き", ["か\u3099", "き"] },                                  // 結合濁点
        { "𠮷野家", ["𠮷", "野", "家"] },                                      // サロゲートペア
        { "👨\u200D👩\u200D👧\u200D👦!", ["👨\u200D👩\u200D👧\u200D👦", "!"] }, // ZWJ絵文字シーケンス
        { "🇯🇵🇺🇸", ["🇯🇵", "🇺🇸"] },                                       // 国旗（Regional Indicator）
        { "👍🏽", ["👍🏽"] },                                                    // 肌色修飾
        { "", [] },
    };

    [Theory]
    [MemberData(nameof(SplitCases))]
    public void Split_は書記素クラスタ単位に分割する(string text, string[] expected)
    {
        Assert.Equal(expected, Graphemes.Split(text));
        Assert.Equal(expected.Length, Graphemes.Count(text));
    }

    [Fact]
    public void Split_は正規化しない()
    {
        var nfd = "e\u0301";
        var clusters = Graphemes.Split(nfd);
        Assert.Equal(nfd, string.Concat(clusters));
        Assert.Equal(2, clusters[0].Length);
    }

    [Theory]
    [InlineData("e\u0301x", 0, true)]
    [InlineData("e\u0301x", 1, false)] // 基底文字と結合文字の間
    [InlineData("e\u0301x", 2, true)]
    [InlineData("e\u0301x", 3, true)]
    [InlineData("𠮷", 1, false)]       // サロゲートペアの途中
    public void IsBoundary_はクラスタ途中を境界としない(string text, int index, bool expected) =>
        Assert.Equal(expected, Graphemes.IsBoundary(text, index));

    [Fact]
    public void IsStableSequence_は隣接クラスタが結合する並びを検出する()
    {
        Assert.True(Graphemes.IsStableSequence(["e\u0301", "x"]));
        Assert.False(Graphemes.IsStableSequence(["e", "\u0301"]));
        Assert.False(Graphemes.IsStableSequence(["🇯", "🇵"]));
    }

    [Theory]
    [InlineData("a\r\nb\nc\rd", "abcd")]
    [InlineData("a\u2028b\u2029c\u0085d", "abcd")]
    [InlineData("改行なし", "改行なし")]
    [InlineData("\t タブと空白は残す", "\t タブと空白は残す")]
    public void StripLineBreaks_は改行コードだけを除去する(string input, string expected) =>
        Assert.Equal(expected, Graphemes.StripLineBreaks(input));
}
