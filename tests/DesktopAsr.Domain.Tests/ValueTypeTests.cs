using DesktopAsr.Domain.Ids;
using DesktopAsr.Domain.Recognition;
using DesktopAsr.Domain.Timeline;

namespace DesktopAsr.Domain.Tests;

public class IdTests
{
    [Theory]
    [InlineData("abcdefghij012345", true)]
    [InlineData("ABCDEFGHIJ012345", false)] // 大文字不可
    [InlineData("abcdefghij01234", false)]  // 15文字
    [InlineData("abcdefghij0123456", false)] // 17文字
    [InlineData("abcdefghij01234-", false)]
    [InlineData(null, false)]
    public void ID形式は16文字の英数字小文字(string? value, bool valid) =>
        Assert.Equal(valid, EntityIdFormat.IsValid(value));

    [Fact]
    public void 不正な形式のIDは作れない() =>
        Assert.Throws<ArgumentException>(() => new SegmentId("short"));

    [Fact]
    public void 乱数IDは形式を満たし重複時に再生成する()
    {
        var taken = new HashSet<string>();
        var rejected = 0;
        var id = RandomIdSource.Shared.NewId(candidate =>
        {
            if (rejected < 3)
            {
                rejected++;
                taken.Add(candidate);
                return true;
            }

            return taken.Contains(candidate);
        });

        Assert.True(EntityIdFormat.IsValid(id));
        Assert.DoesNotContain(id, taken);
        Assert.Equal(3, rejected);
    }

    [Fact]
    public void 世代は単調増加する()
    {
        var g = Generation.Initial;
        Assert.True(g.Next() > g);
        Assert.Equal(2, g.Next().Next().Value);
    }
}

public class TimelineTests
{
    [Fact]
    public void 範囲は開始より後の終了を必須とする()
    {
        Assert.Throws<ArgumentException>(() => new SampleRange(10, 10));
        Assert.Throws<ArgumentException>(() => new SampleRange(10, 5));
        Assert.Throws<ArgumentOutOfRangeException>(() => new SampleRange(-1, 5));
    }

    [Theory]
    [InlineData(0, 10, 5, 15, true)]
    [InlineData(0, 10, 10, 20, false)] // 接するだけでは交差しない
    [InlineData(0, 10, 2, 3, true)]
    [InlineData(5, 15, 0, 10, true)]
    public void 交差判定は半開区間(long a0, long a1, long b0, long b1, bool expected)
    {
        Assert.Equal(expected, new SampleRange(a0, a1).Intersects(new SampleRange(b0, b1)));
        Assert.Equal(expected, new SampleRange(b0, b1).Intersects(new SampleRange(a0, a1)));
    }

    [Fact]
    public void 経過時間はサンプル位置からの派生値()
    {
        var rate = new SampleRate(16_000);
        Assert.Equal(TimeSpan.FromMilliseconds(1_234), rate.ToElapsed(new SamplePosition(19_744)));
        Assert.Equal(new SamplePosition(19_744), rate.FromElapsed(TimeSpan.FromMilliseconds(1_234)));
    }

    [Fact]
    public void 長時間音声でも桁あふれしない()
    {
        var rate = new SampleRate(192_000);
        var hundredHours = new SamplePosition(192_000L * 3600 * 100);
        Assert.Equal(TimeSpan.FromHours(100), rate.ToElapsed(hundredHours));
    }
}

public class RecognitionWindowTests
{
    [Fact]
    public void 音声先頭ではNullChunkが前区間になりASR入力に含まれない()
    {
        var window = new RecognitionWindow(
            new ContextSlot.Null(),
            new SampleRange(0, 100),
            new ContextSlot.Audio(new SampleRange(100, 200)));

        Assert.False(window.Before.HasAudio);
        Assert.Equal(new SampleRange(0, 200), window.InputRange);
    }

    [Fact]
    public void 前後区間は対象区間に接している必要がある() =>
        Assert.Throws<ArgumentException>(() => new RecognitionWindow(
            new ContextSlot.Audio(new SampleRange(0, 90)),
            new SampleRange(100, 200),
            new ContextSlot.Null()));
}
