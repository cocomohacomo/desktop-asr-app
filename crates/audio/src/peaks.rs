//! 波形表示用のピーク（16.23.2・16.27, P6）。
//!
//! - 音声を先頭から少しずつ読み、一定のフレーム数（ブロック）ごとにチャンネル別の最小・最大を
//!   16 bit に量子化して持つ。原本全体をメモリへ展開しない。持つ量はブロックの大きさを
//!   調整して上限（[`MAX_BASE_ENTRIES`]）以内にする（長時間・多チャンネルでもおよそ 16 MiB）。
//! - ブロックを 4 個ずつまとめた粗い段も作り、表示の解像度に合う段から集約する。
//! - 統合表示はチャンネル別の最大・最小のうち最も外側を取る（正側・負側の包絡を別々に持ち、
//!   加算・平均しない。位相差で打ち消さない, 16.27）。
//! - ファイルへ書き出して再利用できる。元の音声の識別情報・形式・算法の版（[`PEAKS_VERSION`]）が
//!   違えば読まない（16.27）。

use std::fs::{self, File};
use std::io::{self, BufReader, BufWriter, Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::AudioError;
use crate::reader::AudioReader;

/// 集約の算法の版。変えたら上げる（古いキャッシュを使わない）。
pub const PEAKS_VERSION: u32 = 1;

/// 最も細かい段の要素数（ブロック数 × チャンネル数）の上限。
pub const MAX_BASE_ENTRIES: u64 = 1 << 22;

/// ブロックの最小フレーム数。
pub const MIN_BLOCK_FRAMES: u32 = 256;

/// 1 段ごとにまとめるブロックの数。
const LEVEL_FACTOR: usize = 4;

const MAGIC: &[u8; 4] = b"VDPK";

/// 1 区間の最小・最大（-1.0〜1.0）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Peak {
    pub min: f32,
    pub max: f32,
}

impl Peak {
    pub const SILENT: Self = Self { min: 0.0, max: 0.0 };
}

/// 量子化した最小・最大。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Q {
    min: i16,
    max: i16,
}

impl Q {
    const EMPTY: Self = Self {
        min: i16::MAX,
        max: i16::MIN,
    };

    fn widen(&mut self, other: Self) {
        self.min = self.min.min(other.min);
        self.max = self.max.max(other.max);
    }

    fn is_empty(self) -> bool {
        self.min > self.max
    }

    fn peak(self) -> Peak {
        if self.is_empty() {
            return Peak::SILENT;
        }
        Peak {
            min: f32::from(self.min) / 32767.0,
            max: f32::from(self.max) / 32767.0,
        }
    }
}

#[allow(clippy::cast_possible_truncation)] // -32767.0〜32767.0 に収めてから変換する
fn quantize_down(x: f32) -> i16 {
    (x.clamp(-1.0, 1.0) * 32767.0).floor() as i16
}

#[allow(clippy::cast_possible_truncation)]
fn quantize_up(x: f32) -> i16 {
    (x.clamp(-1.0, 1.0) * 32767.0).ceil() as i16
}

/// 波形のピーク。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PeakIndex {
    sample_rate: u32,
    channels: u16,
    frames: u64,
    /// 最も細かい段の 1 ブロックのフレーム数。
    block: u32,
    /// 段 k の 1 要素は `block × 4^k` フレーム。要素は `ブロック番号 × channels + チャンネル`。
    levels: Vec<Vec<Q>>,
}

/// `frames`・`channels` の音声に使うブロックの大きさ。
pub fn block_frames_for(frames: u64, channels: u16) -> u32 {
    let channels = u64::from(channels.max(1));
    let mut block = u64::from(MIN_BLOCK_FRAMES);
    while frames.div_ceil(block) * channels > MAX_BASE_ENTRIES && block < 1 << 30 {
        block *= 2;
    }
    u32::try_from(block).unwrap_or(1 << 30)
}

fn build_levels(base: Vec<Q>, channels: usize) -> Vec<Vec<Q>> {
    let mut levels = vec![base];
    loop {
        let previous = levels.last().expect("1 段以上");
        let blocks = previous.len() / channels;
        if blocks <= 1 {
            break;
        }
        let next_blocks = blocks.div_ceil(LEVEL_FACTOR);
        let mut next = vec![Q::EMPTY; next_blocks * channels];
        for (b, chunk) in previous.chunks(channels).enumerate() {
            for (c, q) in chunk.iter().enumerate() {
                next[(b / LEVEL_FACTOR) * channels + c].widen(*q);
            }
        }
        levels.push(next);
    }
    levels
}

impl PeakIndex {
    /// 音声を先頭から読んで作る。`cancel` が立ったら `Ok(None)`。`progress` には読んだフレーム数を渡す。
    pub fn build(
        reader: &mut dyn AudioReader,
        cancel: &AtomicBool,
        mut progress: impl FnMut(u64),
    ) -> Result<Option<Self>, AudioError> {
        let (sample_rate, channels, frames) =
            (reader.sample_rate(), reader.channels(), reader.frames());
        let ch = usize::from(channels.max(1));
        let block = block_frames_for(frames, channels);
        let block_len = u64::from(block);
        let blocks = usize::try_from(frames.div_ceil(block_len)).unwrap_or(usize::MAX);
        let mut base = vec![Q::EMPTY; blocks.saturating_mul(ch)];
        let mut buffer = Vec::new();
        let mut position = 0u64;
        while position < frames {
            if cancel.load(Ordering::Acquire) {
                return Ok(None);
            }
            buffer.clear();
            let n = reader.read_at(position, 1 << 15, &mut buffer)?;
            if n == 0 {
                break;
            }
            for (i, frame) in buffer.chunks(ch).enumerate() {
                let at = position + i as u64;
                let Ok(b) = usize::try_from(at / block_len) else {
                    break;
                };
                for (c, &x) in frame.iter().enumerate() {
                    let q = &mut base[b * ch + c];
                    q.min = q.min.min(quantize_down(x));
                    q.max = q.max.max(quantize_up(x));
                }
            }
            position += n as u64;
            progress(position);
        }
        Ok(Some(Self {
            sample_rate,
            channels,
            frames,
            block,
            levels: build_levels(base, ch),
        }))
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn channels(&self) -> u16 {
        self.channels
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }

    /// 最も細かい段のブロックのフレーム数（これより細かい区間は同じ値になる）。
    pub fn block_frames(&self) -> u32 {
        self.block
    }

    /// `[from, to)` を `buckets` 個の区間に分けたピーク。`per_channel` ならチャンネルごと、
    /// そうでなければ統合（チャンネル間で最も外側, 16.27）の 1 本。音声の外は無音。
    pub fn query(&self, from: u64, to: u64, buckets: usize, per_channel: bool) -> Vec<Vec<Peak>> {
        let ch = usize::from(self.channels.max(1));
        let lanes = if per_channel { ch } else { 1 };
        let mut out = vec![Vec::with_capacity(buckets); lanes];
        if buckets == 0 || to <= from {
            return out;
        }
        let span = to - from;
        let bucket_frames = (span / buckets as u64).max(1);
        // 1 要素が区間より大きくならない段のうち最も粗いもの。
        let mut level = 0;
        let mut size = u64::from(self.block);
        while level + 1 < self.levels.len() && size * LEVEL_FACTOR as u64 <= bucket_frames {
            size *= LEVEL_FACTOR as u64;
            level += 1;
        }
        let data = &self.levels[level];
        let count = data.len() / ch;
        for i in 0..buckets as u64 {
            let start = from + span * i / buckets as u64;
            let end = (from + span * (i + 1) / buckets as u64).max(start + 1);
            let first = usize::try_from(start / size).unwrap_or(usize::MAX);
            let last = usize::try_from(end.div_ceil(size))
                .unwrap_or(usize::MAX)
                .min(count);
            let mut lane_q = vec![Q::EMPTY; lanes];
            if start < self.frames {
                for b in first..last.max(first) {
                    for c in 0..ch {
                        let q = data[b * ch + c];
                        lane_q[if per_channel { c } else { 0 }].widen(q);
                    }
                }
            }
            for (lane, q) in out.iter_mut().zip(lane_q) {
                lane.push(q.peak());
            }
        }
        out
    }

    /// ファイルへ書く（一時ファイル経由）。`key` は元の音声の識別情報。
    pub fn save(&self, path: &Path, key: &str) -> io::Result<()> {
        let temp = path.with_extension(format!("{:08x}.tmp", std::process::id()));
        let result = (|| {
            let mut body = Vec::new();
            body.extend_from_slice(MAGIC);
            body.extend_from_slice(&PEAKS_VERSION.to_le_bytes());
            let key_len = u32::try_from(key.len()).map_err(io::Error::other)?;
            body.extend_from_slice(&key_len.to_le_bytes());
            body.extend_from_slice(key.as_bytes());
            body.extend_from_slice(&self.sample_rate.to_le_bytes());
            body.extend_from_slice(&self.channels.to_le_bytes());
            body.extend_from_slice(&self.frames.to_le_bytes());
            body.extend_from_slice(&self.block.to_le_bytes());
            let base = &self.levels[0];
            body.extend_from_slice(&(base.len() as u64).to_le_bytes());
            for q in base {
                body.extend_from_slice(&q.min.to_le_bytes());
                body.extend_from_slice(&q.max.to_le_bytes());
            }
            let crc = crc32fast::hash(&body);
            let mut file = BufWriter::new(File::create(&temp)?);
            file.write_all(&body)?;
            file.write_all(&crc.to_le_bytes())?;
            file.into_inner()
                .map_err(io::IntoInnerError::into_error)?
                .sync_all()?;
            fs::rename(&temp, path)
        })();
        if result.is_err() {
            let _ = fs::remove_file(&temp);
        }
        result
    }

    /// ファイルから読む。壊れている・版や識別情報が違う・形式が合わなければ `None`。
    pub fn load(
        path: &Path,
        key: &str,
        sample_rate: u32,
        channels: u16,
        frames: u64,
    ) -> Option<Self> {
        let mut bytes = Vec::new();
        BufReader::new(File::open(path).ok()?)
            .read_to_end(&mut bytes)
            .ok()?;
        let (body, crc) = bytes.split_at_checked(bytes.len().checked_sub(4)?)?;
        if crc32fast::hash(body) != u32::from_le_bytes(crc.try_into().ok()?) {
            return None;
        }
        let mut r = Cursor { bytes: body, at: 0 };
        if r.take(4)? != MAGIC || r.u32()? != PEAKS_VERSION {
            return None;
        }
        let key_len = usize::try_from(r.u32()?).ok()?;
        if r.take(key_len)? != key.as_bytes() {
            return None;
        }
        let (rate, ch, n, block) = (r.u32()?, r.u16()?, r.u64()?, r.u32()?);
        if (rate, ch, n) != (sample_rate, channels, frames) || block != block_frames_for(n, ch) {
            return None;
        }
        let len = usize::try_from(r.u64()?).ok()?;
        let expected = usize::try_from(n.div_ceil(u64::from(block))).ok()? * usize::from(ch.max(1));
        if len != expected || r.bytes.len() - r.at != len * 4 {
            return None;
        }
        let mut base = Vec::with_capacity(len);
        for _ in 0..len {
            base.push(Q {
                min: r.i16()?,
                max: r.i16()?,
            });
        }
        Some(Self {
            sample_rate: rate,
            channels: ch,
            frames: n,
            block,
            levels: build_levels(base, usize::from(ch.max(1))),
        })
    }
}

struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl Cursor<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let end = self.at.checked_add(n)?;
        let slice = self.bytes.get(self.at..end)?;
        self.at = end;
        Some(slice)
    }
    fn u16(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
    fn i16(&mut self) -> Option<i16> {
        Some(i16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.take(4)?.try_into().ok()?))
    }
    fn u64(&mut self) -> Option<u64> {
        Some(u64::from_le_bytes(self.take(8)?.try_into().ok()?))
    }
}

/// キャッシュのファイル名（識別情報の FNV-1a 64 bit。中身の識別情報は読むときに照合する）。
pub fn peaks_file_name(key: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in key.bytes() {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}.peaks")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// インターリーブの PCM を読む試験用の読み出し元。
    struct Pcm {
        rate: u32,
        channels: u16,
        data: Vec<f32>,
    }

    impl AudioReader for Pcm {
        fn sample_rate(&self) -> u32 {
            self.rate
        }
        fn channels(&self) -> u16 {
            self.channels
        }
        fn frames(&self) -> u64 {
            (self.data.len() / usize::from(self.channels)) as u64
        }
        fn read_at(
            &mut self,
            start: u64,
            max: usize,
            out: &mut Vec<f32>,
        ) -> Result<usize, AudioError> {
            let ch = usize::from(self.channels);
            let start = usize::try_from(start).unwrap() * ch;
            let end = (start + max * ch).min(self.data.len());
            if start >= end {
                return Ok(0);
            }
            out.extend_from_slice(&self.data[start..end]);
            Ok((end - start) / ch)
        }
    }

    fn build(pcm: &mut Pcm) -> PeakIndex {
        PeakIndex::build(pcm, &AtomicBool::new(false), |_| {})
            .unwrap()
            .unwrap()
    }

    #[test]
    fn 統合はチャンネル間で最も外側を取り打ち消さない() {
        // 左右が逆相: 平均すると 0 になるが、統合波形では振幅が見える。
        let frames = 10_000;
        let mut data = Vec::new();
        for i in 0..frames {
            let x = if i % 2 == 0 { 0.5 } else { -0.5 };
            data.extend_from_slice(&[x, -x]);
        }
        let mut pcm = Pcm {
            rate: 16_000,
            channels: 2,
            data,
        };
        let index = build(&mut pcm);
        let merged = index.query(0, frames, 10, false);
        assert_eq!(merged.len(), 1);
        for p in &merged[0] {
            assert!(p.max >= 0.5 && p.min <= -0.5, "{p:?}");
        }
        let lanes = index.query(0, frames, 10, true);
        assert_eq!(lanes.len(), 2);
    }

    #[test]
    fn 区間ごとの最小最大と音声の外は無音() {
        let rate = 16_000u32;
        let frames = 64_000u64;
        // 前半は小さく、後半の一点だけ大きい。
        let mut data = vec![0.1f32; usize::try_from(frames).unwrap()];
        data[56_000] = -0.9;
        let mut pcm = Pcm {
            rate,
            channels: 1,
            data,
        };
        let index = build(&mut pcm);
        let peaks = &index.query(0, frames, 4, false)[0];
        assert!((peaks[0].max - 0.1).abs() < 0.001);
        assert!(peaks[3].min <= -0.9);
        assert!(peaks[2].min >= 0.09);
        // 細かい区間・粗い区間で同じ包絡。
        let fine = &index.query(55_000, 57_000, 8, false)[0];
        assert!(fine.iter().any(|p| p.min <= -0.9));
        // 音声の外。
        let outside = &index.query(frames, frames + 1_000, 4, false)[0];
        assert!(outside.iter().all(|p| *p == Peak::SILENT));
    }

    #[test]
    fn 要素数は上限内でブロックは長さに応じて大きくなる() {
        assert_eq!(block_frames_for(16_000 * 3_600, 1), MIN_BLOCK_FRAMES);
        let huge = 48_000u64 * 86_400;
        let block = block_frames_for(huge, 8);
        assert!(huge.div_ceil(u64::from(block)) * 8 <= MAX_BASE_ENTRIES);
        assert!(block > MIN_BLOCK_FRAMES);
    }

    #[test]
    fn キャッシュは識別情報と形式が一致するときだけ読む() {
        let mut pcm = Pcm {
            rate: 16_000,
            channels: 1,
            data: (0..20_000)
                .map(|i: u16| (f32::from(i % 100) - 50.0) / 60.0)
                .collect(),
        };
        let index = build(&mut pcm);
        let dir = std::env::temp_dir().join(format!("peaks-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(peaks_file_name("a"));
        index.save(&path, "a").unwrap();
        assert_eq!(PeakIndex::load(&path, "a", 16_000, 1, 20_000), Some(index));
        assert_eq!(PeakIndex::load(&path, "b", 16_000, 1, 20_000), None);
        assert_eq!(PeakIndex::load(&path, "a", 48_000, 1, 20_000), None);
        let mut bytes = fs::read(&path).unwrap();
        bytes[30] ^= 1;
        fs::write(&path, bytes).unwrap();
        assert_eq!(PeakIndex::load(&path, "a", 16_000, 1, 20_000), None);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn 取り消すと作らない() {
        let mut pcm = Pcm {
            rate: 16_000,
            channels: 1,
            data: vec![0.0; 100_000],
        };
        assert!(
            PeakIndex::build(&mut pcm, &AtomicBool::new(true), |_| {})
                .unwrap()
                .is_none()
        );
    }
}
