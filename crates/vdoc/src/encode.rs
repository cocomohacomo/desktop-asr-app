//! 音声をほかのアプリで聞ける形式で書き出す（`ExportAudio`）。
//!
//! - 選んだ形式が原本と同じなら、変換せずにそのまま写す（音質が落ちない）。
//! - FLAC は 16 bit。MP3 は純 Rust の変換（`rusty_mp3`）。AAC は OS の変換（`aac-encoder`）。
//! - MP3・AAC で扱えない標本化周波数は 48 kHz に直し、3 チャンネル以上は 1 つに混ぜる。

use messages::tr;
use std::fs::File;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

use audio::{AudioError, AudioReader, AudioSource, ChannelResampler};
use rusty_mp3::{Mp3Encoder, Mp3EncoderConfig};

use crate::flac::{self, Encoded};
use crate::write::{copy_original, pcm16_bytes, write_wav};
use crate::{VdocError, VdocErrorKind, VdocResult, progress};

/// 書き出せる音声の形式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AudioFormat {
    Wav,
    Flac,
    Mp3,
    /// AAC（.m4a）。OS にエンコーダーがあるときだけ書ける。
    Aac,
}

/// 一度に変換するフレーム数。
const CHUNK: usize = 1 << 15;
/// MP3・AAC で扱えない標本化周波数を直す先。
const COMMON_RATE: u32 = 48_000;
const MP3_RATES: [u32; 9] = [
    8_000, 11_025, 12_000, 16_000, 22_050, 24_000, 32_000, 44_100, 48_000,
];

/// 音声を、新しく作った空の `file`（場所は `path`）に書く。途中で失敗すると書きかけが残るので、呼び出し側は一時ファイルに書かせる。
pub fn export_audio(
    source: &AudioSource,
    format: AudioFormat,
    file: File,
    path: &Path,
) -> VdocResult<()> {
    if format == AudioFormat::Aac && !same_format(source, format) {
        // Windows の変換器は場所にしか書けず、書く間はほかに開かせないことがある。
        drop(file);
        return export_aac(source, path);
    }
    let mut out = BufWriter::with_capacity(1 << 20, file);
    if same_format(source, format) {
        copy_original(source, &mut out)?;
    } else {
        match format {
            AudioFormat::Wav => write_wav(source, &mut out).map(drop)?,
            AudioFormat::Flac => export_flac(source, &mut out)?,
            AudioFormat::Mp3 => export_mp3(source, &mut out)?,
            AudioFormat::Aac => {}
        }
    }
    out.flush().map_err(|e| failed(&e))
}

fn failed(error: &std::io::Error) -> VdocError {
    VdocError::io(tr!("vdocEncode.failed"), error)
}

fn unreadable(error: &AudioError) -> VdocError {
    VdocError::new(
        VdocErrorKind::Io,
        tr!("vdocEncode.unreadable", error = error),
    )
}

fn cannot(message: impl Into<String>) -> VdocError {
    VdocError::new(VdocErrorKind::Io, message)
}

/// 原本がもう選んだ形式になっている。
fn same_format(source: &AudioSource, format: AudioFormat) -> bool {
    let extension = match format {
        AudioFormat::Wav => "wav",
        AudioFormat::Flac => "flac",
        AudioFormat::Mp3 => "mp3",
        AudioFormat::Aac => "m4a",
    };
    source
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case(extension))
}

fn export_flac(source: &AudioSource, out: &mut dyn Write) -> VdocResult<()> {
    let mut reader = Clamped(audio::open_source(source).map_err(|e| unreadable(&e))?);
    match flac::write(&mut reader, out)? {
        Encoded::Done => Ok(()),
        Encoded::Unsupported => Err(cannot(tr!("vdocEncode.exportFlac"))),
    }
}

/// ±1.0 を超える値と数でない値を、整数で表せる範囲に収める（音割れした録音も書き出せるように）。
pub(crate) struct Clamped(pub(crate) Box<dyn AudioReader>);

impl AudioReader for Clamped {
    fn sample_rate(&self) -> u32 {
        self.0.sample_rate()
    }
    fn channels(&self) -> u16 {
        self.0.channels()
    }
    fn frames(&self) -> u64 {
        self.0.frames()
    }
    fn read_at(&mut self, start: u64, max: usize, out: &mut Vec<f32>) -> Result<usize, AudioError> {
        let from = out.len();
        let read = self.0.read_at(start, max, out)?;
        for sample in &mut out[from..] {
            *sample = if sample.is_nan() {
                0.0
            } else {
                sample.clamp(-1.0, 1.0)
            };
        }
        Ok(read)
    }
}

fn export_mp3(source: &AudioSource, out: &mut (impl Write + Seek)) -> VdocResult<()> {
    let mut reader = Clamped(audio::open_source(source).map_err(|e| unreadable(&e))?);
    let shape = Shape::new(&reader, &MP3_RATES);
    // 声が聞き取りやすく、送りやすい大きさ。
    let bitrate_kbps = match (shape.rate >= 32_000, shape.channels) {
        (true, 1) => 128,
        (true, _) => 192,
        (false, 1) => 64,
        (false, _) => 128,
    };
    let mut encoder = Mp3Encoder::new(Mp3EncoderConfig {
        bitrate_kbps,
        vbr_quality: None,
    });
    let mut first = None;
    let mut drain = |encoder: &mut Mp3Encoder| -> VdocResult<()> {
        while let Ok(packet) = encoder.next_packet() {
            first.get_or_insert(packet.len());
            out.write_all(&packet).map_err(|e| failed(&e))?;
        }
        Ok(())
    };
    let mut any = false;
    shape.convert(&mut reader, |pcm| {
        any |= !pcm.is_empty();
        encoder
            .push_pcm_f32(pcm, shape.channels, shape.rate)
            .map_err(|e| cannot(tr!("vdocEncode.exportMp3", e = e)))?;
        drain(&mut encoder)
    })?;
    if !any {
        return Err(cannot(tr!("vdocEncode.exportMp32")));
    }
    encoder.finish();
    drain(&mut encoder)?;
    // 先頭の枠に長さと前後の余白を書く（再生時間が正しく出て、頭と終わりに無音が付かない）。
    if let Some(tag) = encoder
        .lame_tag_frame()
        .filter(|tag| Some(tag.len()) == first)
    {
        out.seek(SeekFrom::Start(0)).map_err(|e| failed(&e))?;
        out.write_all(tag).map_err(|e| failed(&e))?;
    }
    Ok(())
}

fn export_aac(source: &AudioSource, path: &Path) -> VdocResult<()> {
    let mut reader = Clamped(audio::open_source(source).map_err(|e| unreadable(&e))?);
    let shape = Shape::new(&reader, &aac_encoder::RATES);
    let mut writer =
        aac_encoder::AacWriter::create(path, shape.rate, shape.channels).map_err(cannot)?;
    shape.convert(&mut reader, |pcm| writer.write(pcm).map_err(cannot))?;
    writer.finish().map_err(cannot)
}

/// 変換の後の形。
#[derive(Debug, Clone, Copy)]
struct Shape {
    rate: u32,
    channels: u16,
}

impl Shape {
    fn new(reader: &dyn AudioReader, rates: &[u32]) -> Self {
        let rate = reader.sample_rate();
        Self {
            rate: if rates.contains(&rate) {
                rate
            } else {
                COMMON_RATE
            },
            channels: if reader.channels() == 2 { 2 } else { 1 },
        }
    }

    /// 全体を順に読み、この形に直して渡す。
    fn convert(
        self,
        reader: &mut dyn AudioReader,
        mut push: impl FnMut(&[f32]) -> VdocResult<()>,
    ) -> VdocResult<()> {
        let (rate, frames) = (reader.sample_rate(), reader.frames());
        let channels = usize::from(reader.channels());
        let mut resampler = (rate != self.rate)
            .then(|| ChannelResampler::with_target(rate, self.channels, self.rate))
            .transpose()
            .map_err(|e| unreadable(&e))?;
        let (mut position, mut pcm, mut converted) = (0, Vec::new(), Vec::new());
        while position < frames {
            pcm.clear();
            let max = usize::try_from(frames - position).map_or(CHUNK, |left| left.min(CHUNK));
            let n = reader
                .read_at(position, max, &mut pcm)
                .map_err(|e| unreadable(&e))?;
            if n == 0 {
                return Err(cannot(tr!("vdocEncode.convert")));
            }
            if channels > 2 {
                pcm = mixed(&pcm, reader.channels());
            }
            if let Some(resampler) = &mut resampler {
                converted.clear();
                resampler
                    .process(&pcm, &mut converted)
                    .map_err(|e| unreadable(&e))?;
                push(&converted)?;
            } else {
                push(&pcm)?;
            }
            position += n as u64;
            progress::advance(pcm16_bytes(n as u64, reader.channels()));
        }
        if let Some(resampler) = &mut resampler {
            converted.clear();
            resampler
                .finish(&mut converted)
                .map_err(|e| unreadable(&e))?;
            push(&converted)?;
        }
        Ok(())
    }
}

/// 全チャンネルの平均。
fn mixed(pcm: &[f32], channels: u16) -> Vec<f32> {
    pcm.chunks_exact(usize::from(channels))
        .map(|frame| frame.iter().sum::<f32>() / f32::from(channels))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ: f32 = 440.0;

    /// 440 Hz の音の WAV（32 bit float）。
    #[allow(clippy::cast_precision_loss)]
    fn tone(name: &str, rate: u32, channels: u16, seconds: u32) -> AudioSource {
        let path =
            std::env::temp_dir().join(format!("vdoc-encode-{}-{name}.wav", std::process::id()));
        let data: Vec<u8> = (0..rate * seconds)
            .flat_map(|i| {
                let v = 0.5 * (std::f32::consts::TAU * HZ * i as f32 / rate as f32).sin();
                std::iter::repeat_n(v.to_le_bytes(), usize::from(channels)).flatten()
            })
            .collect();
        let len = u32::try_from(data.len()).unwrap();
        let block = channels * 4;
        let mut wav = b"RIFF".to_vec();
        wav.extend((36 + len).to_le_bytes());
        wav.extend(b"WAVEfmt \x10\0\0\0\x03\0");
        wav.extend(channels.to_le_bytes());
        wav.extend(rate.to_le_bytes());
        wav.extend((rate * u32::from(block)).to_le_bytes());
        wav.extend(block.to_le_bytes());
        wav.extend(b"\x20\0data");
        wav.extend(len.to_le_bytes());
        wav.extend(data);
        std::fs::write(&path, wav).unwrap();
        AudioSource::file(&path)
    }

    /// 音の強さの平方平均と、上向きに 0 を横切る回数から見た高さ。
    #[allow(clippy::cast_precision_loss)]
    fn heard(path: &Path) -> (u32, u16, f64, f32, f32) {
        let mut reader = audio::open_audio(path).unwrap();
        let (rate, channels) = (reader.sample_rate(), reader.channels());
        let pcm = audio::read_all(reader.as_mut()).unwrap();
        let left: Vec<f32> = pcm.iter().step_by(usize::from(channels)).copied().collect();
        let seconds = left.len() as f64 / f64::from(rate);
        // 始まりと終わりの余白を外して測る。
        let middle = &left[rate as usize / 2..left.len() - rate as usize / 2];
        let rms = (middle.iter().map(|v| v * v).sum::<f32>() / middle.len() as f32).sqrt();
        let ups = middle
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        let pitch = ups as f32 * rate as f32 / middle.len() as f32;
        (rate, channels, seconds, rms, pitch)
    }

    fn export(source: &AudioSource, format: AudioFormat, out: &Path) -> VdocResult<()> {
        export_audio(source, format, File::create(out).unwrap(), out)
    }

    fn check(format: AudioFormat, extension: &str) {
        for (rate, channels, want) in [
            (48_000, 2, (48_000, 2)),
            (44_100, 1, (44_100, 1)),
            (16_000, 1, (16_000, 1)),
            (96_000, 4, (48_000, 1)),
        ] {
            let source = tone(&format!("{extension}-{rate}-{channels}"), rate, channels, 4);
            let out = source.path.with_extension(extension);
            export(&source, format, &out).unwrap();
            let got = heard(&out);
            let want = match format {
                AudioFormat::Flac => (rate, channels),
                // AAC は 44.1・48 kHz だけ。
                AudioFormat::Aac if want.0 < 44_100 => (48_000, want.1),
                _ => want,
            };
            assert_eq!((got.0, got.1), want, "{rate}/{channels}: {got:?}");
            assert!((got.2 - 4.0).abs() < 0.1, "{rate}/{channels}: {got:?}");
            assert!((got.3 - 0.3535).abs() < 0.01, "{rate}/{channels}: {got:?}");
            assert!((got.4 - HZ).abs() < 2.0, "{rate}/{channels}: {got:?}");
            let _ = std::fs::remove_file(&source.path);
            let _ = std::fs::remove_file(&out);
        }
    }

    #[test]
    fn 音の高さと大きさと長さを保って_mp3_と_flac_にできる() {
        check(AudioFormat::Mp3, "mp3");
        check(AudioFormat::Flac, "flac");
    }

    #[test]
    fn 音の高さと大きさと長さを保って_aac_にできる() {
        if aac_encoder::AVAILABLE {
            check(AudioFormat::Aac, "m4a");
        } else {
            let source = tone("no-aac", 48_000, 1, 1);
            let out = source.path.with_extension("m4a");
            assert!(export(&source, AudioFormat::Aac, &out).is_err());
            let _ = std::fs::remove_file(&source.path);
        }
    }

    #[test]
    fn 同じ形式ならそのまま写す() {
        let source = tone("copy", 16_000, 1, 1);
        let mp3 = source.path.with_extension("mp3");
        export(&source, AudioFormat::Mp3, &mp3).unwrap();
        for (from, format) in [(&source.path, AudioFormat::Wav), (&mp3, AudioFormat::Mp3)] {
            let out = source.path.with_extension("copied");
            export(&AudioSource::file(from), format, &out).unwrap();
            assert_eq!(std::fs::read(&out).unwrap(), std::fs::read(from).unwrap());
            let _ = std::fs::remove_file(&out);
        }
        let _ = std::fs::remove_file(&mp3);
        let _ = std::fs::remove_file(&source.path);
    }
}
