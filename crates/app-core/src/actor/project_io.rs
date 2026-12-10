//! アクターのファイル操作のうち、プロジェクトを開く・保存する・音声を取り込む・ロック・復旧。

use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::thread::{self};

use contract::{Command, CommandResult, CoreEvent, RejectCode};

use super::{Actor, Message, SaveDone, audio_cache_failed, unavailable};
use crate::playback::PlaybackAction;
use crate::recognition::AudioTrack;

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

/// .vdoc を読み、音声を開いて記録と照らす（ファイルは変えない。どのスレッドでもよい）。
fn prepare_open(
    path: &str,
    cache: Option<&crate::audio_cache::AudioCache>,
) -> Result<Prepared, CommandResult> {
    let unreadable = |message: String| {
        CommandResult::rejected(
            RejectCode::ProjectUnreadable,
            format!("{message}。ファイルは変更していません。"),
        )
    };
    let opened = vdoc::open(Path::new(path))
        .map_err(|e| unreadable(format!("開けません: {}", e.message)))?;
    let mut notices = Vec::new();
    let track = match &opened.audio {
        None => None,
        Some(entry) => {
            match AudioTrack::open_source(local_audio(cache, entry, &opened.path, &mut notices)) {
                Ok(track)
                    if track.sample_rate == entry.meta.sample_rate
                        && track.channels == entry.meta.channels
                        && track.frames == entry.meta.frames =>
                {
                    Some(track)
                }
                Ok(_) => return Err(unreadable("音声の形式・長さが記録と違います".into())),
                Err(e) => return Err(unreadable(format!("音声を読めません: {e}"))),
            }
        }
    };
    Ok((opened, track, notices))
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
        self.open_generation += 1;
        let generation = self.open_generation;
        let edit_key = self.core.edit_key();
        let cache = self.maintenance.audio_cache.clone();
        let sender = self.sender.clone();
        let path = path.to_owned();
        let task = move || {
            let prepared = prepare_open(&path, cache.as_ref());
            let _ = sender.send(Message::Opened(Box::new(OpenDone {
                generation,
                edit_key,
                path,
                discard_unsaved,
                prepared,
                reply,
            })));
        };
        // スレッドを作れなければ、このスレッドで読む（応答は同じ経路で届く）。
        let task = std::sync::Arc::new(std::sync::Mutex::new(Some(task)));
        let worker = std::sync::Arc::clone(&task);
        let spawned = thread::Builder::new()
            .name("project-open".into())
            .spawn(move || {
                if let Some(task) = worker.lock().ok().and_then(|mut slot| slot.take()) {
                    task();
                }
            });
        if spawned.is_err()
            && let Some(task) = task.lock().ok().and_then(|mut slot| slot.take())
        {
            task();
        }
        None
    }

    /// 別スレッドで読み込んだ結果を反映する。新しい「開く」が来ていれば捨て、読み込み中に
    /// 今のプロジェクトが変わっていれば（未保存を捨てる許可は読み込み前の状態に対するもの）開かない。
    pub(super) fn finish_open_project(
        &mut self,
        done: OpenDone,
    ) -> (CommandResult, Vec<CoreEvent>) {
        if done.generation != self.open_generation {
            return (
                CommandResult::rejected(
                    RejectCode::StaleRevision,
                    "後から別のファイルを開いたため、このファイルは開きませんでした。",
                ),
                Vec::new(),
            );
        }
        if self.core.edit_key() != done.edit_key {
            return (
                CommandResult::rejected(
                    RejectCode::UnsavedChanges,
                    "読み込んでいる間に今のプロジェクトが変わったため、開くのをやめました。もう一度開いてください。",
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
            outcome.1.extend(self.take_lock(Path::new(path), acquired));
            outcome.1.extend(self.remember_recent(Path::new(path)));
        } else if let crate::lock::Acquired::Owned(lock) = acquired
            && self.held_lock.as_ref().map(|(_, l)| l) != Some(&lock)
        {
            crate::lock::release(&lock, &self.lock_owner);
        }
        self.stop_after(outcome)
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
            crate::lock::Acquired::Unwritable(error) => self.read_only_lock(format!(
                "編集ロックを作れないため、読み取り専用で開きました（{error}）。"
            )),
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
                    format!("録音ファイルを開けません: {e}"),
                ),
                Vec::new(),
            ),
        }
    }

    /// 保存を始める（書き込み・検証・置き換えは別スレッド, 16.34.16）。
    pub(super) fn save(&mut self, target: Option<&str>) -> (CommandResult, Vec<CoreEvent>) {
        if target.is_none()
            && let Some(rejected) = self.core.read_only_rejection(&Command::Save)
        {
            return (rejected, Vec::new());
        }
        // 録音の末尾が書けていなければ保存しない。書き足しを試し、書けたら知らせる。
        if let Some(rejected) = self.core.audio_tail_rejection() {
            self.retry_recording_tail();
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

    pub(super) fn import_audio(&mut self, path: &str) -> (CommandResult, Vec<CoreEvent>) {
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
}
