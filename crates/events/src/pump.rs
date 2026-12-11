//! 任意のスレッドから投入されたイベントを、投入順のまま単一のハンドラへ届ける。
//!
//! - 投入側は待たずに戻る（ASRコールバック内で重い処理・同期的な状態更新をしない）。
//! - イベントは破棄しない（Finalを欠落させない）。Partialの集約はASR層の責務。
//! - ハンドラは専用スレッド（アプリ状態の単一更新経路）で順に実行する。
//! - ハンドラのpanicは `on_panic` へ渡し、後続イベントの配送を続ける。
//!
//! 投入するイベントは、コールバック外で有効な値（アプリ所有のコピー）であること。

use std::any::Any;
use std::collections::HashMap;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

struct Shared<E> {
    sender: Mutex<Option<Sender<(u64, E)>>>,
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
    pub fn post(&self, event: E) -> bool {
        let sender = self
            .shared
            .sender
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let Some(sender) = sender.as_ref() else {
            return false;
        };
        // 送信より先に数える（配送側の減算が先行して負にならないように）。
        let sequence = self.shared.posted.fetch_add(1, Ordering::AcqRel) + 1;
        let bytes = (self.shared.size_of)(&event);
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
    pub fn new<H, P>(handler: H, on_panic: P) -> Self
    where
        H: FnMut(E) + Send + 'static,
        P: FnMut(Box<dyn Any + Send>) + Send + 'static,
    {
        Self::new_with_size(handler, on_panic, |_| std::mem::size_of::<E>() as u64)
    }

    /// Construct a pump with a caller-provided estimate of heap-backed payload bytes.
    pub fn new_with_size<H, P, S>(mut handler: H, mut on_panic: P, size_of: S) -> Self
    where
        H: FnMut(E) + Send + 'static,
        P: FnMut(Box<dyn Any + Send>) + Send + 'static,
        S: Fn(&E) -> u64 + Send + Sync + 'static,
    {
        let (sender, receiver) = mpsc::channel::<(u64, E)>();
        let shared = Arc::new(Shared {
            sender: Mutex::new(Some(sender)),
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
        let worker = thread::Builder::new()
            .name("event-pump".into())
            .spawn(move || {
                for (sequence, event) in receiver {
                    // 1件のハンドラpanicで配送全体を止めない。
                    if let Err(payload) = catch_unwind(AssertUnwindSafe(|| handler(event))) {
                        worker_shared.handler_panics.fetch_add(1, Ordering::AcqRel);
                        // A diagnostic callback must not be able to terminate the
                        // delivery worker. In particular, Final events already queued
                        // behind this event must still be delivered.
                        let _ = catch_unwind(AssertUnwindSafe(|| on_panic(payload)));
                    }
                    worker_shared.completed.store(sequence, Ordering::Release);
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
                    let _guard = worker_shared
                        .drain_lock
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    worker_shared.drained.notify_all();
                }
            })
            .expect("配送スレッドを起動できません");
        Self {
            poster: EventPoster { shared },
            worker: Some(worker),
        }
    }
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

    /// 新規投入を締め切り、投入済みイベントをすべて配送し終えるまで待つ。
    pub fn close(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        self.poster
            .shared
            .sender
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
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
        );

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
        );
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
            );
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
        );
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
        );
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
        );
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
        );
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
        );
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
        );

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
        let pump = EventPump::new(|_: u8| panic!("injected handler panic"), |_| {});
        assert!(pump.post(1));
        pump.drain();
        let stats = pump.stats();
        assert_eq!(stats.accepted, 1);
        assert_eq!(stats.completed, 1);
        assert_eq!(stats.handler_panics, 1);
        assert_eq!(stats.pending, 0);
    }
}
