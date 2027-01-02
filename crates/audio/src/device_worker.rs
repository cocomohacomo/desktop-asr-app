//! デバイスのストリームを持つスレッドの数の上限と、終わらないものの扱い。
//!
//! ストリームを開く・破棄する呼び出しは、OS やドライバーの中で戻らないことがある。待ち続けると
//! 録音の停止・再生・コアの応答まで止まるので、期限を過ぎたスレッドは手放す。手放したものも
//! 数に入れて上限を守り、戻らないデバイスを開き直すたびにスレッドが増えないようにする。

use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

/// 1 種類のデバイス（録音・再生）のスレッド。
pub(crate) struct DeviceWorkers {
    /// 記録に書く名前。
    label: fn() -> &'static str,
    max: usize,
    /// 起動中・稼働中・片付け中の数（手放したものを含む）。
    active: AtomicUsize,
    /// 手放したスレッド。後から終わったものは [`Self::orphaned`] で片付ける。
    orphans: Mutex<Vec<JoinHandle<()>>>,
}

/// スレッド 1 本ぶんの予約枠（S1-002）。確保は spawn の前に CAS で行うので同時に開いても
/// 上限を超えない。返すのは `Drop` だけ（spawn 失敗・open 失敗・タイムアウト・panic のどれでも同じ）。
pub(crate) struct WorkerSlot(&'static AtomicUsize);

impl Drop for WorkerSlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl DeviceWorkers {
    pub(crate) const fn new(label: fn() -> &'static str, max: usize) -> Self {
        Self {
            label,
            max,
            active: AtomicUsize::new(0),
            orphans: Mutex::new(Vec::new()),
        }
    }

    /// 枠を予約する。上限なら `None`。
    pub(crate) fn reserve(&'static self) -> Option<WorkerSlot> {
        let mut active = self.active();
        while active < self.max {
            match self.active.compare_exchange_weak(
                active,
                active + 1,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return Some(WorkerSlot(&self.active)),
                Err(observed) => active = observed,
            }
        }
        None
    }

    pub(crate) fn active(&self) -> usize {
        self.active.load(Ordering::Acquire)
    }

    /// 手放したスレッドのうち、終わったものを片付け、まだ終わらない数を返す。
    pub(crate) fn orphaned(&self) -> usize {
        let mut orphans = self
            .orphans
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let (finished, running): (Vec<_>, Vec<_>) =
            orphans.drain(..).partition(JoinHandle::is_finished);
        for worker in finished {
            let _ = worker.join();
        }
        *orphans = running;
        orphans.len()
    }

    /// スレッドの終わりを `limit` まで待つ。終わらなければ手放す。
    pub(crate) fn join_within(&self, worker: JoinHandle<()>, limit: Duration) {
        let deadline = Instant::now() + limit;
        while !worker.is_finished() {
            if Instant::now() >= deadline {
                let mut orphans = self
                    .orphans
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                orphans.push(worker);
                eprintln!(
                    "audio: {}デバイスの片付けが {limit:?} で終わらないため、待たずに進めます（終わっていないもの {} 件）",
                    (self.label)(),
                    orphans.len()
                );
                return;
            }
            thread::sleep(Duration::from_millis(5));
        }
        let _ = worker.join();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Barrier, mpsc};

    fn workers(max: usize) -> &'static DeviceWorkers {
        Box::leak(Box::new(DeviceWorkers::new(|| "試験", max)))
    }

    #[test]
    fn concurrent_reservations_never_exceed_the_limit() {
        const CONTENDERS: usize = 8;
        let workers = workers(4);
        let start = Arc::new(Barrier::new(CONTENDERS));
        let checked = Arc::new(Barrier::new(CONTENDERS));
        let threads: Vec<_> = (0..CONTENDERS)
            .map(|_| {
                let start = Arc::clone(&start);
                let checked = Arc::clone(&checked);
                thread::spawn(move || {
                    start.wait();
                    let slot = workers.reserve();
                    // 全員が確かめるまで枠を持っておく。
                    checked.wait();
                    slot.is_some()
                })
            })
            .collect();
        let reserved = threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .filter(|reserved| *reserved)
            .count();
        assert_eq!(reserved, 4);
        assert_eq!(workers.active(), 0);
    }

    /// 枠を持ったクロージャが起動前に捨てられても（spawn 失敗と同じ）、panic で終わっても枠が返る。
    #[test]
    fn slots_are_released_on_drop_and_panic() {
        let workers = workers(4);
        let slot = workers.reserve().unwrap();
        let never_run = move || drop(slot);
        assert_eq!(workers.active(), 1);
        drop(never_run);
        assert_eq!(workers.active(), 0);

        let slot = workers.reserve().unwrap();
        let panicked = thread::spawn(move || {
            let _held = slot;
            panic!("device worker panic");
        })
        .join();
        assert!(panicked.is_err());
        assert_eq!(workers.active(), 0);
    }

    #[test]
    fn a_worker_that_does_not_end_is_released_and_still_counted() {
        let workers = workers(1);
        let (release, wait) = mpsc::channel::<()>();
        let slot = workers.reserve().unwrap();
        let stuck = thread::spawn(move || {
            let _held = slot;
            let _ = wait.recv();
        });
        let started = Instant::now();
        workers.join_within(stuck, Duration::from_millis(50));
        assert!(started.elapsed() < Duration::from_secs(2), "待ち続けない");
        assert_eq!(workers.orphaned(), 1);
        assert!(workers.reserve().is_none(), "手放した分も上限に数える");
        drop(release);
        let deadline = Instant::now() + Duration::from_secs(5);
        while workers.orphaned() > 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(workers.orphaned(), 0);
        assert!(workers.reserve().is_some());
    }
}
