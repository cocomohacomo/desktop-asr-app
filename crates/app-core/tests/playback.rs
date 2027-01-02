//! Segment ループ再生（取り込み → 認識 → 本文のキャレット移動に合わせた再生）。

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app_core::{Core, CoreHandle, EngineAvailability, FileLoader, Recognizer, Services};
use asr_adapter::{AsrEvent, Delivery, EventKind};
use audio::{OutputSink, Player};
use contract::{
    Command, CommandResult, CoreEvent, Id16, LoopMode, PlaybackMode, PlaybackView, RejectCode,
    StreamEvent, TextPos,
};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

const RATE: u32 = 16_000;

/// 値 = (フレーム番号 % 30000) / 32768 の 16 ビット mono WAV（鳴った位置を値から分かるように）。
fn write_wav(path: &Path, frames: u32) {
    let data_len = frames * 2;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&RATE.to_le_bytes());
    bytes.extend_from_slice(&(RATE * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        bytes.extend_from_slice(&((i % 30_000) as i16).to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

fn frame_of(value: f32) -> u64 {
    (value * 32_768.0).round() as u64
}

type DeliverySink = Box<dyn FnMut(Delivery) + Send>;

/// `finish` で 2 つの発話（0.5〜1.0 秒、1.25〜1.75 秒）を返す認識器。
struct TwoUtterances(Mutex<Option<DeliverySink>>);

impl Recognizer for TwoUtterances {
    fn new_session(&self) -> Result<(), String> {
        Ok(())
    }
    fn feed(&self, _samples: Vec<f32>) -> Result<(), String> {
        Ok(())
    }
    fn finish(&self) -> Result<(), String> {
        if let Some(sink) = self.0.lock().unwrap().as_mut() {
            for (text, t0, t1, char_times) in [
                ("一つ目", 0.5, 1.0, vec![]),
                ("二つ目", 1.25, 1.75, vec![1.25, 1.45, 1.6]),
            ] {
                sink(Delivery::Event(AsrEvent {
                    t0,
                    t1,
                    speech_t0: t0,
                    speech_t1: t1,
                    raw_text: Some(text.into()),
                    char_times,
                    ..AsrEvent::new(EventKind::Final, text)
                }));
            }
        }
        Ok(())
    }
    fn cancel(&self) -> Result<(), String> {
        Ok(())
    }
}

/// 実時間で鳴らす擬似デバイス。
#[derive(Clone)]
struct FakeSink {
    queue: Arc<Mutex<VecDeque<f32>>>,
    heard: Arc<Mutex<Vec<f32>>>,
    played: Arc<AtomicU64>,
    volume: Arc<Mutex<f32>>,
}

impl FakeSink {
    fn new() -> Self {
        let sink = Self {
            queue: Arc::default(),
            heard: Arc::default(),
            played: Arc::default(),
            volume: Arc::new(Mutex::new(1.0)),
        };
        let clock = sink.clone();
        std::thread::spawn(move || {
            // 経過時間から鳴らす量を決める（sleep の粒度が粗い OS でも実時間で進む）。
            let start = std::time::Instant::now();
            let mut consumed = 0u64;
            while Arc::strong_count(&clock.queue) > 1 {
                std::thread::sleep(Duration::from_millis(1));
                let due = (start.elapsed().as_secs_f64() * f64::from(RATE)) as u64;
                let volume = *clock.volume.lock().unwrap();
                let mut queue = clock.queue.lock().unwrap();
                let n = queue.len().min((due - consumed) as usize);
                // 出力が空でも時間は進む（無音を鳴らしたのと同じ）。
                consumed = due;
                let frames: Vec<f32> = queue.drain(..n).map(|x| x * volume).collect();
                drop(queue);
                clock.heard.lock().unwrap().extend(frames);
                clock.played.fetch_add(n as u64, Ordering::AcqRel);
            }
        });
        sink
    }
}

impl OutputSink for FakeSink {
    fn sample_rate(&self) -> u32 {
        RATE
    }
    fn channels(&self) -> u16 {
        1
    }
    fn free_frames(&self) -> usize {
        1_600usize.saturating_sub(self.queue.lock().unwrap().len())
    }
    fn push(&mut self, samples: &[f32]) {
        self.queue.lock().unwrap().extend(samples);
    }
    fn flush(&mut self) {
        self.queue.lock().unwrap().clear();
    }
    fn played_frames(&self) -> u64 {
        self.played.load(Ordering::Acquire)
    }
    fn set_volume(&mut self, volume: f32) {
        *self.volume.lock().unwrap() = volume;
    }
}

struct Setup {
    handle: CoreHandle,
    events: Receiver<CoreEvent>,
    stream: Receiver<StreamEvent>,
    sink: FakeSink,
    segments: Vec<Id16>,
    _dir: PathBuf,
}

fn wait_for(rx: &Receiver<CoreEvent>, pred: impl Fn(&CoreEvent) -> bool) -> CoreEvent {
    loop {
        let event = rx
            .recv_timeout(Duration::from_secs(5))
            .expect("イベントが届きません");
        if pred(&event) {
            return event;
        }
    }
}

fn playback_state(rx: &Receiver<CoreEvent>) -> PlaybackView {
    match wait_for(rx, |e| matches!(e, CoreEvent::PlaybackStateChanged { .. })) {
        CoreEvent::PlaybackStateChanged { playback } => playback,
        _ => unreachable!(),
    }
}

/// 3 秒の音声を取り込んで認識し、Segment を 2 つ作る。
fn setup(name: &str) -> Setup {
    let dir = std::env::temp_dir().join(format!("app-core-play-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let wav = dir.join("a.wav");
    write_wav(&wav, RATE * 3);

    let core = Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    let handle = CoreHandle::spawn(core);
    let (tx, events) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    let (stx, stream) = mpsc::channel();
    handle.subscribe_stream(Box::new(move |e| stx.send(e.clone()).is_ok()));
    let sink = FakeSink::new();
    let player = Player::start(Box::new(sink.clone()), handle.playback_sink()).unwrap();
    let recognizer = Arc::new(TwoUtterances(Mutex::new(Some(Box::new(handle.asr_sink())))));
    handle.attach(
        Services {
            recognizer: Some(recognizer),
            loader: Some(Arc::new(FileLoader)),
            player: Some(player),
            ..Services::default()
        },
        EngineAvailability::Ready,
    );
    let path = wav.to_string_lossy().into_owned();
    assert_eq!(
        handle.execute(Command::ImportAudio { path }),
        CommandResult::Accepted
    );
    assert_eq!(
        handle.execute(Command::StartRecognition),
        CommandResult::Accepted
    );
    let mut segments = Vec::new();
    while segments.len() < 2 {
        if let CoreEvent::FinalCommitted { segment_ids, .. } =
            wait_for(&events, |e| matches!(e, CoreEvent::FinalCommitted { .. }))
        {
            segments.extend(segment_ids);
        }
    }
    Setup {
        handle,
        events,
        stream,
        sink,
        segments,
        _dir: dir,
    }
}

fn reject_code(result: &CommandResult) -> Option<RejectCode> {
    match result {
        CommandResult::Rejected { code, .. } => Some(*code),
        CommandResult::Accepted => None,
    }
}

fn positions(stream: &Receiver<StreamEvent>, wait: Duration) -> Vec<u64> {
    let deadline = std::time::Instant::now() + wait;
    let mut out = Vec::new();
    while let Some(left) = deadline.checked_duration_since(std::time::Instant::now()) {
        if let Ok(StreamEvent::PlaybackPosition { position }) = stream.recv_timeout(left) {
            out.push(position.0);
        }
    }
    out
}

#[test]
fn segment_loop_follows_the_caret() {
    let Setup {
        handle,
        events,
        stream,
        sink,
        segments,
        ..
    } = setup("loop");
    // はじめは発話のくり返し。キャレットが無いと始められない。
    assert_eq!(
        reject_code(&handle.execute(Command::SetPlaybackMode {
            mode: PlaybackMode::Playing
        })),
        Some(RejectCode::NoTargetSegment)
    );
    let first = segments[0].clone();
    assert_eq!(
        handle.execute(Command::SetLoopSegment {
            segment_id: first.clone()
        }),
        CommandResult::Accepted
    );
    assert_eq!(playback_state(&events).segment_id, Some(first));
    assert_eq!(
        handle.execute(Command::SetPlaybackMode {
            mode: PlaybackMode::Playing
        }),
        CommandResult::Accepted
    );
    assert_eq!(playback_state(&events).mode, PlaybackMode::Playing);
    // 1 つ目の Segment（0.5〜1.0 秒 = 8000〜16000）だけを繰り返す。
    let seen = positions(&stream, Duration::from_millis(700));
    assert_ne!(seen.len(), 0);
    assert!(seen.iter().all(|p| (8_000..16_000).contains(p)), "{seen:?}");
    let heard = sink.heard.lock().unwrap().clone();
    assert!(
        heard
            .iter()
            .all(|v| (8_000..16_000).contains(&frame_of(*v)))
    );
    assert!(heard.len() > 8_000, "ループしている: {}", heard.len());

    // 別の Segment へ移ると、その先頭（1.25 秒 = 20000）から。
    let before = sink.heard.lock().unwrap().len();
    handle.execute(Command::SetLoopSegment {
        segment_id: segments[1].clone(),
    });
    std::thread::sleep(Duration::from_millis(300));
    let heard = sink.heard.lock().unwrap().clone();
    let after: Vec<u64> = heard[before..].iter().map(|v| frame_of(*v)).collect();
    let switched = after
        .iter()
        .position(|f| *f == 20_000)
        .expect("新しい先頭から");
    assert!(switched < 2_000, "切り替えが遅い: {switched}");
    assert!(
        after[switched..]
            .iter()
            .all(|f| (20_000..28_000).contains(f))
    );

    // 停止で鳴り止む。
    handle.execute(Command::SetPlaybackMode {
        mode: PlaybackMode::Stop,
    });
    std::thread::sleep(Duration::from_millis(50));
    let stopped = sink.heard.lock().unwrap().len();
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(sink.heard.lock().unwrap().len(), stopped);
}

/// Space: 本文の文字の位置から鳴らし始め、2 周目からは発話の先頭からくり返す。
#[test]
fn play_from_text_starts_at_the_char_and_loops_the_segment() {
    let Setup {
        handle,
        events,
        sink,
        segments,
        ..
    } = setup("from-text");
    let play = |segment: &Id16, offset, loop_mode| {
        handle.execute(Command::PlayFromText {
            at: TextPos {
                segment_id: segment.clone(),
                offset,
            },
            loop_mode,
        })
    };
    // 1.6 秒 = 25600 の「目」から、1.25〜1.75 秒の発話を回る。
    assert_eq!(
        play(&segments[1], 2, LoopMode::Segment),
        CommandResult::Accepted
    );
    let playback = playback_state(&events);
    assert_eq!(playback.mode, PlaybackMode::Playing);
    assert_eq!(playback.loop_mode, LoopMode::Segment);
    assert_eq!(playback.segment_id, Some(segments[1].clone()));
    std::thread::sleep(Duration::from_millis(500));
    let heard: Vec<u64> = sink
        .heard
        .lock()
        .unwrap()
        .iter()
        .map(|v| frame_of(*v))
        .collect();
    assert_eq!(heard[0], 25_600);
    let second = heard.iter().position(|f| *f == 20_000).expect("2 周目");
    assert_eq!(second, 28_000 - 25_600);
    assert!(heard.iter().all(|f| (20_000..28_000).contains(f)));

    // 再生中でも鳴らし直す。時刻の無い発話・発話の末尾は、発話の先頭から。
    for (segment, offset, start) in [(0, 2, 8_000), (1, 3, 20_000)] {
        let before = sink.heard.lock().unwrap().len();
        assert_eq!(
            play(&segments[segment], offset, LoopMode::Off),
            CommandResult::Accepted
        );
        std::thread::sleep(Duration::from_millis(200));
        let heard = sink.heard.lock().unwrap();
        assert!(
            heard[before..].iter().any(|v| frame_of(*v) == start),
            "{start} から"
        );
    }
    let missing = Id16("0000000000000000".into());
    assert_eq!(
        reject_code(&play(&missing, 0, LoopMode::Segment)),
        Some(RejectCode::NoTargetSegment)
    );
}

/// 止まっているあいだも、画面の時刻と再生位置の線は「次に鳴らし始める位置」を指す。
#[test]
fn stop_and_seek_while_stopped_move_the_shown_position() {
    let Setup { handle, stream, .. } = setup("resting");
    handle.execute(Command::SetLoop {
        mode: LoopMode::Off,
    });
    let mode = |mode| handle.execute(Command::SetPlaybackMode { mode });
    assert_eq!(mode(PlaybackMode::Playing), CommandResult::Accepted);
    let seen = positions(&stream, Duration::from_millis(300));
    assert!(seen.iter().any(|p| *p > 0), "{seen:?}");
    // 停止すると先頭へ戻り、遅れて届いた位置で上書きされない。
    assert_eq!(mode(PlaybackMode::Stop), CommandResult::Accepted);
    let seen = positions(&stream, Duration::from_millis(200));
    assert_eq!(seen.last(), Some(&0), "{seen:?}");
    // 停止中・一時停止中の頭出しも見える。
    assert_eq!(
        handle.execute(Command::Seek {
            position: contract::SamplePos(32_000)
        }),
        CommandResult::Accepted
    );
    assert_eq!(
        positions(&stream, Duration::from_millis(100)).last(),
        Some(&32_000)
    );
    assert_eq!(mode(PlaybackMode::Playing), CommandResult::Accepted);
    assert_eq!(mode(PlaybackMode::Paused), CommandResult::Accepted);
    let paused = positions(&stream, Duration::from_millis(100));
    assert!(paused.last().is_some_and(|p| *p >= 32_000), "{paused:?}");
}

#[test]
fn rate_and_volume_are_validated_and_applied() {
    let Setup {
        handle,
        events,
        sink,
        segments,
        ..
    } = setup("rate");
    assert_eq!(
        reject_code(&handle.execute(Command::SetRate { rate: 6.0 })),
        Some(RejectCode::InvariantViolation)
    );
    assert_eq!(
        reject_code(&handle.execute(Command::SetVolume { volume: 1.5 })),
        Some(RejectCode::InvariantViolation)
    );
    assert_eq!(
        handle.execute(Command::SetVolume { volume: 0.5 }),
        CommandResult::Accepted
    );
    let state = playback_state(&events);
    assert!((state.volume - 0.5).abs() < f32::EPSILON);
    handle.execute(Command::SetLoopSegment {
        segment_id: segments[0].clone(),
    });
    handle.execute(Command::SetLoop {
        mode: LoopMode::Segment,
    });
    handle.execute(Command::SetPlaybackMode {
        mode: PlaybackMode::Playing,
    });
    std::thread::sleep(Duration::from_millis(200));
    let heard = sink.heard.lock().unwrap().clone();
    // 音量 50%: 値が半分（= フレーム番号の半分）。
    assert!(heard.iter().all(|v| (4_000..8_000).contains(&frame_of(*v))));
    handle.execute(Command::SetPlaybackMode {
        mode: PlaybackMode::Stop,
    });
}

#[test]
fn removing_the_playing_segment_keeps_playback() {
    let Setup {
        handle,
        events,
        segments,
        ..
    } = setup("remove");
    handle.execute(Command::SetLoopSegment {
        segment_id: segments[1].clone(),
    });
    assert_eq!(
        playback_state(&events).segment_id,
        Some(segments[1].clone())
    );
    handle.execute(Command::SetPlaybackMode {
        mode: PlaybackMode::Playing,
    });
    assert_eq!(playback_state(&events).mode, PlaybackMode::Playing);
    // 2 つ目の本文をすべて消す → Segment が無くなる。
    let doc_revision = {
        let (tx, rx) = mpsc::channel();
        handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
        match rx.recv_timeout(Duration::from_secs(5)).unwrap() {
            CoreEvent::DocumentSnapshot { document } => document.doc_revision,
            _ => panic!("最初は DocumentSnapshot"),
        }
    };
    let span = contract::TextSpan {
        start: contract::TextPos {
            segment_id: segments[1].clone(),
            offset: 0,
        },
        end: contract::TextPos {
            segment_id: segments[1].clone(),
            offset: 3,
        },
    };
    assert_eq!(
        handle.execute(Command::CommitSegmentEdit {
            base_doc_revision: doc_revision,
            ops: vec![contract::TextOp::Delete { range: span }],
        }),
        CommandResult::Accepted
    );
    let state = playback_state(&events);
    // 編集では再生を止めない。
    assert_eq!(
        (state.mode, state.segment_id),
        (PlaybackMode::Playing, None)
    );
    // 無いSegmentは対象にできない。
    assert_eq!(
        reject_code(&handle.execute(Command::SetLoopSegment {
            segment_id: segments[1].clone()
        })),
        Some(RejectCode::NoTargetSegment)
    );
}

/// 通常の再生はキャレットの発話の先頭から音声の終わりへ続け、一時停止は位置を保ち、
/// 再開はそこから。終わりまで鳴ったら止まる。
#[test]
fn normal_playback_pauses_resumes_and_ends() {
    let Setup {
        handle,
        events,
        stream,
        sink,
        segments,
        ..
    } = setup("normal");
    handle.execute(Command::SetLoop {
        mode: LoopMode::Off,
    });
    playback_state(&events);
    handle.execute(Command::SetLoopSegment {
        segment_id: segments[0].clone(),
    });
    playback_state(&events);
    assert_eq!(
        handle.execute(Command::SetPlaybackMode {
            mode: PlaybackMode::Playing
        }),
        CommandResult::Accepted
    );
    assert_eq!(playback_state(&events).loop_mode, LoopMode::Off);
    std::thread::sleep(Duration::from_millis(700));
    // 発話の終わり（16000）で戻らずに先へ進む。
    let heard: Vec<u64> = sink
        .heard
        .lock()
        .unwrap()
        .iter()
        .map(|v| frame_of(*v))
        .collect();
    assert_eq!(heard.first(), Some(&8_000), "キャレットの発話の先頭から");
    assert!(heard.iter().any(|f| *f >= 16_000), "発話を越えて続ける");

    handle.execute(Command::SetPlaybackMode {
        mode: PlaybackMode::Paused,
    });
    let paused = playback_state(&events);
    assert_eq!(paused.mode, PlaybackMode::Paused);
    let cue = paused.cue.expect("一時停止は位置を保つ").0;
    assert!(cue > 8_000, "{cue}");
    std::thread::sleep(Duration::from_millis(50));
    let before = sink.heard.lock().unwrap().len();
    handle.execute(Command::SetPlaybackMode {
        mode: PlaybackMode::Playing,
    });
    std::thread::sleep(Duration::from_millis(200));
    let resumed = frame_of(sink.heard.lock().unwrap()[before]);
    assert!(
        resumed.abs_diff(cue) < 2_000,
        "止めた位置から: {resumed} / {cue}"
    );

    // 終わり（48000）まで鳴ったら止まり、位置を忘れる。
    handle.execute(Command::Seek {
        position: contract::SamplePos(47_000),
    });
    let ended = wait_for(
        &events,
        |e| matches!(e, CoreEvent::PlaybackStateChanged { playback } if playback.mode == PlaybackMode::Stop),
    );
    let CoreEvent::PlaybackStateChanged { playback } = ended else {
        unreachable!()
    };
    assert_eq!(playback.cue, None);
    let _ = positions(&stream, Duration::from_millis(10));
}

/// A-B ループは A < B の点のあいだだけを繰り返し、点を消すとループなしに戻る。
#[test]
fn ab_loop_repeats_between_the_points() {
    let Setup {
        handle,
        events,
        sink,
        ..
    } = setup("ab");
    // 点が無いと A-B ループにできない。A >= B は拒否。
    assert_eq!(
        reject_code(&handle.execute(Command::SetLoop {
            mode: LoopMode::Range
        })),
        Some(RejectCode::InvariantViolation)
    );
    assert_eq!(
        reject_code(&handle.execute(Command::SetLoopPoints {
            a: Some(contract::SamplePos(5_000)),
            b: Some(contract::SamplePos(5_000)),
        })),
        Some(RejectCode::InvariantViolation)
    );
    handle.execute(Command::SetLoopPoints {
        a: Some(contract::SamplePos(4_000)),
        b: Some(contract::SamplePos(6_000)),
    });
    let state = playback_state(&events);
    assert_eq!(
        (state.loop_a, state.loop_b),
        (
            Some(contract::SamplePos(4_000)),
            Some(contract::SamplePos(6_000))
        )
    );
    handle.execute(Command::SetLoop {
        mode: LoopMode::Range,
    });
    playback_state(&events);
    handle.execute(Command::SetPlaybackMode {
        mode: PlaybackMode::Playing,
    });
    std::thread::sleep(Duration::from_millis(400));
    let heard = sink.heard.lock().unwrap().clone();
    assert!(heard.len() > 4_000, "繰り返している: {}", heard.len());
    assert!(heard.iter().all(|v| (4_000..6_000).contains(&frame_of(*v))));

    // 点を消すとループなしに戻る（鳴らし続ける）。
    handle.execute(Command::SetLoopPoints { a: None, b: None });
    let CoreEvent::PlaybackStateChanged { playback: state } = wait_for(
        &events,
        |e| matches!(e, CoreEvent::PlaybackStateChanged { playback } if playback.loop_a.is_none()),
    ) else {
        unreachable!()
    };
    assert_eq!(
        (state.loop_mode, state.mode),
        (LoopMode::Off, PlaybackMode::Playing)
    );
    handle.execute(Command::SetPlaybackMode {
        mode: PlaybackMode::Stop,
    });
}

/// はじめは発話のくり返し。A-B の点を消すと、発話のくり返しに戻る。
#[test]
fn loop_starts_with_and_returns_to_the_segment() {
    let Setup {
        handle,
        events,
        stream,
        segments,
        ..
    } = setup("returns");
    handle.execute(Command::SetLoopSegment {
        segment_id: segments[0].clone(),
    });
    assert_eq!(playback_state(&events).loop_mode, LoopMode::Segment);
    let points = |a: Option<u64>, b: Option<u64>| {
        handle.execute(Command::SetLoopPoints {
            a: a.map(contract::SamplePos),
            b: b.map(contract::SamplePos),
        });
    };
    points(Some(30_000), Some(34_000));
    handle.execute(Command::SetLoop {
        mode: LoopMode::Range,
    });
    handle.execute(Command::SetPlaybackMode {
        mode: PlaybackMode::Playing,
    });
    let playing = |e: &CoreEvent| matches!(e, CoreEvent::PlaybackStateChanged { playback } if playback.mode == PlaybackMode::Playing);
    wait_for(&events, playing);
    // キャレットの発話が動いても、始めた区間を続ける。
    handle.execute(Command::SetLoopSegment {
        segment_id: segments[1].clone(),
    });
    let _ = positions(&stream, Duration::from_millis(50));
    let seen = positions(&stream, Duration::from_millis(400));
    assert!(
        seen.iter().all(|p| (30_000..34_000).contains(p)),
        "{seen:?}"
    );
    wait_for(&events, playing);
    points(None, None);
    assert_eq!(playback_state(&events).loop_mode, LoopMode::Segment);
    let _ = positions(&stream, Duration::from_millis(100));
    let seen = positions(&stream, Duration::from_millis(400));
    assert!(
        seen.iter().all(|p| (20_000..28_000).contains(p)),
        "{seen:?}"
    );
}
