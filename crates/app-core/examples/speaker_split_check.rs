//! 改段落で分かれた発話の話者の判定（ADR-0002 I-25）を、実ライブラリで確かめる。本文は出さない。
//!
//! 音声を認識した後、続く 2 つの別の話者の発話を 1 つにつなげて同じ場所で分け直し、認識のときの話者に
//! 戻るかを数える。1 人の長い発話を途中で分けたときは、話者が変わらないかを数える。
//!
//! ```bash
//! ASR_LIB=<libsherpa_embed_asr.so|dll> ASR_ROOT=<モデル配置ルート> \
//!   cargo run --release -p app-core --example speaker_split_check -- <音声> [数]
//! ```

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use app_core::{AudioTrack, Core, EngineAvailability, RecognitionInput};
use asr_adapter::{
    Delivery, DiarizationBackend, EngineOptions, Library, LiveConfig, LiveEngine, SAMPLE_RATE,
};
use contract::{Command, CommandResult, Id16, TextPos};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, Segment, SpeakerId, TranscriptDocument};

/// `input` の 16 kHz mono を `out` に足す。
fn read(input: &RecognitionInput, out: &mut Vec<f32>) {
    let (source, start, end) = match input {
        RecognitionInput::Joined(parts) => {
            for (index, part) in parts.iter().enumerate() {
                if index > 0 {
                    out.resize(out.len() + SAMPLE_RATE, 0.0);
                }
                read(part, out);
            }
            return;
        }
        RecognitionInput::File(source) => (source, 0, u64::MAX),
        RecognitionInput::FileRange { source, start, end } => (source, *start, *end),
        other => panic!("この計測では扱わない入力です: {other:?}"),
    };
    let mut reader = audio::open_source(source).expect("音声");
    let rate = reader.sample_rate();
    let mut converter = audio::Converter::new(rate, reader.channels(), false).expect("変換");
    let (mut position, mut raw) = (start, Vec::new());
    while position < end {
        raw.clear();
        let want = usize::try_from(u64::from(rate).min(end - position)).expect("1 秒分");
        let count = reader
            .read_at(position, want, &mut raw)
            .expect("読めること");
        if count == 0 {
            break;
        }
        position += count as u64;
        converter.process(&raw, out).expect("変換");
    }
    converter.finish(out).expect("変換");
}

fn run(
    core: &mut Core,
    engine: &LiveEngine,
    events: &Receiver<Delivery>,
    input: &RecognitionInput,
) {
    let mut pcm = Vec::new();
    read(input, &mut pcm);
    engine.new_session().expect("開始");
    std::thread::scope(|scope| {
        let feeder = scope.spawn(|| {
            for piece in pcm.chunks(SAMPLE_RATE) {
                engine.feed_owned(piece.to_vec()).expect("渡せること");
            }
            engine.finish().expect("確定");
        });
        loop {
            let done = feeder.is_finished();
            while let Ok(delivery) = events.try_recv() {
                let _ = core.apply_delivery(delivery);
            }
            if done {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    });
}

fn speaker(segment: &Segment) -> Option<SpeakerId> {
    let first = segment.chars().first()?.speaker;
    let all = segment.chars().iter().all(|c| c.speaker == first);
    first.filter(|_| all)
}

fn segment_at(core: &Core, index: usize) -> &Segment {
    &core.document().segments()[index]
}

fn id(core: &Core, index: usize) -> Id16 {
    Id16(segment_at(core, index).id().to_string())
}

/// 発話を分け、裏の仕事を終わりまで行う（文字の再認識は結果を使わない）。
/// 分けた両側の話者と、判定に掛かった秒数を返す。
fn split(
    core: &mut Core,
    engine: &LiveEngine,
    events: &Receiver<Delivery>,
    index: usize,
    offset: usize,
) -> ([Option<SpeakerId>; 2], f64) {
    let command = Command::BreakParagraph {
        base_doc_revision: core.revision(),
        at: TextPos {
            segment_id: id(core, index),
            offset: u32::try_from(offset).expect("短い発話"),
        },
        speakers: None,
    };
    assert_eq!(core.execute(&command).0, CommandResult::Accepted);
    let mut seconds = 0.0;
    while let Some((job, input, _)) = core.start_text_recognition() {
        if matches!(input, RecognitionInput::Joined(_)) {
            let started = Instant::now();
            run(core, engine, events, &input);
            seconds = started.elapsed().as_secs_f64();
        }
        let _ = core.finish_job(job.id, None);
    }
    let sides = [index, index + 1].map(|i| speaker(segment_at(core, i)));
    (sides, seconds)
}

#[allow(clippy::too_many_lines)] // 計測の手順を上から順に書く
fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let env = |key: &str| std::env::var(key).unwrap_or_else(|_| panic!("{key} を指定する"));
    let count: usize = args.get(1).map_or(10, |value| value.parse().expect("数"));
    let library = Library::load(Path::new(&env("ASR_LIB"))).expect("ライブラリ");
    let mut options = EngineOptions::live(PathBuf::from(env("ASR_ROOT")));
    options.diarization = true;
    options.diarization_backend = Some(DiarizationBackend::Host);
    options
        .extra
        .push(("relabel_changed_only".into(), "1".into()));
    let (sender, events) = channel();
    let config = LiveConfig {
        options,
        warmup: Some(vec![0.0; SAMPLE_RATE]),
        ..LiveConfig::default()
    };
    let engine = LiveEngine::spawn(&library, config, move |delivery| {
        let _ = sender.send(delivery);
    })
    .expect("エンジンのスレッド");
    let track = AudioTrack::open(&args[0]).expect("音声");
    let rate = u64::from(track.sample_rate);
    let mut core = Core::new(
        TranscriptDocument::empty(SampleRate::new(track.sample_rate).expect("サンプルレート")),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    core.set_engine(EngineAvailability::Preparing);
    assert_eq!(core.import_audio(track).0, CommandResult::Accepted);
    let _ = core.apply_delivery(events.recv().expect("準備"));
    let (job, input, _) = core.start_recognition().expect("始められること");
    run(&mut core, &engine, &events, &input);
    let _ = core.finish_job(job.id, None);
    let names = |core: &Core, id: Option<SpeakerId>| {
        let entry = core.speakers().iter().find(|s| Some(s.id) == id);
        entry.map_or("-".to_owned(), |s| s.name.clone())
    };
    println!(
        "発話 {}、話者 {}",
        core.document().segments().len(),
        core.speakers().len()
    );
    let long = |s: &Segment, seconds: u64| s.range().len() >= rate * seconds;

    let (mut good, mut tried) = (0, 0);
    let pairs: Vec<usize> = (0..core.document().segments().len().saturating_sub(1))
        .filter(|&i| {
            let (a, b) = (segment_at(&core, i), segment_at(&core, i + 1));
            let different =
                speaker(a).is_some() && speaker(b).is_some() && speaker(a) != speaker(b);
            different && long(a, 1) && long(b, 1) && a.range().end() <= b.range().start()
        })
        .collect();
    for index in pairs.into_iter().take(count) {
        let expected = [index, index + 1].map(|i| speaker(segment_at(&core, i)));
        let lengths = [index, index + 1].map(|i| segment_at(&core, i).range().len() * 10 / rate);
        let offset = segment_at(&core, index).len();
        let command = Command::JoinParagraph {
            base_doc_revision: core.revision(),
            segment_ids: vec![id(&core, index + 1)],
            speaker_id: expected[0].map(|s| Id16(s.to_string())),
        };
        assert_eq!(core.execute(&command).0, CommandResult::Accepted);
        while let Some((job, _, _)) = core.start_text_recognition() {
            let _ = core.finish_job(job.id, None);
        }
        let (sides, seconds) = split(&mut core, &engine, &events, index, offset);
        tried += 1;
        good += usize::from(sides == expected);
        println!(
            "別の話者 {index}: 長さ {lengths:?}（0.1 秒）、期待 {:?}、結果 {:?}、{seconds:.1} 秒",
            expected.map(|s| names(&core, s)),
            sides.map(|s| names(&core, s)),
        );
        for _ in 0..2 {
            assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
        }
        let back = [index, index + 1].map(|i| speaker(segment_at(&core, i)));
        assert_eq!(back, expected, "元に戻ること");
    }
    println!("別の話者をつなげて分け直した: {good} / {tried}");

    let (mut kept, mut tried) = (0, 0);
    let singles: Vec<usize> = (0..core.document().segments().len())
        .filter(|&i| {
            let s = segment_at(&core, i);
            speaker(s).is_some() && long(s, 3) && s.len() >= 8
        })
        .collect();
    for index in singles.into_iter().take(count) {
        let origin = speaker(segment_at(&core, index));
        let offset = segment_at(&core, index).len() / 2;
        let (sides, seconds) = split(&mut core, &engine, &events, index, offset);
        tried += 1;
        kept += usize::from(sides == [origin; 2]);
        println!(
            "同じ話者 {index}: 元 {}、結果 {:?}、{seconds:.1} 秒",
            names(&core, origin),
            sides.map(|s| names(&core, s)),
        );
        assert_eq!(core.execute(&Command::Undo).0, CommandResult::Accepted);
    }
    println!("1 人の発話を途中で分けた: 変わらない {kept} / {tried}");
}
