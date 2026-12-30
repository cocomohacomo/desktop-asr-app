//! アクターのファイル操作のうち、プロジェクトを開く・保存する・音声を取り込む・ロック・復旧。

use messages::tr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::thread::{self};

use asr_adapter::{discover_owned_journals_for_project, inspect_owned_journal};
use contract::{
    Command, CommandResult, CoreEvent, FileOperation, FileProgressView, FileStage, NoticeLevel,
    Progress, RejectCode,
};
use vdoc::progress::{self, ProgressStage, ProgressStep};

use super::{Actor, Message, SaveDone, SavePurpose, audio_cache_failed, unavailable};
use crate::playback::PlaybackAction;
use crate::project::SaveRequest;
use crate::recognition::AudioTrack;

/// 読み書きするスレッドから、進み具合をアクターへ送る。
#[derive(Clone)]
struct ProgressSender {
    sender: Sender<Message>,
    operation: FileOperation,
    /// 開く世代・保存の番号。
    id: u64,
    name: String,
}

impl ProgressSender {
    /// 測れない段階（割合なし）。
    fn stage(&self, stage: FileStage) {
        self.send(stage, Progress::Indeterminate);
    }

    fn send(&self, stage: FileStage, progress: Progress) {
        let view = FileProgressView {
            name: self.name.clone(),
            stage,
            progress,
        };
        self.tell(Some(Box::new(view)));
    }

    fn tell(&self, view: Option<Box<FileProgressView>>) {
        let message = Message::FileProgress(self.operation, self.id, view);
        let _ = self.sender.send(message);
    }

    /// `body` の読み書きを数えて知らせる。
    fn watch<T>(self, body: impl FnOnce() -> T) -> T {
        let stage = match self.operation {
            FileOperation::Open => ProgressStage::Reading,
            FileOperation::Save => ProgressStage::Writing,
        };
        let report = move |step: ProgressStep| {
            let stage = match step.stage {
                ProgressStage::Reading => FileStage::Reading,
                ProgressStage::Writing => FileStage::Writing,
                ProgressStage::Syncing => FileStage::Syncing,
                ProgressStage::Verifying => FileStage::Verifying,
                ProgressStage::Caching => FileStage::Caching,
            };
            let (done, total) = (step.done, step.total);
            // ディスクへの書き出しの待ち時間は測れない。
            let progress = match stage {
                FileStage::Syncing => Progress::Indeterminate,
                _ => Progress::Determinate { done, total },
            };
            self.send(stage, progress);
        };
        progress::watch(stage, report, body)
    }
}

impl Drop for ProgressSender {
    /// 読み書きのスレッドが異常終了したら、結果は届かないので表示だけ消す。
    fn drop(&mut self) {
        if thread::panicking() {
            self.tell(None);
        }
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into_owned())
}

/// 読み込んだ .vdoc・音声・知らせ。
type Prepared = (vdoc::OpenedProject, Option<AudioTrack>, Vec<CoreEvent>);

/// 別スレッドで読み込んだ「開く」の結果。
pub(super) struct OpenDone {
    generation: u64,
    edit_key: (domain::Id16, u64),
    path: String,
    discard_unsaved: bool,
    prepared: Result<Prepared, CommandResult>,
    pub(super) reply: Sender<CommandResult>,
}

impl OpenDone {
    pub(super) fn generation(&self) -> u64 {
        self.generation
    }
}

/// 同時に読み込むスレッドの上限。古い読み込みは途中でやめるので、普段は 1 本だけが働く。余りは、
/// 応答しない共有フォルダーなどで止まった読み込みがあっても、ほかのファイルを開けるようにするため。
const MAX_OPEN_WORKERS: usize = 4;

/// 「開く」の要求。
struct OpenRequest {
    generation: u64,
    edit_key: (domain::Id16, u64),
    path: String,
    discard_unsaved: bool,
    reply: Sender<CommandResult>,
}

/// 「開く」の読み込みの状態。
#[derive(Default)]
pub(super) struct Opening {
    /// 新しい「開く」で古い結果を捨てるための世代（R27-1）。
    pub(super) generation: u64,
    /// 読み込み中（裏の再認識は、開くのを妨げないよう始めない）。
    pub(super) running: bool,
    /// `generation` の写し。読み込みスレッドが、自分が古くなったら途中でやめる。
    latest: Arc<AtomicU64>,
    /// 働いているスレッドの数（やめる途中のもの・止まっているものを含む）。
    workers: usize,
    /// スレッドが上限のとき、空きを待つ最後の要求。
    waiting: Option<OpenRequest>,
}

impl Opening {
    /// 今までの「開く」をすべて古いものにする。待っていた要求には、その場で断る。
    pub(super) fn supersede(&mut self) -> u64 {
        self.generation = self.generation.wrapping_add(1);
        self.latest.store(self.generation, Ordering::Release);
        if let Some(request) = self.waiting.take() {
            let _ = request.reply.send(superseded());
        }
        self.generation
    }
}

fn superseded() -> CommandResult {
    CommandResult::rejected(
        RejectCode::StaleRevision,
        tr!("appActorProjectIo.superseded"),
    )
}

/// 読み込みスレッドの終わりを、異常終了でも必ず知らせる。
struct OpenWorker(Sender<Message>);

impl Drop for OpenWorker {
    fn drop(&mut self) {
        let _ = self.0.send(Message::OpenWorkerEnded);
    }
}

/// .vdoc を読み、音声を開いて記録と照らす（ファイルは変えない。どのスレッドでもよい）。
fn prepare_open(
    path: &str,
    cache: Option<&crate::audio_cache::AudioCache>,
) -> Result<Prepared, CommandResult> {
    #[cfg(test)]
    open_tests::gate(path);
    let unreadable = |message: String| {
        CommandResult::rejected(
            RejectCode::ProjectUnreadable,
            tr!("appActorProjectIo.prepareOpen", message = message),
        )
    };
    if cache.is_some() {
        // 音声の写しを確かめる分（ファイルの大きさは、ほぼ音声の大きさ）。
        progress::reserve(std::fs::metadata(path).map_or(0, |m| m.len()));
    }
    let opened = vdoc::open(Path::new(path))
        .map_err(|e| unreadable(tr!("appActorProjectIo.prepareOpen2", message = e.message)))?;
    if progress::cancelled() {
        return Err(superseded());
    }
    let mut notices = Vec::new();
    let track = match &opened.audio {
        None => None,
        Some(entry) => {
            let source = local_audio(cache, entry, &opened.path, &mut notices);
            if progress::cancelled() {
                return Err(superseded());
            }
            match AudioTrack::open_recorded(source, entry.meta.frames) {
                Ok(Some(track))
                    if track.sample_rate == entry.meta.sample_rate
                        && track.channels == entry.meta.channels =>
                {
                    Some(track)
                }
                Ok(_) => return Err(unreadable(tr!("appActorProjectIo.prepareOpen3").into())),
                Err(e) => return Err(unreadable(tr!("appActorProjectIo.prepareOpen4", e = e))),
            }
        }
    };
    Ok((opened, track, notices))
}

/// 保存先へ書き、保存した音声の手元の写しを用意する。
fn write_project(
    request: &SaveRequest,
    cache: Option<&crate::audio_cache::AudioCache>,
) -> (
    vdoc::VdocResult<vdoc::SaveOutcome>,
    Option<Result<audio::AudioSource, String>>,
) {
    if let (Some(_), Some(audio)) = (cache, &request.snapshot.audio) {
        progress::reserve(audio.work());
    }
    // 故障注入点: 保存の書き込みが終わらない・失敗する（終了の期限との競合の試験）。
    let result = crate::fault::point("project.save_write")
        .map_err(|e| vdoc::VdocError::new(vdoc::VdocErrorKind::Io, e))
        .and_then(|()| vdoc::save(&request.target, &request.snapshot));
    #[cfg(test)]
    let result = super::save_durability_tests::inject(&request.target, result);
    // 原本をそのまま写して保存したなら、その全体を読んで数えた SHA-256 が、保存した記録の値になる。
    let read = match &request.snapshot.audio {
        Some(vdoc::AudioPayload::Original { source, .. }) => Some(source),
        _ => None,
    };
    if let (Some(audio @ vdoc::AudioPayload::Imported { .. }), Ok(outcome), Some(_)) =
        (&request.snapshot.audio, &result, cache)
        && let Some(entry) = &outcome.project.audio
    {
        // 動画から音声だけを取り出すと、写しは見積もりより小さい。
        progress::release(audio.work());
        progress::reserve(entry.slice.len);
    }
    // 保存した音声の手元の写し（既にあれば中身を確かめるだけ。いま読んだ写しなら読み直さない）。
    let cached = match (&result, cache) {
        (Ok(outcome), Some(cache)) => outcome.project.audio.as_ref().map(|entry| {
            cache.ensure_after_reading(
                &entry.source(&outcome.project.path),
                &entry.sha256,
                &entry.extension,
                read,
            )
        }),
        _ => None,
    };
    (result, cached)
}

/// 開いた .vdoc の音声の読み出し元: 手元の写し（作れなければ .vdoc の中を直接読み、知らせる）。
fn local_audio(
    cache: Option<&crate::audio_cache::AudioCache>,
    entry: &vdoc::AudioEntry,
    path: &Path,
    notices: &mut Vec<CoreEvent>,
) -> audio::AudioSource {
    let inside = entry.source(path);
    let Some(cache) = cache else {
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

impl Actor {
    /// .vdoc を開く（同じスレッドで読み込む。復旧・バックアップからの復元の続き）。
    pub(super) fn open_project(
        &mut self,
        path: &str,
        discard_unsaved: bool,
    ) -> (CommandResult, Vec<CoreEvent>) {
        if let Err(rejection) = self.core.check_project_switch(discard_unsaved) {
            return (rejection, Vec::new());
        }
        let prepared = prepare_open(path, self.maintenance.audio_cache.as_ref());
        self.apply_open(path, prepared, discard_unsaved)
    }

    /// 利用者の「開く」（R27-1）: 読み込み・音声の検査・手元の写しは別スレッドで行い、
    /// その間もほかのコマンドとイベントを処理する。応答は読み終えてから返す。
    /// すぐ断るときは送り先と応答を返す（呼び出し側が送る）。
    pub(super) fn begin_open_project(
        &mut self,
        path: &str,
        discard_unsaved: bool,
        reply: Sender<CommandResult>,
    ) -> Option<(Sender<CommandResult>, CommandResult)> {
        if let Err(rejection) = self.core.check_project_switch(discard_unsaved) {
            return Some((reply, rejection));
        }
        let request = OpenRequest {
            generation: self.opening.supersede(),
            edit_key: self.core.edit_key(),
            path: path.to_owned(),
            discard_unsaved,
            reply,
        };
        self.opening.running = true;
        if self.opening.workers < MAX_OPEN_WORKERS {
            self.start_open(request);
        } else {
            self.opening.waiting = Some(request);
        }
        None
    }

    /// 読み込みスレッドが 1 本終わった: 待っている要求があれば始める。
    pub(super) fn open_worker_ended(&mut self) {
        self.opening.workers = self.opening.workers.saturating_sub(1);
        if let Some(request) = self.opening.waiting.take() {
            self.start_open(request);
        }
    }

    fn start_open(&mut self, request: OpenRequest) {
        let OpenRequest {
            generation,
            edit_key,
            path,
            discard_unsaved,
            reply,
        } = request;
        self.opening.workers += 1;
        let worker = OpenWorker(self.sender.clone());
        let latest = Arc::clone(&self.opening.latest);
        let cancelled = move || latest.load(Ordering::Acquire) != generation;
        let cache = self.maintenance.audio_cache.clone();
        let sender = self.sender.clone();
        let progress = ProgressSender {
            sender: sender.clone(),
            operation: FileOperation::Open,
            id: generation,
            name: file_name(Path::new(&path)),
        };
        // スレッドを作れなかったときの応答の分。
        let (failed_path, failed_reply) = (path.clone(), reply.clone());
        let task = move || {
            // 結果を送ってから終わりを知らせる（後に作ったものから破棄される）。
            let _worker = worker;
            progress.stage(FileStage::Reading);
            let watched = progress.clone();
            let mut prepared = watched.watch(|| {
                progress::cancel_when(cancelled.clone());
                prepare_open(&path, cache.as_ref())
            });
            if cancelled() {
                // 使わない文書を、アクターが受け取るまで持ち続けない。
                prepared = Err(superseded());
            }
            progress.stage(FileStage::Preparing);
            let _ = sender.send(Message::Opened(Box::new(OpenDone {
                generation,
                edit_key,
                path,
                discard_unsaved,
                prepared,
                reply,
            })));
        };
        #[cfg(test)]
        let refused = open_tests::refuse_thread(&failed_path);
        #[cfg(not(test))]
        let refused = Ok(());
        let spawned = refused.and_then(|()| {
            thread::Builder::new()
                .name("project-open".into())
                .spawn(task)
        });
        // スレッドを作れなければ、開かずに断る。ここ（アクター）で読むと、読み終えるまで
        // 編集も録音の操作も止まる。応答と後片付けは、読めなかったときと同じ経路で行う。
        if let Err(error) = spawned {
            let _ = self.sender.send(Message::Opened(Box::new(OpenDone {
                generation,
                edit_key,
                path: failed_path,
                discard_unsaved,
                prepared: Err(CommandResult::rejected(
                    RejectCode::ProjectUnreadable,
                    tr!("appActorProjectIo.startOpen", error = error),
                )),
                reply: failed_reply,
            })));
        }
    }

    /// 別スレッドで読み込んだ結果を反映する。新しい「開く」が来ていれば捨て、読み込み中に
    /// 今のプロジェクトが変わっていれば（未保存を捨てる許可は読み込み前の状態に対するもの）開かない。
    pub(super) fn finish_open_project(
        &mut self,
        done: OpenDone,
    ) -> (CommandResult, Vec<CoreEvent>) {
        if done.generation != self.opening.generation {
            return (superseded(), Vec::new());
        }
        if self.core.edit_key() != done.edit_key {
            return (
                CommandResult::rejected(
                    RejectCode::UnsavedChanges,
                    tr!("appActorProjectIo.finishOpenProject"),
                ),
                Vec::new(),
            );
        }
        if let Err(rejection) = self.core.check_project_switch(done.discard_unsaved) {
            return (rejection, Vec::new());
        }
        self.apply_open(&done.path, done.prepared, done.discard_unsaved)
    }

    fn apply_open(
        &mut self,
        path: &str,
        prepared: Result<Prepared, CommandResult>,
        discard_unsaved: bool,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let (opened, track, notices) = match prepared {
            Ok(prepared) => prepared,
            Err(rejection) => return (rejection, Vec::new()),
        };
        let acquired = crate::lock::acquire(Path::new(path), &self.lock_owner);
        let mut outcome = self.core.open_project(opened, track, discard_unsaved);
        if matches!(outcome.0, CommandResult::Accepted) {
            outcome.1.extend(notices);
            // Do not inspect while another process may still own the project and its journal.
            if matches!(&acquired, crate::lock::Acquired::Owned(_)) {
                self.inspect_startup_asr_recovery();
            }
            let owned = matches!(&acquired, crate::lock::Acquired::Owned(_));
            let lock_events = self.take_lock(Path::new(path), acquired);
            if owned {
                outcome.1.extend(lock_events);
            } else {
                // 開いた直後の「編集できる」状態を一度も見せない（R-01）。読み取り専用を
                // 反映した後の ProjectChanged だけを出す。
                outcome
                    .1
                    .retain(|event| !matches!(event, CoreEvent::ProjectChanged { .. }));
                outcome.1.push(self.core.project_event());
                outcome.1.extend(
                    lock_events
                        .into_iter()
                        .filter(|event| !matches!(event, CoreEvent::ProjectChanged { .. })),
                );
            }
            outcome.1.extend(self.remember_recent(Path::new(path)));
            outcome.1.extend(self.start_first_backup());
        } else if let crate::lock::Acquired::Owned(lock) = acquired
            && self.held_lock.as_ref().map(|(_, l)| l) != Some(&lock)
        {
            crate::lock::release(&lock, &self.lock_owner);
        }
        self.stop_after(outcome)
    }

    /// Schedule a read-only startup journal inspection away from the actor thread.
    #[allow(clippy::too_many_lines)] // One immutable project snapshot feeds the worker.
    pub(super) fn inspect_startup_asr_recovery(&self) {
        if self.core.recognition_busy() {
            // 今書いているジャーナルを「中断した認識」と取り違えない。
            return;
        }
        let Some(directory) = self
            .maintenance
            .asr_dir()
            .map(|dir| super::engine::journal_dir(&dir))
        else {
            let _ = self.sender.send(Message::AsrRecoveryInspection(
                self.core.project_state().project_id().to_string(),
                self.core.revision(),
                vec![CoreEvent::AsrRecoveryCandidatesChanged {
                    candidates: Vec::new(),
                }],
            ));
            return;
        };
        let core_revision = self.core.revision();
        let project = self.core.project_state();
        let project_id = project.project_id().to_string();
        let bindings = match project.journal_recovery_bindings() {
            Ok(bindings) => bindings,
            Err(error) => {
                let event = asr_recovery_notice(
                    "asrRecoveryInspectionFailed",
                    tr!("appActorProjectIo.inspectStartupAsrRecovery", error = error),
                );
                let _ = self.sender.send(Message::AsrRecoveryInspection(
                    project_id,
                    core_revision,
                    vec![event],
                ));
                return;
            }
        };

        let content_epoch = match project.content_epoch() {
            Ok(epoch) => epoch.map(|value| value.to_string()),
            Err(error) => {
                let event = asr_recovery_notice(
                    "asrRecoveryInspectionFailed",
                    tr!(
                        "appActorProjectIo.inspectStartupAsrRecovery2",
                        error = error
                    ),
                );
                let _ = self.sender.send(Message::AsrRecoveryInspection(
                    project_id,
                    core_revision,
                    vec![event],
                ));
                return;
            }
        };

        let mut cursors = std::collections::HashMap::new();
        let mut cursor_errors = std::collections::HashSet::new();
        for binding in &bindings {
            match project.applied_event_sequence(&binding.journal_id) {
                Ok(sequence) => {
                    cursors.insert(binding.journal_id.clone(), sequence);
                }
                Err(_) => {
                    cursor_errors.insert(binding.journal_id.clone());
                }
            }
        }

        let sender = self.sender.clone();
        let task_project_id = project_id.clone();
        let task_core_revision = core_revision;
        let task = move || {
            let events = match inspect_asr_recovery_candidates(
                &directory,
                &task_project_id,
                content_epoch.as_deref(),
                &bindings,
                &cursors,
                &cursor_errors,
            ) {
                Ok(events) => events,
                Err(error) => vec![asr_recovery_notice("asrRecoveryInspectionFailed", error)],
            };
            let _ = sender.send(Message::AsrRecoveryInspection(
                task_project_id,
                task_core_revision,
                events,
            ));
        };
        if let Err(error) = thread::Builder::new()
            .name("asr-recovery-inspection".into())
            .spawn(task)
        {
            let event = asr_recovery_notice(
                "asrRecoveryInspectionFailed",
                tr!(
                    "appActorProjectIo.inspectStartupAsrRecovery3",
                    error = error
                ),
            );
            let _ = self.sender.send(Message::AsrRecoveryInspection(
                project_id,
                core_revision,
                vec![event],
            ));
        }
    }

    /// 開いた .vdoc の編集ロックの結果を反映する（前のロックは手放す）。
    pub(super) fn take_lock(
        &mut self,
        vdoc: &Path,
        acquired: crate::lock::Acquired,
    ) -> Vec<CoreEvent> {
        match acquired {
            crate::lock::Acquired::Owned(lock) => {
                if self.held_lock.as_ref().map(|(_, l)| l) != Some(&lock) {
                    self.release_lock();
                }
                self.held_lock = Some((vdoc.to_path_buf(), lock));
                self.core.set_read_only(None)
            }
            crate::lock::Acquired::Unwritable(error) => {
                self.read_only_lock(tr!("appActorProjectIo.takeLock", error = error))
            }
            crate::lock::Acquired::ReadOnly(reason) => self.read_only_lock(reason),
        }
    }

    pub(super) fn read_only_lock(&mut self, reason: String) -> Vec<CoreEvent> {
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
    pub(super) fn release_lock(&mut self) {
        if let Some((_, lock)) = self.held_lock.take() {
            crate::lock::release(&lock, &self.lock_owner);
        }
    }

    pub(super) fn drop_pending_lock(&mut self) {
        if let Some((_, lock)) = self.pending_lock.take()
            && self.held_lock.as_ref().map(|(_, l)| l) != Some(&lock)
        {
            crate::lock::release(&lock, &self.lock_owner);
        }
    }

    /// 開いている .vdoc が替わった（新規・取り込み・閉じる等）なら、前のロックを手放す。
    pub(super) fn sync_lock(&mut self) {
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
    pub(super) fn scan_recoveries(&self, dir: Option<&Path>, emergency: Option<&Path>) {
        let dir = dir.map_or_else(
            || std::env::temp_dir().join("desktop-asr-recordings"),
            Path::to_path_buf,
        );
        let emergency = emergency.map(Path::to_path_buf);
        let sender = self.sender.clone();
        let spawned = thread::Builder::new()
            .name("recording-recovery".into())
            .spawn(move || {
                // 退避した続きを録音ファイルへ統合し、統合できなかった退避も一覧に入れる。
                let mut found = crate::recovery::journals_in(&dir);
                if let Some(emergency) = &emergency {
                    found.extend(crate::recovery::merge_emergency_parts(emergency, &dir));
                }
                if !found.is_empty() {
                    let _ = sender.send(Message::Recoveries(crate::recovery::inspect(found)));
                }
            });
        if let Err(e) = spawned {
            eprintln!("desktop-asr: 残った録音の検査を起動できません: {e}");
        }
    }

    /// 残っていた録音ファイルを消す（利用者が確かめてから）。
    pub(super) fn delete_recording_recovery(
        &mut self,
        id: &str,
    ) -> (CommandResult, Vec<CoreEvent>) {
        let path = match self.core.deletable_recovery(id) {
            Ok(path) => path,
            Err(rejected) => return (rejected, Vec::new()),
        };
        match std::fs::remove_file(&path)
            .and_then(|()| super::remove_if_exists(&audio::gaps_path(&path)))
        {
            Ok(()) => (CommandResult::Accepted, self.core.recovery_deleted(id)),
            Err(e) => (
                CommandResult::rejected(
                    RejectCode::FileAccess,
                    tr!("appActorProjectIo.deleteRecordingRecovery", e = e),
                ),
                Vec::new(),
            ),
        }
    }

    /// 残っていた録音を新しいプロジェクトとして開く。
    pub(super) fn apply_recovery(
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
                    tr!("appActorProjectIo.applyRecovery", e = e),
                ),
                Vec::new(),
            ),
        }
    }

    fn acquire_save_target_lock(
        &mut self,
        target: Option<&str>,
    ) -> Result<(), (CommandResult, Vec<CoreEvent>)> {
        // 新しい保存先なら、先に編集ロックを取る（ほかで編集中なら保存しない, 16.17.7）。
        let target_path = target
            .map(PathBuf::from)
            .or_else(|| self.core.project_state().path().map(Path::to_path_buf));
        if let Some(path) = target_path
            && self.held_lock.as_ref().map(|(held, _)| held) != Some(&path)
        {
            match crate::lock::acquire(&path, &self.lock_owner) {
                crate::lock::Acquired::Owned(lock) => self.pending_lock = Some((path, lock)),
                crate::lock::Acquired::Unwritable(reason) => {
                    let message = tr!("appActorProjectIo.acquireSaveTargetLock", reason = reason);
                    return Err((
                        CommandResult::rejected(RejectCode::FileAccess, message.clone()),
                        vec![CoreEvent::Notice {
                            level: NoticeLevel::Error,
                            code: "saveFailed".into(),
                            message,
                        }],
                    ));
                }
                crate::lock::Acquired::ReadOnly(reason) => {
                    return Err((
                        CommandResult::rejected(
                            RejectCode::Locked,
                            tr!("appActorProjectIo.acquireSaveTargetLock2", reason = reason),
                        ),
                        Vec::new(),
                    ));
                }
            }
        }
        Ok(())
    }

    #[cfg(test)]
    fn queue_recovery_save_fault(&self, save_id: u64, purpose: SavePurpose) -> bool {
        let point = match purpose {
            SavePurpose::RecoveryBoundary(_) => "actor.recovery.boundary_save",
            SavePurpose::RecoveryFinal(_) => "actor.recovery.final_save",
            _ => return false,
        };
        let Err(message) = crate::fault::point(point) else {
            return false;
        };
        let error = vdoc::VdocError::new(vdoc::VdocErrorKind::Io, message);
        let _ = self.sender.send(Message::Saved(Box::new(SaveDone {
            save_id,
            result: Err(error),
            cached: None,
            purpose,
        })));
        true
    }

    /// 保存を始める（書き込み・検証・置き換えは別スレッド, 16.34.16）。
    pub(super) fn save(&mut self, target: Option<&str>) -> (CommandResult, Vec<CoreEvent>) {
        self.save_with_purpose(target, SavePurpose::Ordinary)
    }

    pub(super) fn save_with_purpose(
        &mut self,
        target: Option<&str>,
        purpose: SavePurpose,
    ) -> (CommandResult, Vec<CoreEvent>) {
        if target.is_none()
            && let Some(rejected) = self.core.read_only_rejection(&Command::Save)
        {
            return (rejected, Vec::new());
        }
        // 切り取った音声は戻せない。利用者が指示した保存でだけ廃棄する。
        if purpose != SavePurpose::Ordinary
            && let Some(rejected) = self.core.trim_rejection()
        {
            return (rejected, Vec::new());
        }
        // 録音の末尾が書けていなければ保存しない。書き足しを試し、書けたら知らせる。
        if let Some(rejected) = self.core.audio_tail_rejection() {
            self.retry_recording_tail();
            return (rejected, Vec::new());
        }
        if let Err(rejected) = self.acquire_save_target_lock(target) {
            return rejected;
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
        let save_id = request.save_id;
        let progress = ProgressSender {
            sender: sender.clone(),
            operation: FileOperation::Save,
            id: save_id,
            name: file_name(&request.target),
        };
        let backup = self.yield_backup_to_save();
        #[cfg(test)]
        if self.queue_recovery_save_fault(save_id, purpose) {
            return (CommandResult::Accepted, events);
        }
        let spawned = thread::Builder::new()
            .name("vdoc-save".into())
            .spawn(move || {
                if let Some(backup) = backup {
                    progress.stage(FileStage::Waiting);
                    let _ = backup.join();
                }
                progress.stage(FileStage::Writing);
                let (result, cached) = progress.watch(|| write_project(&request, cache.as_ref()));
                let _ = sender.send(Message::Saved(Box::new(SaveDone {
                    save_id,
                    result,
                    cached,
                    purpose,
                })));
            });
        match spawned {
            Ok(worker) => self.save_workers.push(worker),
            Err(e) => {
                let error = vdoc::VdocError::new(
                    vdoc::VdocErrorKind::Io,
                    tr!("appActorProjectIo.saveWithPurpose", e = e),
                );
                if purpose == SavePurpose::Ordinary {
                    self.maintenance.save_ended();
                    events.extend(
                        self.core
                            .save_finished_with_id(save_id, Err(error), None)
                            .unwrap_or_default(),
                    );
                } else {
                    let _ = self.sender.send(Message::Saved(Box::new(SaveDone {
                        save_id,
                        result: Err(error),
                        cached: None,
                        purpose,
                    })));
                }
            }
        }
        (CommandResult::Accepted, events)
    }

    pub(super) fn import_audio(&mut self, path: &str) -> (CommandResult, Vec<CoreEvent>) {
        let Some(loader) = self.services.loader.clone() else {
            return unavailable(tr!("appActorProjectIo.importAudio"));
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
}

/// CODE-12/13: 「開く」の世代・読み込み中の変更・読み込みスレッドの異常。
fn asr_recovery_notice(code: &str, message: String) -> CoreEvent {
    CoreEvent::Notice {
        level: NoticeLevel::Warning,
        code: code.into(),
        message,
    }
}

/// Typed outcomes for the read-only J3 reconciliation pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum RecoveryCandidateOutcome {
    Replayable,
    InterruptedCandidate,
    AlreadyApplied,
    StaleRevision,
    UnknownLegacyOwnership,
    OwnerMismatch,
    JournalCorruption,
    JournalReadFailure,
    JournalChanged,
    UnsupportedLifecycleOrReplayPolicy,
    CursorUnavailableOrAhead,
}

fn classify_journal_error(error: &asr_adapter::JournalError) -> RecoveryCandidateOutcome {
    use asr_adapter::JournalError;
    match error {
        JournalError::OwnerMismatch | JournalError::InvalidOwner => {
            RecoveryCandidateOutcome::OwnerMismatch
        }
        JournalError::CursorAheadOfJournal { .. } => {
            RecoveryCandidateOutcome::CursorUnavailableOrAhead
        }
        JournalError::ChangedAfterValidation { .. } => RecoveryCandidateOutcome::JournalChanged,
        JournalError::OwnerRequired | JournalError::SessionIdentityRequired => {
            RecoveryCandidateOutcome::UnknownLegacyOwnership
        }
        JournalError::Io(error) if error.kind() == std::io::ErrorKind::NotFound => {
            RecoveryCandidateOutcome::JournalChanged
        }
        JournalError::Io(_) => RecoveryCandidateOutcome::JournalReadFailure,
        JournalError::InvalidHeader { .. }
        | JournalError::ChecksumMismatch { .. }
        | JournalError::NonMonotonicSequence { .. }
        | JournalError::PayloadTooLarge { .. }
        | JournalError::Encode(_) => RecoveryCandidateOutcome::JournalCorruption,
    }
}

/// 終わった認識の記録がすべて文書へ反映済みか。
///
/// 反映済みなら、その後の編集で文書の世代が進んでいても、ジャーナルが手元に無くても
/// （別の PC で開いたなど）、戻すものは無い。
fn fully_applied(
    binding: &vdoc::JournalRecoveryBinding,
    cursors: &std::collections::HashMap<String, u64>,
) -> bool {
    let (Some(terminal), Some(applied)) = (
        binding.terminal_sequence,
        cursors.get(&binding.journal_id).copied(),
    ) else {
        return false;
    };
    match binding.lifecycle {
        // 終了境界そのものは本文を持たないので、その直前まで反映していればよい。
        vdoc::RecoveryLifecycle::Completed | vdoc::RecoveryLifecycle::Cancelled => {
            applied.checked_add(1) == Some(terminal)
        }
        // 中断の境界は最後の記録の位置（終了境界が無いことが多い）。
        vdoc::RecoveryLifecycle::Interrupted => applied == terminal,
        vdoc::RecoveryLifecycle::Active => false,
    }
}

fn classify_recovery_candidate(
    candidate: &asr_adapter::OwnedJournalCandidate,
    project_id: &str,
    content_epoch: Option<&str>,
    bindings: &[vdoc::JournalRecoveryBinding],
    cursors: &std::collections::HashMap<String, u64>,
    cursor_errors: &std::collections::HashSet<String>,
) -> RecoveryCandidateOutcome {
    let Some(binding) = bindings
        .iter()
        .find(|binding| binding.journal_id == candidate.journal_id)
    else {
        return RecoveryCandidateOutcome::UnknownLegacyOwnership;
    };
    if candidate.session_id.is_none() {
        return RecoveryCandidateOutcome::UnknownLegacyOwnership;
    }
    if binding.project_id != project_id
        || binding.job_id != candidate.owner.job_id
        || binding.generation != candidate.owner.generation
        || candidate.session_id.as_deref() != Some(binding.session_id.as_str())
    {
        return RecoveryCandidateOutcome::OwnerMismatch;
    }
    if fully_applied(binding, cursors) {
        return RecoveryCandidateOutcome::AlreadyApplied;
    }
    if binding.content_epoch.as_deref().is_none()
        || binding.content_epoch.as_deref() != content_epoch
    {
        return RecoveryCandidateOutcome::StaleRevision;
    }
    let active_candidate = binding.lifecycle == vdoc::RecoveryLifecycle::Active;
    if binding.replay_policy != vdoc::RecoveryReplayPolicy::AppendOnly
        || (active_candidate && binding.terminal_sequence.is_some())
        || (!active_candidate
            && !matches!(
                binding.lifecycle,
                vdoc::RecoveryLifecycle::Completed | vdoc::RecoveryLifecycle::Interrupted
            ))
        || (!active_candidate && binding.terminal_sequence.is_none())
    {
        return RecoveryCandidateOutcome::UnsupportedLifecycleOrReplayPolicy;
    }
    if cursor_errors.contains(&binding.journal_id) {
        return RecoveryCandidateOutcome::CursorUnavailableOrAhead;
    }
    let Some(applied) = cursors.get(&binding.journal_id).copied() else {
        return RecoveryCandidateOutcome::CursorUnavailableOrAhead;
    };

    match inspect_owned_journal(&candidate.path, &candidate.owner, applied) {
        Ok(inspection)
            if inspection.owner == candidate.owner
                && inspection.journal_id == binding.journal_id
                && inspection.session_id.as_deref() == Some(binding.session_id.as_str()) =>
        {
            if active_candidate {
                if inspection.unapplied_sequence_range.is_some() {
                    RecoveryCandidateOutcome::InterruptedCandidate
                } else {
                    RecoveryCandidateOutcome::AlreadyApplied
                }
            } else {
                let boundary_matches = match binding.lifecycle {
                    vdoc::RecoveryLifecycle::Completed => {
                        inspection.terminal_sequence == binding.terminal_sequence
                            && inspection.last_sequence == binding.terminal_sequence.unwrap_or(0)
                    }
                    vdoc::RecoveryLifecycle::Interrupted => {
                        inspection.last_sequence == binding.terminal_sequence.unwrap_or(0)
                            && inspection
                                .terminal_sequence
                                .is_none_or(|sequence| Some(sequence) == binding.terminal_sequence)
                    }
                    vdoc::RecoveryLifecycle::Active | vdoc::RecoveryLifecycle::Cancelled => false,
                };
                if !boundary_matches {
                    RecoveryCandidateOutcome::JournalChanged
                } else if inspection.unapplied_sequence_range.is_some() {
                    RecoveryCandidateOutcome::Replayable
                } else {
                    RecoveryCandidateOutcome::AlreadyApplied
                }
            }
        }
        Ok(_) => RecoveryCandidateOutcome::OwnerMismatch,
        Err(error) => classify_journal_error(&error),
    }
}

/// Reconcile a project's owned journals against the exact snapshot bindings, content epoch,
/// and cursors. This pass is read-only and never acknowledges or removes source data.
#[allow(clippy::too_many_lines)] // Candidate classification and summary must share one consistent snapshot.
fn inspect_asr_recovery_candidates(
    directory: &Path,
    project_id: &str,
    content_epoch: Option<&str>,
    bindings: &[vdoc::JournalRecoveryBinding],
    cursors: &std::collections::HashMap<String, u64>,
    cursor_errors: &std::collections::HashSet<String>,
) -> Result<Vec<CoreEvent>, String> {
    let candidates =
        discover_owned_journals_for_project(directory, project_id).map_err(|error| {
            tr!(
                "appActorProjectIo.inspectAsrRecoveryCandidates",
                error = error
            )
        })?;
    let mut outcomes = std::collections::BTreeMap::<RecoveryCandidateOutcome, usize>::new();
    let mut seen = std::collections::HashSet::new();
    let mut replayable = Vec::new();

    for candidate in candidates {
        seen.insert(candidate.journal_id.clone());
        let outcome = classify_recovery_candidate(
            &candidate,
            project_id,
            content_epoch,
            bindings,
            cursors,
            cursor_errors,
        );
        *outcomes.entry(outcome).or_default() += 1;
        if matches!(
            outcome,
            RecoveryCandidateOutcome::Replayable | RecoveryCandidateOutcome::InterruptedCandidate
        ) {
            if let Some(binding) = bindings
                .iter()
                .find(|binding| binding.journal_id == candidate.journal_id)
            {
                let lifecycle = match binding.lifecycle {
                    vdoc::RecoveryLifecycle::Active => contract::RecoveryLifecycleView::Active,
                    vdoc::RecoveryLifecycle::Interrupted => {
                        contract::RecoveryLifecycleView::Interrupted
                    }
                    vdoc::RecoveryLifecycle::Completed => {
                        contract::RecoveryLifecycleView::Completed
                    }
                    vdoc::RecoveryLifecycle::Cancelled => {
                        contract::RecoveryLifecycleView::Cancelled
                    }
                };
                replayable.push(contract::AsrRecoveryCandidateView {
                    journal_id: candidate.journal_id,
                    job_id: binding.job_id.clone(),
                    generation: binding.generation,
                    lifecycle,
                });
            }
        }
    }

    for binding in bindings {
        if !seen.contains(&binding.journal_id) && !fully_applied(binding, cursors) {
            *outcomes
                .entry(RecoveryCandidateOutcome::UnknownLegacyOwnership)
                .or_default() += 1;
        }
    }

    let actionable = outcomes
        .iter()
        .filter(|(outcome, _)| **outcome != RecoveryCandidateOutcome::AlreadyApplied)
        .map(|(outcome, count)| (*outcome, *count))
        .collect::<Vec<_>>();
    let mut events = vec![CoreEvent::AsrRecoveryCandidatesChanged {
        candidates: replayable,
    }];
    if actionable.is_empty() {
        return Ok(events);
    }

    let label = |outcome| match outcome {
        RecoveryCandidateOutcome::Replayable => {
            tr!("appActorProjectIo.inspectAsrRecoveryCandidates2")
        }
        RecoveryCandidateOutcome::InterruptedCandidate => {
            tr!("appActorProjectIo.inspectAsrRecoveryCandidates3")
        }
        RecoveryCandidateOutcome::AlreadyApplied => {
            tr!("appActorProjectIo.inspectAsrRecoveryCandidates4")
        }
        RecoveryCandidateOutcome::StaleRevision => {
            tr!("appActorProjectIo.inspectAsrRecoveryCandidates5")
        }
        RecoveryCandidateOutcome::UnknownLegacyOwnership => {
            tr!("appActorProjectIo.inspectAsrRecoveryCandidates6")
        }
        RecoveryCandidateOutcome::OwnerMismatch => {
            tr!("appActorProjectIo.inspectAsrRecoveryCandidates7")
        }
        RecoveryCandidateOutcome::JournalCorruption => {
            tr!("appActorProjectIo.inspectAsrRecoveryCandidates8")
        }
        RecoveryCandidateOutcome::JournalReadFailure => {
            tr!("appActorProjectIo.inspectAsrRecoveryCandidates9")
        }
        RecoveryCandidateOutcome::JournalChanged => {
            tr!("appActorProjectIo.inspectAsrRecoveryCandidates10")
        }
        RecoveryCandidateOutcome::UnsupportedLifecycleOrReplayPolicy => {
            tr!("appActorProjectIo.inspectAsrRecoveryCandidates11")
        }
        RecoveryCandidateOutcome::CursorUnavailableOrAhead => {
            tr!("appActorProjectIo.inspectAsrRecoveryCandidates12")
        }
    };
    let details = actionable
        .into_iter()
        .map(|(outcome, count)| {
            tr!(
                "appActorProjectIo.inspectAsrRecoveryCandidates13",
                label = label(outcome),
                count = count
            )
        })
        .collect::<Vec<_>>();
    events.push(asr_recovery_notice(
        "asrRecoveryReviewRequired",
        tr!(
            "appActorProjectIo.inspectAsrRecoveryCandidates14",
            join = details.join("、")
        ),
    ));
    Ok(events)
}

#[cfg(test)]
mod open_tests {
    use std::sync::Mutex;
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::time::Duration;

    use contract::{
        Command, CommandResult, CoreEvent, FileOperation, FileProgressView, Progress, RejectCode,
    };
    use domain::testing::SequentialIdSource;
    use domain::{SampleRate, TranscriptDocument};

    use crate::{Core, CoreHandle};

    /// 試験が選んだファイルの読み込みを、合図まで止める。
    /// 名前に `open-panic` を含むファイルの読み込みは panic する（読み込みスレッドの異常）。
    /// 止めるファイルと、再開の合図の受け口（並列の試験が混ざらないようファイルごと）。
    /// 止めるファイル・止まった合図の送り口・再開の合図の受け口。
    type Gate = (String, Sender<()>, Receiver<()>);
    static GATES: Mutex<Vec<Gate>> = Mutex::new(Vec::new());

    pub(super) fn gate(path: &str) {
        assert!(
            !path.contains("open-panic"),
            "読み込みスレッドの異常（試験）"
        );
        let waiting = {
            let mut gates = GATES.lock().unwrap();
            gates
                .iter()
                .position(|(gated, _, _)| gated == path)
                .map(|at| gates.remove(at))
        };
        if let Some((_, reached, release)) = waiting {
            let _ = reached.send(());
            let _ = release.recv_timeout(Duration::from_secs(10));
        }
    }

    /// 名前に `open-no-thread` を含むファイルでは、読み込みスレッドを作れなかったことにする。
    pub(super) fn refuse_thread(path: &str) -> std::io::Result<()> {
        if path.contains("open-no-thread") {
            return Err(std::io::ErrorKind::WouldBlock.into());
        }
        Ok(())
    }

    /// `path` の読み込みを、返す合図を送るまで止める。
    pub(super) fn hold(path: &str) -> (Sender<()>, Receiver<()>) {
        let (release, wait) = mpsc::channel();
        let (reached, at_gate) = mpsc::channel();
        GATES.lock().unwrap().push((path.to_owned(), reached, wait));
        (release, at_gate)
    }

    fn core() -> Core {
        Core::new(
            TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
            Vec::new(),
            Box::new(SequentialIdSource::default()),
        )
    }

    /// 題名 `title` の .vdoc（音声なし）を作る。
    fn project(dir: &std::path::Path, name: &str, title: &str) -> String {
        let mut job = core().begin_edit_journal();
        job.snapshot.meta.title = Some(title.into());
        let path = dir.join(name);
        vdoc::save(&path, &job.snapshot).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn title_of(rx: &Receiver<CoreEvent>) -> Option<String> {
        let mut title = None;
        while let Ok(event) = rx.recv_timeout(Duration::from_millis(200)) {
            if let CoreEvent::ProjectChanged { project } = event {
                title = project.path.clone();
            }
        }
        title
    }

    fn setup(label: &str) -> (std::path::PathBuf, CoreHandle, Receiver<CoreEvent>) {
        let dir = std::env::temp_dir().join(format!("open-worker-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let handle = CoreHandle::spawn(core());
        let (tx, rx) = mpsc::channel();
        handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
        (dir, handle, rx)
    }

    /// `slow` を開いている間に `during` を実行し、読み込みを再開して遅い方の結果を返す。
    fn open_slowly_while(handle: &CoreHandle, slow: &str, during: Command) -> CommandResult {
        let (release, at_gate) = hold(slow);
        std::thread::scope(|scope| {
            let slow_open = scope.spawn(|| {
                handle.execute(Command::OpenProject {
                    path: slow.to_owned(),
                    discard_unsaved: Some(true),
                })
            });
            at_gate.recv_timeout(Duration::from_secs(10)).unwrap();
            // 読み込みの間もアクターは応答する。
            assert_eq!(handle.execute(during), CommandResult::Accepted);
            release.send(()).unwrap();
            slow_open.join().unwrap()
        })
    }

    /// 遅い「開く」の後に別の「開く」が先に終われば、遅い方の結果は反映しない。
    #[test]
    fn stale_open_result_is_not_applied() {
        let (dir, handle, rx) = setup("stale");
        let slow = project(&dir, "slow.vdoc", "遅い");
        let fast = project(&dir, "fast.vdoc", "速い");
        let during = Command::OpenProject {
            path: fast.clone(),
            discard_unsaved: Some(true),
        };
        let result = open_slowly_while(&handle, &slow, during);
        assert!(
            matches!(
                &result,
                CommandResult::Rejected {
                    code: RejectCode::StaleRevision,
                    ..
                }
            ),
            "{result:?}"
        );
        assert_eq!(title_of(&rx), Some(fast));
        drop(handle);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 続けて開いても読み込みスレッドは上限までで、待つのは最後の要求だけ。古い要求はすぐ断る。
    #[test]
    fn repeated_opens_are_bounded_and_only_the_last_one_is_applied() {
        let (dir, handle, rx) = setup("flood");
        let open = |path: &str| {
            handle.execute(Command::OpenProject {
                path: path.to_owned(),
                discard_unsaved: Some(true),
            })
        };
        let stale = |result: &CommandResult| {
            matches!(
                result,
                CommandResult::Rejected {
                    code: RejectCode::StaleRevision,
                    ..
                }
            )
        };
        std::thread::scope(|scope| {
            // 上限の数だけ、読み込みの途中で止める。
            let held: Vec<_> = (0..super::MAX_OPEN_WORKERS)
                .map(|n| {
                    let path = project(&dir, &format!("held-{n}.vdoc"), "止まる");
                    let (release, at_gate) = hold(&path);
                    let result = scope.spawn(move || open(&path));
                    at_gate.recv_timeout(Duration::from_secs(10)).unwrap();
                    (release, result)
                })
                .collect();
            let open = &open;
            let path = project(&dir, "last.vdoc", "最後");
            // 空きを待つ要求は、次の要求が来るとその場で断られる（止まったものを待たない）。
            let mut waiting = Vec::new();
            for _ in 0..100 {
                let path = path.clone();
                waiting.push(scope.spawn(move || open(&path)));
            }
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while waiting.iter().filter(|w| !w.is_finished()).count() > 1 {
                assert!(std::time::Instant::now() < deadline, "古い要求が残っている");
                std::thread::sleep(Duration::from_millis(5));
            }
            std::thread::sleep(Duration::from_millis(100));
            assert_eq!(
                waiting.iter().filter(|w| !w.is_finished()).count(),
                1,
                "最後の要求は、スレッドが空くまで始めない"
            );
            for (release, _) in &held {
                release.send(()).unwrap();
            }
            for (_, result) in held {
                assert!(stale(&result.join().unwrap()));
            }
            let results: Vec<_> = waiting.into_iter().map(|w| w.join().unwrap()).collect();
            let accepted = results
                .iter()
                .filter(|r| **r == CommandResult::Accepted)
                .count();
            assert_eq!(accepted, 1);
            assert_eq!(results.iter().filter(|r| stale(r)).count(), 99);
            assert_eq!(title_of(&rx), Some(path));
        });
        drop(handle);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 応答しない保存先から開いている途中でも、終了は待たされず、結果も反映しない。
    #[test]
    fn shutdown_does_not_wait_for_a_stuck_open() {
        let (dir, handle, rx) = setup("shutdown");
        let slow = project(&dir, "slow.vdoc", "遅い");
        let (release, at_gate) = hold(&slow);
        std::thread::scope(|scope| {
            let opening = scope.spawn(|| {
                handle.execute(Command::OpenProject {
                    path: slow.clone(),
                    discard_unsaved: Some(true),
                })
            });
            at_gate.recv_timeout(Duration::from_secs(10)).unwrap();
            let started = std::time::Instant::now();
            handle.shutdown();
            assert!(
                started.elapsed() < Duration::from_secs(3),
                "{:?}",
                started.elapsed()
            );
            release.send(()).unwrap();
            assert_ne!(opening.join().unwrap(), CommandResult::Accepted);
        });
        assert_eq!(title_of(&rx), None);
        drop(handle);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 読み込みスレッドが異常終了しても枠は返り、何度でも開ける。
    #[test]
    fn panicking_loaders_do_not_use_up_the_workers() {
        let (dir, handle, _rx) = setup("panic-slots");
        let open = |path: &str| {
            handle.execute(Command::OpenProject {
                path: path.to_owned(),
                discard_unsaved: Some(true),
            })
        };
        let broken = project(&dir, "y-open-panic.vdoc", "壊れ");
        for _ in 0..=super::MAX_OPEN_WORKERS {
            assert!(!matches!(open(&broken), CommandResult::Accepted));
        }
        let good = project(&dir, "good.vdoc", "正常");
        assert_eq!(open(&good), CommandResult::Accepted);
        drop(handle);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 読み込みスレッドを作れなければ、アクターで読まずに断る。枠は返り、次は開ける。
    #[test]
    fn a_thread_that_cannot_start_is_reported_instead_of_reading_on_the_actor() {
        let (dir, handle, rx) = setup("no-thread");
        let open = |path: &str| {
            handle.execute(Command::OpenProject {
                path: path.to_owned(),
                discard_unsaved: Some(true),
            })
        };
        let refused = project(&dir, "open-no-thread.vdoc", "作れない");
        for _ in 0..=super::MAX_OPEN_WORKERS {
            assert!(matches!(
                open(&refused),
                CommandResult::Rejected {
                    code: RejectCode::ProjectUnreadable,
                    ..
                }
            ));
        }
        let good = project(&dir, "good.vdoc", "正常");
        assert_eq!(open(&good), CommandResult::Accepted);
        assert_eq!(title_of(&rx), Some(good));
        drop(handle);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 読み込み中に今のプロジェクトが変わったら（ここでは新規作成）、開かない。
    #[test]
    fn project_changed_while_loading_is_not_overwritten() {
        let (dir, handle, rx) = setup("changed");
        let slow = project(&dir, "slow.vdoc", "遅い");
        let during = Command::NewProject {
            discard_unsaved: Some(true),
        };
        let result = open_slowly_while(&handle, &slow, during);
        assert!(
            matches!(
                &result,
                CommandResult::Rejected {
                    code: RejectCode::UnsavedChanges,
                    ..
                }
            ),
            "{result:?}"
        );
        assert_ne!(title_of(&rx), Some(slow));
        drop(handle);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 進み具合の知らせを順に集める。書き込みが遅い機械では間が空くので、消す知らせが届くまでは長く待つ。
    fn progress_of(rx: &Receiver<CoreEvent>) -> Vec<(FileOperation, Option<FileProgressView>)> {
        let mut steps: Vec<(FileOperation, Option<FileProgressView>)> = Vec::new();
        loop {
            let cleared = matches!(steps.last(), Some((_, None)));
            let wait = Duration::from_millis(if cleared { 200 } else { 10_000 });
            let Ok(event) = rx.recv_timeout(wait) else {
                break;
            };
            if let CoreEvent::FileProgressChanged {
                operation,
                progress,
            } = event
            {
                steps.push((operation, progress));
            }
        }
        steps
    }

    fn assert_steps(
        steps: &[(FileOperation, Option<FileProgressView>)],
        operation: FileOperation,
        name: &str,
    ) {
        assert!(steps.iter().all(|(op, _)| *op == operation), "{steps:?}");
        let (last, going) = steps.split_last().expect("進み具合が届く");
        assert_eq!(last.1, None, "終わったら消す");
        assert_ne!(going, []);
        let mut before = 0;
        for (_, view) in going {
            let view = view.as_ref().expect("途中では消さない");
            assert_eq!(view.name, name);
            if let Progress::Determinate { done, total } = view.progress {
                assert!(before <= done && done < total, "{steps:?}");
                before = done;
            }
        }
    }

    /// 開く・保存の間は進み具合を知らせ、成功しても失敗しても最後に消す。
    #[test]
    fn open_and_save_report_progress_and_clear_it() {
        let (dir, handle, rx) = setup("progress");
        let path = project(&dir, "会議.vdoc", "会議");
        let open = |path: &str| {
            handle.execute(Command::OpenProject {
                path: path.to_owned(),
                discard_unsaved: Some(true),
            })
        };
        assert_eq!(open(&path), CommandResult::Accepted);
        assert_steps(&progress_of(&rx), FileOperation::Open, "会議.vdoc");

        assert_eq!(handle.execute(Command::Save), CommandResult::Accepted);
        assert_steps(&progress_of(&rx), FileOperation::Save, "会議.vdoc");

        let broken = dir.join("壊れた.vdoc");
        std::fs::write(&broken, b"not a project").unwrap();
        assert!(matches!(
            open(&broken.to_string_lossy()),
            CommandResult::Rejected { .. }
        ));
        assert_steps(&progress_of(&rx), FileOperation::Open, "壊れた.vdoc");

        let panics = project(&dir, "open-panic.vdoc", "異常");
        let _ = open(&panics);
        let steps = progress_of(&rx);
        assert_eq!(steps.last(), Some(&(FileOperation::Open, None)));
        drop(handle);
        let _ = std::fs::remove_dir_all(dir);
    }

    /// 読み込みスレッドが異常終了しても、アクターは動き続け、今のプロジェクトは変わらない。
    #[test]
    fn panicking_loader_leaves_the_actor_and_project_intact() {
        let (dir, handle, rx) = setup("panic");
        let good = project(&dir, "good.vdoc", "正常");
        let broken = project(&dir, "x-open-panic.vdoc", "壊れ");
        let open = |path: &str| {
            handle.execute(Command::OpenProject {
                path: path.to_owned(),
                discard_unsaved: Some(true),
            })
        };
        assert_eq!(open(&good), CommandResult::Accepted);
        assert!(!matches!(open(&broken), CommandResult::Accepted));
        assert_eq!(title_of(&rx), Some(good.clone()));
        assert_eq!(open(&good), CommandResult::Accepted);
        drop(handle);
        let _ = std::fs::remove_dir_all(dir);
    }
}

#[cfg(test)]
mod startup_recovery_inspection_tests {
    use std::collections::{HashMap, HashSet};
    use std::fs;
    use std::io::Write;

    use asr_adapter::{AsrEvent, DurableEventJournal, EventKind, JournalOwner};
    use vdoc::{
        JournalRecoveryBinding, JournalRecoveryBindingInput, RecoveryLifecycle,
        RecoveryReplayPolicy,
    };

    use super::inspect_asr_recovery_candidates;

    const PROJECT_ID: &str = "project000000001";
    const JOB_ID: &str = "job0000000000001";
    const DOCUMENT_REVISION: &str = "0000000000000001";
    const CONTENT_EPOCH: &str = "aaaaaaaaaaaaaaaa";
    const GENERATION: u64 = 7;

    struct Fixture {
        directory: std::path::PathBuf,
        journal_path: std::path::PathBuf,
        journal_id: String,
        session_id: String,
        terminal_sequence: u64,
    }

    impl Fixture {
        fn new(label: &str, append_event: bool, append_terminal: bool) -> Self {
            let directory = std::env::temp_dir().join(format!(
                "j2-6-startup-inspection-{label}-{}",
                std::process::id()
            ));
            let _ = fs::remove_dir_all(&directory);
            fs::create_dir_all(&directory).unwrap();
            let owner = JournalOwner::new(PROJECT_ID, JOB_ID, GENERATION).unwrap();
            let journal_path = directory.join("owned.journal");
            let (journal_id, session_id, terminal_sequence) = {
                let mut journal = DurableEventJournal::open_owned(&journal_path, &owner).unwrap();
                if append_event {
                    journal
                        .append(GENERATION, &AsrEvent::new(EventKind::Final, "preserve"))
                        .unwrap();
                }
                let terminal_sequence = if append_terminal {
                    journal.append_terminal(GENERATION).unwrap()
                } else {
                    journal.last_sequence()
                };
                (
                    journal.journal_id().unwrap().to_owned(),
                    journal.session_id().unwrap().to_owned(),
                    terminal_sequence,
                )
            };
            Self {
                directory,
                journal_path,
                journal_id,
                session_id,
                terminal_sequence,
            }
        }

        fn binding(&self) -> JournalRecoveryBinding {
            JournalRecoveryBinding::new(JournalRecoveryBindingInput {
                journal_id: self.journal_id.clone(),
                project_id: PROJECT_ID.into(),
                job_id: JOB_ID.into(),
                generation: GENERATION,
                session_id: self.session_id.clone(),
                document_revision: DOCUMENT_REVISION.into(),
                lifecycle: RecoveryLifecycle::Completed,
                replay_policy: RecoveryReplayPolicy::AppendOnly,
                terminal_sequence: Some(self.terminal_sequence),
            })
            .unwrap()
            .with_content_epoch(domain::Id16::parse(CONTENT_EPOCH).unwrap())
        }

        fn inspect(&self, applied: u64) -> Result<Vec<contract::CoreEvent>, String> {
            inspect_asr_recovery_candidates(
                &self.directory,
                PROJECT_ID,
                Some(CONTENT_EPOCH),
                &[self.binding()],
                &HashMap::from([(self.journal_id.clone(), applied)]),
                &HashSet::new(),
            )
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.directory);
        }
    }

    fn notice_code(events: &[contract::CoreEvent]) -> Option<String> {
        events.iter().find_map(|event| match event {
            contract::CoreEvent::Notice { code, .. } => Some(code.clone()),
            _ => None,
        })
    }

    fn notice_message(events: &[contract::CoreEvent]) -> Option<&str> {
        events.iter().find_map(|event| match event {
            contract::CoreEvent::Notice { message, .. } => Some(message.as_str()),
            _ => None,
        })
    }

    #[test]
    fn completed_binding_reports_only_records_after_snapshot_cursor() {
        let fixture = Fixture::new("pending", true, true);

        let events = fixture.inspect(0).unwrap();
        assert_eq!(
            notice_code(&events).as_deref(),
            Some("asrRecoveryReviewRequired")
        );
        assert!(events.iter().any(|event| matches!(
            event,
            contract::CoreEvent::AsrRecoveryCandidatesChanged { candidates }
                if candidates.len() == 1
        )));

        let events = fixture.inspect(1).unwrap();
        assert!(
            notice_code(&events).is_none(),
            "a snapshot cursor covering the journal must not report recovery work"
        );
        assert!(events.iter().any(|event| matches!(
            event,
            contract::CoreEvent::AsrRecoveryCandidatesChanged { candidates }
                if candidates.is_empty()
        )));
    }

    #[test]
    fn stale_content_epoch_is_classified_without_replay() {
        let fixture = Fixture::new("stale-epoch", true, true);
        let events = inspect_asr_recovery_candidates(
            &fixture.directory,
            PROJECT_ID,
            Some("bbbbbbbbbbbbbbbb"),
            &[fixture.binding()],
            &HashMap::from([(fixture.journal_id.clone(), 0)]),
            &HashSet::new(),
        )
        .unwrap();
        assert!(
            notice_message(&events).is_some_and(|message| message.contains("文書世代が古い候補"))
        );
    }

    #[test]
    fn active_binding_with_existing_terminal_marker_is_an_interrupted_candidate() {
        let fixture = Fixture::new("active-lifecycle", true, true);
        let mut binding = fixture.binding();
        binding.lifecycle = RecoveryLifecycle::Active;
        binding.terminal_sequence = None;
        let events = inspect_asr_recovery_candidates(
            &fixture.directory,
            PROJECT_ID,
            Some(CONTENT_EPOCH),
            &[binding],
            &HashMap::from([(fixture.journal_id.clone(), 0)]),
            &HashSet::new(),
        )
        .unwrap();
        assert!(
            notice_message(&events)
                .is_some_and(|message| message.contains("中断した認識の復旧候補"))
        );
    }

    #[test]
    fn active_binding_without_terminal_marker_is_an_interrupted_candidate() {
        let fixture = Fixture::new("active-candidate", true, false);
        let mut binding = fixture.binding();
        binding.lifecycle = RecoveryLifecycle::Active;
        binding.terminal_sequence = None;
        let events = inspect_asr_recovery_candidates(
            &fixture.directory,
            PROJECT_ID,
            Some(CONTENT_EPOCH),
            &[binding],
            &HashMap::from([(fixture.journal_id.clone(), 0)]),
            &HashSet::new(),
        )
        .unwrap();
        assert!(
            notice_message(&events)
                .is_some_and(|message| message.contains("中断した認識の復旧候補"))
        );
    }

    #[test]
    fn active_binding_with_missing_journal_is_unresolved_not_adopted() {
        let fixture = Fixture::new("missing", false, true);
        fs::remove_file(&fixture.journal_path).unwrap();
        fs::remove_file(fixture.journal_path.with_extension("owner")).unwrap();

        let mut binding = fixture.binding();
        binding.lifecycle = RecoveryLifecycle::Active;
        binding.terminal_sequence = None;
        let events = inspect_asr_recovery_candidates(
            &fixture.directory,
            PROJECT_ID,
            Some(CONTENT_EPOCH),
            &[binding],
            &HashMap::from([(fixture.journal_id.clone(), 0)]),
            &HashSet::new(),
        )
        .unwrap();
        assert_eq!(
            notice_code(&events).as_deref(),
            Some("asrRecoveryReviewRequired")
        );
    }

    /// 終わりまで反映済みなら、後で編集しても（世代が進んでも）、止めた認識でも、
    /// ジャーナルが手元に無くても、知らせない。
    #[test]
    fn fully_applied_recognition_is_silent_after_edits_and_without_its_journal() {
        for lifecycle in [RecoveryLifecycle::Completed, RecoveryLifecycle::Cancelled] {
            let fixture = Fixture::new(&format!("applied-{lifecycle:?}"), true, true);
            let mut binding = fixture.binding();
            binding.lifecycle = lifecycle;
            let inspect = |applied| {
                notice_code(
                    &inspect_asr_recovery_candidates(
                        &fixture.directory,
                        PROJECT_ID,
                        Some("bbbbbbbbbbbbbbbb"),
                        std::slice::from_ref(&binding),
                        &HashMap::from([(fixture.journal_id.clone(), applied)]),
                        &HashSet::new(),
                    )
                    .unwrap(),
                )
            };
            assert_eq!(inspect(1), None, "{lifecycle:?}");
            assert!(inspect(0).is_some(), "反映が足りなければ知らせる");
            fs::remove_file(&fixture.journal_path).unwrap();
            fs::remove_file(fixture.journal_path.with_extension("owner")).unwrap();
            assert_eq!(inspect(1), None, "{lifecycle:?} ジャーナルなし");
            assert!(inspect(0).is_some(), "反映が足りなければ知らせる");
        }
    }

    #[test]
    fn owner_binding_mismatch_is_unresolved_and_never_replayed() {
        let fixture = Fixture::new("owner-mismatch", true, true);
        let mut binding = fixture.binding();
        binding.job_id = "job0000000000002".into();

        let events = inspect_asr_recovery_candidates(
            &fixture.directory,
            PROJECT_ID,
            Some(CONTENT_EPOCH),
            &[binding],
            &HashMap::from([(fixture.journal_id.clone(), 0)]),
            &HashSet::new(),
        )
        .unwrap();
        assert_eq!(
            notice_code(&events).as_deref(),
            Some("asrRecoveryReviewRequired")
        );

        let mut wrong_session = fixture.binding();
        wrong_session.session_id = "f".repeat(32);
        let events = inspect_asr_recovery_candidates(
            &fixture.directory,
            PROJECT_ID,
            Some(CONTENT_EPOCH),
            &[wrong_session],
            &HashMap::from([(fixture.journal_id.clone(), 0)]),
            &HashSet::new(),
        )
        .unwrap();
        assert_eq!(
            notice_code(&events).as_deref(),
            Some("asrRecoveryReviewRequired")
        );
    }

    #[test]
    fn torn_tail_is_reported_without_truncating_source_journal() {
        let fixture = Fixture::new("torn-tail", true, true);
        {
            let mut file = fs::OpenOptions::new()
                .append(true)
                .open(&fixture.journal_path)
                .unwrap();
            file.write_all(b"torn-tail").unwrap();
            file.sync_all().unwrap();
        }
        let before = fs::read(&fixture.journal_path).unwrap();

        let events = fixture.inspect(0).unwrap();
        assert_eq!(
            notice_code(&events).as_deref(),
            Some("asrRecoveryReviewRequired")
        );
        assert_eq!(fs::read(&fixture.journal_path).unwrap(), before);
    }

    #[test]
    fn cursor_ahead_is_reported_without_mutating_journal() {
        let fixture = Fixture::new("cursor-ahead", true, true);
        let before = fs::read(&fixture.journal_path).unwrap();

        let events = fixture.inspect(2).unwrap();
        assert_eq!(
            notice_code(&events).as_deref(),
            Some("asrRecoveryReviewRequired")
        );
        assert_eq!(fs::read(&fixture.journal_path).unwrap(), before);
    }
}

#[cfg(test)]
mod restart_recovery_save_failure_tests {
    use std::path::PathBuf;
    use std::sync::mpsc::{self, Receiver};
    use std::time::Duration;

    use asr_adapter::{AsrEvent, DurableEventJournal, EventKind, JournalOwner};
    use contract::{Command, CommandResult, CoreEvent};
    use domain::{SampleRate, TranscriptDocument, testing::SequentialIdSource};
    use vdoc::{
        JournalRecoveryBinding, JournalRecoveryBindingInput, RecoveryLifecycle,
        RecoveryReplayPolicy,
    };

    use super::super::{Actor, CoreHandle, Message};
    use crate::{Core, EngineAvailability, Services};

    struct Fixture {
        data_dir: PathBuf,
        project_path: PathBuf,
        journal_path: PathBuf,
        owner_path: PathBuf,
        journal_id: String,
    }

    fn empty_core() -> Core {
        Core::new(
            TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
            Vec::new(),
            Box::new(SequentialIdSource::default()),
        )
    }

    fn fixture(label: &str) -> Fixture {
        let data_dir = std::env::temp_dir().join(format!(
            "app-core-recovery-save-fault-{label}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&data_dir);
        let asr_dir = data_dir.join("asr").join("events");
        std::fs::create_dir_all(&asr_dir).unwrap();
        let project_path = data_dir.join("project.vdoc");
        let journal_path = asr_dir.join("owned.journal");

        let mut core = empty_core();
        assert_eq!(
            core.execute(&Command::CreateSpeaker {
                name: "Speaker 1".into(),
            })
            .0,
            CommandResult::Accepted
        );
        let epoch = core
            .project_state()
            .content_epoch()
            .unwrap()
            .expect("semantic content epoch must exist");
        let project_id = core.project_state().project_id().to_string();
        let job_id = "job0000000000001";
        let generation = 7;
        let owner = JournalOwner::new(project_id.clone(), job_id, generation).unwrap();
        let (journal_id, session_id, owner_path) = {
            let mut journal = DurableEventJournal::open_owned(&journal_path, &owner).unwrap();
            journal
                .append(generation, &AsrEvent::new(EventKind::Final, ""))
                .unwrap();
            (
                journal.journal_id().unwrap().to_owned(),
                journal.session_id().unwrap().to_owned(),
                journal.owner_path(),
            )
        };
        let binding = JournalRecoveryBinding::new(JournalRecoveryBindingInput {
            journal_id: journal_id.clone(),
            project_id,
            job_id: job_id.into(),
            generation,
            session_id,
            document_revision: "cccccccccccccccc".into(),
            lifecycle: RecoveryLifecycle::Active,
            replay_policy: RecoveryReplayPolicy::AppendOnly,
            terminal_sequence: None,
        })
        .unwrap()
        .with_content_epoch(epoch);
        core.upsert_journal_recovery_binding(binding).unwrap();
        let (request, _) = core.begin_save(project_path.to_str()).unwrap();
        let outcome = vdoc::save(&request.target, &request.snapshot).unwrap();
        core.save_finished_with_id(request.save_id, Ok(outcome), None)
            .unwrap();

        Fixture {
            data_dir,
            project_path,
            journal_path,
            owner_path,
            journal_id,
        }
    }

    fn direct_actor(fixture: &Fixture) -> (Actor, Receiver<Message>) {
        let (sender, receiver) = mpsc::channel();
        let mut actor = Actor::new_for_test(empty_core(), sender);
        actor
            .maintenance
            .set_asr_dir_for_test(fixture.data_dir.join("asr"));
        let acquired = crate::lock::acquire(&fixture.project_path, &actor.lock_owner);
        let opened = vdoc::open(&fixture.project_path).unwrap();
        let (result, _) = actor.core.open_project(opened, None, true);
        assert_eq!(result, CommandResult::Accepted);
        let _ = actor.take_lock(&fixture.project_path, acquired);
        (actor, receiver)
    }

    fn start(fixture: &Fixture) -> (CoreHandle, Receiver<CoreEvent>) {
        let handle = CoreHandle::spawn(empty_core());
        let (sender, receiver) = mpsc::channel();
        handle.subscribe(Box::new(move |event| sender.send(event.clone()).is_ok()));
        handle.attach(
            Services {
                data_dir: Some(fixture.data_dir.clone()),
                ..Services::default()
            },
            EngineAvailability::Unavailable("recovery save fault test".into()),
        );
        assert_eq!(
            handle.execute(Command::OpenProject {
                path: fixture.project_path.to_string_lossy().into_owned(),
                discard_unsaved: Some(true),
            }),
            CommandResult::Accepted
        );
        (handle, receiver)
    }

    fn wait_for(receiver: &Receiver<CoreEvent>, predicate: impl Fn(&CoreEvent) -> bool) {
        loop {
            let event = receiver
                .recv_timeout(Duration::from_secs(15))
                .expect("expected actor event was not delivered");
            if predicate(&event) {
                return;
            }
        }
    }

    fn arm_actor_fault(handle: &CoreHandle, point: &'static str) {
        let (reply, result) = mpsc::channel();
        handle
            .sender
            .send(Message::TestArmFault(point, 1, reply))
            .expect("actor must accept test fault setup");
        result
            .recv_timeout(Duration::from_secs(5))
            .expect("actor did not arm test fault");
    }

    fn assert_source_retained(fixture: &Fixture) {
        assert!(fixture.journal_path.exists(), "source journal is retained");
        assert!(fixture.owner_path.exists(), "owner sidecar is retained");
    }

    fn assert_disk_binding(fixture: &Fixture, lifecycle: RecoveryLifecycle, cursor: u64) {
        let opened = vdoc::open(&fixture.project_path).unwrap();
        let binding = opened
            .preserved
            .journal_recovery_bindings()
            .unwrap()
            .into_iter()
            .find(|binding| binding.journal_id == fixture.journal_id)
            .expect("recovery binding must remain persisted");
        assert_eq!(binding.lifecycle, lifecycle);
        assert_eq!(
            opened
                .preserved
                .applied_event_sequence(&fixture.journal_id)
                .unwrap(),
            cursor
        );
    }

    #[test]
    fn boundary_save_failure_keeps_active_disk_snapshot_and_source_journal() {
        let fixture = fixture("boundary");
        let (handle, events) = start(&fixture);
        wait_for(&events, |event| {
            matches!(event, CoreEvent::AsrRecoveryCandidatesChanged { .. })
        });
        arm_actor_fault(&handle, "actor.recovery.boundary_save");

        assert_eq!(
            handle.execute(Command::RecoverAsrJournal {
                journal_id: fixture.journal_id.clone(),
            }),
            CommandResult::Accepted
        );
        wait_for(
            &events,
            |event| matches!(event, CoreEvent::Notice { code, .. } if code == "asrRecoveryFailed"),
        );

        // The Interrupted transition was not durable, so the last on-disk snapshot stays Active.
        assert_disk_binding(&fixture, RecoveryLifecycle::Active, 0);
        assert_source_retained(&fixture);
        drop(handle);
        std::fs::remove_dir_all(fixture.data_dir).unwrap();
    }

    #[test]
    fn final_save_failure_keeps_verified_boundary_and_unapplied_source_journal() {
        let fixture = fixture("final");
        let (handle, events) = start(&fixture);
        wait_for(&events, |event| {
            matches!(event, CoreEvent::AsrRecoveryCandidatesChanged { .. })
        });
        arm_actor_fault(&handle, "actor.recovery.final_save");

        assert_eq!(
            handle.execute(Command::RecoverAsrJournal {
                journal_id: fixture.journal_id.clone(),
            }),
            CommandResult::Accepted
        );
        wait_for(
            &events,
            |event| matches!(event, CoreEvent::Notice { code, .. } if code == "asrRecoveryFailed"),
        );

        // Boundary is durable, but the replay cursor was not committed with a final snapshot.
        assert_disk_binding(&fixture, RecoveryLifecycle::Interrupted, 0);
        assert_source_retained(&fixture);
        drop(handle);
        std::fs::remove_dir_all(fixture.data_dir).unwrap();
    }

    #[test]
    fn duplicate_recovery_is_rejected_while_boundary_save_is_pending() {
        let fixture = fixture("duplicate");
        let (mut actor, receiver) = direct_actor(&fixture);

        assert_eq!(
            actor.recover_asr_journal(&fixture.journal_id).0,
            CommandResult::Accepted
        );
        let duplicate = actor.recover_asr_journal(&fixture.journal_id).0;
        assert!(matches!(
            duplicate,
            CommandResult::Rejected {
                code: contract::RejectCode::Locked,
                ..
            }
        ));

        for worker in actor.save_workers.drain(..) {
            worker.join().unwrap();
        }
        assert_disk_binding(&fixture, RecoveryLifecycle::Interrupted, 0);
        assert_source_retained(&fixture);
        actor.release_lock();
        drop(actor);
        drop(receiver);
        std::fs::remove_dir_all(fixture.data_dir).unwrap();
    }

    #[test]
    fn recovery_invalidates_an_older_project_open_completion() {
        let fixture = fixture("stale-open");
        let (mut actor, receiver) = direct_actor(&fixture);
        let slow_path = fixture.data_dir.join("slow-open.vdoc");
        std::fs::copy(&fixture.project_path, &slow_path).unwrap();
        let slow = slow_path.to_string_lossy().into_owned();
        let (release, at_gate) = super::open_tests::hold(&slow);
        let (reply, _reply_rx) = mpsc::channel();
        assert!(
            actor.begin_open_project(&slow, true, reply).is_none(),
            "the slow project open should be queued"
        );
        at_gate
            .recv_timeout(Duration::from_secs(5))
            .expect("slow project open did not reach its gate");

        assert_eq!(
            actor.recover_asr_journal(&fixture.journal_id).0,
            CommandResult::Accepted
        );
        release.send(()).unwrap();

        let done = loop {
            if let Message::Opened(done) = receiver.recv_timeout(Duration::from_secs(15)).unwrap() {
                break done;
            }
        };
        let (result, _) = actor.finish_open_project(*done);
        assert!(matches!(
            result,
            CommandResult::Rejected {
                code: contract::RejectCode::StaleRevision,
                ..
            }
        ));

        for worker in actor.save_workers.drain(..) {
            worker.join().unwrap();
        }
        assert_disk_binding(&fixture, RecoveryLifecycle::Interrupted, 0);
        assert_source_retained(&fixture);
        actor.release_lock();
        drop(actor);
        drop(receiver);
        std::fs::remove_dir_all(fixture.data_dir).unwrap();
    }
}
