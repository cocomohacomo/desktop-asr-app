//! 録音前の入力レベルの確認と、録音の音源の用意（UX-06, A4）。
//!
//! 確認中は選んだデバイスを開いてレベルだけを測る（音声は保存せず、認識へも渡さない）。
//! 録音を始めるとき、デバイスを変えるとき、終了のときに止める。

use messages::tr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use audio::{Metered, PickChannels, Source, SourceRead};
use contract::{CommandResult, CoreEvent, RejectCode};

use super::{Actor, Message, unavailable};

/// 入力レベルを送る間隔。
pub(super) const LEVEL_INTERVAL: Duration = Duration::from_millis(50);

pub(super) struct LevelTest {
    stop: Arc<AtomicBool>,
    worker: JoinHandle<()>,
}

impl LevelTest {
    fn end(self) {
        self.stop.store(true, Ordering::Release);
        let _ = self.worker.join();
    }
}

/// 音源にチャンネルの選択とレベルの計測を重ねる。
pub(super) fn prepare_source(
    source: Box<dyn Source>,
    channels: Option<&[u16]>,
    sender: Sender<Message>,
) -> Result<Box<dyn Source>, String> {
    let source: Box<dyn Source> = match channels {
        Some(channels) => Box::new(PickChannels::new(source, channels)?),
        None => source,
    };
    Ok(Box::new(Metered::new(
        source,
        LEVEL_INTERVAL,
        Box::new(move |levels| {
            let _ = sender.send(Message::InputLevel(levels));
        }),
    )))
}

impl Actor {
    /// Web会議を録れる環境かを確かめ直す（Linux では音声の仕組みが後から動くことがある）。
    pub(super) fn refresh_meeting(&mut self) {
        self.core.settings.meeting_supported = self
            .services
            .microphone
            .as_ref()
            .is_some_and(|microphone| microphone.meeting());
    }

    /// 選んだデバイス・チャンネルで音源を開く（録音・レベルの確認で共通）。
    pub(super) fn open_input(&mut self) -> Result<Box<dyn Source>, String> {
        let Some(microphone) = self.services.microphone.clone() else {
            return Err(tr!("appActorLevelTest.openInput").into());
        };
        self.refresh_meeting();
        let source = microphone.open_device(self.core.input_device())?;
        prepare_source(source, self.core.input_channels(), self.sender.clone())
    }

    pub(super) fn set_level_test(&mut self, active: bool) -> (CommandResult, Vec<CoreEvent>) {
        if !active {
            self.stop_level_test();
            let list = self.input_device_list();
            return (
                CommandResult::Accepted,
                vec![self.core.set_input_level_test(false, &list)],
            );
        }
        if self.recorder.is_some() {
            return (
                CommandResult::rejected(RejectCode::Locked, tr!("appActorLevelTest.setLevelTest")),
                Vec::new(),
            );
        }
        self.stop_level_test();
        let mut source = match self.open_input() {
            Ok(source) => source,
            Err(message) => return unavailable(&message),
        };
        let stop = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&stop);
        let sender = self.sender.clone();
        let spawned = thread::Builder::new()
            .name("input-level-test".into())
            .spawn(move || {
                let mut sink = Vec::new();
                let reason = loop {
                    if flag.load(Ordering::Acquire) {
                        break None;
                    }
                    sink.clear();
                    match source.read(&mut sink, Duration::from_millis(20)) {
                        SourceRead::Ok => {}
                        SourceRead::Ended => break None,
                        SourceRead::Failed(reason) => break Some(reason),
                    }
                };
                source.stop();
                if !flag.load(Ordering::Acquire) {
                    let _ = sender.send(Message::LevelTestEnded(reason));
                }
            });
        match spawned {
            Ok(worker) => {
                self.level_test = Some(LevelTest { stop, worker });
                let list = self.input_device_list();
                (
                    CommandResult::Accepted,
                    vec![self.core.set_input_level_test(true, &list)],
                )
            }
            Err(e) => unavailable(&tr!("appActorLevelTest.setLevelTest2", e = e)),
        }
    }

    /// 終了時は共有deadlineまでだけ入力レベルworkerを待つ。
    pub(super) fn stop_level_test_by(&mut self, deadline: std::time::Instant) {
        if let Some(test) = self.level_test.take() {
            test.stop.store(true, Ordering::Release);
            if super::shutdown::join_worker_result_within(test.worker, deadline).is_none() {
                eprintln!(
                    "app-core: 入力レベル確認workerが終了期限を超えました。workerを切り離します"
                );
            }
        }
    }

    /// 確認を止める（録音の開始・デバイスの変更・終了の前）。止めたら true。
    pub(super) fn stop_level_test(&mut self) -> bool {
        match self.level_test.take() {
            Some(test) => {
                test.end();
                true
            }
            None => false,
        }
    }

    /// 確認を止め、止めたなら一覧の表示を送り直すイベントを返す。
    pub(super) fn end_level_test_events(&mut self) -> Vec<CoreEvent> {
        if !self.stop_level_test() {
            return Vec::new();
        }
        let list = self.input_device_list();
        vec![self.core.set_input_level_test(false, &list)]
    }

    /// 確認のスレッドが自分で終わった（デバイスが外れたなど）。
    pub(super) fn level_test_ended(&mut self, reason: Option<String>) -> Vec<CoreEvent> {
        if let Some(test) = self.level_test.take() {
            let _ = test.worker.join();
        }
        let list = self.input_device_list();
        let mut events = vec![self.core.set_input_level_test(false, &list)];
        if let Some(reason) = reason {
            events.push(CoreEvent::Notice {
                level: contract::NoticeLevel::Warning,
                code: "inputLevelTestStopped".into(),
                message: tr!("appActorLevelTest.levelTestEnded", reason = reason),
            });
        }
        events
    }
}
