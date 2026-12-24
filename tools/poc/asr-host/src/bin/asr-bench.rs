//! `asr-adapter` 経由でライブラリの設定を比べる計測ツール（docs/asr-performance-plan.md §9.2）。
//!
//! ```text
//! asr-bench --lib <lib> --root <root> --audio <wav> [--repeat N] [--gap-sec G]
//!           [--mode fast|realtime|realtime2|fast-diar|realtime-diar|all] [--encoder <最適化済みエンコーダ>] [--out report.json]
//! asr-bench --lib <lib> --optimize <元のモデル> <出力先>   # エンコーダの事前最適化だけ行う
//! ```
//!
//! - fast: 待たずに全量を供給し、確定までの壁時計時間と CPU 時間（スループット）を比べる。
//! - realtime: 20 ms ごとに実時間で供給し（録音デバイスの模擬）、初回 Partial・Final の遅延、
//!   供給の遅れ、push の停止を比べる。
//! - どの設定でも Final の本文（`raw_text` の連結）が基準と一致することを確かめる（欠落の検出）。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use asr_adapter::{
    AsrEvent, Delivery, DiarizationBackend, EngineOptions, EventKind, FeedPolicy, Library,
    LiveConfig, LiveEngine, PartialCadence, SAMPLE_RATE,
};
use serde_json::{Value, json};

#[derive(Debug, Clone)]
struct Variant {
    name: String,
    options: EngineOptions,
    feed: FeedPolicy,
    warmup: bool,
}

#[derive(Debug, Default)]
struct Collected {
    ready: Option<Instant>,
    failed: Option<String>,
    events: Vec<AsrEvent>,
    partials: Vec<AsrEvent>,
}

fn round(v: f64) -> f64 {
    (v * 1000.0).round() / 1000.0
}

fn quantiles(mut values: Vec<f64>) -> Value {
    if values.is_empty() {
        return Value::Null;
    }
    values.sort_by(f64::total_cmp);
    let pick = |q: f64| values[((values.len() - 1) as f64 * q).round() as usize];
    json!({ "n": values.len(), "p50": round(pick(0.5)), "p90": round(pick(0.9)), "max": round(pick(1.0)) })
}

/// Linux の現在 RSS とプロセス開始後の最大 RSS（VmHWM）。他 OS では None。
fn parse_memory_status(status: &str) -> Option<(u64, u64)> {
    let parse_kib = |name: &str| -> Option<u64> {
        let value = status.lines().find_map(|line| {
            let (key, value) = line.split_once(':')?;
            (key == name).then_some(value.trim())
        })?;
        value
            .split_whitespace()
            .next()?
            .parse::<u64>()
            .ok()?
            .checked_mul(1024)
    };
    Some((parse_kib("VmRSS")?, parse_kib("VmHWM")?))
}

/// Linux の現在 RSS とプロセス開始後の最大 RSS（VmHWM）。他 OS では None。
fn process_memory_bytes() -> Option<(u64, u64)> {
    let status = std::fs::read_to_string("/proc/self/status").ok()?;
    parse_memory_status(&status)
}

#[derive(Default)]
struct PressurePeak {
    queued_samples: u64,
    queued_frames: u64,
    engine_pending_sec: f64,
    events_pending: u64,
    events_pending_payload_bytes: u64,
    events_oldest_pending_age: Duration,
    rss_bytes: Option<u64>,
    hwm_bytes: Option<u64>,
    last_memory_sample: Option<Instant>,
}

impl PressurePeak {
    fn observe(&mut self, stats: asr_adapter::FeedStats) {
        self.queued_samples = self.queued_samples.max(stats.queued_samples);
        self.queued_frames = self.queued_frames.max(stats.queued_frames);
        self.engine_pending_sec = self.engine_pending_sec.max(stats.engine_pending_sec);
        self.events_pending = self.events_pending.max(stats.events_pending);
        self.events_pending_payload_bytes = self
            .events_pending_payload_bytes
            .max(stats.events_pending_payload_bytes);
        self.events_oldest_pending_age = self
            .events_oldest_pending_age
            .max(stats.events_oldest_pending_age);
        let now = Instant::now();
        let sample_memory = self
            .last_memory_sample
            .is_none_or(|last| now.duration_since(last) >= Duration::from_secs(1));
        if sample_memory {
            self.last_memory_sample = Some(now);
            if let Some((rss, hwm)) = process_memory_bytes() {
                self.rss_bytes = Some(self.rss_bytes.unwrap_or(0).max(rss));
                self.hwm_bytes = Some(self.hwm_bytes.unwrap_or(0).max(hwm));
            }
        }
    }
}

/// プロセスの CPU 時間（秒）。Linux 以外では取れない。
fn cpu_seconds() -> Option<f64> {
    let stat = std::fs::read_to_string("/proc/self/stat").ok()?;
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    let utime: f64 = fields.get(11)?.parse().ok()?;
    let stime: f64 = fields.get(12)?.parse().ok()?;
    Some((utime + stime) / 100.0) // USER_HZ は通常 100
}

fn final_text(events: &[AsrEvent]) -> String {
    events
        .iter()
        .filter(|e| e.kind == EventKind::Final)
        .map(|e| e.raw_text.clone().unwrap_or_else(|| e.text.clone()))
        .collect::<Vec<_>>()
        .join("|")
}

struct Run {
    report: Value,
    finals: String,
}

fn run(library: &Library, variant: &Variant, audio: &[f32], realtime: bool, warm: &[f32]) -> Run {
    let collected = Arc::new(Mutex::new(Collected::default()));
    let sink = Arc::clone(&collected);
    let spawned = Instant::now();
    let engine = LiveEngine::spawn(
        library,
        LiveConfig {
            options: variant.options.clone(),
            turn: None,
            feed: variant.feed,
            warmup: variant.warmup.then(|| warm.to_vec()),
            before_create: None,
        },
        move |delivery| {
            let mut c = sink.lock().expect("集計");
            match delivery {
                Delivery::Ready(_) => c.ready = Some(Instant::now()),
                Delivery::Failed(e) => c.failed = Some(e.to_string()),
                Delivery::Event(e) => c.events.push(e),
                Delivery::Partial(e) => c.partials.push(e),
                Delivery::InputLost { reason, .. } => c.failed = Some(reason),
            }
        },
    )
    .expect("エンジンのスレッド");
    // 準備完了を待つ（生成時間は別に記録する）。
    loop {
        let c = collected.lock().expect("集計");
        if c.ready.is_some() || c.failed.is_some() {
            break;
        }
        drop(c);
        thread::sleep(Duration::from_millis(5));
    }
    let ready_after = spawned.elapsed();
    if let Some(error) = collected.lock().expect("集計").failed.clone() {
        return Run {
            report: json!({ "name": variant.name, "error": error }),
            finals: String::new(),
        };
    }

    let cpu_before = cpu_seconds();
    let started = Instant::now();
    let mut pressure = PressurePeak::default();
    if realtime {
        let chunk = SAMPLE_RATE / 50; // 20 ms（録音デバイスの1回分）
        for (i, piece) in audio.chunks(chunk).enumerate() {
            engine.feed(piece).expect("feed");
            pressure.observe(engine.stats());
            let due = Duration::from_secs_f64((i + 1) as f64 * chunk as f64 / SAMPLE_RATE as f64);
            if let Some(wait) = due.checked_sub(started.elapsed()) {
                thread::sleep(wait);
            }
        }
    } else {
        // アプリと同じく 1 秒ずつ（未供給の上限 60 秒を超える 1 回の供給は断られる）。
        for piece in audio.chunks(SAMPLE_RATE) {
            engine.feed(piece).expect("feed");
            pressure.observe(engine.stats());
        }
    }
    let fed = started.elapsed();
    engine.finish().expect("finish");
    let finished = started.elapsed();
    let cpu = cpu_before.zip(cpu_seconds()).map(|(a, b)| b - a);
    let engine_stats = engine.engine_stats().unwrap_or(Value::Null);
    let feed_stats = engine.stats();
    pressure.observe(feed_stats);
    let destroy_started = Instant::now();
    engine.shutdown(false);
    let destroy = destroy_started.elapsed();

    let c = collected.lock().expect("集計");
    let audio_sec = audio.len() as f64 / SAMPLE_RATE as f64;
    let finals: Vec<&AsrEvent> = c
        .events
        .iter()
        .filter(|e| e.kind == EventKind::Final)
        .collect();
    let since_start = |e: &AsrEvent| {
        e.received_at
            .saturating_duration_since(started)
            .as_secs_f64()
    };

    let mut latency = Value::Null;
    if realtime {
        // Final: 発話終端（音声時刻 = 供給開始からの実時間）から受信まで。
        let final_latency: Vec<f64> = finals
            .iter()
            .map(|f| since_start(f) - f.speech_t1)
            .collect();
        // 初回 Partial: 発話開始から、その発話の最初の Partial まで。
        let mut first_partial = Vec::new();
        let mut intervals = Vec::new();
        let mut previous_final_at = 0.0;
        for f in &finals {
            let window: Vec<f64> = c
                .partials
                .iter()
                .map(since_start)
                .filter(|t| *t > previous_final_at && *t <= since_start(f))
                .collect();
            if let Some(first) = window.first() {
                first_partial.push(first - f.speech_t0);
            }
            intervals.extend(window.windows(2).map(|w| w[1] - w[0]));
            previous_final_at = since_start(f);
        }
        latency = json!({
            "final_after_speech_end_s": quantiles(final_latency),
            "first_partial_after_speech_start_s": quantiles(first_partial),
            "partial_interval_s": quantiles(intervals),
            "max_feed_lag_s": round(pressure.queued_frames as f64 / SAMPLE_RATE as f64),
            "max_engine_pending_s": round(pressure.engine_pending_sec),
        });
    }
    let normalized_latency: Vec<f64> = c
        .events
        .iter()
        .filter(|e| e.kind == EventKind::Normalized)
        .zip(finals.iter())
        .map(|(n, f)| {
            n.received_at
                .saturating_duration_since(f.received_at)
                .as_secs_f64()
        })
        .collect();
    let report = json!({
        "name": variant.name,
        "options": variant.options.to_options_string().unwrap_or_default(),
        "feed": { "min_push_ms": variant.feed.min_push_samples * 1000 / SAMPLE_RATE, "max_push_ms": variant.feed.max_push_samples * 1000 / SAMPLE_RATE },
        "warmup": variant.warmup,
        "ready_s": round(ready_after.as_secs_f64()),
        "fed_s": round(fed.as_secs_f64()),
        "finished_s": round(finished.as_secs_f64()),
        "wall_rtf": round(finished.as_secs_f64() / audio_sec),
        "cpu_s": cpu.map(round),
        "cpu_per_audio_s": cpu.map(|v| round(v / audio_sec)),
        "engine_rtf": engine_stats.get("asr_wall_sec").and_then(Value::as_f64).map(|v| round(v / audio_sec)),
        "pool_wait_s": engine_stats.get("pool_wait_sec"),
        "text_latency_max_s": engine_stats.get("text_latency_max_sec"),
        "destroy_s": round(destroy.as_secs_f64()),
        "memory": {
            "sampled_peak_rss_bytes": pressure.rss_bytes,
            "process_lifetime_peak_rss_bytes": pressure.hwm_bytes,
            "sampling": if cfg!(target_os = "linux") { "procfs VmRSS/VmHWM" } else { "unavailable" },
        },
        "backpressure": {
            "max_queued_samples": pressure.queued_samples,
            "max_queued_audio_s": round(pressure.queued_frames as f64 / SAMPLE_RATE as f64),
            "max_engine_pending_s": round(pressure.engine_pending_sec),
            "max_events_pending": pressure.events_pending,
            "max_events_pending_payload_bytes": pressure.events_pending_payload_bytes,
            "max_events_oldest_pending_age_ms": round(pressure.events_oldest_pending_age.as_secs_f64() * 1000.0),
            "skipped_samples_total": feed_stats.skipped_samples,
            "failed_samples_total": feed_stats.failed_samples,
            "events_pending_peak": feed_stats.events_pending_peak,
            "events_peak_pending_payload_bytes": feed_stats.events_peak_pending_payload_bytes,
            "events_blocked_posts_total": feed_stats.events_blocked_posts,
            "events_blocked_time_ms_total": round(feed_stats.events_blocked_time.as_secs_f64() * 1000.0),
            "events_handler_panics_total": feed_stats.events_handler_panics,
        },
        "push": {
            "calls": feed_stats.push_calls,
            "mean_ms": round(feed_stats.push_total.as_secs_f64() * 1000.0 / feed_stats.push_calls.max(1) as f64),
            "max_ms": round(feed_stats.push_max.as_secs_f64() * 1000.0),
            "stalls_over_50ms": feed_stats.push_stalls,
        },
        "finals": finals.len(),
        "partials_delivered": c.partials.len(),
        "normalized_after_final_s": quantiles(normalized_latency),
        "latency": latency,
    });
    Run {
        report,
        finals: final_text(&c.events),
    }
}

fn variants(root: &std::path::Path, encoder: Option<&PathBuf>, mode: &str) -> Vec<Variant> {
    let realtime = mode.starts_with("realtime");
    let base = |pw: u32, nt: u32, pool: u32, partials: bool| EngineOptions {
        root: Some(root.to_path_buf()),
        encoder: encoder.cloned(),
        num_threads_asr: Some(nt),
        parallel_workers: Some(pw),
        asr_pool_threads: Some(pool),
        partials: PartialCadence {
            emit_partials: Some(partials),
            ..PartialCadence::default()
        },
        ..EngineOptions::default()
    };
    let feed = |min_ms: usize| FeedPolicy {
        min_push_samples: SAMPLE_RATE * min_ms / 1000,
        max_push_samples: SAMPLE_RATE,
        ..FeedPolicy::default()
    };
    let v = |name: String, options, feed, warmup| Variant {
        name,
        options,
        feed,
        warmup,
    };
    let mut out = Vec::new();
    if mode == "fast-diar" || mode == "realtime-diar" {
        // 話者分離あり（匿名 host / 声紋 native）の費用。
        for backend in [DiarizationBackend::Host, DiarizationBackend::Native] {
            let (mut options, feed_ms) = if realtime {
                (base(3, 1, 1, true), 40)
            } else {
                (base(3, 2, 1, false), 100)
            };
            options.diarization = true;
            options.diarization_backend = Some(backend);
            out.push(v(
                format!("{mode} pool1 {backend:?}"),
                options,
                feed(feed_ms),
                realtime,
            ));
        }
        let mut off = if realtime {
            base(3, 1, 1, true)
        } else {
            base(3, 2, 1, false)
        };
        off.diarization = false;
        out.push(v(
            format!("{mode} pool1 off"),
            off,
            feed(if realtime { 40 } else { 100 }),
            realtime,
        ));
    } else if mode == "fast-app" {
        // アプリの組み合わせ（2026-12-18）: 主のエンジン（ライブ設定）でのファイル認識の Partial の有無と、
        // バッチ用（オフライン設定）の ASR スレッド数。供給は 1 秒ずつ（アプリと同じ）。各2回。
        for round in 1..=2 {
            for (nt, pool, partials) in [(1, 1, true), (1, 1, false), (2, 1, false), (3, 1, false)]
            {
                let tag = if partials { "partials" } else { "no-partials" };
                out.push(v(
                    format!("app pw3 nt{nt} pool{pool} {tag} #{round}"),
                    base(3, nt, pool, partials),
                    feed(1000),
                    false,
                ));
            }
        }
    } else if mode == "realtime2" {
        // 2回目: 確定ワーカーの認識スレッド数（自動 = コア数/2）と ASR スレッド数。各2回で再現性を見る。
        for round in 1..=2 {
            for (nt, pool) in [(2, 0), (2, 1), (1, 1)] {
                out.push(v(
                    format!("rt2 pw3 nt{nt} pool{pool} feed40 #{round}"),
                    base(3, nt, pool, true),
                    feed(40),
                    true,
                ));
            }
        }
    } else if realtime {
        for (pw, nt) in [(1, 2), (3, 1), (3, 2), (2, 2), (4, 1)] {
            out.push(v(
                format!("rt pw{pw} nt{nt} feed100"),
                base(pw, nt, 0, true),
                feed(100),
                true,
            ));
        }
        for min_ms in [20, 40, 200] {
            out.push(v(
                format!("rt pw3 nt2 feed{min_ms}"),
                base(3, 2, 0, true),
                feed(min_ms),
                true,
            ));
        }
        for (interval, duty) in [(0.15f32, 0.4f32), (0.3, 0.2)] {
            let mut options = base(3, 2, 0, true);
            options.partials.interval_sec = Some(interval);
            options.partials.max_duty = Some(duty);
            out.push(v(
                format!("rt pw3 nt2 partial{interval}x{duty}"),
                options,
                feed(100),
                true,
            ));
        }
        out.push(v(
            "rt pw3 nt2 no-warmup".into(),
            base(3, 2, 0, true),
            feed(100),
            false,
        ));
    } else {
        for pw in [1, 2, 3, 4] {
            for nt in [1, 2] {
                out.push(v(
                    format!("fast pw{pw} nt{nt}"),
                    base(pw, nt, 0, false),
                    feed(100),
                    false,
                ));
            }
        }
        for pool in [1, 2] {
            out.push(v(
                format!("fast pw3 nt2 pool{pool}"),
                base(3, 2, pool, false),
                feed(100),
                false,
            ));
        }
        out.push(v(
            "fast pw3 nt2 partials".into(),
            base(3, 2, 0, true),
            feed(100),
            false,
        ));
    }
    out
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut lib, mut root, mut audio_path, mut out, mut encoder) = (None, None, None, None, None);
    let (mut repeat, mut gap, mut mode) = (1usize, 1.0f64, "all".to_owned());
    let mut optimize: Option<(PathBuf, PathBuf)> = None;
    while let Some(a) = args.next() {
        let mut value = || {
            args.next()
                .unwrap_or_else(|| panic!("{a} の値がありません"))
        };
        match a.as_str() {
            "--lib" => lib = Some(PathBuf::from(value())),
            "--root" => root = Some(PathBuf::from(value())),
            "--audio" => audio_path = Some(PathBuf::from(value())),
            "--out" => out = Some(PathBuf::from(value())),
            "--encoder" => encoder = Some(PathBuf::from(value())),
            "--repeat" => repeat = value().parse().expect("--repeat"),
            "--gap-sec" => gap = value().parse().expect("--gap-sec"),
            "--mode" => mode = value(),
            "--optimize" => {
                let src = PathBuf::from(value());
                optimize = Some((src, PathBuf::from(value())));
            }
            other => panic!("不明な引数: {other}"),
        }
    }
    if let Some((src, dst)) = optimize {
        // モデルの事前最適化だけ行う（配布時の作業。出力はこのライブラリの ONNX Runtime の版に結びつく）。
        let library = Library::load(lib.as_ref().expect("--lib")).expect("ライブラリ");
        let started = Instant::now();
        library.optimize_model(&src, &dst).expect("最適化");
        eprintln!(
            "asr-bench: {} → {}（{:.1} 秒）",
            src.display(),
            dst.display(),
            started.elapsed().as_secs_f64()
        );
        return;
    }
    let (lib, root, audio_path) = (
        lib.expect("--lib"),
        root.expect("--root"),
        audio_path.expect("--audio"),
    );
    let library = Library::load(&lib).expect("ライブラリ");
    let decoded = library.decode_file(&audio_path).expect("音声");
    assert_eq!(
        decoded.sample_rate as usize, SAMPLE_RATE,
        "16 kHz の音声を使う"
    );
    let clip = decoded.to_mono();
    let mut audio = Vec::new();
    for _ in 0..repeat {
        audio.extend_from_slice(&clip);
        audio.extend(std::iter::repeat_n(
            0.0f32,
            (gap * SAMPLE_RATE as f64) as usize,
        ));
    }
    // 暖機には先頭の2秒を使う。
    let warm: Vec<f32> = clip.iter().copied().take(SAMPLE_RATE * 2).collect();

    let mut runs = Vec::new();
    let mut baseline: Option<String> = None;
    let modes: Vec<&str> = match mode.as_str() {
        "all" => vec!["fast", "realtime"],
        other => vec![other],
    };
    for mode in modes {
        let realtime = mode.starts_with("realtime");
        for variant in variants(&root, encoder.as_ref(), mode) {
            eprintln!("asr-bench: {}", variant.name);
            let result = run(&library, &variant, &audio, realtime, &warm);
            let matches = match &baseline {
                None => {
                    baseline = Some(result.finals.clone());
                    true
                }
                Some(b) => *b == result.finals,
            };
            let mut report = result.report;
            report["finals_match_baseline"] = json!(matches);
            if !matches {
                report["finals_text"] = json!(result.finals);
            }
            runs.push(report);
        }
    }
    let report = json!({
        "library": library.info().version,
        "host": { "os": std::env::consts::OS, "arch": std::env::consts::ARCH, "cpus": thread::available_parallelism().map_or(0, usize::from) },
        "audio": { "source": audio_path, "repeat": repeat, "gap_sec": gap, "total_sec": round(audio.len() as f64 / SAMPLE_RATE as f64) },
        "encoder": encoder,
        "baseline_finals": baseline,
        "runs": runs,
    });
    let text = serde_json::to_string_pretty(&report).expect("JSON");
    match out {
        Some(path) => std::fs::write(path, text).expect("書き込み"),
        None => println!("{text}"),
    }
}

#[cfg(test)]
mod tests {
    use super::parse_memory_status;

    #[test]
    fn parses_linux_memory_status_in_bytes() {
        let status = "Name:\tasr-bench\nVmHWM:\t2048 kB\nVmRSS:\t1024 kB\n";
        assert_eq!(parse_memory_status(status), Some((1_048_576, 2_097_152)));
    }

    #[test]
    fn rejects_missing_invalid_and_overflowing_memory_fields() {
        assert_eq!(parse_memory_status("VmRSS:\t10 kB\n"), None);
        assert_eq!(parse_memory_status("VmRSS:\tnope kB\nVmHWM:\t1 kB"), None);
        assert_eq!(
            parse_memory_status("VmRSS:\t18446744073709551615 kB\nVmHWM:\t1 kB"),
            None
        );
    }
}
