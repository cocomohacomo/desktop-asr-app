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
//! - Partial はチャンネルごとに最新値だけを配送する（古い Partial を溜めて UI を遅らせない）。
//!   Final 等は順序どおり全件。
//! - 話者の付け直し（RELABEL）は、前と変わった区間だけを配送する（[`RelabelFilter`]）。
//! - 配送待ちには上限がある（MEM-002）。超えたらコールバックを待たせ、Final は捨てない。
//! - [`LiveEngine::cancel`] は呼んだ時点で以後の配送を止め（世代の無効化）、ネイティブの停止は裏で待つ。

use std::any::Any;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use events::{EventPoster, EventPump};

use crate::engine::{Engine, EngineInfo};
use crate::error::{AsrError, Result};
use crate::event::{AsrEvent, EventKind, MICROPHONE_SPEAKER};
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
    /// まだ push していない音声の上限（チャンネルあたりのサンプル数 = 時間の長さ。メモリを
    /// 無制限に使わないよう、[`FULL_BUDGET_CHANNELS`] を超えるチャンネル数では時間が短くなる）。超えると
    /// [`LiveEngine::feed_owned`] は減るまで待ち、[`LiveEngine::try_feed_owned`] は渡さずに断る。
    pub max_queued_samples: usize,
}

impl Default for FeedPolicy {
    /// 計測（docs/asr-performance-plan.md §12）による既定: 40 ms 以上をまとめ、1回最大 1 秒。
    /// 200 ms にまとめると初回 Partial が約 0.1 秒遅れ、20 ms は呼び出しが増えるだけで速くならない。
    fn default() -> Self {
        Self {
            min_push_samples: SAMPLE_RATE / 25,
            max_push_samples: SAMPLE_RATE,
            max_queued_samples: SAMPLE_RATE * 60,
        }
    }
}

/// 待ち行列の上限を時間どおりに使えるチャンネル数（既定の 60 秒で約 31 MB）。
const FULL_BUDGET_CHANNELS: u64 = 8;

/// 前のエンジンの破棄を待つ上限。超えたら、[`MAX_ENGINES`] までは待たずに読み込む
/// （認識できないよりよい）。
const TURN_LIMIT: Duration = Duration::from_secs(30);

/// 同時に持つエンジンの上限。破棄の終わらないエンジンが 1 つあっても認識を続けられ、
/// 2 つ以上あるときは、作り直すたびにモデルが増えてメモリを使い切らないよう、読み込まない。
const MAX_ENGINES: usize = 2;

/// 作り直すエンジンの順番。同じ順番に並ぶエンジンは、前のものがモデルを解放してから
/// 読み込む（2 つ分のモデルを同時に持つと、最大メモリが約 300 MB 増える）。
#[derive(Debug, Clone, Default)]
pub struct EngineTurn(Arc<Line>);

#[derive(Debug, Default)]
struct Line {
    state: Mutex<LineState>,
    changed: Condvar,
}

#[derive(Debug, Default)]
struct LineState {
    next: u64,
    /// まだ破棄されていないエンジンと、これから作るもの。値は、待つのをあきらめたものか。
    alive: BTreeMap<u64, bool>,
    /// 並びが変わるたびに進む。
    version: u64,
}

impl Line {
    fn lock(&self) -> MutexGuard<'_, LineState> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn change(&self, state: &mut LineState) {
        state.version += 1;
        self.changed.notify_all();
    }
}

impl EngineTurn {
    /// 列の最後に並ぶ。
    fn join(&self) -> Turn {
        let mut state = self.0.lock();
        let number = state.next;
        state.next += 1;
        state.alive.insert(number, false);
        Turn {
            line: Arc::clone(&self.0),
            number,
        }
    }
}

/// 列の 1 つ分。落とすと次の番になる。
struct Turn {
    line: Arc<Line>,
    number: u64,
}

/// 番が来たときの、前のエンジンの様子。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Previous {
    /// 破棄された（破棄をあきらめたものは除く）。
    Gone,
    /// 上限まで待っても破棄が終わらない。待たずに読み込む。
    Stuck,
}

impl Turn {
    /// 前のエンジンが破棄されるまで待つ。並びに動きがないまま `limit` を過ぎたら、上限の数までは
    /// 待たずに進み、超えるなら失敗にする。
    fn wait(&self, limit: Duration) -> Result<Previous> {
        let mut state = self.line.lock();
        let mut version = state.version;
        let mut deadline = Instant::now() + limit;
        loop {
            // 前の番のエンジンの数と、そのうち破棄を待つもの。
            let (ahead, waiting) = {
                let ahead = state.alive.range(..self.number);
                (
                    ahead.clone().count(),
                    ahead.filter(|(_, stuck)| !**stuck).count(),
                )
            };
            if waiting == 0 && ahead < MAX_ENGINES {
                return Ok(Previous::Gone);
            }
            if state.version != version {
                // 前の番が進んだ（順に片付いている）ので、待つ時間を数え直す。
                version = state.version;
                deadline = Instant::now() + limit;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                if ahead >= MAX_ENGINES {
                    return Err(AsrError::Create(
                        "前の音声認識の片付けが終わらないため、新しく読み込めません。少し待ってから設定し直すか、アプリを再起動してください。"
                            .into(),
                    ));
                }
                for (_, stuck) in state.alive.range_mut(..self.number) {
                    *stuck = true;
                }
                self.line.change(&mut state);
                return Ok(Previous::Stuck);
            }
            state = self
                .line
                .changed
                .wait_timeout(state, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        let mut state = self.line.lock();
        state.alive.remove(&self.number);
        self.line.change(&mut state);
    }
}

/// ライブエンジンの設定。
#[derive(Debug, Clone, Default)]
pub struct LiveConfig {
    pub options: EngineOptions,
    /// 同じ順番に並ぶ前のエンジンが破棄されるまで、モデルを読み込まない（[`EngineTurn`]）。
    pub turn: Option<EngineTurn>,
    pub feed: FeedPolicy,
    /// 生成直後に流す暖機用の音声（16 kHz mono）。暖機のイベントは配送しない。
    pub warmup: Option<Vec<f32>>,
    /// モデルを読み込む前に、エンジンのスレッドで呼ぶ（起動中に画面の準備を先にするための待ち）。
    /// 必ず戻ること。待っている間に届いた音声は、準備前と同じく溜めておく。
    pub before_create: Option<fn()>,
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
    /// 音声を認識に渡せなかった（16 kHz のサンプル数と理由）。その区間は認識結果が欠ける。
    InputLost { samples: u64, reason: String },
}

/// 供給の計測値。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FeedStats {
    /// feed 済みで、まだ push していないサンプル数（ASR の遅れ）。
    pub queued_samples: u64,
    /// 未 push 音声のフレーム数（チャンネル数で補正済み、遅延時間用）。
    pub queued_frames: u64,
    pub pushed_samples: u64,
    pub push_calls: u64,
    pub push_total: Duration,
    pub push_max: Duration,
    /// 50 ms 以上かかった push の回数。
    pub push_stalls: u64,
    /// ライブラリのワーカーに積まれた未処理音声（秒）。
    pub engine_pending_sec: f64,
    /// 上限を超えたため受け取らなかった長さ（チャンネルあたりのサンプル数。[`LiveEngine::try_feed_owned`]）。
    pub skipped_samples: u64,
    /// push が失敗して認識されなかったサンプル数。
    pub failed_samples: u64,
    /// 配送待ちのイベント（Final など。捨てない。上限 [`events::EventPumpLimits`] を超えると
    /// エンジンスレッドを待たせ、その間の音声は `skipped_samples` に数える, MEM-002）。
    pub events_pending: u64,
    /// 配送待ちのイベントの最大値。
    pub events_pending_peak: u64,
    /// 最古の未完了イベントが配送キューに受理されてからの経過時間。
    pub events_oldest_pending_age: Duration,
    /// `EventPump` が受理した非 coalesced イベントの累積件数。
    pub events_accepted: u64,
    /// `EventPump` ハンドラが完了した累積件数。
    pub events_completed: u64,
    pub events_handler_panics: u64,
    /// `EventPump` に滞留する payload の概算バイト数。
    pub events_pending_payload_bytes: u64,
    pub events_peak_pending_payload_bytes: u64,
    /// 配送待ちが上限に達してエンジンスレッドが待った回数と合計時間。
    pub events_blocked_posts: u64,
    pub events_blocked_time: Duration,
}

impl FeedStats {
    pub fn queued_sec(&self) -> f64 {
        self.queued_frames as f64 / SAMPLE_RATE as f64
    }
}

type Call = Box<dyn FnOnce(&mut Engine) + Send>;

enum Command {
    /// `samples` は `channels` チャンネルのインターリーブ（1 なら mono）。
    Pcm {
        epoch: u64,
        channels: u16,
        samples: Vec<f32>,
    },
    Call(Call),
    Shutdown,
}

enum Item {
    Event(Box<AsrEvent>),
    PartialReady,
    Ready(EngineInfo),
    Failed(AsrError),
    InputLost(u64, String),
}

fn item_payload_bytes(item: &Item) -> u64 {
    fn json_bytes(value: &serde_json::Value) -> u64 {
        match value {
            serde_json::Value::Null | serde_json::Value::Bool(_) | serde_json::Value::Number(_) => {
                0
            }
            serde_json::Value::String(value) => value.len() as u64,
            serde_json::Value::Array(values) => values.iter().map(json_bytes).sum(),
            serde_json::Value::Object(values) => values
                .iter()
                .map(|(key, value)| key.len() as u64 + json_bytes(value))
                .sum(),
        }
    }
    fn error_bytes(error: &AsrError) -> u64 {
        match error {
            AsrError::Load(message)
            | AsrError::Incompatible(message)
            | AsrError::InvalidOptions(message)
            | AsrError::Create(message)
            | AsrError::Decode(message) => message.len() as u64,
            AsrError::Call { name, message, .. } => {
                name.as_ref().map_or(0, String::len) as u64
                    + message.as_ref().map_or(0, String::len) as u64
            }
            AsrError::Stopped | AsrError::Backlog { .. } => 0,
        }
    }
    fn event_bytes(event: &AsrEvent) -> u64 {
        let mut bytes = event.text.len() + event.raw_text.as_ref().map_or(0, String::len);
        bytes += event.speaker.as_ref().map_or(0, String::len);
        bytes += event.other_speaker.as_ref().map_or(0, String::len);
        bytes += event.speaker_name.as_ref().map_or(0, String::len);
        bytes += event.speaker_status.as_ref().map_or(0, String::len);
        bytes += event.correction_options.as_ref().map_or(0, String::len);
        bytes += event.language.as_ref().map_or(0, String::len);
        bytes += event.char_times.len() * std::mem::size_of::<f64>();
        bytes as u64
    }
    match item {
        Item::Event(event) => event_bytes(event),
        Item::InputLost(_, reason) => reason.len() as u64,
        Item::Ready(info) => {
            info.init_warnings
                .iter()
                .map(|warning| warning.len() as u64)
                .sum::<u64>()
                + json_bytes(&info.effective_options)
        }
        Item::Failed(error) => error_bytes(error),
        Item::PartialReady => 0,
    }
}

/// コールバック内: 捨てるものは早く捨て、Partial はスロットへ、他は配送列へ。
fn route(gate: &Gate, poster: &EventPoster<Item>, event: AsrEvent) {
    if !gate.accepts(&event) {
        return;
    }
    if event.kind == EventKind::Relabel && !gate.relabel_changed(&event) {
        return;
    }
    let event = gate.for_session(event);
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
            for event in gate.take_partials() {
                if gate.accepts(&event) {
                    handler(Delivery::Partial(event));
                }
            }
        }
        Item::Ready(info) => handler(Delivery::Ready(info)),
        Item::Failed(error) => handler(Delivery::Failed(error)),
        Item::InputLost(samples, reason) => handler(Delivery::InputLost { samples, reason }),
    }
}

/// 今のセッションのイベントの直し方。
#[derive(Debug, Clone, Copy, Default)]
struct Session {
    /// このストリーム番号以降のイベントに当てる。
    from: u64,
    /// セッションの 0 秒が音声の何秒目か（音声の途中から始めたとき）。時刻に足す。
    seconds: f64,
    /// チャンネル 0 がマイク、1 が PC の音（[`LiveEngine::set_next_meeting`]）。
    meeting: bool,
}

/// 配送の可否（世代）と Partial の最新値。
struct Gate {
    /// 受信イベントに付ける現在のストリーム番号。
    stream: Arc<AtomicU64>,
    /// この番号より前のストリームのイベントは捨てる。
    accepted_from: AtomicU64,
    session: Mutex<Session>,
    /// チャンネルごとの最新の Partial（1 チャンネル・mix では 0 番だけ）。
    partial: Mutex<BTreeMap<i32, AsrEvent>>,
    relabels: Mutex<RelabelFilter>,
}

/// 話者の付け直し（RELABEL）から、前と変わらない区間を除く。
///
/// ライブラリの既定は約 30 秒ごとと最後に、セッションの全区間を送る。そのまま配ると、長い録音では
/// 変わらない区間の記録（1 件ごとにディスクへ同期する）が時間の 2 乗で増える。
#[derive(Debug, Default)]
struct RelabelFilter {
    stream: u64,
    /// 区間（ミリ秒）→ 最後に配った話者。無ければ確定のときの話者のまま。
    labels: HashMap<(i64, i64), String>,
    /// 今のまとまりで配った区間がある。
    delivered: bool,
}

impl RelabelFilter {
    /// 配るか。変わった区間のあるまとまりでは、終わりが分かるように最後の 1 件も配る。
    fn accepts(&mut self, event: &AsrEvent) -> bool {
        if event.stream != self.stream {
            *self = Self {
                stream: event.stream,
                ..Self::default()
            };
        }
        if event.turn_index <= 0 {
            self.delivered = false;
        }
        #[allow(clippy::cast_possible_truncation)] // 飽和変換で足りる
        let ms = |seconds: f64| (seconds * 1000.0).round() as i64;
        let key = (ms(event.t0), ms(event.t1));
        let before = self.labels.get(&key).or(event.other_speaker.as_ref());
        if before != event.speaker.as_ref() {
            if let Some(speaker) = &event.speaker {
                self.labels.insert(key, speaker.clone());
            }
            self.delivered = true;
            return true;
        }
        self.delivered && event.turn_index + 1 >= event.speaker_count
    }
}

impl Gate {
    fn relabel_changed(&self, event: &AsrEvent) -> bool {
        self.relabels
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .accepts(event)
    }

    fn accepts(&self, event: &AsrEvent) -> bool {
        event.stream >= self.accepted_from.load(Ordering::Acquire)
    }

    fn start_session(&self, session: Session) {
        *self.session.lock().unwrap_or_else(PoisonError::into_inner) = session;
    }

    /// イベントの時刻を音声全体の時間軸へ直し、Web会議ではマイクの話者を決める。
    fn for_session(&self, mut event: AsrEvent) -> AsrEvent {
        let session = *self.session.lock().unwrap_or_else(PoisonError::into_inner);
        if event.stream < session.from {
            return event;
        }
        if session.seconds > 0.0 {
            event.shift(session.seconds);
        }
        // 付け直しはチャンネルを持たない。
        if session.meeting && event.kind != EventKind::Relabel && event.channel == 0 {
            event.speaker = Some(MICROPHONE_SPEAKER.into());
            event.speaker_name = None;
            event.speaker_status = None;
        }
        event
    }

    /// 溜まっている Partial（チャンネル順）。
    fn take_partials(&self) -> Vec<AsrEvent> {
        std::mem::take(&mut *self.partial.lock().unwrap_or_else(PoisonError::into_inner))
            .into_values()
            .collect()
    }

    /// そのチャンネルの最新値を置く。どのチャンネルも空だった（通知が必要）なら true。
    fn put_partial(&self, event: AsrEvent) -> bool {
        let mut slots = self.partial.lock().unwrap_or_else(PoisonError::into_inner);
        let empty = slots.is_empty();
        slots.insert(event.channel, event);
        empty
    }
}

#[derive(Default)]
struct Counters {
    queued: AtomicU64,
    queued_frames: AtomicU64,
    pushed: AtomicU64,
    calls: AtomicU64,
    total_ns: AtomicU64,
    max_ns: AtomicU64,
    stalls: AtomicU64,
    pending_bits: AtomicU64,
    skipped: AtomicU64,
    failed: AtomicU64,
}

const STALL: Duration = Duration::from_millis(50);
/// 終了時に配送し終えるのを待つ上限（最後の封じ込め。超えても捨てない, GPT-ROBUST-002）。
const SHUTDOWN_DRAIN_LIMIT: Duration = Duration::from_secs(10);
/// 音声と操作のキューの件数の上限。録音は 10 ms ずつ届くので、音声の長さの上限
/// （[`FeedPolicy::max_queued_samples`]、既定 60 秒）より先に件数で詰まらない大きさにする。
/// 小さいと、録音の開始時にエンジンが新しい会議を始めている間の音声を渡せない。
const COMMAND_QUEUE_CAPACITY: usize = 8_192;

#[cfg(test)]
static FAIL_NEXT_WORKER_SPAWN: AtomicBool = AtomicBool::new(false);

/// エンジンスレッドを作る。作れなければ [`AsrError::Create`]（panic しない, ROBUST-003）。
fn spawn_worker<F>(body: F) -> Result<JoinHandle<()>>
where
    F: FnOnce() + Send + 'static,
{
    #[cfg(test)]
    if FAIL_NEXT_WORKER_SPAWN.swap(false, Ordering::AcqRel) {
        drop(body);
        return Err(AsrError::Create(
            "エンジンのスレッドを起動できません: 試験で注入した失敗".into(),
        ));
    }
    thread::Builder::new()
        .name("asr-engine".into())
        .spawn(body)
        .map_err(|e| AsrError::Create(format!("エンジンのスレッドを起動できません: {e}")))
}

/// ライブ認識のエンジン。複数スレッドから共有して使える（`&self` の操作）。
pub struct LiveEngine {
    commands: SyncSender<Command>,
    worker: Option<JoinHandle<()>>,
    pump: Option<EventPump<Item>>,
    gate: Arc<Gate>,
    counters: Arc<Counters>,
    cancel_epoch: Arc<AtomicU64>,
    /// 今のセッションの世代。取り消すと `cancel_epoch` だけが進むので、供給側が取り消しに気付く前に
    /// 渡した音声は、次のセッションが始まるまで古い世代として捨てられる。
    session_epoch: AtomicU64,
    stopped: Arc<AtomicBool>,
    max_queued: u64,
    /// オプション `input_mode` が mix 以外（auto・separate）: チャンネルを分けて渡す意味がある。
    keeps_channels: bool,
    input_mode: Arc<Mutex<InputMode>>,
}

/// 多チャンネル入力の扱い（[`LiveEngine::set_next_input_mode`]）。
#[derive(Debug)]
struct InputMode {
    /// 作成時の設定。
    configured: String,
    /// エンジンに今入っている値。
    applied: String,
    /// 次のセッションだけの指定。
    next: Option<String>,
    /// 次のセッションは Web会議の音声。
    next_meeting: bool,
    /// エンジンの回り込みの除去を止めてある。
    crosstalk_kept: bool,
}

impl InputMode {
    /// 次のセッションの扱いを決める。エンジンの値を替える必要があれば返す。
    fn take_change(&mut self) -> Option<String> {
        let wanted = self.next.take().unwrap_or_else(|| self.configured.clone());
        (wanted != self.applied).then_some(wanted)
    }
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
    ///
    /// OS がスレッドを作れないときは panic せず [`AsrError::Create`] を返す（ROBUST-003・
    /// GPT-ROBUST-003A。配送スレッドもエンジンスレッドも）。エンジンスレッドを作れなければ、
    /// 作りかけの配送スレッド（`EventPump`）は止めて片付ける。
    pub fn spawn<H>(library: &Library, config: LiveConfig, mut handler: H) -> Result<Self>
    where
        H: FnMut(Delivery) + Send + 'static,
    {
        let gate = Arc::new(Gate {
            stream: Arc::new(AtomicU64::new(0)),
            // 暖機（ストリーム0）のイベントは配送しない。
            accepted_from: AtomicU64::new(1),
            session: Mutex::default(),
            partial: Mutex::default(),
            relabels: Mutex::default(),
        });
        let pump_gate = Arc::clone(&gate);
        let pump = EventPump::new_with_size(
            move |item: Item| deliver(&pump_gate, item, &mut handler),
            |payload: Box<dyn Any + Send>| {
                let message = payload
                    .downcast_ref::<&str>()
                    .map(|s| (*s).to_owned())
                    .or_else(|| payload.downcast_ref::<String>().cloned())
                    .unwrap_or_default();
                // panic の文言は配送中のイベント（文字起こし本文など）を含み得るので、
                // 診断に要る先頭だけを出す（CODE-18）。
                let short: String = message.chars().take(120).collect();
                eprintln!("asr-adapter: イベントハンドラで panic: {short}");
            },
            item_payload_bytes,
        )
        .map_err(|e| AsrError::Create(format!("配送スレッドを起動できません: {e}")))?;
        let configured = config
            .options
            .extra
            .iter()
            .rfind(|(key, _)| key == "input_mode")
            .map_or_else(|| "mix".to_owned(), |(_, value)| value.clone());
        let keeps_channels = configured != "mix";
        let input_mode = Arc::new(Mutex::new(InputMode {
            applied: configured.clone(),
            configured,
            next: None,
            next_meeting: false,
            crosstalk_kept: false,
        }));
        let (commands, receiver) = mpsc::sync_channel(COMMAND_QUEUE_CAPACITY);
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
            // 並ぶのは呼び出し側のスレッドで（作った順に番が来る）。
            let turn = config.turn.as_ref().map(EngineTurn::join);
            spawn_worker(move || {
                match turn.as_ref().map(|turn| turn.wait(TURN_LIMIT)) {
                    None | Some(Ok(Previous::Gone)) => {}
                    Some(Ok(Previous::Stuck)) => eprintln!(
                        "asr-adapter: 前のエンジンの破棄が終わらないので、待たずに読み込みます"
                    ),
                    Some(Err(error)) => {
                        eprintln!("asr-adapter: {error}");
                        poster.post(Item::Failed(error));
                        stopped.store(true, Ordering::Release);
                        // `receiver` を落とすので、以後の操作には Stopped を返す。
                        return;
                    }
                }
                let worker = Worker {
                    receiver,
                    poster,
                    gate,
                    counters,
                    cancel_epoch,
                    feed: config.feed,
                    buffer: Vec::new(),
                    buffer_channels: 1,
                    buffer_epoch: 0,
                };
                if let Some(wait) = config.before_create {
                    wait();
                }
                worker.run(&library, &config.options, config.warmup.as_deref());
                stopped.store(true, Ordering::Release);
                // `run` がエンジンを破棄した後で、次の番にする。
                drop(turn);
            })
        };
        // 失敗したら、ここで pump を落として配送スレッドを止める（Drop が止めて待つ）。
        let worker = worker?;
        Ok(Self {
            commands,
            worker: Some(worker),
            pump: Some(pump),
            gate,
            counters,
            cancel_epoch,
            session_epoch: AtomicU64::new(0),
            stopped,
            max_queued: config.feed.max_queued_samples.max(1) as u64,
            keeps_channels,
            input_mode,
        })
    }

    /// 多チャンネルを分けたまま渡す設定か（`input_mode` が auto・separate）。
    pub fn keeps_channels(&self) -> bool {
        self.keeps_channels
    }

    /// 16 kHz mono の PCM を渡す。待たずに戻る。
    pub fn feed(&self, samples: &[f32]) -> Result<()> {
        self.feed_owned(samples.to_vec())
    }

    /// 上限（[`FeedPolicy::max_queued_samples`]）を超えるときは、減るまで待つ（ファイルの認識向け）。
    pub fn feed_owned(&self, samples: Vec<f32>) -> Result<()> {
        self.feed_interleaved(samples, 1)
    }

    /// 時刻のそろった多チャンネルの音声（16 kHz、`channels` チャンネルのインターリーブ）を渡す。
    /// 1 チャンネルなら [`Self::feed_owned`] と同じ。扱い方はオプション `input_mode` に従う。
    pub fn feed_interleaved(&self, samples: Vec<f32>, channels: u16) -> Result<()> {
        if samples.is_empty() {
            return Ok(());
        }
        let channels = channels.max(1);
        if samples.len() % usize::from(channels) != 0 {
            return Err(AsrError::InvalidOptions(
                "多チャンネルの音声がフレームの途中で切れています".into(),
            ));
        }
        let n =
            u64::try_from(samples.len()).map_err(|_| AsrError::Backlog { samples: u64::MAX })?;
        let frames = n / u64::from(channels);
        // 空きを待つ前の世代で渡す（待っている間に取り消されたら捨てる）。
        let epoch = self.session_epoch.load(Ordering::Acquire);
        self.reserve_queue(n, channels, true)?;
        self.counters
            .queued_frames
            .fetch_add(frames, Ordering::AcqRel);
        self.enqueue_reserved(epoch, samples, channels, (n, frames), true)
    }

    /// 待たずに渡す（録音向け）。上限を超えるなら渡さずに [`AsrError::Backlog`] を返す。
    /// 音声そのものは呼び出し側（録音ジャーナル）に残るので、後で再認識できる。
    pub fn try_feed_owned(&self, samples: Vec<f32>) -> Result<()> {
        self.try_feed_interleaved(samples, 1)
    }

    /// 多チャンネル（インターリーブ）を待たずに渡す。上限の扱いは [`Self::try_feed_owned`] と同じ。
    pub fn try_feed_interleaved(&self, samples: Vec<f32>, channels: u16) -> Result<()> {
        if samples.is_empty() {
            return Ok(());
        }
        let channels = channels.max(1);
        if samples.len() % usize::from(channels) != 0 {
            return Err(AsrError::InvalidOptions(
                "多チャンネルの音声がフレームの途中で切れています".into(),
            ));
        }
        let n =
            u64::try_from(samples.len()).map_err(|_| AsrError::Backlog { samples: u64::MAX })?;
        let frames = n / u64::from(channels);
        let epoch = self.session_epoch.load(Ordering::Acquire);
        if let Err(error) = self.reserve_queue(n, channels, false) {
            if matches!(&error, AsrError::Backlog { .. }) {
                self.counters.skipped.fetch_add(frames, Ordering::AcqRel);
            }
            return Err(error);
        }
        self.counters
            .queued_frames
            .fetch_add(frames, Ordering::AcqRel);
        self.enqueue_reserved(epoch, samples, channels, (n, frames), false)
    }

    /// Atomically reserve queue capacity so concurrent producers cannot exceed the limit.
    ///
    /// 上限は時間の長さ。値の数で比べると、ステレオでは半分の時間で溢れて認識が欠ける。
    fn reserve_queue(&self, n: u64, channels: u16, wait: bool) -> Result<()> {
        let max_queued = self.max_queued * u64::from(channels).min(FULL_BUDGET_CHANNELS);
        if n > max_queued {
            return Err(AsrError::Backlog { samples: n });
        }
        loop {
            if self.is_stopped() {
                return Err(AsrError::Stopped);
            }
            let queued = self.counters.queued.load(Ordering::Acquire);
            let Some(next) = queued.checked_add(n) else {
                return Err(AsrError::Backlog { samples: n });
            };
            if next <= max_queued
                && self
                    .counters
                    .queued
                    .compare_exchange_weak(queued, next, Ordering::AcqRel, Ordering::Acquire)
                    .is_ok()
            {
                return Ok(());
            }
            if !wait {
                return Err(AsrError::Backlog { samples: n });
            }
            thread::sleep(Duration::from_millis(5));
        }
    }

    fn enqueue_reserved(
        &self,
        epoch: u64,
        samples: Vec<f32>,
        channels: u16,
        (n, frames): (u64, u64),
        wait_for_slot: bool,
    ) -> Result<()> {
        let command = Command::Pcm {
            epoch,
            channels,
            samples,
        };
        if wait_for_slot {
            return self.commands.send(command).map_err(|_| {
                self.counters.queued.fetch_sub(n, Ordering::AcqRel);
                self.counters
                    .queued_frames
                    .fetch_sub(frames, Ordering::AcqRel);
                AsrError::Stopped
            });
        }
        match self.commands.try_send(command) {
            Ok(()) => Ok(()),
            Err(mpsc::TrySendError::Full(_)) => {
                self.counters.queued.fetch_sub(n, Ordering::AcqRel);
                self.counters
                    .queued_frames
                    .fetch_sub(frames, Ordering::AcqRel);
                self.counters.skipped.fetch_add(frames, Ordering::AcqRel);
                Err(AsrError::Backlog { samples: n })
            }
            Err(mpsc::TrySendError::Disconnected(_)) => {
                self.counters.queued.fetch_sub(n, Ordering::AcqRel);
                self.counters
                    .queued_frames
                    .fetch_sub(frames, Ordering::AcqRel);
                Err(AsrError::Stopped)
            }
        }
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

    /// Wait for all callbacks already accepted by `EventPump` without flushing or finalizing audio.
    /// This is the cancellation/job-finish barrier for callbacks that were already posted.
    pub fn drain_events(&self) {
        // The worker queue is FIFO: this native drain runs after a previously queued
        // cancel/reset command and waits for callbacks already accepted by the SDK.
        // Only then can the EventPump barrier prove that every such callback was delivered.
        let _ = self.call(Engine::drain);
        if let Some(pump) = &self.pump {
            pump.drain();
        }
    }

    /// 溜まった発話を確定させ、キュー済みの Final が出るまで待つ（録音の停止時）。
    pub fn finish(&self) -> Result<()> {
        self.call(|engine| {
            engine.flush()?;
            engine.drain()
        })?;
        // Native drain guarantees callbacks have posted their events. Wait for the
        // delivery worker too, so the caller can enqueue JobFinished only after every
        // Final has reached its downstream receiver.
        if let Some(pump) = &self.pump {
            pump.drain();
        }
        Ok(())
    }

    /// 停止・取り消し: 呼んだ時点から、今のストリームのイベントと未供給の音声を捨てる。
    /// ネイティブ側の停止（キュー済み Final の処理）は裏で行い、ここでは待たない。
    ///
    /// 次の [`Self::new_session`] までに渡された音声も捨てる。供給側は取り消しに気付く前に
    /// もう 1 回渡すことがあり、認識すると、捨てた区間の先の発話だけが本文に入ってしまう。
    pub fn cancel(&self) -> Result<()> {
        self.invalidate(Engine::reset).map(|_| ())
    }

    /// 新しい会議: [`Self::cancel`] と同じく捨て、話者・時間軸（0 から）・文字起こしも捨てる。
    pub fn new_session(&self) -> Result<()> {
        self.new_session_at(0.0)
    }

    /// [`Self::new_session`] と同じ。以後のイベントの時刻は `seconds` から始まる
    /// （音声の途中から渡すとき、音声全体の時間軸で受け取る）。
    pub fn new_session_at(&self, seconds: f64) -> Result<()> {
        // 番号は今より必ず大きい。前のセッションのイベントは配送されないので、先に替えてよい。
        let next = self.gate.stream.load(Ordering::Acquire) + 1;
        let (next_mode, meeting, crosstalk) = {
            let mut mode = self
                .input_mode
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let change = mode.take_change();
            if let Some(change) = &change {
                mode.applied.clone_from(change);
            }
            let meeting = std::mem::take(&mut mode.next_meeting);
            let crosstalk = (meeting != mode.crosstalk_kept).then_some(!meeting);
            mode.crosstalk_kept = meeting;
            (change, meeting, crosstalk)
        };
        self.gate.start_session(Session {
            from: next,
            seconds,
            meeting,
        });
        let epoch = self.invalidate(move |engine| {
            if let Some(next) = next_mode {
                // ストリームを閉じてから替え、その後で話者を捨てる（前の扱いの話者を残さない）。
                if let Err(e) = engine.reset().and_then(|()| engine.set_input_mode(&next)) {
                    // 古いライブラリは途中で替えられない。今までの扱いのまま認識する。
                    eprintln!("asr-adapter: 入力の扱いを {next} に替えられません: {e}");
                }
            }
            if let Some(on) = crosstalk {
                if let Err(e) = engine.set_crosstalk_removal(on) {
                    // 古いライブラリは途中で替えられない。ほとんどの場合はそのままでも二重にならない。
                    eprintln!("asr-adapter: 回り込みの除去を切り替えられません: {e}");
                }
                // マイクの話者は決まっている（Gate::for_session）ので、声を調べない。
                if let Err(e) = engine.set_fixed_speakers(u32::from(!on)) {
                    // 古いライブラリは調べ続ける。遅くなるだけで、結果の話者は同じマイクになる。
                    eprintln!("asr-adapter: マイクの話者の処理を省けません: {e}");
                }
            }
            engine.new_session()
        })?;
        self.session_epoch.fetch_max(epoch, Ordering::AcqRel);
        Ok(())
    }

    /// 次の [`Self::new_session`] だけ、多チャンネル入力の扱いを `mode`（統計の
    /// `input_mode_used` の値）にする。その次からは作成時の設定に戻る。
    ///
    /// `auto` は話し声が約 1 秒に満たないと判定できず mix になるので、短い範囲の再認識では
    /// 前に決まった扱いを指定する。分けずに渡す設定（mix）では何もしない。
    pub fn set_next_input_mode(&self, mode: &str) {
        if !self.keeps_channels || mode.is_empty() {
            return;
        }
        self.input_mode
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .next = Some(mode.to_owned());
    }

    /// 次の [`Self::new_session`] だけ、Web会議の音声（チャンネル 0 がマイク、1 が PC の音）として
    /// 認識する。チャンネルごとに認識し、マイクの発話の話者は常に [`MICROPHONE_SPEAKER`] にする。
    ///
    /// 渡す音は回り込みを除いておく（`audio::EchoRemover`）。ライブラリの除去も続けると、わずかな残りから
    /// 学んでマイクの声を PC の音の側へ混ぜることがあるので止める。分けずに渡す設定（mix）では何もしない。
    pub fn set_next_meeting(&self) {
        if !self.keeps_channels {
            return;
        }
        let mut mode = self
            .input_mode
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        mode.next = Some("separate".into());
        mode.next_meeting = true;
    }

    /// 今のストリームを終わらせ、新しい世代を返す。
    fn invalidate(
        &self,
        stop: impl FnOnce(&mut Engine) -> Result<()> + Send + 'static,
    ) -> Result<u64> {
        let next = self.gate.stream.load(Ordering::Acquire) + 1;
        self.gate.accepted_from.fetch_max(next, Ordering::AcqRel);
        let epoch = self.cancel_epoch.fetch_add(1, Ordering::AcqRel) + 1;
        drop(self.gate.take_partials());
        let stream = Arc::clone(&self.gate.stream);
        let call: Call = Box::new(move |engine| {
            if let Err(e) = stop(engine) {
                eprintln!("asr-adapter: 停止処理が失敗: {e}");
            }
            // 止めている間に出たイベントは古い番号のまま。ここから新しい番号。
            stream.fetch_max(next, Ordering::AcqRel);
        });
        self.commands
            .send(Command::Call(call))
            .map_err(|_| AsrError::Stopped)?;
        Ok(epoch)
    }

    pub fn set_partials(&self, cadence: PartialCadence) -> Result<()> {
        self.call(move |engine| engine.set_partials(&cadence))
    }

    /// Partial を計算するかを切り替える。待たない（準備中なら準備が済んでから、認識中ならすぐ効く）。
    pub fn post_partials(&self, enabled: bool) {
        let cadence = PartialCadence {
            emit_partials: Some(enabled),
            ..PartialCadence::default()
        };
        let call: Call = Box::new(move |engine| {
            if let Err(e) = engine.set_partials(&cadence) {
                eprintln!("asr-adapter: 途中結果の切り替えが失敗: {e}");
            }
        });
        // 止まったエンジンには伝えなくてよい（次のエンジンに伝え直す）。
        let _ = self.commands.send(Command::Call(call));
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
        let event_stats = self
            .pump
            .as_ref()
            .map_or_else(Default::default, EventPump::stats);
        FeedStats {
            queued_samples: c.queued.load(Ordering::Acquire),
            queued_frames: c.queued_frames.load(Ordering::Acquire),
            pushed_samples: c.pushed.load(Ordering::Acquire),
            push_calls: c.calls.load(Ordering::Acquire),
            push_total: Duration::from_nanos(c.total_ns.load(Ordering::Acquire)),
            push_max: Duration::from_nanos(c.max_ns.load(Ordering::Acquire)),
            push_stalls: c.stalls.load(Ordering::Acquire),
            engine_pending_sec: f64::from_bits(c.pending_bits.load(Ordering::Acquire)),
            skipped_samples: c.skipped.load(Ordering::Acquire),
            failed_samples: c.failed.load(Ordering::Acquire),
            events_pending: event_stats.pending,
            events_pending_peak: event_stats.peak_pending,
            events_oldest_pending_age: event_stats.oldest_pending_age,
            events_accepted: event_stats.accepted,
            events_completed: event_stats.completed,
            events_handler_panics: event_stats.handler_panics,
            events_pending_payload_bytes: event_stats.pending_payload_bytes,
            events_peak_pending_payload_bytes: event_stats.peak_pending_payload_bytes,
            events_blocked_posts: event_stats.blocked_posts,
            events_blocked_time: event_stats.blocked_time,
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

    /// 停止の手順（GPT-ROBUST-002）: ① 配送の上限待ちを解く（エンジンスレッドが `post` で
    /// 待ったままにならない。Final は捨てずに受理）② エンジンスレッドに終了を頼んで join
    /// （ネイティブ側のキュー済み Final もここで受理される）③ 締め切って配送し終えるのを待つ。
    /// ③ は [`SHUTDOWN_DRAIN_LIMIT`] までで、超えたら配送スレッドを切り離す（捨てない）。
    /// 2 回目以降は何もしない。
    fn stop(&mut self, discard: bool) {
        if self.worker.is_none() && self.pump.is_none() {
            return;
        }
        if discard {
            let next = self.gate.stream.load(Ordering::Acquire) + 1;
            self.gate.accepted_from.fetch_max(next, Ordering::AcqRel);
            self.cancel_epoch.fetch_add(1, Ordering::AcqRel);
        }
        if let Some(pump) = &self.pump {
            pump.begin_shutdown();
        }
        let _ = self.commands.send(Command::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
        if let Some(pump) = self.pump.take()
            && !pump.close_within(SHUTDOWN_DRAIN_LIMIT)
        {
            eprintln!(
                "asr-adapter: 終了時の配送が {} 秒で終わらないので配送スレッドを切り離しました（イベントは捨てていません）",
                SHUTDOWN_DRAIN_LIMIT.as_secs()
            );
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
    /// buffer のチャンネル数（インターリーブ）。
    buffer_channels: u16,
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
                Command::Pcm {
                    epoch,
                    channels,
                    samples,
                } => {
                    self.accept(&mut engine, epoch, channels, samples);
                    // 続けて届いている PCM はまとめる（遅れているときほど大きく）。
                    let mut pending = None;
                    while self.buffer.len()
                        < self.feed.max_push_samples * usize::from(self.buffer_channels.max(1))
                    {
                        match self.receiver.try_recv() {
                            Ok(Command::Pcm {
                                epoch,
                                channels,
                                samples,
                            }) => self.accept(&mut engine, epoch, channels, samples),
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
    /// チャンネル数が変わるなら、溜めた分を先に渡してから切り替える。
    fn accept(&mut self, engine: &mut Engine, epoch: u64, channels: u16, samples: Vec<f32>) {
        self.drop_stale();
        if epoch < self.buffer_epoch {
            self.counters
                .queued
                .fetch_sub(samples.len() as u64, Ordering::AcqRel);
            self.counters.queued_frames.fetch_sub(
                (samples.len() / usize::from(channels.max(1))) as u64,
                Ordering::AcqRel,
            );
            return;
        }
        if channels != self.buffer_channels {
            self.push(engine, true);
            self.buffer_channels = channels;
        }
        if self.buffer.is_empty() {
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
            self.counters.queued_frames.fetch_sub(
                (self.buffer.len() / usize::from(self.buffer_channels.max(1))) as u64,
                Ordering::AcqRel,
            );
            self.buffer.clear();
            self.buffer_epoch = current;
        }
    }

    /// 操作の前に溜めた音声を全部渡す（flush が直前の音声を含むように）。false なら終了。
    fn control(&mut self, engine: &mut Engine, command: Command) -> bool {
        match command {
            Command::Pcm {
                epoch,
                channels,
                samples,
            } => {
                self.accept(engine, epoch, channels, samples);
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
        // 上限・下限はチャンネルあたりのサンプル数。切る位置はフレームの境目にそろえる。
        let channels = usize::from(self.buffer_channels.max(1));
        let max = self.feed.max_push_samples.max(1) * channels;
        let min = self.feed.min_push_samples.max(1) * channels;
        let mut start = 0;
        while self.buffer.len() - start >= min || (all && start < self.buffer.len()) {
            let end = (start + max).min(self.buffer.len());
            let began = Instant::now();
            let result = if channels == 1 {
                engine.push(&self.buffer[start..end])
            } else {
                engine.push_interleaved(&self.buffer[start..end], self.buffer_channels)
            };
            self.record(began.elapsed(), end - start, (end - start) / channels);
            if let Err(e) = result {
                let lost = ((end - start) / channels) as u64;
                self.counters.failed.fetch_add(lost, Ordering::AcqRel);
                self.poster.post(Item::InputLost(lost, e.to_string()));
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

    /// `samples` は渡した値の数（キューの予算）、`frames` は時間の長さ（チャンネルあたり）。
    fn record(&self, elapsed: Duration, samples: usize, frames: usize) {
        let c = &self.counters;
        let ns = elapsed.as_nanos() as u64;
        c.queued.fetch_sub(samples as u64, Ordering::AcqRel);
        c.queued_frames.fetch_sub(frames as u64, Ordering::AcqRel);
        c.pushed.fetch_add(frames as u64, Ordering::AcqRel);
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
            session: Mutex::default(),
            partial: Mutex::default(),
            relabels: Mutex::default(),
        }
    }

    /// エンジンの代わりに、届いた命令を試験で受け取る。
    fn engine_without_a_worker(max_queued: u64) -> (LiveEngine, Receiver<Command>) {
        let (commands, receiver) = mpsc::sync_channel(COMMAND_QUEUE_CAPACITY);
        let engine = LiveEngine {
            commands,
            worker: None,
            pump: None,
            gate: Arc::new(gate()),
            counters: Arc::new(Counters::default()),
            cancel_epoch: Arc::new(AtomicU64::new(0)),
            session_epoch: AtomicU64::new(0),
            stopped: Arc::new(AtomicBool::new(false)),
            max_queued,
            keeps_channels: false,
            input_mode: Arc::new(Mutex::new(InputMode {
                configured: "mix".into(),
                applied: "mix".into(),
                next: None,
                next_meeting: false,
                crosstalk_kept: false,
            })),
        };
        (engine, receiver)
    }

    /// 取り消しと行き違いに渡された音声を認識すると、捨てた区間を飛ばした先が「続き」になる。
    #[test]
    fn audio_fed_around_a_cancel_is_stale_until_the_next_session() {
        let (engine, receiver) = engine_without_a_worker(160);
        // 届いた音声が、今も有効な世代か（`Worker::accept` と同じ比べ方）。
        let fresh = || loop {
            if let Command::Pcm { epoch, .. } = receiver.recv().unwrap() {
                return epoch >= engine.cancel_epoch.load(Ordering::Acquire);
            }
        };
        engine.new_session().unwrap();
        engine.feed(&[0.0; 160]).unwrap();
        assert!(fresh());
        // 空きを待っている間に取り消され、取り消しで空いた所へ入る。
        thread::scope(|scope| {
            let waiting = scope.spawn(|| engine.feed(&[0.0; 160]));
            thread::sleep(Duration::from_millis(30));
            assert!(!waiting.is_finished(), "空きを待つ");
            engine.cancel().unwrap();
            engine.counters.queued.store(0, Ordering::Release);
            waiting.join().unwrap().unwrap();
        });
        assert!(!fresh());
        // 供給側が取り消しに気付く前に、もう 1 回渡す。
        engine.counters.queued.store(0, Ordering::Release);
        engine.feed(&[0.0; 160]).unwrap();
        assert!(!fresh());
        engine.counters.queued.store(0, Ordering::Release);
        engine.new_session_at(2.0).unwrap();
        engine.feed(&[0.0; 160]).unwrap();
        assert!(fresh());
    }

    #[test]
    fn engines_in_a_turn_load_one_after_another() {
        let turn = EngineTurn::default();
        let first = turn.join();
        let second = turn.join();
        let third = turn.clone().join();
        assert_eq!(
            first.wait(Duration::ZERO),
            Ok(Previous::Gone),
            "最初は待たない"
        );
        let waiting = thread::spawn(move || third.wait(Duration::from_secs(30)));
        drop(first);
        thread::sleep(Duration::from_millis(20));
        assert!(!waiting.is_finished(), "直前のエンジンを待つ");
        drop(second);
        assert_eq!(waiting.join().unwrap(), Ok(Previous::Gone));
        // 前がもう破棄されていれば、すぐに番が来る。
        assert_eq!(turn.join().wait(Duration::ZERO), Ok(Previous::Gone));
    }

    #[test]
    fn a_stuck_engine_is_passed_once_but_never_more_than_two_are_kept() {
        let limit = Duration::from_millis(30);
        let turn = EngineTurn::default();
        let stuck = turn.join();
        let second = turn.join();
        assert_eq!(second.wait(limit), Ok(Previous::Stuck));
        // 2 つ目も終わらない間は、3 つ目を読み込まない。
        let third = turn.join();
        assert!(matches!(third.wait(limit), Err(AsrError::Create(_))));
        drop(third);
        // 2 つ目が片付けば、終わらない 1 つ目を改めて待たずに読み込む。
        let fourth = turn.join();
        let waiting = thread::spawn(move || {
            let waited = fourth.wait(Duration::from_secs(30));
            (fourth, waited)
        });
        drop(second);
        let (fourth, waited) = waiting.join().unwrap();
        assert_eq!(waited, Ok(Previous::Gone));
        // 終わらなかったものも、後から終われば数から外れる。
        drop(stuck);
        let fifth = turn.join();
        assert_eq!(fifth.wait(limit), Ok(Previous::Stuck));
        drop((fourth, fifth));
        assert!(turn.0.lock().alive.is_empty());
    }

    /// 前の番が、終わらないエンジンを待ち切って読み込んでいる間に、後の番が先に時間切れにならない。
    #[test]
    fn waiting_restarts_when_the_line_moves() {
        let turn = EngineTurn::default();
        let _stuck = turn.join();
        let second = turn.join();
        let third = turn.join();
        let limit = Duration::from_millis(200);
        let waiting = thread::spawn(move || third.wait(limit));
        thread::sleep(Duration::from_millis(100));
        assert_eq!(second.wait(Duration::ZERO), Ok(Previous::Stuck));
        thread::sleep(Duration::from_millis(150));
        assert!(!waiting.is_finished(), "動きがあってから数え直す");
        drop(second);
        assert_eq!(waiting.join().unwrap(), Ok(Previous::Gone));
    }

    #[test]
    fn next_input_mode_lasts_one_session() {
        let mut mode = InputMode {
            configured: "auto".into(),
            applied: "auto".into(),
            next: None,
            next_meeting: false,
            crosstalk_kept: false,
        };
        let mut start = |next: Option<&str>| {
            mode.next = next.map(str::to_owned);
            let change = mode.take_change();
            if let Some(change) = &change {
                mode.applied.clone_from(change);
            }
            change
        };
        assert_eq!(start(None), None);
        assert_eq!(start(Some("separate")).as_deref(), Some("separate"));
        // 続けて同じ扱いなら替えない。指定が無ければ作成時の設定へ戻す。
        assert_eq!(start(Some("separate")), None);
        assert_eq!(start(None).as_deref(), Some("auto"));
        assert_eq!(start(None), None);
    }

    /// ROBUST-003: スレッドを作れないときは panic せずエラーを返し、渡した処理は走らない。
    /// 録音は 10 ms ずつ届く。長さの上限まで溜められないと、エンジンが忙しい間の音声を渡せない。
    #[test]
    fn command_queue_holds_the_whole_audio_budget_in_10ms_packets() {
        let packets = FeedPolicy::default().max_queued_samples / (SAMPLE_RATE / 100);
        assert!(COMMAND_QUEUE_CAPACITY > packets, "{packets}");
    }

    #[test]
    fn worker_spawn_failure_is_an_error_not_a_panic() {
        let ran = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&ran);
        FAIL_NEXT_WORKER_SPAWN.store(true, Ordering::Release);
        let error = spawn_worker(move || flag.store(true, Ordering::Release)).unwrap_err();
        assert!(
            matches!(error, AsrError::Create(ref m) if m.contains("スレッド")),
            "{error}"
        );
        assert!(!ran.load(Ordering::Acquire));
        // 注入は 1 回だけ。次は普通に起動する。
        let flag = Arc::clone(&ran);
        spawn_worker(move || flag.store(true, Ordering::Release))
            .unwrap()
            .join()
            .unwrap();
        assert!(ran.load(Ordering::Acquire));
    }

    /// ROBUST-003: 実ライブラリで、エンジンのスレッドを作れないときに `spawn` がエラーを返し、
    /// 作りかけの配送スレッドを止めて片付ける（ハンドラは呼ばれず、ハンドラの持ち物も解放される）。
    /// ライブラリが要るので既定では走らない（`ASR_LIB=... cargo test -p asr-adapter -- --ignored`）。
    #[test]
    #[ignore = "ASR ライブラリが要る"]
    fn spawn_failure_with_real_library_cleans_up_the_pump() {
        let library = crate::Library::load(std::path::Path::new(
            &std::env::var("ASR_LIB").expect("ASR_LIB を指定する"),
        ))
        .expect("ライブラリ");
        let owned = Arc::new(());
        let held = Arc::clone(&owned);
        FAIL_NEXT_WORKER_SPAWN.store(true, Ordering::Release);
        let result = LiveEngine::spawn(&library, LiveConfig::default(), move |_| {
            let _ = &held;
            panic!("配送されてはいけない");
        });
        assert!(matches!(result, Err(AsrError::Create(_))));
        // 配送スレッドが止まり、ハンドラ（held）が落ちている。
        assert_eq!(Arc::strong_count(&owned), 1);
    }

    /// GPT-ROBUST-003A: 配送スレッドを作れないときも panic せず `Create` で返る（実ライブラリ）。
    #[test]
    #[ignore = "ASR_LIB に実ライブラリのパスが要る"]
    fn pump_spawn_failure_with_real_library_is_an_error() {
        let library = crate::Library::load(std::path::Path::new(
            &std::env::var("ASR_LIB").expect("ASR_LIB を指定する"),
        ))
        .expect("ライブラリ");
        let owned = Arc::new(());
        let held = Arc::clone(&owned);
        events::pump::inject_spawn_failure_for_test();
        let result = LiveEngine::spawn(&library, LiveConfig::default(), move |_| {
            let _ = &held;
        });
        assert!(matches!(result, Err(AsrError::Create(_))));
        assert_eq!(Arc::strong_count(&owned), 1);
    }

    #[test]
    fn times_are_shifted_only_from_the_session_started_midway() {
        let gate = gate();
        gate.start_session(Session {
            from: 2,
            seconds: 60.0,
            meeting: false,
        });
        let timed = |stream| AsrEvent {
            t0: 0.5,
            t1: 2.0,
            speech_t0: 0.75,
            speech_t1: 1.75,
            char_times: vec![0.75, 1.25],
            ..event(stream, 1)
        };
        let old = gate.for_session(timed(1));
        assert_eq!(
            (old.t0, old.speech_t1),
            (0.5, 1.75),
            "前のセッションはずらさない"
        );
        let new = gate.for_session(timed(2));
        assert_eq!(
            (new.t0, new.t1, new.speech_t0, new.speech_t1),
            (60.5, 62.0, 60.75, 61.75)
        );
        assert_eq!(new.char_times, [60.75, 61.25]);
    }

    #[test]
    fn meeting_decides_the_microphone_speaker_of_its_own_session_only() {
        let gate = gate();
        gate.start_session(Session {
            from: 2,
            seconds: 0.0,
            meeting: true,
        });
        let speaker = |stream, channel, kind| {
            let event = AsrEvent {
                kind,
                channel,
                speaker: Some("spk_0".into()),
                speaker_name: Some("山田".into()),
                ..event(stream, 1)
            };
            let event = gate.for_session(event);
            (event.speaker.unwrap(), event.speaker_name.is_some())
        };
        let voice = ("spk_0".to_owned(), true);
        assert_eq!(
            speaker(2, 0, EventKind::Final),
            (MICROPHONE_SPEAKER.to_owned(), false)
        );
        assert_eq!(speaker(2, 1, EventKind::Final), voice);
        assert_eq!(speaker(2, 0, EventKind::Relabel), voice);
        assert_eq!(speaker(1, 0, EventKind::Final), voice);
    }

    #[test]
    fn partial_slot_keeps_only_the_latest_and_notifies_once() {
        let gate = gate();
        let taken =
            |gate: &Gate| -> Vec<u64> { gate.take_partials().iter().map(|e| e.seq).collect() };
        assert!(gate.put_partial(event(1, 1)));
        assert!(!gate.put_partial(event(1, 2)), "通知済みなら再通知しない");
        assert_eq!(taken(&gate), [2]);
        assert_eq!(taken(&gate), [0; 0]);
        assert!(gate.put_partial(event(1, 3)), "取り出した後は再び通知する");
    }

    #[test]
    fn partials_of_simultaneous_channels_do_not_replace_each_other() {
        let gate = gate();
        let on = |channel, seq| AsrEvent {
            channel,
            ..event(1, seq)
        };
        assert!(gate.put_partial(on(1, 1)));
        assert!(!gate.put_partial(on(0, 2)));
        assert!(!gate.put_partial(on(1, 3)));
        let taken: Vec<(i32, u64)> = gate
            .take_partials()
            .iter()
            .map(|e| (e.channel, e.seq))
            .collect();
        assert_eq!(taken, [(0, 2), (1, 3)]);
    }

    /// 付け直しは毎回全区間が届く。変わった区間と、そのまとまりの最後だけを配る。
    #[test]
    fn unchanged_relabels_are_not_delivered() {
        let gate = gate();
        // (番号, 新しい話者) の 3 区間のまとまり。確定のときの話者はすべて spk_0。
        let batch = |stream: u64, speakers: [&str; 3]| -> Vec<i32> {
            (0i32..3)
                .zip(speakers)
                .filter(|(index, speaker)| {
                    gate.relabel_changed(&AsrEvent {
                        kind: EventKind::Relabel,
                        t0: f64::from(*index),
                        t1: f64::from(*index) + 0.9,
                        speaker: Some((*speaker).to_owned()),
                        other_speaker: Some("spk_0".into()),
                        turn_index: *index,
                        speaker_count: 3,
                        ..event(stream, 1)
                    })
                })
                .map(|(index, _)| index)
                .collect()
        };
        assert_eq!(batch(1, ["spk_0", "spk_0", "spk_0"]), [0; 0]);
        assert_eq!(batch(1, ["spk_1", "spk_0", "spk_0"]), [0, 2]);
        assert_eq!(batch(1, ["spk_1", "spk_0", "spk_0"]), [0; 0], "前と同じ");
        assert_eq!(batch(1, ["spk_0", "spk_0", "spk_1"]), [0, 2], "元へ戻る");
        assert_eq!(batch(2, ["spk_0", "spk_0", "spk_0"]), [0; 0], "別の会議");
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
        )
        .unwrap();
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
    fn queued_duration_uses_frames_not_interleaved_sample_count() {
        let stats = FeedStats {
            queued_samples: 48_000,
            queued_frames: 8_000,
            ..FeedStats::default()
        };
        assert_eq!(stats.queued_sec(), 0.5);
    }

    #[test]
    fn default_feed_policy_batches_40ms_and_caps_one_second() {
        let policy = FeedPolicy::default();
        assert_eq!(policy.min_push_samples, 640);
        assert_eq!(policy.max_push_samples, 16_000);
    }
}
