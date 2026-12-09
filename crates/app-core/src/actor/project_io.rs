//! アクターのファイル操作のうち、プロジェクトを開く・保存する・音声を取り込む・ロック・復旧。

use std::path::{Path, PathBuf};
use std::thread::{self};

use contract::{Command, CommandResult, CoreEvent, RejectCode};

use super::{Actor, Message, SaveDone, audio_cache_failed, unavailable};
use crate::playback::PlaybackAction;
use crate::recognition::AudioTrack;

impl Actor {
    /// .vdoc を開く。読み込み・検査はコマンドの応答前に終える（開いている間の操作を受けない）。
    pub(super) fn open_project(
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
        let acquired = crate::lock::acquire(\n            Path::new(path),\n            opened.meta.project_id,\n            &self.lock_owner,\n        );
        let mut outcome = self.core.open_project(opened, track, discard_unsaved);
        if matches!(outcome.0, CommandResult::Accepted) {
            outcome.1.extend(notices);
            outcome.1.extend(self.take_lock(Path::new(path), acquired));
            outcome.1.extend(self.remember_recent(Path::new(path)));
        } else if let crate::lock::Acquired::Owned(lock) = acquired
            && self
                .held_lock
                .as_ref()
                .is_none_or(|(_, held)| held.path() != lock.path())
        {
            crate::lock::release(lock, &self.lock_owner);
        }
        self.stop_after(outcome)
    }

    /// 開いた .vdoc の音声の読み出し元: 手元の写し（作れなければ .vdoc の中を直接読み、知らせる）。
    pub(super) fn local_audio(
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
    pub(super) fn take_lock(
        &mut self,
        vdoc: &Path,
        acquired: crate::lock::Acquired,
    ) -> Vec<CoreEvent> {
        match acquired {
            crate::lock::Acquired::Owned(lock) => {
                if self
                    .held_lock
                    .as_ref()
                    .is_none_or(|(_, held)| held.path() != lock.path())
                {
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
            crate::lock::release(lock, &self.lock_owner);
        }
    }

    pub(super) fn drop_pending_lock(&mut self) {
        if let Some((_, lock)) = self.pending_lock.take()
            && self
                .held_lock
                .as_ref()
                .is_none_or(|(_, held)| held.path() != lock.path())
        {
            crate::lock::release(lock, &self.lock_owner);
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
    pub(super) fn scan_recoveries(&self, dir: Option<&Path>) {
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
        // 録音の末尾が書けていなければ、書き足してから保存する（書けなければ保存しない）。
        let tail_events = self.retry_recording_tail();
        self.broadcast(&tail_events);
        if let Some(rejected) = self.core.audio_tail_rejection() {
            return (rejected, Vec::new());
        }
        // 新しい保存先なら、先に編集ロックを取る（ほかで編集中なら保存しない, 16.17.7）。
        let target_path = target
            .map(PathBuf::from)
            .or_else(|| self.core.project_state().path().map(Path::to_path_buf));
        if let Some(t) = target_path
            && self.held_lock.as_ref().map(|(v, _)| v) != Some(&t)
        {
            match crate::lock::acquire(\n                &t,\n                self.core.project_state().project_id(),\n                &self.lock_owner,\n            ) {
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
