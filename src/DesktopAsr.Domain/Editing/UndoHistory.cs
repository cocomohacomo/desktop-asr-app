using DesktopAsr.Domain.Common;
using DesktopAsr.Domain.Transcript;

namespace DesktopAsr.Domain.Editing;

/// <summary>Undo/Redoの1単位。</summary>
public sealed record UndoEntry(string Label, DocumentChange Change);

/// <summary>
/// アプリセッション内のUndo/Redoスタック（基本仕様9.1, 16.29）。永続化しない。
/// 保存・Backup・表示状態はここへ記録しない。適用に失敗した場合はスタックも文書も変えない。
/// </summary>
public sealed class UndoHistory
{
    private readonly Stack<UndoEntry> _undo = new();
    private readonly Stack<UndoEntry> _redo = new();

    public bool CanUndo => _undo.Count > 0;

    public bool CanRedo => _redo.Count > 0;

    public UndoEntry? PeekUndo => _undo.Count > 0 ? _undo.Peek() : null;

    public UndoEntry? PeekRedo => _redo.Count > 0 ? _redo.Peek() : null;

    /// <summary>確定した操作を記録する。空の変更は記録しない。新しい操作はRedoスタックを破棄する。</summary>
    public void Record(string label, DocumentChange change)
    {
        ArgumentException.ThrowIfNullOrEmpty(label);
        ArgumentNullException.ThrowIfNull(change);
        if (change.IsEmpty)
        {
            return;
        }

        _undo.Push(new UndoEntry(label, change));
        _redo.Clear();
    }

    public Result<TranscriptDocument> Undo(TranscriptDocument current)
    {
        if (!_undo.TryPeek(out var entry))
        {
            return Result<TranscriptDocument>.Fail(Errors.NothingToUndo, "取り消せる操作がありません。");
        }

        var result = entry.Change.RevertFrom(current);
        if (result.IsSuccess)
        {
            _redo.Push(_undo.Pop());
        }

        return result;
    }

    public Result<TranscriptDocument> Redo(TranscriptDocument current)
    {
        if (!_redo.TryPeek(out var entry))
        {
            return Result<TranscriptDocument>.Fail(Errors.NothingToRedo, "やり直せる操作がありません。");
        }

        var result = entry.Change.ApplyTo(current);
        if (result.IsSuccess)
        {
            _undo.Push(_redo.Pop());
        }

        return result;
    }

    /// <summary>プロジェクトを閉じる等でセッション内履歴を破棄する。</summary>
    public void Clear()
    {
        _undo.Clear();
        _redo.Clear();
    }
}
