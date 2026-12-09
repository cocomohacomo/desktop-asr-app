//! アクターの録音（開始・終了・録音器からの知らせ）。

use std::path::Path;
use std::thread::{self};

use asr_adapter::Delivery;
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
        let dir = self
            .services
            .recording_dir
            .clone()
            .unwrap_or_else(|| std::env::temp_dir().join("desktop-asr-recordings"));
        let mut config = match recording_config(&dir) {
            Ok(config) => config,
            Err(message) => return unavailable(&message),
        };
        config
            .emergency_dir
            .clone_from(&self.services.emergency_dir);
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
        let lost_sender = self.sender.clone();
        // 渡せなかった音声は録音ごとにまとめ、最初の 1 回だけ知らせる（通知であふれさせない）。
        let mut lost_reported = false;
        let handlers = RecorderHandlers {
            on_event: Box::new(move |event| {
                let _ = sender.send(Message::Recording(Box::new(event)));
            }),
            on_pcm: Box::new(move |pcm| {
                let samples = pcm.len() as u64;
                if let Some(recognizer) = &feed
                    && let Err(reason) = recognizer.feed_live(pcm)
                    && !lost_reported
                {
                    lost_reported = true;
                    let lost = Delivery::InputLost { samples, reason };
                    let _ = lost_sender.send(Message::Asr(None, Box::new(lost)));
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
    pub(super) fn finish_recording(&mut self) {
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
                self.core.recording_persist_failed(&failure, &message)
            }
            RecorderEvent::PersistRecovered => self.core.recording_persist_recovered(),
            RecorderEvent::SourceFailed(message) => {
                let events = self.core.recording_source_failed(&message);
                self.finish_recording();
                events
            }
            RecorderEvent::Spilled { path, at } => self.core.recording_spilled(&path, at),
            RecorderEvent::InputOverrun { at, frames } => self.core.recording_overrun(at, frames),
            RecorderEvent::UnsavedLimit { frames } => {
                let events = self.core.recording_unsaved_limit(frames);
                self.finish_recording();
                events
            }
            RecorderEvent::Stopped(audio) => {
                self.recording_tail.clone_from(&audio.unsaved);
                self.core.recording_stopped(&audio)
            }
        }
    }
}

impl Actor {
    /// 書けなかった録音の末尾の書き足しを別スレッドで試す（アクターをディスクの書き込みで止めない）。
    /// 結果は `Message::TailRetried` で届く。試している最中なら何もしない。
    pub(super) fn retry_recording_tail(&mut self) {
        let Some(tail) = &self.recording_tail else {
            return;
        };
        // 文書が替わった（破棄して開き直した）なら、もう今の文書の音声ではない。
        if self.core.audio_tail.is_none() {
            self.recording_tail = None;
            return;
        }
        if self.tail_retrying {
            return;
        }
        let (tail, sender) = (tail.clone(), self.sender.clone());
        let spawned = thread::Builder::new()
            .name("recording-tail".into())
            .spawn(move || {
                let written = tail.retry().is_ok();
                let _ = sender.send(Message::TailRetried(tail, written));
            });
        match spawned {
            Ok(_) => self.tail_retrying = true,
            Err(e) => eprintln!("app-core: 録音の末尾を書き足すスレッドを起動できません: {e}"),
        }
    }

    /// 書き足しの結果。書けたら手放して保存できるようにする。
    pub(super) fn tail_retried(
        &mut self,
        tail: &audio::UnsavedTail,
        written: bool,
    ) -> Vec<CoreEvent> {
        self.tail_retrying = false;
        if !written || self.recording_tail.as_ref() != Some(tail) {
            return Vec::new();
        }
        self.recording_tail = None;
        self.core.audio_tail_written()
    }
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
