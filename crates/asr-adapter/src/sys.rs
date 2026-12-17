//! `asr_c_api.h`（0.20.0）の写し。ライブラリは実行時に読み込む。
//!
//! 構造体の大きさは読み込み時に `asr_event_struct_size` / `asr_config_struct_size` と照合する。
//! ライブラリは構造体の欄を末尾にだけ足すので、ネイティブの `AsrEvent` がこの写しより
//! 大きい（新しい）ライブラリでも、写しの範囲は読める。小さい（古い）ライブラリは拒否する。
//!
//! 製品コードはこのモジュールを直接使わず、[`crate::Library`] と [`crate::LiveEngine`] を使う。
//! 試作・計測ツールのために公開している。

use std::ffi::{c_char, c_int, c_void};
use std::path::Path;

use libloading::Library;

/// ライブラリを開く。Windows では、依存する DLL（ONNX Runtime など）をライブラリと同じフォルダから
/// 先に探す（実行ファイルの隣でない `asr/` からも読める。System32 の古い `onnxruntime.dll` を拾わない）。
fn open_library(path: &Path) -> Result<Library, libloading::Error> {
    #[cfg(windows)]
    {
        use libloading::os::windows::{
            LOAD_LIBRARY_SEARCH_DEFAULT_DIRS, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR,
        };
        // 絶対パスでないと DLL_LOAD_DIR は使えない。
        let path = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
        // SAFETY: 信頼できる配布物のライブラリを読む（初期化処理が走る）。
        unsafe {
            libloading::os::windows::Library::load_with_flags(
                path,
                LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_DEFAULT_DIRS,
            )
        }
        .map(Library::from)
    }
    #[cfg(not(windows))]
    {
        // SAFETY: 信頼できる配布物のライブラリを読む（初期化処理が走る）。
        unsafe { Library::new(path) }
    }
}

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
    // Input integrity: 発話の先頭でエンジンが持てなかった秒数（通常 0）
    pub lost_head_sec: f64,
}

#[derive(Debug)]
pub enum AsrEngine {}

/// エンジン無しの声紋ストア（`asr_voiceprint_db_*`）。
#[derive(Debug)]
pub enum AsrVoiceprintDb {}

// エラーコード（`AsrErrorCode`）。未知の負の値は `ERR_FAILED` と同じに扱う。
pub const ERR_FAILED: i32 = -1;
pub const ERR_INVALID_ARGUMENT: i32 = -2;
pub const ERR_NOT_READY: i32 = -3;
/// 今はできない（コールバックの中、または声紋ストアのロックを他が 10 秒以上持っている）。
pub const ERR_BUSY: i32 = -4;
pub const ERR_NOT_FOUND: i32 = -5;
pub const ERR_IO: i32 = -6;
pub const ERR_FORMAT: i32 = -7;
pub const ERR_UNSUPPORTED: i32 = -8;
pub const ERR_CRYPTO_UNAVAILABLE: i32 = -9;
pub const ERR_PASSPHRASE_REQUIRED: i32 = -10;
pub const ERR_ACCESS_DENIED: i32 = -11;
pub const ERR_INTERNAL: i32 = -12;

/// 設定パックの項目（`asr_engine_export_settings_ex` の flags）: 声紋。
pub const SETTINGS_VOICEPRINTS: i32 = 32;
/// 声紋が無くても封印する。
pub const STORE_SEAL: i32 = 1 << 17;

pub type EventCallback = unsafe extern "C" fn(event: *const AsrEvent, user_data: *mut c_void);

/// 文字列ポインタをアプリ所有の文字列へ写す（NULL は `None`）。
///
/// # Safety
/// `ptr` は NULL か、NUL 終端の有効な文字列であること。
pub unsafe fn owned(ptr: *const c_char) -> Option<String> {
    // SAFETY: 呼び出し側の約束をそのまま渡す。
    unsafe { owned_bounded(ptr, MAX_NATIVE_TEXT_BYTES) }
}

/// ネイティブから受け取る文字列 1 つの上限（GPT-FFI-001）。これを超える分は読まずに切る。
pub const MAX_NATIVE_TEXT_BYTES: usize = 1024 * 1024;

/// NUL か `max` バイトまでを写す（UTF-8 でない部分は置き換え、途中で切れた文字も置き換え）。
/// 終端が無い・壊れた長さでも `max` を超えて読まない。
///
/// # Safety
/// `ptr` は NULL か、NUL 終端の文字列（または少なくとも `max` バイト読める領域）。
pub unsafe fn owned_bounded(ptr: *const c_char, max: usize) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let mut len = 0;
    // SAFETY: 呼び出し側の約束。NUL の手前か max までしか読まない。
    while len < max && unsafe { *ptr.add(len) } != 0 {
        len += 1;
    }
    // SAFETY: 上で読めた len バイト。
    let bytes = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len) };
    Some(String::from_utf8_lossy(bytes).into_owned())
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
                let lib = open_library(path).map_err(|e| format!("{}: {e}", path.display()))?;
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
    asr_engine_push_pcm_interleaved: fn(*mut AsrEngine, *const f32, i32, i32) -> c_int;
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
    asr_file_seal: fn(*const c_char, *const c_char, *const c_void, i64, *const c_char, *mut c_char, i32) -> c_int;
    asr_file_unseal: fn(*const c_char, *const c_char, *const c_char, *mut *mut c_void, *mut i64, *mut c_char, i32) -> c_int;
    asr_optimize_model: fn(*const c_char, *const c_char, *mut c_char, i32) -> c_int;
    asr_engine_set_options: fn(*mut AsrEngine, *const c_char) -> c_int;
    asr_engine_reset_diarization: fn(*mut AsrEngine) -> c_int;
    asr_engine_transcript_clear: fn(*mut AsrEngine);
    asr_engine_voiceprint_reload: fn(*mut AsrEngine) -> c_int;
    asr_engine_export_settings_ex: fn(*mut AsrEngine, *const c_char, i32, *const c_char) -> c_int;
    asr_engine_import_settings_ex: fn(*mut AsrEngine, *const c_char, i32, *const c_char) -> c_int;
    asr_engine_voiceprint_profiles: fn(*const AsrEngine, *mut c_char, i32) -> c_int;
    asr_voiceprint_db_open: fn(*const c_char) -> *mut AsrVoiceprintDb;
    asr_voiceprint_db_close: fn(*mut AsrVoiceprintDb);
    asr_voiceprint_db_last_error: fn(*const AsrVoiceprintDb) -> *const c_char;
    asr_voiceprint_db_status: fn(*mut AsrVoiceprintDb) -> c_int;
    asr_voiceprint_db_path: fn(*const AsrVoiceprintDb, *mut c_char, i32) -> c_int;
    asr_voiceprint_db_reload: fn(*mut AsrVoiceprintDb) -> c_int;
    asr_voiceprint_db_list: fn(*mut AsrVoiceprintDb, *mut c_char, i32) -> c_int;
    asr_voiceprint_db_get: fn(*mut AsrVoiceprintDb, *const c_char, *mut c_char, i32) -> c_int;
    asr_voiceprint_db_enroll: fn(*mut AsrVoiceprintDb, *const f32, i64, i32, *const c_char, *const c_char) -> c_int;
    asr_voiceprint_db_enroll_file: fn(*mut AsrVoiceprintDb, *const c_char, *const c_char, *const c_char) -> c_int;
    asr_voiceprint_db_delete: fn(*mut AsrVoiceprintDb, *const c_char) -> c_int;
    asr_voiceprint_db_remove_sample: fn(*mut AsrVoiceprintDb, *const c_char, *const c_char) -> c_int;
    asr_voiceprint_db_rename: fn(*mut AsrVoiceprintDb, *const c_char, *const c_char) -> c_int;
    asr_voiceprint_db_set_active: fn(*mut AsrVoiceprintDb, *const c_char, i32) -> c_int;
}

/// 長さを返す関数（`out == NULL` で必要な長さが分かる形）から文字列を得る。
pub fn read_string(call: impl FnMut(*mut c_char, i32) -> c_int) -> Option<String> {
    read_string_rc(call).ok()
}

/// [`read_string`] と同じ。失敗したら負の戻り値（`AsrErrorCode`）を返す。
pub fn read_string_rc(mut call: impl FnMut(*mut c_char, i32) -> c_int) -> Result<String, c_int> {
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let len = call(buffer.as_mut_ptr().cast(), buffer.len() as i32);
        if len < 0 {
            return Err(len);
        }
        let len = len as usize;
        if len < buffer.len() {
            buffer.truncate(len);
            return Ok(String::from_utf8_lossy(&buffer).into_owned());
        }
        buffer.resize(len + 1, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::{AsrConfig, AsrEvent};

    /// 64ビット環境で、0.20.0（`lost_head_sec` を足した後）の実ライブラリが返す大きさと一致すること。
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn struct_sizes_match_header_with_lost_head_sec() {
        assert_eq!(size_of::<AsrEvent>(), 256);
        assert_eq!(size_of::<AsrConfig>(), 96);
    }

    /// ABI-001: 欄の位置と整列がヘッダー（0.20.0, `asr_c_api.h`）を C コンパイラで測った値と一致する。
    /// 大きさだけが合って途中の欄がずれる変更（型の入れ替え・並べ替え）を見つける。
    #[test]
    #[cfg(target_pointer_width = "64")]
    fn field_offsets_and_alignment_match_the_c_header() {
        use std::mem::{align_of, offset_of};
        assert_eq!(align_of::<AsrEvent>(), 8);
        assert_eq!(align_of::<AsrConfig>(), 8);
        let config = [
            (offset_of!(AsrConfig, model_dir), 0),
            (offset_of!(AsrConfig, openvino_config), 56),
            (offset_of!(AsrConfig, sample_rate), 64),
            (offset_of!(AsrConfig, polish_level), 80),
            (offset_of!(AsrConfig, max_speech_sec), 84),
            (offset_of!(AsrConfig, rtf_warn_threshold), 88),
            (offset_of!(AsrConfig, debug), 92),
        ];
        let event = [
            (offset_of!(AsrEvent, kind), 0),
            (offset_of!(AsrEvent, text), 8),
            (offset_of!(AsrEvent, t0_sec), 24),
            (offset_of!(AsrEvent, rss_bytes), 64),
            (offset_of!(AsrEvent, speaker_count), 88),
            (offset_of!(AsrEvent, speech_t0_sec), 96),
            (offset_of!(AsrEvent, raw_text), 120),
            (offset_of!(AsrEvent, char_times), 136),
            (offset_of!(AsrEvent, char_count), 144),
            (offset_of!(AsrEvent, speaker_confidence), 176),
            (offset_of!(AsrEvent, t0_unix), 192),
            (offset_of!(AsrEvent, correction_prob), 216),
            (offset_of!(AsrEvent, channel), 232),
            (offset_of!(AsrEvent, language), 240),
            (offset_of!(AsrEvent, lost_head_sec), 248),
        ];
        for (i, (actual, expected)) in config.iter().chain(&event).enumerate() {
            assert_eq!(actual, expected, "{i} 番目の欄");
        }
    }
}
