//! ロードマップP1-01 / AT-006: 世代管理とイベント配送。

use std::sync::{Arc, Mutex};
use std::thread;

use domain::{Generation, JobId};
use events::{EventPump, JobGenerationTracker};

fn job() -> JobId {
    JobId::parse("job0000000000001").unwrap()
}

#[test]
fn at006_キャンセル後と再開後の古い世代のイベントは現行とみなさない() {
    let tracker = JobGenerationTracker::new();
    let first = tracker.start(job());
    assert!(tracker.is_current(job(), first));
    tracker.invalidate(job());
    assert!(!tracker.is_current(job(), first)); // キャンセル後の遅延イベント
    let second = tracker.start(job());
    assert!(second > first);
    assert!(!tracker.is_current(job(), first)); // 再開後に届いた旧世代イベント
    assert!(tracker.is_current(job(), second));
}

#[test]
fn 未知のjobのイベントは現行とみなさない() {
    assert!(!JobGenerationTracker::new().is_current(job(), Generation(1)));
}

#[test]
fn 複数スレッドからの投入を欠落なく投入順に単一スレッドで処理する() {
    const PRODUCERS: usize = 4;
    const PER_PRODUCER: usize = 2_000;

    let received = Arc::new(Mutex::new(Vec::new()));
    let threads = Arc::new(Mutex::new(std::collections::HashSet::new()));
    let pump = {
        let (received, threads) = (Arc::clone(&received), Arc::clone(&threads));
        EventPump::new(
            move |e: (usize, usize)| {
                threads.lock().unwrap().insert(thread::current().id());
                received.lock().unwrap().push(e);
            },
            |_| panic!("ハンドラは失敗しない"),
        )
        .unwrap()
    };

    let poster = pump.poster();
    thread::scope(|scope| {
        for p in 0..PRODUCERS {
            let poster = poster.clone();
            scope.spawn(move || {
                for i in 0..PER_PRODUCER {
                    assert!(poster.post((p, i)));
                }
            });
        }
    });
    pump.close();

    assert_eq!(threads.lock().unwrap().len(), 1); // 単一の更新経路
    let received = received.lock().unwrap();
    assert_eq!(received.len(), PRODUCERS * PER_PRODUCER);
    for p in 0..PRODUCERS {
        let seqs: Vec<usize> = received
            .iter()
            .filter(|(q, _)| *q == p)
            .map(|(_, i)| *i)
            .collect();
        assert_eq!(seqs, (0..PER_PRODUCER).collect::<Vec<_>>()); // 投入元ごとの順序を維持
    }
    assert_eq!(poster.pending(), 0);
    assert!(!poster.post((9, 9))); // 締め切り後は受け付けない
}

#[test]
fn ハンドラのpanicで配送を止めない() {
    let handled = Arc::new(Mutex::new(Vec::new()));
    let errors = Arc::new(Mutex::new(0));
    let pump = {
        let (handled, errors) = (Arc::clone(&handled), Arc::clone(&errors));
        EventPump::new(
            move |e: i32| {
                assert!(e != 2, "boom");
                handled.lock().unwrap().push(e);
            },
            move |_| *errors.lock().unwrap() += 1,
        )
        .unwrap()
    };
    for i in 1..=4 {
        assert!(pump.post(i));
    }
    drop(pump); // 破棄時も投入済みイベントを配送し終える
    assert_eq!(*handled.lock().unwrap(), [1, 3, 4]);
    assert_eq!(*errors.lock().unwrap(), 1);
}
