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
        Ok(AudioTrack {
            path: path.to_owned(),
            sample_rate: decoded.sample_rate,
            samples: decoded.to_mono().into(),
        })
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
