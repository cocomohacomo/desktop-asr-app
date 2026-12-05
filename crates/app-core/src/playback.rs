//! 再生（ロードマップ P2-03, 基本仕様 16.21.6・16.22.4）の状態と判断。
//!
//! 音声の読み込み・出力はアクターが `audio::Player` で行い、ここでは何をどこから鳴らすかを決める。
//! - モードは「停止」と「Segment ループ」。ループの対象は本文のキャレットが属する Segment
//!   （`SetLoopSegment`）。別の Segment へ移ったら、その先頭から鳴らし直す。同じなら続ける。
//! - 対象 Segment の時間範囲をそのまま使い、前後に無音を足さない。無効なら鳴らさず、
//!   別の Segment へ自動で切り替えない（16.22.4 #18・#19）。
//! - 録音中は再生しない（録音中の音声範囲は確定していないため, 16.22.4 #22 の簡略化）。
//! - 編集で対象 Segment が消えたら止め、範囲が変わったら位置を保ったまま範囲を差し替える。

use contract::{
    CommandResult, CoreEvent, Id16, NoticeLevel, PlaybackMode, PlaybackView, RejectCode, SamplePos,
    StreamEvent,
};
use domain::{SampleRange, SegmentId};

use crate::core::Core;

/// 再生速度の範囲（16.21.6）。
pub const RATE_RANGE: std::ops::RangeInclusive<f32> = 0.5..=5.0;

/// アクターが再生器に行わせること。
#[derive(Debug, Clone, PartialEq)]
pub enum PlaybackAction {
    /// 音声ファイルを開き、範囲をループ再生する（先頭から）。
    Play {
        source: audio::AudioSource,
        start: u64,
        end: u64,
    },
    /// ループ範囲を差し替える。`restart` なら先頭から。
    SetRange {
        start: u64,
        end: u64,
        restart: bool,
    },
    Seek(u64),
    Rate(f32),
    Volume(f32),
    Stop,
}

/// 再生の状態（Core が持つ）。
#[derive(Debug, Clone)]
pub struct PlaybackState {
    pub mode: PlaybackMode,
    pub segment: Option<SegmentId>,
    /// 鳴らしている範囲（ループ中のみ）。
    pub range: Option<SampleRange>,
    pub rate: f32,
    pub volume: f32,
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self {
            mode: PlaybackMode::Stop,
            segment: None,
            range: None,
            rate: 1.0,
            volume: 1.0,
        }
    }
}

type Outcome = (CommandResult, Vec<CoreEvent>, Vec<PlaybackAction>);

fn rejected(code: RejectCode, message: &str) -> Outcome {
    (
        CommandResult::rejected(code, message),
        Vec::new(),
        Vec::new(),
    )
}

impl Core {
    pub fn playback_view(&self) -> PlaybackView {
        let p = &self.playback;
        PlaybackView {
            mode: p.mode,
            segment_id: p.segment.map(|s| Id16(s.to_string())),
            rate: p.rate,
            volume: p.volume,
        }
    }

    pub(crate) fn playback_event(&self) -> CoreEvent {
        CoreEvent::PlaybackStateChanged {
            playback: self.playback_view(),
        }
    }

    /// 鳴らす音声のファイル（録音中は無し）。
    fn playable_source(&self) -> Result<audio::AudioSource, Outcome> {
        if self.recording.is_some() {
            return Err(rejected(RejectCode::Locked, "録音中は再生できません。"));
        }
        self.recognition
            .audio
            .as_ref()
            .map(|a| a.source.clone())
            .ok_or_else(|| rejected(RejectCode::FeatureUnavailable, "再生する音声がありません。"))
    }

    /// 対象 Segment の再生範囲。
    fn segment_range(&self, id: SegmentId) -> Result<SampleRange, Outcome> {
        let segment = self.document().segment(id).ok_or_else(|| {
            rejected(
                RejectCode::NoTargetSegment,
                "再生するSegmentが見つかりません。",
            )
        })?;
        let range = segment.range();
        if self.locked_range().is_some_and(|l| l.intersects(&range)) {
            return Err(rejected(
                RejectCode::Locked,
                "再認識中の範囲は再生できません。再認識が終わってから再生してください。",
            ));
        }
        let frames = self.audio_info().map_or(0, |a| a.total_samples.0);
        if range.start().0 >= frames {
            return Err(rejected(
                RejectCode::NoValidTime,
                "このSegmentは有効な音声時間がないため再生できません。",
            ));
        }
        Ok(range)
    }

    pub fn set_playback_mode(&mut self, mode: PlaybackMode) -> Outcome {
        match mode {
            PlaybackMode::Stop => {
                if self.playback.mode == PlaybackMode::Stop {
                    return (CommandResult::Accepted, Vec::new(), Vec::new());
                }
                self.stop_playback_state();
                (
                    CommandResult::Accepted,
                    vec![self.playback_event()],
                    vec![PlaybackAction::Stop],
                )
            }
            PlaybackMode::SegmentLoop => {
                let Some(segment) = self.playback.segment else {
                    return rejected(
                        RejectCode::NoTargetSegment,
                        "再生するSegmentがありません。本文にカーソルを置いてください。",
                    );
                };
                let source = match self.playable_source() {
                    Ok(source) => source,
                    Err(outcome) => return outcome,
                };
                let range = match self.segment_range(segment) {
                    Ok(range) => range,
                    Err(outcome) => return outcome,
                };
                self.playback.mode = PlaybackMode::SegmentLoop;
                self.playback.range = Some(range);
                (
                    CommandResult::Accepted,
                    vec![self.playback_event()],
                    vec![PlaybackAction::Play {
                        source,
                        start: range.start().0,
                        end: range.end().0,
                    }],
                )
            }
        }
    }

    /// 本文のキャレットが属する Segment が変わった。
    pub fn set_loop_segment(&mut self, id: &Id16) -> Outcome {
        let Some(segment) =
            SegmentId::parse(&id.0).filter(|s| self.document().segment(*s).is_some())
        else {
            return rejected(RejectCode::NoTargetSegment, "Segmentが見つかりません。");
        };
        if self.playback.segment == Some(segment) {
            return (CommandResult::Accepted, Vec::new(), Vec::new());
        }
        self.playback.segment = Some(segment);
        if self.playback.mode != PlaybackMode::SegmentLoop {
            return (
                CommandResult::Accepted,
                vec![self.playback_event()],
                Vec::new(),
            );
        }
        match self.segment_range(segment) {
            Ok(range) => {
                self.playback.range = Some(range);
                (
                    CommandResult::Accepted,
                    vec![self.playback_event()],
                    vec![PlaybackAction::SetRange {
                        start: range.start().0,
                        end: range.end().0,
                        restart: true,
                    }],
                )
            }
            // 移動先が再生できないなら止める（別の Segment へ切り替えない）。
            Err((result, _, _)) => {
                self.stop_playback_state();
                let message = match &result {
                    CommandResult::Rejected { message, .. } => message.clone(),
                    CommandResult::Accepted => String::new(),
                };
                (
                    CommandResult::Accepted,
                    vec![
                        self.playback_event(),
                        CoreEvent::Notice {
                            level: NoticeLevel::Warning,
                            code: "playbackStopped".into(),
                            message,
                        },
                    ],
                    vec![PlaybackAction::Stop],
                )
            }
        }
    }

    /// 再生位置を移す（ループ範囲の中だけ）。
    pub fn seek(&mut self, position: SamplePos) -> Outcome {
        let actions = match self.playback.range {
            Some(range) if self.playback.mode == PlaybackMode::SegmentLoop => {
                vec![PlaybackAction::Seek(
                    position
                        .0
                        .clamp(range.start().0, range.end().0.saturating_sub(1)),
                )]
            }
            _ => Vec::new(),
        };
        (CommandResult::Accepted, Vec::new(), actions)
    }

    pub fn set_playback_rate(&mut self, rate: f32) -> Outcome {
        if !RATE_RANGE.contains(&rate) {
            return rejected(
                RejectCode::InvariantViolation,
                "再生速度は 0.5〜5.0 倍の範囲で指定してください。",
            );
        }
        self.playback.rate = rate;
        (
            CommandResult::Accepted,
            vec![self.playback_event()],
            vec![PlaybackAction::Rate(rate)],
        )
    }

    pub fn set_playback_volume(&mut self, volume: f32) -> Outcome {
        if !(0.0..=1.0).contains(&volume) {
            return rejected(
                RejectCode::InvariantViolation,
                "音量は 0〜100% の範囲で指定してください。",
            );
        }
        self.playback.volume = volume;
        (
            CommandResult::Accepted,
            vec![self.playback_event()],
            vec![PlaybackAction::Volume(volume)],
        )
    }

    /// 文書が変わった後: 対象 Segment が消えたら止め、範囲が変わったら差し替える。
    pub fn playback_after_change(&mut self) -> (Vec<CoreEvent>, Vec<PlaybackAction>) {
        let Some(segment) = self.playback.segment else {
            return (Vec::new(), Vec::new());
        };
        if self.document().segment(segment).is_none() {
            self.playback.segment = None;
            if self.playback.mode == PlaybackMode::Stop {
                return (vec![self.playback_event()], Vec::new());
            }
            self.stop_playback_state();
            return (
                vec![
                    self.playback_event(),
                    CoreEvent::Notice {
                        level: NoticeLevel::Info,
                        code: "playbackTargetRemoved".into(),
                        message: "再生中のSegmentがなくなったため、再生を止めました。".into(),
                    },
                ],
                vec![PlaybackAction::Stop],
            );
        }
        if self.playback.mode != PlaybackMode::SegmentLoop {
            return (Vec::new(), Vec::new());
        }
        let range = self.document().segment(segment).map(|s| s.range());
        if range.is_none() || range == self.playback.range {
            return (Vec::new(), Vec::new());
        }
        let range = range.expect("確認済み");
        self.playback.range = Some(range);
        (
            Vec::new(),
            vec![PlaybackAction::SetRange {
                start: range.start().0,
                end: range.end().0,
                restart: false,
            }],
        )
    }

    /// 再生器が止まった（デバイスの喪失・読み込み失敗）。
    pub fn playback_failed(&mut self, message: &str) -> Vec<CoreEvent> {
        self.stop_playback_state();
        vec![
            self.playback_event(),
            CoreEvent::Notice {
                level: NoticeLevel::Error,
                code: "playbackFailed".into(),
                message: format!("再生できません: {message}"),
            },
        ]
    }

    /// 音声が変わる（取り込み・録音開始）ときに再生を止める。止めたなら `true`。
    pub(crate) fn reset_playback(&mut self) -> bool {
        let was_playing = self.playback.mode != PlaybackMode::Stop;
        self.stop_playback_state();
        self.playback.segment = None;
        was_playing
    }

    /// 再認識でロックした範囲を鳴らしていれば止める（16.8）。止めたなら `true`。
    pub(crate) fn stop_playback_in_lock(&mut self) -> bool {
        let playing = self.playback.mode == PlaybackMode::SegmentLoop
            && self
                .playback
                .range
                .zip(self.locked_range())
                .is_some_and(|(r, l)| r.intersects(&l));
        if playing {
            self.stop_playback_state();
        }
        playing
    }

    fn stop_playback_state(&mut self) {
        self.playback.mode = PlaybackMode::Stop;
        self.playback.range = None;
    }
}

/// 再生位置の Stream イベント。
pub fn position_event(position: u64) -> StreamEvent {
    StreamEvent::PlaybackPosition {
        position: SamplePos(position),
    }
}
