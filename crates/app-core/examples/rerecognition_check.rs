//! 同じ所を何度も再認識して、本文の文字が減らないかを実ライブラリで確かめる。
//!
//! ```bash
//! ASR_LIB=<libsherpa_embed_asr.so|dll> ASR_ROOT=<モデル配置ルート> \
//!   cargo run --release -p app-core --example rerecognition_check -- <音声> [回数] [-v]
//! ```

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app_core::{Core, CoreHandle, EngineAvailability, Services};
use asr_adapter::{EngineOptions, Library, LiveConfig, LiveEngine};
use contract::{
    AsrState, Command, CommandResult, CoreEvent, DocumentView, SamplePos, SegmentView, TextPos,
};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

struct App {
    handle: CoreHandle,
    events: Receiver<CoreEvent>,
}

impl App {
    /// 裏の仕事も含めて終わるまで待ち、今の文書を返す。
    fn settle(&self) -> Arc<DocumentView> {
        let mut idle = true;
        let mut quiet = 0;
        while quiet < 8 {
            match self.events.recv_timeout(Duration::from_millis(100)) {
                Ok(CoreEvent::StatusChanged { status }) => {
                    idle = status.asr.state == AsrState::Idle;
                    quiet = 0;
                }
                Ok(_) => quiet = 0,
                Err(_) if idle => quiet += 1,
                Err(_) => {}
            }
        }
        self.document()
    }

    fn document(&self) -> Arc<DocumentView> {
        self.handle.execute(Command::GetDocumentSnapshot);
        loop {
            let event = self.events.recv_timeout(Duration::from_secs(5));
            if let CoreEvent::DocumentSnapshot { document } = event.expect("文書") {
                return document.into();
            }
        }
    }

    fn run(&self, command: Command) -> bool {
        let result = self.handle.execute(command);
        if result != CommandResult::Accepted {
            println!("    断られた: {result:?}");
        }
        result == CommandResult::Accepted
    }
}

impl App {
    fn undo_all(&self) {
        while self.handle.execute(Command::Undo) == CommandResult::Accepted {}
        self.settle();
    }

    /// 長い発話を `parts` 文字ごとに改段落で分けてから、全部の発話を順に再認識する。
    fn sweep(&self, route: &str, parts: usize, times: usize, verbose: bool) {
        let mut document = self.document();
        let start = length(&document);
        while let Some(segment) = document
            .segments
            .iter()
            .find(|s| s.text.chars().count() >= parts * 2)
        {
            let at = TextPos {
                segment_id: segment.id.clone(),
                offset: u32::try_from(parts).unwrap(),
            };
            let split = Command::BreakParagraph {
                base_doc_revision: document.doc_revision,
                at,
                speakers: None,
            };
            if !self.run(split) {
                break;
            }
            document = self.settle();
        }
        println!("{route} 全体: {start} -> 分けた後 {}", length(&document));
        if verbose {
            show(&document);
        }
        let middle = |s: &Arc<SegmentView>| s.start.0.midpoint(s.end.0);
        let targets: Vec<u64> = document.segments.iter().map(middle).collect();
        for round in 1..=times {
            for &time in &targets {
                if let Some(command) = command(route, &document, time) {
                    self.run(command);
                    document = self.settle();
                }
            }
            println!("  {round} 周: {}", length(&document));
            if verbose {
                show(&document);
            }
        }
        self.undo_all();
    }
}

fn length(document: &DocumentView) -> usize {
    let texts = document.segments.iter().map(|s| s.text.as_str());
    texts
        .flat_map(str::chars)
        .filter(|c| c.is_alphanumeric())
        .count()
}

fn seconds(at: SamplePos) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let at = at.0 as f64;
    at / 16_000.0
}

fn show(document: &DocumentView) {
    for s in &document.segments {
        println!(
            "    {:6.2}-{:6.2} {}",
            seconds(s.start),
            seconds(s.end),
            s.text
        );
    }
    let chunks = document.chunks.iter();
    let chunks: Vec<String> = chunks
        .map(|c| format!("{:.2}-{:.2}", seconds(c.start), seconds(c.end)))
        .collect();
    println!("    chunks {}", chunks.join(" "));
}

/// 再認識する所: いつも同じ時刻の発話。
fn at(document: &DocumentView, time: u64) -> Option<&SegmentView> {
    let near = |s: &&Arc<SegmentView>| (s.start.0.midpoint(s.end.0)).abs_diff(time);
    document.segments.iter().min_by_key(near).map(AsRef::as_ref)
}

fn command(route: &str, document: &DocumentView, time: u64) -> Option<Command> {
    let base_doc_revision = document.doc_revision;
    let segment = at(document, time)?;
    let chunks = || segment.chunk_ids.clone();
    let count = u32::try_from(segment.text.chars().count()).ok()?;
    let pos = |offset| TextPos {
        segment_id: segment.id.clone(),
        offset,
    };
    let (from, to) = (pos(0), pos(count));
    Some(match route {
        "chunk" => Command::RequestReRecognition {
            chunk_ids: chunks(),
        },
        "range" => Command::ReRecognizeRange {
            from: segment.start,
            to: segment.end,
        },
        "recut" => Command::RecutChunk {
            base_doc_revision,
            from: segment.start,
            to: segment.end,
        },
        "extract" => Command::ExtractChunk {
            base_doc_revision,
            from,
            to,
        },
        "selection" => Command::ReRecognizeSelection {
            base_doc_revision,
            from,
            to,
        },
        "enter" => Command::BreakParagraph {
            base_doc_revision,
            at: pos(count / 2),
            speakers: None,
        },
        _ => return None,
    })
}

fn main() {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} を指定する"));
    let mut args = std::env::args().skip(1);
    let audio = args.next().expect("音声を指定する");
    let times: usize = args.next().map_or(5, |n| n.parse().expect("回数"));
    let verbose = args.next().is_some();
    let library = Library::load(Path::new(&env("ASR_LIB"))).expect("ライブラリ");
    let core = Core::new(
        TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    let handle = CoreHandle::spawn(core);
    let (tx, events) = channel();
    let tx = Mutex::new(tx);
    handle.subscribe(Box::new(move |e| {
        tx.lock().unwrap().send(e.clone()).is_ok()
    }));
    let mut options = EngineOptions::live(PathBuf::from(env("ASR_ROOT")));
    options.diarization = library.info().diarization_available;
    let config = LiveConfig {
        options,
        ..LiveConfig::default()
    };
    let engine = LiveEngine::spawn(&library, config, handle.asr_sink()).expect("エンジン");
    handle.attach(
        Services {
            recognizer: Some(Arc::new(engine)),
            loader: Some(Arc::new(app_core::FileLoader)),
            ..Services::default()
        },
        EngineAvailability::Preparing,
    );
    let app = App { handle, events };
    assert!(app.run(Command::ImportAudio { path: audio }));
    while app.handle.execute(Command::StartRecognition) != CommandResult::Accepted {
        std::thread::sleep(Duration::from_millis(100));
    }
    let first = app.settle();
    println!("最初 {} 文字", length(&first));
    show(&first);
    let targets: Vec<u64> = first
        .segments
        .iter()
        .map(|s| s.start.0.midpoint(s.end.0))
        .collect();
    let routes = std::env::var("ROUTES")
        .unwrap_or_else(|_| "chunk range recut extract selection enter".into());
    if let Ok(parts) = std::env::var("SWEEP") {
        for route in routes.split_whitespace() {
            app.sweep(route, parts.parse().expect("文字数"), times, verbose);
        }
        return;
    }
    for route in routes.split_whitespace() {
        for &time in &targets {
            let mut document = app.document();
            let start = length(&document);
            let mut counts = Vec::new();
            for _ in 0..times {
                let Some(command) = command(route, &document, time) else {
                    break;
                };
                if !app.run(command) {
                    break;
                }
                document = app.settle();
                counts.push(length(&document));
            }
            println!(
                "{route} {:.1}s: {start} -> {counts:?}",
                seconds(SamplePos(time))
            );
            if verbose {
                show(&document);
            }
            app.undo_all();
            // 最初の文字起こしへの補正も、元に戻すと外れることがある。
            assert!(
                length(&app.settle()).abs_diff(length(&first)) <= 2,
                "元に戻す"
            );
        }
    }
}
