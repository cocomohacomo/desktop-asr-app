//! 4 GB を超える録音（16 kHz ステレオの録音ファイルで約 9 時間 19 分から）を、録音から書き出しまで通す。
//!
//! 空き容量を約 18 GB 使うので通常は実行しない:
//! `cargo test --release -p app-core --test long_recording -- --ignored`

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use app_core::{Core, CoreHandle, EngineAvailability, Microphone, Recognizer, Services};
use asr_adapter::Delivery;
use audio::{AudioSource, Source, SourceRead};
use contract::{AsrState, Command, CommandResult, CoreEvent, RecordingState};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

/// 録音に残るレートと同じにして、変換なしで値を照合する。
const HERTZ: u32 = 16_000;
const RATE: usize = HERTZ as usize;
/// 9 時間 30 分。
const SECONDS: usize = 9 * 3_600 + 30 * 60;
const FRAMES: u64 = (SECONDS * RATE) as u64;
/// 音の繰り返しの長さ（1 秒と割り切れない長さにして、位置のずれを見つける）。
const PERIOD: usize = 31_981;

/// フレーム `frame` の左右の値。
#[allow(clippy::cast_precision_loss)]
fn value(frame: usize) -> [f32; 2] {
    let v = (frame % PERIOD) as f32 / 32_768.0;
    [v, -v]
}

/// 決まった音を、実時間より速く返す音源。
struct Fast {
    position: usize,
    stopped: bool,
}

impl Source for Fast {
    fn sample_rate(&self) -> u32 {
        HERTZ
    }
    fn channels(&self) -> u16 {
        2
    }
    fn device_name(&self) -> Option<String> {
        None
    }
    fn read(&mut self, out: &mut Vec<f32>, _wait: Duration) -> SourceRead {
        if self.position < SECONDS * RATE {
            out.extend((self.position..self.position + RATE).flat_map(value));
            self.position += RATE;
        } else if self.stopped {
            return SourceRead::Ended;
        } else {
            std::thread::sleep(Duration::from_millis(1));
        }
        SourceRead::Ok
    }
    fn stop(&mut self) {
        self.stopped = true;
    }
}

struct Mic;

impl Microphone for Mic {
    fn open(&self) -> Result<Box<dyn Source>, String> {
        Ok(Box::new(Fast {
            position: 0,
            stopped: false,
        }))
    }
}

/// 供給された長さだけを数える認識器。
#[derive(Default)]
struct Counting(AtomicUsize);

impl Recognizer for Counting {
    fn new_session(&self) -> Result<(), String> {
        self.0.store(0, Ordering::Release);
        Ok(())
    }
    fn feed(&self, samples: Vec<f32>) -> Result<(), String> {
        self.0.fetch_add(samples.len(), Ordering::AcqRel);
        Ok(())
    }
    fn finish(&self) -> Result<(), String> {
        Ok(())
    }
    fn cancel(&self) -> Result<(), String> {
        Ok(())
    }
}

struct App {
    handle: CoreHandle,
    rx: Receiver<CoreEvent>,
    recognizer: Arc<Counting>,
    /// 認識器の通知先（使わないが、アプリと同じく生かしておく）。
    _sink: Mutex<Box<dyn FnMut(Delivery) + Send>>,
}

impl App {
    fn start(dir: &Path) -> Self {
        let handle = CoreHandle::spawn(Core::new(
            TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
            Vec::new(),
            Box::new(SequentialIdSource::default()),
        ));
        let (tx, rx) = mpsc::channel();
        handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
        let recognizer = Arc::new(Counting::default());
        handle.attach(
            Services {
                recognizer: Some(Arc::clone(&recognizer) as Arc<dyn Recognizer>),
                microphone: Some(Arc::new(Mic)),
                recording_dir: Some(dir.join("recordings")),
                emergency_dir: Some(dir.join("emergency")),
                data_dir: Some(dir.join("data")),
                ..Services::default()
            },
            EngineAvailability::Ready,
        );
        let sink = Mutex::new(Box::new(handle.asr_sink()) as Box<dyn FnMut(Delivery) + Send>);
        Self {
            handle,
            rx,
            recognizer,
            _sink: sink,
        }
    }

    fn run(&self, command: Command) {
        assert_eq!(self.handle.execute(command), CommandResult::Accepted);
    }

    /// 条件に合うイベントを待つ。途中で失敗の知らせが届いたら、その文言で落とす。
    fn wait<T>(&self, pick: impl Fn(&CoreEvent) -> Option<T>) -> T {
        loop {
            let event = self
                .rx
                .recv_timeout(Duration::from_secs(300))
                .expect("イベントが届きません");
            if let CoreEvent::Notice {
                level: contract::NoticeLevel::Error,
                message,
                ..
            } = &event
            {
                panic!("{message}");
            }
            if let Some(found) = pick(&event) {
                return found;
            }
        }
    }

    fn wait_notice(&self, wanted: &str) {
        self.wait(|e| matches!(e, CoreEvent::Notice { code, .. } if code == wanted).then_some(()));
    }
}

/// 先頭・4 GB の境目の前後・末尾の音が、録音したものと一致する。
fn check_audio(source: &AudioSource) {
    let mut reader = audio::open_source(source).unwrap();
    assert_eq!(
        (reader.sample_rate(), reader.channels(), reader.frames()),
        (HERTZ, 2, FRAMES)
    );
    let border = (1_u64 << 32) / 8;
    for start in [0, border - 5_000, border + 1, FRAMES - 10_000] {
        let mut samples = Vec::new();
        assert_eq!(reader.read_at(start, 10_000, &mut samples).unwrap(), 10_000);
        let first = usize::try_from(start).unwrap();
        let expected: Vec<f32> = (first..first + 10_000).flat_map(value).collect();
        assert!(samples == expected, "{start} からの音が違います");
    }
}

#[test]
#[ignore = "空き容量を約 18 GB 使う（リリースビルドで約 1〜3 分）"]
fn recording_over_4gb_survives_recovery_save_reopen_and_export() {
    let dir: PathBuf = std::env::temp_dir().join(format!("app-core-long-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    // 録音して止める。保存せずに終える。
    let app = App::start(&dir);
    app.run(Command::StartRecording);
    app.wait(|e| match e {
        CoreEvent::StatusChanged { status } => status
            .recording
            .persisted_until
            .filter(|p| p.0 == FRAMES)
            .map(drop),
        _ => None,
    });
    app.run(Command::StopRecording);
    app.wait(|e| match e {
        CoreEvent::StatusChanged { status } => (status.recording.state == RecordingState::Idle
            && status.asr.state == AsrState::Idle)
            .then_some(()),
        _ => None,
    });
    drop(app);

    // 次の起動で復旧して保存する。
    let app = App::start(&dir);
    let id = app.wait(|e| match e {
        CoreEvent::RecoveriesChanged { recoveries, .. } => recoveries
            .iter()
            .find(|r| Path::new(&r.path).extension().is_some_and(|e| e == "jrn"))
            .map(|r| r.id.clone()),
        _ => None,
    });
    app.run(Command::ApplyRecovery {
        recovery_id: id,
        discard_unsaved: None,
    });
    let project = dir.join("長い会議.vdoc");
    app.run(Command::SaveAs {
        path: project.to_str().unwrap().into(),
    });
    app.wait_notice("saved");
    drop(app);
    let opened = vdoc::open(&project).unwrap();
    check_audio(&opened.audio.as_ref().unwrap().source(&project));

    // 開き直して、全体を認識へ流し、別名で保存し、音声を書き出す。
    let app = App::start(&dir);
    app.run(Command::OpenProject {
        path: project.to_str().unwrap().into(),
        discard_unsaved: None,
    });
    app.run(Command::StartRecognition);
    app.wait(|e| match e {
        CoreEvent::StatusChanged { status } => {
            (status.asr.state == AsrState::Running).then_some(())
        }
        _ => None,
    });
    app.wait(|e| match e {
        CoreEvent::StatusChanged { status } => (status.asr.state == AsrState::Idle).then_some(()),
        _ => None,
    });
    assert_eq!(
        app.recognizer.0.load(Ordering::Acquire),
        SECONDS * 16_000,
        "末尾まで認識へ渡す"
    );
    let copy = dir.join("写し.vdoc");
    app.run(Command::SaveAs {
        path: copy.to_str().unwrap().into(),
    });
    app.wait_notice("saved");
    std::fs::remove_file(&project).unwrap();
    let wav = dir.join("書き出し.wav");
    app.run(Command::ExportAudio {
        path: wav.to_str().unwrap().into(),
        format: contract::AudioExportFormat::Wav,
    });
    app.wait_notice("audioExported");
    drop(app);
    check_audio(&AudioSource::file(&wav));
    let _ = std::fs::remove_dir_all(&dir);
}
