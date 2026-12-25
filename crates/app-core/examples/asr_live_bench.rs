//! 実際の認識ライブラリでの計測（本文・文字の時刻・再認識の結果・時間・メモリ）。
//!
//! ```bash
//! ASR_LIB=<libsherpa_embed_asr.so|dll> ASR_ROOT=<モデル配置ルート> \
//!   cargo run --release -p app-core --example asr_live_bench -- <wav> [話者識別 0/1] [途中経過 0/1] [再認識の数]
//! ```
//! 音声ファイルの文字起こしと同じ順（供給 → 反映）で文書にし、本文を標準出力へ、計測値を標準エラーへ出す。
//! `ASR_EXTRA=k=v;…` でライブラリの設定を足せる。
//! 再認識の数を指定すると、等間隔に選んだ区間を再認識し、前後の本文を出す。
//! メモリの比較は `MALLOC_ARENA_MAX=1` で行う（docs/performance.md）。

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::Instant;

use app_core::{AudioTrack, Core, EngineAvailability, RecognitionInput};
use asr_adapter::{
    Delivery, DiarizationBackend, EngineOptions, Library, LiveConfig, LiveEngine, SAMPLE_RATE,
};
use contract::{CommandResult, Id16};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

/// Linux のプロセスのメモリ（MB）。ほかの OS では 0。
fn memory_mb(key: &str) -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            let line = status.lines().find(|line| line.starts_with(key))?;
            line.split_whitespace().nth(1)?.parse::<u64>().ok()
        })
        .unwrap_or(0)
        / 1024
}

/// `input` の音声を 16 kHz mono で、1 秒ずつ最後まで渡して確定させる。
fn supply(engine: &LiveEngine, input: &RecognitionInput) {
    let (source, start, end) = match input {
        RecognitionInput::File(source) => (source, 0, u64::MAX),
        RecognitionInput::FileRange { source, start, end } => (source, *start, *end),
        other => panic!("この計測では扱わない入力です: {other:?}"),
    };
    let mut reader = audio::open_source(source).expect("音声");
    let rate = reader.sample_rate();
    let mut converter = audio::Converter::new(rate, reader.channels(), false).expect("変換");
    engine.new_session().expect("開始");
    let (mut position, mut raw, mut pcm) = (start, Vec::new(), Vec::new());
    while position < end {
        raw.clear();
        let want = u64::from(rate).min(end - position);
        let read = reader
            .read_at(position, usize::try_from(want).expect("1 秒分"), &mut raw)
            .expect("読めること");
        if read == 0 {
            break;
        }
        position += read as u64;
        converter.process(&raw, &mut pcm).expect("変換");
        engine
            .feed_owned(std::mem::take(&mut pcm))
            .expect("渡せること");
    }
    converter.finish(&mut pcm).expect("変換");
    engine.feed_owned(pcm).expect("渡せること");
    engine.finish().expect("確定");
}

/// `input` を最後まで認識して文書へ反映し、終わりまで待つ。
fn run(
    core: &mut Core,
    engine: &LiveEngine,
    events: &Receiver<Delivery>,
    input: &RecognitionInput,
) {
    thread::scope(|scope| {
        let feeder = scope.spawn(move || supply(engine, input));
        loop {
            // 終わったかは、届いた分を反映する前に見る（`finish` は配送の完了まで待つ）。
            let done = feeder.is_finished();
            while let Ok(delivery) = events.try_recv() {
                let _ = core.apply_delivery(delivery);
            }
            if done {
                break;
            }
            thread::sleep(std::time::Duration::from_millis(5));
        }
    });
}

fn texts(core: &Core, from: u64, to: u64) -> String {
    core.document()
        .segments()
        .iter()
        .filter(|s| s.range().start().0 < to && s.range().end().0 > from)
        .map(|s| s.text())
        .collect::<Vec<_>>()
        .join("／")
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let flag = |index: usize| args.get(index).is_some_and(|value| value == "1");
    let env = |key: &str| std::env::var(key).unwrap_or_else(|_| panic!("{key} を指定する"));
    let library = Library::load(Path::new(&env("ASR_LIB"))).expect("ライブラリ");
    let mut options = EngineOptions::live(PathBuf::from(env("ASR_ROOT")));
    options.diarization = flag(1);
    options.diarization_backend = flag(1).then_some(DiarizationBackend::Host);
    options.partials.emit_partials = Some(flag(2));
    for pair in std::env::var("ASR_EXTRA").unwrap_or_default().split(';') {
        if let Some((key, value)) = pair.split_once('=') {
            options.extra.push((key.into(), value.into()));
        }
    }
    options
        .extra
        .push(("relabel_changed_only".into(), "1".into()));
    let (sender, events) = channel();
    let engine = LiveEngine::spawn(
        &library,
        LiveConfig {
            options,
            warmup: Some(vec![0.0; SAMPLE_RATE]),
            ..LiveConfig::default()
        },
        move |delivery| {
            let _ = sender.send(delivery);
        },
    )
    .expect("エンジンのスレッド");
    let track = AudioTrack::open(&args[0]).expect("音声");
    let (rate, frames) = (track.sample_rate, track.frames);
    let mut core = Core::new(
        TranscriptDocument::empty(SampleRate::new(rate).expect("サンプルレート")),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    core.set_engine(EngineAvailability::Preparing);
    assert_eq!(core.import_audio(track).0, CommandResult::Accepted);
    let _ = core.apply_delivery(events.recv().expect("準備"));
    let loaded = memory_mb("VmRSS");

    let started = Instant::now();
    let (job, input, _) = core.start_recognition().expect("始められること");
    run(&mut core, &engine, &events, &input);
    let _ = core.finish_job(job.id, None);
    let elapsed = started.elapsed().as_secs_f64();

    let (mut timed, mut spoken) = (0u32, 0u32);
    for segment in core.document().segments() {
        println!(
            "{:.2}\t{:.2}\t{}",
            f64::from(u32::try_from(segment.range().start().0).expect("短い音声"))
                / f64::from(rate),
            f64::from(u32::try_from(segment.range().end().0).expect("短い音声")) / f64::from(rate),
            segment.text()
        );
        for c in segment.chars() {
            if !c.text.chars().all(|c| "、。？！".contains(c)) {
                spoken += 1;
                timed += u32::from(c.alignment.is_some());
            }
        }
    }
    #[allow(clippy::cast_precision_loss)] // 表示用
    let seconds = frames as f64 / f64::from(rate);
    eprintln!(
        "音声 {seconds:.0} 秒: {elapsed:.2} 秒（{:.4} 倍）、発話 {}、時刻のある文字 {timed} / {spoken}（{:.1}%）、メモリ 読み込み後 {loaded} MB・最大 {} MB・終了時 {} MB",
        elapsed / seconds,
        core.document().segments().len(),
        f64::from(timed) * 100.0 / f64::from(spoken.max(1)),
        memory_mb("VmHWM"),
        memory_mb("VmRSS"),
    );

    let count: usize = args.get(3).map_or(0, |value| value.parse().expect("数"));
    for index in 0..count {
        let chunks = core.document().chunks();
        let chunk = chunks[index * chunks.len() / count];
        let (job, input, _) = core
            .request_rerecognition(&[Id16(chunk.id.to_string())])
            .expect("再認識を始められること");
        let span = core.document().chunks().iter().find(|c| c.id == chunk.id);
        let (from, to) = span.map_or((0, 0), |c| (c.range.start().0, c.range.end().0));
        let before = texts(&core, from, to);
        run(&mut core, &engine, &events, &input);
        let _ = core.finish_job(job.id, None);
        println!("再認識 前: {before}\n       後: {}", texts(&core, from, to));
    }
}
