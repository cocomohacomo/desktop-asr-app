using DesktopAsr.Domain.Ids;
using DesktopAsr.Domain.Timeline;

namespace DesktopAsr.Domain.Transcript;

/// <summary>
/// ASR由来の文字単位時刻（char_times）。Final で取得できた場合に限り保持する（基本仕様16.19.5）。
/// 終了位置はライブラリが提供する場合のみ持ち、推測で補わない。
/// </summary>
public sealed record CharAlignment(SamplePosition Start, SamplePosition? End = null);

/// <summary>
/// 本文の1文字（Unicode書記素クラスタ1つ）。
/// 時刻と話者は文字ごとの任意属性であり、null は「未割り当て」を意味する（推測で埋めない）。
/// </summary>
public sealed record TranscriptChar
{
    public TranscriptChar(string text, CharAlignment? alignment = null, SpeakerId? speaker = null)
    {
        ArgumentException.ThrowIfNullOrEmpty(text);
        Text = text;
        Alignment = alignment;
        Speaker = speaker;
    }

    /// <summary>書記素クラスタ1つ分の元のコードポイント列（正規化しない）。</summary>
    public string Text { get; }

    public CharAlignment? Alignment { get; init; }

    public SpeakerId? Speaker { get; init; }
}

/// <summary>
/// 同じ話者属性が連続する文字範囲（speaker span）。Segment の文字列から導出する表示・操作用の値。
/// </summary>
/// <param name="Start">Segment内の開始書記素オフセット。</param>
/// <param name="Length">書記素数（1以上）。</param>
/// <param name="Speaker">話者。null は未割り当て。</param>
public readonly record struct SpeakerSpan(int Start, int Length, SpeakerId? Speaker)
{
    public int End => Start + Length;
}
