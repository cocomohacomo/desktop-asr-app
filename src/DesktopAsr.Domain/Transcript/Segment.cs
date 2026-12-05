using System.Collections.Immutable;
using DesktopAsr.Domain.Common;
using DesktopAsr.Domain.Ids;
using DesktopAsr.Domain.Timeline;
using DesktopAsr.Text;

namespace DesktopAsr.Domain.Transcript;

/// <summary>Segment時間範囲の精度区分（基本仕様16.31, 16.36.1）。</summary>
public enum TimePrecision
{
    /// <summary>Segment固有の時間情報に基づく範囲。</summary>
    Segment = 0,

    /// <summary>生成元Chunkの範囲を代替採用した範囲（Chunk精度）。</summary>
    ChunkFallback = 1,
}

/// <summary>
/// 確定Segment。文字起こし・発話・話者情報の単位。
/// 不変条件: 有効な時間範囲を持つ／1文字以上／改行を含まない／書記素クラスタ列として安定。
/// Chunk関連付け（1件以上）は <see cref="TranscriptDocument"/> が検証する。
/// </summary>
public sealed class Segment
{
    private Segment(
        SegmentId id,
        SampleRange range,
        TimePrecision precision,
        ImmutableArray<TranscriptChar> chars,
        string? language)
    {
        Id = id;
        Range = range;
        Precision = precision;
        Chars = chars;
        Language = language;
        Text = string.Concat(chars.Select(c => c.Text));
    }

    public SegmentId Id { get; }

    /// <summary>原本音声上の時間範囲。時間不明のSegmentは存在しない。</summary>
    public SampleRange Range { get; }

    public TimePrecision Precision { get; }

    /// <summary>本文（書記素クラスタ単位）。</summary>
    public ImmutableArray<TranscriptChar> Chars { get; }

    /// <summary>認識言語（例: "ja"）。不明な場合は null。</summary>
    public string? Language { get; }

    /// <summary>本文の文字列表現。</summary>
    public string Text { get; }

    /// <summary>書記素クラスタ数。</summary>
    public int Length => Chars.Length;

    public static Result<Segment> Create(
        SegmentId id,
        SampleRange range,
        IEnumerable<TranscriptChar> chars,
        TimePrecision precision = TimePrecision.Segment,
        string? language = null)
    {
        ArgumentNullException.ThrowIfNull(chars);
        if (id.Value is null)
        {
            throw new ArgumentException("SegmentId が初期化されていません。", nameof(id));
        }

        if (range == default)
        {
            return Result<Segment>.Fail(Errors.SegmentTimeMissing, "Segmentは有効な時間範囲が必要です。");
        }

        var array = chars.ToImmutableArray();
        if (array.IsEmpty)
        {
            return Result<Segment>.Fail(Errors.SegmentEmpty, "空のSegmentは確定できません。");
        }

        var texts = new string[array.Length];
        for (var i = 0; i < array.Length; i++)
        {
            var text = array[i].Text;
            if (!ReferenceEquals(Graphemes.StripLineBreaks(text), text))
            {
                return Result<Segment>.Fail(Errors.SegmentContainsLineBreak, "Segment内に改行文字は保持できません。");
            }

            texts[i] = text;
        }

        if (!Graphemes.IsStableSequence(texts))
        {
            return Result<Segment>.Fail(
                Errors.GraphemeBoundaryBroken,
                "書記素クラスタの境界が崩れる文字列は確定できません（結合文字等が隣接文字と結合します）。");
        }

        return Result<Segment>.Ok(new Segment(id, range, precision, array, language));
    }

    /// <summary>テキストのみから、全文字に同じ話者を設定したSegmentを作る（時刻なし）。</summary>
    public static Result<Segment> FromText(
        SegmentId id,
        SampleRange range,
        string text,
        SpeakerId? speaker = null,
        TimePrecision precision = TimePrecision.Segment,
        string? language = null)
    {
        ArgumentNullException.ThrowIfNull(text);
        return Create(id, range, Graphemes.Split(text).Select(g => new TranscriptChar(g, speaker: speaker)), precision, language);
    }

    /// <summary>同じ話者属性の連続範囲（speaker span）。</summary>
    public ImmutableArray<SpeakerSpan> SpeakerSpans
    {
        get
        {
            var builder = ImmutableArray.CreateBuilder<SpeakerSpan>();
            var start = 0;
            for (var i = 1; i <= Chars.Length; i++)
            {
                if (i == Chars.Length || Chars[i].Speaker != Chars[start].Speaker)
                {
                    builder.Add(new SpeakerSpan(start, i - start, Chars[start].Speaker));
                    start = i;
                }
            }

            return builder.ToImmutable();
        }
    }

    internal Result<Segment> With(
        SegmentId? id = null,
        SampleRange? range = null,
        TimePrecision? precision = null,
        IEnumerable<TranscriptChar>? chars = null) =>
        Create(id ?? Id, range ?? Range, chars ?? Chars, precision ?? Precision, Language);

    public override string ToString() => $"Segment {Id} {Range} \"{Text}\"";
}
