//! フォルダの同期を受け付けない保存先（共有フォルダーなど）での文字起こし。
//!
//! 保存先のフォルダの名前で、保存の結果の「永続化の確かさ」を差し替える。
//! Windows では、`DESKTOP_ASR_TEST_SHARE` に共有フォルダーのパスがあれば、実際の共有でも通す。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use asr_adapter::{AsrEvent, Delivery, EngineInfo, EventKind};
use contract::{Command, CommandResult, CoreEvent};
use vdoc::{RecoveryLifecycle, SaveDurability, SaveOutcome, VdocResult};

use super::engine::EngineFactory;
use super::{AudioLoader, CoreHandle, Services};
use crate::core::Core;
use crate::recognition::{AudioTrack, EngineAvailability, Recognizer};
use crate::settings::EngineConfig;

const UNAVAILABLE: &str = "dir-sync-unavailable";
const UNCONFIRMED: &str = "dir-sync-unconfirmed";
const TEXT: &str = "共有フォルダーの文字起こし";
const WAIT: Duration = Duration::from_secs(15);

pub(super) fn inject(target: &Path, result: VdocResult<SaveOutcome>) -> VdocResult<SaveOutcome> {
    let mut outcome = result?;
    let parent = target.parent().and_then(Path::file_name);
    if parent.is_some_and(|name| name == UNAVAILABLE) {
        outcome.durability = SaveDurability::DirectorySyncUnavailable("injected".into());
    } else if parent.is_some_and(|name| name == UNCONFIRMED) {
        outcome.durability = SaveDurability::Unconfirmed("injected".into());
    }
    Ok(outcome)
}

type Sink = Box<dyn FnMut(Delivery) + Send>;

struct OneSegment {
    sink: Mutex<Sink>,
    emitted: AtomicBool,
}

impl Recognizer for OneSegment {
    fn new_session(&self) -> Result<(), String> {
        Ok(())
    }

    fn feed(&self, _samples: Vec<f32>) -> Result<(), String> {
        if !self.emitted.swap(true, Ordering::AcqRel) {
            let event = AsrEvent {
                t1: 1.0,
                speech_t1: 1.0,
                ..AsrEvent::new(EventKind::Final, TEXT)
            };
            (self.sink.lock().unwrap())(Delivery::Event(event));
        }
        Ok(())
    }

    fn finish(&self) -> Result<(), String> {
        Ok(())
    }

    fn cancel(&self) -> Result<(), String> {
        Ok(())
    }
}

struct Factory;

impl EngineFactory for Factory {
    fn english_unavailable(&self) -> Option<String> {
        None
    }

    fn create(
        &self,
        _config: &EngineConfig,
        mut sink: Sink,
    ) -> Result<Arc<dyn Recognizer>, String> {
        sink(Delivery::Ready(EngineInfo {
            create_time: Duration::ZERO,
            init_warnings: Vec::new(),
            effective_options: serde_json::Value::Null,
        }));
        Ok(Arc::new(OneSegment {
            sink: Mutex::new(sink),
            emitted: AtomicBool::new(false),
        }))
    }
}

struct Loader;

impl AudioLoader for Loader {
    fn load(&self, path: &str) -> Result<AudioTrack, String> {
        AudioTrack::open(path)
    }
}

/// 2 秒・16 kHz・mono・16 bit の WAV。
fn write_wav(path: &Path) {
    let data = 64_000_u32;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16_u32.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&1_u16.to_le_bytes());
    bytes.extend_from_slice(&16_000_u32.to_le_bytes());
    bytes.extend_from_slice(&32_000_u32.to_le_bytes());
    bytes.extend_from_slice(&2_u16.to_le_bytes());
    bytes.extend_from_slice(&16_u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data.to_le_bytes());
    bytes.resize(44 + data as usize, 0);
    std::fs::write(path, bytes).unwrap();
}

/// 取り込み → 保存 → 文字起こしを通し、届いた通知（コードと文面）を返す。
/// 終わりの境界の保存か、`asrStartNotSaved` / `asrFailed` まで待つ。
fn transcribe(data_dir: &Path, project_dir: &Path) -> (PathBuf, Vec<(String, String)>) {
    std::fs::create_dir_all(project_dir).unwrap();
    let audio = project_dir.join("音声.wav");
    let target = project_dir.join("会議.vdoc");
    write_wav(&audio);
    let handle = CoreHandle::spawn(Core::new(
        domain::TranscriptDocument::empty(domain::SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(domain::testing::SequentialIdSource::default()),
    ));
    let (tx, events) = mpsc::channel();
    handle.subscribe(Box::new(move |event| tx.send(event.clone()).is_ok()));
    handle.attach(
        Services {
            engines: Some(Arc::new(Factory)),
            loader: Some(Arc::new(Loader)),
            data_dir: Some(data_dir.to_path_buf()),
            ..Services::default()
        },
        EngineAvailability::Preparing,
    );
    let run = |command: Command| assert_eq!(handle.execute(command), CommandResult::Accepted);
    run(Command::ImportAudio {
        path: audio.to_str().unwrap().into(),
    });
    run(Command::SaveAs {
        path: target.to_str().unwrap().into(),
    });
    let mut notices = Vec::new();
    let mut started = false;
    let deadline = Instant::now() + WAIT;
    loop {
        assert!(Instant::now() < deadline, "終わりません: {notices:?}");
        let Ok(event) = events.recv_timeout(Duration::from_millis(50)) else {
            continue;
        };
        let CoreEvent::Notice { code, message, .. } = event else {
            continue;
        };
        notices.push((code.clone(), message));
        let saves = notices.iter().filter(|(code, _)| code == "saved").count();
        match code.as_str() {
            "saved" if !started => {
                started = true;
                run(Command::StartRecognition);
            }
            // 保存・開始の境界・終わりの境界。
            "saved" if saves == 3 => break,
            "asrStartNotSaved" | "asrFailed" => break,
            _ => {}
        }
    }
    // 最後の保存と同じ処理の中で出る知らせまで受け取る。
    while let Ok(event) = events.recv_timeout(Duration::from_millis(200)) {
        if let CoreEvent::Notice { code, message, .. } = event {
            notices.push((code, message));
        }
    }
    drop(handle);
    (target, notices)
}

fn root(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("app-core-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

fn assert_transcribed(target: &Path, notices: &[(String, String)]) {
    assert!(
        !notices.iter().any(|(code, _)| code.starts_with("asr")),
        "{notices:?}"
    );
    let saved = vdoc::open(target).unwrap();
    assert_eq!(saved.document.segments().len(), 1, "{notices:?}");
    assert_eq!(saved.document.segments()[0].text(), TEXT);
    let bindings = saved.preserved.journal_recovery_bindings().unwrap();
    assert_eq!(bindings.len(), 1);
    assert_eq!(bindings[0].lifecycle, RecoveryLifecycle::Completed);
}

#[test]
fn フォルダの同期を受け付けない保存先でも文字起こしして終わりまで保存する() {
    let root = root("dir-sync-unavailable-start");
    let (target, notices) = transcribe(&root.join("appdata"), &root.join(UNAVAILABLE));
    assert_transcribed(&target, &notices);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn フォルダの同期が入出力の失敗なら始めず_保存先の見直しを案内する() {
    let root = root("dir-sync-unconfirmed-start");
    let (target, notices) = transcribe(&root.join("appdata"), &root.join(UNCONFIRMED));
    let codes: Vec<&str> = notices.iter().map(|(code, _)| code.as_str()).collect();
    assert!(codes.contains(&"asrStartNotSaved"), "{notices:?}");
    assert!(!codes.contains(&"asrFailed"), "{notices:?}");
    let saved = vdoc::open(&target).unwrap();
    assert!(saved.document.segments().is_empty());
    let _ = std::fs::remove_dir_all(root);
}

/// 実際の共有フォルダー（CI の Windows が作る）。アプリのデータが PC 内のときと共有のときを通す。
#[cfg(windows)]
#[test]
fn 実際の共有フォルダーで文字起こしできる() {
    let Some(share) = std::env::var_os("DESKTOP_ASR_TEST_SHARE").map(PathBuf::from) else {
        return;
    };
    let local = root("real-share");
    let share = share.join(format!("会議-{}", std::process::id()));
    for (label, data) in [
        ("pc", local.join("appdata")),
        ("share", share.join("appdata")),
    ] {
        let (target, notices) = transcribe(&data, &share.join(label));
        eprintln!("{label}: {notices:?}");
        assert_transcribed(&target, &notices);
    }
    let _ = std::fs::remove_dir_all(local);
    let _ = std::fs::remove_dir_all(share);
}
