namespace DesktopAsr.Domain.Timeline;

/// <summary>
/// 原本音声上の整数サンプル位置。音声位置の正本（基本仕様16.3, 16.19.7, 16.35.2）。
/// 秒・表示時刻は <see cref="SampleRate"/> からの派生値であり、システム時計に依存しない。
/// </summary>
public readonly record struct SamplePosition : IComparable<SamplePosition>
{
    public SamplePosition(long value)
    {
        ArgumentOutOfRangeException.ThrowIfNegative(value);
        Value = value;
    }

    public long Value { get; }

    public static SamplePosition Zero => default;

    public static SamplePosition Min(SamplePosition a, SamplePosition b) => a.Value <= b.Value ? a : b;

    public static SamplePosition Max(SamplePosition a, SamplePosition b) => a.Value >= b.Value ? a : b;

    public int CompareTo(SamplePosition other) => Value.CompareTo(other.Value);

    public static bool operator <(SamplePosition left, SamplePosition right) => left.Value < right.Value;

    public static bool operator >(SamplePosition left, SamplePosition right) => left.Value > right.Value;

    public static bool operator <=(SamplePosition left, SamplePosition right) => left.Value <= right.Value;

    public static bool operator >=(SamplePosition left, SamplePosition right) => left.Value >= right.Value;

    public override string ToString() => $"@{Value}";
}

/// <summary>
/// 半開区間 [Start, End) のサンプル範囲。Start &lt; End を必須とし、空の範囲・時間不明の範囲は表現できない。
/// </summary>
public readonly record struct SampleRange
{
    public SampleRange(SamplePosition start, SamplePosition end)
    {
        if (end <= start)
        {
            throw new ArgumentException($"終了位置は開始位置より後である必要があります: [{start.Value}, {end.Value})");
        }

        Start = start;
        End = end;
    }

    public SampleRange(long start, long end)
        : this(new SamplePosition(start), new SamplePosition(end))
    {
    }

    public SamplePosition Start { get; }

    public SamplePosition End { get; }

    public long Length => End.Value - Start.Value;

    /// <summary>重なり（交差）があるか。端点が接するだけの区間は交差しない。</summary>
    public bool Intersects(SampleRange other) => Start < other.End && other.Start < End;

    public bool Contains(SamplePosition position) => Start <= position && position < End;

    /// <summary>両区間を含む最小区間（最小開始〜最大終了）。</summary>
    public SampleRange Hull(SampleRange other) =>
        new(SamplePosition.Min(Start, other.Start), SamplePosition.Max(End, other.End));

    public override string ToString() => $"[{Start.Value}, {End.Value})";
}

/// <summary>サンプルレート（Hz）。</summary>
public readonly record struct SampleRate
{
    public SampleRate(int hertz)
    {
        ArgumentOutOfRangeException.ThrowIfNegativeOrZero(hertz);
        Hertz = hertz;
    }

    public int Hertz { get; }

    /// <summary>サンプル位置を経過時間へ変換する（表示・入出力用の派生値）。100ns単位で切り捨て。</summary>
    public TimeSpan ToElapsed(SamplePosition position) =>
        TimeSpan.FromTicks((long)((Int128)position.Value * TimeSpan.TicksPerSecond / Hertz));

    /// <summary>経過時間から、その時刻を含むサンプル位置を返す（切り捨て）。</summary>
    public SamplePosition FromElapsed(TimeSpan elapsed)
    {
        ArgumentOutOfRangeException.ThrowIfLessThan(elapsed, TimeSpan.Zero);
        return new SamplePosition((long)((Int128)elapsed.Ticks * Hertz / TimeSpan.TicksPerSecond));
    }

    public override string ToString() => $"{Hertz} Hz";
}
