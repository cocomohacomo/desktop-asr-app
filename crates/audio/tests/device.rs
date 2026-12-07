//! 実デバイス（マイク・スピーカー）での確認。音声デバイスが要るので既定では実行しない。
//!
//! ```bash
//! cargo test -p audio --features device --test device -- --ignored --nocapture --test-threads 1
//! ```
//!
//! `MIC_DEVICE` でデバイス ID を指定できる（Linux の音声デバイスが無い環境では `alsa:null`）。
#![cfg(feature = "device")]

use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use audio::{MicSource, Recorder, RecorderConfig, RecorderEvent, RecorderHandlers, recover};

#[test]
#[ignore = "音声デバイスが要る"]
fn records_two_seconds_from_the_default_microphone() {
    for device in audio::input_devices().expect("デバイス一覧") {
        eprintln!("input: {} {} {}", device.is_default, device.name, device.id);
    }
    let device = std::env::var("MIC_DEVICE").ok();
    let mic = MicSource::open(device.as_deref()).expect("マイク");
    eprintln!("{mic:?}");
    let path = std::env::temp_dir().join(format!("mic-test-{}.jrn", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let (tx, rx) = mpsc::channel();
    let pcm = Arc::new(Mutex::new(0usize));
    let counted = Arc::clone(&pcm);
    let recorder = Recorder::start(
        Box::new(mic),
        &RecorderConfig::new(&path),
        RecorderHandlers {
            on_event: Box::new(move |e| {
                let _ = tx.send(e);
            }),
            on_pcm: Box::new(move |p| *counted.lock().unwrap() += p.len()),
        },
    )
    .expect("録音開始");
    std::thread::sleep(Duration::from_secs(2));
    recorder.stop();
    let stopped = rx
        .iter()
        .find_map(|e| match e {
            RecorderEvent::Stopped(a) => Some(a),
            other => {
                eprintln!("{other:?}");
                None
            }
        })
        .expect("Stopped");
    eprintln!("{stopped:?} pcm16k={}", pcm.lock().unwrap());
    assert!(stopped.captured > 0);
    assert_eq!(recover(&path).unwrap().frames, stopped.persisted);
}

/// 440 Hz を 1 秒ループで 2 秒鳴らし、途中で音量を下げる（耳で確認する）。
#[test]
#[ignore = "音声デバイスが要る"]
fn plays_a_tone_on_the_default_output() {
    struct Tone;
    impl audio::AudioReader for Tone {
        fn sample_rate(&self) -> u32 {
            44_100
        }
        fn channels(&self) -> u16 {
            1
        }
        fn frames(&self) -> u64 {
            44_100
        }
        fn read_at(
            &mut self,
            start: u64,
            max: usize,
            out: &mut Vec<f32>,
        ) -> Result<usize, audio::AudioError> {
            let n = usize::try_from(44_100u64.saturating_sub(start))
                .unwrap()
                .min(max);
            #[allow(clippy::cast_precision_loss)]
            out.extend(
                (start..start + n as u64).map(|i| {
                    (2.0 * std::f32::consts::PI * 440.0 * i as f32 / 44_100.0).sin() * 0.2
                }),
            );
            Ok(n)
        }
    }
    let output = audio::DeviceOutput::open_default().expect("再生デバイス");
    eprintln!("{output:?}");
    let (tx, rx) = mpsc::channel();
    let player = audio::Player::start(
        Box::new(output),
        Box::new(move |r| {
            let _ = tx.send(r);
        }),
    )
    .unwrap();
    player.play(
        Box::new(Tone),
        audio::PlayRange {
            start: 0,
            end: 44_100,
            looping: true,
        },
    );
    std::thread::sleep(Duration::from_secs(1));
    player.set_volume(0.3);
    std::thread::sleep(Duration::from_secs(1));
    player.stop();
    let positions: Vec<_> = rx.try_iter().collect();
    eprintln!("reports: {}", positions.len());
    assert!(
        positions
            .iter()
            .any(|r| matches!(r, audio::PlayerReport::Position(_)))
    );
}
