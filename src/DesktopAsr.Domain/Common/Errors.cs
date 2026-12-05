namespace DesktopAsr.Domain.Common;

/// <summary><see cref="DomainError.Code"/> の定数。UI文言・ログ・テストから参照する。</summary>
public static class Errors
{
    public const string SegmentTimeMissing = "segment.time_missing";
    public const string SegmentEmpty = "segment.empty";
    public const string SegmentContainsLineBreak = "segment.line_break";
    public const string SegmentWithoutChunk = "segment.no_chunk";
    public const string GraphemeBoundaryBroken = "text.grapheme_boundary";
    public const string DuplicateId = "document.duplicate_id";
    public const string ChunksOverlap = "document.chunks_overlap";
    public const string SampleRateMismatch = "document.sample_rate_mismatch";

    public const string UnknownSegment = "edit.unknown_segment";
    public const string UnknownChunk = "edit.unknown_chunk";
    public const string InvalidPosition = "edit.invalid_position";
    public const string InvalidRange = "edit.invalid_range";
    public const string NoTargetSegment = "edit.no_target_segment";
    public const string SplitAtEdge = "edit.split_at_edge";
    public const string SplitTimeUndetermined = "edit.split_time_undetermined";
    public const string MergeNotAdjacent = "edit.merge_not_adjacent";
    public const string MergeTooFew = "edit.merge_too_few";
    public const string ChunksNotAdjacent = "edit.chunks_not_adjacent";
    public const string PendingEditOutsideScope = "edit.pending_outside_scope";

    public const string ChangeConflict = "history.conflict";
    public const string NothingToUndo = "history.nothing_to_undo";
    public const string NothingToRedo = "history.nothing_to_redo";
}
