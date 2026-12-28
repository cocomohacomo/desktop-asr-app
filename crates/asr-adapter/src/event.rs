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

/// マイクの話者の話者 ID。[`crate::LiveEngine::set_next_meeting`] のセッションで、マイクのチャンネルに付く。
pub const MICROPHONE_SPEAKER: &str = "microphone";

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

    /// セッション軸の時刻を `seconds` だけ後ろへずらす（音声の途中から認識を始めたとき、
    /// 音声全体の時間軸へ直す）。`lost_head_sec` や処理時間は長さなので変えない。
    pub(crate) fn shift(&mut self, seconds: f64) {
        for time in [
            &mut self.t0,
            &mut self.t1,
            &mut self.speech_t0,
            &mut self.speech_t1,
        ]
        .into_iter()
        .chain(&mut self.char_times)
        {
            *time += seconds;
        }
    }

    /// コールバック中に有効なイベントを写す。
    ///
    /// ネイティブの値は信用しない（GPT-FFI-001）: 文字ごとの時刻は NULL・0 以下・
    /// [`MAX_EVENT_CHARS`] を超える数なら持たない（本文は残す。時刻は発話単位に落ちる）。
    /// 文字列は [`sys::MAX_NATIVE_TEXT_BYTES`] までしか読まない。
    ///
    /// # Safety
    /// `raw` はコールバック中の有効なイベントで、ネイティブの構造体が `sys::AsrEvent` 以上の大きさであること
    /// （[`crate::Library::load`] が照合済み）。
    pub(crate) unsafe fn copy_from(raw: &sys::AsrEvent, seq: u64, stream: u64) -> Self {
        let char_times = match char_times_len(raw.char_times.is_null(), raw.char_count) {
            // SAFETY: char_times は NULL でなく、char_count（検証済み）個の double で、コールバック中は有効。
            Some(len) => unsafe { std::slice::from_raw_parts(raw.char_times, len) }.to_vec(),
            None => Vec::new(),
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

/// 1 イベントの文字ごとの時刻の上限（GPT-FFI-001）。発話 1 つの文字数より十分大きい。
pub const MAX_EVENT_CHARS: usize = 256 * 1024;

/// 文字ごとの時刻として読める数。NULL・0 以下・上限超えは `None`（読まない）。
fn char_times_len(is_null: bool, count: i32) -> Option<usize> {
    let len = usize::try_from(count).ok().filter(|&n| n > 0)?;
    (!is_null && len <= MAX_EVENT_CHARS).then_some(len)
}

#[cfg(test)]
mod ffi_validation_tests {
    use super::*;

    #[test]
    fn char_times_count_is_validated_before_building_a_slice() {
        assert_eq!(char_times_len(false, 3), Some(3));
        assert_eq!(char_times_len(true, 3), None, "NULL で数だけある");
        assert_eq!(char_times_len(false, 0), None);
        assert_eq!(char_times_len(false, -1), None);
        assert_eq!(char_times_len(false, i32::MIN), None);
        let max = i32::try_from(MAX_EVENT_CHARS).unwrap();
        assert_eq!(char_times_len(false, max), Some(MAX_EVENT_CHARS));
        assert_eq!(char_times_len(false, max + 1), None);
        assert_eq!(char_times_len(false, i32::MAX), None);
    }

    #[test]
    fn native_text_is_read_up_to_nul_or_the_bound() {
        let text = b"abc\0def\0";
        // SAFETY: NUL 終端のバイト列。
        let got = unsafe { sys::owned_bounded(text.as_ptr().cast(), 100) };
        assert_eq!(got.as_deref(), Some("abc"));
        // 終端の無い領域でも上限までしか読まない。
        let unterminated = [b'x'; 8];
        // SAFETY: 8 バイト読める領域で、上限 8。
        let got = unsafe { sys::owned_bounded(unterminated.as_ptr().cast(), 8) };
        assert_eq!(got.as_deref(), Some("xxxxxxxx"));
        // 上限で切れた UTF-8 は置き換える。
        let kana = "あい\0".as_bytes();
        // SAFETY: NUL 終端。上限 4 は「い」の途中。
        let got = unsafe { sys::owned_bounded(kana.as_ptr().cast(), 4) };
        assert_eq!(got.as_deref(), Some("あ\u{fffd}"));
        // SAFETY: NULL。
        assert!(unsafe { sys::owned_bounded(std::ptr::null(), 8) }.is_none());
    }
}
