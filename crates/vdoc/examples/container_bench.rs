//! .vdoc の保存と読み込みの計測（時間と、最大メモリの増え方）。
//!
//! `cargo run --release -p vdoc --example container_bench [発話数...]`（既定 10000 100000）
//! 音声なし・1 発話 30 文字（文字ごとの時刻つき）・話者 3 人の文書を作り、保存・開くを各 `ROUNDS` 回行う。
//! 時間は中央値、メモリは操作の直前の常駐量からの最大の増分（Linux だけ。`/proc/self`）。

use std::path::Path;
use std::process::Command;
use std::time::Instant;

use domain::testing::{aligned, chunk, doc};
use domain::{Id16, SpeakerId};
use vdoc::{AppStamp, History, ProjectMeta, ProjectSnapshot, RevisionPlan, Speaker};

const ROUNDS: usize = 3;
/// 子プロセスとして 1 回だけ測る印。
const ONCE: &str = "--once";
const TEXT: &str = "本日の会議では来月の予定と担当の割り当てを順番に確認します。";

fn id(n: u32) -> Id16 {
    Id16::parse(&format!("{n:016x}")).expect("16 文字")
}

fn snapshot(segment_count: u32) -> ProjectSnapshot {
    let chunk_count = (segment_count / 20).max(1);
    let chunk_len = 16_000 * 100;
    let chunks = (0..chunk_count)
        .map(|n| {
            let start = u64::from(n) * chunk_len;
            chunk(n + 1, start, start + chunk_len)
        })
        .collect();
    let speakers: Vec<Speaker> = (0..3)
        .map(|n| Speaker {
            id: SpeakerId(id(u32::MAX - n)),
            name: format!("話者{}", n + 1),
            role: None,
        })
        .collect();
    let step = u64::from(chunk_count) * chunk_len / u64::from(segment_count);
    let segments = (0..segment_count)
        .map(|n| {
            aligned(
                chunk_count + 1 + n,
                u64::from(n) * step,
                u64::from(n + 1) * step,
                TEXT,
                Some(speakers[n as usize % speakers.len()].id),
            )
        })
        .collect();
    let app = AppStamp {
        app: "container_bench".into(),
        version: "0".into(),
    };
    ProjectSnapshot {
        meta: ProjectMeta {
            project_id: id(1),
            title: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            created_by: app.clone(),
        },
        document: doc(chunks, segments),
        speakers,
        audio: None,
        settings: vdoc::ProjectSettings::default(),
        metadata: vdoc::ProjectMetadata::default(),
        preserved: vdoc::Preserved::default(),
        app,
        expected: None,
        revision: RevisionPlan {
            history: History::default(),
            parent: None,
            new_id: id(2),
            note: None,
        },
        changes: vdoc::ChangeLog::default(),
    }
}

/// `/proc/self/status` の値（MB）。
fn status_mb(key: &str) -> Option<u64> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = status.lines().find(|line| line.starts_with(key))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb / 1024)
}

/// 子プロセスで 1 回だけ行い、時間（ミリ秒）と最大メモリの増分（MB）を標準出力へ書く。
fn run_once(what: &str, path: &Path, count: u32) {
    let snapshot = (what == "save").then(|| snapshot(count));
    // 最大値の記録を今の常駐量へ戻す。
    let _ = std::fs::write("/proc/self/clear_refs", "5");
    let before = status_mb("VmRSS:").unwrap_or(0);
    let started = Instant::now();
    match &snapshot {
        Some(snapshot) => drop(vdoc::save(path, snapshot).expect("保存")),
        None => drop(vdoc::open(path).expect("開く")),
    }
    let elapsed = started.elapsed().as_millis();
    let peak = status_mb("VmHWM:").unwrap_or(0);
    println!("{elapsed} {}", peak.saturating_sub(before));
}

/// 前の回で確保した領域が結果に混ざらないよう、1 回ごとに新しいプロセスで測る。
fn measure(what: &str, label: &str, path: &Path, count: u32) {
    let program = std::env::current_exe().expect("自分の場所");
    let (mut times, mut growth) = (Vec::new(), 0);
    for _ in 0..ROUNDS {
        let out = Command::new(&program)
            .args([ONCE, what, &count.to_string()])
            .arg(path)
            .output()
            .expect("子プロセス");
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        let mut values = text
            .split_whitespace()
            .map(|v| v.parse::<u64>().expect("数"));
        times.push(values.next().expect("時間"));
        growth = growth.max(values.next().expect("メモリ"));
    }
    times.sort_unstable();
    println!(
        "  {label} 中央値 {:>6} ms  最大メモリの増分 {growth:>5} MB",
        times[ROUNDS / 2]
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [once, what, count, path] = args.as_slice()
        && once == ONCE
    {
        run_once(what, Path::new(path), count.parse().expect("発話数"));
        return;
    }
    let mut counts: Vec<u32> = args.iter().map(|a| a.parse().expect("発話数")).collect();
    if counts.is_empty() {
        counts = vec![10_000, 100_000];
    }
    let path = std::env::temp_dir().join(format!("container-bench-{}.vdoc", std::process::id()));
    for count in counts {
        println!("{count} 発話（1 発話 {} 文字）", TEXT.chars().count());
        measure("save", "保存", &path, count);
        measure("open", "開く", &path, count);
        let size = std::fs::metadata(&path).map_or(0, |m| m.len());
        println!("  ファイル {} KB", size / 1024);
    }
    let _ = std::fs::remove_file(path);
}
