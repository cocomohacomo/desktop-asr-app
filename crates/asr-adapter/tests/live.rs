//! 実ライブラリでの結合テスト。ライブラリとモデルが要るので既定では実行しない。
//!
//! ```bash
//! ASR_LIB=<libsherpa_embed_asr.so|dll> ASR_ROOT=<モデル配置ルート> ASR_AUDIO=<16 kHz wav> \
//!   cargo test -p asr-adapter -- --ignored
//! ```

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use asr_adapter::{
    AsrEvent, Delivery, EngineOptions, EventKind, Library, LiveConfig, LiveEngine, SAMPLE_RATE,
};

struct Fixture {
    library: Library,
    root: PathBuf,
    audio: Vec<f32>,
}

fn fixture() -> Fixture {
    let env =
        |k: &str| PathBuf::from(std::env::var(k).unwrap_or_else(|_| panic!("{k} を指定する")));
    let library = Library::load(&env("ASR_LIB")).expect("ライブラリ");
    let audio = library
        .decode_file(&env("ASR_AUDIO"))
        .expect("音声")
        .to_mono();
    Fixture {
        library,
        root: env("ASR_ROOT"),
        audio,
    }
}

type Log = Arc<Mutex<Vec<Delivery>>>;

fn spawn(f: &Fixture, options: EngineOptions) -> (LiveEngine, Log) {
    let log: Log = Arc::default();
    let sink = Arc::clone(&log);
    let engine = LiveEngine::spawn(
        &f.library,
        LiveConfig {
            options,
            ..LiveConfig::default()
        },
        move |d| sink.lock().unwrap().push(d),
    )
    .expect("エンジンのスレッド");
    (engine, log)
}

fn finals(log: &Log) -> Vec<AsrEvent> {
    log.lock()
        .unwrap()
        .iter()
        .filter_map(|d| match d {
            Delivery::Event(e) if e.kind == EventKind::Final => Some(e.clone()),
            _ => None,
        })
        .collect()
}

#[test]
#[ignore = "ASRライブラリとモデルが必要"]
fn feeds_before_ready_and_delivers_every_final_in_order() {
    let f = fixture();
    let (engine, log) = spawn(&f, EngineOptions::live(&f.root));
    // 準備前に feed しても失われない。
    for piece in f.audio.chunks(SAMPLE_RATE / 50) {
        engine.feed(piece).unwrap();
    }
    engine.finish().unwrap();
    let stats = engine.stats();
    assert_eq!(stats.queued_samples, 0);
    assert_eq!(stats.pushed_samples, f.audio.len() as u64);
    engine.shutdown(false);
    let finals = finals(&log);
    assert_ne!(finals.len(), 0);
    assert!(
        finals
            .windows(2)
            .all(|w| w[0].t0 <= w[1].t0 && w[0].seq < w[1].seq)
    );
    assert!(matches!(log.lock().unwrap()[0], Delivery::Ready(_)));
}

#[test]
#[ignore = "ASRライブラリとモデルが必要"]
fn cancel_stops_delivery_at_once_and_the_engine_continues() {
    let f = fixture();
    let (engine, log) = spawn(&f, EngineOptions::live(&f.root));
    engine.finish().unwrap(); // 準備完了まで待つ
    for _ in 0..3 {
        engine.feed(&f.audio).unwrap();
    }
    let started = Instant::now();
    engine.cancel().unwrap();
    assert!(
        started.elapsed() < Duration::from_millis(50),
        "cancel は待たない"
    );
    let delivered_at_cancel = log.lock().unwrap().len();
    // 取り消しと行き違いの音声は認識せず、次のセッションから新しいストリームで認識する。
    engine.feed(&f.audio).unwrap();
    engine.finish().unwrap();
    assert_eq!(finals(&log).len(), 0, "取り消した後の音声を認識した");
    engine.new_session().unwrap();
    engine.feed(&f.audio).unwrap();
    engine.finish().unwrap();
    engine.shutdown(false);
    let log = log.lock().unwrap();
    let after: Vec<&AsrEvent> = log[delivered_at_cancel..]
        .iter()
        .filter_map(|d| match d {
            Delivery::Event(e) | Delivery::Partial(e) => Some(e),
            _ => None,
        })
        .collect();
    assert!(
        after.iter().all(|e| e.stream >= 2),
        "取り消した後に古いストリームのイベントが届いた"
    );
    assert!(after.iter().any(|e| e.kind == EventKind::Final));
}

#[test]
#[ignore = "ASRライブラリとモデルが必要"]
fn controls_run_on_the_engine_thread() {
    let f = fixture();
    let (engine, log) = spawn(&f, EngineOptions::live(&f.root));
    assert_eq!(engine.set_hotwords(vec!["議事録".into()]).unwrap(), 1);
    engine.feed(&f.audio).unwrap();
    engine.finish().unwrap();
    let first = finals(&log).into_iter().next().expect("Final");
    let added = engine
        .edit_final(
            first.speech_t0,
            first.speech_t1,
            "今月十日の議事録。".into(),
            true,
        )
        .unwrap();
    assert_ne!(added.len(), 0);
    let stats = engine.engine_stats().unwrap();
    assert!(stats.get("segments").is_some());
    engine.new_session().unwrap();
    engine.shutdown(false);
}

/// 取り消しと行き違いに供給の途中の音声が届いても、次のセッションの時刻は指定した位置から始まる。
#[test]
#[ignore = "ASRライブラリとモデルが必要"]
fn a_session_after_a_late_feed_starts_at_the_given_time() {
    let f = fixture();
    let (engine, log) = spawn(&f, EngineOptions::live(&f.root));
    engine.new_session_at(10.0).unwrap();
    engine.feed(&f.audio).unwrap();
    engine.finish().unwrap();
    let expected: Vec<f64> = finals(&log).iter().map(|e| e.speech_t0).collect();
    assert_ne!(expected.len(), 0);

    engine.feed(&f.audio).unwrap();
    engine.cancel().unwrap();
    engine.feed(&f.audio[..SAMPLE_RATE]).unwrap();
    let before = finals(&log).len();
    engine.new_session_at(10.0).unwrap();
    engine.feed(&f.audio).unwrap();
    engine.finish().unwrap();
    engine.shutdown(false);
    let times: Vec<f64> = finals(&log)[before..].iter().map(|e| e.speech_t0).collect();
    assert_eq!(times.len(), expected.len());
    for (time, expected) in times.iter().zip(&expected) {
        assert!((time - expected).abs() < 0.1, "{times:?} != {expected}");
    }
}

/// Web会議のセッションではマイクの声を話者識別に使わず、次のふつうのセッションでは元に戻る。
#[test]
#[ignore = "ASRライブラリとモデルが必要"]
fn a_meeting_does_no_voice_work_on_the_microphone() {
    let f = fixture();
    let mut options = EngineOptions::live(&f.root);
    options.diarization = true;
    options.extra.push(("input_mode".into(), "separate".into()));
    options
        .extra
        .push(("channel_diarization".into(), "1".into()));
    let (engine, log) = spawn(&f, options);
    let microphone_only: Vec<f32> = f.audio.iter().flat_map(|&v| [v, 0.0]).collect();
    // （声を調べた回数, 発話の話者）
    let run = || {
        let calls = || {
            let stats = engine.engine_stats().unwrap();
            stats.get("embed_calls").unwrap().as_f64().unwrap()
        };
        engine.new_session().unwrap();
        let (calls_before, finals_before) = (calls(), finals(&log).len());
        engine.feed_interleaved(microphone_only.clone(), 2).unwrap();
        engine.finish().unwrap();
        let speakers: Vec<_> = finals(&log)[finals_before..]
            .iter()
            .map(|e| e.speaker.clone().unwrap_or_default())
            .collect();
        assert_ne!(speakers.len(), 0);
        (calls() - calls_before, speakers)
    };
    engine.set_next_meeting();
    let (calls, speakers) = run();
    assert!(calls == 0.0, "{calls}");
    assert!(
        speakers
            .iter()
            .all(|s| s == asr_adapter::MICROPHONE_SPEAKER)
    );
    let (calls, speakers) = run();
    assert!(calls > 0.0);
    assert!(
        speakers.iter().all(|s| s.starts_with("spk_")),
        "{speakers:?}"
    );
    engine.shutdown(false);
}
