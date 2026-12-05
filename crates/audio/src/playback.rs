//! 再生の信号処理（デバイスに依存しない部分）: 範囲ループ、速度、出力形式への変換。
//!
//! - 読み込みは再生位置の周辺だけ（[`AudioReader`] から小さな単位で読む）。
//! - 速度は線形補間で変える（音程も変わる。音程保持は実測後に決める, 基本仕様 16.21.6）。
//! - Segment ループは範囲の終わりで範囲の先頭へ戻る。前後に無音を足さない（16.22.4 #19）。

use crate::AudioError;
use crate::reader::AudioReader;

/// 1 回に読み込むフレーム数（約 0.1〜0.2 秒）。
const READ_FRAMES: usize = 8_192;

/// 再生範囲。`looping` なら終わりで先頭へ戻り、そうでなければ終わりで止まる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlayRange {
    pub start: u64,
    pub end: u64,
    pub looping: bool,
}

/// 描画した区間の情報。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rendered {
    /// 描画した出力フレーム数。
    pub frames: usize,
    /// 描画の最初のフレームに対応する元の音声の位置。
    pub source_start: u64,
    /// 範囲の終わりに達して止まった（ループしない範囲）。
    pub ended: bool,
}

/// 元の音声を出力形式（サンプルレート・チャンネル数）へ変換しながら描画する。
pub struct Renderer {
    reader: Box<dyn AudioReader>,
    out_rate: u32,
    out_channels: usize,
    range: PlayRange,
    /// 元の音声の位置（小数部は補間用）。
    position: f64,
    speed: f64,
    /// 読み込み済みの音声（出力のチャンネル配置に変換済み）と、その先頭位置。
    buffer: Vec<f32>,
    buffer_start: u64,
}

impl std::fmt::Debug for Renderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Renderer")
            .field("out_rate", &self.out_rate)
            .field("out_channels", &self.out_channels)
            .field("range", &self.range)
            .field("position", &self.position)
            .field("speed", &self.speed)
            .finish_non_exhaustive()
    }
}

impl Renderer {
    pub fn new(
        reader: Box<dyn AudioReader>,
        out_rate: u32,
        out_channels: u16,
        range: PlayRange,
    ) -> Result<Self, AudioError> {
        if out_rate == 0 || out_channels == 0 {
            return Err(AudioError::Format("出力形式が不正です。".into()));
        }
        let mut renderer = Self {
            reader,
            out_rate,
            out_channels: usize::from(out_channels),
            range: PlayRange {
                start: 0,
                end: 0,
                looping: false,
            },
            position: 0.0,
            speed: 1.0,
            buffer: Vec::new(),
            buffer_start: 0,
        };
        renderer.set_range(range, true);
        Ok(renderer)
    }

    pub fn source_frames(&self) -> u64 {
        self.reader.frames()
    }

    pub fn range(&self) -> PlayRange {
        self.range
    }

    /// 元の音声の現在位置。
    pub fn position(&self) -> u64 {
        to_frame(self.position)
    }

    /// 範囲を変える。`restart` なら範囲の先頭から、そうでなければ今の位置が範囲内なら続ける。
    pub fn set_range(&mut self, range: PlayRange, restart: bool) {
        let end = range.end.min(self.reader.frames());
        let start = range.start.min(end);
        self.range = PlayRange {
            start,
            end,
            looping: range.looping,
        };
        let inside = (start..end).contains(&self.position());
        if restart || !inside {
            self.position = to_f64(start);
        }
    }

    /// 範囲内で位置を移す（範囲外は範囲の端へ寄せる）。
    pub fn seek(&mut self, position: u64) {
        let clamped = position.clamp(
            self.range.start,
            self.range.end.saturating_sub(1).max(self.range.start),
        );
        self.position = to_f64(clamped);
    }

    /// 再生速度（1.0 = 等速）。
    pub fn set_speed(&mut self, speed: f32) {
        self.speed = f64::from(speed).clamp(0.1, 10.0);
    }

    /// 元の音声の 1 フレームに対する出力の進み（元の音声のフレーム / 出力 1 フレーム）。
    pub fn step(&self) -> f64 {
        f64::from(self.reader.sample_rate()) * self.speed / f64::from(self.out_rate)
    }

    /// 最大 `frames` 出力フレームを `out` へ追記する。
    pub fn render(&mut self, frames: usize, out: &mut Vec<f32>) -> Result<Rendered, AudioError> {
        let source_start = self.position();
        let step = self.step();
        let channels = self.out_channels;
        let (start, end) = (self.range.start, self.range.end);
        let mut written = 0;
        let mut ended = false;
        while written < frames {
            if self.position >= to_f64(end) {
                if self.range.looping && end > start {
                    self.position = to_f64(start);
                } else {
                    ended = true;
                    break;
                }
            }
            let index = to_frame(self.position);
            let next = (index + 1).min(end.saturating_sub(1));
            if !self.ensure(index, next)? {
                ended = true;
                break;
            }
            #[allow(clippy::cast_possible_truncation)] // 0 以上 1 未満
            let frac = (self.position - to_f64(index)) as f32;
            let a = self.frame_offset(index);
            let b = self.frame_offset(next);
            for c in 0..channels {
                let x = self.buffer[a + c];
                let y = self.buffer[b + c];
                out.push(x + (y - x) * frac);
            }
            written += 1;
            self.position += step;
        }
        Ok(Rendered {
            frames: written,
            source_start,
            ended,
        })
    }

    fn frame_offset(&self, frame: u64) -> usize {
        usize::try_from(frame - self.buffer_start).unwrap_or(usize::MAX) * self.out_channels
    }

    fn buffered(&self, frame: u64) -> bool {
        let len = (self.buffer.len() / self.out_channels) as u64;
        frame >= self.buffer_start && frame < self.buffer_start + len
    }

    /// `index` と `next` が読み込み済みになるようにする。読めなければ `false`。
    fn ensure(&mut self, index: u64, next: u64) -> Result<bool, AudioError> {
        if self.buffered(index) && self.buffered(next) {
            return Ok(true);
        }
        let mut raw = Vec::with_capacity(READ_FRAMES * usize::from(self.reader.channels()));
        let read = self.reader.read_at(index, READ_FRAMES, &mut raw)?;
        if read == 0 {
            return Ok(false);
        }
        self.buffer.clear();
        map_channels(
            &raw,
            usize::from(self.reader.channels()),
            self.out_channels,
            &mut self.buffer,
        );
        self.buffer_start = index;
        Ok(self.buffered(index) && self.buffered(next))
    }
}

/// 元のチャンネル配置を出力の配置へ写す（mono → 全チャンネル、多 → mono は平均、それ以外は対応する番号）。
fn map_channels(input: &[f32], from: usize, to: usize, out: &mut Vec<f32>) {
    for frame in input.chunks_exact(from) {
        if from == to {
            out.extend_from_slice(frame);
        } else if to == 1 {
            out.push(
                frame.iter().sum::<f32>() / f32::from(u16::try_from(from).unwrap_or(u16::MAX)),
            );
        } else if from == 1 {
            out.extend(std::iter::repeat_n(frame[0], to));
        } else {
            out.extend((0..to).map(|c| frame[c.min(from - 1)]));
        }
    }
}

#[allow(clippy::cast_precision_loss)] // 2^53 フレーム（数千年分）までは正確
fn to_f64(frame: u64) -> f64 {
    frame as f64
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn to_frame(position: f64) -> u64 {
    position.max(0.0).floor() as u64
}

#[cfg(test)]
#[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
mod tests {
    use super::*;

    /// 値 = フレーム番号 の mono 音声（メモリ上）。読んだ範囲を記録する。
    struct Ramp {
        rate: u32,
        frames: u64,
        reads: std::sync::Arc<std::sync::Mutex<Vec<(u64, usize)>>>,
    }

    impl AudioReader for Ramp {
        fn sample_rate(&self) -> u32 {
            self.rate
        }
        fn channels(&self) -> u16 {
            1
        }
        fn frames(&self) -> u64 {
            self.frames
        }
        fn read_at(
            &mut self,
            start: u64,
            max: usize,
            out: &mut Vec<f32>,
        ) -> Result<usize, AudioError> {
            let n = usize::try_from(self.frames.saturating_sub(start))
                .unwrap()
                .min(max);
            out.extend((start..start + n as u64).map(|i| i as f32));
            self.reads.lock().unwrap().push((start, n));
            Ok(n)
        }
    }

    fn renderer(
        rate: u32,
        frames: u64,
        out_rate: u32,
        channels: u16,
        range: PlayRange,
    ) -> Renderer {
        let reader = Ramp {
            rate,
            frames,
            reads: std::sync::Arc::default(),
        };
        Renderer::new(Box::new(reader), out_rate, channels, range).unwrap()
    }

    #[test]
    fn loops_inside_the_segment_without_extra_silence() {
        let range = PlayRange {
            start: 100,
            end: 110,
            looping: true,
        };
        let mut r = renderer(16_000, 1_000, 16_000, 1, range);
        let mut out = Vec::new();
        let info = r.render(25, &mut out).unwrap();
        assert_eq!(info.source_start, 100);
        assert!(!info.ended);
        let expected: Vec<f32> = (0..25).map(|i| (100 + i % 10) as f32).collect();
        assert_eq!(out, expected);
    }

    #[test]
    fn plain_range_stops_at_the_end() {
        let range = PlayRange {
            start: 990,
            end: 2_000,
            looping: false,
        };
        let mut r = renderer(16_000, 1_000, 16_000, 2, range);
        let mut out = Vec::new();
        let info = r.render(50, &mut out).unwrap();
        assert_eq!((info.frames, info.ended), (10, true));
        // mono は両チャンネルへ写す。
        assert_eq!(&out[..4], &[990.0, 990.0, 991.0, 991.0]);
    }

    #[test]
    fn speed_and_output_rate_change_the_step() {
        let range = PlayRange {
            start: 0,
            end: 100_000,
            looping: false,
        };
        // 16 kHz → 48 kHz 出力の 2 倍速: 元の 1 フレームあたり出力 1.5 フレーム。
        let mut r = renderer(16_000, 100_000, 48_000, 1, range);
        r.set_speed(2.0);
        let mut out = Vec::new();
        r.render(3, &mut out).unwrap();
        assert_eq!(out, [0.0, 2.0 / 3.0, 4.0 / 3.0]);
        r.render(4_800, &mut Vec::new()).unwrap();
        assert!((3_201..=3_202).contains(&r.position()), "{}", r.position());
    }

    #[test]
    fn changing_range_keeps_position_when_inside() {
        let range = PlayRange {
            start: 0,
            end: 1_000,
            looping: true,
        };
        let mut r = renderer(16_000, 5_000, 16_000, 1, range);
        r.render(500, &mut Vec::new()).unwrap();
        // 範囲が伸びただけ（Segment の編集など）なら続きから。
        r.set_range(
            PlayRange {
                start: 0,
                end: 2_000,
                looping: true,
            },
            false,
        );
        assert_eq!(r.position(), 500);
        // 別の Segment へ切り替えたら、その先頭から（16.21.6）。
        r.set_range(
            PlayRange {
                start: 3_000,
                end: 4_000,
                looping: true,
            },
            false,
        );
        assert_eq!(r.position(), 3_000);
        r.seek(3_500);
        assert_eq!(r.position(), 3_500);
        r.seek(10);
        assert_eq!(r.position(), 3_000);
    }

    #[test]
    fn reads_only_around_the_position() {
        let reads = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let reader = Ramp {
            rate: 16_000,
            frames: 10_000_000,
            reads: std::sync::Arc::clone(&reads),
        };
        let range = PlayRange {
            start: 5_000_000,
            end: 5_100_000,
            looping: true,
        };
        let mut r = Renderer::new(Box::new(reader), 16_000, 1, range).unwrap();
        r.render(20_000, &mut Vec::new()).unwrap();
        let reads = reads.lock().unwrap();
        assert!(
            reads
                .iter()
                .all(|(start, n)| *start >= 5_000_000 && *n <= READ_FRAMES)
        );
        assert!(reads.len() <= 4, "{reads:?}");
    }
}
