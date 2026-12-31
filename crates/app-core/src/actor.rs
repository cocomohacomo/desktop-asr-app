//! コアアクター: [`Core`] を専用スレッドで動かす（単一書込者, §6.1）。
//!
//! 副作用（音声ファイルの読み込み、認識器への供給、Job の終了待ち）はアクターが受け持ち、
//! 状態の変更は必ず `Core` のメソッドで行う。認識器からのイベントもアクターのスレッドへ
//! メッセージとして送られ、コマンドと同じ順序付きの経路で反映される。

use messages::tr;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, PoisonError, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use asr_adapter::Delivery;
use audio::{PlayRange, Player, PlayerReport, Recorder, RecorderEvent, Source};
use contract::{
    Command, CommandResult, CoreEvent, FileOperation, FileProgressView, PlaybackMode, RejectCode,
    StreamEvent,
};
use domain::JobId;

use crate::core::Core;
use crate::playback::{PlaybackAction, position_event};
use crate::recognition::{AudioTrack, EngineAvailability, Recognizer};
use crate::voiceprint::{VoiceprintDone, VoiceprintOp, VoiceprintService};

mod app_db;
mod asr_lane;
mod asr_recovery;
#[cfg(test)]
mod asr_recovery_kill_tests;
mod audio_export;
mod batch;
mod edit_journal;
mod engine;
#[cfg(test)]
mod hung_shutdown_tests;
mod level_test;
#[cfg(test)]
mod linked_recovery_tests;
mod maintenance;
mod project_io;
mod recent;
mod recognition;
mod recording;
mod rename;
#[cfg(test)]
mod restart_recovery_tests;
#[cfg(test)]
mod save_durability_tests;
mod shutdown;
mod voiceprints;

pub use asr_lane::{AsrMailboxStats, AsrPipelineStats};
pub use engine::EngineFactory;

use asr_lane::{AsrMailboxMetrics, combine_asr_pipeline_stats, send_asr};
use asr_recovery::PendingJournalRecovery;
use recognition::{
    Feeding, PendingRecognitionStart, PendingRecognitionTerminal, cancel_recognizer_and_stop_feeder,
};
use shutdown::{
    ShutdownLockHold, ShutdownUnfinished, TimerStop, cleanup_active_markers,
    drain_shutdown_save_work, join_worker_within, join_workers_by,
    persist_recording_tail_before_shutdown, reap_finished_recording_workers, reap_finished_workers,
    release_shutdown_project_lock, remove_active_marker_from_set, remove_if_exists,
    shutdown_join_budget, shutdown_wait_timeout,
};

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
            Some(_) => Err(tr!("appActor.openDevice").into()),
        }
    }

    /// Web会議（マイクと PC の音の両方）を録れるか。録れるなら、選択が無いときの既定にする。
    fn meeting(&self) -> bool {
        false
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
        AudioTrack::open(path).map_err(|e| tr!("appActor.load", e = e))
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

/// 何のための保存か。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SavePurpose {
    Ordinary,
    RecognitionStart(u64),
    RecognitionTerminal(u64),
    RecoveryBoundary(u64),
    RecoveryFinal(u64),
}

/// 保存スレッドの結果。
struct SaveDone {
    save_id: u64,
    result: Result<vdoc::SaveOutcome, vdoc::VdocError>,
    cached: Option<Result<audio::AudioSource, String>>,
    purpose: SavePurpose,
}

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
    /// 保存スレッドの結果。保存の結果と、音声の手元の写し（作れなければその理由）。
    Saved(Box<SaveDone>),
    /// 開く・保存の進み具合（開く世代か保存の番号。古いものは捨てる）。
    FileProgress(FileOperation, u64, Option<Box<FileProgressView>>),
    /// 別スレッドで読み込んだ .vdoc（応答はここで返す）。
    Opened(Box<project_io::OpenDone>),
    /// 「開く」の読み込みスレッドが終わった（異常終了も含む）。
    OpenWorkerEnded,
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
    /// 終了の要求（[`CoreHandle::shutdown`]）。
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
    /// 録音中の認識へ渡す音から、Web会議の回り込みを除く（録音スレッドが使い、終わりに残りを出す）。
    echo: Option<Arc<Mutex<Option<audio::EchoRemover>>>>,
    /// このプロセスが使っている録音ファイルの占有印。
    active_markers: Vec<PathBuf>,
    /// 裏の再認識が終わるのを待っている操作（[`Self::yields_to`]）。
    yielded: Vec<(Command, Sender<CommandResult>)>,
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
    /// 音声を書き出している（W1-2）。終わるまで次の書き出しは受け付けない。
    audio_exporting: bool,
    /// アクターが作る認識器の状態。
    engine: engine::EngineSlot,
    /// バッチ文字起こし。
    batch: batch::BatchRun,
    /// 別スレッドの「開く」。
    opening: project_io::Opening,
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
            echo: None,
            active_markers: Vec::new(),
            yielded: Vec::new(),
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
            opening: project_io::Opening::default(),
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
            Message::Execute(command, reply) if self.yields_to(&command) => {
                self.yield_text_recognition();
                self.yielded.push((command, reply));
            }
            Message::Execute(command, reply) => {
                if self.pending_recovery.is_some()
                    && !matches!(&command, Command::GetDocumentSnapshot)
                {
                    self.complete_command(
                        CommandResult::rejected(RejectCode::Locked, tr!("appActor.handle")),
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
                let current = done.generation() == self.opening.generation;
                let (result, mut events) = self.finish_open_project(*done);
                if current {
                    self.opening.running = false;
                    events.push(file_progress(FileOperation::Open, None));
                }
                self.complete_command(result, events, &reply);
            }
            Message::OpenWorkerEnded => self.open_worker_ended(),
            Message::FileProgress(operation, id, progress) => {
                let current = match operation {
                    FileOperation::Open => id == self.opening.generation,
                    FileOperation::Save => self.core.is_current_save(id),
                };
                if current {
                    // 読み込みのスレッドが異常終了した。
                    if operation == FileOperation::Open && progress.is_none() {
                        self.opening.running = false;
                    }
                    self.broadcast(&[file_progress(operation, progress.map(|view| *view))]);
                }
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
                    let list = self.input_device_list();
                    events.push(self.core.input_devices_event(&list));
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
                    let list = self.input_device_list();
                    events.push(self.core.input_devices_event(&list));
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
                // 別のプロジェクトへ切り替えた後でも消す（新しい保存の分は、次の進み具合でまた出る）。
                self.broadcast(&[file_progress(FileOperation::Save, None)]);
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
                let usable_boundary = matches!(
                    &result,
                    Ok(outcome) if outcome.durability.is_usable_boundary()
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
                let trimmed = self.trimmed_original(saved_ok);
                let Some(save_events) = self.core.save_finished_with_id(save_id, result, cached)
                else {
                    // A delayed or duplicate completion must not consume a newer save,
                    // switch its project lock, or run post-save maintenance.
                    return true;
                };
                self.maintenance.save_ended();
                events.extend(save_events);
                if let Some(original) = trimmed {
                    self.discard_trimmed(&original);
                }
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
                    events.extend(self.finish_pending_recognition_start(token, usable_boundary));
                }
                if let SavePurpose::RecognitionTerminal(token) = purpose {
                    events.extend(self.finish_pending_recognition_terminal(token, usable_boundary));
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
                events.extend(self.start_first_backup());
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
            Message::JobFinished(job, error) => {
                self.job_finished(job, error, true);
                for (command, reply) in std::mem::take(&mut self.yielded) {
                    self.handle(Message::Execute(command, reply));
                }
            }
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
                    let events = self
                        .core
                        .finish_job(pending.job, Some(tr!("appActor.handle2").into()));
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
                join_workers_by(&mut self.feed_workers, deadline, tr!("appActor.handle3"));
                self.finish_recording();
                if join_workers_by(&mut self.recording_stops, deadline, tr!("appActor.handle4")) > 0
                {
                    self.unfinished.recording = true;
                }
                return false;
            }
        }
        self.continue_text_recognition();
        true
    }

    /// Reap completed recognition feeder workers without blocking the actor.
    fn reap_feed_workers(&mut self) {
        reap_finished_workers(&mut self.feed_workers, tr!("appActor.handle3"));
    }

    /// 保存ワーカーの完了を回収する。Saved 通知は mailbox に残して Actor が処理する。
    fn reap_save_workers(&mut self) {
        reap_finished_workers(&mut self.save_workers, tr!("appActor.reapSaveWorkers"));
    }

    /// 完了済み録音停止スレッドを回収する。未完了スレッドには join しない。
    /// 録音開始・停止のたびと通常メッセージ処理時に呼び、JoinHandle を蓄積させない。
    fn reap_recording_stops(&mut self) {
        reap_finished_recording_workers(&mut self.recording_stops);
    }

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

    /// 文書が替わったら再生を止める。
    fn stop_after(
        &mut self,
        outcome: (CommandResult, Vec<CoreEvent>),
    ) -> (CommandResult, Vec<CoreEvent>) {
        if matches!(outcome.0, CommandResult::Accepted) {
            self.perform(vec![PlaybackAction::Stop]);
        }
        outcome
    }

    fn input_device_list(&mut self) -> Result<Vec<audio::InputDevice>, String> {
        self.refresh_meeting();
        match &self.services.microphone {
            Some(microphone) => microphone.devices(),
            None => Err(tr!("appActor.inputDeviceList").into()),
        }
    }

    #[allow(clippy::too_many_lines)] // コマンドの種類ごとの振り分け（処理は各モジュール）
    fn execute(&mut self, command: &Command) -> (CommandResult, Vec<CoreEvent>) {
        match command {
            Command::ImportAudio { path } => self.import_audio(path),
            Command::ExportAudio { path, format } => self.export_audio(path, *format),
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
            Command::RenameProject { name } => self.rename_project(name),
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
            Command::ReRecognizeSelection {
                base_doc_revision,
                from,
                to,
            } => self.start_recognition(
                |core| core.rerecognize_selection(*base_doc_revision, from, to),
                false,
            ),
            Command::CreateChunk {
                base_doc_revision,
                from,
                to,
                text: None,
            } => self.start_recognition(
                |core| core.create_chunk(*base_doc_revision, *from, *to),
                false,
            ),
            Command::RecutChunk {
                base_doc_revision,
                from,
                to,
            } => self.start_recognition(
                |core| core.recut_chunk(*base_doc_revision, *from, *to),
                false,
            ),
            // 区切りが変わらないので、選んだ範囲の再認識と同じ。
            Command::ExtractChunk {
                base_doc_revision,
                from,
                to,
            } if self.core.is_one_chunk(*base_doc_revision, from, to) => self.start_recognition(
                |core| core.rerecognize_selection(*base_doc_revision, from, to),
                false,
            ),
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
            Command::DeleteRecovery { recovery_id } => self.delete_recording_recovery(recovery_id),
            Command::StartRecording => {
                let outcome = self.start_recording();
                self.stop_after(outcome)
            }
            Command::SetPlaybackMode { mode } => {
                if *mode == PlaybackMode::Playing && self.services.player.is_none() {
                    return unavailable(tr!("appActor.execute"));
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
            Command::PlayFromText { at, loop_mode } => {
                if self.services.player.is_none() {
                    return unavailable(tr!("appActor.execute"));
                }
                let outcome = self.core.play_from_text(at, *loop_mode);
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

fn file_progress(operation: FileOperation, progress: Option<FileProgressView>) -> CoreEvent {
    CoreEvent::FileProgressChanged {
        operation,
        progress,
    }
}

/// 音声の手元の写しを作れなかった（共有先が切れると音声を読めなくなる）。
fn audio_cache_failed(reason: &str) -> CoreEvent {
    CoreEvent::Notice {
        level: contract::NoticeLevel::Warning,
        code: "audioCacheFailed".into(),
        message: tr!("appActor.audioCacheFailed", reason = reason),
    }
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
            echo: None,
            active_markers: Vec::new(),
            yielded: Vec::new(),
            catchup: std::collections::VecDeque::new(),
            pending_lock: None,
            journal: edit_journal::JournalState::default(),
            voiceprints: None,
            maintenance: maintenance::Maintenance::default(),
            app_db: app_db::AppDb::default(),
            audio_exporting: false,
            engine: engine::EngineSlot::default(),
            batch: batch::BatchRun::default(),
            opening: project_io::Opening::default(),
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
                // 長い録音では時間がかかり、待つ上限を超えることがあるので、片付けの最後に作る
                // （.vdoc は読むだけで、作っている間の置き換えにも耐えるので、ロックは要らない）。
                actor.backup_on_exit();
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
            || CommandResult::rejected(RejectCode::InvariantViolation, tr!("appActor.execute2"));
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
