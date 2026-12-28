//! 長い音声の計測: .vdoc への保存・開く・各形式への書き出しの時間と最大メモリの増え方。
//!
//! `cargo run --release -p vdoc --example export_bench [分...]`（既定 30 120）
//! 声に似せた強弱のある音（16 kHz モノラルと 48 kHz ステレオ、16 bit WAV）を作り、1 つの処理ごとに
//! 新しいプロセスで 1 回測る。メモリは処理の直前の常駐量からの最大の増分（Linux だけ）。

use std::io::{BufWriter, Write};
use std::path::Path;
use std::process::Command;
use std::time::Instant;

use audio::AudioSource;
use domain::{Id16, SampleRate, TranscriptDocument};
use vdoc::{
    AppStamp, AudioFormat, AudioPayload, History, ProjectMeta, ProjectSnapshot, RevisionPlan,
};

/// 子プロセスとして 1 回だけ測る印。
const ONCE: &str = "--once";

/// 0.4 秒ごとに強さの変わる、倍音のある音に雑音を少し混ぜたもの。
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
fn write_wav(path: &Path, rate: u32, channels: u16, minutes: u32) {
    let frames = rate * 60 * minutes;
    let block = u32::from(channels) * 2;
    let len = frames * block;
    let mut out = BufWriter::new(std::fs::File::create(path).expect("WAV"));
    let mut header = b"RIFF".to_vec();
    header.extend((36 + len).to_le_bytes());
    header.extend(b"WAVEfmt \x10\0\0\0\x01\0");
    header.extend(channels.to_le_bytes());
    header.extend(rate.to_le_bytes());
    header.extend((rate * block).to_le_bytes());
    header.extend((channels * 2).to_le_bytes());
    header.extend(b"\x10\0data");
    header.extend(len.to_le_bytes());
    out.write_all(&header).expect("WAV");
    // 10 秒分を作って繰り返す。
    let mut noise = 1_u32;
    let part: Vec<u8> = (0..rate * 10)
        .flat_map(|i| {
            let t = i as f32 / rate as f32;
            noise = noise.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let loud = [0.0, 0.3, 0.6, 0.2, 0.5][(i / (rate * 2 / 5)) as usize % 5];
            let voice: f32 = (1..6)
                .map(|k| (std::f32::consts::TAU * 140.0 * k as f32 * t).sin() / k as f32)
                .sum();
            let value = voice * loud * 0.4 + (noise >> 16) as f32 / 65_536.0 * 0.01;
            let bytes = ((value * 32_767.0) as i16).to_le_bytes();
            std::iter::repeat_n(bytes, usize::from(channels)).flatten()
        })
        .collect();
    for _ in 0..minutes * 6 {
        out.write_all(&part).expect("WAV");
    }
    out.flush().expect("WAV");
}

fn id(n: u32) -> Id16 {
    Id16::parse(&format!("{n:016x}")).expect("16 文字")
}

fn snapshot(audio: AudioPayload, rate: u32) -> ProjectSnapshot {
    let app = AppStamp {
        app: "export_bench".into(),
        version: "0".into(),
    };
    ProjectSnapshot {
        meta: ProjectMeta {
            project_id: id(1),
            title: None,
            created_at: "2026-01-01T00:00:00Z".into(),
            created_by: app.clone(),
        },
        document: TranscriptDocument::empty(SampleRate::new(rate).expect("周波数")),
        speakers: Vec::new(),
        audio: Some(audio),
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
fn status_mb(key: &str) -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            let line = status.lines().find(|line| line.starts_with(key))?;
            line.split_whitespace().nth(1)?.parse::<u64>().ok()
        })
        .unwrap_or(0)
        / 1024
}

fn run_once(what: &str, input: &Path, output: &Path) {
    let source = AudioSource::file(input);
    let before = status_mb("VmRSS:");
    let started = Instant::now();
    match what {
        "save" => {
            let rate = audio::open_source(&source).expect("音声").sample_rate();
            let recording = AudioPayload::Recording { source };
            drop(vdoc::save(output, &snapshot(recording, rate)).expect("保存"));
        }
        "open" => drop(vdoc::open(output).expect("開く")),
        _ => {
            let format = match what {
                "flac" => AudioFormat::Flac,
                "mp3" => AudioFormat::Mp3,
                "aac" => AudioFormat::Aac,
                _ => AudioFormat::Wav,
            };
            let file = std::fs::File::create(output).expect("書き出し先");
            vdoc::export_audio(&source, format, file, output).expect("書き出し");
        }
    }
    println!(
        "{:.2} {}",
        started.elapsed().as_secs_f64(),
        status_mb("VmHWM:").saturating_sub(before)
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let [once, what, input, output] = args.as_slice()
        && once == ONCE
    {
        run_once(what, Path::new(input), Path::new(output));
        return;
    }
    let mut lengths: Vec<u32> = args.iter().map(|a| a.parse().expect("分")).collect();
    if lengths.is_empty() {
        lengths = vec![30, 120];
    }
    let program = std::env::current_exe().expect("自分の場所");
    let dir = std::env::temp_dir().join(format!("export-bench-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("一時フォルダ");
    let input = dir.join("in.wav");
    for minutes in lengths {
        for (rate, channels) in [(16_000, 1), (48_000, 2)] {
            // WAV の大きさは 32 ビットまで。
            let bytes = u64::from(rate * 60 * u32::from(channels) * 2) * u64::from(minutes);
            if u32::try_from(bytes + 36).is_err() {
                continue;
            }
            write_wav(&input, rate, channels, minutes);
            println!("{minutes} 分・{rate} Hz・{channels} チャンネル");
            for (what, label) in [
                ("save", "保存（FLAC にして入れる）"),
                ("open", "開く"),
                ("wav", "WAV（そのまま写す）"),
                ("flac", "FLAC"),
                ("mp3", "MP3"),
                ("aac", "AAC"),
            ] {
                if what == "aac" && !cfg!(windows) {
                    continue;
                }
                let output = dir.join(if matches!(what, "save" | "open") {
                    "doc.vdoc"
                } else {
                    "out"
                });
                let result = Command::new(&program)
                    .args([ONCE, what])
                    .args([&input, &output])
                    .output()
                    .expect("子プロセス");
                let text = String::from_utf8_lossy(&result.stdout).into_owned();
                let (seconds, growth) = text.trim().split_once(' ').expect("結果");
                let size = std::fs::metadata(&output).map_or(0, |m| m.len()) / 1_000_000;
                println!(
                    "  {seconds:>7} 秒  最大メモリの増分 {growth:>4} MB  {size:>5} MB  {label}"
                );
            }
        }
    }
    std::fs::remove_dir_all(dir).expect("片付け");
}
