//! 再生（ロードマップ P2-03, 基本仕様 16.21.6・16.22.4）の状態と判断。
//!
//! 音声の読み込み・出力はアクターが `audio::Player` で行い、ここでは何をどこから鳴らすかを決める。
//! 再生の状態（再生・一時停止・停止）とループのしかた（なし・発話・A-B）は別の軸に持つ。
//! - 再生: 一時停止・頭出しの位置、無ければキャレットの発話の先頭から鳴らす。ループなしなら
//!   音声の終わりまで続けて鳴らし、終われば止まる。
//! - 一時停止: 位置を保って止める（再開はそこから）。停止: 位置を忘れる。
//! - 発話ループ: キャレットが属する Segment の時間範囲（前後に無音を足さない）。別の Segment へ
//!   移ったら、その先頭から鳴らし直す。無効なら鳴らさず、別の Segment へ自動で切り替えない
//!   （16.22.4 #18・#19）。編集で対象が消えたら止め、範囲が変わったら位置を保って差し替える。
//! - A-B ループ: 利用者が決めた 2 点のあいだ（A < B）。
//! - 録音中は再生しない（録音中の音声範囲は確定していないため, 16.22.4 #22 の簡略化）。
use contract::{
    CommandResult, CoreEvent, Id16, LoopMode, NoticeLevel, PlaybackMode, PlaybackView, RejectCode,
    SamplePos, StreamEvent, TextPos,
};
use domain::{SampleRange, SegmentId};
use messages::tr;

use crate::core::Core;

/// 再生速度の範囲（16.21.6）。
pub const RATE_RANGE: std::ops::RangeInclusive<f32> = 0.5..=5.0;

/// アクターが再生器に行わせること。
#[derive(Debug, Clone, PartialEq)]
pub enum PlaybackAction {
    /// 音声ファイルを開き、範囲を `at` から鳴らす（`looping` なら終わりで先頭へ戻る）。
    Play {
        source: audio::AudioSource,
        range: Span,
        at: u64,
    },
    /// 鳴らす範囲を差し替える。`restart` なら範囲の先頭から。
    SetRange {
        range: Span,
        restart: bool,
    },
    Seek(u64),
    Rate(f32),
    Volume(f32),
    Stop,
}

/// 鳴らす範囲。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub start: u64,
    pub end: u64,
    pub looping: bool,
}

impl Span {
    fn contains(self, position: u64) -> bool {
        (self.start..self.end).contains(&position)
    }

    fn clamp(self, position: u64) -> u64 {
        position.clamp(self.start, self.end.saturating_sub(1).max(self.start))
    }
}

/// 再生の状態（Core が持つ）。
#[derive(Debug, Clone)]
pub struct PlaybackState {
    pub mode: PlaybackMode,
    pub loop_mode: LoopMode,
    pub loop_a: Option<u64>,
    pub loop_b: Option<u64>,
    /// 一時停止・頭出しの位置（次に鳴らす位置）。
    pub cue: Option<u64>,
    /// 再生器が最後に知らせた位置（再生中のみ）。
    pub position: Option<u64>,
    pub segment: Option<SegmentId>,
    /// 鳴らしている範囲（再生中のみ）。
    pub span: Option<Span>,
    pub rate: f32,
    pub volume: f32,
}

impl Default for PlaybackState {
    fn default() -> Self {
        Self {
            mode: PlaybackMode::Stop,
            loop_mode: LoopMode::Segment,
            loop_a: None,
            loop_b: None,
            cue: None,
            position: None,
            segment: None,
            span: None,
            rate: 1.0,
            volume: 1.0,
        }
    }
}

type Outcome = (CommandResult, Vec<CoreEvent>, Vec<PlaybackAction>);

fn rejected(code: RejectCode, message: impl Into<String>) -> Outcome {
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
            loop_mode: p.loop_mode,
            loop_a: p.loop_a.map(SamplePos),
            loop_b: p.loop_b.map(SamplePos),
            cue: p
                .cue
                .filter(|_| p.mode != PlaybackMode::Playing)
                .map(SamplePos),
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

    fn accepted(&self, actions: Vec<PlaybackAction>) -> Outcome {
        (
            CommandResult::Accepted,
            vec![self.playback_event()],
            actions,
        )
    }

    fn total_frames(&self) -> u64 {
        self.audio_info().map_or(0, |a| a.total_samples.0)
    }

    /// 鳴らす音声のファイル（録音中は無し）。
    fn playable_source(&self) -> Result<audio::AudioSource, Outcome> {
        if self.recording.is_some() {
            return Err(rejected(
                RejectCode::Locked,
                tr!("appPlayback.playableSource"),
            ));
        }
        self.recognition
            .audio
            .as_ref()
            .map(|a| a.source.clone())
            .ok_or_else(|| {
                rejected(
                    RejectCode::FeatureUnavailable,
                    tr!("appPlayback.playableSource2"),
                )
            })
    }

    /// 対象 Segment の再生範囲。
    fn segment_range(&self, id: SegmentId) -> Result<SampleRange, Outcome> {
        let segment = self.document().segment(id).ok_or_else(|| {
            rejected(RejectCode::NoTargetSegment, tr!("appPlayback.segmentRange"))
        })?;
        let range = segment.range();
        if self.locked_range().is_some_and(|l| l.intersects(&range)) {
            return Err(rejected(
                RejectCode::Locked,
                tr!("appPlayback.segmentRange2"),
            ));
        }
        let frames = self.audio_info().map_or(0, |a| a.total_samples.0);
        if range.start().0 >= frames {
            return Err(rejected(
                RejectCode::NoValidTime,
                tr!("appPlayback.segmentRange3"),
            ));
        }
        Ok(range)
    }

    /// ループのしかたで決まる、鳴らす範囲。
    fn loop_span(&self, mode: LoopMode) -> Result<Span, Outcome> {
        match mode {
            LoopMode::Off => {
                let end = self.total_frames();
                if end == 0 {
                    return Err(rejected(
                        RejectCode::FeatureUnavailable,
                        tr!("appPlayback.playableSource2"),
                    ));
                }
                // 切り取る前後は、保存する前から鳴らさない。
                let (start, end) = self
                    .trim
                    .map_or((0, end), |keep| (keep.start().0, keep.end().0));
                Ok(Span {
                    start,
                    end,
                    looping: false,
                })
            }
            // まだ文字の無い音声は、全体を鳴らす。
            LoopMode::Segment if self.document().segments().is_empty() => {
                self.loop_span(LoopMode::Off)
            }
            LoopMode::Segment => {
                let segment = self.playback.segment.ok_or_else(|| {
                    rejected(RejectCode::NoTargetSegment, tr!("appPlayback.loopSpan"))
                })?;
                let range = self.segment_range(segment)?;
                Ok(Span {
                    start: range.start().0,
                    end: range.end().0,
                    looping: true,
                })
            }
            LoopMode::Range => match (self.playback.loop_a, self.playback.loop_b) {
                (Some(start), Some(end)) if start < end => Ok(Span {
                    start,
                    end,
                    looping: true,
                }),
                _ => Err(rejected(
                    RejectCode::InvariantViolation,
                    tr!("appPlayback.loopSpan2"),
                )),
            },
        }
    }

    /// 再生を始める位置: 頭出し（一時停止）の位置、無ければキャレットの発話の先頭。
    fn start_position(&self, span: Span) -> u64 {
        let caret = self
            .playback
            .segment
            .and_then(|s| self.document().segment(s))
            .map(|s| s.range().start().0);
        let at = self.playback.cue.or(caret).unwrap_or(span.start);
        // くり返す範囲の外に頭出ししていたら、範囲の始めから。
        if span.looping && !span.contains(at) {
            return span.start;
        }
        span.clamp(at)
    }

    /// 止まっているときの、次に鳴らし始める位置（再生中・再生できないときは `None`）。
    pub(crate) fn resting_position(&self) -> Option<u64> {
        if self.playback.mode == PlaybackMode::Playing {
            return None;
        }
        // ループの範囲がまだ決まらないときは、音声全体で考える。
        let span = self
            .loop_span(self.playback.loop_mode)
            .or_else(|_| self.loop_span(LoopMode::Off))
            .ok()?;
        Some(self.start_position(span))
    }

    pub fn set_playback_mode(&mut self, mode: PlaybackMode) -> Outcome {
        let current = self.playback.mode;
        match mode {
            PlaybackMode::Stop => {
                if current == PlaybackMode::Stop && self.playback.cue.is_none() {
                    return (CommandResult::Accepted, Vec::new(), Vec::new());
                }
                self.stop_playback_state();
                self.playback.cue = None;
                let actions = if current == PlaybackMode::Playing {
                    vec![PlaybackAction::Stop]
                } else {
                    Vec::new()
                };
                self.accepted(actions)
            }
            PlaybackMode::Paused => {
                if current != PlaybackMode::Playing {
                    return (CommandResult::Accepted, Vec::new(), Vec::new());
                }
                let at = self
                    .playback
                    .position
                    .or(self.playback.span.map(|s| s.start));
                self.stop_playback_state();
                self.playback.mode = PlaybackMode::Paused;
                self.playback.cue = at;
                self.accepted(vec![PlaybackAction::Stop])
            }
            PlaybackMode::Playing => {
                if current == PlaybackMode::Playing {
                    return (CommandResult::Accepted, Vec::new(), Vec::new());
                }
                let source = match self.playable_source() {
                    Ok(source) => source,
                    Err(outcome) => return outcome,
                };
                let span = match self.loop_span(self.playback.loop_mode) {
                    Ok(span) => span,
                    Err(outcome) => return outcome,
                };
                let at = self.start_position(span);
                self.playback.mode = PlaybackMode::Playing;
                self.playback.span = Some(span);
                self.playback.position = Some(at);
                self.playback.cue = None;
                self.accepted(vec![PlaybackAction::Play {
                    source,
                    range: span,
                    at,
                }])
            }
        }
    }

    /// 本文の文字の位置の音から鳴らす。再生中でも、その位置から鳴らし直す。
    pub fn play_from_text(&mut self, at: &TextPos, mode: LoopMode) -> Outcome {
        let Some(segment) =
            SegmentId::parse(&at.segment_id.0).filter(|s| self.document().segment(*s).is_some())
        else {
            return rejected(RejectCode::NoTargetSegment, tr!("appPlayback.playFromText"));
        };
        let source = match self.playable_source() {
            Ok(source) => source,
            Err(outcome) => return outcome,
        };
        if let Err(outcome) = self.segment_range(segment) {
            return outcome;
        }
        let before = self.playback.segment.replace(segment);
        let span = match self.loop_span(mode) {
            Ok(span) => span,
            Err(outcome) => {
                self.playback.segment = before;
                return outcome;
            }
        };
        let position = span.clamp(self.text_position(segment, at.offset as usize));
        self.playback.loop_mode = mode;
        self.playback.mode = PlaybackMode::Playing;
        self.playback.span = Some(span);
        self.playback.position = Some(position);
        self.playback.cue = None;
        self.accepted(vec![PlaybackAction::Play {
            source,
            range: span,
            at: position,
        }])
    }

    /// `LocateText` に答える。
    pub(crate) fn locate_text(&self, at: &TextPos) -> crate::core::Outcome {
        let document = self.document();
        let Some(index) = SegmentId::parse(&at.segment_id.0).and_then(|id| document.index_of(id))
        else {
            return (
                CommandResult::rejected(
                    RejectCode::NoTargetSegment,
                    tr!("appPlayback.playFromText"),
                ),
                Vec::new(),
            );
        };
        let segment = &document.segments()[index];
        let offset = at.offset as usize;
        let position = if offset < segment.len() {
            self.text_position(segment.id(), offset)
        } else {
            document
                .segments()
                .get(index + 1)
                .map_or(segment.range().end().0, |next| {
                    self.text_position(next.id(), 0)
                })
        };
        (
            CommandResult::Accepted,
            vec![CoreEvent::TextLocated {
                at: at.clone(),
                position: SamplePos(position),
            }],
        )
    }

    /// 発話の `offset` 文字目の音の位置。時刻の無い文字は、手前で時刻のある文字の位置
    /// （無ければ発話の先頭。推測しない）。末尾の後ろには文字が無いので発話の先頭。
    fn text_position(&self, segment: SegmentId, offset: usize) -> u64 {
        let Some(segment) = self.document().segment(segment) else {
            return 0;
        };
        let range = segment.range();
        segment
            .chars()
            .get(..=offset)
            .and_then(|chars| chars.iter().rev().find_map(|c| c.alignment))
            .map_or(range.start().0, |a| {
                a.start
                    .0
                    .clamp(range.start().0, range.end().0.saturating_sub(1))
            })
    }

    /// 再生中なら、鳴らす範囲を `span` に差し替える（今の位置が外れるなら範囲の先頭から）。
    fn retarget(&mut self, span: Span) -> Vec<PlaybackAction> {
        if self.playback.mode != PlaybackMode::Playing || self.playback.span == Some(span) {
            return Vec::new();
        }
        let restart = !self.playback.position.is_some_and(|p| span.contains(p));
        self.playback.span = Some(span);
        vec![PlaybackAction::SetRange {
            range: span,
            restart,
        }]
    }

    pub fn set_loop(&mut self, mode: LoopMode) -> Outcome {
        if self.playback.loop_mode == mode {
            return (CommandResult::Accepted, Vec::new(), Vec::new());
        }
        // 止まっているときも、使えない組み合わせ（A-B の点が無いなど）は先に知らせる。
        let span = match self.loop_span(mode) {
            Ok(span) => Some(span),
            Err(outcome)
                if self.playback.mode == PlaybackMode::Playing || mode == LoopMode::Range =>
            {
                return outcome;
            }
            Err(_) => None,
        };
        self.playback.loop_mode = mode;
        let actions = span.map_or_else(Vec::new, |span| self.retarget(span));
        self.accepted(actions)
    }

    pub fn set_loop_points(&mut self, a: Option<SamplePos>, b: Option<SamplePos>) -> Outcome {
        let total = self.total_frames();
        let (a, b) = (a.map(|p| p.0), b.map(|p| p.0));
        if a.zip(b).is_some_and(|(a, b)| a >= b) {
            return rejected(
                RejectCode::InvariantViolation,
                tr!("appPlayback.setLoopPoints"),
            );
        }
        if a.into_iter().chain(b).any(|p| p > total) {
            return rejected(
                RejectCode::InvariantViolation,
                tr!("appPlayback.setLoopPoints2"),
            );
        }
        self.playback.loop_a = a;
        self.playback.loop_b = b;
        let mut actions = Vec::new();
        if self.playback.loop_mode == LoopMode::Range {
            if let Ok(span) = self.loop_span(LoopMode::Range) {
                actions = self.retarget(span);
            } else {
                // 点が揃わなくなったら、キャレットの発話のくり返しに戻す（鳴らせなければ、続けて鳴らす）。
                let (mode, span) = match self.loop_span(LoopMode::Segment) {
                    Ok(span) => (LoopMode::Segment, Ok(span)),
                    Err(_) if self.playback.mode == PlaybackMode::Playing => {
                        (LoopMode::Off, self.loop_span(LoopMode::Off))
                    }
                    Err(outcome) => (LoopMode::Segment, Err(outcome)),
                };
                self.playback.loop_mode = mode;
                if let Ok(span) = span {
                    actions = self.retarget(span);
                }
            }
        }
        self.accepted(actions)
    }

    /// 本文のキャレットが属する Segment が変わった。
    pub fn set_loop_segment(&mut self, id: &Id16) -> Outcome {
        let Some(segment) =
            SegmentId::parse(&id.0).filter(|s| self.document().segment(*s).is_some())
        else {
            return rejected(RejectCode::NoTargetSegment, tr!("appPlayback.playFromText"));
        };
        if self.playback.segment == Some(segment) {
            return (CommandResult::Accepted, Vec::new(), Vec::new());
        }
        self.playback.segment = Some(segment);
        // 止まっているあいだに別の発話へ移ったら、次の再生はその発話から（頭出しを捨てる）。
        if self.playback.mode != PlaybackMode::Playing {
            let inside = self
                .document()
                .segment(segment)
                .map(|s| s.range())
                .zip(self.playback.cue)
                .is_some_and(|(r, cue)| (r.start().0..r.end().0).contains(&cue));
            if !inside {
                self.playback.cue = None;
            }
            return self.accepted(Vec::new());
        }
        if self.playback.loop_mode != LoopMode::Segment {
            return self.accepted(Vec::new());
        }
        match self.loop_span(LoopMode::Segment) {
            // 再認識で発話が差し替わっただけなら、鳴らしている位置のまま続ける。
            Ok(span) => {
                let actions = self.retarget(span);
                self.accepted(actions)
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

    /// 再生中は位置を移し、止まっているあいだは次に鳴らす位置にする。
    pub fn seek(&mut self, position: SamplePos) -> Outcome {
        if let (PlaybackMode::Playing, Some(span)) = (self.playback.mode, self.playback.span) {
            let at = span.clamp(position.0);
            self.playback.position = Some(at);
            return (
                CommandResult::Accepted,
                Vec::new(),
                vec![PlaybackAction::Seek(at)],
            );
        }
        let total = self.total_frames();
        if total == 0 {
            return rejected(
                RejectCode::FeatureUnavailable,
                tr!("appPlayback.playableSource2"),
            );
        }
        self.playback.cue = Some(position.0.min(total - 1));
        self.accepted(Vec::new())
    }

    /// 再生器が知らせた位置（一時停止で保つ）。再生中でなければ使わず `false`。
    pub(crate) fn playback_position(&mut self, position: u64) -> bool {
        let playing = self.playback.mode == PlaybackMode::Playing;
        if playing {
            self.playback.position = Some(position);
        }
        playing
    }

    pub fn set_playback_rate(&mut self, rate: f32) -> Outcome {
        if !RATE_RANGE.contains(&rate) {
            return rejected(
                RejectCode::InvariantViolation,
                tr!(
                    "appPlayback.setPlaybackRate",
                    min = format_args!("{:.1}", RATE_RANGE.start()),
                    max = format_args!("{:.1}", RATE_RANGE.end())
                ),
            );
        }
        self.playback.rate = rate;
        self.accepted(vec![PlaybackAction::Rate(rate)])
    }

    pub fn set_playback_volume(&mut self, volume: f32) -> Outcome {
        if !(0.0..=1.0).contains(&volume) {
            return rejected(
                RejectCode::InvariantViolation,
                tr!("appPlayback.setPlaybackVolume"),
            );
        }
        self.playback.volume = volume;
        self.accepted(vec![PlaybackAction::Volume(volume)])
    }

    /// 文書が変わった後: 発話ループの対象が替わったら鳴っている所の発話へ移し、範囲が変わったら差し替える。
    pub fn playback_after_change(&mut self) -> (Vec<CoreEvent>, Vec<PlaybackAction>) {
        if self.playback.loop_mode == LoopMode::Off
            && self.playback.mode == PlaybackMode::Playing
            && let Ok(span) = self.loop_span(LoopMode::Off)
        {
            let actions = self.retarget(span);
            if !actions.is_empty() {
                return (Vec::new(), actions);
            }
        }
        let Some(segment) = self.playback.segment else {
            return (Vec::new(), Vec::new());
        };
        let looping_segment = self.playback.mode == PlaybackMode::Playing
            && self.playback.loop_mode == LoopMode::Segment;
        let mut events = Vec::new();
        if self.document().segment(segment).is_none() {
            // 改段落・結合で発話が替わったら、鳴っている所の発話を続けてくり返す。
            // 発話の文字がすべて消えていても、編集では再生を止めない（鳴らす範囲はそのまま）。
            let at = self.playback.position.or(self.playback.cue);
            let at = at.or(self.playback.span.map(|span| span.start));
            self.playback.segment = at.and_then(|at| {
                let at = domain::SamplePosition(at);
                let segments = self.document().segments();
                Some(segments.iter().find(|s| s.range().contains(at))?.id())
            });
            events.push(self.playback_event());
        }
        if !looping_segment {
            return (events, Vec::new());
        }
        let target = self.playback.segment;
        let target = target.and_then(|id| self.document().segment(id));
        let Some(range) = target.map(|s| s.range()) else {
            return (events, Vec::new());
        };
        let span = Span {
            start: range.start().0,
            end: range.end().0,
            looping: true,
        };
        if self.playback.span == Some(span) {
            return (events, Vec::new());
        }
        self.playback.span = Some(span);
        (
            events,
            vec![PlaybackAction::SetRange {
                range: span,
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
                message: tr!("appPlayback.playbackFailed", message = message),
            },
        ]
    }

    /// ループしない再生が音声の終わりまで鳴った。
    pub(crate) fn playback_ended(&mut self) -> Vec<CoreEvent> {
        if self.playback.mode != PlaybackMode::Playing {
            return Vec::new();
        }
        self.stop_playback_state();
        self.playback.cue = None;
        vec![self.playback_event()]
    }

    /// 音声が変わる（取り込み・録音開始）ときに再生を止める。止めたなら `true`。
    pub(crate) fn reset_playback(&mut self) -> bool {
        let was_playing = self.playback.mode == PlaybackMode::Playing;
        self.stop_playback_state();
        self.playback.segment = None;
        self.playback.cue = None;
        self.playback.loop_a = None;
        self.playback.loop_b = None;
        if self.playback.loop_mode == LoopMode::Range {
            self.playback.loop_mode = LoopMode::Off;
        }
        was_playing
    }

    /// 再認識でロックした発話をループしていれば止める（16.8）。止めたなら `true`。
    pub(crate) fn stop_playback_in_lock(&mut self) -> bool {
        let playing = self.playback.mode == PlaybackMode::Playing
            && self.playback.loop_mode == LoopMode::Segment
            && self
                .playback
                .span
                .zip(self.locked_range())
                .is_some_and(|(s, l)| {
                    SampleRange::new(s.start, s.end).is_some_and(|r| r.intersects(&l))
                });
        if playing {
            self.stop_playback_state();
        }
        playing
    }

    fn stop_playback_state(&mut self) {
        self.playback.mode = PlaybackMode::Stop;
        self.playback.span = None;
        self.playback.position = None;
    }
}

/// 再生位置の Stream イベント。
pub fn position_event(position: u64) -> StreamEvent {
    StreamEvent::PlaybackPosition {
        position: SamplePos(position),
    }
}
