using System.Collections.Concurrent;
using DesktopAsr.Application.Threading;
using DesktopAsr.Domain.Ids;

namespace DesktopAsr.Application.Tests;

/// <summary>単一スレッドで処理を順に実行するテスト用ディスパッチャ（UIスレッドの代役）。</summary>
internal sealed class SingleThreadDispatcher : IUiDispatcher, IDisposable
{
    private readonly BlockingCollection<(Action Action, TaskCompletionSource Done)> _queue = [];
    private readonly Thread _thread;

    public SingleThreadDispatcher()
    {
        _thread = new Thread(() =>
        {
            foreach (var (action, done) in _queue.GetConsumingEnumerable())
            {
                action();
                done.SetResult();
            }
        })
        { IsBackground = true, Name = "fake-ui" };
        _thread.Start();
    }

    public int ThreadId => _thread.ManagedThreadId;

    public Task InvokeAsync(Action action)
    {
        var done = new TaskCompletionSource(TaskCreationOptions.RunContinuationsAsynchronously);
        _queue.Add((action, done));
        return done.Task;
    }

    public void Dispose()
    {
        _queue.CompleteAdding();
        _thread.Join();
        _queue.Dispose();
    }
}

/// <summary>ロードマップP1-01 / AT-006: 世代管理とイベント配送。</summary>
public class ThreadingTests
{
    private static readonly JobId Job = new("job0000000000001");

    [Fact]
    public void AT006_キャンセル後と再開後の古い世代のイベントは現行とみなさない()
    {
        var tracker = new JobGenerationTracker();
        var first = tracker.Start(Job);
        Assert.True(tracker.IsCurrent(Job, first));

        tracker.Invalidate(Job);
        Assert.False(tracker.IsCurrent(Job, first)); // キャンセル後の遅延イベント

        var second = tracker.Start(Job);
        Assert.True(second > first);
        Assert.False(tracker.IsCurrent(Job, first)); // 再開後に届いた旧世代イベント
        Assert.True(tracker.IsCurrent(Job, second));
    }

    [Fact]
    public void 未知のJobのイベントは現行とみなさない() =>
        Assert.False(new JobGenerationTracker().IsCurrent(Job, new Generation(1)));

    [Fact]
    public async Task 複数スレッドからの投入を欠落なく投入順にUIスレッドで処理する()
    {
        using var dispatcher = new SingleThreadDispatcher();
        var received = new List<(int Producer, int Seq)>();
        var wrongThread = 0;

        var pump = new OrderedEventPump<(int, int)>(dispatcher, e =>
        {
            if (Environment.CurrentManagedThreadId != dispatcher.ThreadId)
            {
                Interlocked.Increment(ref wrongThread);
            }

            received.Add(e); // UIスレッドのみが触るため同期不要
        },
        ex => Assert.Fail(ex.ToString()));

        const int producers = 4;
        const int perProducer = 2_000;
        await Task.WhenAll(Enumerable.Range(0, producers).Select(p => Task.Run(() =>
        {
            for (var i = 0; i < perProducer; i++)
            {
                Assert.True(pump.Post((p, i)));
            }
        })));

        await pump.DisposeAsync();

        Assert.Equal(0, wrongThread);
        Assert.Equal(producers * perProducer, received.Count);
        foreach (var group in received.GroupBy(r => r.Producer))
        {
            Assert.Equal(Enumerable.Range(0, perProducer), group.Select(g => g.Seq)); // 投入元ごとの順序を維持
        }

        Assert.Equal(0, pump.PendingCount);
        Assert.False(pump.Post((9, 9))); // 締め切り後は受け付けない
    }

    [Fact]
    public async Task ハンドラの例外で配送を止めない()
    {
        using var dispatcher = new SingleThreadDispatcher();
        var handled = new List<int>();
        var errors = new List<Exception>();
        var pump = new OrderedEventPump<int>(
            dispatcher,
            e =>
            {
                if (e == 2)
                {
                    throw new InvalidOperationException("boom");
                }

                handled.Add(e);
            },
            errors.Add);

        foreach (var i in Enumerable.Range(1, 4))
        {
            pump.Post(i);
        }

        await pump.DisposeAsync();

        Assert.Equal([1, 3, 4], handled);
        Assert.Single(errors);
    }
}
