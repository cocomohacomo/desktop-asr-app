//! コアアクター: [`Core`] を専用スレッドで動かす（単一書込者, §6.1）。
//!
//! 副作用（音声ファイルの読み込み、認識器への供給、Job の終了待ち）はアクターが受け持ち、
//! 状態の変更は必ず `Core` のメソッドで行う。認識器からのイベントもアクターのスレッドへ
//! メッセージとして送られ、コマンドと同じ順序付きの経路で反映される。

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use asr_adapter::{Delivery, FeedStats};
use audio::{PlayRange, Player, PlayerReport, Recorder, RecorderEvent, Source};
use contract::{Command, CommandResult, CoreEvent, PlaybackMode, RejectCode, StreamEvent};
use domain::JobId;

use crate::core::Core;
use crate::playback::{PlaybackAction, position_event};
use crate::recognition::{
    AudioTrack, EngineAvailability, RecognitionInput, Recognizer, StartedJob,
};
use crate::voiceprint::{VoiceprintDone, VoiceprintOp, VoiceprintService};

const MAX_RECORDS_PER_TURN: usize = 128;
/// The UI must not be held indefinitely by a native audio/recognizer worker during exit.
const SHUTDOWN_WAIT_TIMEOUT: Duration = Duration::from_secs(30);
/// 終了の処理の中で依存スレッド（認識の供給・録音の停止・保存）を待つ上限（S1-001 / S2-001）。
/// 呼び出し側の上限（`SHUTDOWN_WAIT_TIMEOUT`）より短くし、残りの時間で最終の記録を書く。
const SHUTDOWN_JOIN_BUDGET: Duration = Duration::from_secs(20);

/// 試験だけが終了の期限を縮める（子プロセスの試験で、期限切れの経路を数十秒待たずに通す）。
/// 0 は既定値。比は本番と同じ（呼び出し側の上限が依存スレッドの待ちより長い）。
#[cfg(test)]
static SHUTDOWN_SCALE_MS: AtomicU64 = AtomicU64::new(0);

/// 呼び出し側の上限（`SHUTDOWN_WAIT_TIMEOUT`）。
fn shutdown_wait_timeout() -> Duration {
    #[cfg(test)]
    if let ms @ 1.. = SHUTDOWN_SCALE_MS.load(Ordering::Relaxed) {
        return Duration::from_millis(ms * 3 / 2);
    }
    SHUTDOWN_WAIT_TIMEOUT
}

/// 終了の処理の中で依存スレッドを待つ上限（`SHUTDOWN_JOIN_BUDGET`）。
fn shutdown_join_budget() -> Duration {
    #[cfg(test)]
    if let ms @ 1.. = SHUTDOWN_SCALE_MS.load(Ordering::Relaxed) {
        return Duration::from_millis(ms);
    }
    SHUTDOWN_JOIN_BUDGET
}

mod app_db;
#[cfg(test)]
mod asr_recovery_kill_tests;
mod audio_export;
mod batch;
mod edit_journal;
mod engine;
#[cfg(test)]
mod hung_shutdown_tests;
mod level_test;
mod maintenance;
mod project_io;
mod recent;
mod recording;
#[cfg(test)]
mod restart_recovery_tests;
mod voiceprints;

pub use engine::EngineFactory;

/// イベントの受け取り口。`false` を返すと購読を終える（ウィンドウが閉じた等）。
/// panic した受け取り口も購読から外す。
pub type EventSink = Box<dyn FnMut(&CoreEvent) -> bool + Send>;

/// 高頻度ストリーム（再生位置・録音の境界）の受け取り口。`false` で購読を終える。
pub type StreamSink = Box<dyn FnMut(&StreamEvent) -> bool + Send>;

/// 取り込む音声ファイルを開く。
pub trait AudioLoader: Send + Sync {
    fn load(&self, path: &str) -> Result<AudioTrack, String>;
}

/// 録音の音源（マイク）を開く。
pub trait Microphone: Send + Sync {
    /// OS の既定の入力デバイスを開く。
    fn open(&self) -> Result<Box<dyn Source>, String>;

    /// 指定の入力デバイス（無しは既定）を開く（UX-06）。
    fn open_device(&self, device_id: Option<&str>) -> Result<Box<dyn Source>, String> {
        match device_id {
            None => self.open(),
            Some(_) => Err("この環境では入力デバイスを選べません。".into()),
        }
    }

    /// 使える入力デバイスの一覧（UX-06）。
    fn devices(&self) -> Result<Vec<audio::InputDevice>, String> {
        Ok(Vec::new())
    }
}

/// 音声ファイルを開く標準の読み込み（形式だけを調べ、中身は必要なときに少しずつ読む）。
#[derive(Debug, Default, Clone, Copy)]
pub struct FileLoader;

impl AudioLoader for FileLoader {
    fn load(&self, path: &str) -> Result<AudioTrack, String> {
        AudioTrack::open(path).map_err(|e| format!("音声を読み込めません: {e}"))
    }
}

/// アクターが使う外部の部品。無いものは該当コマンドを `FeatureUnavailable` で拒否する。
#[derive(Default)]
pub struct Services {
    pub recognizer: Option<Arc<dyn Recognizer>>,
    pub loader: Option<Arc<dyn AudioLoader>>,
    pub microphone: Option<Arc<dyn Microphone>>,
    /// 録音ジャーナルの置き場所（無ければ一時ディレクトリ）。
    pub recording_dir: Option<PathBuf>,
    /// 録音先に書けないときの退避先（無ければ OS の一時フォルダの `desktop-asr-emergency`）。
    pub emergency_dir: Option<PathBuf>,
    /// 再生器（報告は [`CoreHandle::playback_sink`] へ送るように作る）。
    pub player: Option<Player>,
    /// 声紋ストア（使えなければ理由）。
    pub voiceprints: VoiceprintService,
    /// アプリ管理領域（バックアップ・保存の目印）。無ければバックアップと一時ファイルの回収は使えない。
    pub data_dir: Option<PathBuf>,
    /// 自動バックアップの時期を確かめる間隔（既定 1 分。テスト用）。
    pub backup_tick: Option<Duration>,
    /// 未保存の編集を記録する間隔（既定 5 秒。テスト用）。
    pub journal_tick: Option<Duration>,
    /// 認識器を作る部品。あればアクターが ASR 設定どおりに作り、設定が変わると作り直す
    /// （`recognizer` は使わない）。
    pub engines: Option<Arc<dyn EngineFactory>>,
    /// アプリ管理 DB のバックアップの暗号化（無ければ DB のバックアップは作らない）。
    pub sealer: Option<Arc<dyn crate::db_backup::Sealer>>,
}

impl std::fmt::Debug for Services {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Services")
            .field("recognizer", &self.recognizer.is_some())
            .field("loader", &self.loader.is_some())
            .field("microphone", &self.microphone.is_some())
            .field("recording_dir", &self.recording_dir)
            .field("emergency_dir", &self.emergency_dir)
            .field("player", &self.player.is_some())
            .field("voiceprints", &self.voiceprints)
            .field("data_dir", &self.data_dir)
            .field("engines", &self.engines.is_some())
            .field("sealer", &self.sealer.is_some())
            .finish_non_exhaustive()
    }
}

/// 録音中に認識へ渡せなかった区間（録音のフレーム位置）。
pub(super) type LostRanges = Arc<Mutex<Vec<(u64, u64)>>>;

/// 保存スレッドの結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SavePurpose {
    Ordinary,
    RecognitionStart(u64),
    RecognitionTerminal(u64),
    RecoveryBoundary(u64),
    RecoveryFinal(u64),
}

struct SaveDone {
    save_id: u64,
    result: Result<vdoc::SaveOutcome, vdoc::VdocError>,
    cached: Option<Result<audio::AudioSource, String>>,
    purpose: SavePurpose,
}

struct PendingJournalRecovery {
    token: u64,
    project_id: String,
    plan: crate::project::JournalRecoveryPlan,
    boundary_save: bool,
}

fn restart_recovery_notice(code: &str, message: String) -> CoreEvent {
    CoreEvent::Notice {
        level: contract::NoticeLevel::Warning,
        code: code.into(),
        message,
    }
}

fn restart_recovery_completed(code: &str, message: String) -> CoreEvent {
    CoreEvent::Notice {
        level: contract::NoticeLevel::Info,
        code: code.into(),
        message,
    }
}

/// 1 回の [`Message::AsrWake`] で反映する ASR 配送の上限（GPT-REV-002）。
const ASR_WAKE_MAX_ITEMS: usize = 256;
/// 1 回の [`Message::AsrWake`] で反映に使う時間の目安。
const ASR_WAKE_MAX_TIME: Duration = Duration::from_millis(20);

/// 起動の準備でできたもの（[`CoreHandle::prepare`]）。
pub struct Prepared {
    pub core: Core,
    pub services: Services,
    pub engine: EngineAvailability,
}

impl std::fmt::Debug for Prepared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Prepared").finish_non_exhaustive()
    }
}

enum Message {
    Execute(Command, Sender<CommandResult>),
    #[cfg(test)]
    TestArmFault(&'static str, usize, Sender<()>),
    Subscribe(u64, EventSink, Sender<bool>),
    Unsubscribe(u64, Sender<()>),
    SubscribeStream(u64, StreamSink, Sender<bool>),
    UnsubscribeStream(u64, Sender<()>),
    Playback(PlayerReport),
    Attach(Box<Services>, EngineAvailability),
    /// 起動の準備（[`CoreHandle::prepare`]）。最初に処理し、後の操作は終わるまで待つ。
    Prepare(Box<dyn FnOnce() -> Prepared + Send>),
    /// 認識器の報告（アクターが作った認識器なら世代つき）。
    /// ASR のレーン（[`AsrLane`]）に配送がある（未処理の知らせは常に高々 1 件）。
    AsrWake,
    /// ホットワードの反映の結果（ホットワードの版つき）。
    Hotwords(u64, Result<Vec<String>, String>),
    Recording(Box<RecorderEvent>),
    /// 録音の末尾の書き足しの結果（書けたか）。
    TailRetried(audio::UnsavedTail, bool),
    JobFinished(JobId, Option<String>),
    /// 認識の後にライブラリが報告した入力の扱い（A3）。
    InputModeUsed(Option<String>),
    /// 認識に渡した音声ファイルに、壊れて読めない所があった。
    AudioDamaged(crate::feeding::Damage),
    /// 入力レベル（チャンネル別の dBFS）。録音中と確認中に届く。
    InputLevel(Vec<f32>),
    /// 入力レベルの確認が自分で終わった（理由つきなら失敗）。
    LevelTestEnded(Option<String>),
    /// 認識器が異常終了した（その世代）。次に使う前に作り直す。
    EnginePanicked(u64),
    Voiceprint(Box<VoiceprintDone>),
    /// プロジェクト横断の検索の結果（語と結果）。
    ProjectSearch(Box<(String, Vec<contract::ProjectSearchResult>)>),
    /// 保存スレッドの結果。
    /// 保存の結果と、音声の手元の写し（作れなければその理由）。
    Saved(Box<SaveDone>),
    /// 別スレッドで読み込んだ .vdoc（応答はここで返す）。
    Opened(Box<project_io::OpenDone>),
    /// Read-only startup inspection of project-owned ASR journals.
    AsrRecoveryInspection(String, u64, Vec<CoreEvent>),
    /// Continue a bounded restart-recovery replay batch on the actor thread.
    ContinueRecovery(u64),
    /// 音声の書き出しスレッドの結果（W1-2）。
    AudioExported(Box<audio_export::AudioExportDone>),
    /// バックアップのスレッドの結果。
    BackedUp(Box<Result<vdoc::BackupOutcome, vdoc::VdocError>>),
    /// アプリ管理 DB のバックアップのスレッドの結果（利用者の指示なら `true`）。
    AppDbBackedUp(Box<Result<crate::db_backup::DbBackupInfo, String>>, bool),
    /// 自動バックアップの時期を確かめる合図。
    Tick,
    /// 起動時に見つけた残った一時ファイル。
    Leftovers(Vec<crate::backup::Leftover>),
    /// 起動時に調べた、残っていた録音。
    Recoveries(Vec<crate::recovery::Recovery>),
    /// 起動時に調べた、残っていた未保存の編集。
    EditRecoveries(Vec<crate::edit_journal::EditRecovery>),
    /// 未保存の編集を記録する合図。
    JournalTick,
    /// 編集の記録を書き終えた（鍵・場所・結果）。
    EditJournaled((domain::Id16, u64), PathBuf, Result<(), String>),
    /// バッチの Job の進捗。
    BatchProgress(crate::batch::BatchProgress),
    /// バッチの Job のスレッドが終わった（Job ID）。
    BatchDone(String),
    /// 波形の作成スレッドの知らせ（世代つき）。
    Shutdown,
}

impl Message {
    /// ASR の配送と順序の関係がある知らせ（認識・録音のスレッドが配送の後に送る）。
    /// これを処理する前にレーンを全部反映する。利用者の操作・表示の更新・計時は関係しない。
    fn follows_asr_deliveries(&self) -> bool {
        matches!(
            self,
            Message::JobFinished(..)
                | Message::InputModeUsed(_)
                | Message::AudioDamaged(_)
                | Message::EnginePanicked(_)
                | Message::Recording(_)
                | Message::Attach(..)
                | Message::Prepare(_)
                | Message::Shutdown
        )
    }
}

/// Actor mailbox の ASR 配送を end-to-end で計測するスナップショット。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AsrMailboxStats {
    pub accepted: u64,
    pub applied: u64,
    pub stale_rejected: u64,
    pub send_failures: u64,
    pub pending: u64,
    pub peak_pending: u64,
    pub queued_payload_bytes: u64,
    pub peak_queued_payload_bytes: u64,
    pub partial_accepted: u64,
    pub semantic_accepted: u64,
    pub control_accepted: u64,
    pub oldest_pending_age: Duration,
    /// レーンが溢れて本文を手放し、受領番号だけ残した semantic イベント（GPT-MEM-002A）。
    pub spilled: u64,
    /// 手放した本文をジャーナルから読み戻して反映した件数。
    pub replayed: u64,
    /// 後の Partial に置き換えた・溢れて捨てた Partial（Partial は最新だけが意味を持つ）。
    pub partial_coalesced: u64,
    /// 本文を持ったまま待っている件数とバイト数（上限 [`AsrLaneLimits`] の対象）。
    pub resident: u64,
    pub resident_payload_bytes: u64,
    /// 本文を手放して受領番号の範囲で待っている件数（GPT-REV-001）。
    pub spilled_waiting: u64,
    /// レーンの要素の数（本文を持つ配送 + 受領番号の範囲）。待っている件数ではなく、
    /// レーンが持つ管理情報の大きさ。溢れている間も Final の件数に比例して増えない。
    pub lane_entries: u64,
}

/// `EventPump` と Actor mailbox をまたぐ保守的な ASR 滞留スナップショット。
///
/// `pending_upper_bound` は両層の pending の和。単一配送スレッドから Actor への
/// handoff 中は同じ1件が両層に計上されるため、最大1件だけ過大になる。
/// payload bytes は各層の概算値の和であり、allocator 実使用量ではない。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct AsrPipelineStats {
    pub actor: AsrMailboxStats,
    pub upstream: Option<FeedStats>,
    pub pending_upper_bound: u64,
    pub pending_payload_bytes_estimate: u64,
    pub oldest_pending_age: Duration,
}

fn combine_asr_pipeline_stats(
    actor: AsrMailboxStats,
    upstream: Option<FeedStats>,
) -> AsrPipelineStats {
    let upstream_pending = upstream.map_or(0, |stats| stats.events_pending);
    let upstream_bytes = upstream.map_or(0, |stats| stats.events_pending_payload_bytes);
    let upstream_age = upstream.map_or(Duration::ZERO, |stats| stats.events_oldest_pending_age);
    AsrPipelineStats {
        actor,
        upstream,
        pending_upper_bound: actor.pending.saturating_add(upstream_pending),
        pending_payload_bytes_estimate: actor.queued_payload_bytes.saturating_add(upstream_bytes),
        oldest_pending_age: actor.oldest_pending_age.max(upstream_age),
    }
}

/// Actor 側の ASR の受け口の上限（GPT-MEM-002A）。本文を持ったまま待つ件数とバイト数。
/// バイト数は [`delivery_payload_bytes`] の概算（容量と構造体の大きさ。RSS そのものではない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AsrLaneLimits {
    pub max_resident: u64,
    pub max_resident_bytes: u64,
}

impl Default for AsrLaneLimits {
    fn default() -> Self {
        Self {
            max_resident: 1024,
            max_resident_bytes: 8 * 1024 * 1024,
        }
    }
}

/// Actor へ渡す ASR 配送の受け口（GPT-MEM-002A）。
///
/// 以前は配送ごとに Actor の無制限の mpsc へ本文ごと積んでいたので、Actor が遅いと
/// `EventPump` の上限を抜けた分が Actor 側に溜まり続けた。今は:
/// - 配送はこのレーン（順序つき）に積み、Actor の mpsc には知らせ（[`Message::AsrWake`]）を
///   高々 1 件だけ置く。知らせはレーンのロック下で送るので、配送より後に送られた
///   メッセージ（`JobFinished` など）が配送より先に処理されることはない。
/// - 本文を持ったまま待つのは [`AsrLaneLimits`] まで。超えた semantic イベントのうち
///   耐久ジャーナルに書き済み（受領番号がある）ものは本文を手放し、Actor が反映するときに
///   ジャーナルから読み戻す（Final を失わず、順序も変えない）。
/// - 手放したイベントは 1 件ずつ並べず、同じジャーナルの連続した受領番号を 1 つの範囲
///   （[`SpilledRun`]）にまとめる（GPT-REV-001）。ジャーナルは追記の順に番号を振るので、
///   溢れている間に届く Final は 1 つの範囲に収まる。範囲が分かれるのは、間に本文を持つ配送
///   （ジャーナルの無い経路・制御の知らせ）やエンジンの世代の変わり目が入ったときだけなので、
///   レーンの要素の数は本文を持つ配送の数 + 世代の数で抑えられる。
/// - Partial は直前の Partial（同じチャンネル）を置き換え、溢れているときは捨てる（明示的な間引き）。
/// - 投入側（`EventPump` の配送スレッド）は待たない。Actor が `EventPump` の排出を待つ間も
///   デッドロックしない。
/// - 上限を超えて本文を持つのは、ジャーナルの無い経路（再認識・制御の知らせ）だけ。
///   これらは Job の長さで有限。
#[derive(Default)]
struct AsrLane {
    limits: AsrLaneLimits,
    items: std::collections::VecDeque<LaneItem>,
    /// Actor の mpsc に知らせがある、または Actor が取り出し中。
    wake_pending: bool,
    /// Actor が終わった（以後は受け付けない）。
    closed: bool,
    resident: u64,
    resident_bytes: u64,
    /// 範囲で待っているイベントの数。
    spilled_waiting: u64,
}

enum LaneItem {
    /// 本文を持ったまま待つ配送。
    Resident(QueuedAsr),
    /// 本文を手放した、同じジャーナルの連続したイベント。
    Spilled(SpilledRun),
}

/// 本文を手放した semantic イベントの範囲（`first.sequence..=last`）。
struct SpilledRun {
    generation: Option<u64>,
    /// 次に反映するイベントの受領番号。
    first: engine::JournalReceipt,
    last: u64,
    /// 範囲の先頭のイベントを受け付けた時刻（滞留時間の計測）。
    since: Instant,
}

impl SpilledRun {
    /// 続きの番号なら範囲を伸ばす。
    fn extend(&mut self, generation: Option<u64>, receipt: &engine::JournalReceipt) -> bool {
        let follows = self.generation == generation
            && self.first.journal_id == receipt.journal_id
            && self.first.job == receipt.job
            && self.first.generation == receipt.generation
            && self.last.checked_add(1) == Some(receipt.sequence);
        if follows {
            self.last = receipt.sequence;
        }
        follows
    }
}

#[derive(Default)]
struct AsrMailboxMetrics {
    lane: Mutex<AsrLane>,
    spilled: AtomicU64,
    replayed: AtomicU64,
    partial_coalesced: AtomicU64,
    next_id: AtomicU64,
    accepted: AtomicU64,
    applied: AtomicU64,
    stale_rejected: AtomicU64,
    send_failures: AtomicU64,
    pending: AtomicU64,
    peak_pending: AtomicU64,
    queued_payload_bytes: AtomicU64,
    peak_queued_payload_bytes: AtomicU64,
    partial_accepted: AtomicU64,
    semantic_accepted: AtomicU64,
    control_accepted: AtomicU64,
    enqueued: Mutex<std::collections::HashMap<u64, (Instant, u64)>>,
}

impl AsrMailboxMetrics {
    #[cfg(test)]
    fn with_limits(limits: AsrLaneLimits) -> Self {
        let metrics = Self::default();
        metrics
            .lane
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .limits = limits;
        metrics
    }

    fn lane(&self) -> std::sync::MutexGuard<'_, AsrLane> {
        self.lane.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// レーンの先頭を取り出す（範囲なら先頭の 1 件）。空なら知らせの印を下ろして `None`
    /// （同じロック下なので、その後の配送は新しい知らせを送る）。
    fn take_next(self: &Arc<Self>) -> Option<QueuedAsr> {
        let mut lane = self.lane();
        let Some(front) = lane.items.front_mut() else {
            lane.wake_pending = false;
            return None;
        };
        let queued = match front {
            LaneItem::Spilled(run) => {
                let queued =
                    QueuedAsr::from_spilled(run.generation, run.first.clone(), Arc::clone(self));
                if run.first.sequence == run.last {
                    lane.items.pop_front();
                } else {
                    run.first.sequence += 1;
                }
                lane.spilled_waiting -= 1;
                return Some(queued);
            }
            LaneItem::Resident(_) => {
                let Some(LaneItem::Resident(queued)) = lane.items.pop_front() else {
                    unreachable!("先頭は本文を持つ配送")
                };
                queued
            }
        };
        lane.resident -= 1;
        lane.resident_bytes -= queued.bytes;
        Some(queued)
    }

    /// 区切って反映した後: 残りがあれば `true`（知らせの印は立てたまま、呼び出し側が送り直す）。
    /// 空なら印を下ろす（同じロック下で確かめるので、この後の配送は新しい知らせを送る）。
    fn continue_wake(&self) -> bool {
        let mut lane = self.lane();
        if lane.items.is_empty() {
            lane.wake_pending = false;
            false
        } else {
            true
        }
    }

    /// Actor が終わった: 以後は受け付けず、残りは送れなかったものとして数える。
    fn close_lane(self: &Arc<Self>) {
        let items: Vec<LaneItem> = {
            let mut lane = self.lane();
            lane.closed = true;
            lane.wake_pending = false;
            lane.resident = 0;
            lane.resident_bytes = 0;
            lane.spilled_waiting = 0;
            lane.items.drain(..).collect()
        };
        for item in items {
            match item {
                LaneItem::Resident(mut queued) => queued.mark_send_failed(),
                LaneItem::Spilled(run) => {
                    let mut receipt = run.first.clone();
                    for sequence in run.first.sequence..=run.last {
                        receipt.sequence = sequence;
                        QueuedAsr::from_spilled(run.generation, receipt.clone(), Arc::clone(self))
                            .mark_send_failed();
                    }
                }
            }
        }
    }

    fn snapshot(&self) -> AsrMailboxStats {
        let (resident, resident_payload_bytes, spilled_waiting, lane_entries, spilled_since) = {
            let lane = self.lane();
            let spilled_since = lane
                .items
                .iter()
                .filter_map(|item| match item {
                    LaneItem::Spilled(run) => Some(run.since),
                    LaneItem::Resident(_) => None,
                })
                .min();
            (
                lane.resident,
                lane.resident_bytes,
                lane.spilled_waiting,
                lane.items.len() as u64,
                spilled_since,
            )
        };
        let enqueued = self.enqueued.lock().unwrap_or_else(PoisonError::into_inner);
        AsrMailboxStats {
            accepted: self.accepted.load(Ordering::Acquire),
            applied: self.applied.load(Ordering::Acquire),
            stale_rejected: self.stale_rejected.load(Ordering::Acquire),
            send_failures: self.send_failures.load(Ordering::Acquire),
            pending: self.pending.load(Ordering::Acquire),
            peak_pending: self.peak_pending.load(Ordering::Acquire),
            queued_payload_bytes: self.queued_payload_bytes.load(Ordering::Acquire),
            peak_queued_payload_bytes: self.peak_queued_payload_bytes.load(Ordering::Acquire),
            partial_accepted: self.partial_accepted.load(Ordering::Acquire),
            semantic_accepted: self.semantic_accepted.load(Ordering::Acquire),
            control_accepted: self.control_accepted.load(Ordering::Acquire),
            spilled: self.spilled.load(Ordering::Acquire),
            replayed: self.replayed.load(Ordering::Acquire),
            partial_coalesced: self.partial_coalesced.load(Ordering::Acquire),
            resident,
            resident_payload_bytes,
            spilled_waiting,
            lane_entries,
            oldest_pending_age: enqueued
                .values()
                .map(|(at, _)| at.elapsed())
                .chain(spilled_since.map(|since| since.elapsed()))
                .max()
                .unwrap_or_default(),
        }
    }
}

struct QueuedAsr {
    generation: Option<u64>,
    journal_receipt: Option<engine::JournalReceipt>,
    /// `None` なら本文を手放した（ジャーナルから読み戻す, [`AsrLane`]）か、反映のため取り出した。
    delivery: Option<Box<Delivery>>,
    /// 本文の概算バイト数。
    bytes: u64,
    id: u64,
    metrics: Arc<AsrMailboxMetrics>,
    applied: bool,
    /// 範囲（[`SpilledRun`]）から取り出した semantic イベント。滞留の計上は `enqueued` の表に無く、
    /// `pending` だけを持つ。
    spilled: bool,
}

impl QueuedAsr {
    fn new(
        generation: Option<u64>,
        delivery: Delivery,
        journal_receipt: Option<engine::JournalReceipt>,
        metrics: Arc<AsrMailboxMetrics>,
    ) -> Self {
        let bytes = delivery_payload_bytes(&delivery);
        let id = metrics.next_id.fetch_add(1, Ordering::AcqRel) + 1;
        let pending = metrics.pending.fetch_add(1, Ordering::AcqRel) + 1;
        metrics.peak_pending.fetch_max(pending, Ordering::AcqRel);
        let queued_bytes = metrics
            .queued_payload_bytes
            .fetch_add(bytes, Ordering::AcqRel)
            + bytes;
        metrics
            .peak_queued_payload_bytes
            .fetch_max(queued_bytes, Ordering::AcqRel);
        metrics.accepted.fetch_add(1, Ordering::AcqRel);
        match &delivery {
            Delivery::Partial(_) => {
                metrics.partial_accepted.fetch_add(1, Ordering::AcqRel);
            }
            Delivery::Event(_) => {
                metrics.semantic_accepted.fetch_add(1, Ordering::AcqRel);
            }
            _ => {
                metrics.control_accepted.fetch_add(1, Ordering::AcqRel);
            }
        }
        metrics
            .enqueued
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id, (Instant::now(), bytes));
        Self {
            generation,
            journal_receipt,
            delivery: Some(Box::new(delivery)),
            bytes,
            id,
            metrics,
            applied: false,
            spilled: false,
        }
    }

    /// 受け付けた semantic イベントの本文を手放して範囲に入れるときの計上（[`SpilledRun`]）。
    /// 表（`enqueued`）には載せず、`pending` と受け付けの数だけを数える。
    fn account_spilled(metrics: &AsrMailboxMetrics) {
        let pending = metrics.pending.fetch_add(1, Ordering::AcqRel) + 1;
        metrics.peak_pending.fetch_max(pending, Ordering::AcqRel);
        metrics.accepted.fetch_add(1, Ordering::AcqRel);
        metrics.semantic_accepted.fetch_add(1, Ordering::AcqRel);
        metrics.spilled.fetch_add(1, Ordering::AcqRel);
    }

    /// 範囲から 1 件取り出す（本文はジャーナルから読み戻す）。
    fn from_spilled(
        generation: Option<u64>,
        receipt: engine::JournalReceipt,
        metrics: Arc<AsrMailboxMetrics>,
    ) -> Self {
        Self {
            generation,
            journal_receipt: Some(receipt),
            delivery: None,
            bytes: 0,
            id: 0,
            metrics,
            applied: false,
            spilled: true,
        }
    }

    fn is_partial(&self) -> bool {
        matches!(self.delivery.as_deref(), Some(Delivery::Partial(_)))
    }

    /// Partial の入力チャンネル。
    fn partial_channel(&self) -> Option<i32> {
        match self.delivery.as_deref() {
            Some(Delivery::Partial(event)) => Some(event.channel),
            _ => None,
        }
    }

    /// 後の Partial に置き換えられた・溢れて捨てた Partial。
    fn mark_coalesced(&mut self) {
        self.metrics
            .partial_coalesced
            .fetch_add(1, Ordering::AcqRel);
        self.applied = true;
    }

    fn mark_send_failed(&mut self) {
        self.metrics.accepted.fetch_sub(1, Ordering::AcqRel);
        self.metrics.send_failures.fetch_add(1, Ordering::AcqRel);
        match self.delivery.as_deref() {
            Some(Delivery::Partial(_)) => {
                self.metrics.partial_accepted.fetch_sub(1, Ordering::AcqRel);
            }
            Some(Delivery::Event(_)) => {
                self.metrics
                    .semantic_accepted
                    .fetch_sub(1, Ordering::AcqRel);
            }
            Some(_) => {
                self.metrics.control_accepted.fetch_sub(1, Ordering::AcqRel);
            }
            None if self.spilled => {
                self.metrics
                    .semantic_accepted
                    .fetch_sub(1, Ordering::AcqRel);
            }
            None => {}
        }
    }

    fn mark_applied(&mut self, stale: bool) {
        if !self.applied {
            if stale {
                self.metrics.stale_rejected.fetch_add(1, Ordering::AcqRel);
            } else {
                self.metrics.applied.fetch_add(1, Ordering::AcqRel);
            }
            self.applied = true;
        }
    }
}

impl Drop for QueuedAsr {
    fn drop(&mut self) {
        if self.spilled {
            self.metrics.pending.fetch_sub(1, Ordering::AcqRel);
            return;
        }
        if let Some((_, bytes)) = self
            .metrics
            .enqueued
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&self.id)
        {
            self.metrics.pending.fetch_sub(1, Ordering::AcqRel);
            self.metrics
                .queued_payload_bytes
                .fetch_sub(bytes, Ordering::AcqRel);
        }
    }
}

/// 配送 1 件が持つメモリの概算（GPT-REV-004）。文字列・配列は長さではなく確保した容量で、
/// さらにレーンの要素と配送の構造体の大きさを足す（少なめに見積もらない）。allocator の
/// 管理領域や断片化は含まないので、プロセスの RSS の上限そのものではない。
fn delivery_payload_bytes(delivery: &Delivery) -> u64 {
    fn text(value: Option<&String>) -> usize {
        value.map_or(0, String::capacity)
    }
    fn event_bytes(event: &asr_adapter::AsrEvent) -> usize {
        event.text.capacity()
            + text(event.raw_text.as_ref())
            + text(event.speaker.as_ref())
            + text(event.other_speaker.as_ref())
            + text(event.speaker_name.as_ref())
            + text(event.speaker_status.as_ref())
            + text(event.correction_options.as_ref())
            + text(event.language.as_ref())
            + event.char_times.capacity() * std::mem::size_of::<f64>()
    }
    let heap = match delivery {
        Delivery::Event(event) | Delivery::Partial(event) => event_bytes(event),
        Delivery::InputLost { reason, .. } => reason.capacity(),
        Delivery::Ready(_) | Delivery::Failed(_) => 0,
    };
    (heap + std::mem::size_of::<Delivery>() + std::mem::size_of::<LaneItem>()) as u64
}

fn receipt_targets_current_job(
    receipt: &engine::JournalReceipt,
    current_job: Option<(JobId, u64)>,
) -> bool {
    current_job.is_some_and(|(job_id, generation)| {
        job_id == receipt.job && generation == receipt.generation
    })
}

#[cfg(test)]
mod journal_receipt_target_tests {
    use super::*;

    fn receipt(job: JobId, generation: u64) -> engine::JournalReceipt {
        engine::JournalReceipt {
            journal_id: "0123456789abcdef0123456789abcdef".into(),
            job,
            generation,
            sequence: 1,
        }
    }

    #[test]
    fn journal_receipt_is_rejected_after_its_job_finishes() {
        let old_job = JobId::parse("job0000000000001").unwrap();
        let current_job = JobId::parse("job0000000000002").unwrap();
        assert!(!receipt_targets_current_job(
            &receipt(old_job, 7),
            Some((current_job, 8)),
        ));
        assert!(!receipt_targets_current_job(&receipt(old_job, 7), None));
    }

    #[test]
    fn journal_receipt_requires_exact_job_and_generation() {
        let job = JobId::parse("job0000000000003").unwrap();
        assert!(receipt_targets_current_job(
            &receipt(job, 9),
            Some((job, 9)),
        ));
        assert!(!receipt_targets_current_job(
            &receipt(job, 9),
            Some((job, 10)),
        ));
    }
}

/// 受領番号のイベントを今の耐久ジャーナルから読む（本文を手放した配送の読み戻し）。
fn read_spilled_event(
    active: Option<&mut engine::ActiveJournal>,
    receipt: &engine::JournalReceipt,
) -> Result<asr_adapter::AsrEvent, String> {
    let session = active
        .filter(|session| {
            session.job == receipt.job
                && session.generation == receipt.generation
                && session.journal_id == receipt.journal_id
        })
        .ok_or("認識イベントの受領情報が現在の耐久ジャーナルと一致しません。")?;
    let record = session
        .journal
        .read_record_at(receipt.sequence)
        .map_err(|e| format!("耐久ジャーナルからイベントを読み戻せません: {e}"))?
        .filter(|record| record.generation == receipt.generation)
        .ok_or("耐久ジャーナルに受領したイベントがありません。")?;
    record
        .event
        .ok_or_else(|| "耐久ジャーナルの受領番号がイベントではありません。".to_owned())
}

/// ASR の配送を Actor のレーンへ積む（[`AsrLane`]）。待たない。
fn send_asr(
    sender: &Sender<Message>,
    generation: Option<u64>,
    delivery: Delivery,
    journal_receipt: Option<engine::JournalReceipt>,
    metrics: &Arc<AsrMailboxMetrics>,
) {
    let full = |lane: &AsrLane, bytes: u64| {
        lane.resident >= lane.limits.max_resident.max(1)
            || lane.resident_bytes.saturating_add(bytes) > lane.limits.max_resident_bytes
    };
    let mut lane = metrics.lane();
    // 耐久ジャーナルに書き済みの semantic イベントは、溢れていれば本文を手放して範囲に入れる。
    if let (Delivery::Event(_), Some(receipt)) = (&delivery, journal_receipt.as_ref())
        && !lane.closed
        && full(&lane, delivery_payload_bytes(&delivery))
    {
        drop(delivery);
        QueuedAsr::account_spilled(metrics);
        lane.spilled_waiting += 1;
        let extended = match lane.items.back_mut() {
            Some(LaneItem::Spilled(run)) => run.extend(generation, receipt),
            _ => false,
        };
        if !extended {
            lane.items.push_back(LaneItem::Spilled(SpilledRun {
                generation,
                first: receipt.clone(),
                last: receipt.sequence,
                since: Instant::now(),
            }));
        }
        wake(sender, lane, metrics, None);
        return;
    }
    drop(lane);
    let mut queued = QueuedAsr::new(generation, delivery, journal_receipt, Arc::clone(metrics));
    let mut lane = metrics.lane();
    if lane.closed {
        drop(lane);
        queued.mark_send_failed();
        return;
    }
    let mut dropped = None;
    if queued.is_partial() {
        // 末尾に続く Partial のうち、同じチャンネルのものを置き換える。
        let channel = queued.partial_channel();
        let replaced = lane
            .items
            .iter()
            .enumerate()
            .rev()
            .map_while(|(at, item)| match item {
                LaneItem::Resident(last)
                    if last.is_partial() && last.generation == queued.generation =>
                {
                    Some((at, last.partial_channel()))
                }
                _ => None,
            })
            .find(|(_, other)| *other == channel)
            .map(|(at, _)| at);
        if let Some(at) = replaced {
            let Some(LaneItem::Resident(mut last)) = lane.items.remove(at) else {
                unreachable!("置き換える Partial")
            };
            lane.resident -= 1;
            lane.resident_bytes -= last.bytes;
            last.mark_coalesced();
            dropped = Some(last);
        } else if full(&lane, queued.bytes) {
            drop(lane);
            queued.mark_coalesced();
            return;
        }
    }
    lane.resident += 1;
    lane.resident_bytes += queued.bytes;
    lane.items.push_back(LaneItem::Resident(queued));
    wake(sender, lane, metrics, dropped);
}

/// レーンに積んだ後、知らせが無ければ Actor へ送る（ロック下で送る）。
fn wake(
    sender: &Sender<Message>,
    mut lane: std::sync::MutexGuard<'_, AsrLane>,
    metrics: &Arc<AsrMailboxMetrics>,
    dropped: Option<QueuedAsr>,
) {
    if !lane.wake_pending {
        lane.wake_pending = true;
        // ロック下で送る: この配送より後に送られるメッセージは、この知らせより後ろに並ぶ。
        if sender.send(Message::AsrWake).is_err() {
            drop(lane);
            drop(dropped);
            metrics.close_lane();
            return;
        }
    }
    drop(lane);
    drop(dropped);
}

/// コアアクターへの窓口。複数スレッドから使えるよう `Sync` にしてある。
/// 破棄すると受け付け済みのコマンドを処理し終えてからスレッドを止める。
pub struct CoreHandle {
    sender: Sender<Message>,
    /// アクターのスレッド。[`CoreHandle::shutdown`] で 1 回だけ待つ。
    worker: std::sync::Mutex<Option<JoinHandle<()>>>,
    next_subscription_id: AtomicU64,
    asr_metrics: Arc<AsrMailboxMetrics>,
    recognizer_stats: engine::SharedRecognizer,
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
    /// Shutdown drains queued audio into Final; explicit user cancellation does not.
    finalize_on_stop: Arc<AtomicBool>,
}

struct RecognitionStartTarget {
    project_path: PathBuf,
    document_revision: String,
}

struct PendingRecognitionStart {
    token: u64,
    job: JobId,
    generation: u64,
    engine_generation: u64,
    project_id: String,
    project_path: PathBuf,
    core_revision: u64,
    document_revision: String,
    journal_id: String,
    session_id: String,
    input: RecognitionInput,
    recognizer: Arc<dyn Recognizer>,
    signal: engine::JournalFailureSignal,
}

#[derive(Clone)]
struct PendingRecognitionTerminal {
    token: u64,
    job: JobId,
    journal_id: String,
    generation: u64,
    session_id: String,
    terminal_sequence: u64,
    binding_staged: bool,
    resume_catchup: bool,
    lifecycle: vdoc::RecoveryLifecycle,
}

struct Actor {
    core: Core,
    /// 共有 .vdoc の編集ロックの所有者（この実行）と、持っているロック（.vdoc とロックファイル）。
    lock_owner: crate::lock::Owner,
    held_lock: Option<(PathBuf, PathBuf)>,
    /// 録音の末尾でジャーナルへ書けなかった分（書けるまで持ち、1 分ごとと保存の前に書き足す）。
    recording_tail: Option<audio::UnsavedTail>,
    /// 末尾の書き足しを別スレッドで試している。
    tail_retrying: bool,
    /// 録音中に認識へ渡せなかった区間（録音スレッドが書く）。
    lost_input: Option<LostRanges>,
    /// このプロセスが使っている録音ファイルの占有印。
    active_markers: Vec<PathBuf>,
    /// 録音の後で再認識する区間。
    catchup: std::collections::VecDeque<(u64, u64)>,
    /// 別名で保存する先のロック（保存が成功したら持ち替える）。
    pending_lock: Option<(PathBuf, PathBuf)>,
    /// 未保存の編集の記録。
    journal: edit_journal::JournalState,
    services: Services,
    sinks: Vec<(u64, EventSink)>,
    streams: Vec<(u64, StreamSink)>,
    feeding: Option<Feeding>,
    pending_start: Option<PendingRecognitionStart>,
    pending_terminal: Option<PendingRecognitionTerminal>,
    pending_recovery: Option<PendingJournalRecovery>,
    next_start_token: u64,
    next_recovery_token: u64,
    recorder: Option<Recorder>,
    /// 録音中に失った入力デバイスを開き直すスレッドの取り消し印。
    reopen: Option<Arc<std::sync::atomic::AtomicBool>>,
    /// 録音前の入力レベルの確認（A4）。
    level_test: Option<level_test::LevelTest>,
    /// 入力デバイスの一覧を求められたことがある。購読や音声機能の取り付けより先に求められても、
    /// 後から届けられるように覚えておく。
    input_devices_requested: bool,
    /// A stopped recorder must finish and enqueue Stopped before shutdown drains actor messages.
    recording_stops: Vec<JoinHandle<()>>,
    /// 終了の処理で依存スレッドを待つ期限（`Shutdown` を受けたときに決める）。
    shutdown_deadline: Option<Instant>,
    /// 期限までに録音の停止が終わらなかった（占有印を残し、次の起動の復旧に任せる）。
    unfinished: ShutdownUnfinished,
    /// 周期の合図のスレッドを、アクターの終わりで直ちに止める。
    timers: Arc<TimerStop>,
    /// File/live recognition feeder workers. Shutdown joins them before draining final messages.
    feed_workers: Vec<JoinHandle<()>>,
    /// In-flight .vdoc writers. Shutdown joins them before releasing the project lock.
    save_workers: Vec<JoinHandle<()>>,
    /// 声紋ストアの専用スレッドへの送り口。
    voiceprints: Option<Sender<VoiceprintOp>>,
    maintenance: maintenance::Maintenance,
    app_db: app_db::AppDb,
    /// 作成中の波形の世代と取り消しの合図。
    /// 音声を書き出している（W1-2）。終わるまで次の書き出しは受け付けない。
    audio_exporting: bool,
    /// アクターが作る認識器の状態。
    engine: engine::EngineSlot,
    /// バッチ文字起こし。
    batch: batch::BatchRun,
    /// 別スレッドで読み込み中の「開く」の世代（新しい「開く」で古い結果を捨てる, R27-1）。
    open_generation: u64,
    sender: Sender<Message>,
    asr_metrics: Arc<AsrMailboxMetrics>,
}

impl Actor {
    #[cfg(test)]
    fn new_for_test(core: Core, sender: Sender<Message>) -> Self {
        let asr_metrics = Arc::new(AsrMailboxMetrics::default());
        Self {
            core,
            lock_owner: crate::lock::Owner::current(),
            held_lock: None,
            recording_tail: None,
            tail_retrying: false,
            lost_input: None,
            active_markers: Vec::new(),
            catchup: std::collections::VecDeque::new(),
            pending_lock: None,
            journal: edit_journal::JournalState::default(),
            services: Services::default(),
            sinks: Vec::new(),
            streams: Vec::new(),
            feeding: None,
            pending_start: None,
            pending_terminal: None,
            pending_recovery: None,
            next_start_token: 1,
            next_recovery_token: 1,
            recorder: None,
            reopen: None,
            level_test: None,
            input_devices_requested: false,
            recording_stops: Vec::new(),
            shutdown_deadline: None,
            unfinished: ShutdownUnfinished::default(),
            timers: Arc::default(),
            feed_workers: Vec::new(),
            save_workers: Vec::new(),
            voiceprints: None,
            maintenance: maintenance::Maintenance::default(),
            app_db: app_db::AppDb::default(),
            audio_exporting: false,
            engine: engine::EngineSlot::default(),
            batch: batch::BatchRun::default(),
            open_generation: 0,
            sender,
            asr_metrics,
        }
    }

    #[allow(clippy::too_many_lines)] // 知らせの種類ごとの振り分け（処理は各モジュール）
    fn handle(&mut self, message: Message) -> bool {
        self.reap_recording_stops();
        self.reap_feed_workers();
        // 1 回の知らせで反映する数を区切っている（GPT-REV-002）ので、ASR の配送より後に送られた
        // 知らせ（`JobFinished` など）が残りの配送を追い越さないよう、先に全部反映する。
        if message.follows_asr_deliveries() {
            self.drain_asr_lane();
        }
        match message {
            #[cfg(test)]
            Message::TestArmFault(point, nth, reply) => {
                crate::fault::arm(point, nth);
                let _ = reply.send(());
            }
            Message::Execute(command, reply) => {
                if self.pending_recovery.is_some()
                    && !matches!(&command, Command::GetDocumentSnapshot)
                {
                    self.complete_command(
                        CommandResult::rejected(
                            RejectCode::Locked,
                            "ASR復旧処理中は他のコマンドを実行できません。",
                        ),
                        Vec::new(),
                        &reply,
                    );
                    return true;
                }
                let rejected = self.core.read_only_rejection(&command);
                if rejected.is_none()
                    && let Command::OpenProject {
                        path,
                        discard_unsaved,
                    } = &command
                {
                    // 読み込み・検査は別スレッド。応答は読み終えてから（Message::Opened）。
                    if let Some((reply, result)) =
                        self.begin_open_project(path, discard_unsaved.unwrap_or(false), reply)
                    {
                        let _ = reply.send(result);
                    }
                    return true;
                }
                let (result, events) = match rejected {
                    Some(rejected) => (rejected, Vec::new()),
                    None => self.execute(&command),
                };
                self.complete_command(result, events, &reply);
            }
            Message::Opened(done) => {
                let reply = done.reply.clone();
                let (result, events) = self.finish_open_project(*done);
                self.complete_command(result, events, &reply);
            }
            Message::AsrRecoveryInspection(project_id, revision, events) => {
                if self.core.project_state().project_id().to_string() == project_id
                    && self.core.revision() == revision
                    && !self.core.recognition_busy()
                {
                    self.broadcast(&events);
                }
            }
            Message::ContinueRecovery(token) => {
                let events = self.replay_pending_journal(token);
                self.broadcast(&events);
            }
            Message::Subscribe(id, mut sink, reply) => {
                let mut events = self.core.snapshot_events();
                events.push(self.recent_event());
                // 画面は購読の登録が済む前に一覧を求めることがある。その結果は届いていないので、ここで渡す。
                if self.input_devices_requested {
                    events.push(self.core.input_devices_event(&self.input_device_list()));
                }
                let subscribed = deliver(&mut sink, &events);
                if subscribed {
                    self.sinks.push((id, sink));
                }
                let _ = reply.send(subscribed);
            }
            Message::Unsubscribe(id, reply) => {
                self.sinks.retain(|(current, _)| *current != id);
                let _ = reply.send(());
            }
            Message::SubscribeStream(id, sink, reply) => {
                self.streams.push((id, sink));
                let _ = reply.send(true);
            }
            Message::UnsubscribeStream(id, reply) => {
                self.streams.retain(|(current, _)| *current != id);
                let _ = reply.send(());
            }
            Message::Playback(report) => {
                let events = match report {
                    PlayerReport::Position(position) => {
                        // 止めた後に遅れて届いた位置は出さない（停止・頭出しの表示を上書きしない）。
                        if self.core.playback_position(position) {
                            self.stream(&position_event(position));
                        }
                        Vec::new()
                    }
                    PlayerReport::Ended => self.core.playback_ended(),
                    PlayerReport::Failed(message) => self.core.playback_failed(&message),
                };
                self.broadcast(&events);
            }
            Message::Prepare(job) => {
                let Prepared {
                    core,
                    services,
                    engine,
                } = job();
                self.core = core;
                return self.handle(Message::Attach(Box::new(services), engine));
            }
            Message::Attach(mut services, engine) => {
                let voiceprints = std::mem::take(&mut services.voiceprints);
                let (data_dir, tick) = (services.data_dir.take(), services.backup_tick);
                let journal_tick = services.journal_tick;
                // 録音の置き場の既定はアプリ管理領域（一時フォルダは OS が消すことがある, 16.26.1）。
                if services.recording_dir.is_none() {
                    services.recording_dir = data_dir.as_ref().map(|d| d.join("recordings"));
                }
                if services.emergency_dir.is_none() {
                    services.emergency_dir = Some(crate::recovery::default_emergency_dir());
                }
                self.scan_recoveries(
                    services.recording_dir.as_deref(),
                    services.emergency_dir.as_deref(),
                );
                let sealer = services.sealer.take();
                let recognizer = services.recognizer.take();
                let mut feature_events = Vec::new();
                if let Some(factory) = &services.engines {
                    self.core
                        .set_english_unavailable(factory.english_unavailable());
                    feature_events = self.core.set_features(factory.features());
                }
                self.services = *services;
                self.set_recognizer(recognizer);
                let mut events = self.core.set_engine(engine);
                events.extend(feature_events);
                events.extend(self.attach_voiceprints(voiceprints, data_dir.as_deref()));
                events.extend(self.attach_batch(data_dir.as_deref()));
                events.extend(self.attach_data_dir(data_dir.as_deref(), tick, sealer));
                // アプリ管理 DB を開いたので、最近開いたプロジェクトを読み直す。
                events.push(self.recent_event());
                self.attach_edit_journal(data_dir.as_deref(), journal_tick);
                // 取り付けの前に求められた一覧は「録音機能がありません」になっているので、取り直す。
                if self.input_devices_requested {
                    events.push(self.core.input_devices_event(&self.input_device_list()));
                }
                self.broadcast(&events);
            }
            Message::ProjectSearch(found) => {
                let (query, results) = *found;
                self.broadcast(&[CoreEvent::ProjectSearchResults { query, results }]);
            }
            Message::Saved(done) => {
                let SaveDone {
                    save_id,
                    result,
                    cached,
                    purpose,
                } = *done;
                if !self.core.is_current_save(save_id) {
                    // Reject stale/duplicate completions before they can mutate the recovery plan.
                    return true;
                }
                let saved_ok = result.is_ok();
                let recovery_verification = match purpose {
                    SavePurpose::RecoveryBoundary(token) => Some((
                        token,
                        true,
                        self.verify_pending_recovery_save(token, true, &result),
                    )),
                    SavePurpose::RecoveryFinal(token) => Some((
                        token,
                        false,
                        self.verify_pending_recovery_save(token, false, &result),
                    )),
                    _ => None,
                };
                let durability_confirmed = matches!(
                    &result,
                    Ok(outcome) if matches!(&outcome.durability, vdoc::SaveDurability::Confirmed)
                );
                let mut events = Vec::new();
                let cached = match cached {
                    Some(Ok(source)) => Some(source),
                    Some(Err(reason)) => {
                        events.push(audio_cache_failed(&reason));
                        None
                    }
                    None => None,
                };
                let Some(save_events) = self.core.save_finished_with_id(save_id, result, cached)
                else {
                    // A delayed or duplicate completion must not consume a newer save,
                    // switch its project lock, or run post-save maintenance.
                    return true;
                };
                self.maintenance.save_ended();
                events.extend(save_events);
                if saved_ok {
                    if let Some((vdoc, lock)) = self.pending_lock.take() {
                        self.release_lock();
                        self.held_lock = Some((vdoc, lock));
                    }
                    events.extend(self.core.set_read_only(None));
                    self.journal_after_save(durability_confirmed);
                    if let Some(path) = self.core.project_state().path().map(Path::to_path_buf) {
                        events.extend(self.remember_recent(&path));
                    }
                } else {
                    self.drop_pending_lock();
                }
                if let Some(journal) = self.core.take_released_journal().filter(|_| saved_ok)
                    && let Err(e) = std::fs::remove_file(&journal)
                        .and_then(|()| remove_if_exists(&audio::gaps_path(&journal)))
                        .and_then(|()| self.release_marker(&journal))
                {
                    eprintln!(
                        "desktop-asr: 録音ファイルを片付けられません（{}）: {e}",
                        journal.display()
                    );
                }
                if let Some((token, boundary, verification)) = recovery_verification {
                    events.extend(self.finish_recovery_save(token, boundary, verification));
                }
                if let SavePurpose::RecognitionStart(token) = purpose {
                    events
                        .extend(self.finish_pending_recognition_start(token, durability_confirmed));
                }
                if let SavePurpose::RecognitionTerminal(token) = purpose {
                    events.extend(
                        self.finish_pending_recognition_terminal(token, durability_confirmed),
                    );
                } else if let Some(token) = self
                    .pending_terminal
                    .as_ref()
                    .filter(|pending| !pending.binding_staged)
                    .map(|pending| pending.token)
                {
                    // A user save may already have been in flight when recognition ended.
                    // Stage the terminal binding only after that immutable snapshot completes.
                    events.extend(self.start_pending_recognition_terminal_save(token));
                }
                events.extend(self.refresh_backups());
                self.broadcast(&events);
            }
            Message::BackedUp(result) => {
                let events = self.backup_finished(&result);
                self.broadcast(&events);
            }
            Message::AudioExported(done) => {
                let events = self.audio_exported(&done);
                self.broadcast(&events);
            }
            Message::AppDbBackedUp(result, manual) => {
                let events = self.app_db_backup_finished(&result, manual);
                self.broadcast(&events);
            }
            Message::TailRetried(tail, written) => {
                let events = self.tail_retried(&tail, written);
                self.broadcast(&events);
            }
            Message::Tick => {
                let mut events = self.tick();
                events.extend(self.app_db_tick());
                self.broadcast(&events);
            }
            Message::BatchProgress(progress) => {
                let events = self.batch_progress(progress);
                self.broadcast(&events);
            }
            Message::BatchDone(id) => {
                let events = self.batch_done(&id);
                self.broadcast(&events);
            }
            Message::EditRecoveries(found) => {
                let events = self.core.set_edit_recoveries(found);
                self.broadcast(&events);
            }
            Message::JournalTick => self.journal_tick(),
            Message::EditJournaled(key, path, result) => self.edit_journaled(key, path, result),
            Message::Recoveries(found) => {
                let events = self.core.set_recoveries(found);
                self.broadcast(&events);
            }
            Message::Leftovers(found) => {
                let events = self.core.set_leftovers(found);
                self.broadcast(&events);
            }
            Message::Voiceprint(done) => {
                let events = self.core.voiceprint_finished(&done);
                self.broadcast(&events);
            }
            Message::AsrWake => self.apply_asr_lane(),
            Message::Hotwords(version, result) => self.hotwords_report(version, result),
            Message::Recording(event) => {
                let events = self.recording_event(*event);
                self.broadcast(&events);
            }
            Message::JobFinished(job, error) => self.job_finished(job, error, true),
            Message::InputLevel(channels) => {
                self.stream(&StreamEvent::InputLevel { channels });
            }
            Message::LevelTestEnded(reason) => {
                let events = self.level_test_ended(reason);
                self.broadcast(&events);
            }
            Message::InputModeUsed(used) => {
                let events = self.core.set_input_mode_used(used);
                self.broadcast(&events);
            }
            Message::AudioDamaged(damage) => {
                let events: Vec<CoreEvent> = damage.notice(None).into_iter().collect();
                self.broadcast(&events);
            }
            Message::EnginePanicked(generation) => self.engine_panicked(generation),
            Message::Shutdown => {
                if let Some(pending) = self.pending_start.take() {
                    pending.signal.accept_events.store(false, Ordering::Release);
                    pending.signal.failed.store(true, Ordering::Release);
                    pending.signal.stop.store(true, Ordering::Release);
                    if let Some(recognizer) = &self.services.recognizer {
                        recognizer.drain_events();
                    }
                    self.close_event_journal(pending.job);
                    let events = self.core.finish_job(
                        pending.job,
                        Some("保存完了前にアプリを終了したため、認識を開始しませんでした。".into()),
                    );
                    self.broadcast(&events);
                }
                // One deadline covers every shutdown dependency, including batch and edit-journal
                // workers. Starting it after either join would leave an unbounded exit path.
                let deadline = Instant::now() + shutdown_join_budget();
                self.shutdown_deadline = Some(deadline);
                self.stop_level_test_by(deadline);
                if let Some(feeding) = self.feeding.take() {
                    feeding.finalize_on_stop.store(true, Ordering::Release);
                    feeding.stop.store(true, Ordering::Release);
                }
                // Stop the batch job, but never block the actor beyond the shared deadline.
                self.batch_on_exit(deadline);
                // Keep the project lock until final events and the recovery snapshot have been
                // drained. A timed-out journal writer is detached and its recovery file retained.
                self.wait_for_edit_journal(deadline);
                // Stop/join feeders and recording before leaving the actor loop. Their
                // Recording/ASR/JobFinished messages are drained by the outer worker below.
                join_workers_by(&mut self.feed_workers, deadline, "音声認識供給スレッド");
                self.finish_recording();
                if join_workers_by(&mut self.recording_stops, deadline, "録音停止スレッド") > 0
                {
                    self.unfinished.recording = true;
                }
                return false;
            }
        }
        true
    }

    fn job_finished(&mut self, job: JobId, error: Option<String>, resume_catchup: bool) {
        let events = self.end_job(job, error, resume_catchup);
        self.broadcast(&events);
    }

    /// Job を終え、耐久ジャーナルの終了境界を保存し始める。
    fn end_job(
        &mut self,
        job: JobId,
        error: Option<String>,
        resume_catchup: bool,
    ) -> Vec<CoreEvent> {
        let cancelled = self
            .core
            .current_job_for_journal()
            .is_some_and(|active| active.id == job && active.cancelling);
        if self
            .feeding
            .as_ref()
            .is_some_and(|feeding| feeding.job == job)
        {
            self.feeding = None;
        }

        // Cancellation is finalized only here, after the feeder has stopped and
        // its recognizer callback drain has completed. Preserve feeder errors: a failed
        // cancellation must not manufacture a durable Cancelled terminal state.
        let mut completion_error = error;
        let terminal = if completion_error.is_none() {
            match self.append_terminal_record(job) {
                Ok(terminal) => terminal,
                Err(reason) => {
                    completion_error = Some(reason);
                    None
                }
            }
        } else {
            None
        };

        let mut events = self.core.finish_job(job, completion_error);
        let (more, actions) = self.core.playback_after_change();
        events.extend(more);
        events.extend(self.perform(actions));

        if let Some((journal_id, generation, session_id, terminal_sequence)) = terminal {
            let token = self.next_start_token;
            self.next_start_token = self.next_start_token.wrapping_add(1).max(1);
            self.pending_terminal = Some(PendingRecognitionTerminal {
                token,
                job,
                journal_id,
                generation,
                session_id,
                terminal_sequence,
                binding_staged: false,
                resume_catchup,
                lifecycle: if cancelled {
                    vdoc::RecoveryLifecycle::Cancelled
                } else {
                    vdoc::RecoveryLifecycle::Completed
                },
            });
            if !self.core.project_state().is_saving() {
                events.extend(self.start_pending_recognition_terminal_save(token));
            }
        } else {
            self.close_event_journal(job);
            if resume_catchup {
                events.extend(self.start_catchup());
            }
        }
        events
    }

    /// Drain every durable semantic record, then append the terminal boundary.
    /// The binding transition is staged separately so an older in-flight save can finish first.
    fn append_terminal_record(
        &mut self,
        job: JobId,
    ) -> Result<Option<(String, u64, String, u64)>, String> {
        let identity = {
            let active = self
                .engine
                .journal
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(session) = active.as_ref() else {
                return Ok(None);
            };
            if session.job != job {
                return Err("終了対象の認識 Job と耐久ジャーナルが一致しません。".into());
            }
            (
                session.journal_id.clone(),
                session.generation,
                session.session_id.clone(),
            )
        };

        let active_binding = self
            .core
            .project_state()
            .journal_recovery_bindings()
            .map_err(|error| format!("認識の復旧情報を読み取れません: {error}"))?
            .into_iter()
            .find(|binding| {
                binding.journal_id == identity.0
                    && binding.job_id == job.to_string()
                    && binding.generation == identity.1
                    && binding.session_id == identity.2
                    && binding.lifecycle == vdoc::RecoveryLifecycle::Active
                    && binding.terminal_sequence.is_none()
            })
            .ok_or_else(|| "終了対象のActive Recovery Bindingがありません。".to_owned())?;

        // The callback shares this mutex. Closing acceptance under the same lock
        // waits for any in-flight append and prevents a new append between drain and
        // terminal marker, so every accepted durable event is applied before completion.
        {
            let mut active = self
                .engine
                .journal
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(session) = active.as_mut() else {
                return Err("終了境界を書き込む認識ジャーナルがありません。".into());
            };
            if session.job != job
                || session.journal_id != identity.0
                || session.generation != identity.1
                || session.session_id != identity.2
            {
                return Err("認識ジャーナルが終了処理中に置き換わりました。".into());
            }
            session.stop_accepting_events();
        }

        self.drain_active_event_journal()?;

        let terminal_sequence = {
            let mut active = self
                .engine
                .journal
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(session) = active.as_mut() else {
                return Err("終了境界を書き込む認識ジャーナルがありません。".into());
            };
            if session.job != job
                || session.journal_id != identity.0
                || session.generation != identity.1
                || session.session_id != identity.2
            {
                return Err("認識ジャーナルが終了処理中に置き換わりました。".into());
            }
            session.append_terminal().map_err(|error| {
                session.fail();
                format!("認識ジャーナルの終了境界を永続化できません: {error}")
            })?
        };

        // Keep the exact Active binding identity available for the later transition.
        debug_assert_eq!(active_binding.session_id, identity.2);
        Ok(Some((
            identity.0,
            identity.1,
            identity.2,
            terminal_sequence,
        )))
    }

    fn start_pending_recognition_terminal_save(&mut self, token: u64) -> Vec<CoreEvent> {
        let Some(pending) = self.pending_terminal.as_ref() else {
            return Vec::new();
        };
        if pending.token != token || pending.binding_staged || self.core.project_state().is_saving()
        {
            return Vec::new();
        }
        let pending = pending.clone();
        let binding = match self.core.project_state().journal_recovery_bindings() {
            Ok(bindings) => bindings.into_iter().find(|binding| {
                binding.journal_id == pending.journal_id
                    && binding.job_id == pending.job.to_string()
                    && binding.generation == pending.generation
                    && binding.session_id == pending.session_id
                    && binding.lifecycle == vdoc::RecoveryLifecycle::Active
                    && binding.terminal_sequence.is_none()
            }),
            Err(error) => {
                return self.rollback_pending_recognition_terminal_with_error(
                    token,
                    format!("認識の復旧情報を読み取れません: {error}"),
                );
            }
        };
        let Some(binding) = binding else {
            return self.rollback_pending_recognition_terminal_with_error(
                token,
                "終了対象のActive Recovery Bindingがありません。",
            );
        };
        // Clone the validated Active binding so immutable ownership metadata,
        // including the semantic content epoch, survives the terminal transition.
        let mut completed = binding;
        completed.lifecycle = pending.lifecycle;
        completed.terminal_sequence = Some(pending.terminal_sequence);
        if let Err(error) = self.core.upsert_journal_recovery_binding(completed) {
            return self.rollback_pending_recognition_terminal_with_error(
                token,
                format!("終了時の復旧情報を更新できません: {error}"),
            );
        }
        if let Some(pending) = self.pending_terminal.as_mut() {
            if pending.token != token {
                return Vec::new();
            }
            pending.binding_staged = true;
        }
        let (result, events) =
            self.save_with_purpose(None, SavePurpose::RecognitionTerminal(token));
        if !matches!(result, CommandResult::Accepted) {
            let mut rollback = self.rollback_pending_recognition_terminal(token);
            rollback.extend(events);
            return rollback;
        }
        events
    }

    fn rollback_pending_recognition_terminal_with_error(
        &mut self,
        token: u64,
        reason: impl Into<String>,
    ) -> Vec<CoreEvent> {
        let reason = reason.into();
        let mut events = self.rollback_pending_recognition_terminal(token);
        events.push(CoreEvent::Notice {
            level: contract::NoticeLevel::Error,
            code: "asrFailed".into(),
            message: format!("{reason}。Active の復旧情報とジャーナルを保持しています。"),
        });
        events
    }

    fn finish_pending_recognition_terminal(
        &mut self,
        token: u64,
        durability_confirmed: bool,
    ) -> Vec<CoreEvent> {
        let Some(pending) = self.pending_terminal.take() else {
            return Vec::new();
        };
        if pending.token != token {
            self.pending_terminal = Some(pending);
            return Vec::new();
        }
        let mut events = if durability_confirmed {
            Vec::new()
        } else {
            self.rollback_pending_recognition_terminal_state(&pending)
        };
        self.close_event_journal(pending.job);
        if pending.resume_catchup {
            events.extend(self.start_catchup());
        }
        events
    }

    fn rollback_pending_recognition_terminal(&mut self, token: u64) -> Vec<CoreEvent> {
        let Some(pending) = self.pending_terminal.take() else {
            return Vec::new();
        };
        if pending.token != token {
            self.pending_terminal = Some(pending);
            return Vec::new();
        }
        let mut events = self.rollback_pending_recognition_terminal_state(&pending);
        self.close_event_journal(pending.job);
        if pending.resume_catchup {
            events.extend(self.start_catchup());
        }
        events
    }

    fn rollback_pending_recognition_terminal_state(
        &mut self,
        pending: &PendingRecognitionTerminal,
    ) -> Vec<CoreEvent> {
        if !pending.binding_staged {
            return vec![CoreEvent::Notice {
                level: contract::NoticeLevel::Error,
                code: "asrFailed".into(),
                message: "終了境界はジャーナルへ記録しましたが、終了状態はまだ .vdoc に反映していません。Active の復旧情報とジャーナルを保持しています。".into(),
            }];
        }
        match self.core.rollback_journal_recovery_binding(
            &pending.journal_id,
            pending.terminal_sequence,
        ) {
            Ok(true) => vec![CoreEvent::Notice {
                level: contract::NoticeLevel::Warning,
                code: "asrFailed".into(),
                message: "認識の終了境界は保存しましたが、終了状態を .vdoc に永続化できませんでした。復旧情報を Active に戻し、ジャーナルを保持しています。".into(),
            }],
            Ok(false) => vec![CoreEvent::Notice {
                level: contract::NoticeLevel::Error,
                code: "asrFailed".into(),
                message: "認識終了状態の永続化を確認できず、Active 状態へ戻せませんでした。ジャーナルを保持して手動確認が必要です。".into(),
            }],
            Err(error) => vec![CoreEvent::Notice {
                level: contract::NoticeLevel::Error,
                code: "asrFailed".into(),
                message: format!("認識終了状態を Active に戻せません。ジャーナルを保持しています: {error}"),
            }],
        }
    }

    fn drain_active_event_journal(&mut self) -> Result<(), String> {
        loop {
            let next = {
                let mut active = self
                    .engine
                    .journal
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                let Some(session) = active.as_mut() else {
                    return Ok(());
                };
                if !self.core.current_job_for_journal().is_some_and(|job| {
                    job.id == session.job && job.generation.0 == session.generation
                }) {
                    session.fail();
                    return Err("認識イベントジャーナルの Job / generation が Core の実行中 Job と一致しません。".into());
                }
                let applied = self
                    .core
                    .project_state()
                    .applied_event_sequence(&session.journal_id)
                    .map_err(|error| {
                        session.fail();
                        error.to_string()
                    })?;
                let record = session
                    .journal
                    .next_record_after(applied)
                    .map_err(|error| {
                        session.fail();
                        error.to_string()
                    })?;
                record.map(|record| (session.job, session.journal_id.clone(), record))
            };
            let Some((job, journal_id, record)) = next else {
                break;
            };
            let Some(event) = record.event else {
                self.fail_event_journal(job);
                return Err("認識ジョブの終了境界がイベント適用前に現れました。".into());
            };
            let applied = self.core.apply_journaled_event(
                &journal_id,
                record.generation,
                record.sequence,
                event,
            );
            let (_, events) = applied.map_err(|error| {
                self.fail_event_journal(job);
                error.to_string()
            })?;
            self.broadcast(&events);
        }
        Ok(())
    }

    /// レーンの配送を順に反映する（[`Message::AsrWake`]）。一度に [`ASR_WAKE_MAX_ITEMS`] 件・
    /// [`ASR_WAKE_MAX_TIME`] までにして、残りがあれば知らせを自分へ送り直す（GPT-REV-002）。
    /// 溢れて溜まった分を反映する間も、利用者の操作（編集・保存・取り消し）が待たされ続けない。
    /// 知らせの印は立てたままなので、投入側は新しい知らせを送らない（知らせは高々 1 件のまま）。
    fn apply_asr_lane(&mut self) {
        let started = Instant::now();
        for _ in 0..ASR_WAKE_MAX_ITEMS {
            let Some(queued) = self.asr_metrics.take_next() else {
                return;
            };
            let events = self.apply_queued_asr(queued);
            self.broadcast(&events);
            if started.elapsed() >= ASR_WAKE_MAX_TIME {
                break;
            }
        }
        if self.asr_metrics.continue_wake() {
            // Actor 自身が受け口を持っているので送れないことはない。
            let _ = self.sender.send(Message::AsrWake);
        }
    }

    /// レーンの配送をすべて反映する（順序を守る必要のある知らせの前と、終了時）。
    fn drain_asr_lane(&mut self) {
        while let Some(queued) = self.asr_metrics.take_next() {
            let events = self.apply_queued_asr(queued);
            self.broadcast(&events);
        }
    }

    /// 本文を手放した配送をジャーナルから読み戻す（[`AsrLane`]）。
    fn replay_spilled(&self, receipt: &engine::JournalReceipt) -> Result<Delivery, String> {
        let mut active = self
            .engine
            .journal
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let event = read_spilled_event(active.as_mut(), receipt)?;
        self.asr_metrics.replayed.fetch_add(1, Ordering::AcqRel);
        Ok(Delivery::Event(event))
    }

    fn apply_queued_asr(&mut self, mut queued: QueuedAsr) -> Vec<CoreEvent> {
        let receipt = queued.journal_receipt.take();

        // A delayed callback can outlive its Job. Validate its identity once, before
        // branching on the payload, so every receipt-bearing path uses the same gate.
        if let Some(receipt) = receipt.as_ref() {
            // A cancellation marks the job as cancelling before the feeder's final
            // drain. Journal receipts already accepted by the adapter still belong to that
            // job and must be applied before JobFinished closes the durable boundary.
            let current_job = self
                .core
                .current_job_for_journal()
                .map(|job| (job.id, job.generation.0));
            if !receipt_targets_current_job(receipt, current_job) {
                queued.mark_applied(true);
                return Vec::new();
            }
        }

        let delivery = match (queued.delivery.take(), receipt.as_ref()) {
            (Some(delivery), _) => *delivery,
            (None, Some(receipt)) => match self.replay_spilled(receipt) {
                Ok(delivery) => delivery,
                Err(reason) => {
                    self.fail_event_journal(receipt.job);
                    return self
                        .core
                        .apply_delivery(Delivery::Failed(asr_adapter::AsrError::Load(reason)));
                }
            },
            (None, None) => unreachable!("本文を手放すのは受領番号のある配送だけ"),
        };

        match (receipt, delivery) {
            (Some(receipt), Delivery::Event(event)) => {
                let receipt_matches_active_session = self
                    .engine
                    .journal
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .as_ref()
                    .is_some_and(|session| {
                        session.job == receipt.job
                            && session.generation == receipt.generation
                            && session.journal_id == receipt.journal_id
                    });
                if !receipt_matches_active_session {
                    self.fail_event_journal(receipt.job);
                    return self.core.apply_delivery(Delivery::Failed(
                        asr_adapter::AsrError::Load(
                            "認識イベントの受領情報が現在の耐久ジャーナルと一致しません。".into(),
                        ),
                    ));
                }
                match self.core.apply_journaled_event(
                    &receipt.journal_id,
                    receipt.generation,
                    receipt.sequence,
                    event,
                ) {
                    Ok((_, events)) => {
                        queued.mark_applied(false);
                        events
                    }
                    Err(error) => {
                        self.fail_event_journal(receipt.job);
                        self.core
                            .apply_delivery(Delivery::Failed(asr_adapter::AsrError::Load(format!(
                                "耐久ジャーナルのイベントをCoreへ適用できません: {error}"
                            ))))
                    }
                }
            }
            (Some(receipt), _) => {
                self.fail_event_journal(receipt.job);
                self.core
                    .apply_delivery(Delivery::Failed(asr_adapter::AsrError::Load(
                        "耐久ジャーナルの受領情報とイベント形式が一致しません。".into(),
                    )))
            }
            (None, delivery) => {
                let stale = queued
                    .generation
                    .is_some_and(|generation| generation != self.engine.generation());
                let events = if stale {
                    Vec::new()
                } else {
                    self.engine_delivery(queued.generation, delivery)
                };
                queued.mark_applied(stale);
                events
            }
        }
    }

    fn fail_event_journal(&mut self, job: JobId) {
        let active = self
            .engine
            .journal
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some(session) = active.as_ref().filter(|session| session.job == job) {
            session.fail();
        }
    }

    fn open_event_journal(
        &mut self,
        job: JobId,
        generation: u64,
        signal: engine::JournalFailureSignal,
    ) -> Result<(), String> {
        let asr_dir = self.maintenance.asr_dir().ok_or_else(|| {
            "認識イベントの耐久ジャーナルを利用できません。アプリ管理領域を確認してください。"
                .to_owned()
        })?;
        let mut active = self
            .engine
            .journal
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if active.is_some() {
            return Err("前の認識ジャーナルが閉じられていません。".into());
        }
        let project_id = self.core.project_state().project_id().to_string();
        let journal = engine::ActiveJournal::open(
            &asr_dir,
            &project_id,
            job,
            generation,
            self.engine.generation(),
            signal,
        )
        .map_err(|error| format!("認識イベントの保全領域を開けません: {error}"))?;
        *active = Some(journal);
        Ok(())
    }

    fn close_event_journal(&mut self, job: JobId) {
        let mut active = self
            .engine
            .journal
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if active.as_ref().is_some_and(|session| session.job == job) {
            active.take();
        }
    }

    /// Reap completed recognition feeder workers without blocking the actor.
    fn reap_feed_workers(&mut self) {
        reap_finished_workers(&mut self.feed_workers, "音声認識供給スレッド");
    }

    /// 保存ワーカーの完了を回収する。Saved 通知は mailbox に残して Actor が処理する。
    fn reap_save_workers(&mut self) {
        reap_finished_workers(&mut self.save_workers, "プロジェクト保存スレッド");
    }

    /// 完了済み録音停止スレッドを回収する。未完了スレッドには join しない。
    /// 録音開始・停止のたびと通常メッセージ処理時に呼び、JoinHandle を蓄積させない。
    fn reap_recording_stops(&mut self) {
        reap_finished_recording_workers(&mut self.recording_stops);
    }

    /// 文書が替わったら再生を止める。
    /// コマンドの後始末（ロック・再生・バックアップの一覧）をして応答し、イベントを配る。
    fn complete_command(
        &mut self,
        result: CommandResult,
        mut events: Vec<CoreEvent>,
        reply: &Sender<CommandResult>,
    ) {
        // 別のプロジェクトになったら編集ロックを手放す。
        self.sync_lock();
        if matches!(result, CommandResult::Accepted) {
            // 編集で再生対象の Segment が消えた・範囲が変わった。
            let (more, actions) = self.core.playback_after_change();
            events.extend(more);
            events.extend(self.perform(actions));
            // 別のプロジェクトになったらバックアップの一覧も替わる。
            events.extend(self.refresh_backups());
        }
        // 結果を先に返し、イベントは同じスレッドで投入順に配る。
        let _ = reply.send(result);
        self.broadcast(&events);
    }

    fn stop_after(
        &mut self,
        outcome: (CommandResult, Vec<CoreEvent>),
    ) -> (CommandResult, Vec<CoreEvent>) {
        if matches!(outcome.0, CommandResult::Accepted) {
            self.perform(vec![PlaybackAction::Stop]);
        }
        outcome
    }

    fn input_device_list(&self) -> Result<Vec<audio::InputDevice>, String> {
        match &self.services.microphone {
            Some(microphone) => microphone.devices(),
            None => Err("録音機能がありません。".into()),
        }
    }

    /// Start a user-confirmed restart recovery for one exact journal ID from the
    /// current project's read-only inspection catalog. The actor remains the sole writer.
    #[allow(clippy::too_many_lines)] // Identity checks and lifecycle-specific setup stay adjacent.
    fn recover_asr_journal(&mut self, journal_id: &str) -> (CommandResult, Vec<CoreEvent>) {
        let reject = |code, message: String| (CommandResult::rejected(code, message), Vec::new());
        if self.pending_recovery.is_some() {
            return reject(RejectCode::Locked, "別のASR復旧処理が進行中です。".into());
        }
        let project = self.core.project_state();
        let Some(project_path) = project.path().map(Path::to_path_buf) else {
            return reject(
                RejectCode::ProjectUnreadable,
                "保存済みプロジェクトを開いてください。".into(),
            );
        };
        if self.held_lock.as_ref().map(|(path, _)| path) != Some(&project_path) {
            return reject(
                RejectCode::Locked,
                "プロジェクトの編集ロックを保持していないため復旧できません。".into(),
            );
        }
        if self.core.read_only_rejection(&Command::Save).is_some()
            || project.is_dirty()
            || project.is_saving()
            || self.core.recording.is_some()
            || self.core.recognition.job.is_some()
            || self.core.recognition.rerecognition.is_some()
            || self.pending_terminal.is_some()
            || self.pending_start.is_some()
            || self.core.audio_tail_rejection().is_some()
        {
            return reject(
                RejectCode::Locked,
                "復旧には、書き込み可能で未変更かつ録音・認識・保存中でないプロジェクトが必要です。".into(),
            );
        }
        let Some(directory) = self
            .maintenance
            .asr_dir()
            .map(|dir| engine::journal_dir(&dir))
        else {
            return reject(
                RejectCode::FileAccess,
                "ASRジャーナルの保存場所を利用できません。".into(),
            );
        };
        let project_id = project.project_id().to_string();
        let candidates =
            match asr_adapter::discover_owned_journals_for_project(&directory, &project_id) {
                Ok(candidates) => candidates,
                Err(error) => {
                    return reject(
                        RejectCode::FileAccess,
                        format!("復旧候補を検査できません: {error}"),
                    );
                }
            };
        let Some(candidate) = candidates
            .into_iter()
            .find(|candidate| candidate.journal_id == journal_id)
        else {
            return reject(
                RejectCode::StaleRevision,
                "指定された復旧候補は見つからないか、既に変更されています。".into(),
            );
        };
        let bindings = match project.journal_recovery_bindings() {
            Ok(bindings) => bindings,
            Err(error) => {
                return reject(
                    RejectCode::ProjectUnreadable,
                    format!("復旧バインディングを読み取れません: {error}"),
                );
            }
        };
        let Some(binding) = bindings
            .into_iter()
            .find(|binding| binding.journal_id == journal_id)
        else {
            return reject(
                RejectCode::ProjectUnreadable,
                "このジャーナルはプロジェクトに永続化された所有情報と結び付いていません。安全のため復旧しません。".into(),
            );
        };
        if candidate.session_id.as_deref() != Some(binding.session_id.as_str())
            || candidate.owner.project_id != binding.project_id
            || candidate.owner.job_id != binding.job_id
            || candidate.owner.generation != binding.generation
            || binding.project_id != project_id
        {
            return reject(
                RejectCode::ProjectUnreadable,
                "ジャーナルの所有者・セッション情報がプロジェクトの復旧情報と一致しません。".into(),
            );
        }
        if binding.content_epoch.as_deref().is_none()
            || project
                .content_epoch()
                .ok()
                .flatten()
                .map(|epoch| epoch.to_string())
                != binding.content_epoch
            || binding.replay_policy != vdoc::RecoveryReplayPolicy::AppendOnly
            || !matches!(
                binding.lifecycle,
                vdoc::RecoveryLifecycle::Active
                    | vdoc::RecoveryLifecycle::Interrupted
                    | vdoc::RecoveryLifecycle::Completed
            )
        {
            return reject(
                RejectCode::StaleRevision,
                "文書世代・復旧方式・Lifecycleが復旧条件を満たしません。".into(),
            );
        }
        let cursor = match project.applied_event_sequence(journal_id) {
            Ok(cursor) => cursor,
            Err(error) => {
                return reject(
                    RejectCode::ProjectUnreadable,
                    format!("適用済みカーソルを読み取れません: {error}"),
                );
            }
        };
        let reader =
            match asr_adapter::open_owned_journal_reader(&candidate.path, &candidate.owner, cursor)
            {
                Ok(reader) => reader,
                Err(error) => {
                    return reject(
                        RejectCode::FileAccess,
                        format!("ジャーナルの再検証に失敗しました: {error}"),
                    );
                }
            };
        if cursor >= reader.last_sequence() {
            return reject(
                RejectCode::StaleRevision,
                "指定されたジャーナルの全レコードは既に適用済みです。再適用しません。".into(),
            );
        }
        if reader.journal_id() != journal_id
            || reader.session_id() != Some(binding.session_id.as_str())
            || reader.snapshot_applied_sequence() != cursor
        {
            return reject(
                RejectCode::StaleRevision,
                "検査後にジャーナルの識別情報またはカーソルが変化しました。".into(),
            );
        }
        // Invalidate any project-open worker that started before this transaction.
        self.open_generation = self.open_generation.wrapping_add(1);
        let plan = if binding.lifecycle == vdoc::RecoveryLifecycle::Active {
            match self.core.stage_interrupted_journal_plan(&binding, reader) {
                Ok(plan) => plan,
                Err(error) => {
                    return reject(
                        RejectCode::ProjectUnreadable,
                        format!("中断境界を確定できません: {error}"),
                    );
                }
            }
        } else {
            drop(reader);
            match self
                .core
                .open_journal_recovery_plan(&candidate.path, &binding)
            {
                Ok(plan) => plan,
                Err(error) => {
                    return reject(
                        RejectCode::ProjectUnreadable,
                        format!("復旧計画を再検証できません: {error}"),
                    );
                }
            }
        };
        let token = self.next_recovery_token;
        self.next_recovery_token = self.next_recovery_token.wrapping_add(1).max(1);
        let boundary_save = binding.lifecycle == vdoc::RecoveryLifecycle::Active;
        self.pending_recovery = Some(PendingJournalRecovery {
            token,
            project_id,
            plan,
            boundary_save,
        });
        if boundary_save {
            let (result, events) =
                self.save_with_purpose(None, SavePurpose::RecoveryBoundary(token));
            if !matches!(result, CommandResult::Accepted) {
                self.pending_recovery = None;
                return (result, events);
            }
            (CommandResult::Accepted, events)
        } else {
            (CommandResult::Accepted, self.replay_pending_journal(token))
        }
    }

    /// Replay records sequentially while the plan retains the validated shared journal lock.
    /// Any failure leaves the source journal and owner sidecar untouched.
    fn replay_pending_journal(&mut self, token: u64) -> Vec<CoreEvent> {
        let Some(pending) = self.pending_recovery.as_ref() else {
            return Vec::new();
        };
        if pending.token != token
            || pending.project_id != self.core.project_state().project_id().to_string()
        {
            self.pending_recovery = None;
            return vec![restart_recovery_notice(
                "asrRecoveryFailed",
                "復旧中にプロジェクトが切り替わったため処理を中止しました。元ジャーナルは保持しています。".into(),
            )];
        }
        let mut events = Vec::new();
        if let Some(pending) = self.pending_recovery.as_mut()
            && let Err(error) = self.core.restore_recovery_context(&mut pending.plan)
        {
            self.pending_recovery = None;
            return vec![restart_recovery_notice(
                "asrRecoveryFailed",
                format!(
                    "ASRジャーナルの読み取りを中止しました: {error}。元ジャーナルは保持しています。"
                ),
            )];
        }
        let mut processed = 0_usize;
        loop {
            let next = if let Some(pending) = self.pending_recovery.as_mut() {
                pending.plan.next_record()
            } else {
                events.push(restart_recovery_notice(
                    "asrRecoveryFailed",
                    "復旧計画が失われたため処理を中止しました。元ジャーナルは保持しています。"
                        .into(),
                ));
                return events;
            };
            match next {
                Ok(Some(record)) => {
                    let result = {
                        let pending = self
                            .pending_recovery
                            .as_ref()
                            .expect("pending recovery remains present");
                        self.core
                            .apply_recovered_journal_record(&pending.plan, record)
                    };
                    match result {
                        Ok((_, mut applied_events)) => {
                            events.append(&mut applied_events);
                            processed += 1;
                            if processed >= MAX_RECORDS_PER_TURN {
                                if self.sender.send(Message::ContinueRecovery(token)).is_err() {
                                    self.pending_recovery = None;
                                    events.push(restart_recovery_notice(
                                        "asrRecoveryFailed",
                                        "復旧処理を継続できませんでした。元ジャーナルは保持しています。".into(),
                                    ));
                                }
                                return events;
                            }
                        }
                        Err(error) => {
                            self.pending_recovery = None;
                            events.push(restart_recovery_notice(
                                "asrRecoveryFailed",
                                format!(
                                    "ASRジャーナルの再適用を中止しました: {error}。未確定データと元ジャーナルは保持しています。"
                                ),
                            ));
                            return events;
                        }
                    }
                }
                Ok(None) => break,
                Err(error) => {
                    self.pending_recovery = None;
                    events.push(restart_recovery_notice(
                        "asrRecoveryFailed",
                        format!("ASRジャーナルの読み取りを中止しました: {error}。元ジャーナルは保持しています。"),
                    ));
                    return events;
                }
            }
        }
        let (result, mut save_events) =
            self.save_with_purpose(None, SavePurpose::RecoveryFinal(token));
        events.append(&mut save_events);
        if !matches!(result, CommandResult::Accepted) {
            self.pending_recovery = None;
            events.push(restart_recovery_notice(
                "asrRecoveryFailed",
                "再適用した内容を保存できませんでした。元ジャーナルは保持しています。".into(),
            ));
        }
        events
    }

    fn verify_pending_recovery_save(
        &mut self,
        token: u64,
        boundary: bool,
        result: &Result<vdoc::SaveOutcome, vdoc::VdocError>,
    ) -> Result<(), String> {
        let pending = self
            .pending_recovery
            .as_mut()
            .ok_or_else(|| "復旧トランザクションがありません。".to_owned())?;
        if pending.token != token
            || pending.project_id != self.core.project_state().project_id().to_string()
            || pending.boundary_save != boundary
        {
            return Err("復旧トランザクションの識別情報が一致しません。".into());
        }
        let outcome = result.as_ref().map_err(std::string::ToString::to_string)?;
        if boundary {
            self.core
                .verify_interrupted_recovery_save(outcome, &mut pending.plan)
                .map_err(|error| error.to_string())
        } else {
            self.core
                .verify_recovered_journal_save(outcome, &pending.plan)
                .map_err(|error| error.to_string())
        }
    }

    fn finish_recovery_save(
        &mut self,
        token: u64,
        boundary: bool,
        verified: Result<(), String>,
    ) -> Vec<CoreEvent> {
        match verified {
            Ok(()) if boundary => {
                if let Some(pending) = self.pending_recovery.as_mut()
                    && pending.token == token
                {
                    pending.boundary_save = false;
                }
                self.replay_pending_journal(token)
            }
            Ok(()) => {
                self.pending_recovery = None;
                self.inspect_startup_asr_recovery();
                let mut message = "ASRジャーナルの再適用と最終スナップショットの永続化・再検証が完了しました。元ジャーナルは保全のため保持しています。".to_owned();
                if self.core.resume_position().is_some() {
                    message.push_str("残りの音声は「続きから文字起こし」で文字にできます。");
                }
                vec![restart_recovery_completed("asrRecoveryCompleted", message)]
            }
            Err(reason) => {
                self.pending_recovery = None;
                vec![restart_recovery_notice(
                    "asrRecoveryFailed",
                    format!(
                        "復旧スナップショットの検証に失敗しました: {reason}。元ジャーナルは保持しています。"
                    ),
                )]
            }
        }
    }

    #[allow(clippy::too_many_lines)] // コマンドの種類ごとの振り分け（処理は各モジュール）
    fn execute(&mut self, command: &Command) -> (CommandResult, Vec<CoreEvent>) {
        match command {
            Command::ImportAudio { path } => self.import_audio(path),
            Command::ExportAudio { path } => self.export_audio(path),
            Command::RequestInputDevices => {
                self.input_devices_requested = true;
                let list = self.input_device_list();
                (
                    CommandResult::Accepted,
                    vec![self.core.input_devices_event(&list)],
                )
            }
            Command::SetInputDevice { device_id } => {
                // 確認中のデバイスは変えた後のものではないので止める。
                let _ = self.end_level_test_events();
                let list = self.input_device_list();
                self.core.set_input_device(device_id.as_deref(), &list)
            }
            Command::SetInputChannels { channels } => {
                let _ = self.end_level_test_events();
                let list = self.input_device_list();
                self.core.set_input_channels(channels.as_deref(), &list)
            }
            Command::SetInputLevelTest { active } => self.set_level_test(*active),
            Command::InspectAudio { path } => (
                CommandResult::Accepted,
                vec![CoreEvent::AudioInspected {
                    inspection: crate::import_check::inspect_audio(path),
                }],
            ),
            Command::NewProject { discard_unsaved } | Command::CloseProject { discard_unsaved } => {
                let outcome = self.core.new_project(discard_unsaved.unwrap_or(false));
                self.stop_after(outcome)
            }
            Command::OpenProject {
                path,
                discard_unsaved,
            } => self.open_project(path, discard_unsaved.unwrap_or(false)),
            Command::ForgetRecentProject { path } => self.forget_recent(path),
            Command::RefreshRecentProjects => (CommandResult::Accepted, vec![self.recent_event()]),
            Command::SearchProjects { query } => self.search_projects(query),
            Command::RefreshAsrRecoveryCandidates => {
                self.inspect_startup_asr_recovery();
                (CommandResult::Accepted, Vec::new())
            }
            Command::RecoverAsrJournal { journal_id } => self.recover_asr_journal(journal_id),
            Command::Save => self.save(None),
            Command::SaveAs { path } => self.save(Some(path)),
            Command::RestoreRevision { .. }
            | Command::BackupProject
            | Command::RestoreBackup { .. }
            | Command::SetBackupInterval { .. }
            | Command::SetAutosaveInterval { .. }
            | Command::RecoverLeftover { .. }
            | Command::DiscardLeftover { .. } => self.execute_maintenance(command),
            Command::BackupAppDb => self.start_app_db_backup(true),
            Command::RestoreAppDb { backup_id } => self.restore_app_db(backup_id),
            Command::StartRecognition => self.start_recognition(Core::start_recognition, true),
            Command::RequestReRecognition { chunk_ids } => {
                self.start_recognition(|core| core.request_rerecognition(chunk_ids), false)
            }
            Command::MergeChunks { chunk_ids, .. }
                if chunk_ids.len() >= 2
                    && self.services.recognizer.is_some()
                    && self.core.merge_rerecognizes() =>
            {
                self.start_recognition(|core| core.merge_chunks_and_rerecognize(chunk_ids), false)
            }
            Command::ReRecognizeRange { from, to } => {
                self.start_recognition(|core| core.rerecognize_range(*from, *to), false)
            }
            Command::ApplyRecovery {
                recovery_id,
                discard_unsaved,
            } => {
                let outcome = if self.core.is_edit_recovery(recovery_id) {
                    self.apply_edit_recovery(recovery_id, discard_unsaved.unwrap_or(false))
                } else {
                    self.apply_recovery(recovery_id, discard_unsaved.unwrap_or(false))
                };
                self.stop_after(outcome)
            }
            Command::DeleteRecovery { recovery_id } if self.core.is_edit_recovery(recovery_id) => {
                self.delete_edit_recovery(recovery_id)
            }
            Command::DeleteRecovery { recovery_id } => {
                let path = match self.core.deletable_recovery(recovery_id) {
                    Ok(path) => path,
                    Err(rejected) => return (rejected, Vec::new()),
                };
                match std::fs::remove_file(&path)
                    .and_then(|()| remove_if_exists(&audio::gaps_path(&path)))
                {
                    Ok(()) => (
                        CommandResult::Accepted,
                        self.core.recovery_deleted(recovery_id),
                    ),
                    Err(e) => (
                        CommandResult::rejected(
                            RejectCode::FileAccess,
                            format!("録音ファイルを消せません: {e}"),
                        ),
                        Vec::new(),
                    ),
                }
            }
            Command::MoveChunkBoundary { chunk_id, to } => {
                self.start_recognition(|core| core.move_chunk_boundary(chunk_id, *to), false)
            }
            Command::StartRecording => {
                let outcome = self.start_recording();
                self.stop_after(outcome)
            }
            Command::SetPlaybackMode { mode } => {
                if *mode == PlaybackMode::Playing && self.services.player.is_none() {
                    return unavailable("再生機能がありません（再生デバイスがありません）。");
                }
                let outcome = self.core.set_playback_mode(*mode);
                self.show_resting_position(&outcome.0);
                self.finish_playback(outcome)
            }
            Command::SetLoop { mode } => {
                let outcome = self.core.set_loop(*mode);
                self.finish_playback(outcome)
            }
            Command::SetLoopPoints { a, b } => {
                let outcome = self.core.set_loop_points(*a, *b);
                self.finish_playback(outcome)
            }
            Command::SetLoopSegment { segment_id } => {
                let outcome = self.core.set_loop_segment(segment_id);
                self.finish_playback(outcome)
            }
            Command::Seek { position } => {
                let outcome = self.core.seek(*position);
                self.show_resting_position(&outcome.0);
                self.finish_playback(outcome)
            }
            Command::SetRate { rate } => {
                let outcome = self.core.set_playback_rate(*rate);
                self.finish_playback(outcome)
            }
            Command::SetVolume { volume } => {
                let outcome = self.core.set_playback_volume(*volume);
                self.finish_playback(outcome)
            }
            Command::PauseRecording | Command::ResumeRecording => {
                let paused = matches!(command, Command::PauseRecording);
                let outcome = self.core.set_recording_paused(paused);
                if matches!(outcome.0, CommandResult::Accepted)
                    && let Some(recorder) = &self.recorder
                {
                    recorder.set_paused(paused);
                }
                outcome
            }
            Command::StopRecording => {
                let outcome = self.core.stop_recording();
                if matches!(outcome.0, CommandResult::Accepted) {
                    self.finish_recording();
                }
                outcome
            }
            Command::RefreshVoiceprints
            | Command::EnrollVoiceprint { .. }
            | Command::RenameVoiceprint { .. }
            | Command::SetVoiceprintActive { .. }
            | Command::DeleteVoiceprint { .. }
            | Command::BackupVoiceprints { .. }
            | Command::RestoreVoiceprints { .. } => self.execute_voiceprint(command),
            Command::EnqueueBatch { .. }
            | Command::PauseBatch
            | Command::ResumeBatch
            | Command::CancelBatchJob { .. }
            | Command::CancelBatch
            | Command::RetryBatchJob { .. }
            | Command::RetryFailedBatch
            | Command::RelocateBatchInput { .. }
            | Command::RemoveBatchJob { .. } => self.execute_batch(command),
            Command::CancelJob { job_id } => {
                let mut events = Vec::new();
                let owns_active_job = self
                    .core
                    .current_job()
                    .is_some_and(|job| job.id.to_string() == job_id.0);
                if owns_active_job {
                    // 開始前の保存中（`pending_start`）なら供給はまだ無い。保存が終わったときに
                    // `finish_pending_recognition_start` が取り消しとして終わらせる。
                    // Cancel the recognizer before releasing the feeder. The Recognizer
                    // contract guarantees cancel() is non-blocking and suppresses later
                    // callbacks; stopping the feeder first could let its final drain race
                    // ahead of cancel(), then enqueue JobFinished before cancel callbacks.
                    if let Err(error) = cancel_recognizer_and_stop_feeder(
                        self.services.recognizer.as_deref(),
                        self.feeding.as_ref(),
                    ) {
                        eprintln!("app-core: 認識の取り消しに失敗: {error}");
                    }
                }
                let (result, more) = self.core.cancel_job(job_id);
                events.extend(more);
                (result, events)
            }
            other => self.core.execute(other),
        }
    }

    /// 認識（全体・再認識）を始め、供給スレッドを起こす。
    fn start_recognition(
        &mut self,
        start: impl FnOnce(&mut Core) -> Result<StartedJob, CommandResult>,
        journal_events: bool,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let Some(recognizer) = self.services.recognizer.clone() else {
            return unavailable("音声認識を使えません（ASRライブラリ未設定）。");
        };
        let durable_start = journal_events && self.services.engines.is_some();
        let target = match self.recognition_start_target(durable_start) {
            Ok(target) => target,
            Err(rejected) => return (rejected, Vec::new()),
        };
        let (job, input, mut events) = match start(&mut self.core) {
            Ok(started) => started,
            Err(rejected) => return (rejected, Vec::new()),
        };
        if self.core.stop_playback_in_lock() {
            self.perform(vec![PlaybackAction::Stop]);
            events.push(self.core.playback_event());
        }
        let journal_signal = engine::JournalFailureSignal::default();
        if durable_start {
            return self.begin_durable_recognition_start(
                job,
                input,
                recognizer,
                journal_signal,
                events,
                target.expect("durable start captured project target"),
            );
        }
        self.spawn_recognition_feeder(job, input, recognizer, &journal_signal, events)
    }

    fn recognition_start_target(
        &self,
        durable_start: bool,
    ) -> Result<Option<RecognitionStartTarget>, CommandResult> {
        if !durable_start {
            return Ok(None);
        }
        let project = self.core.project_state();
        let Some(path) = project.path().map(Path::to_path_buf) else {
            return Err(CommandResult::rejected(
                RejectCode::SaveLocationRequired,
                "認識を開始する前にプロジェクトを .vdoc として保存してください。",
            ));
        };
        if let Some(reason) = self.core.read_only() {
            return Err(CommandResult::rejected(
                RejectCode::Locked,
                format!("読み取り専用プロジェクトでは耐久認識を開始できません: {reason}"),
            ));
        }
        if project.is_saving() {
            return Err(CommandResult::rejected(
                RejectCode::Saving,
                "保存中は認識を開始できません。",
            ));
        }
        let Some(revision) = project.base_revision() else {
            return Err(CommandResult::rejected(
                RejectCode::SaveLocationRequired,
                "保存済みの文書 Revision がありません。先に .vdoc を保存してください。",
            ));
        };
        Ok(Some(RecognitionStartTarget {
            project_path: path,
            document_revision: revision.as_str().to_owned(),
        }))
    }

    fn begin_durable_recognition_start(
        &mut self,
        job: crate::recognition::ActiveJob,
        input: RecognitionInput,
        recognizer: Arc<dyn Recognizer>,
        journal_signal: engine::JournalFailureSignal,
        mut events: Vec<CoreEvent>,
        target: RecognitionStartTarget,
    ) -> (CommandResult, Vec<CoreEvent>) {
        if let Err(reason) =
            self.open_event_journal(job.id, job.generation.0, journal_signal.clone())
        {
            events.extend(self.core.finish_job(job.id, Some(reason.clone())));
            return (
                CommandResult::rejected(RejectCode::FileAccess, reason),
                events,
            );
        }
        let (journal_id, session_id) = {
            let active = self
                .engine
                .journal
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            let Some(active) = active.as_ref().filter(|active| active.job == job.id) else {
                let reason = "認識ジャーナルの開始情報を確認できません。".to_owned();
                drop(active);
                self.close_event_journal(job.id);
                events.extend(self.core.finish_job(job.id, Some(reason.clone())));
                return (
                    CommandResult::rejected(RejectCode::FileAccess, reason),
                    events,
                );
            };
            (active.journal_id.clone(), active.session_id.clone())
        };
        let project_id = self.core.project_state().project_id().to_string();
        let content_epoch = match self.core.ensure_content_epoch() {
            Ok(epoch) => epoch,
            Err(error) => {
                let reason = format!("認識の内容世代を確認できません: {error}");
                self.close_event_journal(job.id);
                events.extend(self.core.finish_job(job.id, Some(reason.clone())));
                return (
                    CommandResult::rejected(RejectCode::FileAccess, reason),
                    events,
                );
            }
        };
        let binding = vdoc::JournalRecoveryBinding::new(vdoc::JournalRecoveryBindingInput {
            journal_id: journal_id.clone(),
            project_id: project_id.clone(),
            job_id: job.id.to_string(),
            generation: job.generation.0,
            session_id: session_id.clone(),
            document_revision: target.document_revision.clone(),
            lifecycle: vdoc::RecoveryLifecycle::Active,
            replay_policy: vdoc::RecoveryReplayPolicy::AppendOnly,
            terminal_sequence: None,
        })
        .map(|binding| binding.with_content_epoch(content_epoch));
        let binding = match binding {
            Ok(binding) => binding,
            Err(error) => {
                let reason = format!("認識の復旧情報を構築できません: {error}");
                self.close_event_journal(job.id);
                events.extend(self.core.finish_job(job.id, Some(reason.clone())));
                return (
                    CommandResult::rejected(RejectCode::FileAccess, reason),
                    events,
                );
            }
        };
        if let Err(error) = self.core.upsert_journal_recovery_binding(binding) {
            let reason = format!("認識の復旧情報を登録できません: {error}");
            self.close_event_journal(job.id);
            events.extend(self.core.finish_job(job.id, Some(reason.clone())));
            return (
                CommandResult::rejected(RejectCode::FileAccess, reason),
                events,
            );
        }
        let token = self.next_start_token;
        self.next_start_token = self.next_start_token.wrapping_add(1).max(1);
        self.pending_start = Some(PendingRecognitionStart {
            token,
            job: job.id,
            generation: job.generation.0,
            engine_generation: self.engine.generation(),
            project_id,
            project_path: target.project_path,
            core_revision: self.core.revision(),
            document_revision: target.document_revision,
            journal_id,
            session_id,
            input,
            recognizer,
            signal: journal_signal,
        });
        let (result, save_events) = self.save_for_recognition_start(token);
        events.extend(save_events);
        if !matches!(result, CommandResult::Accepted) {
            events.extend(self.abort_pending_recognition_start(
                token,
                "認識開始前の保存を開始できませんでした。",
            ));
            return (result, events);
        }
        (CommandResult::Accepted, events)
    }

    fn save_for_recognition_start(&mut self, token: u64) -> (CommandResult, Vec<CoreEvent>) {
        self.save_with_purpose(None, SavePurpose::RecognitionStart(token))
    }

    fn abort_pending_recognition_start(&mut self, token: u64, reason: &str) -> Vec<CoreEvent> {
        let Some(pending) = self.pending_start.take() else {
            return Vec::new();
        };
        if pending.token != token {
            self.pending_start = Some(pending);
            return Vec::new();
        }
        pending.signal.accept_events.store(false, Ordering::Release);
        pending.signal.failed.store(true, Ordering::Release);
        pending.recognizer.drain_events();
        self.close_event_journal(pending.job);
        self.core.finish_job(pending.job, Some(reason.to_owned()))
    }

    fn finish_pending_recognition_start(
        &mut self,
        token: u64,
        durability_confirmed: bool,
    ) -> Vec<CoreEvent> {
        let Some(pending) = self.pending_start.take() else {
            return Vec::new();
        };
        if pending.token != token {
            self.pending_start = Some(pending);
            return Vec::new();
        }
        // 保存中に止められた: 何も渡さずに終える。保存済みの Active の復旧情報も Cancelled にする
        // （残すと、次の起動で中断した認識として復旧を勧めてしまう）。
        if durability_confirmed
            && self
                .core
                .current_job_for_journal()
                .is_some_and(|job| job.id == pending.job && job.cancelling)
        {
            return self.end_job(pending.job, None, true);
        }
        let job_matches = self
            .core
            .current_job()
            .is_some_and(|job| job.id == pending.job && job.generation.0 == pending.generation);
        let journal_matches = self
            .engine
            .journal
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .is_some_and(|active| {
                active.job == pending.job
                    && active.generation == pending.generation
                    && active.engine_generation == pending.engine_generation
                    && active.journal_id == pending.journal_id
                    && active.session_id == pending.session_id
            });
        let binding_matches = self
            .core
            .project_state()
            .journal_recovery_bindings()
            .is_ok_and(|bindings| {
                bindings.iter().any(|binding| {
                    binding.journal_id == pending.journal_id
                        && binding.project_id == pending.project_id
                        && binding.job_id == pending.job.to_string()
                        && binding.generation == pending.generation
                        && binding.session_id == pending.session_id
                        && binding.document_revision == pending.document_revision
                        && binding.lifecycle == vdoc::RecoveryLifecycle::Active
                        && binding.terminal_sequence.is_none()
                })
            });
        let identity_matches = self.core.project_state().project_id().to_string()
            == pending.project_id
            && self.core.project_state().path() == Some(pending.project_path.as_path())
            && self.core.revision() == pending.core_revision
            && self.engine.generation() == pending.engine_generation
            && self.core.engine_usable()
            && job_matches
            && journal_matches
            && binding_matches;
        if !durability_confirmed || !identity_matches {
            pending.signal.accept_events.store(false, Ordering::Release);
            pending.signal.failed.store(true, Ordering::Release);
            pending.signal.stop.store(true, Ordering::Release);
            pending.recognizer.drain_events();
            self.close_event_journal(pending.job);
            if !durability_confirmed {
                self.core.mark_changed();
            }
            let reason = if durability_confirmed {
                "保存完了時に認識開始対象が変わっていたため、認識は開始していません。"
            } else {
                "認識開始前の .vdoc 保存の永続化を確認できませんでした。認識は開始していません。"
            };
            return self.core.finish_job(pending.job, Some(reason.into()));
        }
        let signal = pending.signal.clone();
        self.spawn_recognition_feeder(
            crate::recognition::ActiveJob {
                id: pending.job,
                generation: domain::Generation(pending.generation),
                cancelling: false,
            },
            pending.input,
            pending.recognizer,
            &signal,
            Vec::new(),
        )
        .1
    }

    fn spawn_recognition_feeder(
        &mut self,
        job: crate::recognition::ActiveJob,
        input: RecognitionInput,
        recognizer: Arc<dyn Recognizer>,
        journal_signal: &engine::JournalFailureSignal,
        mut events: Vec<CoreEvent>,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let stop = Arc::clone(&journal_signal.stop);
        let finalize_on_stop = Arc::clone(&journal_signal.finalize_on_stop);
        self.feeding = Some(Feeding {
            job: job.id,
            stop: Arc::clone(&stop),
            finalize_on_stop: Arc::clone(&finalize_on_stop),
        });
        let sender = self.sender.clone();
        let generation = self.engine.generation();
        let recognizer_on_spawn_failure = Arc::clone(&recognizer);
        let signal_for_worker = (*journal_signal).clone();
        let input_mode = self.core.rerecognition_input_mode();
        let spawned = thread::Builder::new()
            .name("asr-feed".into())
            .spawn(move || {
                signal_for_worker
                    .accept_events
                    .store(true, Ordering::Release);
                let result = guarded(&sender, generation, || {
                    let damaged = |damage| {
                        let _ = sender.send(Message::AudioDamaged(damage));
                    };
                    if let Some(mode) = &input_mode {
                        recognizer.set_next_input_mode(mode);
                    }
                    let result = feed(
                        recognizer.as_ref(),
                        &input,
                        &stop,
                        &finalize_on_stop,
                        &damaged,
                    );
                    if signal_for_worker.failed.load(Ordering::Acquire) {
                        let _ = recognizer.finish();
                        Err("認識イベントの耐久ジャーナルに書き込めず、認識を停止しました。".into())
                    } else {
                        result
                    }
                });
                drain_recognizer_before_job_finished(
                    recognizer.as_ref(),
                    &sender,
                    generation,
                    job.id,
                    result,
                );
            });
        match spawned {
            Ok(worker) => self.feed_workers.push(worker),
            Err(error) => {
                journal_signal.accept_events.store(false, Ordering::Release);
                journal_signal.failed.store(true, Ordering::Release);
                self.feeding = None;
                recognizer_on_spawn_failure.drain_events();
                self.close_event_journal(job.id);
                events.extend(self.core.finish_job(job.id, Some(error.to_string())));
                return (CommandResult::Accepted, events);
            }
        }
        (CommandResult::Accepted, events)
    }

    fn finish_playback(
        &mut self,
        (result, mut events, actions): (CommandResult, Vec<CoreEvent>, Vec<PlaybackAction>),
    ) -> (CommandResult, Vec<CoreEvent>) {
        events.extend(self.perform(actions));
        (result, events)
    }

    /// 再生器に行わせる。音声を開けなければ再生を止めた知らせを返す。
    fn perform(&mut self, actions: Vec<PlaybackAction>) -> Vec<CoreEvent> {
        let mut events = Vec::new();
        let Some(player) = &self.services.player else {
            return events;
        };
        for action in actions {
            match action {
                PlaybackAction::Play { source, range, at } => match audio::open_source(&source) {
                    Ok(reader) => {
                        player.play_at(reader, play_range(range), at);
                    }
                    Err(e) => {
                        player.stop();
                        events.extend(self.core.playback_failed(&e.to_string()));
                        break;
                    }
                },
                PlaybackAction::SetRange { range, restart } => {
                    player.set_range(play_range(range), restart);
                }
                PlaybackAction::Seek(position) => player.seek(position),
                PlaybackAction::Rate(rate) => player.set_speed(rate),
                PlaybackAction::Volume(volume) => player.set_volume(volume),
                PlaybackAction::Stop => player.stop(),
            }
        }
        events
    }

    /// 止まっているあいだは再生器が位置を知らせないので、次に鳴らし始める位置を画面へ伝える
    /// （停止で戻した位置・一時停止中の頭出し）。
    fn show_resting_position(&mut self, result: &CommandResult) {
        // 断った操作では位置は変わっていない。
        if *result != CommandResult::Accepted {
            return;
        }
        if let Some(position) = self.core.resting_position() {
            self.stream(&position_event(position));
        }
    }

    fn stream(&mut self, event: &StreamEvent) {
        self.streams.retain_mut(|(_, sink)| {
            catch_unwind(AssertUnwindSafe(|| sink(event))).unwrap_or(false)
        });
    }

    fn broadcast(&mut self, events: &[CoreEvent]) {
        if !events.is_empty() {
            self.sinks.retain_mut(|(_, sink)| deliver(sink, events));
        }
    }
}

/// 1 秒ずつ供給する（取り消しを早く反映するため）。最後に確定を待つ。
fn feed(
    recognizer: &dyn Recognizer,
    input: &RecognitionInput,
    stop: &AtomicBool,
    finalize_on_stop: &AtomicBool,
    damaged: &dyn Fn(crate::feeding::Damage),
) -> Result<(), String> {
    let mut proceed = |_| !stop.load(Ordering::Acquire);
    let fed = crate::feeding::supply(recognizer, input, &mut proceed, &|_| {}).map(|damage| {
        if damage.message().is_some() {
            damaged(damage);
        }
    });
    if stop.load(Ordering::Acquire) {
        if finalize_on_stop.load(Ordering::Acquire) {
            // Shutdown is not an explicit cancellation. Flush samples already accepted
            // by the engine so their Final events precede JobFinished.
            recognizer.finish()?;
        }
        return fed;
    }
    fed?;
    recognizer.finish()
}

/// 音声の手元の写しを作れなかった（共有先が切れると音声を読めなくなる）。
fn audio_cache_failed(reason: &str) -> CoreEvent {
    CoreEvent::Notice {
        level: contract::NoticeLevel::Warning,
        code: "audioCacheFailed".into(),
        message: format!(
            "{reason}。音声は .vdoc から直接読みます（保存先との接続が切れると音声を読めなくなります）。"
        ),
    }
}

/// 認識器の呼び出しを panic から守る。落ちたらアクターへ知らせ（作り直す）、失敗として返す。
fn guarded<T>(
    sender: &Sender<Message>,
    generation: u64,
    call: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(call)).unwrap_or_else(|_| {
        let _ = sender.send(Message::EnginePanicked(generation));
        Err("音声認識エンジンが異常終了しました。".into())
    })
}

/// Drain callbacks before publishing the terminal feeder message.
///
/// This preserves FIFO ordering in the Actor mailbox: every callback accepted by
/// the recognizer's drain is enqueued before `JobFinished` can be observed.
fn drain_recognizer_before_job_finished(
    recognizer: &dyn Recognizer,
    sender: &Sender<Message>,
    generation: u64,
    job: JobId,
    result: Result<(), String>,
) {
    let drained = guarded(sender, generation, || {
        recognizer.drain_events();
        Ok(())
    });
    let result = result.and(drained);
    if result.is_ok() {
        let _ = sender.send(Message::InputModeUsed(recognizer.input_mode_used()));
    }
    let _ = sender.send(Message::JobFinished(job, result.err()));
}

/// Cancel the recognizer before releasing the feeder. If cancellation fails, request
/// finalization before publishing stop so accepted samples are not silently discarded.
fn cancel_recognizer_and_stop_feeder(
    recognizer: Option<&dyn Recognizer>,
    feeding: Option<&Feeding>,
) -> Result<(), String> {
    let result = recognizer.map_or(Ok(()), Recognizer::cancel);
    if result.is_err()
        && let Some(feeding) = feeding
    {
        feeding.finalize_on_stop.store(true, Ordering::Release);
    }
    if let Some(feeding) = feeding {
        feeding.stop.store(true, Ordering::Release);
    }
    result
}

fn unavailable(message: &str) -> (CommandResult, Vec<CoreEvent>) {
    (
        CommandResult::rejected(RejectCode::FeatureUnavailable, message),
        Vec::new(),
    )
}

/// Join save workers and apply all completion messages before releasing project ownership.
/// `JobFinished` can enqueue a terminal save, so repeat until the mailbox and worker set are stable.
fn drain_shutdown_save_work(actor: &mut Actor, receiver: &mpsc::Receiver<Message>) {
    let deadline = actor
        .shutdown_deadline
        .unwrap_or_else(|| Instant::now() + shutdown_join_budget());
    loop {
        // 保存が期限までに終わらなければ手放す（書き込みは一時ファイルで、置き換えの前に検証する）。
        if join_workers_by(
            &mut actor.save_workers,
            deadline,
            "プロジェクト保存スレッド",
        ) > 0
        {
            actor.unfinished.save = true;
        }

        let mut processed = false;
        for message in receiver.try_iter() {
            processed = true;
            match message {
                Message::Recording(event) => {
                    let events = actor.recording_event(*event);
                    actor.broadcast(&events);
                }
                Message::AsrWake => actor.drain_asr_lane(),
                Message::JobFinished(job, error) => {
                    actor.drain_asr_lane();
                    actor.job_finished(job, error, false);
                }
                Message::EnginePanicked(generation) => {
                    actor.engine_panicked(generation);
                }
                Message::Saved(done) => {
                    actor.handle(Message::Saved(done));
                }
                Message::ContinueRecovery(token) => {
                    let events = actor.replay_pending_journal(token);
                    actor.broadcast(&events);
                }
                _ => {}
            }
        }

        if !processed && actor.save_workers.is_empty() {
            break;
        }
    }
    // 以後の ASR 配送は受け付けない（レーンに残さない）。
    actor.asr_metrics.close_lane();
}

impl CoreHandle {
    pub fn spawn(core: Core) -> Self {
        let (sender, receiver) = mpsc::channel::<Message>();
        let asr_metrics = Arc::new(AsrMailboxMetrics::default());
        let mut actor = Actor {
            core,
            services: Services::default(),
            sinks: Vec::new(),
            streams: Vec::new(),
            feeding: None,
            pending_start: None,
            pending_terminal: None,
            pending_recovery: None,
            next_start_token: 1,
            next_recovery_token: 1,
            recorder: None,
            reopen: None,
            level_test: None,
            input_devices_requested: false,
            recording_stops: Vec::new(),
            shutdown_deadline: None,
            unfinished: ShutdownUnfinished::default(),
            timers: Arc::default(),
            feed_workers: Vec::new(),
            save_workers: Vec::new(),
            lock_owner: crate::lock::Owner::current(),
            held_lock: None,
            recording_tail: None,
            tail_retrying: false,
            lost_input: None,
            active_markers: Vec::new(),
            catchup: std::collections::VecDeque::new(),
            pending_lock: None,
            journal: edit_journal::JournalState::default(),
            voiceprints: None,
            maintenance: maintenance::Maintenance::default(),
            app_db: app_db::AppDb::default(),
            audio_exporting: false,
            engine: engine::EngineSlot::default(),
            batch: batch::BatchRun::default(),
            open_generation: 0,
            sender: sender.clone(),
            asr_metrics: Arc::clone(&asr_metrics),
        };
        let recognizer_stats = Arc::clone(&actor.engine.shared);
        let worker = thread::Builder::new()
            .name("core-actor".into())
            .spawn(move || {
                for message in &receiver {
                    if !actor.handle(message) {
                        break;
                    }
                    actor.maintain_engine();
                    actor.maintain_batch();
                    actor.reap_save_workers();
                }
                // 終了で止めた録音の末尾と、書けていなかった末尾を最後にもう一度書き足す。
                drain_shutdown_save_work(&mut actor, &receiver);
                // Stop playback before final persistence; recording tails are retried below.
                drop(actor.services.player.take());
                if let Some(tail) = actor.recording_tail.take() {
                    let emergency_dir = actor
                        .services
                        .emergency_dir
                        .clone()
                        .unwrap_or_else(crate::recovery::default_emergency_dir);
                    persist_recording_tail_before_shutdown(&tail, &emergency_dir);
                }
                // Final ASR events and the last audio tail are now reflected in Core/on-disk
                // journals. Persist only after both have been reconciled.
                actor.journal_on_exit();
                actor.backup_on_exit();
                actor.app_db_backup_on_exit();
                // Remove recorder markers before releasing the project lock. Otherwise a
                // new process could open the project and temporarily skip recovery because
                // it observes a marker from a recorder that has already been joined.
                if actor.unfinished.recording {
                    // 録音の停止が終わっていない。占有印を残し、次の起動で録音ファイルを
                    // 「使用中だった」として検査・復旧させる（終わったと見なさない）。
                    eprintln!(
                        "app-core: 録音の停止が期限までに終わりませんでした。録音ファイルの占有印を残して終了します"
                    );
                } else {
                    cleanup_active_markers(&mut actor.active_markers);
                }
                // If an in-flight edit journal did not finish before the deadline, keep the
                // project lock on disk. The stale-owner protocol releases it only after this
                // process exits, preventing another instance from racing a late journal write.
                let hold = ShutdownLockHold {
                    journal_write_pending: actor.journal_write_pending(),
                    recording_unfinished: actor.unfinished.recording,
                    save_unfinished: actor.unfinished.save,
                    markers_left: actor.active_markers.len(),
                };
                release_shutdown_project_lock(&mut actor.held_lock, &actor.lock_owner, hold);
                actor.timers.stop();
                // ここで認識器などの部品を破棄する（キュー済み Final を待つ）。
                drop(actor);
            })
            .expect("コアアクターのスレッドを起動できません");
        Self {
            sender,
            worker: std::sync::Mutex::new(Some(worker)),
            next_subscription_id: AtomicU64::new(1),
            asr_metrics,
            recognizer_stats,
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
        let _ = self.subscribe_tracked(sink);
    }

    /// Register an event sink and return its ID after the actor has installed it.
    pub fn subscribe_tracked(&self, sink: EventSink) -> Option<u64> {
        let id = self.next_subscription_id.fetch_add(1, Ordering::Relaxed);
        let (reply, result) = mpsc::channel();
        self.sender.send(Message::Subscribe(id, sink, reply)).ok()?;
        result.recv().ok()?.then_some(id)
    }

    /// [`Self::subscribe_tracked`] と同じだが、登録が済むのを待たない（アクターが起動の準備中でも、
    /// 呼び出し元の画面のスレッドを止めない）。アクターが止まっていれば `None`。
    pub fn subscribe_posted(&self, sink: EventSink) -> Option<u64> {
        let id = self.next_subscription_id.fetch_add(1, Ordering::Relaxed);
        let (reply, _) = mpsc::channel();
        self.sender.send(Message::Subscribe(id, sink, reply)).ok()?;
        Some(id)
    }

    /// [`Self::subscribe_posted`] の高頻度ストリーム版。
    pub fn subscribe_stream_posted(&self, sink: StreamSink) -> Option<u64> {
        let id = self.next_subscription_id.fetch_add(1, Ordering::Relaxed);
        let (reply, _) = mpsc::channel();
        self.sender
            .send(Message::SubscribeStream(id, sink, reply))
            .ok()?;
        Some(id)
    }

    /// Remove an event sink and wait until the actor has applied the removal.
    pub fn unsubscribe(&self, id: u64) {
        let (reply, result) = mpsc::channel();
        if self.sender.send(Message::Unsubscribe(id, reply)).is_ok() {
            let _ = result.recv();
        }
    }

    /// 認識器・音声読み込みを取り付ける（ライブエンジンの生成は裏で進む）。
    pub fn attach(&self, services: Services, engine: EngineAvailability) {
        let _ = self
            .sender
            .send(Message::Attach(Box::new(services), engine));
    }

    /// 時間のかかる起動の準備（ライブラリの読み込み・装置を開く）をアクターのスレッドで行い、
    /// できた文書と部品で始める。呼び出しは待たない。
    ///
    /// 起動した直後、ほかの操作より先に 1 回だけ呼ぶ。この後に届いた操作・購読は、
    /// 準備が終わってから届いた順に処理するので、準備の途中の状態は見えない。
    pub fn prepare(&self, job: impl FnOnce() -> Prepared + Send + 'static) {
        let _ = self.sender.send(Message::Prepare(Box::new(job)));
    }

    /// 高頻度ストリーム（再生位置・録音の境界）を購読する。
    pub fn subscribe_stream(&self, sink: StreamSink) {
        let _ = self.subscribe_stream_tracked(sink);
    }

    /// Register a high-frequency stream sink and return its ID.
    pub fn subscribe_stream_tracked(&self, sink: StreamSink) -> Option<u64> {
        let id = self.next_subscription_id.fetch_add(1, Ordering::Relaxed);
        let (reply, result) = mpsc::channel();
        self.sender
            .send(Message::SubscribeStream(id, sink, reply))
            .ok()?;
        result.recv().ok()?.then_some(id)
    }

    /// Remove a high-frequency stream sink and wait until the actor has applied it.
    pub fn unsubscribe_stream(&self, id: u64) {
        let (reply, result) = mpsc::channel();
        if self
            .sender
            .send(Message::UnsubscribeStream(id, reply))
            .is_ok()
        {
            let _ = result.recv();
        }
    }

    /// 再生器（`audio::Player`）の報告の受け口。
    pub fn playback_sink(&self) -> Box<dyn FnMut(PlayerReport) + Send + 'static> {
        let sender = self.sender.clone();
        Box::new(move |report| {
            let _ = sender.send(Message::Playback(report));
        })
    }

    /// 認識器（`LiveEngine`）のイベントの受け口。アクターのスレッドで順に反映される。
    pub fn asr_sink(&self) -> impl FnMut(Delivery) + Send + 'static {
        let sender = self.sender.clone();
        let metrics = Arc::clone(&self.asr_metrics);
        move |delivery| {
            send_asr(&sender, None, delivery, None, &metrics);
        }
    }

    /// Actor 側 ASR mailbox の累積・滞留状況。payload bytes はヒープ上の主要可変データの概算。
    pub fn asr_mailbox_stats(&self) -> AsrMailboxStats {
        self.asr_metrics.snapshot()
    }

    /// `EventPump` と Actor mailbox の両層を含む ASR 配送状況。
    ///
    /// スナップショット取得時だけ認識器の共有参照を短時間ロックし、統計値取得時には
    /// ロックを保持しない。Mock 等、統計を提供しない認識器では upstream は None。
    pub fn asr_pipeline_stats(&self) -> AsrPipelineStats {
        let actor = self.asr_metrics.snapshot();
        let recognizer = self
            .recognizer_stats
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let upstream = recognizer.and_then(|recognizer| recognizer.delivery_stats());
        combine_asr_pipeline_stats(actor, upstream)
    }
}

impl CoreHandle {
    /// アクターの終了を要求し、最大 `SHUTDOWN_WAIT_TIMEOUT` だけ完了を待つ。
    /// 期限を超えた場合は待機を切り離す。未完了の終了処理はバックグラウンドで続き、
    /// プロセスが先に終了した場合は録音の占有印を残して次回起動時の復旧に委ねる。
    ///
    /// アプリの終了時に呼ぶ（Tauri は終了時に管理中の状態を破棄しないため、`Drop` だけに頼れない）。
    pub fn shutdown(&self) {
        // 認識器がアクターへの送信口を持つので、チャネルの切断ではなく明示的に止める。
        let worker = self
            .worker
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take();
        if let Some(worker) = worker {
            let _ = self.sender.send(Message::Shutdown);
            let timeout = shutdown_wait_timeout();
            if !join_worker_within(worker, timeout) {
                eprintln!(
                    "app-core: shutdown did not finish within {timeout:?}; the worker is detached and active recovery markers remain until cleanup completes"
                );
            }
        }
    }
}

/// Wait for the actor without making the caller own an unbounded native-worker join.
///
/// The helper thread owns the actor handle after the deadline. If shutdown is blocked in a
/// driver or recognizer, the caller can still return; the actor's normal cleanup continues
/// if the dependency eventually returns. A process exit before then leaves recovery markers
/// in place, so startup recovery can inspect the durable journal instead of assuming success.
/// Join any worker through a waiter thread without extending the caller's shared deadline.
/// Dropping the waiter handle detaches it; the worker may finish later without blocking shutdown.
pub(super) fn join_worker_result_within<T: Send + 'static>(
    worker: JoinHandle<T>,
    deadline: Instant,
) -> Option<T> {
    match join_worker_outcome_within(worker, deadline) {
        WorkerOutcome::Finished(result) => Some(result),
        WorkerOutcome::Panicked | WorkerOutcome::TimedOut => None,
    }
}

/// 期限までに分かった依存スレッドの結果。
#[derive(Debug, PartialEq, Eq)]
pub(super) enum WorkerOutcome<T> {
    Finished(T),
    /// 終わったが panic した（結果は無い。永続化できたとは扱わない）。
    Panicked,
    /// 期限までに終わらなかった（切り離した。後で終わることがある）。
    TimedOut,
}

/// [`join_worker_result_within`] と同じ待ち方で、panic と期限切れを区別する。
/// 期限切れの書き手はまだ書くことがあるが、panic した書き手はもう何も書かない。
pub(super) fn join_worker_outcome_within<T: Send + 'static>(
    worker: JoinHandle<T>,
    deadline: Instant,
) -> WorkerOutcome<T> {
    let timeout = deadline.saturating_duration_since(Instant::now());
    let (done_tx, done_rx) = mpsc::sync_channel(1);
    let waiter = thread::Builder::new()
        .name("core-shutdown-join".into())
        .spawn(move || {
            let _ = done_tx.send(worker.join().ok());
        });

    let Ok(waiter) = waiter else {
        eprintln!("app-core: could not spawn bounded shutdown waiter; worker detached");
        return WorkerOutcome::TimedOut;
    };

    match done_rx.recv_timeout(timeout) {
        Ok(result) => {
            let _ = waiter.join();
            result.map_or(WorkerOutcome::Panicked, WorkerOutcome::Finished)
        }
        Err(mpsc::RecvTimeoutError::Timeout | mpsc::RecvTimeoutError::Disconnected) => {
            WorkerOutcome::TimedOut
        }
    }
}

fn join_worker_within(worker: JoinHandle<()>, timeout: Duration) -> bool {
    join_worker_result_within(worker, Instant::now() + timeout).is_some()
}

impl Drop for CoreHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn deliver(sink: &mut EventSink, events: &[CoreEvent]) -> bool {
    events
        .iter()
        .all(|e| catch_unwind(AssertUnwindSafe(|| sink(e))).unwrap_or(false))
}

impl Actor {
    /// 片付けた録音ファイルの占有印を外す。
    fn release_marker(&mut self, journal: &std::path::Path) -> std::io::Result<()> {
        let marker = crate::recovery::active_marker_path(journal);
        remove_active_marker_from_set(&mut self.active_markers, &marker)
    }
}

fn play_range(span: crate::playback::Span) -> PlayRange {
    PlayRange {
        start: span.start,
        end: span.end,
        looping: span.looping,
    }
}

fn reap_finished_workers(workers: &mut Vec<JoinHandle<()>>, label: &str) {
    let mut running = Vec::with_capacity(workers.len());
    for worker in workers.drain(..) {
        if worker.is_finished() {
            if worker.join().is_err() {
                eprintln!("app-core: {label}が異常終了しました");
            }
        } else {
            running.push(worker);
        }
    }
    *workers = running;
}
/// 終わったスレッドを回収しながら期限まで待つ。期限を過ぎても残ったスレッドは手放し
/// （`JoinHandle` を捨てると切り離される）、その数を返す。
fn join_workers_by(workers: &mut Vec<JoinHandle<()>>, deadline: Instant, label: &str) -> usize {
    loop {
        reap_finished_workers(workers, label);
        if workers.is_empty() || Instant::now() >= deadline {
            break;
        }
        thread::sleep(Duration::from_millis(10));
    }
    let left = workers.len();
    if left > 0 {
        eprintln!("app-core: {label}が期限までに終わりませんでした（{left} 本を切り離します）");
        workers.clear();
    }
    left
}

fn reap_finished_recording_workers(workers: &mut Vec<JoinHandle<()>>) {
    let mut running = Vec::with_capacity(workers.len());
    for worker in workers.drain(..) {
        if worker.is_finished() {
            if worker.join().is_err() {
                eprintln!("app-core: 録音停止スレッドが異常終了しました");
            }
        } else {
            running.push(worker);
        }
    }
    *workers = running;
}

/// あれば消す（無ければ何もしない）。
fn remove_if_exists(path: &std::path::Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        other => other,
    }
}
/// Remove an active marker from disk before dropping its in-memory ownership record.
/// On failure the record stays tracked so later cleanup can retry it.
fn remove_active_marker_from_set(markers: &mut Vec<PathBuf>, marker: &Path) -> std::io::Result<()> {
    crate::recovery::remove_active_marker(marker)?;
    markers.retain(|owned| owned.as_path() != marker);
    Ok(())
}

/// 周期の合図のスレッドの止め方。`sleep` だけだと、アクターが終わった後も最大で合図の
/// 間隔（自動バックアップは 1 分）スレッドが残る（P1-03）。
#[derive(Default)]
struct TimerStop {
    stopped: Mutex<bool>,
    wake: std::sync::Condvar,
}

impl TimerStop {
    /// `every` だけ待つ。止められたら `false`。
    fn wait(&self, every: Duration) -> bool {
        let stopped = self.stopped.lock().unwrap_or_else(PoisonError::into_inner);
        let (stopped, _) = self
            .wake
            .wait_timeout_while(stopped, every, |stopped| !*stopped)
            .unwrap_or_else(PoisonError::into_inner);
        !*stopped
    }

    fn is_stopped(&self) -> bool {
        *self.stopped.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn stop(&self) {
        *self.stopped.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.wake.notify_all();
    }

    /// 周期の合図のスレッドを起こす（アクターが止まったら、または送れなくなったら終わる）。
    fn spawn(
        self: &Arc<Self>,
        name: &str,
        sender: Sender<Message>,
        every: Duration,
        message: fn() -> Message,
    ) -> std::io::Result<()> {
        let stop = Arc::clone(self);
        thread::Builder::new().name(name.into()).spawn(move || {
            while stop.wait(every) && sender.send(message()).is_ok() {}
        })?;
        Ok(())
    }
}

/// 終了の期限までに終わらなかった依存スレッド。
#[derive(Debug, Clone, Copy, Default)]
struct ShutdownUnfinished {
    /// 録音の停止（録音ファイルへまだ書くことがある）。
    recording: bool,
    /// 保存スレッド（後で .vdoc を置き換えることがある）。
    save: bool,
}

/// 終了時に残っている、プロジェクトのファイルを後から変えうる仕事。
///
/// どれかが残る間はプロジェクトロックを外さない（P0-2-02）。外すと別の実行がプロジェクトを
/// 開いた後で、期限切れの書き手が記録・.vdoc を置き換えたり、まだ動いている録音の占有印を
/// 見て復旧を見送ったりする。ロックはこのプロセスが終わった後に、次の起動が古い所有者の
/// ものとして確かめてから取り戻す。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
struct ShutdownLockHold {
    /// 編集ジャーナルの書き手の結果が分からない。
    journal_write_pending: bool,
    /// 録音の停止が期限までに終わらなかった（録音ファイルへまだ書くことがある）。
    recording_unfinished: bool,
    /// 保存スレッドが期限までに終わらなかった（.vdoc をまだ置き換えることがある）。
    save_unfinished: bool,
    /// 外せなかった録音の占有印。
    markers_left: usize,
}

impl ShutdownLockHold {
    /// ロックを保持する理由（無ければ外してよい）。
    fn reason(self) -> Option<&'static str> {
        if self.journal_write_pending {
            Some("編集ジャーナルの完了を確認できない")
        } else if self.save_unfinished {
            Some("保存の完了を確認できない")
        } else if self.recording_unfinished {
            Some("録音の停止が終わっていない")
        } else if self.markers_left > 0 {
            Some("録音ファイルの占有印が残っている")
        } else {
            None
        }
    }
}

/// Keep project ownership until every in-flight writer has a known outcome.
fn release_shutdown_project_lock(
    held_lock: &mut Option<(PathBuf, PathBuf)>,
    owner: &crate::lock::Owner,
    hold: ShutdownLockHold,
) {
    if let Some(reason) = hold.reason() {
        if held_lock.is_some() {
            eprintln!("app-core: {reason}ため、プロジェクトロックを復旧用に保持します");
        }
        return;
    }
    if let Some((_, lock)) = held_lock.take() {
        crate::lock::release(&lock, owner);
    }
}

/// Keep the project lock while removing every owned marker. The owner identity is
/// process-scoped, not actor-thread-scoped, so leaving a marker behind and releasing the
/// project lock could make another application instance treat it as live until this whole
/// process exits. Retry with bounded backoff instead; `release_lock` runs only after this
/// function has removed every marker.
fn cleanup_active_markers(markers: &mut Vec<PathBuf>) {
    for marker in markers.clone() {
        let mut delay = Duration::from_millis(100);
        loop {
            match remove_active_marker_from_set(markers, &marker) {
                Ok(()) => break,
                Err(error) => {
                    eprintln!(
                        "app-core: 録音ファイルの占有印を外せません。プロジェクトロックを保持して再試行します: {error}"
                    );
                }
            }
            thread::sleep(delay);
            delay = (delay * 2).min(Duration::from_secs(5));
        }
    }
}

/// Do not let shutdown discard an in-memory PCM tail merely because both the primary
/// journal and the first emergency write are temporarily unavailable. Retry with bounded
/// backoff until either the primary journal or an independently recoverable emergency
/// part is durable. Shutdown intentionally keeps retrying while accepted audio has no durable
/// home; the caller's wait is bounded (`SHUTDOWN_WAIT_TIMEOUT`), so a process exit before then
/// leaves the recording marker and journal for startup recovery.
fn persist_recording_tail_before_shutdown(tail: &audio::UnsavedTail, emergency_dir: &Path) {
    let mut delay = Duration::from_millis(100);
    loop {
        match tail.retry() {
            Ok(_) => return,
            Err(error) => {
                eprintln!("app-core: 録音先への末尾書き込みに失敗しました: {error}");
            }
        }

        match tail.persist_emergency(emergency_dir) {
            Ok(Some(path)) => {
                eprintln!(
                    "app-core: 未保存の録音末尾を緊急退避しました: {}",
                    path.display()
                );
                return;
            }
            Ok(None) => {
                // An already-spilled part is independently recoverable even when there
                // are no additional in-memory samples to append to it.
                if tail.frames() == 0 || tail.emergency_part().is_some_and(|path| path.is_file()) {
                    return;
                }
                eprintln!("app-core: 緊急退避対象の末尾が残っています。再試行します");
            }
            Err(fallback) => {
                eprintln!(
                    "app-core: 緊急退避にも失敗しました。音声を保持して再試行します: {fallback}"
                );
            }
        }

        thread::sleep(delay);
        delay = (delay * 2).min(Duration::from_secs(5));
    }
}

#[cfg(test)]
mod shutdown_cleanup_tests {
    use super::*;

    fn journal_pending() -> ShutdownLockHold {
        ShutdownLockHold {
            journal_write_pending: true,
            ..ShutdownLockHold::default()
        }
    }

    /// P0-2-02: 後からプロジェクトのファイルを変えうる仕事が 1 つでも残れば、ロックを保持する。
    #[test]
    fn any_unfinished_shutdown_work_keeps_the_project_lock() {
        let dir =
            std::env::temp_dir().join(format!("app-core-shutdown-hold-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let vdoc = dir.join("meeting.vdoc");
        std::fs::write(&vdoc, b"fixture").unwrap();
        let owner = crate::lock::Owner::current();
        let holds = [
            journal_pending(),
            ShutdownLockHold {
                recording_unfinished: true,
                ..ShutdownLockHold::default()
            },
            ShutdownLockHold {
                save_unfinished: true,
                ..ShutdownLockHold::default()
            },
            ShutdownLockHold {
                markers_left: 1,
                ..ShutdownLockHold::default()
            },
        ];
        for hold in holds {
            let crate::lock::Acquired::Owned(lock) = crate::lock::acquire(&vdoc, &owner) else {
                panic!("test must acquire the project lock");
            };
            let mut held_lock = Some((vdoc.clone(), lock.clone()));
            release_shutdown_project_lock(&mut held_lock, &owner, hold);
            assert!(lock.exists(), "{hold:?}: ロックを保持する");
            assert!(held_lock.is_some(), "{hold:?}");
            release_shutdown_project_lock(&mut held_lock, &owner, ShutdownLockHold::default());
            assert!(!lock.exists(), "{hold:?}: 全て終われば外す");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn fixture(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!(
            "app-core-shutdown-marker-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let journal = dir.join("recording.jrn");
        std::fs::write(&journal, b"fixture").unwrap();
        let marker =
            crate::recovery::create_active_marker(&journal, &crate::lock::Owner::current())
                .unwrap();
        (dir, journal, marker)
    }

    #[test]
    fn shutdown_keeps_project_lock_until_edit_journal_writer_is_resolved() {
        let dir =
            std::env::temp_dir().join(format!("app-core-shutdown-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let vdoc = dir.join("meeting.vdoc");
        std::fs::write(&vdoc, b"fixture").unwrap();
        let owner = crate::lock::Owner::current();
        let crate::lock::Acquired::Owned(lock) = crate::lock::acquire(&vdoc, &owner) else {
            panic!("test must acquire the project lock");
        };
        let mut held_lock = Some((vdoc.clone(), lock.clone()));

        release_shutdown_project_lock(&mut held_lock, &owner, journal_pending());
        assert!(
            lock.exists(),
            "pending journal must retain the on-disk lock"
        );
        assert!(
            held_lock.is_some(),
            "pending journal must retain lock ownership"
        );

        release_shutdown_project_lock(&mut held_lock, &owner, ShutdownLockHold::default());
        assert!(!lock.exists(), "resolved journal permits lock release");
        assert!(
            held_lock.is_none(),
            "released lock ownership must be cleared"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn core_handle_restart_discovers_durable_edit_journal() {
        let root = std::env::temp_dir().join(format!(
            "app-core-restart-edit-recovery-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        let data_dir = root.join("app-data");
        let recovery_dir = data_dir.join("recovery");
        std::fs::create_dir_all(&recovery_dir).unwrap();

        // Model the durable output left by the previous process after its writer completed.
        let mut previous_core = Core::new(
            domain::TranscriptDocument::empty(domain::SampleRate::new(16_000).unwrap()),
            Vec::new(),
            Box::new(domain::testing::SequentialIdSource::default()),
        );
        let job = previous_core.begin_edit_journal();
        let snapshot = recovery_dir.join(format!("previous-instance-{}.vdoc", job.meta.project_id));
        crate::edit_journal::write(&snapshot, &job)
            .expect("previous process must leave a valid durable edit journal");
        assert!(crate::edit_journal::meta_path(&snapshot).is_file());
        drop(previous_core);

        // A fresh CoreHandle attaches the same app-data directory, just as a new app run does.
        let restarted = CoreHandle::spawn(Core::new(
            domain::TranscriptDocument::empty(domain::SampleRate::new(16_000).unwrap()),
            Vec::new(),
            Box::new(domain::testing::SequentialIdSource::default()),
        ));
        let (event_tx, event_rx) = mpsc::channel();
        restarted.subscribe(Box::new(move |event| event_tx.send(event.clone()).is_ok()));
        restarted.attach(
            Services {
                data_dir: Some(data_dir),
                ..Services::default()
            },
            EngineAvailability::Ready,
        );

        let deadline = Instant::now() + Duration::from_secs(5);
        let recoveries = loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            assert!(
                !remaining.is_zero(),
                "restarted CoreHandle must publish startup recovery candidates"
            );
            if let contract::CoreEvent::RecoveriesChanged { recoveries } = event_rx
                .recv_timeout(remaining)
                .expect("restarted CoreHandle must publish startup recovery candidates")
                && !recoveries.is_empty()
            {
                break recoveries;
            }
        };
        assert_eq!(
            recoveries.len(),
            1,
            "one orphaned edit journal must be found"
        );
        assert_eq!(
            recoveries[0].kind,
            Some(contract::RecoveryKind::Edits),
            "the recovered item must be classified as unsaved edits"
        );
        assert_eq!(
            std::fs::read(&snapshot).unwrap(),
            std::fs::read(&recoveries[0].path).unwrap(),
            "startup discovery must reference the exact durable snapshot"
        );

        restarted.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn timed_out_edit_writer_publishes_while_project_lock_remains_held() {
        let dir = std::env::temp_dir().join(format!(
            "app-core-shutdown-writer-lock-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let vdoc = dir.join("meeting.vdoc");
        std::fs::write(&vdoc, b"fixture").unwrap();
        let journal = dir.join("recovery.vdoc");
        let owner = crate::lock::Owner::current();
        let crate::lock::Acquired::Owned(lock) = crate::lock::acquire(&vdoc, &owner) else {
            panic!("test must acquire the project lock");
        };
        let mut held_lock = Some((vdoc, lock.clone()));

        let (release_tx, release_rx) = mpsc::channel();
        let (finished_tx, finished_rx) = mpsc::channel();
        let worker_path = journal.clone();
        let writer = thread::spawn(move || {
            release_rx.recv().unwrap();
            std::fs::write(&worker_path, b"durable edit snapshot").unwrap();
            finished_tx.send(()).unwrap();
        });

        assert!(
            join_worker_result_within(writer, Instant::now() + Duration::from_millis(10)).is_none(),
            "writer must be detached when the shutdown deadline expires"
        );
        release_shutdown_project_lock(&mut held_lock, &owner, journal_pending());
        assert!(
            lock.exists(),
            "late writer must still be protected by project lock"
        );
        assert!(held_lock.is_some(), "in-memory lock ownership must remain");

        release_tx.send(()).unwrap();
        finished_rx
            .recv_timeout(Duration::from_secs(1))
            .expect("detached writer must be able to publish its recovery snapshot");
        assert_eq!(std::fs::read(&journal).unwrap(), b"durable edit snapshot");

        release_shutdown_project_lock(&mut held_lock, &owner, ShutdownLockHold::default());
        assert!(
            !lock.exists(),
            "lock may be released after writer completion"
        );
        assert!(held_lock.is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn shutdown_wait_returns_at_deadline_and_worker_can_finish_later() {
        let finished = Arc::new(AtomicBool::new(false));
        let worker_finished = Arc::clone(&finished);
        let worker = thread::spawn(move || {
            thread::sleep(Duration::from_millis(150));
            worker_finished.store(true, Ordering::Release);
        });

        let started = Instant::now();
        assert!(!join_worker_within(worker, Duration::from_millis(10)));
        assert!(
            started.elapsed() < Duration::from_millis(100),
            "shutdown caller must not wait for the blocked worker"
        );
        assert!(!finished.load(Ordering::Acquire));

        let deadline = Instant::now() + Duration::from_secs(1);
        while !finished.load(Ordering::Acquire) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(
            finished.load(Ordering::Acquire),
            "detached waiter must allow eventual worker completion"
        );
    }

    #[test]
    fn typed_worker_join_uses_the_shared_deadline_and_detaches_late_results() {
        let finished = Arc::new(AtomicBool::new(false));
        let worker_finished = Arc::clone(&finished);
        let worker = thread::spawn(move || {
            thread::sleep(Duration::from_millis(120));
            worker_finished.store(true, Ordering::Release);
            42_u32
        });

        let started = Instant::now();
        assert_eq!(
            join_worker_result_within(worker, Instant::now() + Duration::from_millis(10)),
            None
        );
        assert!(started.elapsed() < Duration::from_millis(100));
        assert!(!finished.load(Ordering::Acquire));

        let deadline = Instant::now() + Duration::from_secs(1);
        while !finished.load(Ordering::Acquire) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(finished.load(Ordering::Acquire));
    }

    #[test]
    fn workers_past_the_deadline_are_detached_and_counted() {
        let release = Arc::new(AtomicBool::new(false));
        let stuck = Arc::clone(&release);
        let mut workers = vec![
            thread::spawn(|| {}),
            thread::spawn(move || {
                while !stuck.load(Ordering::Acquire) {
                    thread::sleep(Duration::from_millis(5));
                }
            }),
        ];
        let started = Instant::now();
        let left = join_workers_by(
            &mut workers,
            Instant::now() + Duration::from_millis(50),
            "テスト",
        );
        assert_eq!(left, 1, "止まったスレッドだけが残る");
        assert!(workers.is_empty(), "残りは手放す");
        assert!(started.elapsed() < Duration::from_secs(2));
        release.store(true, Ordering::Release);

        let mut done = vec![thread::spawn(|| {})];
        assert_eq!(
            join_workers_by(&mut done, Instant::now() + Duration::from_secs(5), "テスト"),
            0
        );
    }

    #[test]
    fn shutdown_marker_cleanup_retries_a_transient_remove_failure() {
        let (dir, _journal, marker) = fixture("transient");
        let mut markers = vec![marker.clone()];

        crate::fault::arm("recovery.marker_remove", 1);
        cleanup_active_markers(&mut markers);
        crate::fault::disarm();

        assert!(markers.is_empty(), "successful retry releases ownership");
        assert!(!marker.exists(), "marker is removed after retry");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn failed_marker_removal_keeps_the_marker_and_ownership_record() {
        let (dir, journal, marker) = fixture("persistent");
        let mut markers = vec![marker.clone()];

        crate::fault::arm("recovery.marker_remove", 1);
        assert!(remove_active_marker_from_set(&mut markers, &marker).is_err());
        crate::fault::disarm();

        assert_eq!(markers.len(), 1, "failed marker remains tracked");
        assert_eq!(markers[0], marker);
        assert!(marker.exists(), "failed marker remains on disk");
        assert!(
            crate::recovery::recording_is_active(&journal),
            "recovery must not treat a still-owned recording as idle"
        );

        cleanup_active_markers(&mut markers);
        assert_eq!(markers.len(), 0);
        assert!(!marker.exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod recording_stop_tests {
    use super::*;

    #[test]
    fn completed_recording_stop_handles_are_joined_and_removed() {
        let (release_tx, release_rx) = mpsc::channel();
        let running = thread::spawn(move || {
            let _ = release_rx.recv();
        });
        let completed = thread::spawn(|| {});
        while !completed.is_finished() {
            thread::yield_now();
        }

        let mut workers = vec![completed, running];
        reap_finished_recording_workers(&mut workers);
        assert_eq!(workers.len(), 1, "only the live worker should remain");

        release_tx.send(()).unwrap();
        while !workers[0].is_finished() {
            thread::yield_now();
        }
        reap_finished_recording_workers(&mut workers);
        assert!(workers.is_empty(), "finished handles must be released");
    }
}

#[cfg(test)]
mod asr_pipeline_stats_tests {
    use super::*;

    #[test]
    fn cross_layer_snapshot_is_conservative_and_handles_missing_upstream() {
        let actor = AsrMailboxStats {
            pending: 7,
            queued_payload_bytes: 900,
            oldest_pending_age: Duration::from_millis(80),
            ..AsrMailboxStats::default()
        };
        let upstream = FeedStats {
            events_pending: 3,
            events_pending_payload_bytes: 400,
            events_oldest_pending_age: Duration::from_millis(120),
            ..FeedStats::default()
        };
        let combined = combine_asr_pipeline_stats(actor, Some(upstream));
        assert_eq!(combined.pending_upper_bound, 10);
        assert_eq!(combined.pending_payload_bytes_estimate, 1_300);
        assert_eq!(combined.oldest_pending_age, Duration::from_millis(120));
        assert_eq!(combined.actor, actor);
        assert_eq!(combined.upstream, Some(upstream));

        let without_upstream = combine_asr_pipeline_stats(actor, None);
        assert_eq!(without_upstream.pending_upper_bound, actor.pending);
        assert_eq!(
            without_upstream.pending_payload_bytes_estimate,
            actor.queued_payload_bytes
        );
        assert_eq!(
            without_upstream.oldest_pending_age,
            actor.oldest_pending_age
        );
    }

    #[test]
    fn cross_layer_pending_upper_bound_saturates_on_overflow() {
        let actor = AsrMailboxStats {
            pending: u64::MAX,
            ..AsrMailboxStats::default()
        };
        let upstream = FeedStats {
            events_pending: 1,
            ..FeedStats::default()
        };
        assert_eq!(
            combine_asr_pipeline_stats(actor, Some(upstream)).pending_upper_bound,
            u64::MAX
        );
    }
}

#[cfg(test)]
mod asr_mailbox_metrics_tests {
    use super::*;

    #[test]
    fn mailbox_metrics_track_accept_apply_and_release() {
        let metrics = Arc::new(AsrMailboxMetrics::default());
        let mut queued = QueuedAsr::new(
            None,
            Delivery::InputLost {
                samples: 16_000,
                reason: "input overrun".into(),
            },
            None,
            Arc::clone(&metrics),
        );
        let pending = metrics.snapshot();
        assert_eq!(pending.accepted, 1);
        assert_eq!(pending.pending, 1);
        assert_eq!(pending.peak_pending, 1);
        // 概算は文字列の容量と、配送・レーンの要素の大きさ（GPT-REV-004）。
        assert!(pending.queued_payload_bytes >= "input overrun".len() as u64);
        assert!(
            pending.queued_payload_bytes
                >= (std::mem::size_of::<Delivery>() + std::mem::size_of::<LaneItem>()) as u64
        );
        assert_eq!(pending.control_accepted, 1);
        assert!(pending.oldest_pending_age <= Duration::from_secs(1));

        queued.mark_applied(false);
        drop(queued);
        let drained = metrics.snapshot();
        assert_eq!(drained.applied, 1);
        assert_eq!(drained.pending, 0);
        assert_eq!(drained.queued_payload_bytes, 0);
        assert_eq!(drained.oldest_pending_age, Duration::ZERO);
    }

    #[test]
    fn stale_generation_is_counted_separately_from_applied_events() {
        let metrics = Arc::new(AsrMailboxMetrics::default());
        let mut queued = QueuedAsr::new(
            Some(7),
            Delivery::InputLost {
                samples: 1,
                reason: "stale".into(),
            },
            None,
            Arc::clone(&metrics),
        );
        queued.mark_applied(true);
        drop(queued);
        let stats = metrics.snapshot();
        assert_eq!(stats.accepted, 1);
        assert_eq!(stats.applied, 0);
        assert_eq!(stats.stale_rejected, 1);
        assert_eq!(stats.pending, 0);
    }
}

#[cfg(test)]
mod asr_lane_tests {
    use super::*;
    use asr_adapter::{AsrEvent, EventKind};

    fn limits(max_resident: u64) -> AsrLaneLimits {
        AsrLaneLimits {
            max_resident,
            max_resident_bytes: u64::MAX,
        }
    }

    fn final_event(text: &str) -> Delivery {
        Delivery::Event(AsrEvent::new(EventKind::Final, text))
    }

    fn partial(text: &str) -> Delivery {
        Delivery::Partial(AsrEvent::new(EventKind::Partial, text))
    }

    fn texts(metrics: &Arc<AsrMailboxMetrics>) -> Vec<Option<String>> {
        let mut out = Vec::new();
        while let Some(mut queued) = metrics.take_next() {
            out.push(match queued.delivery.as_deref() {
                Some(Delivery::Event(e) | Delivery::Partial(e)) => Some(e.text.clone()),
                Some(_) => Some("control".into()),
                None => None,
            });
            queued.mark_applied(false);
        }
        out
    }

    /// 知らせは高々1件で、取り出し終えると次の配送が新しい知らせを送る。
    #[test]
    fn one_wake_per_burst_and_a_new_wake_after_draining() {
        let (sender, receiver) = mpsc::channel();
        let metrics = Arc::new(AsrMailboxMetrics::default());
        for n in 0..5 {
            send_asr(&sender, None, final_event(&format!("f{n}")), None, &metrics);
        }
        assert_eq!(receiver.try_iter().count(), 1);
        assert_eq!(texts(&metrics).len(), 5);
        send_asr(&sender, None, final_event("next"), None, &metrics);
        assert_eq!(receiver.try_iter().count(), 1);
        assert_eq!(texts(&metrics), vec![Some("next".into())]);
        assert_eq!(metrics.snapshot().pending, 0);
    }

    /// Partial は直前の Partial を置き換える。Final をまたいでは置き換えない。
    #[test]
    fn partials_are_coalesced_but_never_across_a_final() {
        let (sender, _receiver) = mpsc::channel();
        let metrics = Arc::new(AsrMailboxMetrics::default());
        for d in [
            partial("p1"),
            partial("p2"),
            final_event("f"),
            partial("p3"),
            partial("p4"),
        ] {
            send_asr(&sender, Some(1), d, None, &metrics);
        }
        let stats = metrics.snapshot();
        assert_eq!(stats.partial_coalesced, 2);
        assert_eq!(stats.resident, 3);
        assert_eq!(
            texts(&metrics),
            vec![Some("p2".into()), Some("f".into()), Some("p4".into())]
        );
        assert_eq!(metrics.snapshot().pending, 0);
    }

    /// 同時に話しているチャンネルの Partial は、互いに置き換えない。
    #[test]
    fn partials_are_coalesced_per_channel() {
        let (sender, _receiver) = mpsc::channel();
        let metrics = Arc::new(AsrMailboxMetrics::default());
        let on = |channel, text: &str| {
            Delivery::Partial(AsrEvent {
                channel,
                ..AsrEvent::new(EventKind::Partial, text)
            })
        };
        for d in [on(0, "a1"), on(1, "b1"), on(0, "a2"), on(1, "b2")] {
            send_asr(&sender, Some(1), d, None, &metrics);
        }
        assert_eq!(metrics.snapshot().resident, 2);
        assert_eq!(texts(&metrics), vec![Some("a2".into()), Some("b2".into())]);
    }

    /// 上限を超えても、ジャーナルの無い Final と制御の知らせは捨てない（有限な経路）。
    /// 溢れているときの Partial は捨てる。
    #[test]
    fn unjournaled_finals_stay_resident_and_partials_are_dropped_when_full() {
        let (sender, _receiver) = mpsc::channel();
        let metrics = Arc::new(AsrMailboxMetrics::with_limits(limits(2)));
        for n in 0..4 {
            send_asr(&sender, None, final_event(&format!("f{n}")), None, &metrics);
        }
        send_asr(&sender, None, partial("p"), None, &metrics);
        let stats = metrics.snapshot();
        assert_eq!(stats.resident, 4);
        assert_eq!(stats.spilled, 0);
        assert_eq!(stats.partial_coalesced, 1);
        assert_eq!(texts(&metrics).len(), 4);
    }

    /// 送れなくなった（Actor が終わった）ら、以後は受け付けず送れなかったと数える。
    #[test]
    fn closed_lane_counts_send_failures() {
        let (sender, receiver) = mpsc::channel();
        let metrics = Arc::new(AsrMailboxMetrics::default());
        send_asr(&sender, None, final_event("queued"), None, &metrics);
        drop(receiver);
        metrics.close_lane();
        send_asr(&sender, None, final_event("late"), None, &metrics);
        let stats = metrics.snapshot();
        assert_eq!(stats.send_failures, 2);
        assert_eq!(stats.pending, 0);
        assert_eq!(stats.resident, 0);
        assert!(metrics.take_next().is_none());
    }

    /// GPT-MEM-002A の本体: 上限を超えた耐久済み Final は本文を手放し、本文を持つ件数・
    /// バイトは上限に収まる。読み戻すと全件が順に、重複なく、元の本文で戻る。
    #[test]
    fn journaled_finals_spill_beyond_the_limit_and_replay_in_order() {
        let root = std::env::temp_dir().join(format!(
            "app-core-asr-lane-{}-{:?}",
            std::process::id(),
            thread::current().id()
        ));
        let job = JobId::parse("job0000000000077").unwrap();
        let signal = engine::JournalFailureSignal::default();
        signal.accept_events.store(true, Ordering::Release);
        let mut session =
            engine::ActiveJournal::open(&root, "project000000077", job, 3, 1, signal).unwrap();
        let (sender, receiver) = mpsc::channel();
        let metrics = Arc::new(AsrMailboxMetrics::with_limits(limits(3)));
        for n in 1..=10 {
            let (delivery, receipt) = session
                .record_delivery(final_event(&format!("final-{n}")))
                .unwrap();
            send_asr(&sender, Some(1), delivery, receipt, &metrics);
            send_asr(&sender, Some(1), partial("p"), None, &metrics);
            let stats = metrics.snapshot();
            assert!(
                stats.resident <= 3 + 1,
                "本文を持つのは上限まで（+置き換え中の Partial）"
            );
        }
        assert_eq!(receiver.try_iter().count(), 1);
        let stats = metrics.snapshot();
        // 本文を持つのは F1・P・F2 の3件。残りの Final 8 件は本文を手放し、溢れた Partial は捨てる。
        assert_eq!(stats.spilled, 8);
        assert_eq!(stats.resident, 3);
        let mut got = Vec::new();
        while let Some(mut queued) = metrics.take_next() {
            let event = match queued.delivery.take().map(|d| *d) {
                Some(Delivery::Event(event)) => event,
                Some(Delivery::Partial(_)) => {
                    queued.mark_applied(false);
                    continue;
                }
                Some(_) => unreachable!(),
                None => read_spilled_event(
                    Some(&mut session),
                    queued.journal_receipt.as_ref().expect("受領番号"),
                )
                .unwrap(),
            };
            got.push(event.text);
            queued.mark_applied(false);
        }
        let expected: Vec<String> = (1..=10).map(|n| format!("final-{n}")).collect();
        assert_eq!(got, expected);
        let stats = metrics.snapshot();
        assert_eq!(stats.pending, 0);
        assert_eq!(stats.queued_payload_bytes, 0);
        // 別のジャーナルの受領番号では読み戻さない。
        let mut wrong = engine::JournalReceipt {
            journal_id: session.journal_id.clone(),
            job,
            generation: 3,
            sequence: 99,
        };
        assert!(read_spilled_event(Some(&mut session), &wrong).is_err());
        wrong.sequence = 1;
        wrong.generation = 4;
        assert!(read_spilled_event(Some(&mut session), &wrong).is_err());
        assert!(read_spilled_event(None, &wrong).is_err());
        drop(session);
        let _ = std::fs::remove_dir_all(root);
    }

    /// GPT-REV-001: 溢れている間に届く Final が何件でも、レーンの要素（管理情報）は増えない。
    /// 連続した受領番号は 1 つの範囲にまとまり、間に本文を持つ配送が入ると範囲が分かれる。
    /// 送れなくなったときは、範囲の件数ぶんを送れなかったと数える。
    #[test]
    fn spilled_finals_share_one_range_entry_however_many_arrive() {
        const EVENTS: u64 = 10_000;
        let root = std::env::temp_dir().join(format!(
            "app-core-asr-range-{}-{:?}",
            std::process::id(),
            thread::current().id()
        ));
        let job = JobId::parse("job0000000000078").unwrap();
        let signal = engine::JournalFailureSignal::default();
        signal.accept_events.store(true, Ordering::Release);
        let mut session =
            engine::ActiveJournal::open(&root, "project000000078", job, 3, 1, signal).unwrap();
        let (sender, receiver) = mpsc::channel();
        let metrics = Arc::new(AsrMailboxMetrics::with_limits(limits(3)));
        let mut record = |n: u64| {
            session
                .record_delivery(final_event(&format!("final-{n}")))
                .unwrap()
        };
        for n in 1..=EVENTS {
            let (delivery, receipt) = record(n);
            send_asr(&sender, Some(1), delivery, receipt, &metrics);
            let stats = metrics.snapshot();
            assert!(stats.lane_entries <= 4, "{n}: {}", stats.lane_entries);
        }
        // 制御の知らせ（本文を持つ）が入ると、その後の Final は新しい範囲になる。
        send_asr(
            &sender,
            Some(1),
            Delivery::InputLost {
                samples: 1,
                reason: "gap".into(),
            },
            None,
            &metrics,
        );
        let (delivery, receipt) = record(EVENTS + 1);
        send_asr(&sender, Some(1), delivery, receipt, &metrics);
        assert_eq!(receiver.try_iter().count(), 1);
        let stats = metrics.snapshot();
        assert_eq!(stats.resident, 4);
        assert_eq!(stats.spilled_waiting, EVENTS + 1 - 3);
        assert_eq!(stats.lane_entries, 3 + 1 + 1 + 1);
        assert_eq!(stats.pending, EVENTS + 2);
        assert_eq!(
            stats.queued_payload_bytes,
            metrics.snapshot().resident_payload_bytes
        );

        // 先頭の 5 件を順に反映する（範囲の先頭から 1 件ずつ取り出す）。
        let mut got = Vec::new();
        for _ in 0..5 {
            let mut queued = metrics.take_next().unwrap();
            let event = match queued.delivery.take().map(|d| *d) {
                Some(Delivery::Event(event)) => event,
                Some(_) => unreachable!(),
                None => read_spilled_event(
                    Some(&mut session),
                    queued.journal_receipt.as_ref().expect("受領番号"),
                )
                .unwrap(),
            };
            got.push(event.text);
            queued.mark_applied(false);
        }
        let expected: Vec<String> = (1..=5).map(|n| format!("final-{n}")).collect();
        assert_eq!(got, expected);
        assert_eq!(metrics.snapshot().pending, EVENTS + 2 - 5);

        // 残りは送れなかったと数え、滞留は 0 に戻る。
        metrics.close_lane();
        let stats = metrics.snapshot();
        assert_eq!(stats.pending, 0);
        assert_eq!(stats.send_failures, EVENTS + 2 - 5);
        assert_eq!(stats.applied, 5);
        assert_eq!(stats.accepted, 5);
        assert_eq!(stats.semantic_accepted, 5);
        assert_eq!((stats.lane_entries, stats.spilled_waiting), (0, 0));
        drop(session);
        let _ = std::fs::remove_dir_all(root);
    }
}

#[cfg(test)]
mod asr_wake_budget_tests {
    use super::*;
    use asr_adapter::{AsrEvent, EventKind};

    fn stale_final(sender: &Sender<Message>, metrics: &Arc<AsrMailboxMetrics>, n: usize) {
        send_asr(
            sender,
            Some(999),
            Delivery::Event(AsrEvent::new(EventKind::Final, format!("f{n}"))),
            None,
            metrics,
        );
    }

    /// GPT-REV-002: 1 回の知らせで反映するのは上限まで。残りは知らせを送り直して後で続け、
    /// その間に届いた利用者の操作が先に処理される。順序の関係する知らせの前には全部反映する。
    #[test]
    fn a_wake_applies_a_bounded_batch_and_ordered_messages_drain_the_rest() {
        let (sender, receiver) = mpsc::channel();
        let core = Core::new(
            domain::testing::standard(),
            Vec::new(),
            Box::new(domain::testing::SequentialIdSource::default()),
        );
        let mut actor = Actor::new_for_test(core, sender.clone());
        let metrics = Arc::clone(&actor.asr_metrics);
        let total = ASR_WAKE_MAX_ITEMS * 2 + 10;
        for n in 0..total {
            stale_final(&sender, &metrics, n);
        }
        assert!(matches!(receiver.try_recv(), Ok(Message::AsrWake)));
        assert!(receiver.try_recv().is_err(), "知らせは 1 件");

        actor.handle(Message::AsrWake);
        let stats = metrics.snapshot();
        assert!(stats.stale_rejected <= ASR_WAKE_MAX_ITEMS as u64);
        assert!(stats.stale_rejected > 0);
        assert!(stats.pending > 0);
        // 続きの知らせが 1 件だけ並び、投入側は新しい知らせを送らない。
        stale_final(&sender, &metrics, total);
        assert!(matches!(receiver.try_recv(), Ok(Message::AsrWake)));
        assert!(receiver.try_recv().is_err());

        // 配送の後に送られる知らせ（ここでは入力の扱いの報告）の前に残りを全部反映する。
        actor.handle(Message::InputModeUsed(None));
        let stats = metrics.snapshot();
        assert_eq!(stats.stale_rejected, total as u64 + 1);
        assert_eq!((stats.pending, stats.lane_entries), (0, 0));

        // 空になった後の知らせは何もせず印を下ろし、次の配送は新しい知らせを送る。
        actor.handle(Message::AsrWake);
        stale_final(&sender, &metrics, total + 1);
        assert!(matches!(receiver.try_recv(), Ok(Message::AsrWake)));
    }
}

#[cfg(test)]
mod asr_mailbox_send_failure_tests {
    use super::*;

    #[test]
    fn failed_mailbox_send_is_not_reported_as_accepted_or_pending() {
        let (sender, receiver) = mpsc::channel::<Message>();
        drop(receiver);
        let metrics = Arc::new(AsrMailboxMetrics::default());
        send_asr(
            &sender,
            None,
            Delivery::InputLost {
                samples: 1,
                reason: "send failure".into(),
            },
            None,
            &metrics,
        );
        let stats = metrics.snapshot();
        assert_eq!(stats.accepted, 0);
        assert_eq!(stats.send_failures, 1);
        assert_eq!(stats.pending, 0);
        assert_eq!(stats.queued_payload_bytes, 0);
        assert_eq!(stats.control_accepted, 0);
    }
}

#[cfg(test)]
mod asr_pipeline_slow_consumer_tests {
    use super::*;
    use asr_adapter::{AsrEvent, EventKind};
    use events::EventPump;
    use std::sync::mpsc;

    fn feed_stats_from_pump(stats: events::EventPumpStats) -> FeedStats {
        FeedStats {
            events_pending: stats.pending,
            events_pending_peak: stats.peak_pending,
            events_oldest_pending_age: stats.oldest_pending_age,
            events_accepted: stats.accepted,
            events_completed: stats.completed,
            events_handler_panics: stats.handler_panics,
            events_pending_payload_bytes: stats.pending_payload_bytes,
            events_peak_pending_payload_bytes: stats.peak_pending_payload_bytes,
            ..FeedStats::default()
        }
    }

    #[test]
    fn slow_actor_consumer_exposes_backlog_in_both_layers_without_losing_finals() {
        let metrics = Arc::new(AsrMailboxMetrics::default());
        let (actor_sender, actor_receiver) = mpsc::channel::<Message>();
        let (handler_started_tx, handler_started_rx) = mpsc::channel();
        let (release_handler_tx, release_handler_rx) = mpsc::channel();

        let handler_metrics = Arc::clone(&metrics);
        let mut first_delivery = true;
        let pump = EventPump::new(
            move |delivery| {
                send_asr(&actor_sender, None, delivery, None, &handler_metrics);
                // Hold only the first handoff. The Actor mailbox now owns one event
                // while later Finals remain queued upstream.
                if first_delivery {
                    first_delivery = false;
                    let _ = handler_started_tx.send(());
                    let _ = release_handler_rx.recv();
                }
            },
            |_| {},
        )
        .unwrap();

        for seq in 1..=4 {
            let mut event = AsrEvent::new(EventKind::Final, format!("final-{seq}"));
            event.seq = seq;
            assert!(pump.post(Delivery::Event(event)));
        }

        handler_started_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("first event should reach the Actor mailbox");

        let actor_while_blocked = metrics.snapshot();
        let upstream_while_blocked = feed_stats_from_pump(pump.stats());
        let combined_while_blocked =
            combine_asr_pipeline_stats(actor_while_blocked, Some(upstream_while_blocked));

        assert_eq!(actor_while_blocked.pending, 1);
        assert_eq!(upstream_while_blocked.events_pending, 4);
        assert_eq!(combined_while_blocked.pending_upper_bound, 5);
        assert!(
            combined_while_blocked.pending_upper_bound
                >= actor_while_blocked.pending + upstream_while_blocked.events_pending
        );

        release_handler_tx.send(()).unwrap();
        pump.drain();

        let actor_after_upstream_drain = metrics.snapshot();
        let upstream_after_drain = feed_stats_from_pump(pump.stats());
        let combined_after_drain =
            combine_asr_pipeline_stats(actor_after_upstream_drain, Some(upstream_after_drain));
        assert_eq!(upstream_after_drain.events_pending, 0);
        assert_eq!(actor_after_upstream_drain.pending, 4);
        assert_eq!(combined_after_drain.pending_upper_bound, 4);

        let mut received_sequences = Vec::new();
        let wakes: Vec<Message> = actor_receiver.try_iter().collect();
        assert_eq!(wakes.len(), 1, "知らせは高々1件");
        assert!(matches!(wakes[0], Message::AsrWake));
        while let Some(mut queued) = metrics.take_next() {
            let Some(Delivery::Event(event)) = queued.delivery.as_deref() else {
                panic!("every queued item must remain a Final event");
            };
            assert_eq!(event.kind, EventKind::Final);
            received_sequences.push(event.seq);
            queued.mark_applied(false);
            drop(queued);
        }

        assert_eq!(received_sequences, vec![1, 2, 3, 4]);
        let fully_drained = combine_asr_pipeline_stats(
            metrics.snapshot(),
            Some(feed_stats_from_pump(pump.stats())),
        );
        assert_eq!(fully_drained.pending_upper_bound, 0);
        assert_eq!(fully_drained.actor.accepted, 4);
        assert_eq!(fully_drained.actor.applied, 4);
        assert_eq!(fully_drained.actor.pending, 0);
        assert_eq!(fully_drained.upstream.unwrap().events_completed, 4);
    }
}

#[cfg(test)]
mod feeder_stop_tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    struct StopAfterFirstFeed {
        stop: Arc<AtomicBool>,
        feeds: AtomicUsize,
        finishes: AtomicUsize,
    }

    impl Recognizer for StopAfterFirstFeed {
        fn new_session(&self) -> Result<(), String> {
            Ok(())
        }

        fn feed(&self, _samples: Vec<f32>) -> Result<(), String> {
            self.feeds.fetch_add(1, Ordering::Relaxed);
            self.stop.store(true, Ordering::Release);
            Ok(())
        }

        fn finish(&self) -> Result<(), String> {
            self.finishes.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }

        fn cancel(&self) -> Result<(), String> {
            Ok(())
        }
    }

    fn run_stopped_feeder(finalize_on_stop: bool) -> (usize, usize) {
        let stop = Arc::new(AtomicBool::new(false));
        let recognizer = StopAfterFirstFeed {
            stop: Arc::clone(&stop),
            feeds: AtomicUsize::new(0),
            finishes: AtomicUsize::new(0),
        };
        let input = RecognitionInput::Samples(vec![0.0; asr_adapter::SAMPLE_RATE * 2].into());
        let finalize = AtomicBool::new(finalize_on_stop);

        feed(&recognizer, &input, &stop, &finalize, &|_| {}).unwrap();
        (
            recognizer.feeds.load(Ordering::Relaxed),
            recognizer.finishes.load(Ordering::Relaxed),
        )
    }

    #[test]
    fn explicit_cancellation_stops_without_flushing_a_final() {
        let (feeds, finishes) = run_stopped_feeder(false);
        assert_eq!(feeds, 1, "the feeder must stop after the in-flight chunk");
        assert_eq!(finishes, 0, "explicit cancellation must not finalize audio");
    }

    #[test]
    fn failed_cancel_fallback_finishes_already_accepted_audio() {
        let (feeds, finishes) = run_stopped_feeder(true);
        assert_eq!(feeds, 1, "the feeder must stop after the in-flight chunk");
        assert_eq!(
            finishes, 1,
            "fallback must finalize accepted audio exactly once"
        );
    }
}

#[cfg(test)]
mod cancellation_mailbox_order_tests {
    use super::*;

    struct DrainEmitsFinal {
        sender: Sender<Message>,
        metrics: Arc<AsrMailboxMetrics>,
    }

    impl Recognizer for DrainEmitsFinal {
        fn new_session(&self) -> Result<(), String> {
            Ok(())
        }

        fn feed(&self, _samples: Vec<f32>) -> Result<(), String> {
            Ok(())
        }

        fn finish(&self) -> Result<(), String> {
            Ok(())
        }

        fn cancel(&self) -> Result<(), String> {
            Ok(())
        }

        fn drain_events(&self) {
            let mut event =
                asr_adapter::AsrEvent::new(asr_adapter::EventKind::Final, "drained-final");
            event.seq = 41;
            send_asr(
                &self.sender,
                None,
                Delivery::Event(event),
                None,
                &self.metrics,
            );
        }

        fn input_mode_used(&self) -> Option<String> {
            Some("mock".into())
        }
    }

    #[test]
    fn drained_final_is_enqueued_before_input_mode_and_job_finished() {
        let (sender, receiver) = mpsc::channel();
        let metrics = Arc::new(AsrMailboxMetrics::default());
        let recognizer = DrainEmitsFinal {
            sender: sender.clone(),
            metrics: Arc::clone(&metrics),
        };
        let job = JobId::parse("job0000000000001").unwrap();

        drain_recognizer_before_job_finished(&recognizer, &sender, 3, job, Ok(()));

        let mut messages = receiver.try_iter();
        match messages.next().expect("drained callback must be first") {
            Message::AsrWake => {
                let mut queued = metrics.take_next().expect("drained Final");
                let Some(Delivery::Event(event)) = queued.delivery.as_deref() else {
                    panic!("drain must enqueue the Final callback");
                };
                assert_eq!(event.kind, asr_adapter::EventKind::Final);
                assert_eq!(event.seq, 41);
                queued.mark_applied(false);
            }
            _ => panic!("expected drained ASR callback first"),
        }
        assert!(matches!(
            messages.next(),
            Some(Message::InputModeUsed(Some(mode))) if mode == "mock"
        ));
        assert!(matches!(
            messages.next(),
            Some(Message::JobFinished(finished, None)) if finished == job
        ));
        assert!(messages.next().is_none());
        assert_eq!(metrics.snapshot().pending, 0);
    }
}

#[cfg(test)]
mod cancellation_stop_order_tests {
    use super::*;
    use std::sync::Mutex;

    struct OrderedCancel {
        order: Arc<Mutex<Vec<&'static str>>>,
        fail: bool,
    }

    impl Recognizer for OrderedCancel {
        fn new_session(&self) -> Result<(), String> {
            Ok(())
        }

        fn feed(&self, _samples: Vec<f32>) -> Result<(), String> {
            Ok(())
        }

        fn finish(&self) -> Result<(), String> {
            Ok(())
        }

        fn cancel(&self) -> Result<(), String> {
            self.order.lock().unwrap().push("cancel");
            if self.fail {
                Err("cancel failed".into())
            } else {
                Ok(())
            }
        }
    }

    fn feeding() -> Feeding {
        Feeding {
            job: JobId::parse("job0000000000001").unwrap(),
            stop: Arc::new(AtomicBool::new(false)),
            finalize_on_stop: Arc::new(AtomicBool::new(false)),
        }
    }

    #[test]
    fn successful_cancel_happens_before_feeder_stop_without_finalization() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let recognizer = OrderedCancel {
            order: Arc::clone(&order),
            fail: false,
        };
        let feeding = feeding();
        assert!(cancel_recognizer_and_stop_feeder(Some(&recognizer), Some(&feeding)).is_ok());
        assert_eq!(*order.lock().unwrap(), vec!["cancel"]);
        assert!(feeding.stop.load(Ordering::Acquire));
        assert!(!feeding.finalize_on_stop.load(Ordering::Acquire));
    }

    #[test]
    fn failed_cancel_enables_finalization_before_stopping_feeder() {
        let order = Arc::new(Mutex::new(Vec::new()));
        let recognizer = OrderedCancel {
            order: Arc::clone(&order),
            fail: true,
        };
        let feeding = feeding();
        assert_eq!(
            cancel_recognizer_and_stop_feeder(Some(&recognizer), Some(&feeding)),
            Err("cancel failed".into())
        );
        assert_eq!(*order.lock().unwrap(), vec!["cancel"]);
        assert!(feeding.finalize_on_stop.load(Ordering::Acquire));
        assert!(feeding.stop.load(Ordering::Acquire));
    }
}
