//! コアアクター: [`Core`] を専用スレッドで動かす（単一書込者, §6.1）。
//!
//! 副作用（音声ファイルの読み込み、認識器への供給、Job の終了待ち）はアクターが受け持ち、
//! 状態の変更は必ず `Core` のメソッドで行う。認識器からのイベントもアクターのスレッドへ
//! メッセージとして送られ、コマンドと同じ順序付きの経路で反映される。

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Sender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use asr_adapter::Delivery;
use audio::{
    PlayRange, Player, PlayerReport, Recorder, RecorderConfig, RecorderEvent, RecorderHandlers,
    Source,
};
use contract::{
    Command, CommandResult, CoreEvent, PlaybackMode, RejectCode, SamplePos, StreamEvent,
};
use domain::JobId;

use crate::core::Core;
use crate::playback::{PlaybackAction, position_event};
use crate::recognition::{
    AudioTrack, EngineAvailability, RecognitionInput, Recognizer, StartedJob,
};
use crate::recording::RecordingStart;
use crate::voiceprint::{VoiceprintDone, VoiceprintOp, VoiceprintService, Voiceprints, run_op};

mod app_db;
mod batch;
mod edit_journal;
mod engine;
mod maintenance;
mod recent;
mod waveform;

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
    fn open(&self) -> Result<Box<dyn Source>, String>;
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
            .field("player", &self.player.is_some())
            .field("voiceprints", &self.voiceprints)
            .field("data_dir", &self.data_dir)
            .field("engines", &self.engines.is_some())
            .field("sealer", &self.sealer.is_some())
            .finish_non_exhaustive()
    }
}

/// 保存スレッドの結果。
struct SaveDone {
    result: Result<vdoc::SaveOutcome, vdoc::VdocError>,
    cached: Option<Result<audio::AudioSource, String>>,
}

enum Message {
    Execute(Command, Sender<CommandResult>),
    Subscribe(EventSink),
    SubscribeStream(StreamSink),
    Playback(PlayerReport),
    Attach(Services, EngineAvailability),
    /// 認識器の報告（アクターが作った認識器なら世代つき）。
    Asr(Option<u64>, Box<Delivery>),
    /// ホットワードの反映の結果（ホットワードの版つき）。
    Hotwords(u64, Result<Vec<String>, String>),
    Recording(Box<RecorderEvent>),
    JobFinished(JobId, Option<String>),
    /// 認識器が異常終了した（その世代）。次に使う前に作り直す。
    EnginePanicked(u64),
    Voiceprint(Box<VoiceprintDone>),
    /// 保存スレッドの結果。
    /// 保存の結果と、音声の手元の写し（作れなければその理由）。
    Saved(Box<SaveDone>),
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
    Waveform(u64, waveform::WaveformReport),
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
    /// 共有 .vdoc の編集ロックの所有者（この実行）と、持っているロック（.vdoc とロックファイル）。
    lock_owner: crate::lock::Owner,
    held_lock: Option<(PathBuf, PathBuf)>,
    /// 別名で保存する先のロック（保存が成功したら持ち替える）。
    pending_lock: Option<(PathBuf, PathBuf)>,
    /// 未保存の編集の記録。
    journal: edit_journal::JournalState,
    services: Services,
    sinks: Vec<EventSink>,
    streams: Vec<StreamSink>,
    feeding: Option<Feeding>,
    recorder: Option<Recorder>,
    /// 声紋ストアの専用スレッドへの送り口。
    voiceprints: Option<Sender<VoiceprintOp>>,
    maintenance: maintenance::Maintenance,
    app_db: app_db::AppDb,
    /// 作成中の波形の世代と取り消しの合図。
    waveform_cancel: Option<(u64, Arc<AtomicBool>)>,
    /// アクターが作る認識器の状態。
    engine: engine::EngineSlot,
    /// バッチ文字起こし。
    batch: batch::BatchRun,
    sender: Sender<Message>,
}

impl Actor {
    #[allow(clippy::too_many_lines)] // 知らせの種類ごとの振り分け（処理は各モジュール）
    fn handle(&mut self, message: Message) -> bool {
        match message {
            Message::Execute(command, reply) => {
                let (result, mut events) = match self.core.read_only_rejection(&command) {
                    Some(rejected) => (rejected, Vec::new()),
                    None => self.execute(&command),
                };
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
            Message::Subscribe(mut sink) => {
                let mut events = self.core.snapshot_events();
                events.push(self.recent_event());
                if deliver(&mut sink, &events) {
                    self.sinks.push(sink);
                }
            }
            Message::SubscribeStream(sink) => self.streams.push(sink),
            Message::Playback(report) => {
                let events = match report {
                    PlayerReport::Position(position) => {
                        self.stream(&position_event(position));
                        Vec::new()
                    }
                    PlayerReport::Ended => self.core.set_playback_mode(PlaybackMode::Stop).1,
                    PlayerReport::Failed(message) => self.core.playback_failed(&message),
                };
                self.broadcast(&events);
            }
            Message::Attach(mut services, engine) => {
                let voiceprints = std::mem::take(&mut services.voiceprints);
                let (data_dir, tick) = (services.data_dir.take(), services.backup_tick);
                let journal_tick = services.journal_tick;
                // 録音の置き場の既定はアプリ管理領域（一時フォルダは OS が消すことがある, 16.26.1）。
                if services.recording_dir.is_none() {
                    services.recording_dir = data_dir.as_ref().map(|d| d.join("recordings"));
                }
                self.scan_recoveries(services.recording_dir.as_deref());
                let sealer = services.sealer.take();
                let recognizer = services.recognizer.take();
                if let Some(factory) = &services.engines {
                    self.core
                        .set_english_unavailable(factory.english_unavailable());
                }
                self.services = services;
                self.set_recognizer(recognizer);
                let mut events = self.core.set_engine(engine);
                events.extend(self.attach_voiceprints(voiceprints, data_dir.as_deref()));
                events.extend(self.attach_batch(data_dir.as_deref()));
                events.extend(self.attach_data_dir(data_dir.as_deref(), tick, sealer));
                // アプリ管理 DB を開いたので、最近開いたプロジェクトを読み直す。
                events.push(self.recent_event());
                self.attach_edit_journal(data_dir.as_deref(), journal_tick);
                self.broadcast(&events);
            }
            Message::Saved(done) => {
                self.maintenance.save_ended();
                let SaveDone { result, cached } = *done;
                let saved_ok = result.is_ok();
                let mut events = Vec::new();
                let cached = match cached {
                    Some(Ok(source)) => Some(source),
                    Some(Err(reason)) => {
                        events.push(audio_cache_failed(&reason));
                        None
                    }
                    None => None,
                };
                events.extend(self.core.save_finished_with(result, cached));
                if saved_ok {
                    if let Some((vdoc, lock)) = self.pending_lock.take() {
                        self.release_lock();
                        self.held_lock = Some((vdoc, lock));
                    }
                    events.extend(self.core.set_read_only(None));
                    self.journal_after_save();
                    if let Some(path) = self.core.project_state().path().map(Path::to_path_buf) {
                        events.extend(self.remember_recent(&path));
                    }
                } else {
                    self.drop_pending_lock();
                }
                if let Some(journal) = self.core.take_released_journal().filter(|_| saved_ok)
                    && let Err(e) = std::fs::remove_file(&journal)
                {
                    eprintln!(
                        "desktop-asr: 録音ファイルを片付けられません（{}）: {e}",
                        journal.display()
                    );
                }
                events.extend(self.refresh_backups());
                self.broadcast(&events);
            }
            Message::BackedUp(result) => {
                let events = self.backup_finished(&result);
                self.broadcast(&events);
            }
            Message::AppDbBackedUp(result, manual) => {
                let events = self.app_db_backup_finished(&result, manual);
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
            Message::Waveform(epoch, report) => self.waveform_report(epoch, report),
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
            Message::Asr(generation, delivery) => {
                let events = self.engine_delivery(generation, *delivery);
                self.broadcast(&events);
            }
            Message::Hotwords(version, result) => self.hotwords_report(version, result),
            Message::Recording(event) => {
                let events = self.recording_event(*event);
                self.broadcast(&events);
            }
            Message::JobFinished(job, error) => {
                if self.feeding.as_ref().is_some_and(|f| f.job == job) {
                    self.feeding = None;
                }
                let mut events = self.core.finish_job(job, error);
                let (more, actions) = self.core.playback_after_change();
                events.extend(more);
                events.extend(self.perform(actions));
                self.broadcast(&events);
            }
            Message::EnginePanicked(generation) => self.engine_panicked(generation),
            Message::Shutdown => {
                if let Some(feeding) = self.feeding.take() {
                    feeding.stop.store(true, Ordering::Release);
                }
                // バッチの処理中の Job を止め、中断と記録してから終える。
                self.batch_on_exit();
                self.release_lock();
                self.journal_on_exit();
                // 録音は残りを永続化してから止める。
                drop(self.recorder.take());
                drop(self.services.player.take());
                self.backup_on_exit();
                self.app_db_backup_on_exit();
                return false;
            }
        }
        true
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

    /// .vdoc を開く。読み込み・検査はコマンドの応答前に終える（開いている間の操作を受けない）。
    fn open_project(
        &mut self,
        path: &str,
        discard_unsaved: bool,
    ) -> (CommandResult, Vec<CoreEvent>) {
        if let Err(rejection) = self.core.check_project_switch(discard_unsaved) {
            return (rejection, Vec::new());
        }
        let unreadable = |message: String| {
            (
                CommandResult::rejected(
                    RejectCode::ProjectUnreadable,
                    format!("{message}。ファイルは変更していません。"),
                ),
                Vec::new(),
            )
        };
        let opened = match vdoc::open(Path::new(path)) {
            Ok(opened) => opened,
            Err(e) => return unreadable(format!("開けません: {}", e.message)),
        };
        let mut notices = Vec::new();
        let track = match &opened.audio {
            None => None,
            Some(entry) => {
                match AudioTrack::open_source(self.local_audio(entry, &opened.path, &mut notices)) {
                    Ok(track)
                        if track.sample_rate == entry.meta.sample_rate
                            && track.channels == entry.meta.channels
                            && track.frames == entry.meta.frames =>
                    {
                        Some(track)
                    }
                    Ok(_) => return unreadable("音声の形式・長さが記録と違います".into()),
                    Err(e) => return unreadable(format!("音声を読めません: {e}")),
                }
            }
        };
        let acquired = crate::lock::acquire(Path::new(path), &self.lock_owner);
        let mut outcome = self.core.open_project(opened, track, discard_unsaved);
        if matches!(outcome.0, CommandResult::Accepted) {
            outcome.1.extend(notices);
            outcome.1.extend(self.take_lock(Path::new(path), acquired));
            outcome.1.extend(self.remember_recent(Path::new(path)));
        } else if let crate::lock::Acquired::Owned(lock) = acquired
            && self.held_lock.as_ref().map(|(_, l)| l) != Some(&lock)
        {
            crate::lock::release(&lock, &self.lock_owner);
        }
        self.stop_after(outcome)
    }

    /// 開いた .vdoc の音声の読み出し元: 手元の写し（作れなければ .vdoc の中を直接読み、知らせる）。
    fn local_audio(
        &self,
        entry: &vdoc::AudioEntry,
        path: &Path,
        notices: &mut Vec<CoreEvent>,
    ) -> audio::AudioSource {
        let inside = entry.source(path);
        let Some(cache) = &self.maintenance.audio_cache else {
            return inside;
        };
        match cache.ensure(&inside, &entry.sha256, &entry.extension) {
            Ok(local) => local,
            Err(reason) => {
                notices.push(audio_cache_failed(&reason));
                inside
            }
        }
    }

    /// 開いた .vdoc の編集ロックの結果を反映する（前のロックは手放す）。
    fn take_lock(&mut self, vdoc: &Path, acquired: crate::lock::Acquired) -> Vec<CoreEvent> {
        match acquired {
            crate::lock::Acquired::Owned(lock) => {
                if self.held_lock.as_ref().map(|(_, l)| l) != Some(&lock) {
                    self.release_lock();
                }
                self.held_lock = Some((vdoc.to_path_buf(), lock));
                self.core.set_read_only(None)
            }
            crate::lock::Acquired::Unwritable(error) => self.read_only_lock(format!(
                "編集ロックを作れないため、読み取り専用で開きました（{error}）。"
            )),
            crate::lock::Acquired::ReadOnly(reason) => self.read_only_lock(reason),
        }
    }

    fn read_only_lock(&mut self, reason: String) -> Vec<CoreEvent> {
        self.release_lock();
        let mut events = self.core.set_read_only(Some(reason.clone()));
        events.push(CoreEvent::Notice {
            level: contract::NoticeLevel::Warning,
            code: "readOnly".into(),
            message: reason,
        });
        events
    }

    /// 持っている編集ロックを手放す。
    fn release_lock(&mut self) {
        if let Some((_, lock)) = self.held_lock.take() {
            crate::lock::release(&lock, &self.lock_owner);
        }
    }

    fn drop_pending_lock(&mut self) {
        if let Some((_, lock)) = self.pending_lock.take()
            && self.held_lock.as_ref().map(|(_, l)| l) != Some(&lock)
        {
            crate::lock::release(&lock, &self.lock_owner);
        }
    }

    /// 開いている .vdoc が替わった（新規・取り込み・閉じる等）なら、前のロックを手放す。
    fn sync_lock(&mut self) {
        let current = self.core.project_state().path().map(Path::to_path_buf);
        if self.pending_lock.is_none()
            && self
                .held_lock
                .as_ref()
                .is_some_and(|(vdoc, _)| Some(vdoc) != current.as_ref())
        {
            self.release_lock();
        }
    }

    /// 起動時に、録音の置き場に残っていた録音ファイルを調べる（その時点のものだけ）。
    fn scan_recoveries(&self, dir: Option<&Path>) {
        let found = dir
            .or(Some(
                std::env::temp_dir()
                    .join("desktop-asr-recordings")
                    .as_path(),
            ))
            .map(crate::recovery::journals_in)
            .unwrap_or_default();
        if found.is_empty() {
            return;
        }
        let sender = self.sender.clone();
        let spawned = thread::Builder::new()
            .name("recording-recovery".into())
            .spawn(move || {
                let _ = sender.send(Message::Recoveries(crate::recovery::inspect(found)));
            });
        if let Err(e) = spawned {
            eprintln!("desktop-asr: 残った録音の検査を起動できません: {e}");
        }
    }

    /// 残っていた録音を新しいプロジェクトとして開く。
    fn apply_recovery(
        &mut self,
        id: &str,
        discard_unsaved: bool,
    ) -> (CommandResult, Vec<CoreEvent>) {
        if let Err(rejection) = self.core.check_project_switch(discard_unsaved) {
            return (rejection, Vec::new());
        }
        let path = match self.core.recovery_path(id) {
            Ok(path) => path,
            Err(rejected) => return (rejected, Vec::new()),
        };
        match AudioTrack::open_source(audio::AudioSource::file(path)) {
            Ok(track) => self.core.apply_recovery(id, track, discard_unsaved),
            Err(e) => (
                CommandResult::rejected(
                    RejectCode::FileAccess,
                    format!("録音ファイルを開けません: {e}"),
                ),
                Vec::new(),
            ),
        }
    }

    /// 保存を始める（書き込み・検証・置き換えは別スレッド, 16.34.16）。
    fn save(&mut self, target: Option<&str>) -> (CommandResult, Vec<CoreEvent>) {
        if target.is_none()
            && let Some(rejected) = self.core.read_only_rejection(&Command::Save)
        {
            return (rejected, Vec::new());
        }
        // 新しい保存先なら、先に編集ロックを取る（ほかで編集中なら保存しない, 16.17.7）。
        let target_path = target
            .map(PathBuf::from)
            .or_else(|| self.core.project_state().path().map(Path::to_path_buf));
        if let Some(t) = target_path
            && self.held_lock.as_ref().map(|(v, _)| v) != Some(&t)
        {
            match crate::lock::acquire(&t, &self.lock_owner) {
                crate::lock::Acquired::Owned(lock) => self.pending_lock = Some((t, lock)),
                crate::lock::Acquired::Unwritable(reason) => {
                    return (
                        CommandResult::rejected(
                            RejectCode::FileAccess,
                            format!(
                                "保存先に書き込めません（{reason}）。保存先を選び直してください。"
                            ),
                        ),
                        Vec::new(),
                    );
                }
                crate::lock::Acquired::ReadOnly(reason) => {
                    return (
                        CommandResult::rejected(
                            RejectCode::Locked,
                            format!("保存先の .vdoc を保存できません: {reason}"),
                        ),
                        Vec::new(),
                    );
                }
            }
        }
        let (request, mut events) = match self.core.begin_save(target) {
            Ok(started) => started,
            Err(rejected) => {
                self.drop_pending_lock();
                return (rejected, Vec::new());
            }
        };
        self.maintenance.save_started(&request.target);
        let sender = self.sender.clone();
        let cache = self.maintenance.audio_cache.clone();
        let spawned = thread::Builder::new()
            .name("vdoc-save".into())
            .spawn(move || {
                let result = vdoc::save(&request.target, &request.snapshot);
                // 保存した音声の手元の写し（既にあれば大きさを見るだけ）。
                let cached = match (&result, &cache) {
                    (Ok(outcome), Some(cache)) => outcome.project.audio.as_ref().map(|entry| {
                        cache.ensure(
                            &entry.source(&outcome.project.path),
                            &entry.sha256,
                            &entry.extension,
                        )
                    }),
                    _ => None,
                };
                let _ = sender.send(Message::Saved(Box::new(SaveDone { result, cached })));
            });
        if let Err(e) = spawned {
            self.maintenance.save_ended();
            events.extend(self.core.save_finished_with(
                Err(vdoc::VdocError::new(
                    vdoc::VdocErrorKind::Io,
                    format!("保存を始められません: {e}"),
                )),
                None,
            ));
        }
        (CommandResult::Accepted, events)
    }

    fn import_audio(&mut self, path: &str) -> (CommandResult, Vec<CoreEvent>) {
        let Some(loader) = self.services.loader.clone() else {
            return unavailable("音声の読み込み機能がありません（ASRライブラリ未設定）。");
        };
        // 読み込みはコマンドの応答前に終える（取り込み中の操作を受けない）。
        match loader.load(path) {
            Ok(track) => {
                let outcome = self.core.import_audio(track);
                if matches!(outcome.0, CommandResult::Accepted) {
                    self.perform(vec![PlaybackAction::Stop]);
                }
                outcome
            }
            Err(message) => unavailable(&message),
        }
    }

    #[allow(clippy::too_many_lines)] // コマンドの種類ごとの振り分け（処理は各モジュール）
    fn execute(&mut self, command: &Command) -> (CommandResult, Vec<CoreEvent>) {
        match command {
            Command::ImportAudio { path } => self.import_audio(path),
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
            Command::Save => self.save(None),
            Command::SaveAs { path } => self.save(Some(path)),
            Command::RestoreRevision { .. }
            | Command::BackupProject
            | Command::RestoreBackup { .. }
            | Command::SetBackupInterval { .. }
            | Command::SetAutosaveInterval { .. }
            | Command::RecoverLeftover { .. }
            | Command::DiscardLeftover { .. }
            | Command::RequestWaveform { .. } => self.execute_maintenance(command),
            Command::BackupAppDb => self.start_app_db_backup(true),
            Command::RestoreAppDb { backup_id } => self.restore_app_db(backup_id),
            Command::StartRecognition => self.start_recognition(Core::start_recognition),
            Command::RequestReRecognition { chunk_ids } => {
                self.start_recognition(|core| core.request_rerecognition(chunk_ids))
            }
            Command::MergeChunks { chunk_ids, .. }
                if chunk_ids.len() >= 2
                    && self.services.recognizer.is_some()
                    && self.core.merge_rerecognizes() =>
            {
                self.start_recognition(|core| core.merge_chunks_and_rerecognize(chunk_ids))
            }
            Command::ReRecognizeRange { from, to } => {
                self.start_recognition(|core| core.rerecognize_range(*from, *to))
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
                match std::fs::remove_file(&path) {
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
                self.start_recognition(|core| core.move_chunk_boundary(chunk_id, *to))
            }
            Command::StartRecording => {
                let outcome = self.start_recording();
                self.stop_after(outcome)
            }
            Command::SetPlaybackMode { mode } => {
                if *mode == PlaybackMode::SegmentLoop && self.services.player.is_none() {
                    return unavailable("再生機能がありません（再生デバイスがありません）。");
                }
                let outcome = self.core.set_playback_mode(*mode);
                self.finish_playback(outcome)
            }
            Command::SetLoopSegment { segment_id } => {
                let outcome = self.core.set_loop_segment(segment_id);
                self.finish_playback(outcome)
            }
            Command::Seek { position } => {
                let outcome = self.core.seek(*position);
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

    /// 声紋ストアの操作（専用スレッドで 1 つずつ）。
    fn execute_voiceprint(&mut self, command: &Command) -> (CommandResult, Vec<CoreEvent>) {
        let outcome = match command {
            Command::RefreshVoiceprints => self.core.refresh_voiceprints(),
            Command::EnrollVoiceprint {
                profile_id,
                display_name,
                from,
                to,
            } => self
                .core
                .enroll_voiceprint(profile_id.as_deref(), display_name, *from, *to),
            Command::RenameVoiceprint {
                profile_id,
                display_name,
            } => self.core.rename_voiceprint(profile_id, display_name),
            Command::SetVoiceprintActive { profile_id, active } => {
                self.core.set_voiceprint_active(profile_id, *active)
            }
            Command::DeleteVoiceprint { profile_id } => self.core.delete_voiceprint(profile_id),
            Command::BackupVoiceprints { passphrase } => {
                self.core.backup_voiceprints(passphrase.as_deref())
            }
            Command::RestoreVoiceprints {
                backup_id,
                path,
                passphrase,
            } => self.core.restore_voiceprints(
                backup_id.as_deref(),
                path.as_deref(),
                passphrase.as_deref(),
            ),
            _ => return self.core.execute(command),
        };
        self.voiceprint_op(outcome)
    }

    /// 認識（全体・再認識）を始め、供給スレッドを起こす。
    fn start_recognition(
        &mut self,
        start: impl FnOnce(&mut Core) -> Result<StartedJob, CommandResult>,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let Some(recognizer) = self.services.recognizer.clone() else {
            return unavailable("音声認識を使えません（ASRライブラリ未設定）。");
        };
        let (job, input, mut events) = match start(&mut self.core) {
            Ok(started) => started,
            Err(rejected) => return (rejected, Vec::new()),
        };
        if self.core.stop_playback_in_lock() {
            self.perform(vec![PlaybackAction::Stop]);
            events.push(self.core.playback_event());
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.feeding = Some(Feeding {
            job: job.id,
            stop: Arc::clone(&stop),
        });
        let sender = self.sender.clone();
        let generation = self.engine.generation();
        // 供給と確定待ちは別スレッドで行い、その間もコマンドとイベントを処理する。
        let spawned = thread::Builder::new()
            .name("asr-feed".into())
            .spawn(move || {
                // エンジンが落ちても（panic）Job を終わらせる（認識中のまま止まらない, P9）。
                let result = guarded(&sender, generation, || {
                    feed(recognizer.as_ref(), &input, &stop)
                });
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

    fn start_recording(&mut self) -> (CommandResult, Vec<CoreEvent>) {
        let Some(microphone) = self.services.microphone.clone() else {
            return unavailable("録音機能がありません。");
        };
        if let Err(rejected) = self.core.check_recording_start() {
            return (rejected, Vec::new());
        }
        let source = match microphone.open() {
            Ok(source) => source,
            Err(message) => return unavailable(&message),
        };
        let dir = self
            .services
            .recording_dir
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join("desktop-asr-recordings"));
        let config = match recording_config(&dir) {
            Ok(config) => config,
            Err(message) => return unavailable(&message),
        };
        // 認識器があれば、新しい時間軸で供給を始める。
        let recognizer = self
            .services
            .recognizer
            .clone()
            .filter(|_| self.core.engine_usable())
            .filter(|r| match r.new_session() {
                Ok(()) => true,
                Err(e) => {
                    eprintln!("app-core: 録音中の認識を始められません: {e}");
                    false
                }
            });
        let start = RecordingStart {
            path: config.journal_path.to_string_lossy().into_owned(),
            sample_rate: source.sample_rate(),
            channels: source.channels(),
            device: source.device_name(),
        };
        let sender = self.sender.clone();
        let feed = recognizer.clone();
        let handlers = RecorderHandlers {
            on_event: Box::new(move |event| {
                let _ = sender.send(Message::Recording(Box::new(event)));
            }),
            on_pcm: Box::new(move |pcm| {
                if let Some(recognizer) = &feed
                    && let Err(e) = recognizer.feed(pcm)
                {
                    eprintln!("app-core: 認識器へ供給できません: {e}");
                }
            }),
        };
        // 録音スレッドの知らせはこのコマンドの処理後に届くので、先に始めてよい。
        let recorder = match Recorder::start(source, &config, handlers) {
            Ok(recorder) => recorder,
            Err(e) => return unavailable(&e.to_string()),
        };
        match self.core.begin_recording(start, recognizer.is_some()) {
            Ok((_, events)) => {
                self.recorder = Some(recorder);
                (CommandResult::Accepted, events)
            }
            Err(rejected) => (rejected, Vec::new()),
        }
    }

    /// 録音スレッドを止め、録音中の認識を確定させる（待つ処理は別スレッドで行う）。
    fn finish_recording(&mut self) {
        let Some(recorder) = self.recorder.take() else {
            return;
        };
        recorder.request_stop();
        let job = self.core.recording().and_then(|r| r.job);
        let recognizer = job.and(self.services.recognizer.clone());
        let sender = self.sender.clone();
        let generation = self.engine.generation();
        let spawned = thread::Builder::new()
            .name("recording-stop".into())
            .spawn(move || {
                // 残りの音声を永続化し、認識器へ渡し終えてから確定させる。
                recorder.stop();
                if let (Some(job), Some(recognizer)) = (job, recognizer) {
                    let result = guarded(&sender, generation, || recognizer.finish());
                    let _ = sender.send(Message::JobFinished(job, result.err()));
                }
            });
        if let Err(e) = spawned {
            eprintln!("app-core: 録音を止めるスレッドを起動できません: {e}");
        }
    }

    fn recording_event(&mut self, event: RecorderEvent) -> Vec<CoreEvent> {
        match event {
            RecorderEvent::Progress {
                captured,
                persisted,
            } => {
                self.stream(&StreamEvent::RecordingHead {
                    captured_until: SamplePos(captured),
                    persisted_until: SamplePos(persisted),
                });
                self.core.recording_progress(captured, persisted)
            }
            RecorderEvent::PersistFailed { failure, message } => {
                self.core.recording_persist_failed(&failure, &message)
            }
            RecorderEvent::PersistRecovered => self.core.recording_persist_recovered(),
            RecorderEvent::SourceFailed(message) => {
                let events = self.core.recording_source_failed(&message);
                self.finish_recording();
                events
            }
            RecorderEvent::Stopped(audio) => self.core.recording_stopped(&audio),
        }
    }

    /// 声紋ストアの専用スレッドを起こし、最初の読み込みを頼む。
    fn attach_voiceprints(
        &mut self,
        service: VoiceprintService,
        data_dir: Option<&Path>,
    ) -> Vec<CoreEvent> {
        // 前のスレッドは送り口を捨てると、受け付け済みの操作を終えてから止まる。
        self.voiceprints = None;
        let store = match service {
            VoiceprintService::Store(store) => store,
            VoiceprintService::Unavailable(reason) => {
                return self.core.voiceprints_attached(Some(reason));
            }
        };
        // バックアップの置き場（作れなければバックアップなしで動かし、理由を出す）。
        let mut events = Vec::new();
        let backups = data_dir.and_then(|dir| {
            crate::voiceprint_backup::VoiceprintBackups::open(
                &dir.join("backups").join("voiceprints"),
            )
            .inspect_err(|reason| {
                events.push(CoreEvent::Notice {
                    level: contract::NoticeLevel::Warning,
                    code: "voiceprintBackupFailed".into(),
                    message: reason.clone(),
                });
            })
            .ok()
        });
        match spawn_voiceprints(
            store,
            self.engine.shared.clone(),
            self.sender.clone(),
            backups,
        ) {
            Ok(ops) => {
                events.extend(self.core.voiceprints_attached(None));
                let _ = ops.send(VoiceprintOp::Refresh);
                self.voiceprints = Some(ops);
                events
            }
            Err(e) => self
                .core
                .voiceprints_attached(Some(format!("声紋ストアのスレッドを起動できません: {e}"))),
        }
    }

    fn voiceprint_op(
        &mut self,
        outcome: Result<(VoiceprintOp, Vec<CoreEvent>), CommandResult>,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let (op, events) = match outcome {
            Ok(started) => started,
            Err(rejected) => return (rejected, Vec::new()),
        };
        let sent = self
            .voiceprints
            .as_ref()
            .is_some_and(|ops| ops.send(op).is_ok());
        if sent {
            (CommandResult::Accepted, events)
        } else {
            let events = self
                .core
                .voiceprints_attached(Some("声紋ストアのスレッドが止まっています。".into()));
            (
                CommandResult::rejected(RejectCode::FeatureUnavailable, "声紋ストアを使えません。"),
                events,
            )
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
                PlaybackAction::Play { source, start, end } => match audio::open_source(&source) {
                    Ok(reader) => {
                        player.play(
                            reader,
                            PlayRange {
                                start,
                                end,
                                looping: true,
                            },
                        );
                    }
                    Err(e) => {
                        player.stop();
                        events.extend(self.core.playback_failed(&e.to_string()));
                        break;
                    }
                },
                PlaybackAction::SetRange {
                    start,
                    end,
                    restart,
                } => {
                    player.set_range(
                        PlayRange {
                            start,
                            end,
                            looping: true,
                        },
                        restart,
                    );
                }
                PlaybackAction::Seek(position) => player.seek(position),
                PlaybackAction::Rate(rate) => player.set_speed(rate),
                PlaybackAction::Volume(volume) => player.set_volume(volume),
                PlaybackAction::Stop => player.stop(),
            }
        }
        events
    }

    fn stream(&mut self, event: &StreamEvent) {
        self.streams
            .retain_mut(|sink| catch_unwind(AssertUnwindSafe(|| sink(event))).unwrap_or(false));
    }

    fn broadcast(&mut self, events: &[CoreEvent]) {
        if !events.is_empty() {
            self.sinks.retain_mut(|sink| deliver(sink, events));
        }
    }
}

/// 1 秒ずつ供給する（取り消しを早く反映するため）。最後に確定を待つ。
fn feed(
    recognizer: &dyn Recognizer,
    input: &RecognitionInput,
    stop: &AtomicBool,
) -> Result<(), String> {
    const STEP: usize = asr_adapter::SAMPLE_RATE;
    recognizer.new_session()?;
    match input {
        RecognitionInput::Samples(samples) => {
            for piece in samples.chunks(STEP) {
                if stop.load(Ordering::Acquire) {
                    return Ok(());
                }
                recognizer.feed(piece.to_vec())?;
            }
        }
        RecognitionInput::File(source) => feed_file(recognizer, source, 0, u64::MAX, stop)?,
        RecognitionInput::FileRange { source, start, end } => {
            feed_file(recognizer, source, *start, *end, stop)?;
        }
    }
    if stop.load(Ordering::Acquire) {
        return Ok(());
    }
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

/// 音声ファイルの `start..end`（原本のフレーム）を 16 kHz mono へ変換しながら供給する。
fn feed_file(
    recognizer: &dyn Recognizer,
    source: &audio::AudioSource,
    start: u64,
    end: u64,
    stop: &AtomicBool,
) -> Result<(), String> {
    let mut reader = audio::open_source(source).map_err(|e| e.to_string())?;
    let mut resampler = audio::StreamResampler::new(reader.sample_rate(), reader.channels())
        .map_err(|e| e.to_string())?;
    let frames = u64::from(reader.sample_rate());
    let (mut position, mut raw, mut pcm) = (start, Vec::new(), Vec::new());
    while position < end {
        if stop.load(Ordering::Acquire) {
            return Ok(());
        }
        raw.clear();
        let want = usize::try_from(frames.min(end - position)).unwrap_or(usize::MAX);
        let n = reader
            .read_at(position, want, &mut raw)
            .map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        position += n as u64;
        resampler
            .process(&raw, &mut pcm)
            .map_err(|e| e.to_string())?;
        if !pcm.is_empty() {
            recognizer.feed(std::mem::take(&mut pcm))?;
        }
    }
    resampler.finish(&mut pcm).map_err(|e| e.to_string())?;
    if !pcm.is_empty() {
        recognizer.feed(pcm)?;
    }
    Ok(())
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

/// 声紋ストアの専用スレッド。操作を 1 つずつ行い、結果をアクターへ返す。
/// ロック待ち（最大 10 秒）や話者モデルの読み込みの間も、アクターはコマンドを処理し続ける。
fn spawn_voiceprints(
    mut store: Box<dyn Voiceprints>,
    recognizer: engine::SharedRecognizer,
    sender: Sender<Message>,
    backups: Option<crate::voiceprint_backup::VoiceprintBackups>,
) -> std::io::Result<Sender<VoiceprintOp>> {
    let (ops, receiver) = mpsc::channel::<VoiceprintOp>();
    thread::Builder::new()
        .name("voiceprints".into())
        .spawn(move || {
            for op in receiver {
                let current = recognizer.lock().ok().and_then(|r| r.clone());
                let ctx = crate::voiceprint::OpContext {
                    backups: backups.clone(),
                    recognizer: current.clone(),
                };
                let done = run_op(store.as_mut(), op, &ctx);
                if done.changed()
                    && let Some(recognizer) = current
                {
                    recognizer.reload_voiceprints();
                }
                if sender.send(Message::Voiceprint(Box::new(done))).is_err() {
                    break;
                }
            }
        })?;
    Ok(ops)
}

/// 新しい録音ジャーナルの設定（既存のファイルと重ならない名前）。
fn recording_config(dir: &Path) -> Result<RecorderConfig, String> {
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("録音の保存先を作れません（{}）: {e}", dir.display()))?;
    let mut config = RecorderConfig::new(dir.join("recording.jrn"));
    for n in 0..1000 {
        let name = if n == 0 {
            format!("recording-{}.jrn", config.created_ms)
        } else {
            format!("recording-{}-{n}.jrn", config.created_ms)
        };
        let path = dir.join(name);
        if !path.exists() {
            config.journal_path = path;
            return Ok(config);
        }
    }
    Err("録音ファイルの名前を決められません。".into())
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
            streams: Vec::new(),
            feeding: None,
            recorder: None,
            lock_owner: crate::lock::Owner::current(),
            held_lock: None,
            pending_lock: None,
            journal: edit_journal::JournalState::default(),
            voiceprints: None,
            maintenance: maintenance::Maintenance::default(),
            app_db: app_db::AppDb::default(),
            waveform_cancel: None,
            engine: engine::EngineSlot::default(),
            batch: batch::BatchRun::default(),
            sender: sender.clone(),
        };
        let worker = thread::Builder::new()
            .name("core-actor".into())
            .spawn(move || {
                for message in receiver {
                    if !actor.handle(message) {
                        break;
                    }
                    actor.maintain_waveform();
                    actor.maintain_engine();
                    actor.maintain_batch();
                }
                if let Some((_, cancel)) = actor.waveform_cancel.take() {
                    cancel.store(true, Ordering::Release);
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

    /// 高頻度ストリーム（再生位置・録音の境界）を購読する。
    pub fn subscribe_stream(&self, sink: StreamSink) {
        let _ = self.sender.send(Message::SubscribeStream(sink));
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
        move |delivery| {
            let _ = sender.send(Message::Asr(None, Box::new(delivery)));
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
