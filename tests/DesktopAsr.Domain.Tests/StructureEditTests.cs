using DesktopAsr.Domain.Common;
using DesktopAsr.Domain.Editing;
using DesktopAsr.Domain.Timeline;
using DesktopAsr.Domain.Transcript;
using static DesktopAsr.Domain.Tests.TestDoc;

namespace DesktopAsr.Domain.Tests;

/// <summary>基本仕様16.21.7, 16.22.3, 6.5 / AT-007, AT-008: 構造編集。</summary>
public class StructureEditTests
{
    private readonly SequentialIdSource _ids = new();

    [Fact]
    public void Segment分割は文字時刻から境界を決め新IDと系譜を記録する()
    {
        var doc = Doc([Chunk(1, 0, 16_000)], Aligned(1, 0, 16_000, "abcd", Sp('a'))); // 文字時刻 0,4000,8000,12000

        var result = TranscriptEditor.SplitSegment(doc, new TextPosition(S(1), 2), _ids).Value;

        var (left, right) = (result.Document.Segments[0], result.Document.Segments[1]);
        Assert.Equal("ab|cd", Texts(result.Document));
        Assert.Equal(new SampleRange(0, 8_000), left.Range);
        Assert.Equal(new SampleRange(8_000, 16_000), right.Range);
        Assert.NotEqual(S(1), left.Id);
        Assert.NotEqual(S(1), right.Id);
        Assert.Equal(new TextPosition(right.Id, 0), result.Caret);

        var lineage = Assert.Single(result.Document.Lineage);
        Assert.Equal(LineageKind.SegmentSplit, lineage.Kind);
        Assert.Equal([S(1).Value], lineage.SourceIds);
        Assert.Equal([left.Id.Value, right.Id.Value], lineage.ResultIds);
    }

    [Fact]
    public void AT008_分割位置の時刻を導出できない場合は分割せず元の状態を維持する()
    {
        var doc = Doc([Chunk(1, 0, 16_000)], Seg(1, 0, 16_000, "abcd")); // 文字時刻なし

        var result = TranscriptEditor.SplitSegment(doc, new TextPosition(S(1), 2), _ids);

        Assert.Equal(Errors.SplitTimeUndetermined, result.Error.Code);
        Assert.Equal("abcd", Texts(doc));
    }

    [Fact]
    public void 分割位置の直後が追加文字で時刻がない場合も分割しない()
    {
        var doc = Doc([Chunk(1, 0, 16_000)], Aligned(1, 0, 16_000, "abcd"));
        doc = TranscriptEditor.Insert(doc, new TextPosition(S(1), 2), "X").Value.Document;

        var result = TranscriptEditor.SplitSegment(doc, new TextPosition(S(1), 2), _ids);

        Assert.Equal(Errors.SplitTimeUndetermined, result.Error.Code);
    }

    [Fact]
    public void Chunk精度のSegmentは分割後も同じChunk範囲を共有する()
    {
        var segment = Segment.FromText(S(1), new SampleRange(0, 16_000), "abcd", precision: TimePrecision.ChunkFallback).Value;
        var doc = Doc([Chunk(1, 0, 16_000)], segment);

        var result = TranscriptEditor.SplitSegment(doc, new TextPosition(S(1), 1), _ids).Value.Document;

        Assert.All(result.Segments, s =>
        {
            Assert.Equal(new SampleRange(0, 16_000), s.Range);
            Assert.Equal(TimePrecision.ChunkFallback, s.Precision);
        });
    }

    [Theory]
    [InlineData(0)]
    [InlineData(4)]
    public void 先頭末尾では分割しない(int offset)
    {
        var doc = Doc([Chunk(1, 0, 16_000)], Aligned(1, 0, 16_000, "abcd"));
        Assert.Equal(Errors.SplitAtEdge, TranscriptEditor.SplitSegment(doc, new TextPosition(S(1), offset), _ids).Error.Code);
    }

    [Fact]
    public void 複数話者の結合Segmentを再分割するとspanも分割位置で分かれる()
    {
        var chars = "abcd".Select((c, i) => new TranscriptChar(
            c.ToString(),
            new CharAlignment(new SamplePosition(i * 100)),
            i < 3 ? Sp('a') : Sp('b')));
        var doc = Doc([Chunk(1, 0, 400)], Segment.Create(S(1), new SampleRange(0, 400), chars).Value);

        var result = TranscriptEditor.SplitSegment(doc, new TextPosition(S(1), 1), _ids).Value.Document;

        Assert.Equal([new SpeakerSpan(0, 1, Sp('a'))], result.Segments[0].SpeakerSpans.ToArray());
        Assert.Equal(
            [new SpeakerSpan(0, 2, Sp('a')), new SpeakerSpan(2, 1, Sp('b'))],
            result.Segments[1].SpeakerSpans.ToArray());
    }

    [Fact]
    public void AT007_異なる話者のSegment結合で話者spanと時刻と関連を保持する()
    {
        var doc = Standard(); // S1(a) [0,8000) / S2(b) [8000,20000) / S3(a) [20000,32000)

        var result = TranscriptEditor.MergeSegments(doc, [S(1), S(2)], _ids).Value;

        var merged = result.Document.Segments[0];
        Assert.Equal("こんにちは今日は|晴れです", Texts(result.Document));
        Assert.Equal(new SampleRange(0, 20_000), merged.Range);
        Assert.Equal(
            [new SpeakerSpan(0, 5, Sp('a')), new SpeakerSpan(5, 3, Sp('b'))],
            merged.SpeakerSpans.ToArray());
        Assert.Equal([C(1), C(2)], result.Document.ChunksOf(merged.Id).Select(c => c.Id));
        Assert.DoesNotContain(merged.Id, new[] { S(1), S(2) });
        Assert.Equal(new TextPosition(merged.Id, 5), result.Caret);

        var lineage = Assert.Single(result.Document.Lineage);
        Assert.Equal(LineageKind.SegmentMerge, lineage.Kind);
        Assert.Equal([S(1).Value, S(2).Value], lineage.SourceIds);
    }

    [Fact]
    public void 隣接していないSegmentは結合しない()
    {
        var result = TranscriptEditor.MergeSegments(Standard(), [S(1), S(3)], _ids);
        Assert.Equal(Errors.MergeNotAdjacent, result.Error.Code);
    }

    [Fact]
    public void 非連続の選択は連続グループに分けて扱う()
    {
        var doc = Doc(
            [Chunk(1, 0, 100)],
            Seg(1, 0, 10, "a"),
            Seg(2, 10, 20, "b"),
            Seg(3, 20, 30, "c"),
            Seg(4, 30, 40, "d"),
            Seg(5, 40, 50, "e"));

        var groups = TranscriptEditor.GroupContiguous(doc, [S(5), S(1), S(2), S(4)]);

        Assert.Equal(2, groups.Count);
        Assert.Equal([S(1), S(2)], groups[0]);
        Assert.Equal([S(4), S(5)], groups[1]);
    }

    [Fact]
    public void 結合で書記素クラスタが結合してしまう場合は確定しない()
    {
        var doc = Doc([Chunk(1, 0, 100)], Seg(1, 0, 10, "e"), Seg(2, 10, 20, "\u0301x"));
        Assert.Equal(Errors.GraphemeBoundaryBroken, TranscriptEditor.MergeSegments(doc, [S(1), S(2)], _ids).Error.Code);
    }

    [Fact]
    public void 結合Segment内の話者変更は既定でキャレットのspanだけを変更する()
    {
        var doc = Doc([Chunk(1, 0, 100)], WithSpeakers(1, 0, 100, ("ab", Sp('a')), ("cd", Sp('b'))));

        var result = TranscriptEditor.AssignSpeakerToSpanAt(doc, new TextPosition(S(1), 3), Sp('c')).Value.Document;

        Assert.Equal(
            [new SpeakerSpan(0, 2, Sp('a')), new SpeakerSpan(2, 2, Sp('c'))],
            result.Segments[0].SpeakerSpans.ToArray());
    }

    [Fact]
    public void 複数Segmentの一括話者変更と未割り当てへの変更()
    {
        var doc = Standard();
        var assigned = TranscriptEditor.AssignSpeaker(doc, [S(1), S(2)], Sp('z')).Value.Document;
        Assert.All(assigned.Segments.Take(2).SelectMany(s => s.Chars), c => Assert.Equal(Sp('z'), c.Speaker));
        Assert.Equal(Sp('a'), assigned.Segments[2].Chars[0].Speaker);

        var cleared = TranscriptEditor.AssignSpeaker(doc, [S(3)], null).Value.Document;
        Assert.All(cleared.Segments[2].Chars, c => Assert.Null(c.Speaker));
    }

    [Fact]
    public void Chunk結合はSegmentの時刻と話者を変えず関連だけを再導出する()
    {
        var doc = Standard();

        var merged = TranscriptEditor.MergeChunks(doc, [C(1), C(2)], _ids).Value;

        var chunk = Assert.Single(merged.Chunks);
        Assert.Equal(new SampleRange(0, 32_000), chunk.Range);
        Assert.Same(doc.Segments[0], merged.Segments[0]); // Segmentはそのまま
        Assert.Equal(doc.Segments.Select(s => s.Range), merged.Segments.Select(s => s.Range));
        Assert.Equal([S(1), S(2), S(3)], merged.SegmentsOf(chunk.Id).Select(s => s.Id));
        Assert.IsType<RepresentativeSpeaker.Mixed>(merged.RepresentativeSpeakerOf(chunk.Id));
        Assert.Equal(LineageKind.ChunkMerge, Assert.Single(merged.Lineage).Kind);
    }

    [Fact]
    public void 接していないChunkは結合しない()
    {
        var doc = Doc([Chunk(1, 0, 10), Chunk(2, 20, 30)]);
        Assert.Equal(Errors.ChunksNotAdjacent, TranscriptEditor.MergeChunks(doc, [C(1), C(2)], _ids).Error.Code);
    }
}
