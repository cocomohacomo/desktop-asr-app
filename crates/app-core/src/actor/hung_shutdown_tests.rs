//! E-02: 録音中に依存先が永久に戻らなくても `CoreHandle::shutdown` は共有期限で戻り、
//! 録音の占有印（復旧の対象）を残す。
//!
//! 止まったスレッドを残したまま確かめるため、実際の子プロセスで通す（`crate::child_process`）。
//! - `source`: キャプチャのドライバ（`Source::read`）が戻らない（録音ジャーナルの書き手も止まる）。
//! - `recognizer`: 認識器（`feed_live` / `finish`）が戻らない。

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use audio::{Source, SourceRead};
use contract::{Command, CommandResult, CoreEvent, RecordingState};

use super::shutdown::SHUTDOWN_SCALE_MS;
use super::{CoreHandle, Microphone, Services};
use crate::core::Core;
use crate::recognition::{EngineAvailability, Recognizer};

const TEST: &str =
    "actor::hung_shutdown_tests::shutdown_returns_by_the_deadline_when_a_dependency_hangs";

/// 終了の中で依存先を待つ共有期限（テスト用に縮める）。
const JOIN_BUDGET_MS: u64 = 200;
/// 呼び出し側の上限（`shutdown_wait_timeout` は共有期限の 1.5 倍）。
const CALLER_LIMIT_MS: u128 = JOIN_BUDGET_MS as u128 * 3 / 2;
/// 遅い CI のスレッド起動・スケジューリングの揺れの余裕。
const SLACK_MS: u128 = 400;

/// 永久に戻らない（プロセスの終わりまで）。
fn hang() -> ! {
    loop {
        std::thread::park();
    }
}

struct HungSource {
    hang: bool,
}

impl Source for HungSource {
    fn sample_rate(&self) -> u32 {
        16_000
    }
    fn channels(&self) -> u16 {
        1
    }
    fn read(&mut self, out: &mut Vec<f32>, _wait: Duration) -> SourceRead {
        if self.hang {
            hang();
        }
        out.extend(std::iter::repeat_n(0.1, 160));
        std::thread::sleep(Duration::from_millis(5));
        SourceRead::Ok
    }
    fn stop(&mut self) {}
}

struct Mic {
    hang: bool,
}

impl Microphone for Mic {
    fn open(&self) -> Result<Box<dyn Source>, String> {
        Ok(Box::new(HungSource { hang: self.hang }))
    }
}

struct HungRecognizer {
    hang: bool,
}

impl Recognizer for HungRecognizer {
    fn new_session(&self) -> Result<(), String> {
        Ok(())
    }
    fn feed(&self, _samples: Vec<f32>) -> Result<(), String> {
        Ok(())
    }
    fn feed_live(&self, _samples: Vec<f32>) -> Result<(), String> {
        if self.hang {
            hang();
        }
        Ok(())
    }
    fn finish(&self) -> Result<(), String> {
        if self.hang {
            hang();
        }
        Ok(())
    }
    fn cancel(&self) -> Result<(), String> {
        Ok(())
    }
}

fn markers(dir: &Path) -> usize {
    std::fs::read_dir(dir).map_or(0, |entries| {
        entries
            .filter_map(Result::ok)
            .filter(|e| e.file_name().to_string_lossy().ends_with(".active.json"))
            .count()
    })
}

/// 子: 録音を始め、依存先を止めたまま終了させ、戻るまでの時間と占有印を書き出す。
fn record_then_shutdown(work: &Path, hang_source: bool) {
    SHUTDOWN_SCALE_MS.store(JOIN_BUDGET_MS, Ordering::Relaxed);
    let dir = work.join("recordings");
    let handle = CoreHandle::spawn(Core::new(
        domain::TranscriptDocument::empty(domain::SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(domain::testing::SequentialIdSource::default()),
    ));
    let (tx, events) = mpsc::channel();
    handle.subscribe(Box::new(move |event| tx.send(event.clone()).is_ok()));
    handle.attach(
        Services {
            recognizer: Some(std::sync::Arc::new(HungRecognizer { hang: !hang_source })),
            microphone: Some(std::sync::Arc::new(Mic { hang: hang_source })),
            recording_dir: Some(dir.clone()),
            emergency_dir: Some(work.join("emergency")),
            ..Services::default()
        },
        EngineAvailability::Ready,
    );
    assert_eq!(
        handle.execute(Command::StartRecording),
        CommandResult::Accepted
    );
    let deadline = Instant::now() + Duration::from_secs(15);
    loop {
        let event = events
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            .expect("録音が始まりません");
        if matches!(&event, CoreEvent::StatusChanged { status }
            if status.recording.state == RecordingState::Recording)
        {
            break;
        }
    }
    // 依存先が実際に止まるまで少し録音を続ける。
    std::thread::sleep(Duration::from_millis(100));
    let started = Instant::now();
    handle.shutdown();
    let elapsed = started.elapsed().as_millis();
    std::fs::write(work.join("result"), format!("{elapsed} {}", markers(&dir))).unwrap();
}

#[test]
fn shutdown_returns_by_the_deadline_when_a_dependency_hangs() {
    if let Some((scenario, work)) = crate::child_process::scenario() {
        match scenario.as_str() {
            "source" => record_then_shutdown(&work, true),
            "recognizer" => record_then_shutdown(&work, false),
            other => panic!("unknown child scenario: {other}"),
        }
        return;
    }
    for scenario in ["source", "recognizer"] {
        let work = std::env::temp_dir().join(format!(
            "app-core-hung-shutdown-{}-{scenario}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).unwrap();
        crate::child_process::spawn(TEST, scenario, &work, None).wait_success();
        let result = std::fs::read_to_string(work.join("result")).unwrap();
        let (elapsed, markers) = result.split_once(' ').unwrap();
        let elapsed: u128 = elapsed.parse().unwrap();
        // 依存先は実際に止まっていた（共有期限まで待った）が、呼び出し側の上限で戻った。
        assert!(
            elapsed >= u128::from(JOIN_BUDGET_MS),
            "{scenario}: 止まった依存先を待たずに戻った（{elapsed} ms）"
        );
        assert!(
            elapsed < CALLER_LIMIT_MS + SLACK_MS,
            "{scenario}: shutdown が上限 {CALLER_LIMIT_MS} ms で戻らない（{elapsed} ms）"
        );
        assert_eq!(
            markers, "1",
            "{scenario}: 止まった録音の占有印は復旧のために残る"
        );
        let _ = std::fs::remove_dir_all(&work);
    }
}
