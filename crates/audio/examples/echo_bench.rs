//! Web 会議の回り込みの除去（`EchoRemover`）の計測。録音と同じ 0.1 秒ずつ渡したときの処理時間と、
//! 待っている量。
//!
//! `cargo run --release -p audio --example echo_bench [分]`（既定 30）
//! 作った音: 相手の声（右）が 80 ms 遅れてマイク（左）に回り込み、ときどき自分も話す。

use std::time::{Duration, Instant};

use audio::EchoRemover;

const RATE: usize = 16_000;
const BLOCK: usize = RATE / 10;
const LAG: usize = RATE * 80 / 1_000;

/// 決まった順の雑音（-0.5〜0.5）。
struct Noise(u32);

impl Noise {
    #[allow(clippy::cast_precision_loss)]
    fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1 << 24) as f32 - 0.5
    }
}

/// `/proc/self/status` の値（KB、Linux だけ）。
fn status_kb(key: &str) -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            let line = status.lines().find(|line| line.starts_with(key))?;
            line.split_whitespace().nth(1)?.parse().ok()
        })
        .unwrap_or(0)
}

fn main() {
    let minutes: usize = std::env::args()
        .nth(1)
        .map_or(30, |a| a.parse().expect("分"));
    let blocks = minutes * 600;
    let (mut far, mut near) = (Noise(1), Noise(2));
    let mut delayed = std::collections::VecDeque::from(vec![0.0_f32; LAG]);
    let mut remover = EchoRemover::new();
    let (mut input, mut out) = (Vec::new(), Vec::new());
    let mut times = Vec::with_capacity(blocks);
    let (mut received, mut delivered, mut held) = (0, 0, 0);
    let start_kb = status_kb("VmRSS:");
    for block in 0..blocks {
        // 相手は 4 秒のうち 3 秒話し、自分は 20 秒のうち 2 秒話す。
        let far_speaks = block / 10 % 4 != 3;
        let near_speaks = block / 10 % 20 >= 18;
        input.clear();
        for _ in 0..BLOCK {
            let voice = if far_speaks { far.next() * 0.4 } else { 0.0 };
            delayed.push_back(voice);
            let echo = delayed.pop_front().unwrap_or(0.0) * 0.5;
            let own = if near_speaks { near.next() * 0.4 } else { 0.0 };
            input.extend([echo + own, voice]);
        }
        out.clear();
        let started = Instant::now();
        remover.process(&input, &mut out);
        times.push(started.elapsed());
        received += BLOCK;
        delivered += out.len() / 2;
        held = held.max(received - delivered);
    }
    out.clear();
    remover.finish(&mut out);
    assert_eq!(delivered + out.len() / 2, received, "長さは変わらない");
    let total: Duration = times.iter().sum();
    times.sort_unstable();
    let rank = |p: usize| times[(blocks * p).div_ceil(100).max(1) - 1];
    println!("{minutes} 分（0.1 秒ずつ {blocks} 回）");
    println!(
        "  合計 {total:.2?}（実時間の 1/{:.0}）",
        Duration::from_secs(60 * minutes as u64).as_secs_f64() / total.as_secs_f64()
    );
    println!(
        "  1 回 p50 {:.2?}  p95 {:.2?}  p99 {:.2?}  最大 {:.2?}",
        rank(50),
        rank(95),
        rank(99),
        times[blocks - 1]
    );
    println!("  渡すまでに待たせた最大 {} ms", held * 1_000 / RATE);
    println!(
        "  メモリの増え {} KB",
        status_kb("VmHWM:").saturating_sub(start_kb)
    );
}
