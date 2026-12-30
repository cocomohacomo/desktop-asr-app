//! 任意のスレッドから投入されたイベントを、投入順のまま単一のハンドラへ届ける。
//!
//! - 投入側は通常は待たずに戻る（ASRコールバック内で重い処理・同期的な状態更新をしない）。
//! - イベントは破棄しない（Finalを欠落させない）。Partialの集約はASR層の責務。
//! - 滞留には上限がある（[`EventPumpLimits`], MEM-002）。上限を超えると投入側を
//!   空きが出るまで待たせる（捨てない背圧）。配送スレッド自身からの投入は待たせない
//!   （ハンドラ内の追加投入で自分を待つデッドロックを避ける）。1件だけなら上限より大きくても受け付ける。
//! - 停止の手順（GPT-ROBUST-002）: [`EventPump::begin_shutdown`] で上限待ちを解き（待っていた投入も
//!   捨てずに受理する）、投入側のスレッドを終わらせてから [`EventPump::close`] /
//!   [`EventPump::close_within`] で締め切って配送し終えるのを待つ。上限待ちのまま停止が止まらない。
//! - 配送スレッドを作れなければ構築は `Err`（panic しない, GPT-ROBUST-003A）。
//! - ハンドラは専用スレッド（アプリ状態の単一更新経路）で順に実行する。
//! - ハンドラのpanicは `on_panic` へ渡し、後続イベントの配送を続ける。
//!
//! 投入するイベントは、コールバック外で有効な値（アプリ所有のコピー）であること。

use messages::tr;
use std::any::Any;
use std::cell::Cell;
use std::collections::HashMap;
use std::fmt;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle, ThreadId};
use std::time::{Duration, Instant};

/// 配送待ちの上限（MEM-002）。どちらかを超えると投入側を待たせる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EventPumpLimits {
    /// 未完了イベント数の上限（1以上）。
    pub max_pending: u64,
    /// 未完了 payload の概算バイト数の上限（文字列・配列の長さから数えた概算。
    /// allocator の実使用量やキューの節点は含まない, GPT-REV-004）。
    pub max_pending_bytes: u64,
    /// 停止中（[`EventPump::begin_shutdown`] の後）に、上限で投入側を待たせてよい時間の合計
    /// （GPT-REV-003）。使い切った後は待たせずに受理し（Final を捨てない）、上限を超えた数を
    /// [`EventPumpStats::shutdown_overflow`] に数える。
    pub shutdown_wait: Duration,
}

impl Default for EventPumpLimits {
    /// Final は1件数百バイト程度なので、通常の録音では届かない大きさにしてある。
    fn default() -> Self {
        Self {
            max_pending: 4096,
            max_pending_bytes: 32 * 1024 * 1024,
            shutdown_wait: Duration::from_secs(1),
        }
    }
}

impl EventPumpLimits {
    /// 上限なし（試験・計測用）。
    pub const UNBOUNDED: Self = Self {
        max_pending: u64::MAX,
        max_pending_bytes: u64::MAX,
        shutdown_wait: Duration::ZERO,
    };

    fn is_full(&self, pending: u64, pending_bytes: u64, bytes: u64) -> bool {
        pending > 0
            && (pending >= self.max_pending.max(1)
                || pending_bytes.saturating_add(bytes) > self.max_pending_bytes)
    }
}

struct Shared<E> {
    sender: Mutex<Option<Sender<(u64, E)>>>,
    /// 空きが出た・締め切った（`sender` のロックで待つ）。
    space: Condvar,
    limits: EventPumpLimits,
    /// 停止中: 上限で待たせるのは [`EventPumpLimits::shutdown_wait`] の残りの間だけ
    /// （[`EventPump::begin_shutdown`]）。
    shutting_down: AtomicBool,
    /// 停止中に待ってよい残りの時間（ナノ秒）。
    shutdown_wait_left: AtomicU64,
    /// 停止中に上限を超えて受理した数。
    shutdown_overflow: AtomicU64,
    worker_thread: std::sync::OnceLock<ThreadId>,
    blocked_posts: AtomicU64,
    blocked_nanos: AtomicU64,
    posted: AtomicU64,
    completed: AtomicU64,
    pending: AtomicU64,
    accepted: AtomicU64,
    completed_count: AtomicU64,
    handler_panics: AtomicU64,
    pending_bytes: AtomicU64,
    peak_pending_bytes: AtomicU64,
    size_of: Arc<dyn Fn(&E) -> u64 + Send + Sync>,
    drain_lock: Mutex<()>,
    drained: Condvar,
    /// 未配送数の最大値（滞留の計測。Final を捨てない無界キューの監視用, R25-2）。
    peak: AtomicU64,
    /// Enqueue timestamps retained until handler completion for end-to-end age metrics.
    queued_at: Mutex<HashMap<u64, (Instant, u64)>>,
}

/// `EventPump` の累積・滞留メトリクス。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EventPumpStats {
    pub accepted: u64,
    pub completed: u64,
    pub handler_panics: u64,
    pub pending: u64,
    pub peak_pending: u64,
    pub pending_payload_bytes: u64,
    pub peak_pending_payload_bytes: u64,
    pub oldest_pending_age: Duration,
    /// 上限に達して投入側が待った回数と合計時間（背圧の計測）。
    pub blocked_posts: u64,
    pub blocked_time: Duration,
    /// 停止中に、待ってよい時間を使い切って上限を超えて受理した数（GPT-REV-003）。
    pub shutdown_overflow: u64,
}

/// イベントの投入口。複製して各スレッドへ渡せる。
pub struct EventPoster<E> {
    shared: Arc<Shared<E>>,
}

impl<E> Clone for EventPoster<E> {
    fn clone(&self) -> Self {
        Self {
            shared: Arc::clone(&self.shared),
        }
    }
}

impl<E> fmt::Debug for EventPoster<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventPoster")
            .field("pending", &self.pending())
            .finish_non_exhaustive()
    }
}

impl<E> EventPoster<E> {
    /// Wait until every event accepted before this barrier has completed its handler.
    /// The sender lock prevents a concurrent post from crossing the barrier unnoticed.
    fn drain(&self) {
        let target = {
            let _sender = self
                .shared
                .sender
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            self.shared.posted.load(Ordering::Acquire)
        };
        let mut guard = self
            .shared
            .drain_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        while self.shared.completed.load(Ordering::Acquire) < target {
            guard = self
                .shared
                .drained
                .wait(guard)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }

    /// イベントを投入する。配送を締め切った後は `false`。
    /// 滞留が上限を超えていれば、空きが出るか締め切られるまで待つ（捨てない）。
    pub fn post(&self, event: E) -> bool {
        let bytes = (self.shared.size_of)(&event);
        let mut guard = self
            .shared
            .sender
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let reentrant = self.shared.worker_thread.get() == Some(&thread::current().id());
        let mut blocked_since = None;
        while !reentrant
            && guard.is_some()
            && self.shared.limits.is_full(
                self.shared.pending.load(Ordering::Acquire),
                self.shared.pending_bytes.load(Ordering::Acquire),
                bytes,
            )
        {
            blocked_since.get_or_insert_with(Instant::now);
            if !self.shared.shutting_down.load(Ordering::Acquire) {
                guard = self
                    .shared
                    .space
                    .wait(guard)
                    .unwrap_or_else(PoisonError::into_inner);
                continue;
            }
            // 停止中: 残りの時間だけ待つ。使い切ったら捨てずに受理する（GPT-REV-003）。
            // 停止中に届くのはエンジンが持っていた分だけ（ライブラリの確定待ちは高々 32 発話）
            // なので、超える量も有限。
            let left = self.shared.shutdown_wait_left.load(Ordering::Acquire);
            if left == 0 {
                self.shared.shutdown_overflow.fetch_add(1, Ordering::AcqRel);
                break;
            }
            let started = Instant::now();
            guard = self
                .shared
                .space
                .wait_timeout(guard, Duration::from_nanos(left))
                .unwrap_or_else(PoisonError::into_inner)
                .0;
            let spent = u64::try_from(started.elapsed().as_nanos()).unwrap_or(u64::MAX);
            // 送信側のロックの下で読み直して減らす（待つ間だけロックを手放すので、
            // 他の投入側が減らした分を上書きしない）。
            let now_left = self.shared.shutdown_wait_left.load(Ordering::Acquire);
            self.shared
                .shutdown_wait_left
                .store(now_left.saturating_sub(spent.max(1)), Ordering::Release);
        }
        if let Some(since) = blocked_since {
            self.shared.blocked_posts.fetch_add(1, Ordering::AcqRel);
            let nanos = u64::try_from(since.elapsed().as_nanos()).unwrap_or(u64::MAX);
            self.shared.blocked_nanos.fetch_add(nanos, Ordering::AcqRel);
        }
        let Some(sender) = guard.as_ref() else {
            return false;
        };
        // 送信より先に数える（配送側の減算が先行して負にならないように）。
        let sequence = self.shared.posted.fetch_add(1, Ordering::AcqRel) + 1;
        let now = self.shared.pending.fetch_add(1, Ordering::AcqRel) + 1;
        let pending_bytes = self.shared.pending_bytes.fetch_add(bytes, Ordering::AcqRel) + bytes;
        self.shared
            .peak_pending_bytes
            .fetch_max(pending_bytes, Ordering::AcqRel);
        self.shared.peak.fetch_max(now, Ordering::AcqRel);
        self.shared
            .queued_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(sequence, (Instant::now(), bytes));
        self.shared.accepted.fetch_add(1, Ordering::AcqRel);
        if sender.send((sequence, event)).is_ok() {
            true
        } else {
            self.shared
                .queued_at
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&sequence);
            self.shared.accepted.fetch_sub(1, Ordering::AcqRel);
            self.shared.pending_bytes.fetch_sub(bytes, Ordering::AcqRel);
            // The sender mutex serializes posts, so rolling back the failed tail
            // keeps the drain target contiguous without marking earlier work complete.
            self.shared.posted.fetch_sub(1, Ordering::AcqRel);
            if self.shared.pending.fetch_sub(1, Ordering::AcqRel) == 1 {
                let _guard = self
                    .shared
                    .drain_lock
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                self.shared.drained.notify_all();
            }
            false
        }
    }

    /// 未配送のイベント数（滞留の計測用）。
    pub fn pending(&self) -> u64 {
        self.shared.pending.load(Ordering::Acquire)
    }

    /// これまでの未配送数の最大値。
    pub fn peak_pending(&self) -> u64 {
        self.shared.peak.load(Ordering::Acquire)
    }

    /// 最古の未完了イベントがキューへ受理されてからの経過時間。
    pub fn oldest_pending_age(&self) -> Duration {
        self.shared
            .queued_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .map(|(at, _)| at.elapsed())
            .max()
            .unwrap_or(Duration::ZERO)
    }

    pub fn stats(&self) -> EventPumpStats {
        let queued = self
            .shared
            .queued_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        EventPumpStats {
            accepted: self.shared.accepted.load(Ordering::Acquire),
            completed: self.shared.completed_count.load(Ordering::Acquire),
            handler_panics: self.shared.handler_panics.load(Ordering::Acquire),
            pending: self.shared.pending.load(Ordering::Acquire),
            peak_pending: self.shared.peak.load(Ordering::Acquire),
            pending_payload_bytes: self.shared.pending_bytes.load(Ordering::Acquire),
            peak_pending_payload_bytes: self.shared.peak_pending_bytes.load(Ordering::Acquire),
            oldest_pending_age: queued
                .values()
                .map(|(at, _)| at.elapsed())
                .max()
                .unwrap_or_default(),
            blocked_posts: self.shared.blocked_posts.load(Ordering::Acquire),
            blocked_time: Duration::from_nanos(self.shared.blocked_nanos.load(Ordering::Acquire)),
            shutdown_overflow: self.shared.shutdown_overflow.load(Ordering::Acquire),
        }
    }
}

/// 順序付きイベント配送。破棄時（または [`EventPump::close`]）に投入を締め切り、
/// 投入済みイベントをすべて配送し終えるまで待つ。
pub struct EventPump<E> {
    poster: EventPoster<E>,
    worker: Option<JoinHandle<()>>,
}

impl<E> fmt::Debug for EventPump<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventPump")
            .field("pending", &self.poster.pending())
            .finish_non_exhaustive()
    }
}

impl<E: Send + 'static> EventPump<E> {
    pub fn new<H, P>(handler: H, on_panic: P) -> io::Result<Self>
    where
        H: FnMut(E) + Send + 'static,
        P: FnMut(Box<dyn Any + Send>) + Send + 'static,
    {
        Self::new_with_size(handler, on_panic, |_| std::mem::size_of::<E>() as u64)
    }

    /// Construct a pump with a caller-provided estimate of heap-backed payload bytes.
    pub fn new_with_size<H, P, S>(handler: H, on_panic: P, size_of: S) -> io::Result<Self>
    where
        H: FnMut(E) + Send + 'static,
        P: FnMut(Box<dyn Any + Send>) + Send + 'static,
        S: Fn(&E) -> u64 + Send + Sync + 'static,
    {
        Self::with_limits(handler, on_panic, size_of, EventPumpLimits::default())
    }

    /// 滞留の上限を指定して作る（MEM-002）。配送スレッドを作れなければ `Err`（panic しない）。
    pub fn with_limits<H, P, S>(
        mut handler: H,
        mut on_panic: P,
        size_of: S,
        limits: EventPumpLimits,
    ) -> io::Result<Self>
    where
        H: FnMut(E) + Send + 'static,
        P: FnMut(Box<dyn Any + Send>) + Send + 'static,
        S: Fn(&E) -> u64 + Send + Sync + 'static,
    {
        let (sender, receiver) = mpsc::channel::<(u64, E)>();
        let shared = Arc::new(Shared {
            sender: Mutex::new(Some(sender)),
            space: Condvar::new(),
            limits,
            shutting_down: AtomicBool::new(false),
            shutdown_wait_left: AtomicU64::new(
                u64::try_from(limits.shutdown_wait.as_nanos()).unwrap_or(u64::MAX),
            ),
            shutdown_overflow: AtomicU64::new(0),
            worker_thread: std::sync::OnceLock::new(),
            blocked_posts: AtomicU64::new(0),
            blocked_nanos: AtomicU64::new(0),
            posted: AtomicU64::new(0),
            completed: AtomicU64::new(0),
            pending: AtomicU64::new(0),
            accepted: AtomicU64::new(0),
            completed_count: AtomicU64::new(0),
            handler_panics: AtomicU64::new(0),
            pending_bytes: AtomicU64::new(0),
            peak_pending_bytes: AtomicU64::new(0),
            size_of: Arc::new(size_of),
            drain_lock: Mutex::new(()),
            drained: Condvar::new(),
            peak: AtomicU64::new(0),
            queued_at: Mutex::new(HashMap::new()),
        });
        let worker_shared = Arc::clone(&shared);
        if FAIL_NEXT_SPAWN.with(|fail| fail.replace(false)) {
            return Err(io::Error::other(tr!("eventsPump.withLimits")));
        }
        let worker = thread::Builder::new()
            .name("event-pump".into())
            .spawn(move || {
                let _ = worker_shared.worker_thread.set(thread::current().id());
                for (sequence, event) in receiver {
                    // 1件のハンドラpanicで配送全体を止めない。
                    if let Err(payload) = catch_unwind(AssertUnwindSafe(|| handler(event))) {
                        worker_shared.handler_panics.fetch_add(1, Ordering::AcqRel);
                        // A diagnostic callback must not be able to terminate the
                        // delivery worker. In particular, Final events already queued
                        // behind this event must still be delivered.
                        let _ = catch_unwind(AssertUnwindSafe(|| on_panic(payload)));
                    }
                    // Publish completion only after every metric for this event is settled:
                    // `drain()` returns on `completed`, so stats read afterwards must be final.
                    let bytes = worker_shared
                        .queued_at
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .remove(&sequence)
                        .map_or(0, |(_, bytes)| bytes);
                    worker_shared
                        .pending_bytes
                        .fetch_sub(bytes, Ordering::AcqRel);
                    worker_shared.completed_count.fetch_add(1, Ordering::AcqRel);
                    worker_shared.pending.fetch_sub(1, Ordering::AcqRel);
                    worker_shared.completed.store(sequence, Ordering::Release);
                    {
                        // 待っている投入側を起こす（判定と待機は sender のロック下なので取りこぼさない）。
                        let _sender = worker_shared
                            .sender
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner);
                        worker_shared.space.notify_all();
                    }
                    let _guard = worker_shared
                        .drain_lock
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    worker_shared.drained.notify_all();
                }
            })?;
        Ok(Self {
            poster: EventPoster { shared },
            worker: Some(worker),
        })
    }
}

thread_local! {
    static FAIL_NEXT_SPAWN: Cell<bool> = const { Cell::new(false) };
}

/// 試験用: このスレッドで次に作る `EventPump` の配送スレッド起動を失敗させる。
#[doc(hidden)]
pub fn inject_spawn_failure_for_test() {
    FAIL_NEXT_SPAWN.with(|fail| fail.set(true));
}

impl<E> EventPump<E> {
    pub fn poster(&self) -> EventPoster<E> {
        self.poster.clone()
    }

    pub fn post(&self, event: E) -> bool {
        self.poster.post(event)
    }

    pub fn pending(&self) -> u64 {
        self.poster.pending()
    }

    pub fn peak_pending(&self) -> u64 {
        self.poster.peak_pending()
    }

    /// 最古の未完了イベントが受理されてからの経過時間。
    pub fn oldest_pending_age(&self) -> Duration {
        self.poster.oldest_pending_age()
    }

    pub fn stats(&self) -> EventPumpStats {
        self.poster.stats()
    }

    /// Wait until all events accepted before this call have completed their handlers.
    /// Unlike `close`, this keeps the pump open for subsequent events.
    pub fn drain(&self) {
        self.poster.drain();
    }

    /// 停止を始める: 以後の投入は上限で待たせるのを [`EventPumpLimits::shutdown_wait`] の合計までにし、
    /// 待っていた投入も起こす。使い切った後は待たせずに受理する（Final を捨てない）。
    /// 投入側のスレッドを join する前に呼ぶ（上限待ちで join が終わらないのを防ぐ）。
    /// 何度呼んでもよい。締め切りはしない（締め切りは [`Self::close`]）。
    pub fn begin_shutdown(&self) {
        let shared = &self.poster.shared;
        let _sender = shared.sender.lock().unwrap_or_else(PoisonError::into_inner);
        shared.shutting_down.store(true, Ordering::Release);
        shared.space.notify_all();
    }

    /// 新規投入を締め切り、投入済みイベントをすべて配送し終えるまで待つ。
    pub fn close(mut self) {
        self.shutdown();
    }

    /// [`Self::close`] と同じだが、配送し終えるのを `timeout` までしか待たない（最後の封じ込め）。
    /// 時間内に終われば `true`。超えたら配送スレッドを切り離して `false`（受理済みのイベントは
    /// 捨てず、ハンドラが進めば配送スレッドが最後まで届けて終わる）。
    pub fn close_within(mut self, timeout: Duration) -> bool {
        self.seal();
        let shared = Arc::clone(&self.poster.shared);
        let target = shared.posted.load(Ordering::Acquire);
        let deadline = Instant::now() + timeout;
        let mut guard = shared
            .drain_lock
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        while shared.completed.load(Ordering::Acquire) < target {
            let now = Instant::now();
            if now >= deadline {
                drop(guard);
                // JoinHandle を捨てると切り離し（スレッドは配送を続ける）。
                drop(self.worker.take());
                return false;
            }
            guard = shared
                .drained
                .wait_timeout(guard, deadline - now)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        drop(guard);
        self.shutdown();
        true
    }

    /// 締め切る（以後の投入は `false`）。上限で待っている投入側も起こして `false` で戻す。
    fn seal(&self) {
        let shared = &self.poster.shared;
        shared
            .sender
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        shared.space.notify_all();
    }

    fn shutdown(&mut self) {
        self.seal();
        if let Some(worker) = self.worker.take() {
            // handler と on_panic の panic は配送ループ内で隔離する。
            let _ = worker.join();
        }
    }
}

impl<E> Drop for EventPump<E> {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn panic_in_panic_callback_does_not_stop_later_events() {
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let delivered_by_handler = Arc::clone(&delivered);
        let panic_callbacks = Arc::new(AtomicUsize::new(0));
        let panic_callbacks_seen = Arc::clone(&panic_callbacks);

        let pump = EventPump::new(
            move |event: usize| {
                assert_ne!(event, 1, "injected handler panic");
                delivered_by_handler.lock().unwrap().push(event);
            },
            move |_| {
                panic_callbacks_seen.fetch_add(1, Ordering::AcqRel);
                panic!("injected panic callback panic");
            },
        )
        .unwrap();

        assert!(pump.post(1));
        assert!(pump.post(2));
        pump.close();

        assert_eq!(panic_callbacks.load(Ordering::Acquire), 1);
        assert_eq!(*delivered.lock().unwrap(), vec![2]);
    }

    #[test]
    fn pending_returns_to_zero_after_handler_and_callback_panics() {
        let pump = EventPump::new(
            |_: usize| panic!("injected handler panic"),
            |_| panic!("injected panic callback panic"),
        )
        .unwrap();
        let poster = pump.poster();
        assert!(poster.post(1));
        pump.close();
        assert_eq!(poster.pending(), 0);
    }

    /// R24-1/R25: 多数の投入スレッドと締め切りが競合しても、受け付けた（`post` が `true`
    /// を返した）イベントは欠落・重複・投入元ごとの順序逆転なく届き、締め切り後は受け付けない。
    #[test]
    fn concurrent_posts_racing_close_are_delivered_exactly_once_in_order() {
        use std::sync::Barrier;
        const PRODUCERS: usize = 8;
        const EACH: u64 = 2_000;
        // nightly（耐久）では DESKTOP_ASR_STRESS 倍に増やす（R30-4）。
        let scale = std::env::var("DESKTOP_ASR_STRESS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(1);
        for round in 0..20 * scale {
            let delivered = Arc::new(Mutex::new(Vec::<(usize, u64)>::new()));
            let sink = Arc::clone(&delivered);
            let pump = EventPump::new(
                move |event: (usize, u64)| {
                    assert!(event.1 != 13, "handler panic is isolated");
                    sink.lock().unwrap().push(event);
                },
                |_| {},
            )
            .unwrap();
            let barrier = Arc::new(Barrier::new(PRODUCERS + 1));
            let producers: Vec<_> = (0..PRODUCERS)
                .map(|producer| {
                    let poster = pump.poster();
                    let barrier = Arc::clone(&barrier);
                    thread::spawn(move || {
                        barrier.wait();
                        let mut accepted = Vec::new();
                        for n in 0..EACH {
                            if poster.post((producer, n)) {
                                accepted.push(n);
                            } else {
                                // 締め切り後は以後も受け付けない。
                                assert!(!poster.post((producer, n + 1)));
                                break;
                            }
                        }
                        accepted
                    })
                })
                .collect();
            barrier.wait();
            // 投入の途中で締め切る（回ごとに時期を変える）。
            thread::sleep(std::time::Duration::from_micros(50 * (round % 5)));
            pump.close();
            let accepted: Vec<Vec<u64>> =
                producers.into_iter().map(|p| p.join().unwrap()).collect();
            let delivered = delivered.lock().unwrap();
            for (producer, accepted) in accepted.iter().enumerate() {
                let got: Vec<u64> = delivered
                    .iter()
                    .filter(|(p, _)| *p == producer)
                    .map(|(_, n)| *n)
                    .collect();
                let expected: Vec<u64> = accepted.iter().copied().filter(|n| *n != 13).collect();
                assert_eq!(got, expected, "round {round} producer {producer}");
            }
        }
    }

    #[test]
    fn drain_waits_until_the_handler_finishes_without_closing_the_pump() {
        let (release, wait) = mpsc::channel::<()>();
        let (entered, seen) = mpsc::channel::<()>();
        let delivered = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&delivered);
        let pump = EventPump::new(
            move |_: u32| {
                let _ = entered.send(());
                let _ = wait.recv();
                sink.fetch_add(1, Ordering::AcqRel);
            },
            |_| {},
        )
        .unwrap();
        assert!(pump.post(1));
        seen.recv_timeout(std::time::Duration::from_secs(1))
            .unwrap();
        let release_thread = thread::spawn(move || {
            thread::sleep(std::time::Duration::from_millis(20));
            release.send(()).unwrap();
        });
        pump.drain();
        release_thread.join().unwrap();
        assert_eq!(delivered.load(Ordering::Acquire), 1);
        assert!(pump.post(2), "drain must not close the pump");
        pump.close();
    }

    #[test]
    fn drain_does_not_deadlock_when_a_handler_posts_a_followup_event() {
        let delivered = Arc::new(AtomicUsize::new(0));
        let sink = Arc::clone(&delivered);
        let poster_slot = Arc::new(Mutex::new(None::<EventPoster<u32>>));
        let handler_poster = Arc::clone(&poster_slot);
        let pump = EventPump::new(
            move |event: u32| {
                if event == 1 {
                    let poster = handler_poster.lock().unwrap().as_ref().unwrap().clone();
                    assert!(poster.post(2));
                }
                sink.fetch_add(1, Ordering::AcqRel);
            },
            |_| {},
        )
        .unwrap();
        *poster_slot.lock().unwrap() = Some(pump.poster());
        assert!(pump.post(1));
        pump.drain();
        pump.close();
        assert_eq!(delivered.load(Ordering::Acquire), 2);
    }

    #[test]
    fn oldest_pending_age_tracks_the_uncompleted_head_event() {
        let (release, wait) = mpsc::channel::<()>();
        let (entered, seen) = mpsc::channel::<()>();
        let pump = EventPump::new(
            move |_: u32| {
                let _ = entered.send(());
                let _ = wait.recv();
            },
            |_| {},
        )
        .unwrap();
        assert!(pump.post(1));
        seen.recv_timeout(std::time::Duration::from_secs(1))
            .unwrap();
        assert!(pump.post(2));
        thread::sleep(std::time::Duration::from_millis(20));
        assert!(
            pump.oldest_pending_age() >= std::time::Duration::from_millis(15),
            "age must include the event currently blocking the single consumer"
        );
        release.send(()).unwrap();
        release.send(()).unwrap();
        pump.drain();
        assert_eq!(pump.oldest_pending_age(), Duration::ZERO);
        pump.close();
    }

    #[test]
    fn peak_pending_records_the_backlog_high_water_mark() {
        let (release, wait) = mpsc::channel::<()>();
        let pump = EventPump::new(
            move |_: u32| {
                let _ = wait.recv();
            },
            |_| {},
        )
        .unwrap();
        for n in 0..10 {
            assert!(pump.post(n));
        }
        assert!(pump.peak_pending() >= 9);
        for _ in 0..10 {
            release.send(()).unwrap();
        }
        let peak = pump.peak_pending();
        pump.close();
        assert_eq!(peak, 10);
    }

    /// CODE-11: 締め切り後に残った投入口は受け付けず、破棄（close を呼ばない）でも投入済みは全て届く。
    #[test]
    fn closed_pump_rejects_late_posts_and_drop_drains_everything() {
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&delivered);
        let pump = EventPump::new(
            move |n: u32| {
                thread::sleep(std::time::Duration::from_millis(1));
                sink.lock().unwrap().push(n);
            },
            |_| {},
        )
        .unwrap();
        let late = pump.poster();
        for n in 0..50 {
            assert!(pump.post(n));
        }
        drop(pump);
        assert_eq!(*delivered.lock().unwrap(), (0..50).collect::<Vec<_>>());
        assert!(!late.post(99), "締め切り後は受け付けない");
        assert_eq!(late.pending(), 0);
    }
}

#[cfg(test)]
mod pressure_metrics_tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn metrics_cover_accepted_handler_in_flight_and_payload_release() {
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let pump = EventPump::new_with_size(
            move |payload: String| {
                started_tx.send(()).unwrap();
                release_rx.recv().unwrap();
                drop(payload);
            },
            |_| {},
            |payload: &String| payload.len() as u64,
        )
        .unwrap();

        assert!(pump.post("final".to_owned()));
        started_rx.recv_timeout(Duration::from_secs(1)).unwrap();

        let in_flight = pump.stats();
        assert_eq!(in_flight.accepted, 1);
        assert_eq!(in_flight.completed, 0);
        assert_eq!(in_flight.handler_panics, 0);
        assert_eq!(in_flight.pending, 1);
        assert_eq!(in_flight.pending_payload_bytes, 5);
        assert_eq!(in_flight.peak_pending_payload_bytes, 5);
        assert!(in_flight.oldest_pending_age <= Duration::from_secs(1));

        release_tx.send(()).unwrap();
        pump.drain();
        let completed = pump.stats();
        assert_eq!(completed.accepted, 1);
        assert_eq!(completed.completed, 1);
        assert_eq!(completed.handler_panics, 0);
        assert_eq!(completed.pending, 0);
        assert_eq!(completed.pending_payload_bytes, 0);
        assert_eq!(completed.peak_pending_payload_bytes, 5);
    }

    #[test]
    fn handler_panics_are_visible_even_when_the_worker_recovers() {
        let pump = EventPump::new(|_: u8| panic!("injected handler panic"), |_| {}).unwrap();
        assert!(pump.post(1));
        pump.drain();
        let stats = pump.stats();
        assert_eq!(stats.accepted, 1);
        assert_eq!(stats.completed, 1);
        assert_eq!(stats.handler_panics, 1);
        assert_eq!(stats.pending, 0);
    }
}

/// MEM-002: 上限付きの配送は捨てずに投入側を待たせ、自己投入・締め切りでデッドロックしない。
#[cfg(test)]
mod backpressure_tests {
    use super::*;
    use std::sync::mpsc;

    fn limits(max_pending: u64) -> EventPumpLimits {
        EventPumpLimits {
            max_pending,
            max_pending_bytes: u64::MAX,
            shutdown_wait: Duration::from_millis(100),
        }
    }

    #[test]
    fn producer_waits_at_the_limit_and_nothing_is_lost_or_reordered() {
        let (release, wait) = mpsc::channel::<()>();
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&delivered);
        let pump = EventPump::with_limits(
            move |n: u32| {
                let _ = wait.recv();
                sink.lock().unwrap().push(n);
            },
            |_| {},
            |_| 0,
            limits(2),
        )
        .unwrap();
        let poster = pump.poster();
        let (posted_tx, posted_rx) = mpsc::channel();
        let producer = thread::spawn(move || {
            for n in 0..6 {
                assert!(poster.post(n));
                posted_tx.send(n).unwrap();
            }
        });
        // 2件で満杯: 3件目は配送が進むまで受け付けられない。
        assert_eq!(posted_rx.recv_timeout(Duration::from_secs(1)), Ok(0));
        assert_eq!(posted_rx.recv_timeout(Duration::from_secs(1)), Ok(1));
        assert!(posted_rx.recv_timeout(Duration::from_millis(50)).is_err());
        assert!(pump.pending() <= 2);
        for _ in 0..6 {
            release.send(()).unwrap();
        }
        producer.join().unwrap();
        pump.drain();
        let stats = pump.stats();
        assert!(stats.blocked_posts >= 1);
        assert!(stats.peak_pending <= 2, "peak {}", stats.peak_pending);
        pump.close();
        assert_eq!(*delivered.lock().unwrap(), (0..6).collect::<Vec<_>>());
    }

    /// 停止中の pump: 手前の配送を止めたまま満杯にする（`release` に送るごとに1件進む）。
    fn stalled_pump(max_pending: u64) -> (EventPump<u32>, mpsc::Sender<()>, Arc<Mutex<Vec<u32>>>) {
        stalled_pump_with(limits(max_pending))
    }

    fn stalled_pump_with(
        limits: EventPumpLimits,
    ) -> (EventPump<u32>, mpsc::Sender<()>, Arc<Mutex<Vec<u32>>>) {
        let (release, wait) = mpsc::channel::<()>();
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&delivered);
        let pump = EventPump::with_limits(
            move |n: u32| {
                let _ = wait.recv();
                sink.lock().unwrap().push(n);
            },
            |_| {},
            |_| 0,
            limits,
        )
        .unwrap();
        (pump, release, delivered)
    }

    /// GPT-ROBUST-002: 満杯で待っている投入側は停止の開始で起きて受理され（捨てない）、
    /// 投入側スレッドを join できる。その後の close で全件が順に届く。
    #[test]
    fn begin_shutdown_releases_blocked_producers_without_dropping_events() {
        let (pump, release, delivered) = stalled_pump(2);
        let poster = pump.poster();
        let producer = thread::spawn(move || (0..5).map(|n| poster.post(n)).collect::<Vec<_>>());
        thread::sleep(Duration::from_millis(50));
        assert!(!producer.is_finished(), "満杯で待つはず");
        let started = Instant::now();
        pump.begin_shutdown();
        pump.begin_shutdown(); // 何度呼んでもよい
        let accepted = producer.join().unwrap();
        assert_eq!(accepted, vec![true; 5]);
        // 停止中に待つのは合計 shutdown_wait（100 ms）まで。使い切った後の 3 件は上限を超えて受理。
        assert!(started.elapsed() < Duration::from_secs(5));
        assert_eq!(pump.stats().shutdown_overflow, 3);
        for _ in 0..5 {
            release.send(()).unwrap();
        }
        pump.close();
        assert_eq!(*delivered.lock().unwrap(), (0..5).collect::<Vec<_>>());
    }

    /// GPT-REV-003: 停止中も配送が進んでいれば上限を守る（超えて受理しない）。
    #[test]
    fn shutdown_keeps_the_limit_while_the_consumer_drains() {
        // 待ってよい時間を十分に取る（負荷の高い CI でも使い切らない）。
        let (pump, release, delivered) = stalled_pump_with(EventPumpLimits {
            shutdown_wait: Duration::from_secs(30),
            ..limits(2)
        });
        let poster = pump.poster();
        pump.begin_shutdown();
        let releaser = thread::spawn(move || {
            for _ in 0..20 {
                thread::sleep(Duration::from_millis(2));
                if release.send(()).is_err() {
                    break;
                }
            }
        });
        for n in 0..20 {
            assert!(poster.post(n));
            assert!(pump.stats().pending <= 2, "上限を超えない");
        }
        releaser.join().unwrap();
        assert_eq!(pump.stats().shutdown_overflow, 0);
        pump.close();
        assert_eq!(*delivered.lock().unwrap(), (0..20).collect::<Vec<_>>());
    }

    /// 締め切りでも、満杯で待っていた投入側は `false` で戻る（待ち続けない）。
    #[test]
    fn close_wakes_blocked_producers_with_false() {
        let (pump, release, delivered) = stalled_pump(1);
        let poster = pump.poster();
        assert!(pump.post(0));
        let producer = thread::spawn(move || poster.post(1));
        thread::sleep(Duration::from_millis(50));
        let closer = thread::spawn(move || pump.close());
        thread::sleep(Duration::from_millis(50));
        assert!(!producer.join().unwrap());
        release.send(()).unwrap();
        closer.join().unwrap();
        assert_eq!(*delivered.lock().unwrap(), vec![0]);
    }

    /// ハンドラが止まったままなら `close_within` は時間で戻り、配送スレッドは切り離されて
    /// ハンドラが進めば残りを全部届ける（受理済みは捨てない）。
    #[test]
    fn close_within_times_out_on_a_stalled_handler_and_still_delivers_later() {
        let (pump, release, delivered) = stalled_pump(8);
        for n in 0..3 {
            assert!(pump.post(n));
        }
        let started = Instant::now();
        assert!(!pump.close_within(Duration::from_millis(80)));
        assert!(started.elapsed() < Duration::from_secs(2));
        for _ in 0..3 {
            release.send(()).unwrap();
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while delivered.lock().unwrap().len() < 3 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(*delivered.lock().unwrap(), vec![0, 1, 2]);
    }

    #[test]
    fn close_within_returns_true_when_everything_is_delivered_in_time() {
        let (pump, release, delivered) = stalled_pump(8);
        assert!(pump.post(7));
        release.send(()).unwrap();
        assert!(pump.close_within(Duration::from_secs(5)));
        assert_eq!(*delivered.lock().unwrap(), vec![7]);
    }

    /// GPT-ROBUST-003A: 配送スレッドを作れなければ panic せず `Err`。ハンドラは落とされる。
    #[test]
    fn spawn_failure_is_an_error_and_drops_the_handler() {
        let alive = Arc::new(());
        let held = Arc::clone(&alive);
        inject_spawn_failure_for_test();
        let result = EventPump::new(
            move |_: u32| {
                let _ = &held;
            },
            |_| {},
        );
        assert!(result.is_err());
        assert_eq!(
            Arc::strong_count(&alive),
            1,
            "ハンドラ（と捕まえた値）が残っていない"
        );
        // 注入は1回だけ。
        EventPump::new(|_: u32| {}, |_| {}).unwrap().close();
    }

    #[test]
    fn handler_can_post_followups_even_when_the_queue_is_full() {
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&delivered);
        let slot = Arc::new(Mutex::new(None::<EventPoster<u32>>));
        let handler_slot = Arc::clone(&slot);
        let pump = EventPump::with_limits(
            move |n: u32| {
                if n < 100 {
                    let poster = handler_slot.lock().unwrap().clone().unwrap();
                    // 満杯でも自分のスレッドからの投入は待たない（待てば自分を待つ）。
                    assert!(poster.post(n + 100));
                    assert!(poster.post(n + 200));
                }
                sink.lock().unwrap().push(n);
            },
            |_| {},
            |_| 0,
            limits(1),
        )
        .unwrap();
        *slot.lock().unwrap() = Some(pump.poster());
        for n in 0..5 {
            assert!(pump.post(n));
        }
        pump.drain();
        slot.lock().unwrap().take();
        pump.close();
        let mut got = delivered.lock().unwrap().clone();
        got.sort_unstable();
        let mut expected: Vec<u32> = (0..5).flat_map(|n| [n, n + 100, n + 200]).collect();
        expected.sort_unstable();
        assert_eq!(got, expected);
    }

    #[test]
    fn close_releases_blocked_producers_and_delivers_everything_accepted() {
        let (release, wait) = mpsc::channel::<()>();
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&delivered);
        let pump = EventPump::with_limits(
            move |n: u32| {
                let _ = wait.recv();
                sink.lock().unwrap().push(n);
            },
            |_| {},
            |_| 0,
            limits(1),
        )
        .unwrap();
        let poster = pump.poster();
        assert!(pump.post(0));
        let producer = thread::spawn(move || {
            let mut accepted = Vec::new();
            for n in 1..4 {
                if poster.post(n) {
                    accepted.push(n);
                }
            }
            accepted
        });
        thread::sleep(Duration::from_millis(30));
        // 締め切ってから配送を進める（close は配送の完了まで待つので別スレッドで解放する）。
        let releaser = thread::spawn(move || {
            thread::sleep(Duration::from_millis(30));
            for _ in 0..4 {
                let _ = release.send(());
            }
        });
        pump.close();
        releaser.join().unwrap();
        let accepted = producer.join().unwrap();
        let mut expected = vec![0];
        expected.extend(accepted);
        assert_eq!(*delivered.lock().unwrap(), expected);
    }

    #[test]
    fn a_single_event_larger_than_the_byte_limit_is_accepted() {
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&delivered);
        let pump = EventPump::with_limits(
            move |s: String| sink.lock().unwrap().push(s.len()),
            |_| {},
            |s: &String| s.len() as u64,
            EventPumpLimits {
                max_pending: 16,
                max_pending_bytes: 8,
                ..EventPumpLimits::default()
            },
        )
        .unwrap();
        assert!(pump.post("x".repeat(100)));
        assert!(pump.post("y".repeat(4)));
        assert!(pump.post("z".repeat(100)));
        pump.close();
        assert_eq!(*delivered.lock().unwrap(), vec![100, 4, 100]);
    }

    #[test]
    fn many_producers_on_a_tiny_queue_deliver_exactly_once_in_order() {
        const PRODUCERS: usize = 6;
        const EACH: u32 = 500;
        let delivered = Arc::new(Mutex::new(Vec::<(usize, u32)>::new()));
        let sink = Arc::clone(&delivered);
        let pump = EventPump::with_limits(
            move |event: (usize, u32)| {
                assert!(event.1 != 7, "handler panic is isolated");
                if event.1 % 50 == 0 {
                    thread::sleep(Duration::from_micros(200));
                }
                sink.lock().unwrap().push(event);
            },
            |_| {},
            |_| 1,
            limits(3),
        )
        .unwrap();
        let producers: Vec<_> = (0..PRODUCERS)
            .map(|producer| {
                let poster = pump.poster();
                thread::spawn(move || {
                    for n in 0..EACH {
                        assert!(poster.post((producer, n)));
                    }
                })
            })
            .collect();
        for producer in producers {
            producer.join().unwrap();
        }
        let stats = pump.stats();
        pump.close();
        assert!(stats.peak_pending <= 3, "peak {}", stats.peak_pending);
        let delivered = delivered.lock().unwrap();
        for producer in 0..PRODUCERS {
            let got: Vec<u32> = delivered
                .iter()
                .filter(|(p, _)| *p == producer)
                .map(|(_, n)| *n)
                .collect();
            let expected: Vec<u32> = (0..EACH).filter(|n| *n != 7).collect();
            assert_eq!(got, expected, "producer {producer}");
        }
    }
}
