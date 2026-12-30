//! 録音を 16 bit の FLAC に圧縮する（ADR-0003 V-4）。
//!
//! 全体で 1 本の続いた FLAC（固定ブロック長）を、先頭から順に書く。FLAC のフレームは互いに独立なので、
//! 数百ブロックずつ読んで複数のスレッドで圧縮し、フレーム番号を通し番号に直してつなぐ。
//! 圧縮したものはその場で復号し、圧縮前の値と一致することを確かめてから書く。
//!
//! 16 bit で表せない値（±1.0 を超える・NaN）や FLAC で表せない形式の録音は [`Encoded::Unsupported`]
//! を返し、呼び出し側が 32 bit float の WAV で残す。

use messages::tr;
use std::cell::RefCell;
use std::io::{self, Write};
use std::num::NonZero;
use std::rc::Rc;

use audio::AudioReader;
use flac_codec::decode::FlacStreamReader;
use flac_codec::encode::{FlacStreamWriter, Options};

use crate::{VdocError, VdocErrorKind, VdocResult};

/// 1 フレームに入れるサンプル数（全チャンネルの合計）。
///
/// 圧縮が全く効かなくても 1 フレームが 8 KB を超えない長さにする。symphonia 0.6 は、最後のフレームが
/// これより大きいと末尾の近くへ頭出しできない（前のアプリで開いたときのため。今の読み手は避けている）。
const BLOCK_SAMPLES: usize = 3_456;
/// 1 つのスレッドがまとめて受け持つブロック数。符号化器の番号は 0 から始まるので、
/// 番号が 1 バイトに収まる 128 未満にする（[`renumber`]）。
const BLOCKS_PER_TASK: usize = 100;
const BITS: u32 = 16;
const SCALE: f64 = 32_768.0;
/// STREAMINFO に書けるフレーム数（36 ビット）とレート（20 ビット）。
const MAX_FRAMES: u64 = (1 << 36) - 1;
const MAX_RATE: u32 = (1 << 20) - 1;

/// 圧縮の結果。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Encoded {
    Done,
    /// FLAC では元の音を表せない（途中まで書いていることがある）。
    Unsupported,
}

/// `reader` の全体を FLAC にして `out` へ書く。
pub(crate) fn write(reader: &mut dyn AudioReader, out: &mut dyn Write) -> VdocResult<Encoded> {
    let threads = std::thread::available_parallelism().map_or(1, NonZero::get);
    // 画面・録音の処理を止めないよう、コアの多い機械でも 4 つまで。
    write_with(reader, out, threads.min(4))
}

fn write_with(
    reader: &mut dyn AudioReader,
    out: &mut dyn Write,
    threads: usize,
) -> VdocResult<Encoded> {
    let (rate, frames) = (reader.sample_rate(), reader.frames());
    let Some(channels) = u8::try_from(reader.channels())
        .ok()
        .filter(|c| (1..=8).contains(c))
    else {
        return Ok(Encoded::Unsupported);
    };
    if rate == 0 || rate > MAX_RATE || frames == 0 || frames > MAX_FRAMES {
        return Ok(Encoded::Unsupported);
    }
    let failed = |e: io::Error| VdocError::io(tr!("vdocFlac.writeWith"), &e);
    out.write_all(&header(rate, channels, frames))
        .map_err(failed)?;

    let task = block_len(channels) * BLOCKS_PER_TASK;
    let samples_per_task = task * usize::from(channels);
    let (mut position, mut number) = (0_u64, 0_u32);
    let mut pcm = Vec::with_capacity(samples_per_task * threads);
    while position < frames {
        pcm.clear();
        let wanted = u64::try_from(task * threads).unwrap_or(u64::MAX);
        let end = frames.min(position.saturating_add(wanted));
        while position < end {
            let max = usize::try_from(end - position).unwrap_or(task);
            let n = reader.read_at(position, max, &mut pcm).map_err(|e| {
                VdocError::new(VdocErrorKind::Io, tr!("vdocFlac.writeWith2", e = e))
            })?;
            if n == 0 {
                return Err(VdocError::new(
                    VdocErrorKind::Io,
                    tr!("vdocFlac.writeWith3"),
                ));
            }
            position += n as u64;
        }
        let parts: Vec<Option<Vec<u8>>> = std::thread::scope(|scope| {
            let workers: Vec<_> = pcm
                .chunks(samples_per_task)
                .zip((number..).step_by(BLOCKS_PER_TASK))
                .map(|(pcm, first)| scope.spawn(move || encode(pcm, rate, channels, first)))
                .collect();
            // 符号化器の異常終了も「FLAC にできない」として、録音は WAV で残す。
            workers
                .into_iter()
                .map(|w| w.join().ok().flatten())
                .collect()
        });
        for part in parts {
            let Some(part) = part else {
                return Ok(Encoded::Unsupported);
            };
            out.write_all(&part).map_err(failed)?;
        }
        let written = (pcm.len() / usize::from(channels)) as u64;
        crate::progress::advance(crate::write::pcm16_bytes(written, channels.into()));
        number += u32::try_from(BLOCKS_PER_TASK * threads).unwrap_or(u32::MAX);
    }
    Ok(Encoded::Done)
}

/// 1 フレームの長さ。
fn block_len(channels: u8) -> usize {
    BLOCK_SAMPLES / usize::from(channels)
}

/// ファイルの先頭（目印と STREAMINFO）。フレームの大きさと MD5 は「不明」（0）にする。
fn header(rate: u32, channels: u8, frames: u64) -> Vec<u8> {
    let block = (block_len(channels) as u64).to_be_bytes();
    let mut out = b"fLaC".to_vec();
    out.extend_from_slice(&[0x80, 0, 0, 34]); // 最後のメタデータ・STREAMINFO・34 バイト
    out.extend_from_slice(&block[6..]); // 最小・最大のブロック長
    out.extend_from_slice(&block[6..]);
    out.extend_from_slice(&[0; 6]);
    let packed =
        u64::from(rate) << 44 | u64::from(channels - 1) << 41 | u64::from(BITS - 1) << 36 | frames;
    out.extend_from_slice(&packed.to_be_bytes());
    out.extend_from_slice(&[0; 16]);
    out
}

/// 16 bit の整数にする。表せない値なら `None`。
#[allow(clippy::cast_possible_truncation)]
fn quantize(sample: f32) -> Option<i32> {
    // 1.0 ちょうどは整数の形式を変換した音で普通に現れる。1 目盛り下の最大値にする。
    (-1.0..=1.0)
        .contains(&sample)
        .then(|| (f64::from(sample) * SCALE).round().min(SCALE - 1.0) as i32)
}

/// 符号化器の出力先。1 フレームごとに取り出せるよう、符号化器と共有する。
#[derive(Clone, Default)]
struct Shared(Rc<RefCell<Vec<u8>>>);

impl Write for Shared {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.borrow_mut().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// 続いたブロックを、番号 `first` からのフレームにする。元の値に戻ることを確かめて返す。
fn encode(pcm: &[f32], rate: u32, channels: u8, first: u32) -> Option<Vec<u8>> {
    let samples = pcm
        .iter()
        .map(|s| quantize(*s))
        .collect::<Option<Vec<i32>>>()?;
    let frame = Shared::default();
    let mut encoder = FlacStreamWriter::new(frame.clone(), Options::default());
    let mut out = Vec::with_capacity(samples.len() * 2);
    for (block, number) in samples
        .chunks(block_len(channels) * usize::from(channels))
        .zip(first..)
    {
        encoder.write(rate, channels, BITS, block).ok()?;
        renumber(&frame.0.borrow(), number, &mut out)?;
        frame.0.borrow_mut().clear();
    }

    let mut decoder = FlacStreamReader::new(out.as_slice());
    for block in samples.chunks(block_len(channels) * usize::from(channels)) {
        let restored = decoder.read().ok()?;
        if restored.samples != block
            || (restored.sample_rate, restored.channels) != (rate, channels)
        {
            return None;
        }
    }
    Some(out)
}

/// フレームの番号を `number` に付け替えて `out` へ足す（見出しの CRC-8 と全体の CRC-16 も直す）。
fn renumber(frame: &[u8], number: u32, out: &mut Vec<u8>) -> Option<()> {
    // 見出し: 同期と形式 4 バイト | 番号（ここでは必ず 1 バイト）| ブロック長 0〜2 | レート 0〜2 | CRC-8
    let (form, old) = (frame.get(..4)?, *frame.get(4)?);
    if old >= 0x80 {
        return None;
    }
    let block = match form[2] >> 4 {
        6 => 1,
        7 => 2,
        _ => 0,
    };
    let rate = match form[2] & 0x0f {
        12 => 1,
        13 | 14 => 2,
        _ => 0,
    };
    let crc_at = 5 + block + rate;
    if frame.len() < crc_at + 3 || crc8(&frame[..crc_at]) != frame[crc_at] {
        return None;
    }
    let start = out.len();
    out.extend_from_slice(form);
    push_number(number, out);
    out.extend_from_slice(&frame[5..crc_at]);
    out.push(crc8(&out[start..]));
    out.extend_from_slice(&frame[crc_at + 1..frame.len() - 2]);
    let crc = crc16(&out[start..]);
    out.extend_from_slice(&crc.to_be_bytes());
    Some(())
}

/// フレーム番号（UTF-8 と同じ形の可変長。31 ビットまで）。
fn push_number(number: u32, out: &mut Vec<u8>) {
    let len: u32 = match number {
        0..0x80 => {
            out.extend(number.to_be_bytes().last());
            return;
        }
        0x80..0x800 => 2,
        0x800..0x1_0000 => 3,
        0x1_0000..0x20_0000 => 4,
        0x20_0000..0x400_0000 => 5,
        _ => 6,
    };
    let byte = |v: u32| v.to_be_bytes()[3];
    out.push(byte(0xff << (8 - len)) | byte(number >> (6 * (len - 1))));
    out.extend(
        (0..len - 1)
            .rev()
            .map(|i| 0x80 | byte(number >> (6 * i) & 0x3f)),
    );
}

fn crc8(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0, |crc, b| {
        (0..8).fold(
            crc ^ b,
            |c, _| {
                if c & 0x80 == 0 { c << 1 } else { c << 1 ^ 0x07 }
            },
        )
    })
}

const CRC16: [u16; 256] = {
    let mut table = [0_u16; 256];
    let mut i = 0;
    while i < 256 {
        #[allow(clippy::cast_possible_truncation)]
        let mut crc = (i as u16) << 8;
        let mut bit = 0;
        while bit < 8 {
            crc = if crc & 0x8000 == 0 {
                crc << 1
            } else {
                crc << 1 ^ 0x8005
            };
            bit += 1;
        }
        table[i] = crc;
        i += 1;
    }
    table
};

fn crc16(bytes: &[u8]) -> u16 {
    bytes.iter().fold(0, |crc, b| {
        crc << 8 ^ CRC16[usize::from(crc.to_be_bytes()[0] ^ b)]
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use audio::AudioError;

    /// メモリ上の音声。
    struct Pcm {
        rate: u32,
        channels: u16,
        samples: Vec<f32>,
    }

    impl AudioReader for Pcm {
        fn sample_rate(&self) -> u32 {
            self.rate
        }
        fn channels(&self) -> u16 {
            self.channels
        }
        fn frames(&self) -> u64 {
            (self.samples.len() / usize::from(self.channels)) as u64
        }
        fn read_at(
            &mut self,
            start: u64,
            max: usize,
            out: &mut Vec<f32>,
        ) -> Result<usize, AudioError> {
            let channels = usize::from(self.channels);
            let start = usize::try_from(start).unwrap() * channels;
            // 録音ファイルのように、頼まれた長さより短く返す。
            let end = self.samples.len().min(start + max.min(10_007) * channels);
            out.extend_from_slice(&self.samples[start..end]);
            Ok((end - start) / channels)
        }
    }

    /// 雑音に近い、決まった音（-1.0〜1.0）。
    #[allow(clippy::cast_precision_loss)]
    fn noise(count: usize) -> Vec<f32> {
        let mut state = 0x1234_5678_u32;
        (0..count)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state as f32 / u32::MAX as f32 * 2.0 - 1.0
            })
            .collect()
    }

    fn encode_all(pcm: &mut Pcm, threads: usize) -> (Encoded, Vec<u8>) {
        let mut out = Vec::new();
        let result = write_with(pcm, &mut out, threads).unwrap();
        (result, out)
    }

    /// アプリの読み手（symphonia）で開く。
    fn open(name: &str, flac: &[u8]) -> (std::path::PathBuf, Box<dyn AudioReader>) {
        let path =
            std::env::temp_dir().join(format!("vdoc-flac-{}-{name}.flac", std::process::id()));
        std::fs::write(&path, flac).unwrap();
        let reader = audio::open_audio(&path).unwrap();
        (path, reader)
    }

    #[test]
    fn 長さと形式が違っても_16_bit_に丸めた値がそのまま読める() {
        let stereo = block_len(2) * BLOCKS_PER_TASK;
        for (rate, channels, frames) in [
            (48_000, 2, stereo * 3 + 1),
            (48_000, 2, stereo * 2),
            (44_100, 1, block_len(1) * 230 + 17),
            (16_000, 1, 1),
            (11_025, 1, 5_000),
            (96_000, 4, 9_000),
        ] {
            let mut pcm = Pcm {
                rate,
                channels,
                samples: noise(frames * usize::from(channels)),
            };
            pcm.samples[0] = 1.0;
            let (result, flac) = encode_all(&mut pcm, 3);
            assert_eq!(result, Encoded::Done);
            assert_eq!(
                encode_all(&mut pcm, 1).1,
                flac,
                "スレッド数で中身は変わらない"
            );
            let (path, mut reader) = open(&format!("{rate}-{channels}-{frames}"), &flac);
            assert_eq!(
                (reader.sample_rate(), reader.channels(), reader.frames()),
                (rate, channels, frames as u64)
            );
            let read = audio::read_all(reader.as_mut()).unwrap();
            assert_eq!(read.len(), pcm.samples.len());
            for (i, (a, b)) in pcm.samples.iter().zip(&read).enumerate() {
                assert!(
                    (f64::from(*a) - f64::from(*b)).abs() <= 1.0 / SCALE,
                    "{rate}/{channels} の {i}: {a} {b}"
                );
            }
            // スレッドの受け持ちの境目をまたぐ頭出し。
            let task = block_len(u8::try_from(channels).unwrap()) * BLOCKS_PER_TASK;
            if frames > task + 100 {
                let mut part = Vec::new();
                reader.read_at(task as u64 - 100, 200, &mut part).unwrap();
                let from = (task - 100) * usize::from(channels);
                assert_eq!(part, read[from..from + part.len()]);
            }
            drop(reader);
            std::fs::remove_file(path).unwrap();
        }
    }

    #[test]
    fn 表せない音は_flac_にしない() {
        for bad in [1.000_1, -1.5, f32::NAN, f32::INFINITY] {
            let mut samples = noise(BLOCK_SAMPLES * 170);
            samples[BLOCK_SAMPLES * 169] = bad;
            let mut pcm = Pcm {
                rate: 48_000,
                channels: 1,
                samples,
            };
            assert_eq!(encode_all(&mut pcm, 2).0, Encoded::Unsupported, "{bad}");
        }
        for (rate, channels) in [(48_000, 9), (1 << 20, 1), (65_537, 1)] {
            let mut pcm = Pcm {
                rate,
                channels,
                samples: vec![0.0; usize::from(channels) * 100],
            };
            assert_eq!(encode_all(&mut pcm, 2).0, Encoded::Unsupported);
        }
        let mut empty = Pcm {
            rate: 48_000,
            channels: 1,
            samples: Vec::new(),
        };
        assert_eq!(encode_all(&mut empty, 2).0, Encoded::Unsupported);
    }

    #[test]
    fn フレーム番号は_utf8_と同じ形で書く() {
        for number in [
            0, 0x7f, 0x80, 0x7ff, 0x800, 0xd7ff, 0xffff, 0x1_0000, 0x10_ffff,
        ] {
            let mut bytes = Vec::new();
            push_number(number, &mut bytes);
            if let Some(c) = char::from_u32(number) {
                assert_eq!(bytes, c.to_string().as_bytes());
            }
        }
        let mut bytes = Vec::new();
        push_number(0x7fff_ffff, &mut bytes);
        assert_eq!(bytes, [0xfd, 0xbf, 0xbf, 0xbf, 0xbf, 0xbf]);
    }
}
