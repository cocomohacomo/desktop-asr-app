//! アクターの録音（開始・終了・録音器からの知らせ）。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self};

use audio::{Recorder, RecorderConfig, RecorderEvent, RecorderHandlers};
use contract::{CommandResult, CoreEvent, SamplePos, StreamEvent};

use super::{Actor, Message, guarded, unavailable};
use crate::recording::RecordingStart;

impl Actor {
    pub(super) fn start_recording(&mut self) -> (CommandResult, Vec<CoreEvent>) {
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
        if domain::SampleRate::new(source.sample_rate()).is_none() {
            return unavailable("録音のサンプルレートが対応範囲外です。");
        }
        let dir = self
            .services
            .recording_dir
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join("desktop-asr-recordings"));
        let (config, marker) = match recording_config(&dir, &self.lock_owner) {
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
        let feed_error_reported = Arc::new(AtomicBool::new(false));
        let report_feed_error = Arc::clone(&feed_error_reported);
        let handlers = RecorderHandlers {
            on_event: Box::new(move |event| {
                let _ = sender.send(Message::Recording(Box::new(event)));
            }),
            on_pcm: Box::new(move |pcm| {
                if let Some(recognizer) = &feed
                    && let Err(e) = recognizer.feed(pcm)
                    && !report_feed_error.swap(true, Ordering::AcqRel)
                {
                    eprintln!("app-core: 認識器への音声供給を停止しました: {e}");
                }
            }),
        };
        // 録音スレッドの知らせはこのコマンドの処理後に届くので、先に始めてよい。
        let recorder = match Recorder::start(source, &config, handlers) {
            Ok(recorder) => recorder,
            Err(e) => {
                // Recorder::start はワーカー起動前の失敗。ジャーナルが残っても
                // ライターはいないため、所有マーカーを解除して検査可能にする。
                if let Err(cleanup) = crate::recovery::remove_active_marker(&marker) {
                    eprintln!("app-core: 録音開始失敗後の所有マーカーを解除できません: {cleanup}");
                }
                return unavailable(&e.to_string());
            }
        };
        match self.core.begin_recording(start, recognizer.is_some()) {
            Ok((_, events)) => {
                self.recording_marker = Some(marker.clone());
                self.recorder = Some(recorder);
                (CommandResult::Accepted, events)
            }
            Err(rejected) => {
                drop(recorder);
                self.recording_marker = Some(marker);
                (rejected, Vec::new())
            }
        }
    }

    /// 終了済みの録音停止ワーカーを回収する。
    pub(super) fn reap_recording_stoppers(&mut self) {
        let mut pending = Vec::new();
        for stopper in self.recording_stoppers.drain(..) {
            if stopper.is_finished() {
                if stopper.join().is_err() {
                    eprintln!("app-core: 録音停止ワーカーが異常終了しました");
                }
            } else {
                pending.push(stopper);
            }
        }
        self.recording_stoppers = pending;
    }

    /// 録音スレッドを止め、録音中の認識を確定させる（待つ処理は別スレッドで行う）。
    pub(super) fn finish_recording(&mut self) {
        let Some(recorder) = self.recorder.take() else {
            return;
        };
        self.reap_recording_stoppers();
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
        match spawned {
            Ok(stopper) => self.recording_stoppers.push(stopper),
            Err(e) => eprintln!("app-core: 録音を止めるスレッドを起動できません: {e}"),
        }
    }

    pub(super) fn recording_event(&mut self, event: RecorderEvent) -> Vec<CoreEvent> {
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
                let events = self.core.recording_persist_failed(&failure, &message);
                // 仕様 16.26.2: 未永続化データを抱えたまま録音を継続しない。
                self.finish_recording();
                events
            }
            RecorderEvent::PersistRecovered => self.core.recording_persist_recovered(),
            RecorderEvent::SourceFailed(message) => {
                let events = self.core.recording_source_failed(&message);
                self.finish_recording();
                events
            }
            RecorderEvent::Stopped(audio) => {
                let has_unsaved_tail = audio.unsaved.is_some();
                self.recording_tail.clone_from(&audio.unsaved);
                let events = self.core.recording_stopped(&audio);
                if !has_unsaved_tail {
                    self.release_recording_marker();
                }
                events
            }
        }
    }
}

impl Actor {
    pub(super) fn release_recording_marker(&mut self) {
        if let Some(marker) = self.recording_marker.take()
            && let Err(error) = crate::recovery::remove_active_marker(&marker)
        {
            eprintln!(
                "app-core: 録音ジャーナルの所有マーカーを解除できません（{}）: {error}",
                marker.display()
            );
        }
    }

    /// 書けなかった録音の末尾をジャーナルへ書き足す（書けたら手放す。失敗したら持ち続ける）。
    pub(super) fn retry_recording_tail(&mut self) -> Vec<CoreEvent> {
        let Some(tail) = &self.recording_tail else {
            return Vec::new();
        };
        // 文書が替わった（破棄して開き直した）なら、もう今の文書の音声ではない。
        if self.core.audio_tail.is_none() {
            self.recording_tail = None;
            // 利用者が録音を破棄した場合も、残った永続化済み範囲は
            // 次回起動時に復旧一覧へ出せるよう、Writerを閉じてからマーカーを解除する。
            self.release_recording_marker();
            return Vec::new();
        }
        match tail.retry() {
            Ok(_) => {
                self.recording_tail = None;
                self.release_recording_marker();
                self.core.audio_tail_written()
            }
            Err(_) => Vec::new(),
        }
    }
}

/// 新しい録音ジャーナルの設定（既存のファイルと重ならない名前）。
fn recording_config(
    dir: &Path,
    owner: &crate::lock::Owner,
) -> Result<(RecorderConfig, PathBuf), String> {
    std::fs::create_dir_all(dir)
        .map_err(|e| format!("録音の保存先を作れません（{}）: {e}", dir.display()))?;
    let mut config = RecorderConfig::new(dir.join("recording.jrn"));
    for n in 0..1000 {
        let name = format!("recording-{}-{}-{n}.jrn", config.created_ms, owner.instance);
        let path = dir.join(name);
        if path.exists() {
            continue;
        }
        match crate::recovery::create_active_marker(&path, owner) {
            Ok(marker) => {
                config.journal_path = path;
                return Ok((config, marker));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => {
                return Err(format!("録音ジャーナルの所有マーカーを作れません: {error}"));
            }
        }
    }
    Err("録音ファイルの名前を決められません。".into())
}
