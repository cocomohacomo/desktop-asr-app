using DesktopAsr.Domain.Common;
using DesktopAsr.Domain.Ids;
using DesktopAsr.Domain.Transcript;

namespace DesktopAsr.Domain.Editing;

/// <summary>
/// 未確定の本文編集（基本仕様16.21.1, 16.22.1）。
/// <list type="bullet">
/// <item>編集は作業用コピーにだけ適用し、Enter（<see cref="Commit"/>）で確定、Esc（破棄）で編集開始時点へ戻る。</item>
/// <item>フォーカス移動・再生等で暗黙に確定しない（このクラスは明示的な Commit 以外で確定しない）。</item>
/// <item>未確定の変更がある間、編集対象外のSegmentへのキャレット移動を抑止する。</item>
/// <item>確定は1つのUndo単位。確定時は編集中に届いた変更範囲外の更新（ASRのFinal等）を保持したまま適用する。</item>
/// </list>
/// </summary>
public sealed class EditSession
{
    private EditSession(TranscriptDocument baseDocument, TextPosition caret)
    {
        Base = baseDocument;
        Working = baseDocument;
        Caret = caret;
    }

    /// <summary>編集開始時点の文書。</summary>
    public TranscriptDocument Base { get; }

    /// <summary>未確定の変更を含む作業用文書（表示用）。</summary>
    public TranscriptDocument Working { get; private set; }

    public TextPosition? Caret { get; private set; }

    public bool HasChanges => !ReferenceEquals(Base, Working);

    /// <summary>未確定の変更を含むSegment（作業用文書上のID）。</summary>
    public IReadOnlySet<SegmentId> Scope => HasChanges
        ? DocumentChange.Compute(Base, Working).SegmentsAfter.ToHashSet()
        : new HashSet<SegmentId>();

    public static EditSession Begin(TranscriptDocument document, TextPosition caret)
    {
        ArgumentNullException.ThrowIfNull(document);
        return new EditSession(document, caret);
    }

    /// <summary>
    /// キャレットを移動できるか。未確定の変更がない、または移動先が未確定変更のSegment内なら可。
    /// </summary>
    public bool CanMoveCaretTo(TextPosition position) =>
        Working.Contains(position.Segment) && (!HasChanges || Scope.Contains(position.Segment));

    public Result<TextPosition> MoveCaret(TextPosition position)
    {
        if (!CanMoveCaretTo(position))
        {
            return Result<TextPosition>.Fail(
                Errors.PendingEditOutsideScope,
                "未確定の編集があります。Enterで確定するか、Escで取り消してから移動してください。");
        }

        Caret = position;
        return Result<TextPosition>.Ok(position);
    }

    public Result<EditResult> Insert(string text) =>
        Caret is { } caret
            ? Apply(TranscriptEditor.Insert(Working, caret, text))
            : NoCaret();

    public Result<EditResult> Delete(TextRange range) =>
        Apply(TranscriptEditor.Delete(Working, range));

    public Result<EditResult> Replace(TextRange range, string text) =>
        Apply(TranscriptEditor.Replace(Working, range, text));

    /// <summary>
    /// 未確定の変更を <paramref name="current"/>（編集中に他の更新が入った可能性のある最新文書）へ確定する。
    /// 戻り値の変更をUndo履歴へ1単位として記録する。
    /// </summary>
    public Result<(TranscriptDocument Document, DocumentChange Change)> Commit(TranscriptDocument current)
    {
        ArgumentNullException.ThrowIfNull(current);
        var change = DocumentChange.Compute(Base, Working);
        return change.ApplyTo(current).Then(doc => Result<(TranscriptDocument, DocumentChange)>.Ok((doc, change)));
    }

    private Result<EditResult> Apply(Result<EditResult> result)
    {
        if (!result.IsSuccess)
        {
            return result;
        }

        var scopeBefore = HasChanges ? Scope : null;
        var candidate = result.Value.Document;
        if (scopeBefore is not null)
        {
            // 未確定の変更がある間は、編集対象外のSegmentへ変更を広げない。
            var touched = DocumentChange.Compute(Working, candidate).SegmentBlocks.SelectMany(b => b.Before).Select(s => s.Id);
            if (touched.Any(id => !scopeBefore.Contains(id)))
            {
                return Result<EditResult>.Fail(
                    Errors.PendingEditOutsideScope,
                    "未確定の編集がある間は、他のSegmentを編集できません。Enterで確定するかEscで取り消してください。");
            }
        }

        Working = candidate;
        Caret = result.Value.Caret;
        return result;
    }

    private static Result<EditResult> NoCaret() =>
        Result<EditResult>.Fail(Errors.NoTargetSegment, "キャレット位置がありません。");
}
