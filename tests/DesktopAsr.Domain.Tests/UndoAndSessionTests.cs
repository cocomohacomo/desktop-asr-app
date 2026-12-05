using DesktopAsr.Domain.Common;
using DesktopAsr.Domain.Editing;
using DesktopAsr.Domain.Transcript;
using static DesktopAsr.Domain.Tests.TestDoc;

namespace DesktopAsr.Domain.Tests;

/// <summary>基本仕様9.1, 16.21.1, 16.22.1, 16.29 / AT-005: Undo/Redoと未確定編集。</summary>
public class UndoAndSessionTests
{
    private readonly SequentialIdSource _ids = new();

    /// <summary>録音中に新しいFinalが届いた状況を模擬する（末尾にSegmentを追加）。</summary>
    private static TranscriptDocument AppendFinal(TranscriptDocument doc, int n, string text)
    {
        var chunk = Chunk(100 + n, 100_000 + (n * 1_000), 100_000 + ((n + 1) * 1_000));
        return TranscriptDocument.Create(
            doc.SampleRate,
            doc.Chunks.Add(chunk),
            doc.Segments.Add(Seg(n, chunk.Range.Start.Value, chunk.Range.End.Value, text)),
            doc.Lineage).Value;
    }

    [Fact]
    public void 分割のUndoはIDと系譜と時刻を含めて復元しRedoで再適用する()
    {
        var history = new UndoHistory();
        var doc = Doc([Chunk(1, 0, 16_000)], Aligned(1, 0, 16_000, "abcd", Sp('a')));
        var split = TranscriptEditor.SplitSegment(doc, new TextPosition(S(1), 2), _ids).Value.Document;
        history.Record("Segment分割", DocumentChange.Compute(doc, split));

        var undone = history.Undo(split).Value;
        Assert.Same(doc.Segments[0], undone.Segments.Single());
        Assert.Empty(undone.Lineage);

        var redone = history.Redo(undone).Value;
        Assert.Equal(split.Segments.Select(s => s.Id), redone.Segments.Select(s => s.Id));
        Assert.Single(redone.Lineage);
    }

    [Fact]
    public void Undoは操作後に届いた範囲外のFinalを消さない()
    {
        var history = new UndoHistory();
        var doc = Standard();
        var merged = TranscriptEditor.MergeSegments(doc, [S(1), S(2)], _ids).Value.Document;
        history.Record("Segment結合", DocumentChange.Compute(doc, merged));

        var withFinal = AppendFinal(merged, 50, "新しい発話");
        var undone = history.Undo(withFinal).Value;

        Assert.Equal("こんにちは|今日は|晴れです|新しい発話", Texts(undone));
    }

    [Fact]
    public void 対象が別の操作で変わっている場合のUndoは適用せず履歴も維持する()
    {
        var history = new UndoHistory();
        var doc = Standard();
        var edited = TranscriptEditor.Insert(doc, new TextPosition(S(2), 0), "X").Value.Document;
        history.Record("編集", DocumentChange.Compute(doc, edited));

        // 同じSegmentが別経路（例: 再認識）で置き換わった
        var replaced = TranscriptEditor.Insert(edited, new TextPosition(S(2), 0), "Y").Value.Document;

        var result = history.Undo(replaced);

        Assert.Equal(Errors.ChangeConflict, result.Error.Code);
        Assert.True(history.CanUndo);
        Assert.False(history.CanRedo);
    }

    [Fact]
    public void 新しい操作はRedoを破棄し空の変更は記録しない()
    {
        var history = new UndoHistory();
        var doc = Standard();
        var a = TranscriptEditor.Insert(doc, new TextPosition(S(1), 0), "A").Value.Document;
        history.Record("A", DocumentChange.Compute(doc, a));
        var undone = history.Undo(a).Value;
        Assert.True(history.CanRedo);

        history.Record("空", DocumentChange.Compute(undone, undone));
        Assert.True(history.CanRedo);

        var b = TranscriptEditor.Insert(undone, new TextPosition(S(1), 0), "B").Value.Document;
        history.Record("B", DocumentChange.Compute(undone, b));
        Assert.False(history.CanRedo);
    }

    [Fact]
    public void 未確定編集はEnterで1つのUndo単位として確定する()
    {
        var history = new UndoHistory();
        var doc = Standard();
        var session = EditSession.Begin(doc, new TextPosition(S(2), 3));

        session.Insert("も");
        session.Insert("快晴");
        Assert.Equal("今日は", doc.Segments[1].Text); // 確定前は元文書に反映しない

        var (committed, change) = session.Commit(doc).Value;
        history.Record("本文編集", change);
        Assert.Equal("こんにちは|今日はも快晴|晴れです", Texts(committed));

        Assert.Equal("こんにちは|今日は|晴れです", Texts(history.Undo(committed).Value));
    }

    [Fact]
    public void Escでは確定せず編集開始時点のまま()
    {
        var doc = Standard();
        var session = EditSession.Begin(doc, new TextPosition(S(1), 0));
        session.Insert("XYZ");

        // 破棄 = セッションを捨てて Base を使い続ける
        Assert.Same(doc, session.Base);
        Assert.Equal("XYZこんにちは", session.Working.Segments[0].Text);
    }

    [Fact]
    public void 未確定編集中は対象外Segmentへキャレットを移動できない()
    {
        var doc = Standard();
        var session = EditSession.Begin(doc, new TextPosition(S(1), 0));
        Assert.True(session.CanMoveCaretTo(new TextPosition(S(3), 0))); // 変更前は移動可

        session.Insert("X");

        Assert.True(session.CanMoveCaretTo(new TextPosition(S(1), 3)));
        var moved = session.MoveCaret(new TextPosition(S(3), 0));
        Assert.Equal(Errors.PendingEditOutsideScope, moved.Error.Code);
        Assert.Equal(new TextPosition(S(1), 1), session.Caret);
    }

    [Fact]
    public void 未確定編集中は対象外Segmentの編集を拒否する()
    {
        var doc = Standard();
        var session = EditSession.Begin(doc, new TextPosition(S(1), 0));
        session.Insert("X");

        var result = session.Delete(new TextRange(new TextPosition(S(3), 0), new TextPosition(S(3), 1)));

        Assert.Equal(Errors.PendingEditOutsideScope, result.Error.Code);
        Assert.Equal("晴れです", session.Working.Segments[2].Text);
    }

    [Fact]
    public void AT005_編集中に届いたFinalは確定時も保持され編集もASRで上書きされない()
    {
        var doc = Standard();
        var session = EditSession.Begin(doc, new TextPosition(S(3), 4));
        session.Insert("ね");

        var current = AppendFinal(doc, 50, "続きの発話");
        var (committed, _) = session.Commit(current).Value;

        Assert.Equal("こんにちは|今日は|晴れですね|続きの発話", Texts(committed));
    }

    [Fact]
    public void 範囲選択の削除で複数Segmentにまたがる未確定編集も1単位で確定する()
    {
        var history = new UndoHistory();
        var doc = Standard();
        var session = EditSession.Begin(doc, new TextPosition(S(1), 3));

        session.Replace(new TextRange(new TextPosition(S(1), 3), new TextPosition(S(2), 2)), "、明日");
        Assert.True(session.CanMoveCaretTo(new TextPosition(S(2), 0)));

        var (committed, change) = session.Commit(doc).Value;
        history.Record("本文編集", change);

        Assert.Equal("こんに、明日|は|晴れです", Texts(committed));
        Assert.Equal(Texts(doc), Texts(history.Undo(committed).Value));
    }
}
