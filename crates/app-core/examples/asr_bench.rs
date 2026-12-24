//! 認識イベントの反映の計測（長い音声の文字起こし中に、1 件の反映がどれだけ重いか）。
//!
//! `cargo run --release -p app-core --example asr_bench [発話数...]`（既定 2100 6000）
//! 音声を取り込んだ Core へ、1 発話につき「確定・話者・正文（本文と同じ）」の 3 件を
//! 記録つきの反映（`apply_journaled_event`）で渡し、最後の 500 発話について種類ごとの
//! 1 件あたりの時間と、画面へ送る JSON の大きさを出す。認識ライブラリは使わない。

use std::time::{Duration, Instant};

use app_core::{AudioTrack, Core, EngineAvailability};
use asr_adapter::{AsrEvent, EventKind};
use contract::CommandResult;
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

const RATE: u32 = 16_000;
/// 測る発話数（終わりから数える。文書が長くなったときの値を見る）。
const MEASURED: u32 = 500;
const JOURNAL: &str = "0123456789abcdef0123456789abcdef";
/// 1 発話の長さ（秒）。
const SPAN: f64 = 1.5;

/// 1 種類のイベントの計測値。
#[derive(Default)]
struct Samples {
    apply: Vec<Duration>,
    encode: Vec<Duration>,
    bytes: usize,
}

fn median(samples: &mut [Duration]) -> Duration {
    samples.sort();
    samples[samples.len() / 2]
}

fn event(kind: EventKind, n: u32) -> AsrEvent {
    let t0 = f64::from(n) * SPAN;
    let t1 = t0 + SPAN - 0.1;
    AsrEvent {
        t0,
        t1,
        speech_t0: t0,
        speech_t1: t1,
        speaker: Some(format!("S{}", n % 4 + 1)),
        ..AsrEvent::new(kind, format!("今日の会議の {n} 番目の発話です"))
    }
}

/// 無音の WAV（音声の長さだけが要る）。
fn write_silence(path: &std::path::Path, frames: u32) {
    let data = frames * 2;
    let mut wav = Vec::with_capacity(44 + data as usize);
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data).to_le_bytes());
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&16_u32.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&1_u16.to_le_bytes());
    wav.extend_from_slice(&RATE.to_le_bytes());
    wav.extend_from_slice(&(RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2_u16.to_le_bytes());
    wav.extend_from_slice(&16_u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data.to_le_bytes());
    wav.resize(44 + data as usize, 0);
    std::fs::write(path, wav).expect("WAV を書けること");
}

fn bench(count: u32) {
    let dir = std::env::temp_dir().join(format!("asr-bench-{}-{count}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("作業フォルダー");
    let wav = dir.join("silence.wav");
    write_silence(&wav, (count + 1) * RATE * 3 / 2);

    let mut core = Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).expect("16 kHz")),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    core.set_engine(EngineAvailability::Ready);
    let track = AudioTrack::open(wav.to_str().expect("UTF-8")).expect("取り込めること");
    assert_eq!(core.import_audio(track).0, CommandResult::Accepted);
    let (job, _, _) = core.start_recognition().expect("始められること");

    let kinds = [EventKind::Final, EventKind::Speaker, EventKind::Normalized];
    let mut samples = kinds.map(|_| Samples::default());
    let mut sequence = 0;
    let started = Instant::now();
    for n in 0..count {
        for (kind, samples) in kinds.into_iter().zip(&mut samples) {
            sequence += 1;
            let event = event(kind, n);
            let at = Instant::now();
            let (applied, events) = core
                .apply_journaled_event(JOURNAL, job.generation.0, sequence, event)
                .expect("反映できること");
            let apply = at.elapsed();
            assert!(applied);
            let at = Instant::now();
            let json = serde_json::to_vec(&events).expect("JSON にできること");
            let encode = at.elapsed();
            if n + MEASURED >= count {
                samples.apply.push(apply);
                samples.encode.push(encode);
                samples.bytes += json.len();
            }
        }
    }
    let total = started.elapsed();
    assert_eq!(core.document().segments().len(), count as usize);

    println!("発話 {count}（全体 {total:.2?}）");
    for (kind, samples) in kinds.into_iter().zip(&mut samples) {
        println!(
            "  {:<10} 反映 {:>9.1?}  JSON 化 {:>9.1?}  送る量 {:>6} バイト/件",
            kind.name(),
            median(&mut samples.apply),
            median(&mut samples.encode),
            samples.bytes / samples.apply.len(),
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

fn main() {
    let counts: Vec<u32> = std::env::args()
        .skip(1)
        .map(|a| a.parse().expect("発話数"))
        .collect();
    for count in if counts.is_empty() {
        vec![2100, 6000]
    } else {
        counts
    } {
        bench(count);
    }
}
