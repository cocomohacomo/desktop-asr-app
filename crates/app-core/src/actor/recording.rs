//! アクターの録音（開始・終了・録音器からの知らせ）。

use messages::tr;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self};
use std::time::Duration;

use asr_adapter::Delivery;
use audio::{Recorder, RecorderConfig, RecorderEvent, RecorderHandlers, SourceSlot};
use contract::{Command, CommandResult, CoreEvent, SamplePos, StreamEvent};

use super::level_test::prepare_source;
use super::recognition::guarded;
use super::{Actor, Message, unavailable};
use crate::Recognizer;
use crate::recording::RecordingStart;

/// Test seam for the only fallible part before the recording-stop worker owns the recorder.
/// Injected failures follow the same detach-and-retain-recovery path as OS spawn errors.
fn recording_stop_spawn_permitted() -> std::io::Result<()> {
    crate::fault::point("recording.stop_spawn").map_err(std::io::Error::other)
}

/// 録音を残すサンプルレート（ADR-0003 V-4）。音声認識の入力と同じ。
const RECORDING_RATE: u32 = audio::TARGET_RATE;

/// 音源を録音の形式にする。左右のチャンネルは分けたままにし、これより低いレートは上げない。
fn to_recording_format(source: Box<dyn audio::Source>) -> Result<Box<dyn audio::Source>, String> {
    let rate = source.sample_rate().min(RECORDING_RATE);
    let channels = source.channels();
    audio::Conform::wrap(source, rate, channels).map_err(|e| e.to_string())
}

impl Actor {
    /// 認識器があれば、新しい時間軸で供給を始める。
    fn recording_recognizer(&self) -> Option<Arc<dyn Recognizer>> {
        self.services
            .recognizer
            .clone()
            .filter(|_| self.core.engine_usable())
            .filter(|r| {
                if self.core.recognizes_recording_as_meeting() {
                    r.set_next_meeting();
                }
                match r.new_session() {
                    Ok(()) => true,
                    Err(e) => {
                        eprintln!("app-core: 録音中の認識を始められません: {e}");
                        false
                    }
                }
            })
    }

    pub(super) fn start_recording(&mut self) -> (CommandResult, Vec<CoreEvent>) {
        if self.services.microphone.is_none() {
            return unavailable(tr!("appActorRecording.startRecording"));
        }
        if let Err(rejected) = self.core.check_recording_start() {
            return (rejected, Vec::new());
        }
        // 入力レベルの確認中なら止めてから同じデバイスを開く。
        let mut test_events = self.end_level_test_events();
        let source = match self.open_input().and_then(to_recording_format) {
            Ok(source) => source,
            Err(message) => {
                let (result, _) = unavailable(&message);
                return (result, test_events);
            }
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
        let recognizer = self.recording_recognizer();
        // 多チャンネルを分けたまま認識へ渡す（混ぜる認識モードでは、ライブラリが混ぜる）。
        // デバイスを失っても止めず、一時停止して開き直す（音を検出したら自動で再開）。
        config.survive_source_loss = true;
        config.keep_channels = recognizer.as_ref().is_some_and(|r| r.keeps_channels());
        let channels = if config.keep_channels {
            source.channels().max(1)
        } else {
            1
        };
        let start = RecordingStart {
            path: config.journal_path.to_string_lossy().into_owned(),
            sample_rate: source.sample_rate(),
            channels: source.channels(),
            device: source.device_name(),
            meeting: self.core.input_is_meeting(),
        };
        let sender = self.sender.clone();
        let echo = Arc::new(Mutex::new(
            (channels == 2 && self.core.recognizes_recording_as_meeting())
                .then(audio::EchoRemover::new),
        ));
        self.echo = Some(Arc::clone(&echo));
        let lost_ranges = Arc::new(Mutex::new(Vec::<(u64, u64)>::new()));
        self.lost_input = Some(Arc::clone(&lost_ranges));
        let feed = RecordingFeed {
            recognizer: recognizer.clone(),
            channels,
            echo,
            rate: u64::from(source.sample_rate()),
            fed16: 0,
            lost_ranges,
            lost_reported: false,
            sender: self.sender.clone(),
            metrics: Arc::clone(&self.asr_metrics),
        };
        let handlers = RecorderHandlers {
            on_event: Box::new(move |event| {
                let _ = sender.send(Message::Recording(Box::new(event)));
            }),
            on_pcm: feed.into_handler(),
        };
        // 録音ファイルより先に占有印を作る（ほかのプロセスの起動時の検査から守る）。
        let marker =
            match crate::recovery::create_active_marker(&config.journal_path, &self.lock_owner) {
                Ok(marker) => marker,
                Err(e) => return unavailable(&tr!("appActorRecording.startRecording2", e = e)),
            };
        // 録音スレッドの知らせはこのコマンドの処理後に届くので、先に始めてよい。
        let recorder = match Recorder::start(source, &config, handlers) {
            Ok(recorder) => recorder,
            Err(e) => {
                let _ = crate::recovery::remove_active_marker(&marker);
                return unavailable(&e.to_string());
            }
        };
        match self.core.begin_recording(start, recognizer.is_some()) {
            Ok((_, events)) => {
                self.recorder = Some(recorder);
                // 録音ファイルを使う間（保存で片付けるか、終了するまで）持つ。
                self.active_markers.push(marker);
                test_events.extend(events);
                (CommandResult::Accepted, test_events)
            }
            Err(rejected) => {
                drop(recorder);
                let _ = crate::recovery::remove_active_marker(&marker);
                (rejected, Vec::new())
            }
        }
    }

    /// 録音スレッドを止め、録音中の認識を確定させる（待つ処理は別スレッドで行う）。
    pub(super) fn finish_recording(&mut self) {
        self.cancel_reopen();
        let Some(recorder) = self.recorder.take() else {
            return;
        };
        recorder.request_stop();
        let job = self.core.recording().and_then(|r| r.job);
        let recognizer = job.and(self.services.recognizer.clone());
        let sender = self.sender.clone();
        let generation = self.engine.generation();
        // Keep ownership outside the spawn closure until spawn succeeds. Builder::spawn drops
        // the closure on failure; directly capturing Recorder would run Recorder::drop and join
        // its native audio worker on the actor thread.
        let recorder = Arc::new(Mutex::new(Some(recorder)));
        let echo = self.echo.take();
        let worker_recorder = Arc::clone(&recorder);
        let spawned = recording_stop_spawn_permitted().and_then(|()| {
            thread::Builder::new()
                .name("recording-stop".into())
                .spawn(move || {
                    let recorder = worker_recorder
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner)
                        .take();
                    let Some(recorder) = recorder else {
                        return;
                    };
                    // Stop and join the recorder first. Its Stopped event is enqueued before
                    // Finalization begins, so the actor can persist the captured tail while
                    // native inference drains on this worker thread.
                    recorder.stop();
                    if let (Some(job), Some(recognizer)) = (job, recognizer) {
                        let result = guarded(&sender, generation, || {
                            // 除くために待たせていた末尾。
                            let echo = echo.and_then(|echo| echo.lock().ok()?.take());
                            if let Some(mut echo) = echo {
                                let mut rest = Vec::new();
                                echo.finish(&mut rest);
                                if !rest.is_empty() {
                                    recognizer.feed_channels(rest, 2)?;
                                }
                            }
                            recognizer.finish()
                        });
                        if result.is_ok() {
                            let _ =
                                sender.send(Message::InputModeUsed(recognizer.input_mode_used()));
                        }
                        // Recognizer::finish is a delivery barrier: all Final callbacks have
                        // reached the actor queue before JobFinished is enqueued.
                        let _ = sender.send(Message::JobFinished(job, result.err()));
                    }
                })
        });
        match spawned {
            Ok(worker) => self.recording_stops.push(worker),
            Err(e) => {
                eprintln!("app-core: 録音停止workerを起動できません: {e}");
                if let Some(recorder) = recorder
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .take()
                {
                    // Never run Recorder::drop or Recognizer::finish on the actor thread.
                    // The worker may finish its journal asynchronously; keep the recovery marker.
                    recorder.request_stop_and_detach();
                }
                self.unfinished.recording = true;
                if let Some(job) = job {
                    let _ = self.sender.send(Message::JobFinished(
                        job,
                        Some(tr!("appActorRecording.finishRecording").into()),
                    ));
                }
            }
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
            RecorderEvent::SourceLost(message) => {
                let events = self.core.recording_source_lost(&message);
                self.spawn_reopen();
                events
            }
            RecorderEvent::SourceRestored { device } => {
                self.cancel_reopen();
                self.core.recording_source_restored(device)
            }
            RecorderEvent::SourceNotice(notice) => vec![source_notice(notice)],
            RecorderEvent::AutoResumed => self.core.recording_auto_resumed(),
            RecorderEvent::Spilled { path, at } => self.core.recording_spilled(&path, at),
            RecorderEvent::InputOverrun { at, frames } => self.core.recording_overrun(at, frames),
            RecorderEvent::UnsavedLimit { frames } => {
                let events = self.core.recording_unsaved_limit(frames);
                self.finish_recording();
                events
            }
            RecorderEvent::Stopped(audio) => {
                self.recording_tail.clone_from(&audio.unsaved);
                if let Some(lost) = self.lost_input.take()
                    && let Ok(mut ranges) = lost.lock()
                {
                    self.catchup.extend(ranges.drain(..));
                }
                self.core.recording_stopped(&audio)
            }
        }
    }
}

/// 音源の一部（Web会議のマイク・PC の音）を使えなくなった・戻った知らせ。
fn source_notice(notice: audio::SourceNotice) -> CoreEvent {
    let (level, code) = match notice.kind {
        audio::SourceNoticeKind::Restored => {
            (contract::NoticeLevel::Info, "recordingInputRestored")
        }
        audio::SourceNoticeKind::Lost => (contract::NoticeLevel::Warning, "recordingInputPartial"),
        audio::SourceNoticeKind::Dropped => (contract::NoticeLevel::Warning, "recordingOverrun"),
    };
    CoreEvent::Notice {
        level,
        code: code.into(),
        message: notice.message,
    }
}

/// 入力デバイスを開き直す間隔。
const REOPEN_INTERVAL: Duration = Duration::from_millis(500);

impl Actor {
    fn cancel_reopen(&mut self) {
        if let Some(cancel) = self.reopen.take() {
            cancel.store(true, Ordering::Release);
        }
    }

    /// 失った入力デバイスを別スレッドで開き直し、録音器へ渡す。
    /// 設定のデバイスを開けなければ OS の既定の入力を開く（USB ヘッドセットの抜き差しなど）。
    /// Web会議は、選んだデバイスが無ければ既定のマイクと出力で開く。
    fn spawn_reopen(&mut self) {
        self.cancel_reopen();
        let (Some(recorder), Some(microphone)) = (&self.recorder, self.services.microphone.clone())
        else {
            return;
        };
        let slot: SourceSlot = recorder.source_slot();
        let cancel = Arc::new(AtomicBool::new(false));
        self.reopen = Some(Arc::clone(&cancel));
        let device = self.core.input_device().map(str::to_owned);
        let fallback = self
            .core
            .input_is_meeting()
            .then_some(audio::MEETING_DEFAULT);
        let channels = self.core.input_channels().map(<[u16]>::to_vec);
        let sender = self.sender.clone();
        let spawned = thread::Builder::new()
            .name("recording-reopen".into())
            .spawn(move || {
                let mut reported = false;
                while !cancel.load(Ordering::Acquire) {
                    thread::sleep(REOPEN_INTERVAL);
                    if cancel.load(Ordering::Acquire) {
                        return;
                    }
                    let opened = match microphone.open_device(device.as_deref()) {
                        Ok(source) => prepare_source(source, channels.as_deref(), sender.clone()),
                        Err(e) if device.is_some() => microphone
                            .open_device(fallback)
                            .map_err(|fallback| format!("{e} / {fallback}"))
                            .and_then(|source| prepare_source(source, None, sender.clone())),
                        Err(e) => Err(e),
                    };
                    match opened {
                        Ok(source) => {
                            slot.offer(source);
                            return;
                        }
                        Err(e) if !reported => {
                            reported = true;
                            eprintln!(
                                "app-core: 入力デバイスをまだ開けません（開き直しを続けます）: {e}"
                            );
                        }
                        Err(_) => {}
                    }
                }
            });
        if let Err(e) = spawned {
            eprintln!("app-core: 入力デバイスを開き直すスレッドを起動できません: {e}");
        }
    }

    /// 録音中に認識へ渡せなかった区間を、空いたら 1 つずつ再認識する（認識結果の欠けを補う）。
    pub(super) fn start_catchup(&mut self) -> Vec<CoreEvent> {
        if self.core.recording().is_some() || self.core.recognition_busy() {
            return Vec::new();
        }
        let Some((from, to)) = self.catchup.pop_front() else {
            return Vec::new();
        };
        let (result, mut events) = self.execute(&Command::ReRecognizeRange {
            from: SamplePos(from),
            to: SamplePos(to),
        });
        if result == CommandResult::Accepted {
            events.push(CoreEvent::Notice {
                level: contract::NoticeLevel::Info,
                code: "asrCatchUp".into(),
                message: tr!("appActorRecording.startCatchup").into(),
            });
        } else {
            eprintln!("app-core: 認識できなかった区間を再認識できません: {result:?}");
        }
        events
    }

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
    std::fs::create_dir_all(dir).map_err(|e| {
        tr!(
            "appActorRecording.recordingConfig",
            dir = dir.display(),
            e = e
        )
    })?;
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
    Err(tr!("appActorRecording.recordingConfig2").into())
}

/// 区間を加える。近い（1 秒未満の間）区間はまとめる（再認識の回数を減らす）。
fn add_range(ranges: &mut Vec<(u64, u64)>, (from, to): (u64, u64)) {
    const JOIN: u64 = 48_000;
    if let Some(last) = ranges.last_mut()
        && from <= last.1 + JOIN
    {
        last.1 = last.1.max(to);
        return;
    }
    ranges.push((from, to));
}

/// 録音中の音声を認識へ渡す（録音スレッドで動く）。
struct RecordingFeed {
    recognizer: Option<Arc<dyn Recognizer>>,
    channels: u16,
    /// Web会議では、マイクに入った相手の声と PC の音に戻った自分の声を除いてから渡す（録音は変えない）。
    echo: Arc<Mutex<Option<audio::EchoRemover>>>,
    /// 録音のサンプルレート。
    rate: u64,
    /// 渡した長さ（16 kHz、チャンネルあたり）。
    fed16: u64,
    /// 渡せなかった区間（録音のフレーム位置）。録音の後で自動で再認識する。
    lost_ranges: Arc<Mutex<Vec<(u64, u64)>>>,
    /// 渡せなかったことは、録音ごとに最初の 1 回だけ知らせる（通知であふれさせない）。
    lost_reported: bool,
    sender: std::sync::mpsc::Sender<Message>,
    metrics: Arc<super::AsrMailboxMetrics>,
}

impl RecordingFeed {
    fn into_handler(mut self) -> Box<dyn FnMut(Vec<f32>) + Send> {
        Box::new(move |pcm| self.accept(pcm))
    }

    fn accept(&mut self, pcm: Vec<f32>) {
        let pcm = match self.echo.lock().ok().as_mut().and_then(|e| e.as_mut()) {
            Some(echo) => {
                let mut cleaned = Vec::with_capacity(pcm.len());
                echo.process(&pcm, &mut cleaned);
                cleaned
            }
            None => pcm,
        };
        if pcm.is_empty() {
            return;
        }
        // 時間はチャンネルあたりのサンプル数で数える。
        let samples = (pcm.len() / usize::from(self.channels)) as u64;
        let from16 = self.fed16;
        self.fed16 += samples;
        let Some(recognizer) = &self.recognizer else {
            return;
        };
        let Err(reason) = feed_live(recognizer.as_ref(), pcm, self.channels) else {
            return;
        };
        let to_frame = |s: u64| s * self.rate / asr_adapter::SAMPLE_RATE as u64;
        if let Ok(mut ranges) = self.lost_ranges.lock() {
            add_range(&mut ranges, (to_frame(from16), to_frame(self.fed16)));
        }
        if !self.lost_reported {
            self.lost_reported = true;
            let lost = Delivery::InputLost { samples, reason };
            super::asr_lane::send_asr(&self.sender, None, lost, None, &self.metrics);
        }
    }
}

/// 録音の音声を認識へ渡す（2 チャンネル以上ならインターリーブのまま）。
fn feed_live(recognizer: &dyn Recognizer, pcm: Vec<f32>, channels: u16) -> Result<(), String> {
    if channels > 1 {
        recognizer.feed_live_channels(pcm, channels)
    } else {
        recognizer.feed_live(pcm)
    }
}

#[cfg(test)]
mod stop_spawn_fault_tests {
    use super::recording_stop_spawn_permitted;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn injected_spawn_failure_is_reported_before_worker_closure_runs() {
        let closure_ran = AtomicBool::new(false);
        crate::fault::arm("recording.stop_spawn", 1);

        let result = recording_stop_spawn_permitted().map(|()| {
            closure_ran.store(true, Ordering::Release);
        });
        crate::fault::disarm();

        assert!(result.is_err());
        assert!(!closure_ran.load(Ordering::Acquire));
        assert!(recording_stop_spawn_permitted().is_ok());
    }
}
