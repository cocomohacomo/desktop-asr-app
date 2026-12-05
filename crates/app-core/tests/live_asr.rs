//! 実ライブラリでの通し試験（取り込み → 認識 → 文書への確定）。既定では実行しない。
//!
//! ```bash
//! ASR_LIB=<libsherpa_embed_asr.so|dll> ASR_ROOT=<モデル配置ルート> ASR_AUDIO=<16 kHz wav> \
//!   cargo test -p app-core --test live_asr -- --ignored
//! ```

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc;
use std::time::Duration;

use app_core::{AudioLoader, AudioTrack, Core, CoreHandle, EngineAvailability, Services};
use asr_adapter::{EngineOptions, Library, LiveConfig, LiveEngine};
use contract::{AsrState, Command, CommandResult, CoreEvent};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

struct Loader(Library);

impl AudioLoader for Loader {
    fn load(&self, path: &str) -> Result<AudioTrack, String> {
        let decoded = self
            .0
            .decode_file(Path::new(path))
            .map_err(|e| e.to_string())?;
        let channels = u16::try_from(decoded.channels).map_err(|e| e.to_string())?;
        AudioTrack::from_pcm(path, decoded.sample_rate, channels, &decoded.samples)
    }
}

#[test]
#[ignore = "ASR ライブラリとモデルが要る"]
fn recognizes_imported_audio_into_the_document() {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} を指定する"));
    let library = Library::load(Path::new(&env("ASR_LIB"))).expect("ライブラリ");
    let core = Core::new(
        TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    let handle = CoreHandle::spawn(core);
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    let config = LiveConfig {
        options: EngineOptions::live(PathBuf::from(env("ASR_ROOT"))),
        ..LiveConfig::default()
    };
    let engine = LiveEngine::spawn(&library, config, handle.asr_sink());
    handle.attach(
        Services {
            recognizer: Some(Arc::new(engine)),
            loader: Some(Arc::new(Loader(library))),
            ..Services::default()
        },
        EngineAvailability::Preparing,
    );
    assert_eq!(
        handle.execute(Command::ImportAudio {
            path: env("ASR_AUDIO")
        }),
        CommandResult::Accepted
    );
    assert_eq!(
        handle.execute(Command::StartRecognition),
        CommandResult::Accepted
    );

    let mut finals = 0;
    let mut texts = Vec::new();
    loop {
        let event = rx
            .recv_timeout(Duration::from_secs(60))
            .expect("イベントが届かない");
        match &event {
            CoreEvent::PartialUpdated { partial } => eprintln!("partial: {}", partial.text),
            CoreEvent::FinalCommitted { .. } => finals += 1,
            CoreEvent::DocumentPatch { patch } => texts.push(format!("{patch:?}")),
            CoreEvent::Notice { code, message, .. } => eprintln!("notice {code}: {message}"),
            CoreEvent::StatusChanged { status }
                if status.asr.state == AsrState::Idle && finals > 0 =>
            {
                break;
            }
            _ => {}
        }
    }
    eprintln!("finals: {finals}");
    assert!(finals > 0);
}

/// 音声ファイルを実時間の速さで返す音源（マイクの代わり）。
struct Paced {
    samples: Vec<f32>,
    rate: u32,
    position: usize,
    started: std::time::Instant,
    stopped: bool,
}

impl audio::Source for Paced {
    fn sample_rate(&self) -> u32 {
        self.rate
    }
    fn channels(&self) -> u16 {
        1
    }
    fn read(&mut self, out: &mut Vec<f32>, wait: Duration) -> audio::SourceRead {
        std::thread::sleep(wait.min(Duration::from_millis(10)));
        let elapsed = self.started.elapsed().as_secs_f64() * f64::from(self.rate);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let due = (elapsed as usize).min(self.samples.len());
        out.extend_from_slice(&self.samples[self.position..due]);
        self.position = due;
        if self.stopped {
            return audio::SourceRead::Ended;
        }
        audio::SourceRead::Ok
    }
    fn stop(&mut self) {
        self.stopped = true;
    }
}

struct FileMic(Vec<f32>, u32);

impl app_core::Microphone for FileMic {
    fn open(&self) -> Result<Box<dyn audio::Source>, String> {
        Ok(Box::new(Paced {
            samples: self.0.clone(),
            rate: self.1,
            position: 0,
            started: std::time::Instant::now(),
            stopped: false,
        }))
    }
}

#[test]
#[ignore = "ASR ライブラリとモデルが要る"]
fn recording_is_recognized_live() {
    let env = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k} を指定する"));
    let library = Library::load(Path::new(&env("ASR_LIB"))).expect("ライブラリ");
    let decoded = library
        .decode_file(Path::new(&env("ASR_AUDIO")))
        .expect("音声");
    let core = Core::new(
        TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    let handle = CoreHandle::spawn(core);
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    let config = LiveConfig {
        options: EngineOptions::live(PathBuf::from(env("ASR_ROOT"))),
        ..LiveConfig::default()
    };
    let engine = LiveEngine::spawn(&library, config, handle.asr_sink());
    let dir = std::env::temp_dir().join(format!("live-rec-{}", std::process::id()));
    handle.attach(
        Services {
            recognizer: Some(Arc::new(engine)),
            microphone: Some(Arc::new(FileMic(decoded.to_mono(), decoded.sample_rate))),
            recording_dir: Some(dir),
            ..Services::default()
        },
        EngineAvailability::Preparing,
    );
    assert_eq!(
        handle.execute(Command::StartRecording),
        CommandResult::Accepted
    );
    let started = std::time::Instant::now();
    let frames = u64::try_from(decoded.to_mono().len()).unwrap();
    let length = Duration::from_millis(frames * 1000 / u64::from(decoded.sample_rate));
    let (mut partials, mut finals, mut stop_sent) = (0, 0, false);
    loop {
        if !stop_sent && started.elapsed() > length + Duration::from_millis(300) {
            assert_eq!(
                handle.execute(Command::StopRecording),
                CommandResult::Accepted
            );
            stop_sent = true;
        }
        let Ok(event) = rx.recv_timeout(Duration::from_millis(100)) else {
            assert!(started.elapsed() < Duration::from_secs(60), "終わらない");
            continue;
        };
        match &event {
            CoreEvent::PartialUpdated { partial } if !partial.text.is_empty() => {
                partials += 1;
                eprintln!(
                    "{:>5} ms partial: {}",
                    started.elapsed().as_millis(),
                    partial.text
                );
            }
            CoreEvent::FinalCommitted { .. } => {
                finals += 1;
                eprintln!("{:>5} ms final", started.elapsed().as_millis());
            }
            CoreEvent::Notice { code, message, .. } => eprintln!("notice {code}: {message}"),
            CoreEvent::StatusChanged { status }
                if stop_sent
                    && status.asr.state == AsrState::Idle
                    && status.recording.state == contract::RecordingState::Idle =>
            {
                break;
            }
            _ => {}
        }
    }
    eprintln!("partials: {partials}, finals: {finals}");
    assert!(finals > 0);
}
