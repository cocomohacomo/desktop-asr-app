//! 録音（ロードマップ P2-02・M3）の状態。音声の取得・永続化はアクターが `audio::Recorder` で行い、
//! ここでは境界（取得済み・永続化済み）と失敗の表示、録音中の認識 Job を受け持つ。
//!
//! - 永続化を確認した境界より後ろを保存済みと見せない（R5, 16.26.2）。
//! - 永続化の失敗は録音状態と別に持ち、録音は続ける（AT-003）。
//! - 録音は空の文書で始める（取り込みと同じく、新しい時間軸になるため）。

use audio::{IoFailure, RecordedAudio};
use contract::{
    AudioInfo, AutoResume, CommandResult, CoreEvent, NoticeLevel, PersistenceState, RecordingState,
    RejectCode, SamplePos, StatusView,
};
use domain::{JobId, SampleRate};
use messages::tr;
use std::time::SystemTime;

use crate::core::Core;
use crate::project_metadata::local_time;
use crate::recognition::{ActiveJob, AudioTrack};

/// 録音の段階。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordingPhase {
    Recording,
    /// 一時停止中（`PauseRecording`）。
    Paused,
    /// 止める合図を受けた（残りの永続化と認識の確定を待つ）。
    Stopping,
}

/// 実行中の録音。
#[derive(Debug, Clone)]
pub struct RecordingSession {
    pub path: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub device: Option<String>,
    pub captured: u64,
    pub persisted: u64,
    /// 最後に状態として知らせた取得済みの位置（まだなら `None`）。
    pub reported: Option<u64>,
    pub persistence_failed: bool,
    pub phase: RecordingPhase,
    /// デバイスが使えなくなって一時停止し、自動の再開を待っている。
    pub auto_resume: Option<AutoResume>,
    /// 入力の欠落を知らせた（録音ごとに 1 回）。
    pub overrun_reported: bool,
    /// 録音と同時に動く認識 Job（ASR を使えないときは無い）。
    pub job: Option<JobId>,
    /// Web会議（マイクと PC の音を左右に分けて録る）。
    pub meeting: bool,
    /// 終わった時刻（止める操作をした・音源を使えなくなったとき）。
    pub ended: Option<SystemTime>,
}

impl RecordingSession {
    /// 止める。残りの書き込みと認識を待つ間は、録音の時刻に入れない。
    fn stopping(&mut self) {
        self.phase = RecordingPhase::Stopping;
        self.ended.get_or_insert_with(SystemTime::now);
    }

    pub(crate) fn info(&self) -> AudioInfo {
        AudioInfo {
            sample_rate: self.sample_rate,
            channels: self.channels,
            total_samples: SamplePos(self.captured),
        }
    }
}

/// 録音の開始に使う音源の情報。
#[derive(Debug, Clone)]
pub struct RecordingStart {
    pub path: String,
    pub sample_rate: u32,
    pub channels: u16,
    pub device: Option<String>,
    /// Web会議（マイクと PC の音を左右に分けて録る）。
    pub meeting: bool,
}

impl Core {
    pub fn recording(&self) -> Option<&RecordingSession> {
        self.recording.as_ref()
    }

    /// 認識（ファイル・再認識・録音中）の Job が動いている。
    pub(crate) fn recognition_busy(&self) -> bool {
        self.recognition.job.is_some()
    }

    /// 録音を始められるか（デバイスを開く前の検査）。
    pub fn check_recording_start(&self) -> Result<(), CommandResult> {
        if self.recording.is_some() {
            return Err(CommandResult::rejected(
                RejectCode::Locked,
                tr!("appRecording.checkRecordingStart"),
            ));
        }
        if self.recognition.job.is_some() {
            return Err(CommandResult::rejected(
                RejectCode::Locked,
                tr!("appRecording.checkRecordingStart2"),
            ));
        }
        if !self.document().segments().is_empty() {
            return Err(CommandResult::rejected(
                RejectCode::Locked,
                tr!("appRecording.checkRecordingStart3"),
            ));
        }
        // 録音は新しいプロジェクトを始める（取り込んだだけの未保存の音声も捨てることになる）。
        self.check_project_switch(false)
    }

    /// 録音を始めた。`with_asr` なら認識 Job も始める（Job を返す）。
    pub fn begin_recording(
        &mut self,
        start: RecordingStart,
        with_asr: bool,
    ) -> Result<(Option<ActiveJob>, Vec<CoreEvent>), CommandResult> {
        self.check_recording_start()?;
        let Some(rate) = SampleRate::new(start.sample_rate) else {
            return Err(CommandResult::rejected(
                RejectCode::FeatureUnavailable,
                tr!("appRecording.beginRecording"),
            ));
        };
        self.set_audio(None);
        self.start_new_project(None);
        let mut events = self.start_new_document(rate);
        let job = (with_asr && self.engine_usable()).then(|| self.new_job());
        self.recording = Some(RecordingSession {
            path: start.path,
            sample_rate: start.sample_rate,
            channels: start.channels,
            device: start.device,
            meeting: start.meeting,
            captured: 0,
            persisted: 0,
            reported: None,
            persistence_failed: false,
            overrun_reported: false,
            phase: RecordingPhase::Recording,
            auto_resume: None,
            job: job.map(|j| j.id),
            ended: None,
        });
        // 文書情報の録音開始時刻（タイムラインの録音時刻の表示にも使う）。
        self.fill_recorded_times(Some(local_time(SystemTime::now())), None);
        events.extend(self.audio_snapshot());
        events.extend([self.status_event(), self.project_event()]);
        Ok((job, events))
    }

    /// 録音を止める合図を受け付けた（残りの永続化と認識の確定を待つ）。
    pub fn stop_recording(&mut self) -> (CommandResult, Vec<CoreEvent>) {
        match &mut self.recording {
            Some(session) if session.phase != RecordingPhase::Stopping => {
                session.stopping();
                (CommandResult::Accepted, vec![self.status_event()])
            }
            Some(_) => (CommandResult::Accepted, Vec::new()),
            None => (
                CommandResult::rejected(
                    RejectCode::NoTargetSegment,
                    tr!("appRecording.stopRecording"),
                ),
                Vec::new(),
            ),
        }
    }

    /// 録音を一時停止する・再開する（デバイスへの反映はアクター）。
    pub fn set_recording_paused(&mut self, paused: bool) -> (CommandResult, Vec<CoreEvent>) {
        match &mut self.recording {
            Some(session) if session.phase != RecordingPhase::Stopping => {
                if !paused && session.auto_resume == Some(AutoResume::WaitingForDevice) {
                    return (
                        CommandResult::rejected(
                            RejectCode::Locked,
                            tr!("appRecording.setRecordingPaused"),
                        ),
                        Vec::new(),
                    );
                }
                let phase = if paused {
                    RecordingPhase::Paused
                } else {
                    RecordingPhase::Recording
                };
                // 利用者の操作なので、自動の再開はやめる。
                let was_auto = session.auto_resume.take().is_some();
                if session.phase == phase && !was_auto {
                    return (CommandResult::Accepted, Vec::new());
                }
                session.phase = phase;
                (CommandResult::Accepted, vec![self.status_event()])
            }
            Some(_) => (
                CommandResult::rejected(
                    RejectCode::Locked,
                    tr!("appRecording.setRecordingPaused2"),
                ),
                Vec::new(),
            ),
            None => (
                CommandResult::rejected(
                    RejectCode::NoTargetSegment,
                    tr!("appRecording.stopRecording"),
                ),
                Vec::new(),
            ),
        }
    }

    /// 録音デバイスが使えなくなった: 一時停止し、開き直して音を検出したら自動で再開する。
    pub fn recording_source_lost(&mut self, message: &str) -> Vec<CoreEvent> {
        let Some(session) = &mut self.recording else {
            return Vec::new();
        };
        if session.phase == RecordingPhase::Stopping {
            return Vec::new();
        }
        session.phase = RecordingPhase::Paused;
        // 開き直したデバイスもすぐ失うことがある。知らせは最初の 1 回だけにする。
        let first = session.auto_resume.is_none();
        session.auto_resume = Some(AutoResume::WaitingForDevice);
        if !first {
            return vec![self.status_event()];
        }
        vec![
            self.status_event(),
            CoreEvent::Notice {
                level: NoticeLevel::Warning,
                code: "recordingDeviceChanged".into(),
                message: tr!("appRecording.recordingSourceLost", message = message),
            },
        ]
    }

    /// 開き直した入力デバイスで入力を受け始めた（まだ一時停止中）。
    pub fn recording_source_restored(&mut self, device: Option<String>) -> Vec<CoreEvent> {
        let Some(session) = &mut self.recording else {
            return Vec::new();
        };
        let auto = session.auto_resume.is_some();
        if auto {
            session.auto_resume = Some(AutoResume::WaitingForSound);
        }
        let name = device
            .clone()
            .unwrap_or_else(|| tr!("appRecording.recordingSourceRestored").into());
        session.device = device;
        let message = if auto {
            tr!("appRecording.recordingSourceRestored2", name = name)
        } else {
            tr!("appRecording.recordingSourceRestored3", name = name)
        };
        vec![
            self.status_event(),
            CoreEvent::Notice {
                level: NoticeLevel::Info,
                code: "recordingDeviceRestored".into(),
                message,
            },
        ]
    }

    /// 一時停止中に音を検出し、録音器が自動で再開した。
    pub fn recording_auto_resumed(&mut self) -> Vec<CoreEvent> {
        let Some(session) = &mut self.recording else {
            return Vec::new();
        };
        if session.phase != RecordingPhase::Paused || session.auto_resume.is_none() {
            return Vec::new();
        }
        session.phase = RecordingPhase::Recording;
        session.auto_resume = None;
        vec![
            self.status_event(),
            CoreEvent::Notice {
                level: NoticeLevel::Info,
                code: "recordingAutoResumed".into(),
                message: tr!("appRecording.recordingAutoResumed").into(),
            },
        ]
    }

    /// 取得済み・永続化済みの境界が進んだ。
    ///
    /// 細かい進みは `StreamEvent::RecordingHead` で届く。状態の全体は最初と、音声
    /// 1 秒ごとに 1 回だけ知らせ、長い録音のあいだ画面へ送り続ける通知を抑える。
    pub fn recording_progress(&mut self, captured: u64, persisted: u64) -> Vec<CoreEvent> {
        let Some(session) = &mut self.recording else {
            return Vec::new();
        };
        if (session.captured, session.persisted) == (captured, persisted) {
            return Vec::new();
        }
        session.captured = captured;
        session.persisted = persisted;
        let interval = u64::from(session.sample_rate);
        if session
            .reported
            .is_some_and(|at| captured.saturating_sub(at) < interval)
        {
            return Vec::new();
        }
        session.reported = Some(captured);
        vec![self.status_event()]
    }

    /// 永続化に失敗した（録音は続く）。
    pub fn recording_persist_failed(
        &mut self,
        failure: &IoFailure,
        message: &str,
    ) -> Vec<CoreEvent> {
        let Some(session) = &mut self.recording else {
            return Vec::new();
        };
        session.persistence_failed = true;
        let guide = match failure {
            IoFailure::StorageFull => tr!("appRecording.recordingPersistFailed"),
            IoFailure::PermissionDenied => tr!("appRecording.recordingPersistFailed2"),
            IoFailure::Disconnected => tr!("appRecording.recordingPersistFailed3"),
            IoFailure::Other(_) => "",
        };
        vec![
            self.status_event(),
            CoreEvent::Notice {
                level: NoticeLevel::Error,
                code: "recordingPersistFailed".into(),
                message: tr!(
                    "appRecording.recordingPersistFailed4",
                    guide = guide,
                    message = message
                ),
            },
        ]
    }

    /// 永続化できるようになった。
    pub fn recording_persist_recovered(&mut self) -> Vec<CoreEvent> {
        let Some(session) = &mut self.recording else {
            return Vec::new();
        };
        session.persistence_failed = false;
        vec![
            self.status_event(),
            CoreEvent::Notice {
                level: NoticeLevel::Info,
                code: "recordingPersistRecovered".into(),
                message: tr!("appRecording.recordingPersistRecovered").into(),
            },
        ]
    }

    /// 録音デバイスを使えなくなった（録音は終わる）。
    pub fn recording_source_failed(&mut self, message: &str) -> Vec<CoreEvent> {
        let Some(session) = &mut self.recording else {
            return Vec::new();
        };
        session.stopping();
        vec![
            self.status_event(),
            CoreEvent::Notice {
                level: NoticeLevel::Error,
                code: "recordingDeviceLost".into(),
                message: tr!("appRecording.recordingSourceFailed", message = message),
            },
        ]
    }

    /// 録音先に書けないため、続きを退避先へ書き始めた。
    pub fn recording_spilled(&mut self, path: &std::path::Path, at: u64) -> Vec<CoreEvent> {
        let Some(session) = &self.recording else {
            return Vec::new();
        };
        vec![CoreEvent::Notice {
            level: NoticeLevel::Warning,
            code: "recordingSpilled".into(),
            message: tr!(
                "appRecording.recordingSpilled",
                seconds = format_args!("{:.1}", seconds(at, session.sample_rate)),
                path = path.display()
            ),
        }]
    }

    /// 入力が欠けた（録音は無音で埋めて続いている）。録音ごとに最初の 1 回だけ知らせる。
    pub fn recording_overrun(&mut self, at: u64, frames: u64) -> Vec<CoreEvent> {
        let Some(session) = &mut self.recording else {
            return Vec::new();
        };
        if std::mem::replace(&mut session.overrun_reported, true) {
            return Vec::new();
        }
        let rate = session.sample_rate;
        vec![CoreEvent::Notice {
            level: NoticeLevel::Warning,
            code: "recordingOverrun".into(),
            message: tr!(
                "appRecording.recordingOverrun",
                seconds = format_args!("{:.1}", seconds(at, rate)),
                seconds2 = format_args!("{:.2}", seconds(frames, rate))
            ),
        }]
    }

    /// ディスクに書けないままメモリの上限に達し、録音を止める。
    pub fn recording_unsaved_limit(&mut self, frames: u64) -> Vec<CoreEvent> {
        let Some(session) = &mut self.recording else {
            return Vec::new();
        };
        session.stopping();
        let rate = session.sample_rate;
        vec![
            self.status_event(),
            CoreEvent::Notice {
                level: NoticeLevel::Error,
                code: "recordingUnsavedLimit".into(),
                message: tr!(
                    "appRecording.recordingUnsavedLimit",
                    seconds = format_args!("{:.0}", seconds(frames, rate))
                ),
            },
        ]
    }

    /// 録音が終わった。録音した音声を文書の音声にする。
    pub fn recording_stopped(&mut self, audio: &RecordedAudio) -> Vec<CoreEvent> {
        let Some(session) = self.recording.take() else {
            return Vec::new();
        };
        let meeting = session.meeting;
        let ended = session.ended.unwrap_or_else(SystemTime::now);
        self.fill_recorded_times(None, Some(local_time(ended)));
        let track = AudioTrack {
            source: audio::AudioSource::file(session.path),
            sample_rate: audio.format.sample_rate,
            channels: audio.format.channels,
            frames: audio.captured,
            asr_samples: None,
        };
        self.set_audio(Some(track));
        self.recognition.audio_meeting = meeting;
        // 書けなかった末尾は捨てない: アクターがジャーナルごと持ち、書けるまで書き足しを試す。
        // 音声の長さは取得したフレーム数（末尾を含む）。書き終えるまで保存しない。
        self.audio_tail = audio.unsaved.as_ref().map(audio::UnsavedTail::frames);
        let mut events: Vec<CoreEvent> = self.audio_snapshot().into_iter().collect();
        events.extend([self.status_event(), self.project_event()]);
        if let Some(notice) = gaps_notice(&audio.gaps, audio.format.sample_rate) {
            events.push(notice);
        }
        if let Some(frames) = self.audio_tail {
            events.push(CoreEvent::Notice {
                level: NoticeLevel::Error,
                code: "recordingUnsaved".into(),
                message: tr!(
                    "appRecording.recordingStopped3",
                    seconds = format_args!("{:.1}", seconds(frames, audio.format.sample_rate)),
                    tr = if audio
                        .unsaved
                        .as_ref()
                        .and_then(audio::UnsavedTail::emergency_part)
                        .is_some()
                    {
                        tr!("appRecording.recordingStopped")
                    } else {
                        tr!("appRecording.recordingStopped2")
                    }
                ),
            });
        }
        events
    }

    /// 録音の末尾がまだ書けていないときの保存の拒否。
    pub(crate) fn audio_tail_rejection(&self) -> Option<CommandResult> {
        self.audio_tail.map(|_| {
            CommandResult::rejected(
                RejectCode::FileAccess,
                tr!("appRecording.audioTailRejection"),
            )
        })
    }

    /// 録音の末尾をジャーナルへ書き足せた。
    pub(crate) fn audio_tail_written(&mut self) -> Vec<CoreEvent> {
        if self.audio_tail.take().is_none() {
            return Vec::new();
        }
        vec![
            self.status_event(),
            self.project_event(),
            CoreEvent::Notice {
                level: NoticeLevel::Info,
                code: "recordingTailWritten".into(),
                message: tr!("appRecording.audioTailWritten").into(),
            },
        ]
    }

    pub(crate) fn recording_status(&self, status: &mut StatusView) {
        let Some(session) = &self.recording else {
            return;
        };
        let recording = &mut status.recording;
        recording.state = match session.phase {
            RecordingPhase::Recording => RecordingState::Recording,
            RecordingPhase::Paused => RecordingState::Paused,
            RecordingPhase::Stopping => RecordingState::Stopping,
        };
        recording.device.clone_from(&session.device);
        recording.channels = Some(session.channels);
        recording.captured_until = Some(SamplePos(session.captured));
        recording.persisted_until = Some(SamplePos(session.persisted));
        recording.auto_resume = session.auto_resume;
        recording.persistence = if session.persistence_failed {
            PersistenceState::Failed
        } else {
            PersistenceState::Ok
        };
    }
}

/// 入力の欠落の一覧の通知（欠落が無ければ `None`）。
pub(crate) fn gaps_notice(gaps: &[(u64, u64)], rate: u32) -> Option<CoreEvent> {
    if gaps.is_empty() {
        return None;
    }
    let total: u64 = gaps.iter().map(|g| g.1).sum();
    let places: Vec<String> = gaps
        .iter()
        .take(5)
        .map(|&(at, _)| {
            tr!(
                "appRecording.gapsNotice",
                seconds = format_args!("{:.1}", seconds(at, rate))
            )
        })
        .collect();
    let more = if gaps.len() > 5 {
        tr!("appRecording.gapsNotice2")
    } else {
        ""
    };
    Some(CoreEvent::Notice {
        level: NoticeLevel::Warning,
        code: "recordingGaps".into(),
        message: tr!(
            "appRecording.gapsNotice3",
            count = gaps.len(),
            seconds = format_args!("{:.2}", seconds(total, rate)),
            join = places.join("、"),
            more = more
        ),
    })
}

fn seconds(frames: u64, rate: u32) -> f64 {
    #[allow(clippy::cast_precision_loss)] // 表示用
    let s = frames as f64 / f64::from(rate);
    s
}

#[cfg(test)]
mod tests {
    use contract::{CommandResult, RejectCode, SaveState};
    use domain::testing::SequentialIdSource;
    use domain::{SampleRate, TranscriptDocument};

    use crate::Core;

    /// 最後に送った文書の音声の情報（文書を送っていない・音声なしは `None`）。
    fn snapshot_audio(events: &[contract::CoreEvent]) -> Option<contract::AudioInfo> {
        events
            .iter()
            .rev()
            .find_map(|e| match e {
                contract::CoreEvent::DocumentSnapshot { document } => Some(document.audio.clone()),
                _ => None,
            })
            .flatten()
    }

    /// 録音の開始・停止のあと、UI へ渡る文書に録音の音声の情報が載る（無いと「音声がありません」になり、
    /// 時間を 16 kHz で読んで 48 kHz の録音のタイムラインが 3 倍に伸びる）。
    #[test]
    fn recording_start_and_stop_send_the_audio_to_the_ui() {
        let mut core = Core::new(
            TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
            Vec::new(),
            Box::new(SequentialIdSource::default()),
        );
        let start = super::RecordingStart {
            path: "rec.journal".into(),
            sample_rate: 48_000,
            channels: 2,
            device: None,
            meeting: false,
        };
        let (_, events) = core.begin_recording(start, false).unwrap();
        let times = |core: &Core| {
            let m = &core.project.metadata;
            (m.recorded_at.clone(), m.recorded_end_at.clone())
        };
        let (Some(begun), None) = times(&core) else {
            panic!("{:?}", times(&core))
        };
        assert!(events.iter().any(|e| matches!(e,
            contract::CoreEvent::ProjectChanged { project } if project.metadata.recorded_at.as_ref() == Some(&begun))));
        let audio = snapshot_audio(&events).expect("録音の音声");
        assert_eq!((audio.sample_rate, audio.channels), (48_000, 2));
        assert_eq!(
            core.view().audio.as_ref().map(|a| a.sample_rate),
            Some(48_000)
        );

        let recorded = audio::RecordedAudio {
            path: "rec.journal".into(),
            format: audio::JournalFormat {
                sample_rate: 48_000,
                channels: 2,
            },
            captured: 48_000 * 70,
            persisted: 48_000 * 70,
            unsaved: None,
            gaps: Vec::new(),
        };
        let events = core.recording_stopped(&recorded);
        // 終了時刻も入る（音声の長さからは数えない）。
        let (Some(start), Some(end)) = times(&core) else {
            panic!("{:?}", times(&core))
        };
        assert!(start == begun && end >= begun && end.len() == "2026-12-30T10:00:00".len());
        let audio = snapshot_audio(&events).expect("停止後の音声");
        assert_eq!(audio.total_samples.0, 48_000 * 70);
        assert_eq!(core.view().audio, Some(audio));
    }

    #[test]
    fn unwritten_tail_keeps_project_dirty_and_blocks_save_until_written() {
        let mut core = Core::new(
            TranscriptDocument::empty(SampleRate::new(48_000).unwrap()),
            Vec::new(),
            Box::new(SequentialIdSource::default()),
        );
        assert_eq!(core.save_status().state, SaveState::Saved);
        assert!(core.audio_tail_rejection().is_none());

        core.audio_tail = Some(4_800);
        assert_eq!(core.save_status().state, SaveState::Dirty);
        assert!(matches!(
            core.audio_tail_rejection(),
            Some(CommandResult::Rejected {
                code: RejectCode::FileAccess,
                ..
            })
        ));
        // 末尾を書けていないうちは、確認なしに別のプロジェクトへ移らない。
        assert!(core.check_project_switch(false).is_err());
        assert!(core.check_project_switch(true).is_ok());

        assert_eq!(core.audio_tail_written().len(), 3);
        assert_eq!(core.save_status().state, SaveState::Saved);
        assert!(core.audio_tail_rejection().is_none());
        assert_eq!(core.audio_tail_written(), Vec::new());

        // 音声を差し替えたら（破棄・別のプロジェクト）末尾も忘れる。
        core.audio_tail = Some(1);
        core.set_audio(None);
        assert!(core.audio_tail.is_none());
    }

    /// 録音の進みで状態の全体を送り続けない（長い録音で画面側の通知が積み重なる）。
    #[test]
    fn recording_progress_reports_the_status_once_per_second() {
        let mut core = Core::new(
            TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
            Vec::new(),
            Box::new(SequentialIdSource::default()),
        );
        let start = super::RecordingStart {
            path: "rec.journal".into(),
            sample_rate: 16_000,
            channels: 2,
            device: None,
            meeting: false,
        };
        core.begin_recording(start, false).unwrap();
        // 100 ミリ秒ごとに 10 秒分。
        let sent: usize = (1..=100)
            .map(|i| core.recording_progress(i * 1_600, i * 1_600).len())
            .sum();
        assert_eq!(sent, 10);
        // 送らなかった分も、次に送る状態には入る。
        assert_eq!(
            core.status().recording.captured_until,
            Some(contract::SamplePos(160_000))
        );
    }
}
