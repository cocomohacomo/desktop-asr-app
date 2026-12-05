//! 実マイクでの確認。音声デバイスが要るので既定では実行しない。
//!
//! ```bash
//! cargo test -p audio --features capture --test mic -- --ignored --nocapture
//! ```
//!
//! `MIC_DEVICE` でデバイス ID を指定できる（Linux の音声デバイスが無い環境では `alsa:null`）。
#![cfg(feature = "capture")]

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
