//! 一括処理の記録（SQLite）の計測: 件数ごとの登録・一覧・進み具合・次の Job・起動時の回復の時間と大きさ。
//!
//! `cargo run --release -p batch --example queue_bench [件数...]`（既定 1000 10000）
//! 入力は小さなファイル 1 つを使い回す（同一性の確認・認識・成果物の書き込みは含まない）。
//! DB は一時フォルダに置く。書き込みは 1 件ごとに同期するので、時間は保存先の速さで変わる。

use std::time::{Duration, Instant};

use batch::{InputIdentity, JobDb, JobState, NewJob, Stage};

const REPEAT: usize = 200;

fn middle_and_p95(mut run: impl FnMut()) -> String {
    let mut times: Vec<Duration> = (0..REPEAT)
        .map(|_| {
            let started = Instant::now();
            run();
            started.elapsed()
        })
        .collect();
    times.sort_unstable();
    format!(
        "p50 {:>9.3?}  p95 {:>9.3?}",
        times[REPEAT / 2],
        times[REPEAT * 95 / 100]
    )
}

fn main() {
    let mut counts: Vec<usize> = std::env::args()
        .skip(1)
        .map(|a| a.parse().expect("件数"))
        .collect();
    if counts.is_empty() {
        counts = vec![1_000, 10_000];
    }
    let dir = std::env::temp_dir().join(format!("queue-bench-{}", std::process::id()));
    for count in counts {
        std::fs::create_dir_all(&dir).expect("一時フォルダ");
        let input = dir.join("a.wav");
        std::fs::write(&input, b"audio").expect("入力");
        let job = NewJob {
            input: InputIdentity::capture(&input).expect("入力の同一性"),
            output_dir: dir.to_string_lossy().into_owned(),
        };
        let path = dir.join("batch.db");
        let mut db = JobDb::open(&path).expect("DB");
        println!("{count} 件");
        let started = Instant::now();
        let ids = db.enqueue(&vec![job; count]).expect("登録");
        println!("  まとめて登録    {:>9.3?}", started.elapsed());
        println!(
            "  一覧の読み込み  {}",
            middle_and_p95(|| drop(db.jobs().expect("一覧")))
        );
        println!(
            "  次の Job        {}",
            middle_and_p95(|| drop(db.next_runnable().expect("次")))
        );
        let last = &ids[count - 1];
        let mut done = 0;
        let progress = middle_and_p95(|| {
            done += 1;
            db.progress(last, Stage::Recognizing, done, 1_000)
                .expect("進み具合");
        });
        println!("  進み具合の記録  {progress}");
        // 半分は終わっていて、1 件は処理の途中で落ちた。
        for id in &ids[..count / 2] {
            db.set_state(id, JobState::Cancelled, None).expect("状態");
        }
        db.start(last).expect("開始");
        drop(db);
        let started = Instant::now();
        let db = JobDb::open(&path).expect("DB");
        let report = batch::recover(&db).expect("回復");
        assert_eq!(report.interrupted.len(), 1);
        println!("  起動時の回復    {:>9.3?}", started.elapsed());
        drop(db);
        let size = std::fs::metadata(&path).map_or(0, |m| m.len());
        println!("  DB の大きさ     {} KB", size / 1024);
        std::fs::remove_dir_all(&dir).expect("片付け");
    }
}
