using DesktopAsr.Domain.Ids;
using DesktopAsr.Domain.Timeline;
using DesktopAsr.Domain.Transcript;
using DesktopAsr.Text;

namespace DesktopAsr.Domain.Tests;

/// <summary>決定的なIDを返すテスト用ID供給源。</summary>
internal sealed class SequentialIdSource(string prefix = "n") : IIdSource
{
    private int _next;

    public string NewId(Func<string, bool> isTaken)
    {
        string id;
        do
        {
            id = prefix + (++_next).ToString("D" + (EntityIdFormat.Length - prefix.Length), System.Globalization.CultureInfo.InvariantCulture);
        }
        while (isTaken(id));

        return id;
    }
}

/// <summary>テスト用の文書組み立てヘルパー。</summary>
internal static class TestDoc
{
    public static readonly SampleRate Rate = new(16_000);

    public static ChunkId C(int n) => new($"c{n:D15}");

    public static SegmentId S(int n) => new($"s{n:D15}");

    public static SpeakerId Sp(char name) => new(new string(name, EntityIdFormat.Length));

    public static Chunk Chunk(int n, long start, long end) => new(C(n), new SampleRange(start, end));

    public static Segment Seg(int n, long start, long end, string text, SpeakerId? speaker = null) =>
        Segment.FromText(S(n), new SampleRange(start, end), text, speaker).Value;

    /// <summary>各文字に等間隔の文字時刻を付けたSegment（テスト用。製品コードでは推測で時刻を付けない）。</summary>
    public static Segment Aligned(int n, long start, long end, string text, SpeakerId? speaker = null)
    {
        var clusters = Graphemes.Split(text);
        var step = (end - start) / clusters.Length;
        var chars = clusters.Select((g, i) => new TranscriptChar(
            g,
            new CharAlignment(new SamplePosition(start + (i * step))),
            speaker));
        return Segment.Create(S(n), new SampleRange(start, end), chars).Value;
    }

    public static Segment WithSpeakers(int n, long start, long end, params (string Text, SpeakerId? Speaker)[] parts)
    {
        var chars = parts.SelectMany(p => Graphemes.Split(p.Text).Select(g => new TranscriptChar(g, speaker: p.Speaker)));
        return Segment.Create(S(n), new SampleRange(start, end), chars).Value;
    }

    public static TranscriptDocument Doc(IEnumerable<Chunk> chunks, params Segment[] segments) =>
        TranscriptDocument.Create(Rate, chunks, segments).Value;

    /// <summary>Chunk 1: [0,16000) / Chunk 2: [16000,32000) に、Segment 1〜3 を置いた標準文書。</summary>
    public static TranscriptDocument Standard() => Doc(
        [Chunk(1, 0, 16_000), Chunk(2, 16_000, 32_000)],
        Seg(1, 0, 8_000, "こんにちは", Sp('a')),
        Seg(2, 8_000, 20_000, "今日は", Sp('b')),
        Seg(3, 20_000, 32_000, "晴れです", Sp('a')));

    public static string Texts(TranscriptDocument doc) => string.Join("|", doc.Segments.Select(s => s.Text));
}
