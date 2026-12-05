using System.Collections.Immutable;
using DesktopAsr.Domain.Common;
using DesktopAsr.Domain.Ids;
using DesktopAsr.Domain.Transcript;

namespace DesktopAsr.Domain.Editing;

/// <summary>
/// 文書順で連続するSegment群の置き換え。<see cref="Anchor"/> はブロック直前の「変更されていない」Segment
/// （文書先頭なら null）で、Undo/Redo適用時の位置決めに使う。
/// </summary>
public sealed record SegmentBlockChange(SegmentId? Anchor, ImmutableArray<Segment> Before, ImmutableArray<Segment> After);

/// <summary>
/// 1つの意味的操作による文書変更（Undo/Redoの単位, 基本仕様16.29）。
/// 文書全体のスナップショットではなく、変更されたSegment・Chunk・系譜だけを保持する。
/// これにより、操作後に届いたASRのFinal等（変更範囲外）をUndo/Redoで消さない。
/// </summary>
public sealed record DocumentChange(
    ImmutableArray<SegmentBlockChange> SegmentBlocks,
    ImmutableArray<Chunk> ChunksBefore,
    ImmutableArray<Chunk> ChunksAfter,
    ImmutableArray<LineageRecord> LineageAdded)
{
    public bool IsEmpty => SegmentBlocks.IsEmpty && ChunksBefore.IsEmpty && ChunksAfter.IsEmpty && LineageAdded.IsEmpty;

    /// <summary>変更後のSegment ID（未確定編集の対象範囲判定に使う）。</summary>
    public IEnumerable<SegmentId> SegmentsAfter => SegmentBlocks.SelectMany(b => b.After).Select(s => s.Id);

    /// <summary>
    /// 2つの文書の差分を求める。<paramref name="after"/> は <paramref name="before"/> に編集操作を適用したものであること。
    /// 変更されていないSegmentは同一参照で共有される前提（不変オブジェクト）。
    /// </summary>
    public static DocumentChange Compute(TranscriptDocument before, TranscriptDocument after)
    {
        ArgumentNullException.ThrowIfNull(before);
        ArgumentNullException.ThrowIfNull(after);

        var inBefore = new HashSet<Segment>(before.Segments, ReferenceEqualityComparer.Instance);
        var inAfter = new HashSet<Segment>(after.Segments, ReferenceEqualityComparer.Instance);

        var blocks = ImmutableArray.CreateBuilder<SegmentBlockChange>();
        SegmentId? anchor = null;
        int i = 0, j = 0;
        while (i < before.Segments.Length || j < after.Segments.Length)
        {
            var removed = ImmutableArray.CreateBuilder<Segment>();
            while (i < before.Segments.Length && !inAfter.Contains(before.Segments[i]))
            {
                removed.Add(before.Segments[i++]);
            }

            var added = ImmutableArray.CreateBuilder<Segment>();
            while (j < after.Segments.Length && !inBefore.Contains(after.Segments[j]))
            {
                added.Add(after.Segments[j++]);
            }

            if (removed.Count > 0 || added.Count > 0)
            {
                blocks.Add(new SegmentBlockChange(anchor, removed.ToImmutable(), added.ToImmutable()));
            }

            if (i < before.Segments.Length && j < after.Segments.Length)
            {
                if (!ReferenceEquals(before.Segments[i], after.Segments[j]))
                {
                    throw new InvalidOperationException("Segmentの順序が入れ替わる変更は差分として表現できません。");
                }

                anchor = before.Segments[i].Id;
                i++;
                j++;
            }
        }

        if (after.Lineage.Length < before.Lineage.Length
            || !after.Lineage.Take(before.Lineage.Length).SequenceEqual(before.Lineage, ReferenceEqualityComparer.Instance))
        {
            throw new InvalidOperationException("系譜は追記のみ可能です。");
        }

        return new DocumentChange(
            blocks.ToImmutable(),
            [.. before.Chunks.Except(after.Chunks)],
            [.. after.Chunks.Except(before.Chunks)],
            after.Lineage[before.Lineage.Length..]);
    }

    /// <summary>変更を現在の文書へ適用する（Redo・未確定編集の確定）。</summary>
    public Result<TranscriptDocument> ApplyTo(TranscriptDocument current) => Apply(current, forward: true);

    /// <summary>変更を取り消す（Undo）。</summary>
    public Result<TranscriptDocument> RevertFrom(TranscriptDocument current) => Apply(current, forward: false);

    /// <summary>
    /// 変更範囲が現在の文書で想定どおりの状態であることを検証してから置き換える。
    /// 一致しない場合（他の操作で対象が変化した等）は何も適用せず失敗を返す（基本仕様16.29.4）。
    /// </summary>
    private Result<TranscriptDocument> Apply(TranscriptDocument current, bool forward)
    {
        ArgumentNullException.ThrowIfNull(current);

        var segments = current.Segments.ToList();
        foreach (var block in SegmentBlocks)
        {
            var expected = forward ? block.Before : block.After;
            var replacement = forward ? block.After : block.Before;

            var start = 0;
            if (block.Anchor is { } anchorId)
            {
                var anchorIndex = segments.FindIndex(s => s.Id == anchorId);
                if (anchorIndex < 0)
                {
                    return Conflict($"位置決めに使うSegmentが見つかりません: {anchorId}");
                }

                start = anchorIndex + 1;
            }

            if (start + expected.Length > segments.Count)
            {
                return Conflict("変更対象のSegmentが見つかりません。");
            }

            for (var k = 0; k < expected.Length; k++)
            {
                if (!ReferenceEquals(segments[start + k], expected[k]))
                {
                    return Conflict($"変更対象のSegmentが別の操作で変更されています: {expected[k].Id}");
                }
            }

            segments.RemoveRange(start, expected.Length);
            segments.InsertRange(start, replacement);
        }

        var chunksExpected = forward ? ChunksBefore : ChunksAfter;
        var chunksReplacement = forward ? ChunksAfter : ChunksBefore;
        if (chunksExpected.Any(c => !current.Chunks.Contains(c)))
        {
            return Conflict("変更対象のChunkが別の操作で変更されています。");
        }

        var chunks = current.Chunks.RemoveRange(chunksExpected).AddRange(chunksReplacement);

        ImmutableArray<LineageRecord> lineage;
        if (forward)
        {
            lineage = current.Lineage.AddRange(LineageAdded);
        }
        else
        {
            var removing = new HashSet<LineageRecord>(LineageAdded, ReferenceEqualityComparer.Instance);
            lineage = [.. current.Lineage.Where(l => !removing.Contains(l))];
        }

        var result = TranscriptDocument.Create(current.SampleRate, chunks, segments, lineage);
        return result.IsSuccess ? result : Conflict($"適用後の文書が不変条件を満たしません: {result.Error.Message}");
    }

    private static Result<TranscriptDocument> Conflict(string message) =>
        Result<TranscriptDocument>.Fail(Errors.ChangeConflict, message);
}
