using DesktopAsr.Domain.Timeline;

namespace DesktopAsr.Domain.Recognition;

/// <summary>
/// 3チャンク再認識コンテキストの1要素（基本仕様16.2, 16.19.6）。
/// 音声の先頭・末尾で音声が存在しない側は <see cref="Null"/> で表し、音声・時間・永続Chunkを持たない。
/// </summary>
public abstract record ContextSlot
{
    private ContextSlot()
    {
    }

    /// <summary>音声を持たない空要素。再生・デコード・ASR入力の対象にしない。</summary>
    public sealed record Null : ContextSlot;

    /// <summary>音声範囲を持つ要素。</summary>
    public sealed record Audio(SampleRange Range) : ContextSlot;

    public bool HasAudio => this is Audio;
}

/// <summary>
/// 再認識の「前・対象・後」3区間。保存済みの物理Chunk構造とは区別する認識コンテキスト。
/// 対象区間は必ず音声を持つ。前後は対象と隙間なく接し、音声がない側は Null とする。
/// 短区間の拡張・既存境界の再構成は P3-02 で実装する。
/// </summary>
public sealed record RecognitionWindow
{
    public RecognitionWindow(ContextSlot before, SampleRange target, ContextSlot after)
    {
        ArgumentNullException.ThrowIfNull(before);
        ArgumentNullException.ThrowIfNull(after);
        if (target == default)
        {
            throw new ArgumentException("対象区間には音声範囲が必要です。", nameof(target));
        }

        if (before is ContextSlot.Audio b && b.Range.End != target.Start)
        {
            throw new ArgumentException("前区間は対象区間の開始位置で接している必要があります。", nameof(before));
        }

        if (after is ContextSlot.Audio a && a.Range.Start != target.End)
        {
            throw new ArgumentException("後区間は対象区間の終了位置で接している必要があります。", nameof(after));
        }

        Before = before;
        Target = target;
        After = after;
    }

    public ContextSlot Before { get; }

    public SampleRange Target { get; }

    public ContextSlot After { get; }

    /// <summary>ASRへ入力する音声範囲（Null要素は含まない）。</summary>
    public SampleRange InputRange => new(
        Before is ContextSlot.Audio b ? b.Range.Start : Target.Start,
        After is ContextSlot.Audio a ? a.Range.End : Target.End);
}
