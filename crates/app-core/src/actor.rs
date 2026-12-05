//! コアアクター: [`Core`] を専用スレッドで動かす（単一書込者, §6.1）。
//!
//! 副作用（音声ファイルの読み込み、認識器への供給、Job の終了待ち）はアクターが受け持ち、
//! 状態の変更は必ず `Core` のメソッドで行う。認識器からのイベントもアクターのスレッドへ
//! メッセージとして送られ、コマンドと同じ順序付きの経路で反映される。

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};

use asr_adapter::Delivery;
use contract::{Command, CommandResult, CoreEvent, RejectCode};
use domain::JobId;

use crate::core::Core;
use crate::recognition::{AudioTrack, EngineAvailability, Recognizer};

/// イベントの受け取り口。`false` を返すと購読を終える（ウィンドウが閉じた等）。
/// panic した受け取り口も購読から外す。
pub type EventSink = Box<dyn FnMut(&CoreEvent) -> bool + Send>;

/// 音声ファイルを 16 kHz mono で読む。
pub trait AudioLoader: Send + Sync {
    fn load(&self, path: &str) -> Result<AudioTrack, String>;
}

/// アクターが使う外部の部品。無いものは該当コマンドを `FeatureUnavailable` で拒否する。
#[derive(Default)]
pub struct Services {
    pub recognizer: Option<Arc<dyn Recognizer>>,
    pub loader: Option<Arc<dyn AudioLoader>>,
}

impl std::fmt::Debug for Services {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Services")
            .field("recognizer", &self.recognizer.is_some())
            .field("loader", &self.loader.is_some())
            .finish()
    }
}

enum Message {
    Execute(Command, Sender<CommandResult>),
    Subscribe(EventSink),
    Attach(Services, EngineAvailability),
    Asr(Box<Delivery>),
    JobFinished(JobId, Option<String>),
    Shutdown,
}

/// コアアクターへの窓口。複数スレッドから使えるよう `Sync` にしてある。
/// 破棄すると受け付け済みのコマンドを処理し終えてからスレッドを止める。
pub struct CoreHandle {
    sender: Sender<Message>,
    worker: Option<JoinHandle<()>>,
}

impl std::fmt::Debug for CoreHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreHandle").finish_non_exhaustive()
    }
}

/// 実行中の Job の供給を止める合図。
struct Feeding {
    job: JobId,
    stop: Arc<AtomicBool>,
}

struct Actor {
    core: Core,
    services: Services,
    sinks: Vec<EventSink>,
    feeding: Option<Feeding>,
    sender: Sender<Message>,
}

impl Actor {
    fn handle(&mut self, message: Message) -> bool {
        match message {
            Message::Execute(command, reply) => {
                let (result, events) = self.execute(&command);
                // 結果を先に返し、イベントは同じスレッドで投入順に配る。
                let _ = reply.send(result);
                self.broadcast(&events);
            }
            Message::Subscribe(mut sink) => {
                let events = self.core.snapshot_events();
                if deliver(&mut sink, &events) {
                    self.sinks.push(sink);
                }
            }
            Message::Attach(services, engine) => {
                self.services = services;
                let events = self.core.set_engine(engine);
                self.broadcast(&events);
            }
            Message::Asr(delivery) => {
                let events = self.core.apply_delivery(*delivery);
                self.broadcast(&events);
            }
            Message::JobFinished(job, error) => {
                if self.feeding.as_ref().is_some_and(|f| f.job == job) {
                    self.feeding = None;
                }
                let events = self.core.finish_job(job, error);
                self.broadcast(&events);
            }
            Message::Shutdown => {
                if let Some(feeding) = self.feeding.take() {
                    feeding.stop.store(true, Ordering::Release);
                }
                return false;
            }
        }
        true
    }

    fn execute(&mut self, command: &Command) -> (CommandResult, Vec<CoreEvent>) {
        match command {
            Command::ImportAudio { path } => {
                let Some(loader) = self.services.loader.clone() else {
                    return unavailable("音声の読み込み機能がありません（ASRライブラリ未設定）。");
                };
                // 読み込みはコマンドの応答前に終える（取り込み中の操作を受けない）。
                match loader.load(path) {
                    Ok(track) => self.core.import_audio(track),
                    Err(message) => unavailable(&message),
                }
            }
            Command::StartRecognition => self.start_recognition(),
            Command::CancelJob { job_id } => {
                let outcome = self.core.cancel_job(job_id);
                if matches!(outcome.0, CommandResult::Accepted) {
                    if let Some(feeding) = &self.feeding {
                        feeding.stop.store(true, Ordering::Release);
                    }
                    if let Some(recognizer) = &self.services.recognizer
                        && let Err(e) = recognizer.cancel()
                    {
                        eprintln!("app-core: 認識の取り消しに失敗: {e}");
                    }
                }
                outcome
            }
            other => self.core.execute(other),
        }
    }

    fn start_recognition(&mut self) -> (CommandResult, Vec<CoreEvent>) {
        let Some(recognizer) = self.services.recognizer.clone() else {
            return unavailable("音声認識を使えません（ASRライブラリ未設定）。");
        };
        let (job, samples, events) = match self.core.start_recognition() {
            Ok(started) => started,
            Err(rejected) => return (rejected, Vec::new()),
        };
        let stop = Arc::new(AtomicBool::new(false));
        self.feeding = Some(Feeding {
            job: job.id,
            stop: Arc::clone(&stop),
        });
        let sender = self.sender.clone();
        // 供給と確定待ちは別スレッドで行い、その間もコマンドとイベントを処理する。
        let spawned = thread::Builder::new()
            .name("asr-feed".into())
            .spawn(move || {
                let result = feed(recognizer.as_ref(), &samples, &stop);
                let _ = sender.send(Message::JobFinished(job.id, result.err()));
            });
        if let Err(e) = spawned {
            self.feeding = None;
            let mut events = events;
            events.extend(self.core.finish_job(job.id, Some(e.to_string())));
            return (CommandResult::Accepted, events);
        }
        (CommandResult::Accepted, events)
    }

    fn broadcast(&mut self, events: &[CoreEvent]) {
        if !events.is_empty() {
            self.sinks.retain_mut(|sink| deliver(sink, events));
        }
    }
}

/// 1 秒ずつ供給する（取り消しを早く反映するため）。最後に確定を待つ。
fn feed(recognizer: &dyn Recognizer, samples: &[f32], stop: &AtomicBool) -> Result<(), String> {
    const STEP: usize = asr_adapter::SAMPLE_RATE;
    recognizer.new_session()?;
    for piece in samples.chunks(STEP) {
        if stop.load(Ordering::Acquire) {
            return Ok(());
        }
        recognizer.feed(piece.to_vec())?;
    }
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
    recognizer.finish()
}

fn unavailable(message: &str) -> (CommandResult, Vec<CoreEvent>) {
    (
        CommandResult::rejected(RejectCode::FeatureUnavailable, message),
        Vec::new(),
    )
}

impl CoreHandle {
    pub fn spawn(core: Core) -> Self {
        let (sender, receiver) = mpsc::channel::<Message>();
        let mut actor = Actor {
            core,
            services: Services::default(),
            sinks: Vec::new(),
            feeding: None,
            sender: sender.clone(),
        };
        let worker = thread::Builder::new()
            .name("core-actor".into())
            .spawn(move || {
                for message in receiver {
                    if !actor.handle(message) {
                        break;
                    }
                }
                // ここで認識器などの部品を破棄する（キュー済み Final を待つ）。
                drop(actor);
            })
            .expect("コアアクターのスレッドを起動できません");
        Self {
            sender,
            worker: Some(worker),
        }
    }

    /// コマンドを実行し、受理/拒否を返す（処理が終わるまで待つ）。
    pub fn execute(&self, command: Command) -> CommandResult {
        let stopped =
            || CommandResult::rejected(RejectCode::InvariantViolation, "コアが停止しています。");
        let (reply, result) = mpsc::channel();
        if self.sender.send(Message::Execute(command, reply)).is_err() {
            return stopped();
        }
        result.recv().unwrap_or_else(|_| stopped())
    }

    /// イベントを購読する。最初に文書全体（`DocumentSnapshot`）と現在の状態が届く。
    pub fn subscribe(&self, sink: EventSink) {
        let _ = self.sender.send(Message::Subscribe(sink));
    }

    /// 認識器・音声読み込みを取り付ける（ライブエンジンの生成は裏で進む）。
    pub fn attach(&self, services: Services, engine: EngineAvailability) {
        let _ = self.sender.send(Message::Attach(services, engine));
    }

    /// 認識器（`LiveEngine`）のイベントの受け口。アクターのスレッドで順に反映される。
    pub fn asr_sink(&self) -> impl FnMut(Delivery) + Send + 'static {
        let sender = self.sender.clone();
        move |delivery| {
            let _ = sender.send(Message::Asr(Box::new(delivery)));
        }
    }
}

impl Drop for CoreHandle {
    fn drop(&mut self) {
        // 認識器がアクターへの送信口を持つので、チャネルの切断ではなく明示的に止める。
        let _ = self.sender.send(Message::Shutdown);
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
