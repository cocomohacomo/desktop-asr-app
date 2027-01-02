//! エンジン1個の薄い包み。
//!
//! [`Engine`] は生ポインタを持つので `Send` ではない。作ったスレッドでだけ使う
//! （ライブラリはエンジン呼び出しの複数スレッド同時実行を保証していない）。
//! 複数スレッドから使うときは [`crate::LiveEngine`] を通す。

use messages::tr;
use std::ffi::c_void;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::error::{AsrError, Result};
use crate::event::AsrEvent;
use crate::library::{Library, cstring};
use crate::options::{EngineOptions, PartialCadence};
use crate::sys::{self, Api};

/// イベントの受け口。コールバック（ライブラリのスレッド）から呼ばれるので、短時間で戻ること。
pub type EventSink = Box<dyn Fn(AsrEvent) + Send + Sync>;

/// コールバックの `user_data`。エンジンより長く生かす（Engine が Box で持ち、destroy の後に解放）。
struct CallbackContext {
    sink: EventSink,
    seq: AtomicU64,
    stream: Arc<AtomicU64>,
}

unsafe extern "C" fn on_event(event: *const sys::AsrEvent, user_data: *mut c_void) {
    if event.is_null() || user_data.is_null() {
        return;
    }
    // SAFETY: user_data は Engine が持つ CallbackContext で、destroy から戻るまで解放しない。
    let ctx = unsafe { &*user_data.cast::<CallbackContext>() };
    let seq = ctx.seq.fetch_add(1, Ordering::Relaxed);
    let stream = ctx.stream.load(Ordering::Acquire);
    // SAFETY: event はコールバック中有効で、大きさは読み込み時に照合済み。
    let copied = unsafe { AsrEvent::copy_from(&*event, seq, stream) };
    // panic を C 側へ伝えない（伝えるとプロセスが落ちる）。
    let _ = catch_unwind(AssertUnwindSafe(|| (ctx.sink)(copied)));
}

/// 生成時の情報。
#[derive(Debug, Clone)]
pub struct EngineInfo {
    pub create_time: Duration,
    pub init_warnings: Vec<String>,
    /// 実効設定（`asr_options_dump`）。
    pub effective_options: serde_json::Value,
}

pub struct Engine {
    api: Arc<Api>,
    raw: *mut sys::AsrEngine,
    _ctx: Box<CallbackContext>,
    info: EngineInfo,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Engine")
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

/// 呼び出しの戻り値を検査する。
macro_rules! check {
    ($self:ident, $name:literal, $rc:expr) => {{
        let rc = $rc;
        if rc < 0 {
            Err($self.error($name, rc))
        } else {
            Ok(rc)
        }
    }};
}

/// インターリーブの `samples` 個の値のフレーム数。フレームの途中で切れていれば、末尾を黙って
/// 捨てずに断る（どのチャンネルの続きか分からず、以後の時刻もずれる）。
fn interleaved_frames(samples: usize, channels: u16) -> Result<i32> {
    if channels == 0 || samples % usize::from(channels) != 0 {
        return Err(AsrError::InvalidOptions(tr!(
            "asrEngine.interleavedFrames",
            samples = samples,
            channels = channels
        )));
    }
    i32::try_from(samples / usize::from(channels))
        .map_err(|_| AsrError::InvalidOptions(tr!("asrEngine.interleavedFrames2").into()))
}

impl Engine {
    /// エンジンを作り、コールバックを登録する。`stream` は受信イベントに付けるストリーム番号。
    pub fn create(
        library: &Library,
        options: &EngineOptions,
        sink: EventSink,
        stream: Arc<AtomicU64>,
    ) -> Result<Self> {
        let api = Arc::clone(&library.api);
        let config = library.config(options);
        let text = options.to_options_string()?;
        let c_text = cstring(&text)?;
        let started = Instant::now();
        // SAFETY: config と c_text は呼び出し中有効。大きさは写しのもの。
        let raw = unsafe {
            (api.asr_engine_create_sized)(
                &raw const config,
                size_of::<sys::AsrConfig>() as i32,
                c_text.as_ptr(),
            )
        };
        let create_time = started.elapsed();
        if raw.is_null() {
            return Err(AsrError::Create(tr!("asrEngine.config", text = text)));
        }
        // SAFETY: raw は有効なエンジン。
        if unsafe { (api.asr_engine_is_ready)(raw) } == 0 {
            // SAFETY: raw は有効。エラー文字列はエンジンが持つので、破棄の前に写す。
            let message = unsafe { sys::owned((api.asr_engine_last_error)(raw)) };
            // SAFETY: 以後 raw を使わない。
            unsafe { (api.asr_engine_destroy)(raw) };
            return Err(AsrError::Create(message.unwrap_or_default()));
        }
        let ctx = Box::new(CallbackContext {
            sink,
            seq: AtomicU64::new(0),
            stream,
        });
        // SAFETY: ctx は Box で固定され、destroy の後まで Engine が持つ。
        unsafe {
            (api.asr_engine_set_callback)(
                raw,
                Some(on_event),
                std::ptr::from_ref::<CallbackContext>(&ctx)
                    .cast_mut()
                    .cast(),
            );
        }
        let init_warnings = sys::read_string(|out, len| {
            // SAFETY: raw は有効。
            unsafe { (api.asr_engine_init_warnings)(raw, out, len) }
        })
        .unwrap_or_default()
        .split(';')
        .map(str::trim)
        .filter(|w| !w.is_empty())
        .map(str::to_owned)
        .collect();
        let effective_options = library.options_dump(options).unwrap_or_default();
        Ok(Self {
            api,
            raw,
            _ctx: ctx,
            info: EngineInfo {
                create_time,
                init_warnings,
                effective_options,
            },
        })
    }

    pub fn info(&self) -> &EngineInfo {
        &self.info
    }

    fn error(&self, call: &'static str, rc: i32) -> AsrError {
        // SAFETY: raw は有効。
        let (code, message) = unsafe {
            (
                (self.api.asr_engine_last_error_code)(self.raw),
                sys::owned((self.api.asr_engine_last_error)(self.raw)),
            )
        };
        // SAFETY: 静的文字列を返す。
        let name = unsafe { sys::owned((self.api.asr_error_name)(code)) };
        AsrError::Call {
            call,
            code: if code == 0 { rc } else { code },
            name,
            message,
        }
    }

    /// 16 kHz mono の PCM を渡す。`parallel_workers=1` では確定処理の間ここで止まる。
    pub fn push(&mut self, samples: &[f32]) -> Result<()> {
        let n = i32::try_from(samples.len())
            .map_err(|_| AsrError::InvalidOptions(tr!("asrEngine.interleavedFrames2").into()))?;
        // SAFETY: samples は呼び出し中有効。
        check!(self, "asr_engine_push_pcm", unsafe {
            (self.api.asr_engine_push_pcm)(self.raw, samples.as_ptr(), n)
        })
        .map(drop)
    }

    /// 時刻のそろった多チャンネルの 16 kHz PCM（インターリーブ）を渡す。扱いはオプション `input_mode`。
    pub fn push_interleaved(&mut self, frames: &[f32], channels: u16) -> Result<()> {
        let n = interleaved_frames(frames.len(), channels)?;
        let channels_i32 = i32::from(channels);
        // SAFETY: frames は呼び出し中有効で、n * channels 個の値を持つ。
        check!(self, "asr_engine_push_pcm_interleaved", unsafe {
            (self.api.asr_engine_push_pcm_interleaved)(self.raw, frames.as_ptr(), n, channels_i32)
        })
        .map(drop)
    }

    /// バッファ中の発話を確定させる（ワーカーのキュー済み Final も待つ）。
    pub fn flush(&mut self) -> Result<()> {
        // SAFETY: raw は有効。
        check!(self, "asr_engine_flush", unsafe {
            (self.api.asr_engine_flush)(self.raw)
        })
        .map(drop)
    }

    /// キュー済み Final の出力を待つ。
    pub fn drain(&mut self) -> Result<()> {
        // SAFETY: raw は有効。
        check!(self, "asr_engine_drain", unsafe {
            (self.api.asr_engine_drain)(self.raw)
        })
        .map(drop)
    }

    /// VAD/ASR のバッファを捨てる（キュー済み Final は出し切る）。話者と時間軸は保つ。
    pub fn reset(&mut self) -> Result<()> {
        // SAFETY: raw は有効。
        check!(self, "asr_engine_reset", unsafe {
            (self.api.asr_engine_reset)(self.raw)
        })
        .map(drop)
    }

    /// 新しい会議: 渡し済みの音声・話者・時間軸（0 から）・セッションの文字起こしを捨てる。
    /// モデルは保つ。
    ///
    /// 先に [`Self::reset`] でストリームを閉じる。開いたまま話者だけ捨てると、ライブラリは
    /// 時間軸を 0 に戻さない（取り消しの直後に供給の途中の音声が 1 回届くと、開いたままになる）。
    pub fn new_session(&mut self) -> Result<()> {
        self.reset()?;
        // SAFETY: raw は有効。
        check!(self, "asr_engine_reset_diarization", unsafe {
            (self.api.asr_engine_reset_diarization)(self.raw)
        })?;
        // SAFETY: raw は有効。
        unsafe { (self.api.asr_engine_transcript_clear)(self.raw) };
        Ok(())
    }

    /// 多チャンネル入力の扱い（`mix`・`separate`・`array`・`auto`）を替える。ストリームの間
    /// （[`Self::reset`]・確定の後）だけで、途中は失敗する。
    pub fn set_input_mode(&mut self, mode: &str) -> Result<()> {
        let text = cstring(&format!("input_mode={mode}"))?;
        // SAFETY: raw と text は有効。
        check!(self, "asr_engine_set_options", unsafe {
            (self.api.asr_engine_set_options)(self.raw, text.as_ptr())
        })
        .map(drop)
    }

    /// チャンネルの間の回り込みの除去を切り替える。次のストリームから効く。0.20.0 のライブラリの一部は
    /// 途中で替えられず失敗する。
    pub fn set_crosstalk_removal(&mut self, on: bool) -> Result<()> {
        let text = cstring(&format!("channel_xtc={}", u8::from(on)))?;
        // SAFETY: raw と text は有効。
        check!(self, "asr_engine_set_options", unsafe {
            (self.api.asr_engine_set_options)(self.raw, text.as_ptr())
        })
        .map(drop)
    }

    /// 先頭 `channels` チャンネルの話者を声で調べない（話者 = チャンネル）。次のストリームから効く。
    /// 話者を声で決める設定（`channel_diarization`）のときだけ意味がある。古いライブラリは失敗する。
    pub fn set_fixed_speakers(&mut self, channels: u32) -> Result<()> {
        let text = cstring(&format!("channel_fixed_speakers={channels}"))?;
        // SAFETY: raw と text は有効。
        check!(self, "asr_engine_set_options", unsafe {
            (self.api.asr_engine_set_options)(self.raw, text.as_ptr())
        })
        .map(drop)
    }

    pub fn set_partials(&mut self, cadence: &PartialCadence) -> Result<()> {
        let text = cstring(&cadence.to_options_string())?;
        // SAFETY: raw と text は有効。
        check!(self, "asr_engine_set_options", unsafe {
            (self.api.asr_engine_set_options)(self.raw, text.as_ptr())
        })
        .map(drop)
    }

    /// ホットワードを置き換える（1行1語。`語:スコア` 可）。受理された語数を返す。
    pub fn set_hotwords(&mut self, terms: &[String]) -> Result<usize> {
        let text = cstring(&terms.join("\n"))?;
        // SAFETY: raw と text は有効。
        check!(self, "asr_engine_set_hotwords", unsafe {
            (self.api.asr_engine_set_hotwords)(self.raw, text.as_ptr())
        })
        .map(|n| n as usize)
    }

    /// ユーザーが直した Final をライブラリへ返す。`learn` なら直した語をホットワードに加える。
    /// 加わった語を返す。ライブラリ側の文字時刻は失われるので、文字時刻の正本はアプリ側に置く。
    pub fn edit_final(&mut self, t0: f64, t1: f64, text: &str, learn: bool) -> Result<Vec<String>> {
        let text = cstring(text)?;
        let mut added = vec![0u8; 4096];
        // SAFETY: raw・text・added は有効。
        check!(self, "asr_engine_edit_final", unsafe {
            (self.api.asr_engine_edit_final)(
                self.raw,
                t0,
                t1,
                text.as_ptr(),
                i32::from(learn),
                added.as_mut_ptr().cast(),
                added.len() as i32,
            )
        })?;
        let end = added.iter().position(|b| *b == 0).unwrap_or(0);
        Ok(serde_json::from_slice(&added[..end]).unwrap_or_default())
    }

    pub fn rename_speaker(&mut self, speaker: &str, name: &str) -> Result<()> {
        let (speaker, name) = (cstring(speaker)?, cstring(name)?);
        // SAFETY: raw と文字列は有効。
        check!(self, "asr_engine_rename_speaker", unsafe {
            (self.api.asr_engine_rename_speaker)(self.raw, speaker.as_ptr(), name.as_ptr())
        })
        .map(drop)
    }

    fn json(
        &self,
        call: &'static str,
        f: impl Fn(*mut std::ffi::c_char, i32) -> i32,
    ) -> Result<serde_json::Value> {
        let text = sys::read_string(f).ok_or_else(|| self.error(call, -1))?;
        Ok(serde_json::from_str(&text).unwrap_or(serde_json::Value::String(text)))
    }

    pub fn stats(&self) -> Result<serde_json::Value> {
        // SAFETY: raw は有効。
        self.json("asr_engine_stats_json", |o, l| unsafe {
            (self.api.asr_engine_stats_json)(self.raw, o, l)
        })
    }

    pub fn hotwords(&self) -> Result<serde_json::Value> {
        // SAFETY: raw は有効。
        self.json("asr_engine_hotwords_json", |o, l| unsafe {
            (self.api.asr_engine_hotwords_json)(self.raw, o, l)
        })
    }

    pub fn speakers(&self) -> Result<serde_json::Value> {
        // SAFETY: raw は有効。
        self.json("asr_engine_speakers_json", |o, l| unsafe {
            (self.api.asr_engine_speakers_json)(self.raw, o, l)
        })
    }

    /// セッションの文字起こし（`json` / `srt` / `vtt` / `txt`）。
    pub fn export(&mut self, format: &str) -> Result<String> {
        let f = cstring(format)?;
        let raw = self.raw;
        let api = Arc::clone(&self.api);
        // SAFETY: raw と f は有効。
        sys::read_string(|o, l| unsafe { (api.asr_engine_export)(raw, f.as_ptr(), o, l) })
            .ok_or_else(|| self.error("asr_engine_export", -1))
    }

    /// ワーカーに積まれた未処理の音声（秒）。供給のバックプレッシャーの指標。
    pub fn pending_sec(&mut self) -> f64 {
        // SAFETY: raw は有効。
        unsafe { (self.api.asr_engine_pending_sec)(self.raw) }
    }

    pub fn rtf(&self) -> f64 {
        // SAFETY: raw は有効。
        unsafe { (self.api.asr_engine_rtf)(self.raw) }
    }

    /// 声紋ストアを今すぐ読み直す（管理画面・別プログラムの変更を反映）。
    /// エンジンは `reset` / 新しい会議のときにも自分で読み直す。
    /// 話者分離・声紋識別が無効なら失敗する。
    pub fn voiceprint_reload(&mut self) -> Result<()> {
        // SAFETY: raw は有効。
        check!(self, "asr_engine_voiceprint_reload", unsafe {
            (self.api.asr_engine_voiceprint_reload)(self.raw)
        })
        .map(drop)
    }

    /// 声紋を設定パックに書き出す。パスフレーズで封印するので、別の PC でも同じパスフレーズで
    /// 読める（声紋ストアの鍵には結び付かない）。登録が無い・ストアを開けないなら失敗する。
    pub fn export_voiceprints(&mut self, path: &Path, passphrase: &str) -> Result<()> {
        let p = cstring(&path.to_string_lossy())?;
        let pass = cstring(passphrase)?;
        // SAFETY: raw と文字列は有効。
        check!(self, "asr_engine_export_settings_ex", unsafe {
            (self.api.asr_engine_export_settings_ex)(
                self.raw,
                p.as_ptr(),
                sys::SETTINGS_VOICEPRINTS | sys::STORE_SEAL,
                pass.as_ptr(),
            )
        })
        .map(drop)
    }

    /// 設定パックの声紋を取り込み、エンジンの声紋ストアへ暗号化して保存する（置き換え）。
    pub fn import_voiceprints(&mut self, path: &Path, passphrase: &str) -> Result<()> {
        let p = cstring(&path.to_string_lossy())?;
        let pass = cstring(passphrase)?;
        // SAFETY: raw と文字列は有効。
        check!(self, "asr_engine_import_settings_ex", unsafe {
            (self.api.asr_engine_import_settings_ex)(
                self.raw,
                p.as_ptr(),
                sys::SETTINGS_VOICEPRINTS,
                pass.as_ptr(),
            )
        })
        .map(drop)
    }

    /// エンジンが読んでいる声紋の一覧（`[{id,name,samples,seconds,status}]`）。
    pub fn voiceprint_profiles(&self) -> Result<serde_json::Value> {
        // SAFETY: raw は有効。
        self.json("asr_engine_voiceprint_profiles", |o, l| unsafe {
            (self.api.asr_engine_voiceprint_profiles)(self.raw, o, l)
        })
    }

    pub fn voiceprint_available(&self) -> bool {
        // SAFETY: raw は有効。
        unsafe { (self.api.asr_engine_voiceprint_available)(self.raw) != 0 }
    }
}

impl Drop for Engine {
    /// キュー済みの Final を出し切ってから戻る（即時中断はない）。戻った後にコールバックは来ない。
    fn drop(&mut self) {
        // SAFETY: raw は有効で、以後使わない。ctx はこの後に解放される。
        unsafe { (self.api.asr_engine_destroy)(self.raw) };
    }
}

#[cfg(test)]
mod interleaved_tests {
    use super::*;

    #[test]
    fn partial_frames_and_zero_channels_are_refused() {
        assert_eq!(interleaved_frames(6, 1).unwrap(), 6);
        assert_eq!(interleaved_frames(6, 2).unwrap(), 3);
        assert_eq!(interleaved_frames(0, 8).unwrap(), 0);
        for (samples, channels) in [(5, 2), (7, 8), (4, 0), (0, 0)] {
            assert!(
                matches!(
                    interleaved_frames(samples, channels),
                    Err(AsrError::InvalidOptions(_))
                ),
                "{samples}/{channels}"
            );
        }
    }
}
