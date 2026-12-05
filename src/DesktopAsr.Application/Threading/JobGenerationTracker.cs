using DesktopAsr.Domain.Ids;

namespace DesktopAsr.Application.Threading;

/// <summary>
/// Jobごとの現行世代を管理し、キャンセル後・再開後に届いた古い世代のイベントを判定する
/// （基本仕様7, 16.19.2, ロードマップP1-01）。
/// ネイティブ側の処理を即時停止できなくても、世代を進めることで遅延イベントを無効化できる。
/// スレッドセーフ。
/// </summary>
public sealed class JobGenerationTracker
{
    private readonly Lock _lock = new();

    /// <summary>Jobごとの最新世代。キャンセル後も記録を残し、古い世代が復活しないようにする。</summary>
    private readonly Dictionary<JobId, Generation> _latest = [];

    /// <summary>現在実行中（キャンセルされていない）のJob。</summary>
    private readonly HashSet<JobId> _active = [];

    /// <summary>Jobを開始（または再開）し、新しい世代を返す。以前の世代は無効になる。</summary>
    public Generation Start(JobId job)
    {
        lock (_lock)
        {
            var next = _latest.TryGetValue(job, out var gen) ? gen.Next() : Generation.Initial.Next();
            _latest[job] = next;
            _active.Add(job);
            return next;
        }
    }

    /// <summary>Jobをキャンセル・終了する。以後、そのJobのどの世代のイベントも現行とみなさない。</summary>
    public void Invalidate(JobId job)
    {
        lock (_lock)
        {
            _active.Remove(job);
        }
    }

    /// <summary>イベントの世代が現行か。キャンセル済みJob・未知のJob・古い世代は false。</summary>
    public bool IsCurrent(JobId job, Generation generation)
    {
        lock (_lock)
        {
            return _active.Contains(job)
                && _latest.TryGetValue(job, out var latest)
                && latest == generation;
        }
    }
}
