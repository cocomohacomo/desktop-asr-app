using System.Threading.Channels;

namespace DesktopAsr.Application.Threading;

/// <summary>
/// UIスレッド（アプリ状態の単一更新経路）への配送を抽象化する。
/// UIフレームワーク（Avalonia等）側で実装し、コア層はUIフレームワークに依存しない。
/// </summary>
public interface IUiDispatcher
{
    /// <summary>処理をUIスレッドで非同期に実行する。投入順に実行されること。</summary>
    Task InvokeAsync(Action action);
}

/// <summary>
/// 任意のスレッド（ASRコールバック・録音スレッド等）から投入されたイベントを、
/// 投入順を保ったまま <see cref="IUiDispatcher"/> 上の単一ハンドラへ届ける（ロードマップP1-01）。
/// <list type="bullet">
/// <item>投入側は待たずに戻る（コールバック内で重い処理・同期UI更新をしない）。</item>
/// <item>イベントは破棄しない（Finalを欠落させない）。Partialの集約はASR層の責務。</item>
/// <item>UI外スレッドからUI状態を直接変更しない。</item>
/// <item>ハンドラの例外は <c>onHandlerError</c> へ渡し、後続イベントの配送を続ける。</item>
/// </list>
/// 投入するイベントは、コールバック外で有効な値（アプリ所有のコピー）であること。
/// </summary>
public sealed class OrderedEventPump<TEvent> : IAsyncDisposable
{
    private readonly Channel<TEvent> _channel = Channel.CreateUnbounded<TEvent>(
        new UnboundedChannelOptions { SingleReader = true, SingleWriter = false });

    private readonly IUiDispatcher _dispatcher;
    private readonly Action<TEvent> _handler;
    private readonly Action<Exception> _onHandlerError;
    private readonly Task _pump;
    private long _pending;

    public OrderedEventPump(IUiDispatcher dispatcher, Action<TEvent> handler, Action<Exception> onHandlerError)
    {
        ArgumentNullException.ThrowIfNull(dispatcher);
        ArgumentNullException.ThrowIfNull(handler);
        ArgumentNullException.ThrowIfNull(onHandlerError);
        _dispatcher = dispatcher;
        _handler = handler;
        _onHandlerError = onHandlerError;
        _pump = Task.Run(PumpAsync);
    }

    /// <summary>未配送のイベント数（滞留の計測用）。</summary>
    public long PendingCount => Interlocked.Read(ref _pending);

    /// <summary>イベントを投入する。完了後（Dispose後）は false。</summary>
    public bool Post(TEvent item)
    {
        if (_channel.Writer.TryWrite(item))
        {
            Interlocked.Increment(ref _pending);
            return true;
        }

        return false;
    }

    /// <summary>新規投入を締め切り、投入済みイベントをすべて配送し終えるまで待つ。</summary>
    public async ValueTask DisposeAsync()
    {
        _channel.Writer.TryComplete();
        await _pump.ConfigureAwait(false);
    }

    private async Task PumpAsync()
    {
        await foreach (var item in _channel.Reader.ReadAllAsync().ConfigureAwait(false))
        {
            await _dispatcher.InvokeAsync(() =>
            {
                try
                {
                    _handler(item);
                }
#pragma warning disable CA1031 // 1件のハンドラ例外で配送全体を止めない
                catch (Exception ex)
#pragma warning restore CA1031
                {
                    _onHandlerError(ex);
                }
            }).ConfigureAwait(false);
            Interlocked.Decrement(ref _pending);
        }
    }
}
