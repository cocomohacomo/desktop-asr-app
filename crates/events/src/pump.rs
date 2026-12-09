//! 任意のスレッドから投入されたイベントを、投入順のまま単一のハンドラへ届ける。
//!
//! - 投入側は待たずに戻る（ASRコールバック内で重い処理・同期的な状態更新をしない）。
//! - イベントは破棄しない（Finalを欠落させない）。Partialの集約はASR層の責務。
//! - ハンドラは専用スレッド（アプリ状態の単一更新経路）で順に実行する。
//! - ハンドラのpanicは `on_panic` へ渡し、後続イベントの配送を続ける。
//!
//! 投入するイベントは、コールバック外で有効な値（アプリ所有のコピー）であること。

use std::any::Any;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

struct Shared<E> {
    sender: Mutex<Option<Sender<E>>>,
    pending: AtomicU64,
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
        self.shared.pending.fetch_add(1, Ordering::AcqRel);
        if sender.send(event).is_ok() {
            true
        } else {
            self.shared.pending.fetch_sub(1, Ordering::AcqRel);
            false
        }
    }

    /// 未配送のイベント数（滞留の計測用）。
    pub fn pending(&self) -> u64 {
        self.shared.pending.load(Ordering::Acquire)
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
    pub fn new<H, P>(mut handler: H, mut on_panic: P) -> Self
    where
        H: FnMut(E) + Send + 'static,
        P: FnMut(Box<dyn Any + Send>) + Send + 'static,
    {
        let (sender, receiver) = mpsc::channel::<E>();
        let shared = Arc::new(Shared {
            sender: Mutex::new(Some(sender)),
            pending: AtomicU64::new(0),
        });
        let worker_shared = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("event-pump".into())
            .spawn(move || {
                for event in receiver {
                    // 1件のハンドラpanicで配送全体を止めない。
                    if let Err(payload) = catch_unwind(AssertUnwindSafe(|| handler(event))) {
                        // A diagnostic callback must not be able to terminate the
                        // delivery worker. In particular, Final events already queued
                        // behind this event must still be delivered.
                        let _ = catch_unwind(AssertUnwindSafe(|| on_panic(payload)));
                    }
                    worker_shared.pending.fetch_sub(1, Ordering::AcqRel);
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
                if event == 1 {
                    panic!("injected handler panic");
                }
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
}
