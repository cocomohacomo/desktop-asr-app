//! ライブ認識: エンジンを専用スレッドに閉じ込め、供給・操作・イベント配送を分ける。
//!
//! ```text
//! 録音側 ──feed()──► [コマンド列] ──► [エンジンスレッド] ─push_pcm/flush/…─► ライブラリ
//!                                                                         │コールバック
//!  UI/コア ◄── handler(Delivery) ◄── [配送スレッド(EventPump)] ◄──コピー────┘
//!                                         ▲ Partial は最新値スロット経由（溜めない）
//! ```
//!
//! - `feed` は待たない（録音を ASR の確定処理で止めない）。遅れは [`FeedStats::queued_samples`] で見る。
//! - エンジン呼び出しはすべて1本のスレッドで行う（ライブラリは同時呼び出しを保証していない）。
//! - 細かく届いた PCM はまとめて push する（呼び出し回数を減らす）。遅れたときほど大きくまとめて追いつく。
//! - Partial は最新値だけを配送する（古い Partial を溜めて UI を遅らせない）。Final 等は順序どおり全件。
//! - [`LiveEngine::cancel`] は呼んだ時点で以後の配送を止め（世代の無効化）、ネイティブの停止は裏で待つ。

use std::any::Any;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use events::{EventPoster, EventPump};

use crate::engine::{Engine, EngineInfo};
use crate::error::{AsrError, Result};
use crate::event::{AsrEvent, EventKind};
use crate::library::Library;
use crate::options::{EngineOptions, PartialCadence};

/// ライブラリの入力サンプルレート。
pub const SAMPLE_RATE: usize = 16_000;

/// PCM をまとめる単位。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FeedPolicy {
    /// これより短い端数は次の到着を待ってまとめる（flush 等の前には全部渡す）。
    pub min_push_samples: usize,
    /// 1回の push の上限（追いつくときもこの単位で区切り、操作コマンドを待たせすぎない）。
    pub max_push_samples: usize,
}

impl Default for FeedPolicy {
    /// 計測（docs/asr-performance-plan.md §12）による既定: 40 ms 以上をまとめ、1回最大 1 秒。
    /// 200 ms にまとめると初回 Partial が約 0.1 秒遅れ、20 ms は呼び出しが増えるだけで速くならない。
    fn default() -> Self {
        Self {
            min_push_samples: SAMPLE_RATE / 25,
            max_push_samples: SAMPLE_RATE,
        }
    }
}

/// ライブエンジンの設定。
#[derive(Debug, Clone, Default)]
pub struct LiveConfig {
    pub options: EngineOptions,
    pub feed: FeedPolicy,
    /// 生成直後に流す暖機用の音声（16 kHz mono）。暖機のイベントは配送しない。
    pub warmup: Option<Vec<f32>>,
}

/// 配送スレッドからハンドラへ届くもの。
#[derive(Debug, Clone)]
pub enum Delivery {
    /// エンジンの準備ができた（暖機を含む）。
    Ready(EngineInfo),
    /// エンジンを作れなかった。以後の操作は [`AsrError::Stopped`] になる。
    Failed(AsrError),
    /// Final・話者・正文化など（受信順、全件）。
    Event(AsrEvent),
    /// その時点で最新の Partial（途中の Partial は省かれることがある）。
    Partial(AsrEvent),
}

/// 供給の計測値。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FeedStats {
    /// feed 済みで、まだ push していないサンプル数（ASR の遅れ）。
    pub queued_samples: u64,
    pub pushed_samples: u64,
    pub push_calls: u64,
    pub push_total: Duration,
    pub push_max: Duration,
    /// 50 ms 以上かかった push の回数。
    pub push_stalls: u64,
    /// ライブラリのワーカーに積まれた未処理音声（秒）。
    pub engine_pending_sec: f64,
}

impl FeedStats {
    pub fn queued_sec(&self) -> f64 {
        self.queued_samples as f64 / SAMPLE_RATE as f64
    }
}

type Call = Box<dyn FnOnce(&mut Engine) + Send>;

enum Command {
    Pcm { epoch: u64, samples: Vec<f32> },
    Call(Call),
    Shutdown,
}

enum Item {
    Event(Box<AsrEvent>),
    PartialReady,
    Ready(EngineInfo),
    Failed(AsrError),
}

/// コールバック内: 捨てるものは早く捨て、Partial はスロットへ、他は配送列へ。
fn route(gate: &Gate, poster: &EventPoster<Item>, event: AsrEvent) {
    if !gate.accepts(&event) {
        return;
    }
    if event.kind == EventKind::Partial {
        if gate.put_partial(event) {
            poster.post(Item::PartialReady);
        }
    } else {
        poster.post(Item::Event(Box::new(event)));
    }
}

/// 配送スレッド: 古いストリームのものを捨てて、利用側へ渡す。
fn deliver(gate: &Gate, item: Item, handler: &mut impl FnMut(Delivery)) {
    match item {
        Item::Event(event) => {
            if gate.accepts(&event) {
                handler(Delivery::Event(*event));
            }
        }
        Item::PartialReady => {
            if let Some(event) = gate.take_partial().filter(|e| gate.accepts(e)) {
                handler(Delivery::Partial(event));
            }
        }
        Item::Ready(info) => handler(Delivery::Ready(info)),
        Item::Failed(error) => handler(Delivery::Failed(error)),
    }
}

/// 配送の可否（世代）と Partial の最新値。
struct Gate {
    /// 受信イベントに付ける現在のストリーム番号。
    stream: Arc<AtomicU64>,
    /// この番号より前のストリームのイベントは捨てる。
    accepted_from: AtomicU64,
    partial: Mutex<Option<AsrEvent>>,
}

impl Gate {
    fn accepts(&self, event: &AsrEvent) -> bool {
        event.stream >= self.accepted_from.load(Ordering::Acquire)
    }

    fn take_partial(&self) -> Option<AsrEvent> {
        self.partial
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// 最新値を置く。スロットが空だった（通知が必要）なら true。
    fn put_partial(&self, event: AsrEvent) -> bool {
        self.partial
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(event)
            .is_none()
    }
}

#[derive(Default)]
struct Counters {
    queued: AtomicU64,
    pushed: AtomicU64,
    calls: AtomicU64,
    total_ns: AtomicU64,
    max_ns: AtomicU64,
    stalls: AtomicU64,
    pending_bits: AtomicU64,
}

const STALL: Duration = Duration::from_millis(50);
/// ASR 供給キューの上限。超過時は不連続な認識を続けず、そのストリームを失敗扱いにする。
const MAX_QUEUED_SAMPLES: u64 = (SAMPLE_RATE as u64) * 30;
/// PCM の小分け投入によるコマンド数・Vec 管理コストも制限する。
const MAX_QUEUED_COMMANDS: usize = 256;
/// ライブラリ内部の未処理音声は性能計画の通常運用上限（§6）である2秒を超えて積まない。
const MAX_ENGINE_PENDING_SEC: f64 = 2.0;

/// 未処理 PCM の予約。キュー投入前に上限を確保し、送信失敗時は呼び出し側が戻す。
fn reserve_samples(queued: &AtomicU64, samples: u64) -> bool {
    if samples == 0 || samples > MAX_QUEUED_SAMPLES {
        return false;
    }
    let mut current = queued.load(Ordering::Acquire);
    loop {
        let Some(next) = current
            .checked_add(samples)
            .filter(|next| *next <= MAX_QUEUED_SAMPLES)
        else {
            return false;
        };
        match queued.compare_exchange_weak(
            current,
            next,
            Ordering::AcqRel,
            Ordering::Acquire,
        ) {
            Ok(_) => return true,
            Err(actual) => current = actual,
        }
    }
}

/// ライブ認識のエンジン。複数スレッドから共有して使える（`&self` の操作）。
pub struct LiveEngine {
    commands: SyncSender<Command>,
    feed_overloaded: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    pump: Option<EventPump<Item>>,
    gate: Arc<Gate>,
    counters: Arc<Counters>,
    cancel_epoch: Arc<AtomicU64>,
    stopped: Arc<AtomicBool>,
}

impl std::fmt::Debug for LiveEngine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveEngine")
            .field("stats", &self.stats())
            .finish_non_exhaustive()
    }
}

impl LiveEngine {
    /// エンジンスレッドを起動し、裏でエンジンを作る（モデル読み込みに1〜2秒）。
    /// 準備前に feed した音声は溜めておき、準備後に追いつく。
    pub fn spawn<H>(library: &Library, config: LiveConfig, mut handler: H) -> Self
    where
        H: FnMut(Delivery) + Send + 'static,
    {
        let gate = Arc::new(Gate {
            stream: Arc::new(AtomicU64::new(0)),
            // 暖機（ストリーム0）のイベントは配送しない。
            accepted_from: AtomicU64::new(1),
            partial: Mutex::new(None),
        });
        let pump_gate = Arc::clone(&gate);
        let pump = EventPump::new(
            move |item: Item| deliver(&pump_gate, item, &mut handler),
            |payload: Box<dyn Any + Send>| {
                let message = payload
                    .downcast_ref::<&str>()
                    .map(|s| (*s).to_owned())
                    .or_else(|| payload.downcast_ref::<String>().cloned())
                    .unwrap_or_default();
                eprintln!("asr-adapter: イベントハンドラで panic: {message}");
            },
        );
        let (commands, receiver) = mpsc::sync_channel(MAX_QUEUED_COMMANDS);
        let feed_overloaded = Arc::new(AtomicBool::new(false));
        let counters = Arc::new(Counters::default());
        let cancel_epoch = Arc::new(AtomicU64::new(0));
        let stopped = Arc::new(AtomicBool::new(false));
        let worker = {
            let library = library.clone();
            let poster = pump.poster();
            let gate = Arc::clone(&gate);
            let counters = Arc::clone(&counters);
            let cancel_epoch = Arc::clone(&cancel_epoch);
            let stopped = Arc::clone(&stopped);
            thread::Builder::new()
                .name("asr-engine".into())
                .spawn(move || {
                    let worker = Worker {
                        receiver,
                        poster,
                        gate,
                        counters,
                        cancel_epoch,
                        feed: config.feed,
                        buffer: Vec::new(),
                        buffer_epoch: 0,
                    };
                    worker.run(&library, &config.options, config.warmup.as_deref());
                    stopped.store(true, Ordering::Release);
                })
                .expect("ASRエンジンのスレッドを起動できません")
        };
        Self {
            commands,
            feed_overloaded,
            worker: Some(worker),
            pump: Some(pump),
            gate,
            counters,
            cancel_epoch,
            stopped,
        }
    }

    /// 16 kHz mono の PCM を渡す。待たずに戻る。
    pub fn feed(&self, samples: &[f32]) -> Result<()> {
        self.feed_owned(samples.to_vec())
    }

    pub fn feed_owned(&self, samples: Vec<f32>) -> Result<()> {
        if samples.is_empty() {
            return Ok(());
        }
        if self.feed_overloaded.load(Ordering::Acquire) {
            return Err(AsrError::Backpressure);
        }
        let n = u64::try_from(samples.len()).unwrap_or(u64::MAX);
        if !reserve_samples(&self.counters.queued, n) {
            return Err(self.overload_feed());
        }
        let epoch = self.cancel_epoch.load(Ordering::Acquire);
        match self.commands.try_send(Command::Pcm { epoch, samples }) {
            Ok(()) => Ok(()),
            Err(TrySendError::Full(_)) => {
                self.counters.queued.fetch_sub(n, Ordering::AcqRel);
                Err(self.overload_feed())
            }
            Err(TrySendError::Disconnected(_)) => {
                self.counters.queued.fetch_sub(n, Ordering::AcqRel);
                Err(AsrError::Stopped)
            }
        }
    }

    /// キュー上限を超えた場合、欠落した音声の後をつなげて誤った認識を作らない。
    fn overload_feed(&self) -> AsrError {
        if !self.feed_overloaded.swap(true, Ordering::AcqRel) {
            let next = self.gate.stream.load(Ordering::Acquire).saturating_add(1);
            self.gate.accepted_from.fetch_max(next, Ordering::AcqRel);
            drop(self.gate.take_partial());
        }
        AsrError::Backpressure
    }

    /// エンジンスレッドで `f` を実行して結果を待つ。それまでに feed した音声は先に渡す。
    pub fn call<R, F>(&self, f: F) -> Result<R>
    where
        R: Send + 'static,
        F: FnOnce(&mut Engine) -> Result<R> + Send + 'static,
    {
        let (reply, result) = mpsc::sync_channel(1);
        let call: Call = Box::new(move |engine| {
            let _ = reply.send(f(engine));
        });
        self.commands
            .send(Command::Call(call))
            .map_err(|_| AsrError::Stopped)?;
        result.recv().map_err(|_| AsrError::Stopped)?
    }

    /// 溜まった発話を確定させ、キュー済みの Final が出るまで待つ（録音の停止時）。
    pub fn finish(&self) -> Result<()> {
        if self.feed_overloaded.load(Ordering::Acquire) {
            return Err(AsrError::Backpressure);
        }
        self.call(|engine| {
            engine.flush()?;
            engine.drain()
        })
    }

    /// 停止・取り消し: 呼んだ時点から、今のストリームのイベントと未供給の音声を捨てる。
    /// ネイティブ側の停止（キュー済み Final の処理）は裏で行い、ここでは待たない。
    /// 話者と時間軸は保つ（同じ会議の続き）。
    pub fn cancel(&self) -> Result<()> {
        self.invalidate(Engine::reset)
    }

    /// 新しい会議: [`Self::cancel`] と同じく捨て、話者・時間軸（0 から）・文字起こしも捨てる。
    pub fn new_session(&self) -> Result<()> {
        self.invalidate(Engine::new_session)
    }

    fn invalidate(&self, stop: fn(&mut Engine) -> Result<()>) -> Result<()> {
        let next = self.gate.stream.load(Ordering::Acquire) + 1;
        self.gate.accepted_from.fetch_max(next, Ordering::AcqRel);
        self.cancel_epoch.fetch_add(1, Ordering::AcqRel);
        drop(self.gate.take_partial());
        let stream = Arc::clone(&self.gate.stream);
        self.feed_overloaded.store(false, Ordering::Release);
        let call: Call = Box::new(move |engine| {
            if let Err(e) = stop(engine) {
                eprintln!("asr-adapter: 停止処理が失敗: {e}");
            }
            // 止めている間に出たイベントは古い番号のまま。ここから新しい番号。
            stream.fetch_max(next, Ordering::AcqRel);
        });
        self.commands
            .send(Command::Call(call))
            .map_err(|_| AsrError::Stopped)
    }

    pub fn set_partials(&self, cadence: PartialCadence) -> Result<()> {
        self.call(move |engine| engine.set_partials(&cadence))
    }

    pub fn set_hotwords(&self, terms: Vec<String>) -> Result<usize> {
        self.call(move |engine| engine.set_hotwords(&terms))
    }

    /// ホットワードを置き換え、モデルが書けないため使われない語を返す。
    pub fn replace_hotwords(&self, terms: Vec<String>) -> Result<Vec<String>> {
        self.call(move |engine| {
            engine.set_hotwords(&terms)?;
            let state = engine.hotwords()?;
            Ok(state
                .get("rejected")
                .and_then(serde_json::Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|v| v.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default())
        })
    }

    pub fn edit_final(&self, t0: f64, t1: f64, text: String, learn: bool) -> Result<Vec<String>> {
        self.call(move |engine| engine.edit_final(t0, t1, &text, learn))
    }

    /// 声紋ストアを読み直させる（それまでに供給した音声の処理の後）。
    pub fn voiceprint_reload(&self) -> Result<()> {
        self.call(Engine::voiceprint_reload)
    }

    /// 声紋をパスフレーズで封印した設定パックに書き出す（[`Engine::export_voiceprints`]）。
    pub fn export_voiceprints(&self, path: PathBuf, passphrase: String) -> Result<()> {
        self.call(move |engine| engine.export_voiceprints(&path, &passphrase))
    }

    /// 設定パックの声紋を取り込む（[`Engine::import_voiceprints`]）。
    pub fn import_voiceprints(&self, path: PathBuf, passphrase: String) -> Result<()> {
        self.call(move |engine| engine.import_voiceprints(&path, &passphrase))
    }

    pub fn engine_stats(&self) -> Result<serde_json::Value> {
        self.call(|engine| engine.stats())
    }

    pub fn stats(&self) -> FeedStats {
        let c = &self.counters;
        FeedStats {
            queued_samples: c.queued.load(Ordering::Acquire),
            pushed_samples: c.pushed.load(Ordering::Acquire),
            push_calls: c.calls.load(Ordering::Acquire),
            push_total: Duration::from_nanos(c.total_ns.load(Ordering::Acquire)),
            push_max: Duration::from_nanos(c.max_ns.load(Ordering::Acquire)),
            push_stalls: c.stalls.load(Ordering::Acquire),
            engine_pending_sec: f64::from_bits(c.pending_bits.load(Ordering::Acquire)),
        }
    }

    /// エンジンが停止している（作れなかった、または終了した）。
    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::Acquire)
    }

    /// 終了する。`discard` なら今のストリームのイベントを捨てる。
    /// エンジンの破棄はキュー済み Final の処理を待つ。配送し終えてから戻る。
    pub fn shutdown(mut self, discard: bool) {
        self.stop(discard);
    }

    fn stop(&mut self, discard: bool) {
        if discard {
            let next = self.gate.stream.load(Ordering::Acquire) + 1;
            self.gate.accepted_from.fetch_max(next, Ordering::AcqRel);
            self.cancel_epoch.fetch_add(1, Ordering::AcqRel);
        }
        let _ = self.commands.send(Command::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        if let Some(pump) = self.pump.take() {
            pump.close();
        }
    }
}

impl Drop for LiveEngine {
    /// Final を失わないよう、捨てずに終了する。
    fn drop(&mut self) {
        self.stop(false);
    }
}

struct Worker {
    receiver: Receiver<Command>,
    poster: EventPoster<Item>,
    gate: Arc<Gate>,
    counters: Arc<Counters>,
    cancel_epoch: Arc<AtomicU64>,
    feed: FeedPolicy,
    buffer: Vec<f32>,
    /// buffer の音声が送られたときの取り消し世代。
    buffer_epoch: u64,
}

impl Worker {
    fn run(mut self, library: &Library, options: &EngineOptions, warmup: Option<&[f32]>) {
        let mut engine = match self.create(library, options) {
            Ok(engine) => engine,
            Err(error) => {
                self.poster.post(Item::Failed(error));
                // 以後の操作には Stopped を返す（受け手を落とすと送信が失敗する）。
                return;
            }
        };
        if let Some(audio) = warmup {
            // 暖機はストリーム0。配送されない。
            let _ = engine.push(audio);
            let _ = engine.flush();
            let _ = engine.drain();
            let _ = engine.new_session();
        }
        self.gate.stream.store(1, Ordering::Release);
        self.poster.post(Item::Ready(engine.info().clone()));

        while let Ok(command) = self.receiver.recv() {
            match command {
                Command::Pcm { epoch, samples } => {
                    self.accept(epoch, samples);
                    // 続けて届いている PCM はまとめる（遅れているときほど大きく）。
                    let mut pending = None;
                    while self.buffer.len() < self.feed.max_push_samples {
                        match self.receiver.try_recv() {
                            Ok(Command::Pcm { epoch, samples }) => self.accept(epoch, samples),
                            Ok(other) => {
                                pending = Some(other);
                                break;
                            }
                            Err(_) => break,
                        }
                    }
                    self.push(&mut engine, false);
                    if let Some(other) = pending
                        && !self.control(&mut engine, other)
                    {
                        break;
                    }
                }
                other => {
                    if !self.control(&mut engine, other) {
                        break;
                    }
                }
            }
        }
        // 残りを渡してから破棄する（破棄はキュー済み Final を待つ）。
        self.push(&mut engine, true);
        drop(engine);
    }

    fn create(&self, library: &Library, options: &EngineOptions) -> Result<Engine> {
        let poster = self.poster.clone();
        let gate = Arc::clone(&self.gate);
        Engine::create(
            library,
            options,
            Box::new(move |event: AsrEvent| route(&gate, &poster, event)),
            Arc::clone(&self.gate.stream),
        )
    }

    /// 取り消し前に送られた音声は捨てる。
    fn accept(&mut self, epoch: u64, samples: Vec<f32>) {
        self.drop_stale();
        if epoch < self.buffer_epoch {
            self.counters
                .queued
                .fetch_sub(samples.len() as u64, Ordering::AcqRel);
        } else if self.buffer.is_empty() {
            self.buffer = samples;
        } else {
            self.buffer.extend_from_slice(&samples);
        }
    }

    /// 取り消しの後なら、溜めている古い音声を捨てる。
    fn drop_stale(&mut self) {
        let current = self.cancel_epoch.load(Ordering::Acquire);
        if self.buffer_epoch < current {
            self.counters
                .queued
                .fetch_sub(self.buffer.len() as u64, Ordering::AcqRel);
            self.buffer.clear();
            self.buffer_epoch = current;
        }
    }

    /// 操作の前に溜めた音声を全部渡す（flush が直前の音声を含むように）。false なら終了。
    fn control(&mut self, engine: &mut Engine, command: Command) -> bool {
        match command {
            Command::Pcm { epoch, samples } => {
                self.accept(epoch, samples);
                self.push(engine, false);
                true
            }
            Command::Call(call) => {
                self.drop_stale();
                self.push(engine, true);
                call(engine);
                true
            }
            Command::Shutdown => false,
        }
    }

    fn push(&mut self, engine: &mut Engine, all: bool) {
        let max = self.feed.max_push_samples.max(1);
        let mut start = 0;
        while self.buffer.len() - start >= self.feed.min_push_samples.max(1)
            || (all && start < self.buffer.len())
        {
            let end = (start + max).min(self.buffer.len());
            // ネイティブ側のキューにも上限を設ける。処理が追いつくまで供給スレッドを待たせ、
            // Rust 側の有界キューがバックプレッシャーを受け持つ。
            while engine.pending_sec() >= MAX_ENGINE_PENDING_SEC {
                thread::sleep(Duration::from_millis(10));
            }
            let began = Instant::now();
            let result = engine.push(&self.buffer[start..end]);
            self.record(began.elapsed(), end - start);
            if let Err(e) = result {
                eprintln!("asr-adapter: push が失敗: {e}");
            }
            start = end;
        }
        if start > 0 {
            self.buffer.drain(..start);
            let pending = engine.pending_sec();
            self.counters
                .pending_bits
                .store(pending.to_bits(), Ordering::Release);
        }
    }

    fn record(&self, elapsed: Duration, samples: usize) {
        let c = &self.counters;
        let ns = elapsed.as_nanos() as u64;
        c.queued.fetch_sub(samples as u64, Ordering::AcqRel);
        c.pushed.fetch_add(samples as u64, Ordering::AcqRel);
        c.calls.fetch_add(1, Ordering::AcqRel);
        c.total_ns.fetch_add(ns, Ordering::AcqRel);
        c.max_ns.fetch_max(ns, Ordering::AcqRel);
        if elapsed >= STALL {
            c.stalls.fetch_add(1, Ordering::AcqRel);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(stream: u64, seq: u64) -> AsrEvent {
        AsrEvent {
            seq,
            stream,
            ..AsrEvent::new(EventKind::Partial, "")
        }
    }

    fn gate() -> Gate {
        Gate {
            stream: Arc::new(AtomicU64::new(1)),
            accepted_from: AtomicU64::new(1),
            partial: Mutex::new(None),
        }
    }

    #[test]
    fn queued_pcm_reservation_is_bounded_and_released() {
        let queued = AtomicU64::new(0);
        assert!(reserve_samples(&queued, MAX_QUEUED_SAMPLES - 1));
        assert_eq!(queued.load(Ordering::Acquire), MAX_QUEUED_SAMPLES - 1);
        assert!(!reserve_samples(&queued, 2));
        queued.fetch_sub(MAX_QUEUED_SAMPLES - 1, Ordering::AcqRel);
        assert!(reserve_samples(&queued, MAX_QUEUED_SAMPLES));
        assert!(!reserve_samples(&queued, 1));
    }

    #[test]
    fn partial_slot_keeps_only_the_latest_and_notifies_once() {
        let gate = gate();
        assert!(gate.put_partial(event(1, 1)));
        assert!(!gate.put_partial(event(1, 2)), "通知済みなら再通知しない");
        assert_eq!(gate.take_partial().map(|e| e.seq), Some(2));
        assert!(gate.take_partial().is_none());
        assert!(gate.put_partial(event(1, 3)), "取り出した後は再び通知する");
    }

    /// AT-004: Partial が大量に来ても、配送は最新の Partial だけに間引かれ、Final は全件・順序どおり届く。
    #[test]
    fn partial_flood_is_thinned_and_no_final_is_lost() {
        let gate = Arc::new(gate());
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&delivered);
        let pump_gate = Arc::clone(&gate);
        let pump = EventPump::new(
            move |item: Item| {
                deliver(&pump_gate, item, &mut |d| {
                    // 遅い UI（1 件 50 µs）。
                    std::thread::sleep(std::time::Duration::from_micros(50));
                    sink.lock().unwrap().push(d);
                });
            },
            |_| {},
        );
        let poster = pump.poster();
        let mut seq = 0;
        for final_index in 0..100 {
            for _ in 0..200 {
                seq += 1;
                route(&gate, &poster, event(1, seq));
            }
            seq += 1;
            route(
                &gate,
                &poster,
                AsrEvent {
                    seq,
                    stream: 1,
                    ..AsrEvent::new(EventKind::Final, format!("final-{final_index}"))
                },
            );
        }
        pump.close();
        let delivered = delivered.lock().unwrap();
        let finals: Vec<String> = delivered
            .iter()
            .filter_map(|d| match d {
                Delivery::Event(e) if e.kind == EventKind::Final => Some(e.text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            finals,
            (0..100).map(|i| format!("final-{i}")).collect::<Vec<_>>()
        );
        let partials = delivered
            .iter()
            .filter(|d| matches!(d, Delivery::Partial(_)))
            .count();
        assert!(partials < 20_000 / 10, "Partial を溜めない: {partials} 件");
        let mut last = 0;
        for d in delivered.iter() {
            if let Delivery::Partial(e) = d {
                assert!(e.seq > last, "古い Partial を後から渡さない");
                last = e.seq;
            }
        }
    }

    #[test]
    fn events_of_earlier_streams_are_rejected() {
        let gate = gate();
        gate.accepted_from.store(2, Ordering::Release);
        assert!(!gate.accepts(&event(1, 1)));
        assert!(gate.accepts(&event(2, 2)));
    }

    #[test]
    fn default_feed_policy_batches_40ms_and_caps_one_second() {
        let policy = FeedPolicy::default();
        assert_eq!(policy.min_push_samples, 640);
        assert_eq!(policy.max_push_samples, 16_000);
    }
}
