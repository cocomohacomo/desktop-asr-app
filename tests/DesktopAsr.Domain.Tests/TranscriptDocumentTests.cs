using DesktopAsr.Domain.Common;
using DesktopAsr.Domain.Ids;
using DesktopAsr.Domain.Timeline;
using DesktopAsr.Domain.Transcript;
using static DesktopAsr.Domain.Tests.TestDoc;

namespace DesktopAsr.Domain.Tests;

/// <summary>基本仕様16.24.2, 16.30, 16.36.1: Segmentの時間・Chunk関連の不変条件。</summary>
public class TranscriptDocumentTests
{
    [Fact]
    public void Chunkと交差しないSegmentは確定できない()
    {
        var result = TranscriptDocument.Create(
            Rate,
            [Chunk(1, 0, 1_000)],
            [Seg(1, 2_000, 3_000, "孤立")]);

        Assert.False(result.IsSuccess);
        Assert.Equal(Errors.SegmentWithoutChunk, result.Error.Code);
    }

    [Fact]
    public void 時間範囲のないSegmentは作れない()
    {
        var result = Segment.Create(S(1), default, [new TranscriptChar("あ")]);
        Assert.Equal(Errors.SegmentTimeMissing, result.Error.Code);
    }

    [Fact]
    public void 空のSegmentは作れない() =>
        Assert.Equal(Errors.SegmentEmpty, Segment.FromText(S(1), new SampleRange(0, 10), "").Error.Code);

    [Fact]
    public void 改行を含むSegmentは作れない() =>
        Assert.Equal(
            Errors.SegmentContainsLineBreak,
            Segment.Create(S(1), new SampleRange(0, 10), [new TranscriptChar("\n")]).Error.Code);

    [Fact]
    public void 書記素境界が崩れる文字列のSegmentは作れない() =>
        Assert.Equal(
            Errors.GraphemeBoundaryBroken,
            Segment.Create(S(1), new SampleRange(0, 10), [new TranscriptChar("e"), new TranscriptChar("\u0301")]).Error.Code);

    [Fact]
    public void IDの重複とChunkの重なりは拒否する()
    {
        Assert.Equal(
            Errors.DuplicateId,
            TranscriptDocument.Create(Rate, [Chunk(1, 0, 10), Chunk(1, 10, 20)], []).Error.Code);
        Assert.Equal(
            Errors.ChunksOverlap,
            TranscriptDocument.Create(Rate, [Chunk(1, 0, 10), Chunk(2, 5, 20)], []).Error.Code);
        Assert.Equal(
            Errors.DuplicateId,
            TranscriptDocument.Create(Rate, [Chunk(1, 0, 10)], [Seg(1, 0, 5, "a"), Seg(1, 5, 10, "b")]).Error.Code);
    }

    [Fact]
    public void ChunkとSegmentは時間範囲の交差から多対多で関連する()
    {
        var doc = Standard();

        // Segment 2 [8000,20000) は Chunk 1, 2 の両方にまたがる
        Assert.Equal([C(1), C(2)], doc.ChunksOf(S(2)).Select(c => c.Id));

        // Chunk 1 には Segment 1, 2、Chunk 2 には Segment 2, 3
        Assert.Equal([S(1), S(2)], doc.SegmentsOf(C(1)).Select(s => s.Id));
        Assert.Equal([S(2), S(3)], doc.SegmentsOf(C(2)).Select(s => s.Id));
    }

    [Fact]
    public void 同時発話は時間範囲が重なる複数Segmentとして保持できる()
    {
        var doc = Doc(
            [Chunk(1, 0, 10_000)],
            Seg(1, 0, 6_000, "はい", Sp('a')),
            Seg(2, 4_000, 9_000, "ええ", Sp('b')));

        Assert.Equal(2, doc.Segments.Length);
        Assert.Equal(Sp('a'), doc.Segments[0].Chars[0].Speaker);
        Assert.Equal(Sp('b'), doc.Segments[1].Chars[0].Speaker);
    }

    [Fact]
    public void Chunkの代表話者はSegment話者から導出する補助情報()
    {
        var doc = Doc(
            [Chunk(1, 0, 10), Chunk(2, 10, 20), Chunk(3, 20, 30), Chunk(4, 30, 40)],
            Seg(1, 0, 10, "あ", Sp('a')),
            Seg(2, 10, 15, "い", Sp('a')),
            Seg(3, 15, 20, "う", Sp('b')),
            Seg(4, 20, 30, "え"));

        Assert.Equal(new RepresentativeSpeaker.Uniform(Sp('a')), doc.RepresentativeSpeakerOf(C(1)));
        var mixed = Assert.IsType<RepresentativeSpeaker.Mixed>(doc.RepresentativeSpeakerOf(C(2)));
        Assert.Equal([Sp('a'), Sp('b')], mixed.Speakers);
        Assert.IsType<RepresentativeSpeaker.Unknown>(doc.RepresentativeSpeakerOf(C(3))); // 未割り当て
        Assert.IsType<RepresentativeSpeaker.Unknown>(doc.RepresentativeSpeakerOf(C(4))); // Segmentなし
    }

    [Fact]
    public void speaker_spanは同じ話者の連続範囲として導出される()
    {
        var segment = WithSpeakers(1, 0, 100, ("ab", Sp('a')), ("cd", Sp('b')), ("e", null));
        Assert.Equal(
            [new SpeakerSpan(0, 2, Sp('a')), new SpeakerSpan(2, 2, Sp('b')), new SpeakerSpan(4, 1, null)],
            segment.SpeakerSpans.ToArray());
    }

    [Fact]
    public void 使用済みIDには系譜の旧IDも含む()
    {
        var doc = TranscriptDocument.Create(
            Rate,
            [Chunk(1, 0, 10)],
            [Seg(1, 0, 10, "a")],
            [new LineageRecord(LineageKind.SegmentMerge, ["oldoldoldoldold1"], [S(1).Value])]).Value;

        Assert.True(doc.IsIdTaken("oldoldoldoldold1"));
        Assert.True(doc.IsIdTaken(S(1).Value));
        Assert.True(doc.IsIdTaken(C(1).Value));
        Assert.False(doc.IsIdTaken(new SegmentId("zzzzzzzzzzzzzzzz").Value));
    }
}
