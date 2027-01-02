//! 録音の音源に重ねる部品（UX-06）: 使うチャンネルだけを取り出す、入力レベルを測る。

use messages::tr;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::time::{Duration, Instant};

use crate::AudioError;
use crate::recorder::{Source, SourceNotice, SourceRead};
use crate::resample::ChannelResampler;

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
                return Err(tr!(
                    "audioSourceAdapters.pickChannelsNew",
                    c = u32::from(c) + 1,
                    total = total
                ));
            }
            if !pick.contains(&usize::from(c)) {
                pick.push(usize::from(c));
            }
        }
        if pick.is_empty() {
            return Err(tr!("audioSourceAdapters.pickChannelsNew2").into());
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

    fn take_notice(&mut self) -> Option<SourceNotice> {
        self.inner.take_notice()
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

    fn take_notice(&mut self) -> Option<SourceNotice> {
        self.inner.take_notice()
    }
}

/// 音源を決まったサンプルレート・チャンネル数に合わせる。
///
/// 録音を決まったレートで残すときと、録音の途中でデバイスが替わって録音ファイルの形式のまま
/// 書き続けるときに使う。チャンネル数が同じなら分けたまま変換し、違えば mono に混ぜて
/// 各チャンネルへ同じ音を置く。
pub struct Conform {
    inner: Box<dyn Source>,
    rate: u32,
    channels: u16,
    /// 1 チャンネルなら mono に混ぜた音、それ以外は `channels` と同じ数。
    resampler: ChannelResampler,
    mix: bool,
    raw: Vec<f32>,
    converted: Vec<f32>,
    /// 出力の大きさの上限。変換の波打ちで、元の音に無い大きさ（±1.0 超）を作らない。
    limit: f32,
    stopping: bool,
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
            return Err(AudioError::Format(tr!("audioSourceAdapters.wrap").into()));
        }
        let mix = inner.channels() != channels;
        let resampler = ChannelResampler::with_target(
            inner.sample_rate(),
            if mix { 1 } else { channels },
            rate,
        )?;
        Ok(Box::new(Self {
            inner,
            rate,
            channels,
            resampler,
            mix,
            raw: Vec::new(),
            converted: Vec::new(),
            limit: 1.0,
            stopping: false,
        }))
    }

    /// 読んだ音を変換して `out` へ足す。`last` なら変換器に残った分も出し切る。
    fn convert(&mut self, out: &mut Vec<f32>, last: bool) -> Result<(), AudioError> {
        self.limit = self.raw.iter().fold(self.limit, |max, s| max.max(s.abs()));
        self.converted.clear();
        if self.mix {
            let from = usize::from(self.inner.channels().max(1));
            let gain = 1.0 / f32::from(self.inner.channels().max(1));
            let mono: Vec<f32> = self
                .raw
                .chunks_exact(from)
                .map(|frame| frame.iter().sum::<f32>() * gain)
                .collect();
            self.resampler.process(&mono, &mut self.converted)?;
        } else {
            self.resampler.process(&self.raw, &mut self.converted)?;
        }
        if last {
            self.resampler.finish(&mut self.converted)?;
        }
        let copies = if self.mix {
            usize::from(self.channels)
        } else {
            1
        };
        out.reserve(self.converted.len() * copies);
        for sample in &self.converted {
            let sample = sample.clamp(-self.limit, self.limit);
            out.extend(std::iter::repeat_n(sample, copies));
        }
        Ok(())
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
        let before = out.len();
        loop {
            self.raw.clear();
            let (inner, raw) = (&mut self.inner, &mut self.raw);
            let mut read = match catch_unwind(AssertUnwindSafe(|| inner.read(raw, wait))) {
                Ok(read) => read,
                Err(panic) => {
                    // 音源が異常終了しても、書きかけと変換器に残った分は録音スレッドへ渡す。
                    let _ = self.convert(out, true);
                    resume_unwind(panic);
                }
            };
            // 止めた後に何も届かなければ終わり（録音スレッドと同じ判定）。
            if self.stopping && read == SourceRead::Ok && self.raw.is_empty() {
                read = SourceRead::Ended;
            }
            if let Err(e) = self.convert(out, read != SourceRead::Ok) {
                return SourceRead::Failed(e.to_string());
            }
            // 止めた後の「0 件」は終わりの合図になる。変換器に溜まっただけのときは読み続ける。
            if self.stopping && read == SourceRead::Ok && out.len() == before {
                continue;
            }
            return read;
        }
    }

    fn stop(&mut self) {
        self.stopping = true;
        self.inner.stop();
    }

    fn dropped_frames(&self) -> u64 {
        let rate = u64::from(self.inner.sample_rate().max(1));
        self.inner.dropped_frames() * u64::from(self.rate) / rate
    }

    fn take_notice(&mut self) -> Option<SourceNotice> {
        self.inner.take_notice()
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

    /// 48 kHz の音を 10 ms ずつ返す音源（変換器の 1 回分より短い）。
    struct Chunks {
        channels: u16,
        data: Vec<f32>,
        at: usize,
    }

    impl Source for Chunks {
        fn sample_rate(&self) -> u32 {
            48_000
        }
        fn channels(&self) -> u16 {
            self.channels
        }
        fn read(&mut self, out: &mut Vec<f32>, _: Duration) -> SourceRead {
            let end = (self.at + 480 * usize::from(self.channels)).min(self.data.len());
            out.extend_from_slice(&self.data[self.at..end]);
            self.at = end;
            SourceRead::Ok
        }
        fn stop(&mut self) {}
    }

    /// 録音スレッドと同じく、止めた後は「0 件」か `Ended` まで読む。
    fn read_stopped(source: &mut dyn Source) -> Vec<f32> {
        source.stop();
        let mut all = Vec::new();
        loop {
            let before = all.len();
            let read = source.read(&mut all, Duration::ZERO);
            if read != SourceRead::Ok || all.len() == before {
                return all;
            }
        }
    }

    #[test]
    #[allow(clippy::cast_precision_loss)]
    fn 左右を分けたまま_16k_にし止めた後の残りも出し切る() {
        let frames = 48_000 + 100;
        let tone = |i: usize, rate: f32| (i as f32 * 440.0 * std::f32::consts::TAU / rate).sin();
        let data = (0..frames)
            .flat_map(|i| [tone(i, 48_000.0) * 0.5, 0.0])
            .collect();
        let source = Box::new(Chunks {
            channels: 2,
            data,
            at: 0,
        });
        let mut source = Conform::wrap(source, 16_000, 2).unwrap();
        assert_eq!((source.sample_rate(), source.channels()), (16_000, 2));
        let out = read_stopped(source.as_mut());
        assert_eq!(out.len(), frames.div_ceil(3) * 2);
        for (i, frame) in out.chunks_exact(2).enumerate() {
            assert!(frame[1].abs() < 1e-6, "右に左の音が混ざらない");
            if (200..15_800).contains(&i) {
                // 変換の遅延の端数（1/3 サンプル）の分だけ差が出る。
                assert!((frame[0] - tone(i, 16_000.0) * 0.5).abs() < 0.04, "{i}");
            }
        }
    }

    /// 半端な長さを書いてから異常終了する 48 kHz の音源。
    struct Panics;

    impl Source for Panics {
        fn sample_rate(&self) -> u32 {
            48_000
        }
        fn channels(&self) -> u16 {
            1
        }
        fn read(&mut self, out: &mut Vec<f32>, _: Duration) -> SourceRead {
            out.extend([0.5; 300]);
            panic!("試験: 音源の異常終了");
        }
        fn stop(&mut self) {}
    }

    #[test]
    fn 音源が異常終了しても書きかけの音を渡す() {
        let mut source = Conform::wrap(Box::new(Panics), 16_000, 1).unwrap();
        let mut out = Vec::new();
        let read = catch_unwind(AssertUnwindSafe(|| source.read(&mut out, Duration::ZERO)));
        assert!(read.is_err());
        assert_eq!(out.len(), 100);
    }

    #[test]
    fn 変換で元の音より大きい値を作らない() {
        // 振り切れた矩形波。変換の波打ちで 1.0 を超えやすい。
        let square = |level: f32| -> Vec<f32> {
            (0..48_000)
                .map(|i| if i / 60 % 2 == 0 { level } else { -level })
                .collect()
        };
        for (level, limit) in [(1.0, 1.0), (1.5, 1.5)] {
            let source = Box::new(Chunks {
                channels: 1,
                data: square(level),
                at: 0,
            });
            let mut source = Conform::wrap(source, 16_000, 1).unwrap();
            let out = read_stopped(source.as_mut());
            let peak = out.iter().fold(0.0_f32, |max, s| max.max(s.abs()));
            assert!((peak - limit).abs() < 1e-6, "{level}: {peak}");
        }
    }
}
