using DesktopAsr.Domain.Common;
using DesktopAsr.Domain.Editing;
using DesktopAsr.Domain.Timeline;
using DesktopAsr.Domain.Transcript;
using static DesktopAsr.Domain.Tests.TestDoc;

namespace DesktopAsr.Domain.Tests;

/// <summary>基本仕様16.21.2, 16.24.3, 16.25 / AT-009: 文字編集。</summary>
public class TextEditTests
{
    [Fact]
    public void 挿入文字は挿入位置のSegmentに属し時刻は未割り当て()
    {
        var doc = Doc([Chunk(1, 0, 16_000)], Aligned(1, 0, 16_000, "あいう", Sp('a')));

        var result = TranscriptEditor.Insert(doc, new TextPosition(S(1), 1), "XY").Value;

        var segment = result.Document.Segments.Single();
        Assert.Equal("あXYいう", segment.Text);
        Assert.Null(segment.Chars[1].Alignment);
        Assert.Null(segment.Chars[2].Alignment);
        Assert.NotNull(segment.Chars[0].Alignment);
        Assert.NotNull(segment.Chars[3].Alignment); // 既存文字の時刻は維持
        Assert.Equal(new SampleRange(0, 16_000), segment.Range); // 文字編集でSegment時間は変えない
        Assert.Equal(new TextPosition(S(1), 3), result.Caret);
    }

    [Fact]
    public void 挿入文字は直前文字の話者を継承し先頭では直後文字の話者を継承する()
    {
        var doc = Doc([Chunk(1, 0, 100)], WithSpeakers(1, 0, 100, ("ab", Sp('a')), ("cd", Sp('b'))));

        var atBoundary = TranscriptEditor.Insert(doc, new TextPosition(S(1), 2), "x").Value.Document;
        Assert.Equal(Sp('a'), atBoundary.Segments[0].Chars[2].Speaker);

        var atHead = TranscriptEditor.Insert(doc, new TextPosition(S(1), 0), "x").Value.Document;
        Assert.Equal(Sp('a'), atHead.Segments[0].Chars[0].Speaker);

        var unassigned = Doc([Chunk(1, 0, 100)], WithSpeakers(1, 0, 100, ("ab", null)));
        Assert.Null(TranscriptEditor.Insert(unassigned, new TextPosition(S(1), 1), "x").Value.Document.Segments[0].Chars[1].Speaker);
    }

    [Fact]
    public void 挿入によってspeaker_spanの境界を移動しない()
    {
        var doc = Doc([Chunk(1, 0, 100)], WithSpeakers(1, 0, 100, ("ab", Sp('a')), ("cd", Sp('b'))));
        var edited = TranscriptEditor.Insert(doc, new TextPosition(S(1), 3), "x").Value.Document;

        Assert.Equal(
            [new SpeakerSpan(0, 2, Sp('a')), new SpeakerSpan(2, 3, Sp('b'))],
            edited.Segments[0].SpeakerSpans.ToArray());
    }

    [Fact]
    public void 貼り付けの改行は除去し書記素単位で挿入する()
    {
        var doc = Doc([Chunk(1, 0, 100)], Seg(1, 0, 100, "ab"));
        var result = TranscriptEditor.Insert(doc, new TextPosition(S(1), 1), "1\r\n2\n👨\u200D👩\u200D👧").Value;

        Assert.Equal("a12👨\u200D👩\u200D👧b", result.Document.Segments[0].Text);
        Assert.Equal(new TextPosition(S(1), 4), result.Caret); // 1, 2, 家族絵文字 = 3書記素
    }

    [Fact]
    public void 書記素クラスタを結合させる挿入は確定しない()
    {
        var doc = Doc([Chunk(1, 0, 100)], Seg(1, 0, 100, "ex"));
        var result = TranscriptEditor.Insert(doc, new TextPosition(S(1), 1), "\u0301");

        Assert.False(result.IsSuccess);
        Assert.Equal(Errors.GraphemeBoundaryBroken, result.Error.Code);
    }

    [Fact]
    public void 書記素の途中は位置として表現できない_絵文字はひとつの単位で削除される()
    {
        var doc = Doc([Chunk(1, 0, 100)], Seg(1, 0, 100, "a👍🏽b"));
        var result = TranscriptEditor.Delete(doc, new TextRange(new TextPosition(S(1), 1), new TextPosition(S(1), 2))).Value;
        Assert.Equal("ab", result.Document.Segments[0].Text);
    }

    [Fact]
    public void 削除は対象文字の時刻だけを除去し残りの対応を維持する()
    {
        var doc = Doc([Chunk(1, 0, 16_000)], Aligned(1, 0, 16_000, "あいうえ"));
        var before = doc.Segments[0].Chars;

        var after = TranscriptEditor.Delete(doc, new TextRange(new TextPosition(S(1), 1), new TextPosition(S(1), 3))).Value.Document;

        Assert.Equal("あえ", after.Segments[0].Text);
        Assert.Equal(before[0].Alignment, after.Segments[0].Chars[0].Alignment);
        Assert.Equal(before[3].Alignment, after.Segments[0].Chars[1].Alignment);
    }

    [Fact]
    public void Segmentをまたぐ削除は空になったSegmentだけを削除し隣接Segmentを統合しない()
    {
        var doc = Standard(); // こんにちは|今日は|晴れです

        var result = TranscriptEditor.Delete(doc, new TextRange(new TextPosition(S(1), 3), new TextPosition(S(3), 2))).Value;

        Assert.Equal("こんに|です", Texts(result.Document));
        Assert.Equal([S(1), S(3)], result.Document.Segments.Select(s => s.Id)); // IDは維持
        Assert.Equal(new TextPosition(S(1), 3), result.Caret);
        Assert.Equal(Sp('a'), result.Document.Segments[1].Chars[0].Speaker); // 残存文字の話者は維持
    }

    [Fact]
    public void 先頭Segmentが空になった場合のキャレットは末尾Segmentの先頭()
    {
        var doc = Standard();
        var result = TranscriptEditor.Delete(doc, new TextRange(new TextPosition(S(1), 0), new TextPosition(S(2), 1))).Value;

        Assert.Equal("日は|晴れです", Texts(result.Document));
        Assert.Equal(new TextPosition(S(2), 0), result.Caret);
    }

    [Fact]
    public void 異なる話者のspanは削除後も統合せず同じ話者のspanは統合する()
    {
        var doc = Doc([Chunk(1, 0, 100)], WithSpeakers(1, 0, 100, ("ab", Sp('a')), ("cd", Sp('b')), ("ef", Sp('a'))));

        var partial = TranscriptEditor.Delete(doc, new TextRange(new TextPosition(S(1), 1), new TextPosition(S(1), 3))).Value.Document;
        Assert.Equal(
            [new SpeakerSpan(0, 1, Sp('a')), new SpeakerSpan(1, 1, Sp('b')), new SpeakerSpan(2, 2, Sp('a'))],
            partial.Segments[0].SpeakerSpans.ToArray());

        var whole = TranscriptEditor.Delete(doc, new TextRange(new TextPosition(S(1), 2), new TextPosition(S(1), 4))).Value.Document;
        Assert.Equal([new SpeakerSpan(0, 4, Sp('a'))], whole.Segments[0].SpeakerSpans.ToArray());
    }

    [Fact]
    public void 置換で挿入先Segmentがなくなる場合は操作全体を確定しない()
    {
        var doc = Standard();
        var range = new TextRange(new TextPosition(S(1), 0), new TextPosition(S(1), 5));

        var result = TranscriptEditor.Replace(doc, range, "新しい文");

        Assert.False(result.IsSuccess);
        Assert.Equal(Errors.NoTargetSegment, result.Error.Code);
        Assert.Equal("こんにちは|今日は|晴れです", Texts(doc));
    }

    [Fact]
    public void 置換は選択範囲を削除して入力文字を挿入する()
    {
        var doc = Standard();
        var range = new TextRange(new TextPosition(S(1), 2), new TextPosition(S(2), 2));

        var result = TranscriptEditor.Replace(doc, range, "ばんは、明").Value;

        Assert.Equal("こんばんは、明|は|晴れです", Texts(result.Document));
    }

    [Fact]
    public void 範囲が逆順なら拒否する()
    {
        var doc = Standard();
        var result = TranscriptEditor.Delete(doc, new TextRange(new TextPosition(S(2), 0), new TextPosition(S(1), 1)));
        Assert.Equal(Errors.InvalidRange, result.Error.Code);
    }
}
