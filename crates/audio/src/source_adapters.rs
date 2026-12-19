//! 録音の音源に重ねる部品（UX-06）: 使うチャンネルだけを取り出す、入力レベルを測る。

use std::time::{Duration, Instant};

use crate::AudioError;
use crate::recorder::{Source, SourceRead};
use crate::resample::StreamResampler;

/// 使うチャンネルだけを取り出す音源。録音ファイルにも選んだチャンネルだけが残る。
pub struct PickChannels {
    inner: Box<dyn Source>,
    pick: Vec<usize>,
    raw: Vec<f32>,
}

impl std::fmt::Debug for PickChannels {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PickChannels")
            .field("pick", &self.pick)
            .finish_non_exhaustive()
    }
}

impl PickChannels {
    /// `channels` は 0 始まりの番号（重なりは除き、順はそのまま）。空・範囲外なら失敗。
    pub fn new(inner: Box<dyn Source>, channels: &[u16]) -> Result<Self, String> {
        let total = inner.channels();
        let mut pick: Vec<usize> = Vec::new();
        for &c in channels {
            if c >= total {
                return Err(format!(
                    "入力チャンネル {} はありません（このデバイスは {total} チャンネル）。",
                    c + 1
                ));
            }
            if !pick.contains(&usize::from(c)) {
                pick.push(usize::from(c));
            }
        }
        if pick.is_empty() {
            return Err("使う入力チャンネルを 1 つ以上選んでください。".into());
        }
        Ok(Self {
            inner,
            pick,
            raw: Vec::new(),
        })
    }
}

impl Source for PickChannels {
    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }

    fn channels(&self) -> u16 {
        u16::try_from(self.pick.len()).unwrap_or(u16::MAX)
    }

    fn device_name(&self) -> Option<String> {
        self.inner.device_name()
    }

    fn read(&mut self, out: &mut Vec<f32>, wait: Duration) -> SourceRead {
        self.raw.clear();
        let result = self.inner.read(&mut self.raw, wait);
        let total = usize::from(self.inner.channels().max(1));
        for frame in self.raw.chunks_exact(total) {
            out.extend(self.pick.iter().map(|&c| frame[c]));
        }
        result
    }

    fn stop(&mut self) {
        self.inner.stop();
    }

    fn dropped_frames(&self) -> u64 {
        self.inner.dropped_frames()
    }
}

/// レベルの下限（無音）。
pub const SILENCE_DBFS: f32 = -120.0;

/// チャンネルごとのピークを dBFS にする。
#[must_use]
pub fn peak_dbfs(peaks: &[f32]) -> Vec<f32> {
    peaks
        .iter()
        .map(|&p| {
            if p <= 0.0 {
                SILENCE_DBFS
            } else {
                (20.0 * p.log10()).max(SILENCE_DBFS)
            }
        })
        .collect()
}

/// 読んだ音声のチャンネル別ピークを、`interval` ごとに dBFS で知らせる音源。
pub struct Metered {
    inner: Box<dyn Source>,
    on_level: Box<dyn FnMut(Vec<f32>) + Send>,
    interval: Duration,
    last: Instant,
    peaks: Vec<f32>,
}

impl std::fmt::Debug for Metered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Metered")
            .field("interval", &self.interval)
            .finish_non_exhaustive()
    }
}

impl Metered {
    pub fn new(
        inner: Box<dyn Source>,
        interval: Duration,
        on_level: Box<dyn FnMut(Vec<f32>) + Send>,
    ) -> Self {
        let channels = usize::from(inner.channels().max(1));
        Self {
            inner,
            on_level,
            interval,
            last: Instant::now(),
            peaks: vec![0.0; channels],
        }
    }
}

impl Source for Metered {
    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }

    fn channels(&self) -> u16 {
        self.inner.channels()
    }

    fn device_name(&self) -> Option<String> {
        self.inner.device_name()
    }

    fn read(&mut self, out: &mut Vec<f32>, wait: Duration) -> SourceRead {
        let start = out.len();
        let result = self.inner.read(out, wait);
        let channels = self.peaks.len();
        for frame in out[start..].chunks_exact(channels) {
            for (peak, v) in self.peaks.iter_mut().zip(frame) {
                *peak = peak.max(v.abs());
            }
        }
        if self.last.elapsed() >= self.interval {
            self.last = Instant::now();
            (self.on_level)(peak_dbfs(&self.peaks));
            self.peaks.iter_mut().for_each(|p| *p = 0.0);
        }
        result
    }

    fn stop(&mut self) {
        self.inner.stop();
    }

    fn dropped_frames(&self) -> u64 {
        self.inner.dropped_frames()
    }
}

/// 音源を決まったサンプルレート・チャンネル数に合わせる（録音の途中でデバイスが替わったとき、
/// 録音ファイルの形式のまま書き続けるため）。形式が違えば mono に混ぜて変換し、各チャンネルへ同じ音を置く。
pub struct Conform {
    inner: Box<dyn Source>,
    rate: u32,
    channels: u16,
    resampler: StreamResampler,
    raw: Vec<f32>,
    mono: Vec<f32>,
}

impl std::fmt::Debug for Conform {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Conform")
            .field("rate", &self.rate)
            .field("channels", &self.channels)
            .finish_non_exhaustive()
    }
}

impl Conform {
    /// 形式が同じならそのまま返す。
    pub fn wrap(
        inner: Box<dyn Source>,
        rate: u32,
        channels: u16,
    ) -> Result<Box<dyn Source>, AudioError> {
        if inner.sample_rate() == rate && inner.channels() == channels {
            return Ok(inner);
        }
        if channels == 0 {
            return Err(AudioError::Format("0 チャンネルは扱えません。".into()));
        }
        let resampler = StreamResampler::with_target(inner.sample_rate(), inner.channels(), rate)?;
        Ok(Box::new(Self {
            inner,
            rate,
            channels,
            resampler,
            raw: Vec::new(),
            mono: Vec::new(),
        }))
    }
}

impl Source for Conform {
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn device_name(&self) -> Option<String> {
        self.inner.device_name()
    }

    fn read(&mut self, out: &mut Vec<f32>, wait: Duration) -> SourceRead {
        self.raw.clear();
        let read = self.inner.read(&mut self.raw, wait);
        self.mono.clear();
        if let Err(e) = self.resampler.process(&self.raw, &mut self.mono) {
            return SourceRead::Failed(e.to_string());
        }
        out.reserve(self.mono.len() * usize::from(self.channels));
        for &sample in &self.mono {
            out.extend(std::iter::repeat_n(sample, usize::from(self.channels)));
        }
        read
    }

    fn stop(&mut self) {
        self.inner.stop();
    }

    fn dropped_frames(&self) -> u64 {
        let rate = u64::from(self.inner.sample_rate().max(1));
        self.inner.dropped_frames() * u64::from(self.rate) / rate
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// 決まった音声を 1 度だけ返す音源。
    struct Fixed {
        channels: u16,
        data: Option<Vec<f32>>,
    }

    impl Source for Fixed {
        fn sample_rate(&self) -> u32 {
            16_000
        }
        fn channels(&self) -> u16 {
            self.channels
        }
        fn read(&mut self, out: &mut Vec<f32>, _: Duration) -> SourceRead {
            match self.data.take() {
                Some(data) => {
                    out.extend(data);
                    SourceRead::Ok
                }
                None => SourceRead::Ended,
            }
        }
        fn stop(&mut self) {}
    }

    fn fixed(channels: u16, data: Vec<f32>) -> Box<dyn Source> {
        Box::new(Fixed {
            channels,
            data: Some(data),
        })
    }

    #[test]
    fn 選んだチャンネルだけを取り出す() {
        let mut picked =
            PickChannels::new(fixed(3, vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0]), &[2, 0, 2]).unwrap();
        assert_eq!(picked.channels(), 2);
        let mut out = Vec::new();
        picked.read(&mut out, Duration::ZERO);
        assert_eq!(out, vec![3.0, 1.0, 6.0, 4.0]);
        assert!(PickChannels::new(fixed(2, Vec::new()), &[2]).is_err());
        assert!(PickChannels::new(fixed(2, Vec::new()), &[]).is_err());
    }

    #[test]
    fn チャンネル別のピークを_dbfs_で知らせる() {
        let levels = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&levels);
        let mut metered = Metered::new(
            fixed(2, vec![0.5, 0.0, -1.0, 0.0]),
            Duration::ZERO,
            Box::new(move |l| sink.lock().unwrap().push(l)),
        );
        let mut out = Vec::new();
        metered.read(&mut out, Duration::ZERO);
        assert_eq!(out.len(), 4);
        let levels = levels.lock().unwrap();
        assert_eq!(levels.len(), 1);
        assert!(levels[0][0].abs() < 1e-4);
        assert!((levels[0][1] - SILENCE_DBFS).abs() < f32::EPSILON);
    }
}
