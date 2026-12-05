using System.Collections.Immutable;
using DesktopAsr.Domain.Common;
using DesktopAsr.Domain.Ids;
using DesktopAsr.Domain.Timeline;
using DesktopAsr.Domain.Transcript;
using DesktopAsr.Text;

namespace DesktopAsr.Domain.Editing;

/// <summary>
/// 本文・Segment・Chunk の編集操作（純粋関数）。
/// どの操作も、結果が不変条件を満たさない場合は失敗を返し、入力文書を変更しない（全体ロールバック）。
/// </summary>
public static class TranscriptEditor
{
    // ---------------------------------------------------------------- 文字編集（基本仕様16.21.2, 16.24.3, 16.25）

    /// <summary>
    /// キャレット位置へ文字列を挿入する。改行は除去し、挿入位置のSegmentへ所属させる。
    /// 追加文字の時刻は未割り当て。話者は直前文字（先頭なら直後文字）の話者を継承する。
    /// </summary>
    public static Result<EditResult> Insert(TranscriptDocument document, TextPosition position, string text)
    {
        ArgumentNullException.ThrowIfNull(document);
        ArgumentNullException.ThrowIfNull(text);

        var located = Locate(document, position);
        if (!located.IsSuccess)
        {
            return Result<EditResult>.Fail(located.Error);
        }

        var (index, segment) = located.Value;
        var clusters = Graphemes.Split(Graphemes.StripLineBreaks(text));
        if (clusters.IsEmpty)
        {
            return Result<EditResult>.Ok(new EditResult(document, position));
        }

        var inherited = position.Offset > 0
            ? segment.Chars[position.Offset - 1].Speaker
            : segment.Chars[0].Speaker;

        var inserted = clusters.Select(g => new TranscriptChar(g, alignment: null, speaker: inherited));
        var chars = segment.Chars.InsertRange(position.Offset, inserted);

        return segment.With(chars: chars)
            .Then(updated => document.With(segments: document.Segments.SetItem(index, updated)))
            .Then(doc => Result<EditResult>.Ok(new EditResult(doc, position with { Offset = position.Offset + clusters.Length })));
    }

    /// <summary>
    /// 文字範囲を削除する。Segmentをまたいでもよい。削除文字の時刻・話者のみ除去し、
    /// 空になったSegmentは削除する。隣接Segmentは自動統合しない。
    /// </summary>
    public static Result<EditResult> Delete(TranscriptDocument document, TextRange range)
    {
        ArgumentNullException.ThrowIfNull(document);

        var checkedRange = ValidateRange(document, range);
        if (!checkedRange.IsSuccess)
        {
            return Result<EditResult>.Fail(checkedRange.Error);
        }

        var (first, last) = checkedRange.Value;
        if (first == last && range.Start.Offset == range.End.Offset)
        {
            return Result<EditResult>.Ok(new EditResult(document, range.Start));
        }

        var segments = document.Segments.ToBuilder();
        var firstSurvives = false;
        var lastSurvives = false;
        for (var i = last; i >= first; i--)
        {
            var segment = document.Segments[i];
            var from = i == first ? range.Start.Offset : 0;
            var to = i == last ? range.End.Offset : segment.Length;
            var chars = segment.Chars.RemoveRange(from, to - from);
            if (chars.IsEmpty)
            {
                segments.RemoveAt(i);
                continue;
            }

            var updated = segment.With(chars: chars);
            if (!updated.IsSuccess)
            {
                return Result<EditResult>.Fail(updated.Error);
            }

            segments[i] = updated.Value;
            firstSurvives |= i == first;
            lastSurvives |= i == last;
        }

        // 先頭Segmentが残れば削除開始位置、なければ末尾Segmentの先頭。どちらもなければ挿入先なし。
        TextPosition? caret = firstSurvives
            ? range.Start
            : lastSurvives ? new TextPosition(range.End.Segment, 0) : null;

        return document.With(segments: segments.ToImmutable())
            .Then(doc => Result<EditResult>.Ok(new EditResult(doc, caret)));
    }

    /// <summary>
    /// 範囲を文字列で置き換える（選択中の入力・貼り付け）。削除と挿入は一体で成功・失敗する。
    /// 範囲内のSegmentがすべて空になり挿入先がない場合は、操作全体を確定しない。
    /// </summary>
    public static Result<EditResult> Replace(TranscriptDocument document, TextRange range, string text)
    {
        ArgumentNullException.ThrowIfNull(text);
        return Delete(document, range).Then(deleted =>
        {
            if (Graphemes.StripLineBreaks(text).Length == 0)
            {
                return Result<EditResult>.Ok(deleted);
            }

            return deleted.Caret is { } caret
                ? Insert(deleted.Document, caret, text)
                : Result<EditResult>.Fail(
                    Errors.NoTargetSegment,
                    "選択範囲のSegmentがすべて削除されるため、入力文字の所属先Segmentがありません。");
        });
    }

    // ---------------------------------------------------------------- Segment構造編集（基本仕様16.21.7, 16.22.3）

    /// <summary>
    /// キャレット位置でSegmentを分割する。両側に新しいIDを発行し、系譜を記録する。
    /// 時間範囲は、Segment精度なら右側先頭文字の文字時刻を境界とし、決定できない場合は分割しない。
    /// Chunk精度（代替時間）のSegmentは、両側が同じChunk範囲を共有する（基本仕様16.31）。
    /// </summary>
    public static Result<EditResult> SplitSegment(TranscriptDocument document, TextPosition position, IIdSource ids)
    {
        ArgumentNullException.ThrowIfNull(document);
        ArgumentNullException.ThrowIfNull(ids);

        var located = Locate(document, position);
        if (!located.IsSuccess)
        {
            return Result<EditResult>.Fail(located.Error);
        }

        var (index, segment) = located.Value;
        if (position.Offset <= 0 || position.Offset >= segment.Length)
        {
            return Result<EditResult>.Fail(Errors.SplitAtEdge, "Segmentの先頭・末尾では分割できません（空Segmentを作らない）。");
        }

        var leftChars = segment.Chars[..position.Offset];
        var rightChars = segment.Chars[position.Offset..];

        var ranges = SplitRanges(segment, leftChars, rightChars);
        if (!ranges.IsSuccess)
        {
            return Result<EditResult>.Fail(ranges.Error);
        }

        var leftId = NewSegmentId(document, ids);
        var rightId = NewSegmentId(document, ids, leftId.Value);
        var left = Segment.Create(leftId, ranges.Value.Left, leftChars, segment.Precision, segment.Language);
        var right = Segment.Create(rightId, ranges.Value.Right, rightChars, segment.Precision, segment.Language);
        if (!left.IsSuccess)
        {
            return Result<EditResult>.Fail(left.Error);
        }

        if (!right.IsSuccess)
        {
            return Result<EditResult>.Fail(right.Error);
        }

        var segments = document.Segments.RemoveAt(index).InsertRange(index, ImmutableArray.Create(left.Value, right.Value));
        var lineage = new LineageRecord(LineageKind.SegmentSplit, [segment.Id.Value], [leftId.Value, rightId.Value]);
        return document.With(segments: segments, appendLineage: [lineage])
            .Then(doc => Result<EditResult>.Ok(new EditResult(doc, new TextPosition(rightId, 0))));
    }

    /// <summary>
    /// 文書順で連続するSegmentを1つに結合する。文字・文字時刻・話者は文字順に統合し、
    /// 時間範囲は元Segmentの最小開始〜最大終了とする。新しいIDを発行し、系譜を記録する。
    /// </summary>
    public static Result<EditResult> MergeSegments(TranscriptDocument document, IReadOnlyList<SegmentId> segmentIds, IIdSource ids)
    {
        ArgumentNullException.ThrowIfNull(document);
        ArgumentNullException.ThrowIfNull(segmentIds);
        ArgumentNullException.ThrowIfNull(ids);

        if (segmentIds.Count < 2)
        {
            return Result<EditResult>.Fail(Errors.MergeTooFew, "結合には2つ以上のSegmentが必要です。");
        }

        var indexes = new List<int>(segmentIds.Count);
        foreach (var id in segmentIds)
        {
            var i = document.IndexOf(id);
            if (i < 0)
            {
                return Result<EditResult>.Fail(Errors.UnknownSegment, $"Segmentがありません: {id}");
            }

            indexes.Add(i);
        }

        indexes.Sort();
        for (var k = 1; k < indexes.Count; k++)
        {
            if (indexes[k] != indexes[k - 1] + 1)
            {
                return Result<EditResult>.Fail(
                    Errors.MergeNotAdjacent,
                    "隣接していないSegmentは結合できません（間のSegmentを暗黙に結合しない）。");
            }
        }

        var sources = indexes.Select(i => document.Segments[i]).ToList();
        var range = sources.Skip(1).Aggregate(sources[0].Range, (acc, s) => acc.Hull(s.Range));
        var precision = sources.All(s => s.Precision == TimePrecision.Segment)
            ? TimePrecision.Segment
            : TimePrecision.ChunkFallback;
        var language = sources.Select(s => s.Language).Distinct().Count() == 1 ? sources[0].Language : null;

        var mergedId = NewSegmentId(document, ids);
        var merged = Segment.Create(mergedId, range, sources.SelectMany(s => s.Chars), precision, language);
        if (!merged.IsSuccess)
        {
            return Result<EditResult>.Fail(merged.Error);
        }

        var segments = document.Segments.RemoveRange(indexes[0], indexes.Count).Insert(indexes[0], merged.Value);
        var lineage = new LineageRecord(
            LineageKind.SegmentMerge,
            [.. sources.Select(s => s.Id.Value)],
            [mergedId.Value]);

        return document.With(segments: segments, appendLineage: [lineage])
            .Then(doc => Result<EditResult>.Ok(new EditResult(doc, new TextPosition(mergedId, sources[0].Length))));
    }

    /// <summary>
    /// 選択Segmentを、文書順で連続するグループに分ける（基本仕様16.22 #13: 非連続の間を暗黙に結合しない）。
    /// </summary>
    public static IReadOnlyList<IReadOnlyList<SegmentId>> GroupContiguous(TranscriptDocument document, IEnumerable<SegmentId> selection)
    {
        ArgumentNullException.ThrowIfNull(document);
        ArgumentNullException.ThrowIfNull(selection);

        var groups = new List<IReadOnlyList<SegmentId>>();
        List<SegmentId>? current = null;
        var previous = -2;
        foreach (var index in selection.Select(document.IndexOf).Where(i => i >= 0).Distinct().Order())
        {
            if (index != previous + 1 || current is null)
            {
                current = [];
                groups.Add(current);
            }

            current.Add(document.Segments[index].Id);
            previous = index;
        }

        return groups;
    }

    // ---------------------------------------------------------------- 話者操作（基本仕様16.22.2, 16.29.2）

    /// <summary>指定Segmentの全文字の話者を変更する（null は未割り当て）。対象全体で1操作。</summary>
    public static Result<EditResult> AssignSpeaker(TranscriptDocument document, IEnumerable<SegmentId> segmentIds, SpeakerId? speaker)
    {
        ArgumentNullException.ThrowIfNull(document);
        ArgumentNullException.ThrowIfNull(segmentIds);

        var segments = document.Segments.ToBuilder();
        foreach (var id in segmentIds.Distinct())
        {
            var index = document.IndexOf(id);
            if (index < 0)
            {
                return Result<EditResult>.Fail(Errors.UnknownSegment, $"Segmentがありません: {id}");
            }

            var segment = document.Segments[index];
            var updated = segment.With(chars: segment.Chars.Select(c => c.Speaker == speaker ? c : c with { Speaker = speaker }));
            if (!updated.IsSuccess)
            {
                return Result<EditResult>.Fail(updated.Error);
            }

            segments[index] = updated.Value;
        }

        return document.With(segments: segments.ToImmutable())
            .Then(doc => Result<EditResult>.Ok(new EditResult(doc, null)));
    }

    /// <summary>
    /// キャレットが属する speaker span だけの話者を変更する（基本仕様16.22 #8）。
    /// キャレットが文字間にある場合は直前文字（先頭なら先頭文字）の span を対象とする。
    /// </summary>
    public static Result<EditResult> AssignSpeakerToSpanAt(TranscriptDocument document, TextPosition position, SpeakerId? speaker)
    {
        var located = Locate(document, position);
        if (!located.IsSuccess)
        {
            return Result<EditResult>.Fail(located.Error);
        }

        var (index, segment) = located.Value;
        var charIndex = Math.Max(0, position.Offset - 1);
        var span = segment.SpeakerSpans.First(s => s.Start <= charIndex && charIndex < s.End);
        var chars = segment.Chars.ToBuilder();
        for (var i = span.Start; i < span.End; i++)
        {
            chars[i] = chars[i] with { Speaker = speaker };
        }

        return segment.With(chars: chars.ToImmutable())
            .Then(updated => document.With(segments: document.Segments.SetItem(index, updated)))
            .Then(doc => Result<EditResult>.Ok(new EditResult(doc, position)));
    }

    // ---------------------------------------------------------------- Chunk構造（基本仕様6.5, 16.3, 16.18.2）

    /// <summary>
    /// 隣接（端点が接する）Chunkを結合する。Segmentは変更せず、関連は時間範囲の交差から再導出される。
    /// 時刻のオフセット加算・再基準化は行わない。再認識との一体化は P3-02 で扱う。
    /// </summary>
    public static Result<TranscriptDocument> MergeChunks(TranscriptDocument document, IReadOnlyList<ChunkId> chunkIds, IIdSource ids)
    {
        ArgumentNullException.ThrowIfNull(document);
        ArgumentNullException.ThrowIfNull(chunkIds);
        ArgumentNullException.ThrowIfNull(ids);

        if (chunkIds.Count < 2)
        {
            return Result<TranscriptDocument>.Fail(Errors.MergeTooFew, "結合には2つ以上のChunkが必要です。");
        }

        var targets = new List<Chunk>();
        foreach (var id in chunkIds.Distinct())
        {
            var chunk = document.FindChunk(id);
            if (chunk is null)
            {
                return Result<TranscriptDocument>.Fail(Errors.UnknownChunk, $"Chunkがありません: {id}");
            }

            targets.Add(chunk);
        }

        targets.Sort((a, b) => a.Range.Start.CompareTo(b.Range.Start));
        for (var k = 1; k < targets.Count; k++)
        {
            if (targets[k - 1].Range.End != targets[k].Range.Start)
            {
                return Result<TranscriptDocument>.Fail(Errors.ChunksNotAdjacent, "隣接していないChunkは結合できません。");
            }
        }

        var mergedId = new ChunkId(ids.NewId(document.IsIdTaken));
        var merged = new Chunk(mergedId, new SampleRange(targets[0].Range.Start, targets[^1].Range.End));
        var chunks = document.Chunks.RemoveAll(targets.Contains).Add(merged);
        var lineage = new LineageRecord(LineageKind.ChunkMerge, [.. targets.Select(c => c.Id.Value)], [mergedId.Value]);
        return document.With(chunks: chunks, appendLineage: [lineage]);
    }

    // ---------------------------------------------------------------- 内部

    private static Result<(int Index, Segment Segment)> Locate(TranscriptDocument document, TextPosition position)
    {
        var index = document.IndexOf(position.Segment);
        if (index < 0)
        {
            return Result<(int, Segment)>.Fail(Errors.UnknownSegment, $"Segmentがありません: {position.Segment}");
        }

        var segment = document.Segments[index];
        if (position.Offset < 0 || position.Offset > segment.Length)
        {
            return Result<(int, Segment)>.Fail(Errors.InvalidPosition, $"位置がSegmentの範囲外です: {position}");
        }

        return Result<(int, Segment)>.Ok((index, segment));
    }

    private static Result<(int First, int Last)> ValidateRange(TranscriptDocument document, TextRange range)
    {
        var start = Locate(document, range.Start);
        var end = Locate(document, range.End);
        if (!start.IsSuccess)
        {
            return Result<(int, int)>.Fail(start.Error);
        }

        if (!end.IsSuccess)
        {
            return Result<(int, int)>.Fail(end.Error);
        }

        var first = start.Value.Index;
        var last = end.Value.Index;
        if (first > last || (first == last && range.Start.Offset > range.End.Offset))
        {
            return Result<(int, int)>.Fail(Errors.InvalidRange, "範囲の開始が終了より後ろにあります。");
        }

        return Result<(int, int)>.Ok((first, last));
    }

    private static Result<(SampleRange Left, SampleRange Right)> SplitRanges(
        Segment segment,
        ImmutableArray<TranscriptChar> left,
        ImmutableArray<TranscriptChar> right)
    {
        if (segment.Precision == TimePrecision.ChunkFallback)
        {
            return Result<(SampleRange, SampleRange)>.Ok((segment.Range, segment.Range));
        }

        var undetermined = Result<(SampleRange, SampleRange)>.Fail(
            Errors.SplitTimeUndetermined,
            "分割位置の音声時刻を既存の文字時刻から決定できないため分割できません（時刻を推測しない）。");

        if (right[0].Alignment is not { } boundaryAlignment)
        {
            return undetermined;
        }

        var boundary = boundaryAlignment.Start;
        if (boundary <= segment.Range.Start || boundary >= segment.Range.End)
        {
            return undetermined;
        }

        // 文字時刻の順序が分割位置と矛盾する場合も確定しない。
        if (left.Any(c => c.Alignment is { } a && a.Start >= boundary)
            || right.Any(c => c.Alignment is { } a && a.Start < boundary))
        {
            return undetermined;
        }

        return Result<(SampleRange, SampleRange)>.Ok((
            new SampleRange(segment.Range.Start, boundary),
            new SampleRange(boundary, segment.Range.End)));
    }

    private static SegmentId NewSegmentId(TranscriptDocument document, IIdSource ids, params string[] reserved) =>
        new(ids.NewId(id => document.IsIdTaken(id) || reserved.Contains(id)));
}
