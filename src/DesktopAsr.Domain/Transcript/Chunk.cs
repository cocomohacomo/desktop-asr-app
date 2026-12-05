using DesktopAsr.Domain.Ids;
using DesktopAsr.Domain.Timeline;

namespace DesktopAsr.Domain.Transcript;

/// <summary>
/// 永続Chunk（音声区間の管理単位）。必ず原本音声上の時間範囲を持つ。
/// 音声を持たない Null Chunk は永続Chunkではなく、再認識コンテキストの空要素として
/// <see cref="Recognition.RecognitionWindow"/> で表す（基本仕様16.2, 16.19.6）。
/// </summary>
public sealed record Chunk(ChunkId Id, SampleRange Range)
{
    public override string ToString() => $"Chunk {Id} {Range}";
}

/// <summary>Chunkの代表話者（補助情報）。Segment単位の話者情報から導出し、Segmentを上書きしない。</summary>
public abstract record RepresentativeSpeaker
{
    private RepresentativeSpeaker()
    {
    }

    /// <summary>関連する全文字が同じ話者。</summary>
    public sealed record Uniform(SpeakerId Speaker) : RepresentativeSpeaker;

    /// <summary>複数の話者が含まれる。</summary>
    public sealed record Mixed(IReadOnlyList<SpeakerId> Speakers) : RepresentativeSpeaker;

    /// <summary>関連Segmentがない、または未割り当ての文字を含み一意に決まらない。</summary>
    public sealed record Unknown : RepresentativeSpeaker;
}

/// <summary>ID系譜の操作種別。</summary>
public enum LineageKind
{
    SegmentSplit,
    SegmentMerge,
    ChunkMerge,
}

/// <summary>
/// 旧IDと新IDの対応（基本仕様6.2, 16.22 #15）。通常の編集画面では表示せず、履歴・詳細で参照する。
/// </summary>
public sealed record LineageRecord(LineageKind Kind, IReadOnlyList<string> SourceIds, IReadOnlyList<string> ResultIds);
