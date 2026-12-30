//! 任意のサンプルレート・チャンネル数の PCM を ASR 用の 16 kHz mono へ変換する（ストリーム）。
//!
//! 固定比なので rubato の FFT リサンプラを使う（sinc と同等の品質で速い）。
//! 出力は入力と時間軸がそろうよう、リサンプラの遅延分を先頭で捨て、`finish` で末尾を出し切る。
//! 入力 `n` フレームに対する出力の総数は `ceil(n * 16000 / rate)`。

use messages::tr;
use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Fft, FixedSync, Indexing, Resampler};

use crate::AudioError;

/// ASR の入力サンプルレート。
pub const TARGET_RATE: u32 = 16_000;

/// ストリーム用のリサンプラ（mono へのダウンミックスを含む）。
pub struct StreamResampler {
    channels: usize,
    /// ダウンミックスの係数（1 / チャンネル数）。
    gain: f32,
    rate: u32,
    /// 出力のサンプルレート（ASR 用は [`TARGET_RATE`]）。
    target: u32,
    inner: Option<Inner>,
    /// 受け取った入力フレーム数と、出した出力フレーム数。
    frames_in: u64,
    frames_out: u64,
}

struct Inner {
    fft: Fft<f32>,
    /// 次の処理を待つ mono の入力。
    pending: Vec<f32>,
    output: Vec<f32>,
    /// まだ捨てていない先頭の遅延フレーム数。
    skip: usize,
}

impl std::fmt::Debug for StreamResampler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamResampler")
            .field("channels", &self.channels)
            .field("rate", &self.rate)
            .field("frames_in", &self.frames_in)
            .field("frames_out", &self.frames_out)
            .finish_non_exhaustive()
    }
}

impl StreamResampler {
    /// `rate` Hz・`channels` チャンネル（インターリーブ）の入力を受け付ける。
    pub fn new(rate: u32, channels: u16) -> Result<Self, AudioError> {
        Self::with_target(rate, channels, TARGET_RATE)
    }

    /// 出力を `target` Hz の mono にする（録音の途中でデバイスが替わったとき、録音ファイルの形式へ合わせる）。
    pub fn with_target(rate: u32, channels: u16, target: u32) -> Result<Self, AudioError> {
        if rate == 0 || channels == 0 || target == 0 {
            return Err(AudioError::Format(tr!(
                "audioResample.withTarget",
                rate = rate,
                channels = channels
            )));
        }
        let inner = if rate == target {
            None
        } else {
            // 20 ms ずつ処理する（遅延を小さく保つ）。
            let chunk = (rate as usize / 50).max(64);
            let fft = Fft::<f32>::new(rate as usize, target as usize, chunk, 1, FixedSync::Input)
                .map_err(|e| AudioError::Format(tr!("audioResample.withTarget2", e = e)))?;
            let skip = fft.output_delay();
            let output = vec![0.0; fft.output_frames_max()];
            Some(Inner {
                fft,
                pending: Vec::with_capacity(chunk * 2),
                output,
                skip,
            })
        };
        Ok(Self {
            channels: usize::from(channels),
            gain: 1.0 / f32::from(channels),
            rate,
            target,
            inner,
            frames_in: 0,
            frames_out: 0,
        })
    }

    pub fn input_rate(&self) -> u32 {
        self.rate
    }

    /// インターリーブの入力を渡し、出せる分の 16 kHz mono を `out` へ追記する。
    /// 端数のフレーム（チャンネル数に満たない末尾）は無視する。
    pub fn process(&mut self, interleaved: &[f32], out: &mut Vec<f32>) -> Result<(), AudioError> {
        let frames = interleaved.len() / self.channels;
        self.frames_in += frames as u64;
        let gain = self.gain;
        let mono = interleaved
            .chunks_exact(self.channels)
            .map(|frame| frame.iter().sum::<f32>() * gain);
        let Some(inner) = &mut self.inner else {
            let before = out.len();
            out.extend(mono);
            self.frames_out += (out.len() - before) as u64;
            return Ok(());
        };
        inner.pending.extend(mono);
        let before = out.len();
        inner.drain(out, false)?;
        self.frames_out += (out.len() - before) as u64;
        Ok(())
    }

    /// 残りを出し切る。以後の入力は新しい続きとして扱う（遅延の除去はしない）。
    pub fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), AudioError> {
        let expected = self.expected_output();
        let Some(inner) = &mut self.inner else {
            return Ok(());
        };
        let before = out.len();
        inner.drain(out, true)?;
        // 遅延分を出し切るまで無音を流す。
        let mut produced = self.frames_out + (out.len() - before) as u64;
        while produced < expected {
            let start = out.len();
            inner.process_chunk(out, Some(0))?;
            produced += (out.len() - start) as u64;
        }
        let excess = usize::try_from(produced - expected).unwrap_or(usize::MAX);
        out.truncate(out.len().saturating_sub(excess));
        self.frames_out = expected;
        Ok(())
    }

    /// 入力済みフレームに対応する出力の総フレーム数。
    fn expected_output(&self) -> u64 {
        (self.frames_in * u64::from(self.target)).div_ceil(u64::from(self.rate))
    }
}

/// 16 kHz への変換: mono に混ぜるか、チャンネルを分けたままにするか。
#[derive(Debug)]
pub enum Converter {
    Mono(Box<StreamResampler>),
    Channels(ChannelResampler),
}

impl Converter {
    /// `keep_channels` で 2 チャンネル以上なら分けたまま、そうでなければ mono にする。
    pub fn new(rate: u32, channels: u16, keep_channels: bool) -> Result<Self, AudioError> {
        if keep_channels && channels > 1 {
            ChannelResampler::new(rate, channels).map(Self::Channels)
        } else {
            StreamResampler::new(rate, channels).map(|r| Self::Mono(Box::new(r)))
        }
    }

    /// 出力のチャンネル数（インターリーブ）。
    #[must_use]
    pub fn output_channels(&self) -> u16 {
        match self {
            Self::Mono(_) => 1,
            Self::Channels(r) => r.channels(),
        }
    }

    pub fn process(&mut self, interleaved: &[f32], out: &mut Vec<f32>) -> Result<(), AudioError> {
        match self {
            Self::Mono(r) => r.process(interleaved, out),
            Self::Channels(r) => r.process(interleaved, out),
        }
    }

    pub fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), AudioError> {
        match self {
            Self::Mono(r) => r.finish(out),
            Self::Channels(r) => r.finish(out),
        }
    }
}

/// チャンネルを混ぜずに 16 kHz へ変換する（多チャンネルの認識向け）。出力もインターリーブ。
/// 各チャンネルは同じ長さの入力を同じ変換に通すので、出力の長さはそろう。
#[derive(Debug)]
pub struct ChannelResampler {
    channels: Vec<StreamResampler>,
    split: Vec<f32>,
    outputs: Vec<Vec<f32>>,
}

impl ChannelResampler {
    pub fn new(rate: u32, channels: u16) -> Result<Self, AudioError> {
        Self::with_target(rate, channels, TARGET_RATE)
    }

    /// 出力を `target` Hz にする（録音ファイルの形式へ合わせる）。
    pub fn with_target(rate: u32, channels: u16, target: u32) -> Result<Self, AudioError> {
        if channels == 0 {
            return Err(AudioError::Format(tr!("audioResample.withTarget3").into()));
        }
        Ok(Self {
            channels: (0..channels)
                .map(|_| StreamResampler::with_target(rate, 1, target))
                .collect::<Result<_, _>>()?,
            split: Vec::new(),
            outputs: vec![Vec::new(); usize::from(channels)],
        })
    }

    #[must_use]
    pub fn channels(&self) -> u16 {
        u16::try_from(self.channels.len()).unwrap_or(u16::MAX)
    }

    /// インターリーブの入力を渡し、出せる分の 16 kHz（インターリーブ）を `out` へ追記する。
    pub fn process(&mut self, interleaved: &[f32], out: &mut Vec<f32>) -> Result<(), AudioError> {
        let n = self.channels.len();
        for (index, resampler) in self.channels.iter_mut().enumerate() {
            self.split.clear();
            self.split
                .extend(interleaved.chunks_exact(n).map(|frame| frame[index]));
            resampler.process(&self.split, &mut self.outputs[index])?;
        }
        self.interleave(out);
        Ok(())
    }

    /// 残りを出し切る。
    pub fn finish(&mut self, out: &mut Vec<f32>) -> Result<(), AudioError> {
        for (resampler, output) in self.channels.iter_mut().zip(&mut self.outputs) {
            resampler.finish(output)?;
        }
        self.interleave(out);
        Ok(())
    }

    fn interleave(&mut self, out: &mut Vec<f32>) {
        let frames = self.outputs.iter().map(Vec::len).min().unwrap_or(0);
        out.reserve(frames * self.outputs.len());
        for i in 0..frames {
            out.extend(self.outputs.iter().map(|channel| channel[i]));
        }
        for channel in &mut self.outputs {
            channel.drain(..frames);
        }
    }
}

impl Inner {
    /// 溜まった入力をチャンク単位で処理する。`last` なら端数も無音で埋めて処理する。
    fn drain(&mut self, out: &mut Vec<f32>, last: bool) -> Result<(), AudioError> {
        let need = self.fft.input_frames_next();
        let mut pending = std::mem::take(&mut self.pending);
        let mut consumed = 0;
        let mut result = Ok(());
        while result.is_ok() && pending.len() - consumed >= need {
            result = self.run(&pending[consumed..consumed + need], need, None, out);
            consumed += need;
        }
        pending.drain(..consumed);
        if result.is_ok() && last && !pending.is_empty() {
            let partial = pending.len();
            pending.resize(need, 0.0);
            result = self.run(&pending, need, Some(partial), out);
            pending.clear();
        }
        self.pending = pending;
        result
    }

    /// 無音（`partial_len = 0`）を1チャンク処理する。
    fn process_chunk(
        &mut self,
        out: &mut Vec<f32>,
        partial: Option<usize>,
    ) -> Result<(), AudioError> {
        let need = self.fft.input_frames_next();
        let silence = vec![0.0; need];
        self.run(&silence, need, partial, out)
    }

    fn run(
        &mut self,
        input: &[f32],
        frames: usize,
        partial: Option<usize>,
        out: &mut Vec<f32>,
    ) -> Result<(), AudioError> {
        let error = |e: &dyn std::fmt::Display| AudioError::Format(tr!("audioResample.run", e = e));
        let adapter = InterleavedSlice::new(input, 1, frames).map_err(|e| error(&e))?;
        let capacity = self.output.len();
        let mut output =
            InterleavedSlice::new_mut(&mut self.output, 1, capacity).map_err(|e| error(&e))?;
        let indexing = Indexing {
            input_offset: 0,
            output_offset: 0,
            partial_len: partial,
            active_channels_mask: None,
        };
        let (_, written) = self
            .fft
            .process_into_buffer(&adapter, &mut output, Some(&indexing))
            .map_err(|e| error(&e))?;
        let skip = self.skip.min(written);
        self.skip -= skip;
        out.extend_from_slice(&self.output[skip..written]);
        Ok(())
    }
}

/// 音声全体を一度に変換する（取り込み用）。
pub fn to_target_rate(
    interleaved: &[f32],
    rate: u32,
    channels: u16,
) -> Result<Vec<f32>, AudioError> {
    let mut resampler = StreamResampler::new(rate, channels)?;
    let frames = interleaved.len() / usize::from(channels);
    let mut out = Vec::with_capacity(frames * TARGET_RATE as usize / rate as usize + 1024);
    resampler.process(interleaved, &mut out)?;
    resampler.finish(&mut out)?;
    Ok(out)
}

#[cfg(test)]
#[allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss
)]
mod tests {
    use super::*;

    fn sine(rate: u32, hz: f32, seconds: f32) -> Vec<f32> {
        let n = (rate as f32 * seconds) as usize;
        (0..n)
            .map(|i| (2.0 * std::f32::consts::PI * hz * i as f32 / rate as f32).sin() * 0.5)
            .collect()
    }

    /// 単一周波数の正弦波に最もよく合う位相差（サンプル）を求める代わりに、
    /// 期待波形との相関で時間軸のずれを確かめる。
    fn correlation(a: &[f32], b: &[f32]) -> f32 {
        let n = a.len().min(b.len());
        let dot: f32 = a[..n].iter().zip(&b[..n]).map(|(x, y)| x * y).sum();
        let na: f32 = a[..n].iter().map(|x| x * x).sum::<f32>().sqrt();
        let nb: f32 = b[..n].iter().map(|x| x * x).sum::<f32>().sqrt();
        dot / (na * nb)
    }

    #[test]
    fn output_length_follows_the_ratio() {
        for rate in [8_000, 22_050, 44_100, 48_000] {
            let input = sine(rate, 440.0, 1.3);
            let out = to_target_rate(&input, rate, 1).unwrap();
            let expected = (input.len() as u64 * 16_000).div_ceil(u64::from(rate));
            assert_eq!(out.len() as u64, expected, "{rate} Hz");
        }
    }

    #[test]
    fn output_is_time_aligned_with_the_input() {
        let out = to_target_rate(&sine(48_000, 440.0, 1.0), 48_000, 1).unwrap();
        let expected = sine(16_000, 440.0, 1.0);
        // 端の過渡を除き、ずらし量ごとの相関が最大になるのが 0 であること（1 サンプル未満のずれは許す）。
        let lag_corr =
            |lag: usize| correlation(&out[400 + lag..15_600], &expected[400..15_600 - lag]);
        let lead_corr =
            |lead: usize| correlation(&out[400..15_600 - lead], &expected[400 + lead..15_600]);
        let at_zero = lag_corr(0);
        assert!(at_zero > 0.995, "相関 {at_zero}");
        for shift in 1..4 {
            assert!(
                lag_corr(shift) < at_zero && lead_corr(shift) < at_zero,
                "ずれ {shift}"
            );
        }
    }

    #[test]
    fn streaming_in_small_pieces_matches_one_shot() {
        let input = sine(44_100, 300.0, 0.8);
        let whole = to_target_rate(&input, 44_100, 1).unwrap();
        let mut resampler = StreamResampler::new(44_100, 1).unwrap();
        let mut pieces = Vec::new();
        for piece in input.chunks(333) {
            resampler.process(piece, &mut pieces).unwrap();
        }
        resampler.finish(&mut pieces).unwrap();
        assert_eq!(pieces.len(), whole.len());
        let diff = pieces
            .iter()
            .zip(&whole)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(diff < 1e-4, "差 {diff}");
    }

    #[test]
    fn stereo_is_mixed_down_and_16k_passes_through() {
        let stereo: Vec<f32> = [0.2, 0.4].repeat(1000);
        let out = to_target_rate(&stereo, 16_000, 2).unwrap();
        assert_eq!(out.len(), 1000);
        assert!(out.iter().all(|v| (v - 0.3).abs() < 1e-6));
    }

    #[test]
    fn invalid_format_is_rejected() {
        assert!(StreamResampler::new(0, 1).is_err());
        assert!(StreamResampler::new(48_000, 0).is_err());
    }

    #[test]
    fn channels_stay_apart_and_match_mono_conversion() {
        let left = sine(48_000, 300.0, 0.5);
        let right: Vec<f32> = left.iter().map(|v| v * 0.25).collect();
        let stereo: Vec<f32> = left
            .iter()
            .zip(&right)
            .flat_map(|(l, r)| [*l, *r])
            .collect();
        let mut resampler = ChannelResampler::new(48_000, 2).unwrap();
        let mut out = Vec::new();
        for piece in stereo.chunks(2 * 777) {
            resampler.process(piece, &mut out).unwrap();
        }
        resampler.finish(&mut out).unwrap();
        let mono_left = to_target_rate(&left, 48_000, 1).unwrap();
        assert_eq!(out.len(), mono_left.len() * 2);
        for (i, frame) in out.chunks_exact(2).enumerate() {
            assert!((frame[0] - mono_left[i]).abs() < 1e-4);
            assert!((frame[1] - mono_left[i] * 0.25).abs() < 1e-4);
        }
    }
}
