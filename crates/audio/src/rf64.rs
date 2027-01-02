//! 4 GB を超える WAV（RF64 / BW64, EBU Tech 3306）を読む。
//!
//! WAV は大きさを 32 ビットで持つので 4 GB までしか表せない。RF64 は先頭の `ds64` チャンクに
//! 64 ビットの大きさを持ち、それ以外は WAV と同じ形。symphonia は RF64 に対応していないので、
//! 無圧縮の PCM（整数 8/16/24/32 ビット、浮動小数点 32/64 ビット）だけをここで読む。

use messages::tr;
use std::io::{self, Read, Seek, SeekFrom};

use symphonia::core::io::MediaSource;

use crate::AudioError;
use crate::reader::AudioReader;

/// 大きさが `ds64` に書いてあることを示す値。
const IN_DS64: u32 = u32::MAX;
/// `fmt ` として読む長さ（拡張形式で 40 バイト。それより後ろは使わない）。
const MAX_FMT: u64 = 40;
/// `data` までに読み飛ばすチャンクの数の上限（壊れたファイルで読み続けない）。
const MAX_CHUNKS: usize = 4_096;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    U8,
    I16,
    I24,
    I32,
    F32,
    F64,
}

impl Encoding {
    fn bytes(self) -> usize {
        match self {
            Self::U8 => 1,
            Self::I16 => 2,
            Self::I24 => 3,
            Self::I32 | Self::F32 => 4,
            Self::F64 => 8,
        }
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn decode(self, bytes: &[u8], out: &mut Vec<f32>) {
        let int = |b: [u8; 4]| (f64::from(i32::from_le_bytes(b)) / 2_147_483_648.0) as f32;
        match self {
            Self::U8 => out.extend(bytes.iter().map(|b| (f32::from(*b) - 128.0) / 128.0)),
            Self::I16 => out.extend(
                bytes
                    .chunks_exact(2)
                    .map(|b| f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_768.0),
            ),
            Self::I24 => out.extend(bytes.chunks_exact(3).map(|b| int([0, b[0], b[1], b[2]]))),
            Self::I32 => out.extend(bytes.chunks_exact(4).map(|b| int([b[0], b[1], b[2], b[3]]))),
            Self::F32 => out.extend(
                bytes
                    .chunks_exact(4)
                    .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])),
            ),
            Self::F64 => out.extend(bytes.chunks_exact(8).map(|b| {
                f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]) as f32
            })),
        }
    }
}

/// RF64 の音声。位置から直接読むので、どれだけ長くてもメモリには要求された分しか載せない。
pub(crate) struct Rf64Audio {
    media: Box<dyn MediaSource>,
    encoding: Encoding,
    rate: u32,
    channels: u16,
    frames: u64,
    data_start: u64,
    raw: Vec<u8>,
}

fn invalid(reason: &str) -> AudioError {
    AudioError::Format(tr!("audioRf64.invalid", reason = reason))
}

fn failed(e: &io::Error) -> AudioError {
    AudioError::io(tr!("audioRf64.failed"), e)
}

fn le_u16(b: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([b[at], b[at + 1]])
}

fn le_u32(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn le_u64(b: &[u8], at: usize) -> u64 {
    u64::from(le_u32(b, at)) | u64::from(le_u32(b, at + 4)) << 32
}

/// 先頭が RF64 か。読んだ後は先頭へ戻す。
pub(crate) fn is_rf64(media: &mut dyn MediaSource) -> Result<bool, AudioError> {
    if !media.is_seekable() {
        return Ok(false);
    }
    let mut head = Vec::with_capacity(12);
    Read::take(&mut *media, 12)
        .read_to_end(&mut head)
        .map_err(|e| failed(&e))?;
    media.seek(SeekFrom::Start(0)).map_err(|e| failed(&e))?;
    Ok(head.len() == 12 && matches!(&head[..4], b"RF64" | b"BW64") && &head[8..] == b"WAVE")
}

/// `fmt ` の中身から、値の形・レート・チャンネル数を読む。
fn parse_fmt(fmt: &[u8]) -> Result<(Encoding, u32, u16), AudioError> {
    if fmt.len() < 16 {
        return Err(invalid(tr!("audioRf64.parseFmt")));
    }
    let (mut tag, channels, rate) = (le_u16(fmt, 0), le_u16(fmt, 2), le_u32(fmt, 4));
    let (block, bits) = (le_u16(fmt, 12), le_u16(fmt, 14));
    // 拡張形式は、続く GUID の先頭 2 バイトが本来の形式。
    if tag == 0xfffe && fmt.len() >= 40 {
        tag = le_u16(fmt, 24);
    }
    let encoding = match (tag, bits) {
        (1, 8) => Encoding::U8,
        (1, 16) => Encoding::I16,
        (1, 24) => Encoding::I24,
        (1, 32) => Encoding::I32,
        (3, 32) => Encoding::F32,
        (3, 64) => Encoding::F64,
        _ => return Err(invalid(tr!("audioRf64.parseFmt2"))),
    };
    if rate == 0 || channels == 0 || usize::from(block) != encoding.bytes() * usize::from(channels)
    {
        return Err(invalid(tr!("audioRf64.parseFmt3")));
    }
    Ok((encoding, rate, channels))
}

impl Rf64Audio {
    /// `is_rf64` で確かめた読み出し元を開く。
    pub(crate) fn open(mut media: Box<dyn MediaSource>) -> Result<Self, AudioError> {
        let short = |e: io::Error| {
            if e.kind() == io::ErrorKind::UnexpectedEof {
                invalid(tr!("audioRf64.open"))
            } else {
                failed(&e)
            }
        };
        let mut position = 12_u64;
        let (mut data_size, mut table) = (None, Vec::new());
        let mut format = None;
        for _ in 0..MAX_CHUNKS {
            media
                .seek(SeekFrom::Start(position))
                .map_err(|e| failed(&e))?;
            let mut head = [0_u8; 8];
            media.read_exact(&mut head).map_err(short)?;
            let id = [head[0], head[1], head[2], head[3]];
            let body = position + 8;
            let size = match le_u32(&head, 4) {
                IN_DS64 if &id == b"data" => {
                    data_size.ok_or_else(|| invalid(tr!("audioRf64.open2")))?
                }
                IN_DS64 => table
                    .iter()
                    .find_map(|(name, size)| (*name == id).then_some(*size))
                    .ok_or_else(|| invalid(tr!("audioRf64.open3")))?,
                size => u64::from(size),
            };
            match &id {
                b"ds64" => {
                    if size < 28 {
                        return Err(invalid(tr!("audioRf64.open4")));
                    }
                    let mut fixed = [0_u8; 28];
                    media.read_exact(&mut fixed).map_err(short)?;
                    data_size = Some(le_u64(&fixed, 8));
                    let entries = u64::from(le_u32(&fixed, 24))
                        .min((size - 28) / 12)
                        .min(MAX_CHUNKS as u64);
                    for _ in 0..entries {
                        let mut entry = [0_u8; 12];
                        media.read_exact(&mut entry).map_err(short)?;
                        table.push(([entry[0], entry[1], entry[2], entry[3]], le_u64(&entry, 4)));
                    }
                }
                b"fmt " => {
                    let mut bytes = Vec::new();
                    media
                        .by_ref()
                        .take(size.min(MAX_FMT))
                        .read_to_end(&mut bytes)
                        .map_err(short)?;
                    format = Some(parse_fmt(&bytes)?);
                }
                b"data" => {
                    let (encoding, rate, channels) =
                        format.ok_or_else(|| invalid(tr!("audioRf64.open5")))?;
                    if body.checked_add(size).is_none() {
                        return Err(invalid(tr!("audioRf64.open6")));
                    }
                    let block = (encoding.bytes() * usize::from(channels)) as u64;
                    return Ok(Self {
                        media,
                        encoding,
                        rate,
                        channels,
                        frames: size / block,
                        data_start: body,
                        raw: Vec::new(),
                    });
                }
                _ => {}
            }
            // チャンクは偶数バイトにそろえて並ぶ。
            position = body
                .checked_add(size)
                .and_then(|end| end.checked_add(size & 1))
                .ok_or_else(|| invalid(tr!("audioRf64.open7")))?;
        }
        Err(invalid(tr!("audioRf64.open8")))
    }
}

impl AudioReader for Rf64Audio {
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn frames(&self) -> u64 {
        self.frames
    }

    fn read_at(&mut self, start: u64, max: usize, out: &mut Vec<f32>) -> Result<usize, AudioError> {
        let want = self.frames.saturating_sub(start).min(max as u64);
        if want == 0 {
            return Ok(0);
        }
        let block = self.encoding.bytes() * usize::from(self.channels);
        self.media
            .seek(SeekFrom::Start(self.data_start + start * block as u64))
            .map_err(|e| failed(&e))?;
        self.raw.clear();
        // 途中で切れたファイルでは、読めたフレームだけを返す。
        self.media
            .by_ref()
            .take(want * block as u64)
            .read_to_end(&mut self.raw)
            .map_err(|e| failed(&e))?;
        let frames = self.raw.len() / block;
        self.encoding.decode(&self.raw[..frames * block], out);
        Ok(frames)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;
    use crate::reader::open_media;

    struct Spec<'a> {
        tag: u16,
        bits: u16,
        channels: u16,
        data: &'a [u8],
        /// `data` の前に置くチャンク。
        before: Vec<u8>,
    }

    fn rf64(spec: &Spec) -> Vec<u8> {
        let block = spec.channels * (spec.bits / 8);
        let mut b = b"RF64\xff\xff\xff\xffWAVEds64".to_vec();
        b.extend_from_slice(&28_u32.to_le_bytes());
        b.extend_from_slice(&0_u64.to_le_bytes()); // 全体の大きさ（使わない）
        b.extend_from_slice(&(spec.data.len() as u64).to_le_bytes());
        b.extend_from_slice(&0_u64.to_le_bytes());
        b.extend_from_slice(&0_u32.to_le_bytes());
        b.extend_from_slice(b"fmt ");
        b.extend_from_slice(&16_u32.to_le_bytes());
        b.extend_from_slice(&spec.tag.to_le_bytes());
        b.extend_from_slice(&spec.channels.to_le_bytes());
        b.extend_from_slice(&48_000_u32.to_le_bytes());
        b.extend_from_slice(&(48_000 * u32::from(block)).to_le_bytes());
        b.extend_from_slice(&block.to_le_bytes());
        b.extend_from_slice(&spec.bits.to_le_bytes());
        b.extend_from_slice(&spec.before);
        b.extend_from_slice(b"data\xff\xff\xff\xff");
        b.extend_from_slice(spec.data);
        b
    }

    fn open(bytes: Vec<u8>) -> Result<Box<dyn AudioReader>, AudioError> {
        open_media(Box::new(Cursor::new(bytes)), Some("wav"))
    }

    #[test]
    fn float_samples_are_read_from_any_position_without_trailing_chunks() {
        let samples: Vec<f32> = (0..200_u8).map(|i| f32::from(i) / 256.0).collect();
        let data: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        // 奇数の長さのチャンクは 1 バイト詰めて次が始まる。
        let mut bytes = rf64(&Spec {
            tag: 3,
            bits: 32,
            channels: 2,
            data: &data,
            before: b"junk\x03\x00\x00\x00abc\x00".to_vec(),
        });
        bytes.extend_from_slice(b"LIST\x04\x00\x00\x00INFO");
        let mut audio = open(bytes).unwrap();
        assert_eq!(
            (audio.sample_rate(), audio.channels(), audio.frames()),
            (48_000, 2, 100)
        );
        for (start, max, expected) in [
            (0, 100, 0..200),
            (97, 50, 194..200),
            (10, 5, 20..30),
            (100, 5, 0..0),
        ] {
            let mut out = Vec::new();
            let n = audio.read_at(start, max, &mut out).unwrap();
            assert_eq!(out, samples[expected]);
            assert_eq!(n * 2, out.len());
        }
    }

    #[test]
    fn integer_and_double_samples_are_scaled_like_wav() {
        for (tag, bits, data) in [
            (1, 8, vec![0, 192]),
            (1, 16, [-32_768_i16, 16_384].map(i16::to_le_bytes).concat()),
            (1, 24, vec![0, 0, 0x80, 0, 0, 0x40]),
            (1, 32, [i32::MIN, 1 << 30].map(i32::to_le_bytes).concat()),
            (3, 64, [-1.0_f64, 0.5].map(f64::to_le_bytes).concat()),
        ] {
            let mut audio = open(rf64(&Spec {
                tag,
                bits,
                channels: 1,
                data: &data,
                before: Vec::new(),
            }))
            .unwrap();
            let mut out = Vec::new();
            audio.read_at(0, 10, &mut out).unwrap();
            assert_eq!(out, [-1.0, 0.5], "{tag}/{bits}");
        }
    }

    #[test]
    fn broken_headers_are_rejected_and_cut_audio_returns_what_is_left() {
        let spec = |tag, bits, channels| Spec {
            tag,
            bits,
            channels,
            data: &[0; 64],
            before: Vec::new(),
        };
        let good = rf64(&spec(3, 32, 2));
        for end in [12, 30, 60, good.len() - 70] {
            assert!(matches!(
                open(good[..end].to_vec()),
                Err(AudioError::Format(_))
            ));
        }
        for bad in [spec(2, 16, 1), spec(1, 12, 1), spec(3, 32, 0)] {
            assert!(matches!(open(rf64(&bad)), Err(AudioError::Format(_))));
        }
        // 大きさが桁あふれする ds64。
        let mut huge = good.clone();
        huge[28..36].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(matches!(open(huge), Err(AudioError::Format(_))));

        let mut cut = open(good[..good.len() - 12].to_vec()).unwrap();
        assert_eq!(cut.frames(), 8);
        let mut out = Vec::new();
        assert_eq!(cut.read_at(0, 100, &mut out).unwrap(), 6);
        assert_eq!(cut.read_at(7, 100, &mut out).unwrap(), 0);
    }
}
