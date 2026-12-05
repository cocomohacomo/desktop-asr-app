//! `asr_c_api.h`（0.20.0）の写し。ライブラリは実行時に読み込む。
//!
//! 構造体の大きさは読み込み時に `asr_event_struct_size` / `asr_config_struct_size` と照合する。
//! ライブラリは構造体の欄を末尾にだけ足すので、ネイティブの `AsrEvent` がこの写しより
//! 大きい（新しい）ライブラリでも、写しの範囲は読める。小さい（古い）ライブラリは拒否する。
//!
//! 製品コードはこのモジュールを直接使わず、[`crate::Library`] と [`crate::LiveEngine`] を使う。
//! 試作・計測ツールのために公開している。

use std::ffi::{CStr, c_char, c_int, c_void};
use std::path::Path;

use libloading::Library;

pub const HEADER_VERSION: &str = "0.20.0";

pub const EVENT_PARTIAL: i32 = 1;
pub const EVENT_FINAL: i32 = 2;
pub const EVENT_SPEAKER: i32 = 3;
pub const EVENT_METRICS: i32 = 5;
pub const EVENT_ERROR: i32 = 6;
pub const EVENT_TURN: i32 = 7;
pub const EVENT_OVERLAP: i32 = 8;
pub const EVENT_RELABEL: i32 = 9;
pub const EVENT_LLM_CONTEXT: i32 = 10;
pub const EVENT_CORRECTION: i32 = 11;
pub const EVENT_NORMALIZED: i32 = 12;

pub fn event_type_name(kind: i32) -> &'static str {
    match kind {
        EVENT_PARTIAL => "PARTIAL",
        EVENT_FINAL => "FINAL",
        EVENT_SPEAKER => "SPEAKER",
        4 => "POLISHED",
        EVENT_METRICS => "METRICS",
        EVENT_ERROR => "ERROR",
        EVENT_TURN => "TURN",
        EVENT_OVERLAP => "OVERLAP",
        EVENT_RELABEL => "RELABEL",
        EVENT_LLM_CONTEXT => "LLM_CONTEXT",
        EVENT_CORRECTION => "CORRECTION",
        EVENT_NORMALIZED => "NORMALIZED",
        _ => "UNKNOWN",
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct AsrConfig {
    pub model_dir: *const c_char,
    pub vad_model_path: *const c_char,
    pub tokens_path: *const c_char,
    pub encoder_path: *const c_char,
    pub decoder_path: *const c_char,
    pub joiner_path: *const c_char,
    pub provider: *const c_char,
    pub openvino_config: *const c_char,
    pub sample_rate: i32,
    pub num_threads_asr: i32,
    pub enable_diarization: i32,
    pub max_speakers: i32,
    pub polish_level: c_int,
    pub max_speech_sec: f32,
    pub rtf_warn_threshold: f32,
    pub debug: i32,
}

#[repr(C)]
#[derive(Debug)]
pub struct AsrEvent {
    pub kind: c_int,
    pub text: *const c_char,
    pub spk_id: *const c_char,
    pub t0_sec: f64,
    pub t1_sec: f64,
    pub rtf: f64,
    pub audio_sec: f64,
    pub wall_sec: f64,
    pub rss_bytes: i64,
    pub provider_used: *const c_char,
    pub fell_back_to_cpu: i32,
    pub turn_index: i32,
    pub speaker_count: i32,
    // Phase 14
    pub speech_t0_sec: f64,
    pub speech_t1_sec: f64,
    pub overlapped: i32,
    pub backchannel: i32,
    pub raw_text: *const c_char,
    pub other_spk_id: *const c_char,
    // Phase 19
    pub char_times: *const f64,
    pub char_count: i32,
    // Voiceprint
    pub speaker_status: *const c_char,
    pub speaker_assignment: *const c_char,
    pub speaker_name: *const c_char,
    pub speaker_confidence: f64,
    pub speaker_candidates: *const c_char,
    // Unique timestamps
    pub t0_unix: f64,
    pub t1_unix: f64,
    // Context correction
    pub correction_applied: i32,
    pub correction_prob: f64,
    pub correction_options: *const c_char,
    // Multichannel
    pub channel: i32,
    // Language profiles
    pub language: *const c_char,
}

#[derive(Debug)]
pub enum AsrEngine {}

pub type EventCallback = unsafe extern "C" fn(event: *const AsrEvent, user_data: *mut c_void);

/// 文字列ポインタをアプリ所有の文字列へ写す（NULL は `None`）。
///
/// # Safety
/// `ptr` は NULL か、NUL 終端の有効な文字列であること。
pub unsafe fn owned(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        None
    } else {
        Some(
            // SAFETY: 呼び出し側の約束（NULL でない NUL 終端文字列）。
            unsafe { CStr::from_ptr(ptr) }
                .to_string_lossy()
                .into_owned(),
        )
    }
}

macro_rules! api {
    ($( $name:ident : fn($($arg:ty),*) $(-> $ret:ty)? ; )*) => {
        /// 読み込んだライブラリと関数表。
        pub struct Api {
            _lib: Library,
            $( pub $name: unsafe extern "C" fn($($arg),*) $(-> $ret)?, )*
        }

        impl std::fmt::Debug for Api {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct("Api").finish_non_exhaustive()
            }
        }

        impl Api {
            /// ライブラリを読み込み、使う関数をすべて解決する。足りない関数があれば失敗する。
            pub fn load(path: &Path) -> Result<Self, String> {
                // SAFETY: 信頼できる配布物のライブラリを読む（初期化処理が走る）。
                let lib = unsafe { Library::new(path) }.map_err(|e| format!("{}: {e}", path.display()))?;
                $(
                    // SAFETY: 型はヘッダーの宣言を写したもの。
                    let $name = unsafe {
                        *lib.get::<unsafe extern "C" fn($($arg),*) $(-> $ret)?>(concat!(stringify!($name), "\0").as_bytes())
                            .map_err(|e| format!("{}: {e}", stringify!($name)))?
                    };
                )*
                Ok(Self { _lib: lib, $($name,)* })
            }
        }
    };
}

api! {
    asr_version: fn() -> *const c_char;
    asr_event_struct_size: fn() -> i32;
    asr_config_struct_size: fn() -> i32;
    asr_config_init_sized: fn(*mut AsrConfig, i32) -> i32;
    asr_engine_create_sized: fn(*const AsrConfig, i32, *const c_char) -> *mut AsrEngine;
    asr_options_dump: fn(*const AsrConfig, *const c_char, *mut c_char, i32) -> c_int;
    asr_bundle_check: fn(*const c_char, *mut c_char, i32) -> c_int;
    asr_engine_destroy: fn(*mut AsrEngine);
    asr_engine_is_ready: fn(*const AsrEngine) -> c_int;
    asr_engine_init_warnings: fn(*const AsrEngine, *mut c_char, i32) -> c_int;
    asr_engine_last_error: fn(*const AsrEngine) -> *const c_char;
    asr_engine_last_error_code: fn(*const AsrEngine) -> i32;
    asr_error_name: fn(i32) -> *const c_char;
    asr_engine_set_callback: fn(*mut AsrEngine, Option<EventCallback>, *mut c_void);
    asr_engine_push_pcm: fn(*mut AsrEngine, *const f32, i32) -> c_int;
    asr_engine_flush: fn(*mut AsrEngine) -> c_int;
    asr_engine_drain: fn(*mut AsrEngine) -> c_int;
    asr_engine_reset: fn(*mut AsrEngine) -> c_int;
    asr_engine_pending_sec: fn(*mut AsrEngine) -> f64;
    asr_engine_rtf: fn(*const AsrEngine) -> f64;
    asr_engine_stats_json: fn(*const AsrEngine, *mut c_char, i32) -> c_int;
    asr_engine_export: fn(*mut AsrEngine, *const c_char, *mut c_char, i32) -> c_int;
    asr_engine_set_hotwords: fn(*mut AsrEngine, *const c_char) -> c_int;
    asr_engine_hotwords_json: fn(*const AsrEngine, *mut c_char, i32) -> c_int;
    asr_engine_edit_final: fn(*mut AsrEngine, f64, f64, *const c_char, i32, *mut c_char, i32) -> c_int;
    asr_engine_speakers_json: fn(*const AsrEngine, *mut c_char, i32) -> c_int;
    asr_engine_rename_speaker: fn(*mut AsrEngine, *const c_char, *const c_char) -> c_int;
    asr_engine_voiceprint_available: fn(*const AsrEngine) -> c_int;
    asr_diarization_available: fn() -> c_int;
    asr_seal_available: fn() -> c_int;
    asr_audio_decode_file: fn(*const c_char, *mut *mut f32, *mut i64, *mut i32, *mut i32, *mut c_char, i32, *mut c_char, i32) -> c_int;
    asr_buffer_free: fn(*mut c_void);
    asr_optimize_model: fn(*const c_char, *const c_char, *mut c_char, i32) -> c_int;
    asr_engine_set_options: fn(*mut AsrEngine, *const c_char) -> c_int;
    asr_engine_reset_diarization: fn(*mut AsrEngine) -> c_int;
    asr_engine_transcript_clear: fn(*mut AsrEngine);
}

/// 長さを返す関数（`out == NULL` で必要な長さが分かる形）から文字列を得る。
pub fn read_string(mut call: impl FnMut(*mut c_char, i32) -> c_int) -> Option<String> {
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let len = call(buffer.as_mut_ptr().cast(), buffer.len() as i32);
        if len < 0 {
            return None;
        }
        let len = len as usize;
        if len < buffer.len() {
            buffer.truncate(len);
            return Some(String::from_utf8_lossy(&buffer).into_owned());
        }
        buffer.resize(len + 1, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::{AsrConfig, AsrEvent};

    /// 64ビット環境で、0.20.0 の実ライブラリが返した大きさと一致すること（P0-01で確認した値）。
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn struct_sizes_match_library_0_20_0() {
        assert_eq!(size_of::<AsrEvent>(), 248);
        assert_eq!(size_of::<AsrConfig>(), 96);
    }
}
