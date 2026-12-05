//! コアアクター: [`Core`] を専用スレッドで動かす（単一書込者, §6.1）。

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use contract::{Command, CommandResult, CoreEvent};

use crate::core::Core;

/// イベントの受け取り口。`false` を返すと購読を終える（ウィンドウが閉じた等）。
/// panic した受け取り口も購読から外す。
pub type EventSink = Box<dyn FnMut(&CoreEvent) -> bool + Send>;

enum Message {
    Execute(Command, Sender<CommandResult>),
    Subscribe(EventSink),
}

/// コアアクターへの窓口。複数スレッドから使えるよう `Sync` にしてある。
/// 破棄すると受け付け済みのコマンドを処理し終えてからスレッドを止める。
pub struct CoreHandle {
    sender: Option<Sender<Message>>,
    worker: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for CoreHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreHandle").finish_non_exhaustive()
    }
}

impl CoreHandle {
    pub fn spawn(mut core: Core) -> Self {
        let (sender, receiver) = mpsc::channel::<Message>();
        let worker = thread::Builder::new()
            .name("core-actor".into())
            .spawn(move || {
                let mut sinks: Vec<EventSink> = Vec::new();
                for message in receiver {
                    match message {
                        Message::Execute(command, reply) => {
                            let (result, events) = core.execute(&command);
                            // 結果を先に返し、イベントは同じスレッドで投入順に配る。
                            let _ = reply.send(result);
                            broadcast(&mut sinks, &events);
                        }
                        Message::Subscribe(mut sink) => {
                            let events = core.snapshot_events();
                            if deliver(&mut sink, &events) {
                                sinks.push(sink);
                            }
                        }
                    }
                }
            })
            .expect("コアアクターのスレッドを起動できません");
        Self {
            sender: Some(sender),
            worker: Some(worker),
        }
    }

    /// コマンドを実行し、受理/拒否を返す（処理が終わるまで待つ）。
    pub fn execute(&self, command: Command) -> CommandResult {
        let (reply, result) = mpsc::channel();
        let sent = self
            .sender
            .as_ref()
            .is_some_and(|s| s.send(Message::Execute(command, reply)).is_ok());
        if !sent {
            return CommandResult::rejected(
                contract::RejectCode::InvariantViolation,
                "コアが停止しています。",
            );
        }
        result.recv().unwrap_or_else(|_| {
            CommandResult::rejected(
                contract::RejectCode::InvariantViolation,
                "コアが停止しています。",
            )
        })
    }

    /// イベントを購読する。最初に文書全体（`DocumentSnapshot`）と現在の状態が届く。
    pub fn subscribe(&self, sink: EventSink) {
        if let Some(sender) = &self.sender {
            let _ = sender.send(Message::Subscribe(sink));
        }
    }
}

impl Drop for CoreHandle {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn deliver(sink: &mut EventSink, events: &[CoreEvent]) -> bool {
    events
        .iter()
        .all(|e| catch_unwind(AssertUnwindSafe(|| sink(e))).unwrap_or(false))
}

fn broadcast(sinks: &mut Vec<EventSink>, events: &[CoreEvent]) {
    if !events.is_empty() {
        sinks.retain_mut(|sink| deliver(sink, events));
    }
}
