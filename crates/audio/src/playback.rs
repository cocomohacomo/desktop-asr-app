//! 再生の信号処理（デバイスに依存しない部分）: 範囲ループ、速度、出力形式への変換。
//!
//! - 読み込みは再生位置の周辺だけ（[`AudioReader`] から小さな単位で読む）。
//! - 出力形式への変換は線形補間。等速以外では WSOLA で時間だけを伸縮し、音程は変えない
//!   （倍速で聞き直しても声が高くならない）。
//! - Segment ループは範囲の終わりで範囲の先頭へ戻る。前後に無音を足さない（16.22.4 #19）。

use crate::AudioError;
use crate::reader::AudioReader;
use messages::tr;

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
    /// 等速以外の時間伸縮（速度・範囲・位置を変えたら作り直す）。
    stretch: Option<Stretch>,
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
            return Err(AudioError::Format(tr!("audioPlayback.rendererNew").into()));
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
            stretch: None,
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

    /// 範囲を変える。`restart` なら範囲の先頭から、そうでなければ今鳴っている位置が範囲内なら続ける。
    pub fn set_range(&mut self, range: PlayRange, restart: bool) {
        let end = range.end.min(self.reader.frames());
        let start = range.start.min(end);
        let next = PlayRange {
            start,
            end,
            looping: range.looping,
        };
        // 時間伸縮の先読みは前の範囲で読んだもの（新しい範囲の外を含みうる）なので、
        // 鳴らしていないぶんを読み直す（REV5-002）。
        if next != self.range {
            self.rewind_unplayed();
        }
        self.range = next;
        let inside = (start..end).contains(&self.position());
        if restart || !inside {
            self.position = to_f64(start);
            self.stretch = None;
        }
    }

    /// 時間伸縮が先読みしてまだ鳴らしていないぶん、読み込み位置を戻して捨てる。
    /// 速度・範囲を変えるとき、先読みした音を飛ばさないために使う（REV5-001）。
    fn rewind_unplayed(&mut self) {
        let Some(stretch) = self.stretch.take() else {
            return;
        };
        let unit = f64::from(self.reader.sample_rate()) / f64::from(self.out_rate);
        let behind = stretch.pending_input(self.speed) * unit;
        // ループ再生では先読み中に範囲を複数周することがある。
        // 単純な clamp だと折り返し前の未再生区間を捨ててしまうため、
        // ループ長を法として巻き戻し位置を求める。
        if self.range.looping && self.range.end > self.range.start {
            let start = to_f64(self.range.start);
            let length = to_f64(self.range.end - self.range.start);
            self.position = start + (self.position - behind - start).rem_euclid(length);
        } else {
            self.position = (self.position - behind).max(to_f64(self.range.start));
        }
    }

    /// 範囲内で位置を移す（範囲外は範囲の端へ寄せる）。
    pub fn seek(&mut self, position: u64) {
        let clamped = position.clamp(
            self.range.start,
            self.range.end.saturating_sub(1).max(self.range.start),
        );
        self.position = to_f64(clamped);
        self.stretch = None;
    }

    /// 再生速度（1.0 = 等速）。
    pub fn set_speed(&mut self, speed: f32) {
        let speed = f64::from(speed).clamp(0.1, 10.0);
        if (speed - self.speed).abs() < f64::EPSILON {
            return;
        }
        // 先読みしたぶんは前の速度で数えるので、速度を変える前に戻す。
        self.rewind_unplayed();
        self.speed = speed;
    }

    /// 等速か（時間伸縮を使わない）。
    fn unity(&self) -> bool {
        (self.speed - 1.0).abs() < 1e-3
    }

    /// 元の音声の 1 フレームに対する出力の進み（元の音声のフレーム / 出力 1 フレーム）。
    pub fn step(&self) -> f64 {
        f64::from(self.reader.sample_rate()) * self.speed / f64::from(self.out_rate)
    }

    /// 最大 `frames` 出力フレームを `out` へ追記する。
    pub fn render(&mut self, frames: usize, out: &mut Vec<f32>) -> Result<Rendered, AudioError> {
        if self.unity() {
            let step = self.step();
            return self.render_linear(frames, step, out);
        }
        self.render_stretched(frames, out)
    }

    /// 等速で出力形式へ変換したものを、速度ぶん時間だけ縮める・伸ばす（音程は保つ）。
    fn render_stretched(
        &mut self,
        frames: usize,
        out: &mut Vec<f32>,
    ) -> Result<Rendered, AudioError> {
        let unit = f64::from(self.reader.sample_rate()) / f64::from(self.out_rate);
        let mut stretch = self
            .stretch
            .take()
            .unwrap_or_else(|| Stretch::new(self.out_rate, self.out_channels, self.speed));
        // 鳴らし始めの位置: 読み込み済みでまだ鳴っていないぶんだけ、読み込み位置より前。
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let behind = (stretch.pending_input(self.speed) * unit) as u64;
        let source_start = self.position().saturating_sub(behind).max(self.range.start);
        let mut scratch = Vec::new();
        let mut written = 0;
        let mut ended = false;
        while written < frames {
            if stretch.take_output(frames - written, out, &mut written) {
                continue;
            }
            if stretch.ready() {
                stretch.grain();
                continue;
            }
            if ended {
                break;
            }
            scratch.clear();
            let piece = self.render_linear(STRETCH_FEED, unit, &mut scratch)?;
            stretch.push(&scratch[..piece.frames * self.out_channels]);
            ended = piece.ended;
        }
        self.stretch = Some(stretch);
        Ok(Rendered {
            frames: written,
            source_start,
            ended: ended && written < frames,
        })
    }

    /// 元の音声を `step` ずつ進めて線形補間で描画する。
    fn render_linear(
        &mut self,
        frames: usize,
        step: f64,
        out: &mut Vec<f32>,
    ) -> Result<Rendered, AudioError> {
        let source_start = self.position();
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

/// 時間伸縮へ一度に渡す等速の出力フレーム数。
const STRETCH_FEED: usize = 2_048;

/// WSOLA（波形の似た位置を探して重ね合わせる時間伸縮）。入力・出力は出力形式のインターリーブ。
///
/// 出力は `hop` フレームずつ作る。粒は長さ `2 * hop` のハン窓で、半分ずつ重ねると和が 1 になる。
/// 次の粒の位置は、入力の名目の位置（`speed * hop` ずつ進む）の前後 `search` の中から、
/// 前の粒の自然な続きと最もよく重なる位置を選ぶ（つなぎ目の位相のずれ・ノイズを防ぐ）。
struct Stretch {
    channels: usize,
    hop: usize,
    search: usize,
    speed: f64,
    window: Vec<f32>,
    /// 入力（`input[0]` が保持している最初のフレーム）。
    input: Vec<f32>,
    /// 次の粒の名目の位置（`input` の先頭から）。
    nominal: f64,
    /// 前の粒の位置（`input` の先頭から）。
    previous: Option<usize>,
    /// 前の粒の後ろ半分（窓をかけたもの）。次の粒の前半と足す。
    tail: Vec<f32>,
    /// 作ったがまだ渡していない出力。
    output: Vec<f32>,
}

impl Stretch {
    fn new(rate: u32, channels: usize, speed: f64) -> Self {
        let rate = usize::try_from(rate).unwrap_or(48_000);
        // 粒は 30 ms（声の基本周期より十分長く、時間の分解能を損なわない長さ）、探す幅は ±8 ms。
        let hop = (rate * 15 / 1000).max(32);
        let search = (rate * 8 / 1000).max(8);
        #[allow(clippy::cast_precision_loss)] // 窓の長さは数千
        let window = (0..2 * hop)
            .map(|i| {
                let phase = std::f64::consts::PI * i as f64 / hop as f64;
                #[allow(clippy::cast_possible_truncation)]
                let w = (0.5 - 0.5 * phase.cos()) as f32;
                w
            })
            .collect();
        Self {
            channels,
            hop,
            search,
            speed,
            window,
            input: Vec::new(),
            nominal: 0.0,
            previous: None,
            tail: vec![0.0; hop * channels],
            output: Vec::new(),
        }
    }

    fn frames(&self) -> usize {
        self.input.len() / self.channels
    }

    fn push(&mut self, frames: &[f32]) {
        self.input.extend_from_slice(frames);
    }

    /// 読み込んだがまだ鳴らしていない入力の長さ（等速のフレーム）。鳴っている位置の見積もりに使う。
    #[allow(clippy::cast_precision_loss)]
    fn pending_input(&self, speed: f64) -> f64 {
        let unread = (self.frames() as f64 - self.nominal).max(0.0);
        unread + (self.output.len() / self.channels) as f64 * speed
    }

    /// 次の粒を作るだけの入力があるか。
    fn ready(&self) -> bool {
        self.nominal_start() + self.search + 2 * self.hop <= self.frames()
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    fn nominal_start(&self) -> usize {
        self.nominal.round().max(0.0) as usize
    }

    /// 出力があれば最大 `max` フレームを渡す。渡したら `true`。
    fn take_output(&mut self, max: usize, out: &mut Vec<f32>, written: &mut usize) -> bool {
        let available = self.output.len() / self.channels;
        if available == 0 {
            return false;
        }
        let n = available.min(max);
        out.extend(self.output.drain(..n * self.channels));
        *written += n;
        true
    }

    /// 粒を 1 つ重ね、`hop` フレームの出力を作る。`ready()` のときだけ呼ぶ。
    fn grain(&mut self) {
        let (hop, channels) = (self.hop, self.channels);
        let nominal = self.nominal_start();
        let at = match self.previous {
            None => nominal,
            Some(previous) => self.best_match(previous + hop, nominal),
        };
        // 最初の粒は前の粒が無いので、窓の立ち上がりをかけずにそのまま鳴らす。かけると
        // 速度・範囲・位置を変えるたびに 15 ms ほど無音から立ち上がり、音が途切れて聞こえる（S1-004）。
        let first = self.previous.is_none();
        for i in 0..hop {
            let w_head = if first { 1.0 } else { self.window[i] };
            let w_tail = self.window[hop + i];
            for c in 0..channels {
                let head = self.input[(at + i) * channels + c] * w_head;
                self.output.push(self.tail[i * channels + c] + head);
                self.tail[i * channels + c] = self.input[(at + hop + i) * channels + c] * w_tail;
            }
        }
        self.previous = Some(at);
        #[allow(clippy::cast_precision_loss)]
        let advance = self.speed * hop as f64;
        self.nominal += advance;
        self.discard_consumed();
    }

    /// `target`（前の粒の自然な続き）と最もよく重なる位置を `nominal ± search` から選ぶ。
    /// 計算を抑えるため、位置は 2 フレームおき・比べるのは 4 フレームおきの第 1 チャンネル。
    fn best_match(&self, target: usize, nominal: usize) -> usize {
        let channels = self.channels;
        let from = nominal.saturating_sub(self.search);
        let to = nominal + self.search;
        let mut best = (nominal, f32::MIN);
        for candidate in (from..=to).step_by(2) {
            let score: f32 = (0..self.hop)
                .step_by(4)
                .map(|i| {
                    self.input[(candidate + i) * channels] * self.input[(target + i) * channels]
                })
                .sum();
            if score > best.1 {
                best = (candidate, score);
            }
        }
        best.0
    }

    /// もう使わない先頭の入力を捨てる（前の粒より前で、次の名目の位置の探索範囲より前）。
    fn discard_consumed(&mut self) {
        let keep_from = self
            .previous
            .unwrap_or(0)
            .min(self.nominal_start().saturating_sub(self.search));
        if keep_from < 4 * self.hop {
            return;
        }
        self.input.drain(..keep_from * self.channels);
        self.previous = self.previous.map(|p| p - keep_from);
        #[allow(clippy::cast_precision_loss)]
        let shift = keep_from as f64;
        self.nominal -= shift;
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
        // 16 kHz → 48 kHz 出力の等速: 出力 1 フレームあたり元の 1/3 フレーム。
        let mut r = renderer(16_000, 100_000, 48_000, 1, range);
        let mut out = Vec::new();
        r.render(3, &mut out).unwrap();
        assert_eq!(out, [0.0, 1.0 / 3.0, 2.0 / 3.0]);
        // 2 倍速: 出力 4 800 フレーム（0.1 秒）で元の音声は約 0.2 秒（3 200）進む。
        // 時間伸縮の先読みぶん（数十 ms）の誤差は許す。
        r.set_speed(2.0);
        assert!((r.step() - 2.0 / 3.0).abs() < 1e-9);
        r.render(4_800, &mut Vec::new()).unwrap();
        let at = r.render(1, &mut Vec::new()).unwrap().source_start;
        assert!((2_700..=3_700).contains(&at), "{at}");
    }

    /// 正弦波（mono）。音程を保ったかを周期で確かめる。
    struct Sine {
        rate: u32,
        frames: u64,
        hz: f64,
    }

    impl AudioReader for Sine {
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
            out.extend((start..start + n as u64).map(|i| {
                (2.0 * std::f64::consts::PI * self.hz * i as f64 / f64::from(self.rate)).sin()
                    as f32
            }));
            Ok(n)
        }
    }

    /// 正の向きにゼロを横切る回数から周波数を測る。
    fn frequency(samples: &[f32], rate: u32) -> f64 {
        let crossings = samples
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        crossings as f64 * f64::from(rate) / samples.len() as f64
    }

    #[test]
    fn faster_playback_keeps_the_pitch_and_shortens_the_time() {
        let rate = 16_000;
        let frames = u64::from(rate) * 4;
        for speed in [0.5_f32, 1.5, 2.0, 3.0] {
            let reader = Sine {
                rate,
                frames,
                hz: 220.0,
            };
            let range = PlayRange {
                start: 0,
                end: frames,
                looping: false,
            };
            let mut r = Renderer::new(Box::new(reader), rate, 1, range).unwrap();
            r.set_speed(speed);
            let mut out = Vec::new();
            loop {
                let piece = r.render(1_024, &mut out).unwrap();
                if piece.ended || piece.frames == 0 {
                    break;
                }
            }
            // 音程: 220 Hz のまま（速度に比例して上がらない）。最初と最後の粒を除いて測る。
            let hz = frequency(&out[2_000..out.len() - 2_000], rate);
            assert!((hz - 220.0).abs() < 6.0, "{speed}x: {hz} Hz");
            // 長さ: 元の長さ / 速度（粒の大きさぶんの誤差は許す）。
            let expected = frames as f64 / f64::from(speed);
            let got = out.len() as f64;
            assert!(
                (got - expected).abs() < 2_000.0,
                "{speed}x: {got} vs {expected}"
            );
        }
    }

    #[test]
    fn stretched_playback_reports_positions_in_the_source() {
        let rate = 16_000;
        let frames = u64::from(rate) * 10;
        let reader = Sine {
            rate,
            frames,
            hz: 200.0,
        };
        let range = PlayRange {
            start: 0,
            end: frames,
            looping: false,
        };
        let mut r = Renderer::new(Box::new(reader), rate, 1, range).unwrap();
        r.set_speed(2.0);
        let mut last = 0;
        for _ in 0..40 {
            let piece = r.render(800, &mut Vec::new()).unwrap();
            assert!(piece.source_start >= last, "位置は戻らない");
            last = piece.source_start;
        }
        // 出力 32 000 フレーム（2 秒）で、元の音声はおよそ 4 秒（64 000）進む。
        assert!((55_000..=70_000).contains(&last), "{last}");
        // 位置を移したら、そこから鳴らす。
        r.seek(100_000);
        let piece = r.render(800, &mut Vec::new()).unwrap();
        assert_eq!(piece.source_start, 100_000);
    }

    /// 位置をそのまま値にした音声（マーカー）。描画した値から元の位置が分かる。
    struct Marker {
        frames: u64,
    }

    impl AudioReader for Marker {
        fn sample_rate(&self) -> u32 {
            16_000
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
            #[allow(clippy::cast_precision_loss)] // 2^24 未満
            out.extend((start..start + n as u64).map(|i| i as f32));
            Ok(n)
        }
    }

    /// S1-004: 速度の連打・範囲の変更・短いループの折り返しを混ぜても、鳴る位置は欠落・重複・逆行しない。
    /// 決まった擬似乱数で操作を並べ、描画ごとに「前の位置 + 進んだぶん」との差を許容内に保つ。
    #[test]
    #[allow(
        clippy::cast_precision_loss,
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss
    )]
    fn position_stays_continuous_under_mixed_operations() {
        const SPEEDS: [f32; 7] = [0.5, 0.75, 1.0, 1.5, 2.0, 3.0, 5.0];
        // 報告する位置の見積もりの許容（粒 2 つ・5 倍速で元の 4 800 フレーム）。鳴った値は下で厳しく見る。
        const TOLERANCE: f64 = 6_000.0;
        let frames = 16_000 * 60;
        let mut seed = 0x2545_f491_u64;
        let mut next = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for round in 0..6 {
            let looping = round % 2 == 1;
            let range = if looping {
                // 短いループ（0.25〜1.5 秒）
                let start = 16_000 + next(16_000 * 20);
                PlayRange {
                    start,
                    end: start + 4_000 + next(20_000),
                    looping: true,
                }
            } else {
                PlayRange {
                    start: 0,
                    end: frames,
                    looping: false,
                }
            };
            let mut r = Renderer::new(Box::new(Marker { frames }), 16_000, 1, range).unwrap();
            let length = (range.end - range.start) as f64;
            let mut last: Option<(u64, f64)> = None; // (位置, その後に進んだ元のフレーム数)
            // 前の描画の最後に鳴った値（マーカーなので元の位置）
            let mut prev_value: Option<f32> = None;
            for _ in 0..120 {
                let op = next(10);
                if op < 2 {
                    r.set_speed(SPEEDS[next(SPEEDS.len() as u64) as usize]);
                } else if op == 2 && !looping {
                    let at = next(frames - 16_000);
                    r.seek(at);
                    last = None;
                    prev_value = None;
                    continue;
                }
                let want = 200 + next(1_500) as usize;
                let mut out = Vec::new();
                let piece = r.render(want, &mut out).unwrap();
                assert!(
                    (range.start..range.end.max(range.start + 1)).contains(&piece.source_start),
                    "範囲内: {} not in {range:?}",
                    piece.source_start
                );
                if let Some((before, advanced)) = last {
                    let expected = before as f64 + advanced;
                    let mut diff = piece.source_start as f64 - expected;
                    if looping {
                        // ループでは周回の差を除く
                        diff = (diff + length / 2.0).rem_euclid(length) - length / 2.0;
                    }
                    assert!(
                        diff.abs() <= TOLERANCE,
                        "round {round}: 位置が飛んだ（期待 {expected:.0}・実際 {}・差 {diff:.0}・速度 {}）",
                        piece.source_start,
                        r.speed
                    );
                }
                if !looping && let (Some(prev), Some(&first)) = (prev_value, out.first()) {
                    // つなぎ目（速度を変えた直後を含む）: 無音から始まらず、先読みのぶん飛ばない。
                    // 粒の探索（±8 ms）と 1 粒ぶんの進みは許す。巻き戻しが無いと 2 000 以上飛ぶ。
                    let jump = first - prev;
                    assert!(
                        (-600.0..=1_600.0).contains(&jump),
                        "round {round}: つなぎ目で {jump} 飛んだ（{prev} → {first}、速度 {}）",
                        r.speed
                    );
                }
                prev_value = out.last().copied();
                if (r.speed - 1.0).abs() < f64::EPSILON && !looping && piece.frames > 1 {
                    // 等速ではマーカーの値がそのまま 1 ずつ進む（欠落・重複なし）
                    for pair in out[..piece.frames].windows(2) {
                        assert!(
                            (pair[1] - pair[0] - 1.0).abs() < 1e-3,
                            "等速で値が飛んだ: {pair:?}"
                        );
                    }
                }
                if piece.ended {
                    break;
                }
                last = Some((piece.source_start, piece.frames as f64 * r.speed));
            }
        }
    }

    fn sine_renderer(rate: u32, seconds: u64, range: Option<PlayRange>) -> Renderer {
        let frames = u64::from(rate) * seconds;
        let reader = Sine {
            rate,
            frames,
            hz: 200.0,
        };
        let range = range.unwrap_or(PlayRange {
            start: 0,
            end: frames,
            looping: false,
        });
        Renderer::new(Box::new(reader), rate, 1, range).unwrap()
    }

    /// 再生中に速度を変えても、先読みしてまだ鳴らしていない音を飛ばさない（REV5-001）。
    #[test]
    fn changing_speed_mid_play_resumes_where_the_sound_was() {
        for (from, to) in [(1.5_f32, 2.0_f32), (2.0, 1.0), (1.0, 3.0), (3.0, 0.5)] {
            let mut kept = sine_renderer(16_000, 20, None);
            let mut changed = sine_renderer(16_000, 20, None);
            for r in [&mut kept, &mut changed] {
                r.set_speed(from);
                for _ in 0..10 {
                    r.render(700, &mut Vec::new()).unwrap();
                }
            }
            changed.set_speed(to);
            let heard = kept.render(1, &mut Vec::new()).unwrap().source_start;
            let resumed = changed.render(1, &mut Vec::new()).unwrap().source_start;
            // 粒 1 つ（30 ms = 480 フレーム）ほどの差は許す。先読みのぶん（2 048 以上）飛ばない。
            assert!(
                resumed.abs_diff(heard) <= 600,
                "{from}→{to}: 鳴っていた {heard}、再開 {resumed}"
            );
        }
    }

    /// 再生中に範囲を縮めても、新しい範囲の外の音を鳴らさない（REV5-002）。
    #[test]
    fn shrinking_the_range_mid_play_never_plays_beyond_it() {
        let rate = 16_000;
        let range = PlayRange {
            start: 0,
            end: u64::from(rate) * 20,
            looping: true,
        };
        let mut r = sine_renderer(rate, 20, Some(range));
        r.set_speed(2.0);
        let mut heard = 0;
        for _ in 0..10 {
            heard = r.render(700, &mut Vec::new()).unwrap().source_start;
        }
        // 鳴っている位置の少し先で範囲を終える（先読みはその先まで進んでいる）。
        let end = heard + 2_000;
        r.set_range(
            PlayRange {
                start: 0,
                end,
                looping: true,
            },
            false,
        );
        let first = r.render(1, &mut Vec::new()).unwrap().source_start;
        assert!(
            first < end && first + 600 >= heard,
            "続きから: {first}（鳴っていた {heard}）"
        );
        for _ in 0..40 {
            let piece = r.render(400, &mut Vec::new()).unwrap();
            assert!(
                piece.source_start < end,
                "範囲外 {}（終わり {end}）",
                piece.source_start
            );
        }
        assert!(r.position() <= end);
    }

    /// WSOLA の先読みが短いループを複数周した後でも、速度変更時に範囲先頭へ飛ばない。
    #[test]
    fn changing_speed_after_buffered_loop_wrap_keeps_the_loop_cursor() {
        let range = PlayRange {
            start: 500,
            end: 1_500,
            looping: true,
        };
        let mut kept = sine_renderer(16_000, 20, Some(range));
        let mut changed = sine_renderer(16_000, 20, Some(range));
        for renderer in [&mut kept, &mut changed] {
            renderer.set_speed(2.0);
            for _ in 0..12 {
                renderer.render(700, &mut Vec::new()).unwrap();
            }
        }

        let heard = kept.render(1, &mut Vec::new()).unwrap().source_start;
        changed.set_speed(1.5);
        let resumed = changed.render(1, &mut Vec::new()).unwrap().source_start;
        let length = range.end - range.start;
        let direct = heard.abs_diff(resumed);
        let wrapped = length.saturating_sub(direct.min(length));
        assert!(
            direct.min(wrapped) <= 250,
            "ループ位置を維持: 鳴っていた {heard}、再開 {resumed}"
        );
        assert!((range.start..range.end).contains(&resumed));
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
