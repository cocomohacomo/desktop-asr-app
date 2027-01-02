//! Windows の Media Foundation で AAC（LC）を MP4 の入れ物に書く。

use messages::tr;
use std::marker::PhantomData;
use std::path::Path;

use windows::Win32::Media::MediaFoundation::{
    IMFMediaType, IMFSinkWriter, MF_MT_AAC_PAYLOAD_TYPE, MF_MT_ALL_SAMPLES_INDEPENDENT,
    MF_MT_AUDIO_AVG_BYTES_PER_SECOND, MF_MT_AUDIO_BITS_PER_SAMPLE, MF_MT_AUDIO_BLOCK_ALIGNMENT,
    MF_MT_AUDIO_NUM_CHANNELS, MF_MT_AUDIO_SAMPLES_PER_SECOND, MF_MT_MAJOR_TYPE, MF_MT_SUBTYPE,
    MF_TRANSCODE_CONTAINERTYPE, MF_VERSION, MFAudioFormat_AAC, MFAudioFormat_PCM,
    MFCreateAttributes, MFCreateMediaType, MFCreateMemoryBuffer, MFCreateSample,
    MFCreateSinkWriterFromURL, MFMediaType_Audio, MFSTARTUP_NOSOCKET, MFShutdown, MFStartup,
    MFTranscodeContainerType_MPEG4,
};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
use windows::core::HSTRING;

use crate::{MAX_CHANNELS, RATES};

/// 1 秒あたりのバイト数（エンコーダーが受け付けるのは 12000・16000・20000・24000）。
const MONO_BYTES: u32 = 12_000;
const STEREO_BYTES: u32 = 20_000;
/// 時刻の単位（100 ナノ秒）。
const TICKS: u64 = 10_000_000;

fn failed(what: &str) -> impl Fn(windows::core::Error) -> String {
    move |e| {
        tr!(
            "aacMediaFoundation.failed",
            what = what,
            code = format_args!("{:#010x}", e.code().0)
        )
    }
}

/// Media Foundation を使う間だけ持つ。作ったスレッドで片付ける（`PhantomData` で別のスレッドへ渡せない）。
#[derive(Debug)]
struct Session(PhantomData<*const ()>);

impl Session {
    fn start() -> Result<Self, String> {
        // SAFETY: 引数は決まった値だけ。成功したときだけ `Drop` で対になる終了を呼ぶ。
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED)
                .ok()
                .map_err(failed(tr!("aacMediaFoundation.start")))?;
            if let Err(e) = MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET) {
                CoUninitialize();
                return Err(failed(tr!("aacMediaFoundation.start"))(e));
            }
        }
        Ok(Self(PhantomData))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // SAFETY: `start` で始めたものを、同じスレッドで 1 回だけ終える。
        unsafe {
            let _ = MFShutdown();
            CoUninitialize();
        }
    }
}

/// 音声を順に渡して .m4a を書く。
#[derive(Debug)]
pub struct AacWriter {
    // 先に宣言したものから片付く。COM の終了より前に放す。
    writer: IMFSinkWriter,
    stream: u32,
    rate: u32,
    channels: u16,
    frames: u64,
    /// 書き込みに失敗した。途中まで書いたファイルを、正しいものとして仕上げない。
    failed: bool,
    /// このフレーム数まで書いたら失敗させる（試験用）。
    #[cfg(test)]
    fail_at: Option<u64>,
    _session: Session,
}

impl AacWriter {
    /// `path` に書き始める。`rate` は [`RATES`]、`channels` は [`MAX_CHANNELS`] まで。
    pub fn create(path: &Path, rate: u32, channels: u16) -> Result<Self, String> {
        if !RATES.contains(&rate) || channels == 0 || channels > MAX_CHANNELS {
            return Err(tr!(
                "aacMediaFoundation.create",
                rate = rate,
                channels = channels
            ));
        }
        let session = Session::start()?;
        // SAFETY: どの呼び出しも、上で始めた Media Foundation の中で、有効な引数だけを渡す。
        let (writer, stream) = unsafe {
            let mut attributes = None;
            MFCreateAttributes(&raw mut attributes, 1)
                .map_err(failed(tr!("aacMediaFoundation.start")))?;
            let attributes = attributes.ok_or(tr!("aacMediaFoundation.create2"))?;
            // 拡張子では決めない（書きかけの一時ファイルの名前に書く）。
            attributes
                .SetGUID(&MF_TRANSCODE_CONTAINERTYPE, &MFTranscodeContainerType_MPEG4)
                .map_err(failed(tr!("aacMediaFoundation.start")))?;
            let writer = MFCreateSinkWriterFromURL(&HSTRING::from(path), None, &attributes)
                .map_err(failed(tr!("aacMediaFoundation.create3")))?;
            let output = media_type(rate, channels, true)
                .map_err(failed(tr!("aacMediaFoundation.create4")))?;
            let stream = writer
                .AddStream(&output)
                .map_err(failed(tr!("aacMediaFoundation.create4")))?;
            let input = media_type(rate, channels, false)
                .map_err(failed(tr!("aacMediaFoundation.create4")))?;
            writer
                .SetInputMediaType(stream, &input, None)
                .map_err(failed(tr!("aacMediaFoundation.create4")))?;
            writer
                .BeginWriting()
                .map_err(failed(tr!("aacMediaFoundation.create5")))?;
            (writer, stream)
        };
        Ok(Self {
            writer,
            stream,
            rate,
            channels,
            frames: 0,
            failed: false,
            #[cfg(test)]
            fail_at: None,
            _session: session,
        })
    }

    /// 続きの音（チャンネルを交互に並べたもの）を渡す。
    ///
    /// 途中で失敗すると、そこまでの音は書かれている。続きもやり直しも受け付けないので、
    /// 呼び出し側はファイルを捨てる。
    pub fn write(&mut self, interleaved: &[f32]) -> Result<(), String> {
        self.usable()?;
        for block in crate::blocks(interleaved, self.channels)? {
            if let Err(error) = self.write_block(block) {
                self.failed = true;
                return Err(error);
            }
        }
        Ok(())
    }

    fn usable(&self) -> Result<(), String> {
        if self.failed {
            return Err(tr!("aacMediaFoundation.usable").into());
        }
        Ok(())
    }

    /// 空でない、チャンネルのそろったまとまりを渡す。
    fn write_block(&mut self, interleaved: &[f32]) -> Result<(), String> {
        let frames = (interleaved.len() / usize::from(self.channels)) as u64;
        #[cfg(test)]
        if self.fail_at.is_some_and(|at| self.frames >= at) {
            return Err(tr!("aacMediaFoundation.writeBlock").into());
        }
        let bytes: Vec<u8> = interleaved
            .iter()
            .flat_map(|s| crate::pcm16(*s).to_le_bytes())
            .collect();
        let len = u32::try_from(bytes.len()).map_err(|_| tr!("aacMediaFoundation.writeBlock2"))?;
        let start = self.ticks(self.frames);
        let end = self.frames + frames;
        let duration = self.ticks(end) - start;
        // SAFETY: `Lock` が返した領域は `len` バイト以上あり、`Unlock` までの間だけ写す。
        unsafe {
            let buffer =
                MFCreateMemoryBuffer(len).map_err(failed(tr!("aacMediaFoundation.writeBlock3")))?;
            let mut target = std::ptr::null_mut();
            buffer
                .Lock(&raw mut target, None, None)
                .map_err(failed(tr!("aacMediaFoundation.writeBlock3")))?;
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), target, bytes.len());
            buffer
                .Unlock()
                .map_err(failed(tr!("aacMediaFoundation.writeBlock3")))?;
            buffer
                .SetCurrentLength(len)
                .map_err(failed(tr!("aacMediaFoundation.writeBlock3")))?;
            let sample = MFCreateSample().map_err(failed(tr!("aacMediaFoundation.writeBlock3")))?;
            sample
                .AddBuffer(&buffer)
                .map_err(failed(tr!("aacMediaFoundation.writeBlock3")))?;
            sample
                .SetSampleTime(start)
                .map_err(failed(tr!("aacMediaFoundation.writeBlock3")))?;
            sample
                .SetSampleDuration(duration)
                .map_err(failed(tr!("aacMediaFoundation.writeBlock3")))?;
            self.writer
                .WriteSample(self.stream, &sample)
                .map_err(failed(tr!("aacMediaFoundation.writeBlock3")))?;
        }
        // 渡せた分だけ時刻を進める。
        self.frames = end;
        Ok(())
    }

    /// 残りを書いてファイルを閉じる。
    pub fn finish(self) -> Result<(), String> {
        self.usable()?;
        // SAFETY: 書き始めた書き手を 1 回だけ終える。
        unsafe { self.writer.Finalize() }.map_err(failed(tr!("aacMediaFoundation.finish")))
    }

    fn ticks(&self, frames: u64) -> i64 {
        let ticks = u128::from(frames) * u128::from(TICKS) / u128::from(self.rate);
        i64::try_from(ticks).unwrap_or(i64::MAX)
    }
}

/// 音声の形式。`encoded` なら AAC、そうでなければ 16 bit の PCM。
///
/// # Safety
///
/// Media Foundation を始めてから呼ぶ。
unsafe fn media_type(
    rate: u32,
    channels: u16,
    encoded: bool,
) -> windows::core::Result<IMFMediaType> {
    let channels = u32::from(channels);
    // SAFETY: 作った形式に、決まった項目を書くだけ。
    unsafe {
        let kind = MFCreateMediaType()?;
        kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio)?;
        kind.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16)?;
        kind.SetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND, rate)?;
        kind.SetUINT32(&MF_MT_AUDIO_NUM_CHANNELS, channels)?;
        if encoded {
            kind.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_AAC)?;
            kind.SetUINT32(&MF_MT_AAC_PAYLOAD_TYPE, 0)?;
            kind.SetUINT32(
                &MF_MT_AUDIO_AVG_BYTES_PER_SECOND,
                if channels == 1 {
                    MONO_BYTES
                } else {
                    STEREO_BYTES
                },
            )?;
        } else {
            kind.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM)?;
            kind.SetUINT32(&MF_MT_AUDIO_BLOCK_ALIGNMENT, channels * 2)?;
            kind.SetUINT32(&MF_MT_AUDIO_AVG_BYTES_PER_SECOND, rate * channels * 2)?;
            kind.SetUINT32(&MF_MT_ALL_SAMPLES_INDEPENDENT, 1)?;
        }
        Ok(kind)
    }
}

#[cfg(test)]
mod tests {
    use super::AacWriter;
    use crate::MAX_FRAMES;

    /// 長い音の途中で失敗したら、続きも仕上げも断り、書きかけのファイルは消せる（OS の書き手が
    /// 開いたままにしない）。
    #[test]
    fn a_failure_in_a_later_block_is_final_and_the_file_can_be_removed() {
        let path = std::env::temp_dir().join(format!("aac-fail-{}.tmp", std::process::id()));
        // 呼び出し側は、空のファイルを作ってから渡す。
        std::fs::write(&path, b"").unwrap();
        let mut writer = AacWriter::create(&path, 48_000, 2).unwrap();
        writer.fail_at = Some(MAX_FRAMES as u64);
        let samples = vec![0.25; (MAX_FRAMES * 2 + 10) * 2];
        assert!(writer.write(&samples).unwrap_err().contains("試験"));
        assert_eq!(writer.frames, MAX_FRAMES as u64, "最初のまとまりは書いた");
        writer.fail_at = None;
        assert!(
            writer
                .write(&[0.0; 4])
                .unwrap_err()
                .contains("続けられません")
        );
        assert_eq!(writer.frames, MAX_FRAMES as u64);
        assert!(writer.finish().unwrap_err().contains("続けられません"));
        std::fs::remove_file(&path).unwrap();
    }

    /// 組の欠けた音は 1 フレームも書かずに断り、書き手は続けて使える。
    #[test]
    fn a_misaligned_call_writes_nothing_and_does_not_end_the_file() {
        let path = std::env::temp_dir().join(format!("aac-odd-{}.tmp", std::process::id()));
        let mut writer = AacWriter::create(&path, 48_000, 2).unwrap();
        assert!(writer.write(&[0.0; 3]).is_err());
        assert_eq!(writer.frames, 0);
        writer.write(&[]).unwrap();
        writer.write(&vec![0.25; 48_000 * 2]).unwrap();
        writer.finish().unwrap();
        assert!(std::fs::metadata(&path).unwrap().len() > 1_000);
        std::fs::remove_file(&path).unwrap();
    }
}
