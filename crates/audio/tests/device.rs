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

/// マイクと PC の音を同時に録る。`MEETING_SECONDS` 秒録り、左右の音（f32・16 kHz・2 ch）を `MEETING_DUMP` に書く。
#[test]
#[ignore = "音声デバイスが要る"]
fn records_the_microphone_and_the_computer_sound_together() {
    let seconds = std::env::var("MEETING_SECONDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(3);
    let id = std::env::var("MEETING_ID").unwrap_or_else(|_| audio::MEETING_DEFAULT.into());
    let mut source = audio::open_input(Some(&id)).expect("Web会議");
    eprintln!("{:?}", source.device_name());
    assert_eq!((source.sample_rate(), source.channels()), (16_000, 2));
    let started = std::time::Instant::now();
    let mut pcm = Vec::new();
    while started.elapsed() < Duration::from_secs(seconds) {
        let read = source.read(&mut pcm, Duration::from_millis(20));
        assert_eq!(read, audio::SourceRead::Ok);
        while let Some(notice) = source.take_notice() {
            eprintln!("{:.2}: {notice:?}", started.elapsed().as_secs_f64());
        }
    }
    source.stop();
    while source.read(&mut pcm, Duration::ZERO) == audio::SourceRead::Ok {}
    #[allow(clippy::cast_precision_loss)]
    let recorded = (pcm.len() / 2) as f64 / 16_000.0;
    eprintln!(
        "録れた長さ {recorded:.2} 秒 / 経過 {:.2} 秒",
        started.elapsed().as_secs_f64()
    );
    if let Ok(path) = std::env::var("MEETING_DUMP") {
        let bytes: Vec<u8> = pcm.iter().flat_map(|s| s.to_le_bytes()).collect();
        std::fs::write(path, bytes).expect("書き出し");
    }
    #[allow(clippy::cast_precision_loss)]
    let expected = seconds as f64;
    assert!((recorded - expected).abs() < 1.0, "{recorded}");
}
