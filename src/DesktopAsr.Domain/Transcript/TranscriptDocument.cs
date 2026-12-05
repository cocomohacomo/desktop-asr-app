using System.Collections.Immutable;
using DesktopAsr.Domain.Common;
using DesktopAsr.Domain.Ids;
using DesktopAsr.Domain.Timeline;

namespace DesktopAsr.Domain.Transcript;

/// <summary>
/// プロジェクトの本文・Chunk構造の不変スナップショット。
/// <para>不変条件（基本仕様16.24.2, 16.30, 16.35.2, 16.36.1）:</para>
/// <list type="bullet">
/// <item>Chunk・Segment の ID は一意。</item>
/// <item>Chunk は開始位置順に並び、互いに重ならない。</item>
/// <item>すべての Segment は時間範囲の交差により1つ以上の Chunk と関連する。</item>
/// </list>
/// ChunkとSegmentの関連は保持せず、時間範囲の交差から都度導出する（多対多）。
/// </summary>
public sealed class TranscriptDocument
{
    private readonly ImmutableDictionary<SegmentId, int> _segmentIndex;

    private TranscriptDocument(
        SampleRate sampleRate,
        ImmutableArray<Chunk> chunks,
        ImmutableArray<Segment> segments,
        ImmutableArray<LineageRecord> lineage,
        ImmutableDictionary<SegmentId, int> segmentIndex)
    {
        SampleRate = sampleRate;
        Chunks = chunks;
        Segments = segments;
        Lineage = lineage;
        _segmentIndex = segmentIndex;
    }

    public SampleRate SampleRate { get; }

    /// <summary>開始位置順のChunk。</summary>
    public ImmutableArray<Chunk> Chunks { get; }

    /// <summary>本文の並び順（文書順）のSegment。同時発話では時間範囲が重なり得る。</summary>
    public ImmutableArray<Segment> Segments { get; }

    /// <summary>ID系譜（追記のみ）。</summary>
    public ImmutableArray<LineageRecord> Lineage { get; }

    public static Result<TranscriptDocument> Create(
        SampleRate sampleRate,
        IEnumerable<Chunk> chunks,
        IEnumerable<Segment> segments,
        IEnumerable<LineageRecord>? lineage = null)
    {
        ArgumentNullException.ThrowIfNull(chunks);
        ArgumentNullException.ThrowIfNull(segments);

        var chunkArray = chunks.OrderBy(c => c.Range.Start).ToImmutableArray();
        var segmentArray = segments.ToImmutableArray();

        var chunkIds = new HashSet<ChunkId>();
        for (var i = 0; i < chunkArray.Length; i++)
        {
            if (chunkArray[i].Id.Value is null || chunkArray[i].Range == default)
            {
                throw new ArgumentException("初期化されていないChunkが含まれています。", nameof(chunks));
            }

            if (!chunkIds.Add(chunkArray[i].Id))
            {
                return Result<TranscriptDocument>.Fail(Errors.DuplicateId, $"Chunk ID が重複しています: {chunkArray[i].Id}");
            }

            if (i > 0 && chunkArray[i - 1].Range.Intersects(chunkArray[i].Range))
            {
                return Result<TranscriptDocument>.Fail(
                    Errors.ChunksOverlap,
                    $"Chunkの範囲が重なっています: {chunkArray[i - 1]} / {chunkArray[i]}");
            }
        }

        var index = ImmutableDictionary.CreateBuilder<SegmentId, int>();
        for (var i = 0; i < segmentArray.Length; i++)
        {
            var segment = segmentArray[i];
            if (!index.TryAdd(segment.Id, i))
            {
                return Result<TranscriptDocument>.Fail(Errors.DuplicateId, $"Segment ID が重複しています: {segment.Id}");
            }

            if (!AnyIntersecting(chunkArray, segment.Range))
            {
                return Result<TranscriptDocument>.Fail(
                    Errors.SegmentWithoutChunk,
                    $"Segmentに関連するChunkがありません（時間範囲が交差するChunkが必要）: {segment.Id} {segment.Range}");
            }
        }

        return Result<TranscriptDocument>.Ok(new TranscriptDocument(
            sampleRate,
            chunkArray,
            segmentArray,
            (lineage ?? []).ToImmutableArray(),
            index.ToImmutable()));
    }

    public static TranscriptDocument Empty(SampleRate sampleRate) =>
        Create(sampleRate, [], []).Value;

    public bool Contains(SegmentId id) => _segmentIndex.ContainsKey(id);

    /// <summary>文書順のインデックス。存在しない場合は -1。</summary>
    public int IndexOf(SegmentId id) => _segmentIndex.TryGetValue(id, out var i) ? i : -1;

    public Segment? FindSegment(SegmentId id) => _segmentIndex.TryGetValue(id, out var i) ? Segments[i] : null;

    public Chunk? FindChunk(ChunkId id)
    {
        foreach (var chunk in Chunks)
        {
            if (chunk.Id == id)
            {
                return chunk;
            }
        }

        return null;
    }

    /// <summary>IDが文書内（Chunk・Segment・系譜の旧ID含む）で使用済みか。新規ID生成時の重複検査に使う。</summary>
    public bool IsIdTaken(string id)
    {
        if (Chunks.Any(c => c.Id.Value == id) || Segments.Any(s => s.Id.Value == id))
        {
            return true;
        }

        return Lineage.Any(l => l.SourceIds.Contains(id) || l.ResultIds.Contains(id));
    }

    /// <summary>範囲と交差するChunk（開始位置順）。</summary>
    public ImmutableArray<Chunk> ChunksIntersecting(SampleRange range) =>
        [.. Chunks.Where(c => c.Range.Intersects(range))];

    /// <summary>Segmentに関連するChunk（時間範囲の交差から導出）。</summary>
    public ImmutableArray<Chunk> ChunksOf(SegmentId id)
    {
        var segment = FindSegment(id) ?? throw new ArgumentException($"Segmentがありません: {id}", nameof(id));
        return ChunksIntersecting(segment.Range);
    }

    /// <summary>Chunkに関連するSegment（文書順）。</summary>
    public ImmutableArray<Segment> SegmentsOf(ChunkId id)
    {
        var chunk = FindChunk(id) ?? throw new ArgumentException($"Chunkがありません: {id}", nameof(id));
        return [.. Segments.Where(s => s.Range.Intersects(chunk.Range))];
    }

    /// <summary>Chunkの代表話者（補助情報）。</summary>
    public RepresentativeSpeaker RepresentativeSpeakerOf(ChunkId id)
    {
        var segments = SegmentsOf(id);
        var speakers = new List<SpeakerId>();
        var hasUnassigned = false;
        foreach (var c in segments.SelectMany(s => s.Chars))
        {
            if (c.Speaker is { } speaker)
            {
                if (!speakers.Contains(speaker))
                {
                    speakers.Add(speaker);
                }
            }
            else
            {
                hasUnassigned = true;
            }
        }

        return speakers.Count switch
        {
            >= 2 => new RepresentativeSpeaker.Mixed(speakers),
            1 when !hasUnassigned => new RepresentativeSpeaker.Uniform(speakers[0]),
            _ => new RepresentativeSpeaker.Unknown(),
        };
    }

    internal Result<TranscriptDocument> With(
        IEnumerable<Segment>? segments = null,
        IEnumerable<Chunk>? chunks = null,
        IEnumerable<LineageRecord>? appendLineage = null) =>
        Create(
            SampleRate,
            chunks ?? Chunks,
            segments ?? Segments,
            appendLineage is null ? Lineage : Lineage.AddRange(appendLineage));

    internal Result<TranscriptDocument> WithLineage(IEnumerable<LineageRecord> lineage) =>
        Create(SampleRate, Chunks, Segments, lineage);

    private static bool AnyIntersecting(ImmutableArray<Chunk> chunks, SampleRange range)
    {
        foreach (var chunk in chunks)
        {
            if (chunk.Range.Intersects(range))
            {
                return true;
            }
        }

        return false;
    }
}
