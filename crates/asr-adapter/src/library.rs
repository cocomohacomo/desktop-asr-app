//! ライブラリの読み込みと、エンジンを使わない関数。

use messages::tr;
use std::ffi::{CStr, CString, c_char, c_void};
use std::path::Path;
use std::ptr;
use std::sync::Arc;

use crate::error::{AsrError, Result};
use crate::options::EngineOptions;
use crate::sys::{self, Api};

/// 読み込んだライブラリの情報。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryInfo {
    pub version: String,
    pub event_struct_size: usize,
    pub config_struct_size: usize,
    pub diarization_available: bool,
    pub seal_available: bool,
}

/// 読み込んだ ASR ライブラリ。複製して共有できる（関数表を共有する）。
#[derive(Clone)]
pub struct Library {
    pub(crate) api: Arc<Api>,
    info: LibraryInfo,
}

impl std::fmt::Debug for Library {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Library")
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

/// ライブラリが確保した音声バッファ。複製せずにそのまま読み、破棄で `asr_buffer_free` する。
pub struct NativeSamples {
    api: Arc<Api>,
    ptr: *mut f32,
    len: usize,
}

// SAFETY: バッファは誰とも共有しない（このハンドルだけが持ち、解放も1回）。
unsafe impl Send for NativeSamples {}
// SAFETY: 読み取りしか許さない。
unsafe impl Sync for NativeSamples {}

impl std::ops::Deref for NativeSamples {
    type Target = [f32];

    fn deref(&self) -> &[f32] {
        if self.len == 0 {
            &[]
        } else {
            // SAFETY: ライブラリが確保した len 個の float で、解放するまで有効。
            unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
        }
    }
}

impl std::fmt::Debug for NativeSamples {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NativeSamples")
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}

impl Drop for NativeSamples {
    fn drop(&mut self) {
        if !self.ptr.is_null() {
            // SAFETY: decode が確保したバッファを1回だけ解放する。
            unsafe { (self.api.asr_buffer_free)(self.ptr.cast()) };
        }
    }
}

/// 16 kHz に限らない、ファイルから読んだ音声（インターリーブ）。
///
/// ライブラリがデコードしたバッファをそのまま持つ（ライブラリ側も複製せずに渡すので、
/// 音声 1 本分のメモリで済む）。
#[derive(Debug)]
pub struct DecodedAudio {
    pub samples: NativeSamples,
    pub channels: usize,
    pub sample_rate: u32,
    pub format: String,
}

impl DecodedAudio {
    /// フレーム数。
    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1)
    }

    /// チャンネルを平均した mono（mono ならそのまま写す）。
    pub fn to_mono(&self) -> Vec<f32> {
        if self.channels <= 1 {
            return self.samples.to_vec();
        }
        self.samples
            .chunks(self.channels)
            .map(|frame| frame.iter().sum::<f32>() / self.channels as f32)
            .collect()
    }
}

/// 版の照合（ABI-001）。同じ major で、写しを作ったヘッダーの版以降であること。
/// 0.x でも、構造体の欄は末尾にだけ足される約束なので、新しい minor は受け付ける。
fn check_version(version: &str) -> Result<()> {
    fn parse(text: &str) -> Option<(u64, u64, u64)> {
        let core = text.split(['-', '+', ' ']).next()?;
        let mut parts = core.split('.').map(|p| p.parse::<u64>().ok());
        let parsed = (parts.next()??, parts.next()??, parts.next()??);
        parts.next().is_none().then_some(parsed)
    }
    let expected = parse(sys::HEADER_VERSION).expect("HEADER_VERSION は x.y.z");
    let Some(actual) = parse(version) else {
        return Err(AsrError::Incompatible(tr!(
            "asrLibrary.parse",
            version = format_args!("{:?}", version),
            header_version = sys::HEADER_VERSION
        )));
    };
    if actual.0 != expected.0 || actual < expected {
        return Err(AsrError::Incompatible(tr!(
            "asrLibrary.parse2",
            version = version,
            header_version = sys::HEADER_VERSION,
            expected = expected.0
        )));
    }
    Ok(())
}

pub(crate) fn cstring(text: &str) -> Result<CString> {
    CString::new(text).map_err(|_| AsrError::InvalidOptions(tr!("asrLibrary.cstring", text = text)))
}

fn c_buffer_text(buffer: &[u8]) -> String {
    let end = buffer.iter().position(|b| *b == 0).unwrap_or(buffer.len());
    String::from_utf8_lossy(&buffer[..end]).into_owned()
}

impl Library {
    /// ライブラリを読み込み、版と構造体の大きさを照合する。
    pub fn load(path: &Path) -> Result<Self> {
        let api = Api::load(path).map_err(AsrError::Load)?;
        // SAFETY: 引数なしの問い合わせ関数。文字列は静的。
        let (version, event_size, config_size, diarization, seal) = unsafe {
            (
                sys::owned((api.asr_version)()).unwrap_or_default(),
                (api.asr_event_struct_size)(),
                (api.asr_config_struct_size)(),
                (api.asr_diarization_available)(),
                (api.asr_seal_available)(),
            )
        };
        let info = LibraryInfo {
            version,
            event_struct_size: usize::try_from(event_size).unwrap_or(0),
            config_struct_size: usize::try_from(config_size).unwrap_or(0),
            diarization_available: diarization != 0,
            seal_available: seal != 0,
        };
        check_version(&info.version)?;
        // 欄は末尾にだけ足される: ネイティブが写し以上なら、写しの範囲は読める。
        if info.event_struct_size < size_of::<sys::AsrEvent>() {
            return Err(AsrError::Incompatible(tr!(
                "asrLibrary.load",
                event_struct_size = info.event_struct_size,
                asrevent = size_of::<sys::AsrEvent>(),
                version = info.version,
                header_version = sys::HEADER_VERSION
            )));
        }
        if info.config_struct_size == 0 {
            return Err(AsrError::Incompatible(tr!("asrLibrary.load2").into()));
        }
        // 写しより小さい AsrConfig のライブラリは、写しの末尾の設定を黙って読まない（ABI-001）。
        if info.config_struct_size < size_of::<sys::AsrConfig>() {
            return Err(AsrError::Incompatible(tr!(
                "asrLibrary.load3",
                config_struct_size = info.config_struct_size,
                asrconfig = size_of::<sys::AsrConfig>(),
                version = info.version,
                header_version = sys::HEADER_VERSION
            )));
        }
        Ok(Self {
            api: Arc::new(api),
            info,
        })
    }

    pub fn info(&self) -> &LibraryInfo {
        &self.info
    }

    /// 配布物の欠けているファイル（空なら揃っている）。
    pub fn bundle_check(&self, root: Option<&Path>) -> Result<Vec<String>> {
        let root = root.map(|r| cstring(&r.to_string_lossy())).transpose()?;
        let mut missing = vec![0u8; 16 * 1024];
        // SAFETY: root は NULL か有効な文字列。missing は長さ分書ける。
        let count = unsafe {
            (self.api.asr_bundle_check)(
                root.as_ref().map_or(ptr::null(), |r| r.as_ptr()),
                missing.as_mut_ptr().cast(),
                missing.len() as i32,
            )
        };
        if count < 0 {
            return Err(AsrError::Call {
                call: "asr_bundle_check",
                code: count,
                name: None,
                message: Some(c_buffer_text(&missing)),
            });
        }
        Ok(c_buffer_text(&missing)
            .lines()
            .filter(|l| !l.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// 設定を適用した場合の実効値（JSON）。診断情報として記録する。
    pub fn options_dump(&self, options: &EngineOptions) -> Result<serde_json::Value> {
        let config = self.config(options);
        let text = cstring(&options.to_options_string()?)?;
        sys::read_string(|out, len| {
            // SAFETY: config と text はこの呼び出し中有効。
            unsafe { (self.api.asr_options_dump)(&raw const config, text.as_ptr(), out, len) }
        })
        .map(|s| serde_json::from_str(&s).unwrap_or(serde_json::Value::String(s)))
        .ok_or_else(|| AsrError::InvalidOptions(tr!("asrLibrary.config").into()))
    }

    /// モデルをこのライブラリの ONNX Runtime 向けに最適化して保存する（起動の短縮）。
    /// 出力はその ONNX Runtime の版に結びつく。配布時に同梱する版で作る。
    pub fn optimize_model(&self, src: &Path, dst: &Path) -> Result<()> {
        let src = cstring(&src.to_string_lossy())?;
        let dst = cstring(&dst.to_string_lossy())?;
        let mut err = vec![0u8; 1024];
        // SAFETY: 文字列と err は呼び出し中有効。
        let rc = unsafe {
            (self.api.asr_optimize_model)(
                src.as_ptr(),
                dst.as_ptr(),
                err.as_mut_ptr().cast(),
                err.len() as i32,
            )
        };
        if rc == 0 {
            Ok(())
        } else {
            Err(AsrError::Call {
                call: "asr_optimize_model",
                code: rc,
                name: None,
                message: Some(c_buffer_text(&err)),
            })
        }
    }

    /// ファイルをこの PC・この利用者だけが開ける形で暗号化して書く（ライブラリの封印。
    /// Windows は DPAPI、ほかは `<user_dir>/keys/device.key`）。`user_dir` が無ければ既定の場所。
    pub fn seal_file(&self, user_dir: Option<&Path>, path: &Path, data: &[u8]) -> Result<()> {
        let dir = cstring(&user_dir.map(|d| d.to_string_lossy()).unwrap_or_default())?;
        let p = cstring(&path.to_string_lossy())?;
        let mut err = [0u8; 512];
        // SAFETY: 文字列・データ・err は呼び出し中有効。
        let rc = unsafe {
            (self.api.asr_file_seal)(
                dir.as_ptr(),
                p.as_ptr(),
                data.as_ptr().cast(),
                i64::try_from(data.len()).unwrap_or(i64::MAX),
                ptr::null(),
                err.as_mut_ptr().cast::<c_char>(),
                err.len() as i32,
            )
        };
        self.file_result("asr_file_seal", rc, &err)
    }

    /// [`Library::seal_file`] で書いたファイルを読む（別の PC・利用者の鍵なら失敗する）。
    pub fn unseal_file(&self, user_dir: Option<&Path>, path: &Path) -> Result<Vec<u8>> {
        let dir = cstring(&user_dir.map(|d| d.to_string_lossy()).unwrap_or_default())?;
        let p = cstring(&path.to_string_lossy())?;
        let mut out: *mut c_void = ptr::null_mut();
        let mut n = 0i64;
        let mut err = [0u8; 512];
        // SAFETY: 出力先はこの関数の変数。成功したら out は asr_buffer_free で放す。
        let rc = unsafe {
            (self.api.asr_file_unseal)(
                dir.as_ptr(),
                p.as_ptr(),
                ptr::null(),
                &raw mut out,
                &raw mut n,
                err.as_mut_ptr().cast::<c_char>(),
                err.len() as i32,
            )
        };
        self.file_result("asr_file_unseal", rc, &err)?;
        if out.is_null() {
            return if n == 0 {
                Ok(Vec::new())
            } else {
                Err(AsrError::Decode(tr!("asrLibrary.unsealFile", n = n)))
            };
        }
        let len = buffer_len(n);
        // SAFETY: ライブラリが n バイトを確保して返した（n は検証済み）。写してから放す。
        let bytes =
            len.map(|len| unsafe { std::slice::from_raw_parts(out.cast::<u8>(), len) }.to_vec());
        // SAFETY: このライブラリが確保したバッファ（長さが不正でも放す）。
        unsafe { (self.api.asr_buffer_free)(out) };
        bytes.ok_or_else(|| AsrError::Decode(tr!("asrLibrary.unsealFile2", n = n)))
    }

    fn file_result(&self, call: &'static str, rc: i32, err: &[u8]) -> Result<()> {
        if rc == 0 {
            return Ok(());
        }
        // SAFETY: 名前は静的な文字列（無ければ NULL）。
        let name = unsafe {
            let p = (self.api.asr_error_name)(rc);
            (!p.is_null()).then(|| CStr::from_ptr(p).to_string_lossy().into_owned())
        };
        Err(AsrError::Call {
            call,
            code: rc,
            name,
            message: Some(c_buffer_text(err)),
        })
    }

    /// 音声ファイルを読む（WAV・FLAC・MP3 ほか。ライブラリの対応形式）。
    pub fn decode_file(&self, path: &Path) -> Result<DecodedAudio> {
        let p = cstring(&path.to_string_lossy())?;
        let mut samples: *mut f32 = ptr::null_mut();
        let (mut frames, mut channels, mut rate) = (0i64, 0i32, 0i32);
        let mut format = [0u8; 32];
        let mut err = [0u8; 512];
        // SAFETY: 出力先はすべてこの関数の変数。
        let rc = unsafe {
            (self.api.asr_audio_decode_file)(
                p.as_ptr(),
                &raw mut samples,
                &raw mut frames,
                &raw mut channels,
                &raw mut rate,
                format.as_mut_ptr().cast::<c_char>(),
                format.len() as i32,
                err.as_mut_ptr().cast::<c_char>(),
                err.len() as i32,
            )
        };
        if rc != 0 {
            return Err(AsrError::Decode(format!(
                "{}: {} ({rc})",
                path.display(),
                c_buffer_text(&err)
            )));
        }
        // 先に持つ（検証で拒んでもバッファは放す）。
        let mut owned = NativeSamples {
            api: Arc::clone(&self.api),
            ptr: samples,
            len: 0,
        };
        let shape = audio_shape(samples.is_null(), frames, channels, rate)
            .map_err(|reason| AsrError::Decode(format!("{}: {reason}", path.display())))?;
        owned.len = shape.len;
        Ok(DecodedAudio {
            samples: owned,
            channels: shape.channels,
            sample_rate: shape.sample_rate,
            format: c_buffer_text(&format),
        })
    }

    /// 既定値で埋めた設定に、構造体で渡す項目を反映する。
    pub(crate) fn config(&self, options: &EngineOptions) -> sys::AsrConfig {
        let mut config = std::mem::MaybeUninit::<sys::AsrConfig>::zeroed();
        // SAFETY: 写しの大きさを渡す。ライブラリは共通部分を既定値で書き、余りを0にする。
        unsafe {
            (self.api.asr_config_init_sized)(
                config.as_mut_ptr(),
                size_of::<sys::AsrConfig>() as i32,
            );
        }
        // SAFETY: ゼロ初期化した上に init が書いた（どの欄もゼロで有効）。
        let mut config = unsafe { config.assume_init() };
        config.enable_diarization = i32::from(options.diarization);
        config
    }
}

#[cfg(test)]
mod version_tests {
    use super::check_version;

    #[test]
    fn 同じ_major_でヘッダー以降の版だけを受け付ける() {
        for ok in ["0.20.0", "0.20.3", "0.21.0", "0.20.1-rc1", "0.20.0+build.5"] {
            assert!(check_version(ok).is_ok(), "{ok}");
        }
        for bad in ["0.19.9", "1.0.0", "", "0.20", "abc", "0.20.0.1", "0.x.0"] {
            assert!(check_version(bad).is_err(), "{bad:?}");
        }
    }
}

/// デコード結果の形（GPT-FFI-001）。ネイティブの値は既定値で埋めずに検証して拒む。
#[derive(Debug, PartialEq, Eq)]
struct AudioShape {
    channels: usize,
    sample_rate: u32,
    /// サンプルの総数（フレーム数 × チャンネル数）。
    len: usize,
}

/// 1 ファイルのチャンネル数の上限（これを超える音声は扱わない）。
const MAX_DECODED_CHANNELS: i32 = 64;
/// サンプリング周波数の上限。
const MAX_DECODED_RATE: i32 = 768_000;

fn audio_shape(
    samples_null: bool,
    frames: i64,
    channels: i32,
    rate: i32,
) -> std::result::Result<AudioShape, String> {
    if !(1..=MAX_DECODED_CHANNELS).contains(&channels) {
        return Err(format!("チャンネル数が不正です（{channels}）"));
    }
    if !(1..=MAX_DECODED_RATE).contains(&rate) {
        return Err(format!("サンプリング周波数が不正です（{rate}）"));
    }
    let frames =
        usize::try_from(frames).map_err(|_| format!("フレーム数が不正です（{frames}）"))?;
    let channels = usize::try_from(channels).map_err(|_| "チャンネル数".to_owned())?;
    let len = frames
        .checked_mul(channels)
        .filter(|&len| len <= isize::MAX as usize / std::mem::size_of::<f32>())
        .ok_or_else(|| format!("音声が大きすぎます（{frames} フレーム × {channels}）"))?;
    if samples_null && len > 0 {
        return Err("音声のバッファがありません".into());
    }
    Ok(AudioShape {
        channels,
        sample_rate: u32::try_from(rate).map_err(|_| "サンプリング周波数".to_owned())?,
        len: if samples_null { 0 } else { len },
    })
}

/// ネイティブが返したバッファの大きさ（負・アドレス空間を超えるものは `None`）。
fn buffer_len(n: i64) -> Option<usize> {
    usize::try_from(n)
        .ok()
        .filter(|&len| isize::try_from(len).is_ok())
}

#[cfg(test)]
mod ffi_validation_tests {
    use super::*;

    #[test]
    fn decoded_audio_metadata_is_rejected_rather_than_defaulted() {
        assert_eq!(
            audio_shape(false, 10, 2, 48_000),
            Ok(AudioShape {
                channels: 2,
                sample_rate: 48_000,
                len: 20
            })
        );
        assert_eq!(audio_shape(true, 0, 1, 16_000).unwrap().len, 0);
        for (frames, channels, rate) in [
            (10, 0, 16_000),
            (10, -1, 16_000),
            (10, 65, 16_000),
            (10, 1, 0),
            (10, 1, -16_000),
            (10, 1, 10_000_000),
            (-1, 1, 16_000),
            (i64::MAX, 64, 16_000),
        ] {
            assert!(
                audio_shape(false, frames, channels, rate).is_err(),
                "{frames} {channels} {rate}"
            );
        }
        assert!(
            audio_shape(true, 10, 1, 16_000).is_err(),
            "NULL なのにフレームがある"
        );
    }

    #[test]
    fn native_buffer_length_is_checked() {
        assert_eq!(buffer_len(0), Some(0));
        assert_eq!(buffer_len(5), Some(5));
        assert_eq!(buffer_len(-1), None);
    }
}
