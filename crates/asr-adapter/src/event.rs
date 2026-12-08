//! コールバックで写し取ったイベント（アプリ所有の値だけを持つ）。

use std::time::Instant;

use crate::sys;

/// イベントの種類（`ASR_EVENT_*`）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EventKind {
    Partial,
    Final,
    Speaker,
    Polished,
    Metrics,
    Error,
    Turn,
    Overlap,
    Relabel,
    LlmContext,
    Correction,
    Normalized,
    Unknown(i32),
}

impl EventKind {
    pub fn from_raw(kind: i32) -> Self {
        match kind {
            sys::EVENT_PARTIAL => Self::Partial,
            sys::EVENT_FINAL => Self::Final,
            sys::EVENT_SPEAKER => Self::Speaker,
            4 => Self::Polished,
            sys::EVENT_METRICS => Self::Metrics,
            sys::EVENT_ERROR => Self::Error,
            sys::EVENT_TURN => Self::Turn,
            sys::EVENT_OVERLAP => Self::Overlap,
            sys::EVENT_RELABEL => Self::Relabel,
            sys::EVENT_LLM_CONTEXT => Self::LlmContext,
            sys::EVENT_CORRECTION => Self::Correction,
            sys::EVENT_NORMALIZED => Self::Normalized,
            other => Self::Unknown(other),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Partial => "PARTIAL",
            Self::Final => "FINAL",
            Self::Speaker => "SPEAKER",
            Self::Polished => "POLISHED",
            Self::Metrics => "METRICS",
            Self::Error => "ERROR",
            Self::Turn => "TURN",
            Self::Overlap => "OVERLAP",
            Self::Relabel => "RELABEL",
            Self::LlmContext => "LLM_CONTEXT",
            Self::Correction => "CORRECTION",
            Self::Normalized => "NORMALIZED",
            Self::Unknown(_) => "UNKNOWN",
        }
    }
}

/// 1件のイベント。時刻はライブラリのセッション軸の秒。
#[derive(Debug, Clone, PartialEq)]
pub struct AsrEvent {
    pub kind: EventKind,
    /// 全イベント通しの受信順（コールバックに入った順）。Partial と Final の前後関係の判定に使う。
    pub seq: u64,
    /// 受信時のストリーム番号（[`crate::LiveEngine::cancel`] / `new_session` で進む）。
    pub stream: u64,
    pub received_at: Instant,
    pub text: String,
    /// 句読点・正規化前の本文。`char_times` はこの文字に対応する。
    pub raw_text: Option<String>,
    pub speaker: Option<String>,
    pub other_speaker: Option<String>,
    pub speaker_name: Option<String>,
    pub speaker_status: Option<String>,
    pub speaker_confidence: f64,
    /// パディング込みの区間。
    pub t0: f64,
    pub t1: f64,
    /// 発話そのものの区間（パディングなし）。
    pub speech_t0: f64,
    pub speech_t1: f64,
    pub t0_unix: f64,
    pub t1_unix: f64,
    /// `raw_text` の文字ごとの開始時刻（セッション軸の秒）。
    pub char_times: Vec<f64>,
    pub turn_index: i32,
    pub speaker_count: i32,
    pub overlapped: bool,
    pub backchannel: bool,
    pub correction_applied: bool,
    pub correction_prob: f64,
    pub correction_options: Option<String>,
    pub rtf: f64,
    pub audio_sec: f64,
    pub wall_sec: f64,
    pub rss_bytes: i64,
    pub channel: i32,
    pub language: Option<String>,
    /// FINAL: 発話の先頭でエンジンが持てなかった秒数（通常 0。本文はその後ろだけ）。
    pub lost_head_sec: f64,
}

impl AsrEvent {
    /// 値を指定して作る（Mock・テスト用。ライブラリからのイベントは `copy_from` で作る）。
    pub fn new(kind: EventKind, text: impl Into<String>) -> Self {
        Self {
            kind,
            seq: 0,
            stream: 1,
            received_at: Instant::now(),
            text: text.into(),
            raw_text: None,
            speaker: None,
            other_speaker: None,
            speaker_name: None,
            speaker_status: None,
            speaker_confidence: 0.0,
            t0: 0.0,
            t1: 0.0,
            speech_t0: 0.0,
            speech_t1: 0.0,
            t0_unix: 0.0,
            t1_unix: 0.0,
            char_times: Vec::new(),
            turn_index: -1,
            speaker_count: 0,
            overlapped: false,
            backchannel: false,
            correction_applied: false,
            correction_prob: 0.0,
            correction_options: None,
            rtf: 0.0,
            audio_sec: 0.0,
            wall_sec: 0.0,
            rss_bytes: 0,
            channel: 0,
            language: None,
            lost_head_sec: 0.0,
        }
    }

    /// コールバック中に有効なイベントを写す。
    ///
    /// # Safety
    /// `raw` はコールバック中の有効なイベントで、ネイティブの構造体が `sys::AsrEvent` 以上の大きさであること
    /// （[`crate::Library::load`] が照合済み）。
    pub(crate) unsafe fn copy_from(raw: &sys::AsrEvent, seq: u64, stream: u64) -> Self {
        let char_times = if raw.char_times.is_null() || raw.char_count <= 0 {
            Vec::new()
        } else {
            // SAFETY: char_times は char_count 個の double で、コールバック中は有効。
            unsafe { std::slice::from_raw_parts(raw.char_times, raw.char_count as usize) }.to_vec()
        };
        // SAFETY: 各文字列は NULL か NUL 終端で、コールバック中は有効。
        unsafe {
            Self {
                kind: EventKind::from_raw(raw.kind),
                seq,
                stream,
                received_at: Instant::now(),
                text: sys::owned(raw.text).unwrap_or_default(),
                raw_text: sys::owned(raw.raw_text),
                speaker: sys::owned(raw.spk_id).filter(|s| !s.is_empty()),
                other_speaker: sys::owned(raw.other_spk_id).filter(|s| !s.is_empty()),
                speaker_name: sys::owned(raw.speaker_name).filter(|s| !s.is_empty()),
                speaker_status: sys::owned(raw.speaker_status).filter(|s| !s.is_empty()),
                speaker_confidence: raw.speaker_confidence,
                t0: raw.t0_sec,
                t1: raw.t1_sec,
                speech_t0: raw.speech_t0_sec,
                speech_t1: raw.speech_t1_sec,
                t0_unix: raw.t0_unix,
                t1_unix: raw.t1_unix,
                char_times,
                turn_index: raw.turn_index,
                speaker_count: raw.speaker_count,
                overlapped: raw.overlapped != 0,
                backchannel: raw.backchannel != 0,
                correction_applied: raw.correction_applied != 0,
                correction_prob: raw.correction_prob,
                correction_options: sys::owned(raw.correction_options).filter(|s| !s.is_empty()),
                rtf: raw.rtf,
                audio_sec: raw.audio_sec,
                wall_sec: raw.wall_sec,
                rss_bytes: raw.rss_bytes,
                channel: raw.channel,
                language: sys::owned(raw.language).filter(|s| !s.is_empty()),
                lost_head_sec: raw.lost_head_sec,
            }
        }
    }
}
