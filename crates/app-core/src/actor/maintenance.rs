//! アクターのファイル操作のうち、保存履歴・バックアップ・残った一時ファイル（P4-04）。
//!
//! 判断は [`Core`](crate::core::Core) が行い、ここはファイルの読み書きとスレッドだけを受け持つ。
//!
//! - 保存の目印: 保存を始めるときアプリ管理領域の `pending-saves/` に保存先を書き、終わったら消す。
//!   強制終了で残った目印から、保存先のフォルダに残った一時ファイルを起動時に探す。
//! - バックアップ: `backups/` に置く。周期の判定は 1 分ごとの合図で行い、作成は別スレッド。

use messages::tr;
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use contract::{Command, CommandResult, CoreEvent, NoticeLevel, RejectCode};
use vdoc::BackupStore;

use super::{Actor, Message};
use crate::backup::Leftover;
use crate::playback::PlaybackAction;

type Outcome = (CommandResult, Vec<CoreEvent>);

/// 自動バックアップの時期を確かめる間隔の既定。
const DEFAULT_TICK: Duration = Duration::from_secs(60);

const PENDING_DIR: &str = "pending-saves";
const BACKUP_DIR: &str = "backups";
/// 以前の版の波形キャッシュの置き場（波形の表示を外したので、起動時に片付ける）。
const RETIRED_PEAKS_DIR: &str = "peaks";
/// エンジンへ渡すファイル（辞書）の置き場。
const ASR_DIR: &str = "asr";
/// アプリ管理 DB（設定・辞書）。
const DATABASE: &str = "app.db";

fn unreadable(message: String) -> Outcome {
    (
        CommandResult::rejected(RejectCode::ProjectUnreadable, message),
        Vec::new(),
    )
}

/// 切り取る前の音声（[`Actor::trimmed_original`]）。
pub(super) struct TrimmedOriginal {
    source: audio::AudioSource,
    vdoc: Option<PathBuf>,
}

/// アプリ管理領域のファイル操作の状態。
#[derive(Debug, Default)]
pub(super) struct Maintenance {
    pub store: Option<BackupStore>,
    /// バックアップを作っているスレッド（終了時に待つ）。
    backup_worker: Option<thread::JoinHandle<()>>,
    /// 作っている自動バックアップを止める合図。
    backup_stop: Arc<AtomicBool>,
    /// 保存のために自動バックアップを止めた（保存が終わったら作り直す）。
    backup_interrupted: bool,
    pending_dir: Option<PathBuf>,
    /// エンジンへ渡すファイルの置き場。
    asr_dir: Option<PathBuf>,
    /// 実行中の保存の目印。
    save_marker: Option<PathBuf>,
    /// 開いた .vdoc の音声の手元の写し（AT-018）。
    pub audio_cache: Option<crate::audio_cache::AudioCache>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Marker {
    target: PathBuf,
}

impl Maintenance {
    pub fn asr_dir(&self) -> Option<PathBuf> {
        self.asr_dir.clone()
    }

    #[cfg(test)]
    pub(super) fn set_asr_dir_for_test(&mut self, path: PathBuf) {
        self.asr_dir = Some(path);
    }

    /// 保存を始める: 保存先を目印に書く（書けなくても保存は続ける）。
    pub fn save_started(&mut self, target: &Path) {
        let Some(dir) = &self.pending_dir else {
            return;
        };
        let path = dir.join(format!("{:016x}.json", rand::random::<u64>()));
        let marker = Marker {
            target: target.to_path_buf(),
        };
        let written = serde_json::to_vec(&marker)
            .map_err(std::io::Error::other)
            .and_then(|bytes| std::fs::write(&path, bytes));
        match written {
            Ok(()) => self.save_marker = Some(path),
            Err(e) => eprintln!("desktop-asr: 保存の目印を書けません: {e}"),
        }
    }

    pub fn save_ended(&mut self) {
        if let Some(marker) = self.save_marker.take() {
            let _ = std::fs::remove_file(marker);
        }
    }
}

fn leftover_id(path: &Path) -> String {
    let mut hasher = DefaultHasher::new();
    path.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// 残った目印から、保存先のフォルダに残った一時ファイルを探して検査する。
/// 一時ファイルが無くなった目印は消す（保存先は置き換えが原子的なので壊れていない）。
fn scan_leftovers(pending_dir: &Path) -> Vec<Leftover> {
    let Ok(entries) = std::fs::read_dir(pending_dir) else {
        return Vec::new();
    };
    let mut found: Vec<Leftover> = Vec::new();
    for marker_path in entries.filter_map(Result::ok).map(|e| e.path()) {
        if marker_path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let marker: Option<Marker> = std::fs::read(&marker_path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok());
        let Some(marker) = marker else {
            continue;
        };
        let dir = marker
            .target
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let temps = vdoc::find_leftovers(&dir);
        if temps.is_empty() {
            let _ = std::fs::remove_file(&marker_path);
            continue;
        }
        for temp in temps {
            if found.iter().any(|l| l.temp == temp) {
                continue;
            }
            let (problem, updated_at) = match vdoc::inspect_leftover(&temp) {
                Ok(opened) => (None, Some(opened.manifest.updated_at)),
                Err(e) => (Some(e.message), None),
            };
            found.push(Leftover {
                id: leftover_id(&temp),
                temp,
                target: marker.target.clone(),
                problem,
                updated_at,
            });
        }
    }
    found
}

impl Actor {
    /// 保存履歴・バックアップ・残った一時ファイル・波形のコマンド。
    pub(super) fn execute_maintenance(&mut self, command: &Command) -> Outcome {
        match command {
            Command::RestoreRevision {
                revision_id,
                discard_unsaved,
            } => self.restore_revision(&revision_id.0, discard_unsaved.unwrap_or(false)),
            Command::BackupProject => self.start_backup(true),
            Command::RestoreBackup {
                backup_id,
                path,
                discard_unsaved,
            } => self.restore_backup(backup_id, path.as_deref(), discard_unsaved.unwrap_or(false)),
            Command::SetBackupInterval { minutes } => self.core.set_backup_interval(*minutes),
            Command::SetAutosaveInterval { minutes } => self.core.set_autosave_interval(*minutes),
            Command::RecoverLeftover {
                leftover_id,
                discard_unsaved,
            } => self.recover_leftover(leftover_id, discard_unsaved.unwrap_or(false)),
            Command::DiscardLeftover { leftover_id } => self.discard_leftover(leftover_id),
            other => self.core.execute(other),
        }
    }

    /// アプリ管理領域を取り付ける: バックアップの置き場、保存の目印、起動時の検査、周期の合図。
    pub(super) fn attach_data_dir(
        &mut self,
        data_dir: Option<&Path>,
        tick: Option<Duration>,
        sealer: Option<std::sync::Arc<dyn crate::db_backup::Sealer>>,
    ) -> Vec<CoreEvent> {
        let Some(data_dir) = data_dir else {
            return Vec::new();
        };
        let mut events = match std::fs::create_dir_all(data_dir) {
            Ok(()) => self.open_app_db(data_dir, &data_dir.join(DATABASE), sealer),
            Err(e) => self.core.attach_settings_failed(&tr!(
                "appActorMaintenance.attachDataDir",
                data_dir = data_dir.display(),
                e = e
            )),
        };
        self.maintenance.asr_dir = Some(data_dir.join(ASR_DIR));
        let store = BackupStore::open(&data_dir.join(BACKUP_DIR));
        events.extend(
            self.core
                .set_backup_store(store.as_ref().map(drop).map_err(|e| e.message.clone())),
        );
        self.maintenance.store = store.ok();
        events.extend(self.refresh_backups());

        match crate::audio_cache::AudioCache::open(&data_dir.join("cache").join("audio")) {
            Ok(cache) => self.maintenance.audio_cache = Some(cache),
            Err(e) => eprintln!("desktop-asr: {e}"),
        }

        // 以前の版が残した波形のキャッシュ（最大 256 MiB）を消す。無ければ何もしない。
        let retired = data_dir.join(RETIRED_PEAKS_DIR);
        if retired.is_dir()
            && let Err(e) = std::fs::remove_dir_all(&retired)
        {
            eprintln!("desktop-asr: 以前の波形のキャッシュを消せません: {e}");
        }

        let pending = data_dir.join(PENDING_DIR);
        match std::fs::create_dir_all(&pending) {
            Ok(()) => {
                self.maintenance.pending_dir = Some(pending.clone());
                let sender = self.sender.clone();
                let spawned =
                    thread::Builder::new()
                        .name("leftover-scan".into())
                        .spawn(move || {
                            let _ = sender.send(Message::Leftovers(scan_leftovers(&pending)));
                        });
                if let Err(e) = spawned {
                    eprintln!("desktop-asr: 一時ファイルの検査を起動できません: {e}");
                }
            }
            Err(e) => eprintln!("desktop-asr: 保存の目印の置き場を作れません: {e}"),
        }
        let every = tick.unwrap_or(DEFAULT_TICK);
        if let Err(e) = self
            .timers
            .spawn("backup-timer", self.sender.clone(), every, || Message::Tick)
        {
            eprintln!("desktop-asr: 自動バックアップの合図を起動できません: {e}");
        }
        events
    }

    /// 開いているプロジェクトのバックアップの一覧を読み直す（変わったときだけイベント）。
    pub(super) fn refresh_backups(&mut self) -> Option<CoreEvent> {
        let store = self.maintenance.store.as_ref()?;
        let items = store.list(self.core.project_state().project_id());
        self.core.set_backup_items(items)
    }

    /// バックアップを別スレッドで作る。
    pub(super) fn start_backup(&mut self, manual: bool) -> Outcome {
        let (path, project) = match self.core.begin_backup(manual) {
            Ok(started) => started,
            Err(rejected) => return (rejected, Vec::new()),
        };
        let Some(store) = self.maintenance.store.clone() else {
            let error = vdoc::VdocError::new(
                vdoc::VdocErrorKind::Io,
                tr!("appActorMaintenance.startBackup"),
            );
            let events = self.core.backup_finished(&Err(error), Vec::new());
            return (CommandResult::Accepted, events);
        };
        let sender = self.sender.clone();
        let stop = Arc::new(AtomicBool::new(false));
        self.maintenance.backup_stop = Arc::clone(&stop);
        let spawned = thread::Builder::new()
            .name("vdoc-backup".into())
            .spawn(move || {
                let result = store.create_until(&path, project, &stop);
                // 前の版の完全な複製は、自動のときに 1 つずつまとめる（利用者の指示は待たせない）。
                if !manual
                    && result.is_ok()
                    && let Err(e) = store.compact_until(project, &stop)
                    && !stop.load(Ordering::Relaxed)
                {
                    eprintln!("desktop-asr: 前のバックアップをまとめられません: {e}");
                }
                let _ = sender.send(Message::BackedUp(Box::new(result)));
            });
        let mut events = vec![self.core.backups_event()];
        match spawned {
            Ok(worker) => self.maintenance.backup_worker = Some(worker),
            Err(e) => {
                let error = vdoc::VdocError::new(
                    vdoc::VdocErrorKind::Io,
                    tr!("appActorMaintenance.startBackup2", e = e),
                );
                let items = self.core.backup_state().items().to_vec();
                events = self.core.backup_finished(&Err(error), items);
            }
        }
        (CommandResult::Accepted, events)
    }

    pub(super) fn backup_finished(
        &mut self,
        result: &Result<vdoc::BackupOutcome, vdoc::VdocError>,
    ) -> Vec<CoreEvent> {
        let items = self
            .maintenance
            .store
            .as_ref()
            .map_or_else(Vec::new, |s| s.list(self.core.project_state().project_id()));
        if self.maintenance.backup_interrupted && result.is_err() {
            return self.core.backup_stopped(items);
        }
        self.core.backup_finished(result, items)
    }

    /// 保存を始める前に、作っているバックアップが .vdoc を手放すのを待てるようにする。
    /// Windows の共有フォルダーでは、読んでいる間は置き換えられない。自動のものは止め（保存で
    /// 古くなる）、利用者が指示したものは終わるまで待つ。
    pub(super) fn yield_backup_to_save(&mut self) -> Option<thread::JoinHandle<()>> {
        if self.core.backup_state().is_automatic() {
            self.maintenance.backup_stop.store(true, Ordering::Relaxed);
            self.maintenance.backup_interrupted = true;
        }
        self.maintenance.backup_worker.take()
    }

    /// 音声の前後を切り取って保存できたら、切り取る前の音声の読み出し元と、上書きした .vdoc の場所。
    pub(super) fn trimmed_original(&self, saved: bool) -> Option<TrimmedOriginal> {
        self.core.trim().filter(|_| saved)?;
        Some(TrimmedOriginal {
            source: self.core.audio_source()?.clone(),
            vdoc: self.core.project_state().path().map(Path::to_path_buf),
        })
    }

    /// 切り取る前の音声を、アプリが持つ写しからも消す。別名で保存したときは、元の .vdoc が
    /// そのまま残るので、その写しとバックアップも残す。
    pub(super) fn discard_trimmed(&mut self, original: &TrimmedOriginal) {
        self.perform(vec![PlaybackAction::Stop]);
        let project = self.core.project_state();
        let (Some(vdoc), Some(path)) = (&original.vdoc, project.path()) else {
            return;
        };
        if vdoc != path {
            return;
        }
        if let Some(cache) = &self.maintenance.audio_cache
            && self.core.audio_source() != Some(&original.source)
        {
            cache.forget(&original.source);
        }
        if let Some(store) = &self.maintenance.store {
            store.forget_source(project.project_id(), path);
        }
    }

    /// 周期の合図: 時期なら自動バックアップを始める。
    pub(super) fn tick(&mut self) -> Vec<CoreEvent> {
        let now = std::time::Instant::now();
        self.retry_recording_tail();
        let mut events = Vec::new();
        // 自動保存（10.2）: 手動の保存と同じ（保存履歴も残す）。
        if self.core.autosave_due(now) {
            events.extend(self.save(None).1);
        }
        if self.core.backup_due(now) && !self.core.project_state().is_saving() {
            events.extend(self.start_backup(false).1);
        }
        events
    }

    /// 開いた・保存したプロジェクトに世代がまだ無ければ、周期を待たずに作る。保存のために止めた
    /// ものも作り直す。
    /// 長い録音の最初の世代は音声の複製と検査に時間がかかり、終了時に作り始めると間に合わない。
    pub(super) fn start_first_backup(&mut self) -> Vec<CoreEvent> {
        let project = self.core.project_state();
        if project.is_saving() || self.core.backup_state().is_running() {
            return Vec::new();
        }
        let missing = project.path().is_some()
            && self
                .maintenance
                .store
                .as_ref()
                .is_some_and(|store| store.list(project.project_id()).is_empty());
        if std::mem::take(&mut self.maintenance.backup_interrupted) || missing {
            self.start_backup(false).1
        } else {
            Vec::new()
        }
    }

    /// 終了時のバックアップ（前回から変わっていれば作る。作成中なら終わるのを待ってから確かめる）。
    /// 呼び出し側の待つ上限を超えると途中で終わるので、ほかの片付けを済ませてから呼ぶ。
    pub(super) fn backup_on_exit(&mut self) {
        if let Some(worker) = self.maintenance.backup_worker.take() {
            let _ = worker.join();
        }
        let project = self.core.project_state();
        let Some(path) = project.path().map(Path::to_path_buf) else {
            return;
        };
        let project = project.project_id();
        if let Some(store) = &self.maintenance.store
            && let Err(e) = store.create(&path, project)
        {
            eprintln!("desktop-asr: 終了時のバックアップを作れません: {e}");
        }
    }

    /// 保存履歴の Revision へ戻す。
    pub(super) fn restore_revision(&mut self, revision: &str, discard_unsaved: bool) -> Outcome {
        let (path, id) = match self.core.check_revision_restore(revision, discard_unsaved) {
            Ok(found) => found,
            Err(rejected) => return (rejected, Vec::new()),
        };
        match vdoc::load_revision(&path, id) {
            Ok(restored) => {
                let outcome = self.core.restore_revision(id, restored);
                self.stop_after(outcome)
            }
            Err(e) => unreadable(tr!(
                "appActorMaintenance.restoreRevision",
                message = e.message
            )),
        }
    }

    /// バックアップを検査して復元し、開く。
    pub(super) fn restore_backup(
        &mut self,
        backup_id: &str,
        path: Option<&str>,
        discard_unsaved: bool,
    ) -> Outcome {
        let (info, target) = match self
            .core
            .check_backup_restore(backup_id, path, discard_unsaved)
        {
            Ok(found) => found,
            Err(rejected) => return (rejected, Vec::new()),
        };
        // ほかで編集中の文書を、読み取り専用で開いていても置き換えない（向こうの保存とぶつかる）。
        if let Some(reason) = crate::lock::held_by_other(&target, &self.lock_owner) {
            return (
                CommandResult::rejected(RejectCode::Locked, reason),
                Vec::new(),
            );
        }
        let Some(store) = self.maintenance.store.clone() else {
            return unreadable(tr!("appActorMaintenance.restoreBackup").into());
        };
        self.maintenance.save_started(&target);
        let restored = store.restore(&info, &target);
        self.maintenance.save_ended();
        let restored = match restored {
            Ok(restored) => restored,
            Err(e) => {
                return unreadable(tr!(
                    "appActorMaintenance.restoreBackup2",
                    message = e.message
                ));
            }
        };
        let (result, mut events) =
            self.open_project(&restored.path.display().to_string(), discard_unsaved);
        if matches!(result, CommandResult::Accepted) {
            events.push(CoreEvent::Notice {
                level: NoticeLevel::Info,
                code: "backupRestored".into(),
                message: match &restored.kept {
                    Some(kept) => tr!("appActorMaintenance.restoreBackup3", kept = kept.display()),
                    None => tr!("appActorMaintenance.restoreBackup4").into(),
                },
            });
        }
        (result, events)
    }

    /// 残った一時ファイルを別名で回収して開く。
    pub(super) fn recover_leftover(&mut self, id: &str, discard_unsaved: bool) -> Outcome {
        let leftover = match self.core.find_leftover(id) {
            Ok(found) => found,
            Err(rejected) => return (rejected, Vec::new()),
        };
        if let Err(rejection) = self.core.check_project_switch(discard_unsaved) {
            return (rejection, Vec::new());
        }
        if let Some(problem) = &leftover.problem {
            return unreadable(tr!(
                "appActorMaintenance.recoverLeftover",
                problem = problem
            ));
        }
        let recovered = match vdoc::recover_leftover(&leftover.temp, &leftover.target) {
            Ok(path) => path,
            Err(e) => {
                return unreadable(tr!(
                    "appActorMaintenance.recoverLeftover2",
                    message = e.message
                ));
            }
        };
        let (result, mut events) =
            self.open_project(&recovered.display().to_string(), discard_unsaved);
        events.push(self.core.leftover_done(id));
        let opened = matches!(result, CommandResult::Accepted);
        events.push(CoreEvent::Notice {
            level: NoticeLevel::Info,
            code: "leftoverRecovered".into(),
            message: tr!(
                "appActorMaintenance.recoverLeftover4",
                recovered = recovered.display(),
                tr = if opened {
                    ""
                } else {
                    tr!("appActorMaintenance.recoverLeftover3")
                },
                target = leftover.target.display()
            ),
        });
        (result, events)
    }

    /// 利用者が選んだ残った一時ファイルを消す。
    pub(super) fn discard_leftover(&mut self, id: &str) -> Outcome {
        let leftover = match self.core.find_leftover(id) {
            Ok(found) => found,
            Err(rejected) => return (rejected, Vec::new()),
        };
        match vdoc::discard_leftover(&leftover.temp) {
            Ok(()) => (CommandResult::Accepted, vec![self.core.leftover_done(id)]),
            Err(e) => (
                CommandResult::rejected(RejectCode::FeatureUnavailable, e.message),
                Vec::new(),
            ),
        }
    }
}
