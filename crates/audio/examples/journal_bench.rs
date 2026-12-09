//! Measure real-file journal persistence latency at the recorder's 100ms cadence.
//!
//! Run with: cargo run --release -p audio --example journal_bench
//! Optional: JOURNAL_BENCH_DIR=/mount JOURNAL_BENCH_SECONDS=3600

use audio::{JournalFormat, JournalWriter};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

fn percentile(sorted: &[u128], percent: usize) -> u128 {
    let index = ((sorted.len().saturating_sub(1)) * percent).div_ceil(100);
    sorted[index.min(sorted.len().saturating_sub(1))]
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    const RATE: u32 = 16_000;
    const INTERVAL_MS: u64 = 100;
    const FRAMES_PER_INTERVAL: usize = 1_600;

    let seconds = std::env::var("JOURNAL_BENCH_SECONDS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(3_600)
        .max(1);
    let dir = std::env::var_os("JOURNAL_BENCH_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    std::fs::create_dir_all(&dir)?;
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let path = dir.join(format!("desktop-asr-journal-bench-{nonce}.jrn"));
    let mut writer = JournalWriter::create(
        &path,
        JournalFormat {
            sample_rate: RATE,
            channels: 1,
        },
        0,
    )?;
    let samples = vec![0.125_f32; FRAMES_PER_INTERVAL];
    let iterations = seconds.saturating_mul(1_000 / INTERVAL_MS);
    let mut latencies = Vec::with_capacity(usize::try_from(iterations).unwrap_or(usize::MAX));
    let mut max_pending_bytes = 0usize;
    let started = Instant::now();

    for _ in 0..iterations {
        writer.append(&samples);
        max_pending_bytes = max_pending_bytes.max(writer.pending_bytes());
        let sync_started = Instant::now();
        writer.persist()?;
        latencies.push(sync_started.elapsed().as_micros());
        std::thread::sleep(Duration::from_millis(INTERVAL_MS));
    }
    let summary = writer.finish().map_err(|failed| failed.0)?;
    let elapsed = started.elapsed();
    let bytes = std::fs::metadata(&path)?.len();
    latencies.sort_unstable();
    println!("duration_seconds={seconds}");
    println!("interval_ms={INTERVAL_MS}");
    println!("iterations={iterations}");
    println!("elapsed_seconds={:.3}", elapsed.as_secs_f64());
    let audio_seconds =
        Duration::from_millis(iterations.saturating_mul(INTERVAL_MS)).as_secs_f64();
    println!("audio_seconds={audio_seconds:.3}");
    println!(
        "audio_to_wall_ratio={:.3}",
        audio_seconds / elapsed.as_secs_f64()
    );
    println!("persist_latency_us_p50={}", percentile(&latencies, 50));
    println!("persist_latency_us_p95={}", percentile(&latencies, 95));
    println!("persist_latency_us_p99={}", percentile(&latencies, 99));
    println!(
        "persist_latency_us_max={}",
        latencies.last().copied().unwrap_or(0)
    );
    println!("max_pending_pcm_bytes={max_pending_bytes}");
    println!("journal_bytes={bytes}");
    println!("persisted_frames={}", summary.frames);
    println!("journal_path={}", path.display());
    std::fs::remove_file(path)?;
    Ok(())
}
