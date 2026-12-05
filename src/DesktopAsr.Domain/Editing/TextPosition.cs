using DesktopAsr.Domain.Ids;
using DesktopAsr.Domain.Transcript;

namespace DesktopAsr.Domain.Editing;

/// <summary>
/// 本文上の論理位置。Segmentと、そのSegment内の書記素オフセット（0〜Length）で表す。
/// 表示上の折り返し・行には依存しない（基本仕様16.24.1）。
/// Segment境界上の位置は「どちらのSegmentに属するか」を Segment で明示する。
/// </summary>
public readonly record struct TextPosition(SegmentId Segment, int Offset)
{
    public override string ToString() => $"{Segment}:{Offset}";
}

/// <summary>文字範囲（Start ≦ End、文書順）。</summary>
public readonly record struct TextRange(TextPosition Start, TextPosition End);

/// <summary>編集結果。新しい文書と、編集後のキャレット論理位置（挿入先がない場合は null）。</summary>
public sealed record EditResult(TranscriptDocument Document, TextPosition? Caret);
