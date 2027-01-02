//! 動画から音声だけを取り出す（ADR-0003 V-4a）。
//!
//! 動画の音声のほとんどを占める AAC は、復号せず、圧縮されたパケットをそのまま新しい MP4（.m4a）へ移すので、音質は変わらない。
//! 時刻は [`crate::FileAudio`] が元の動画を読むときと同じになるように書き、書いた後に読み直して、
//! 全パケットの中身・時刻・長さ・復号の設定が一致することを確かめる。

use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};

use crc32fast::Hasher;
use messages::tr;
use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::AudioCodecParameters;
use symphonia::core::codecs::audio::well_known::CODEC_ID_AAC;
use symphonia::core::formats::well_known::FORMAT_ID_MKV;
use symphonia::core::formats::{FormatReader, TrackType};
use symphonia::core::units::{TimeBase, Timestamp};

use crate::AudioError;
use crate::reader::{
    AudioReader, AudioSource, FileAudio, is_end_of_file, probe_format, source_media, ts_to_frame,
};

/// 映像の入れ物として使われる拡張子。映像の形式が分からないときの手がかり。
const VIDEO_EXTENSIONS: [&str; 7] = ["mp4", "mov", "mkv", "m4v", "webm", "avi", "wmv"];
/// 1 つのまとまり（MP4 の chunk）に入れるパケット数。
const SAMPLES_PER_CHUNK: u32 = 64;

/// 映像の入ったファイルか（カバー画像だけの音声ファイルは含まない）。
pub fn has_video(source: &AudioSource) -> Result<bool, AudioError> {
    let Ok(format) = probe_format(source_media(source)?, source.extension()) else {
        return Ok(false);
    };
    let tracks = format.tracks();
    let named = source
        .extension()
        .is_some_and(|e| VIDEO_EXTENSIONS.iter().any(|v| e.eq_ignore_ascii_case(v)));
    // ProRes など、読み手が知らない映像は種類が分からない。
    Ok(tracks.iter().any(|t| {
        t.codec_params
            .as_ref()
            .is_some_and(CodecParameters::is_video)
    }) || (named && tracks.len() > 1 && tracks.iter().any(|t| t.codec_params.is_none())))
}

/// パケット 1 つの時刻と大きさ。
struct Sample {
    at: u64,
    size: u32,
}

/// 中身の照合用（改ざんの検出ではないので、速い CRC で足りる）。
fn digest(sum: &mut Hasher, at: u64, data: &[u8]) {
    sum.update(&at.to_le_bytes());
    sum.update(&(data.len() as u64).to_le_bytes());
    sum.update(data);
}

/// 音声のトラックの番号・時刻の単位・復号の設定。
type AudioTrackInfo = (u32, Option<TimeBase>, AudioCodecParameters);

fn audio_track(format: &dyn FormatReader) -> Option<AudioTrackInfo> {
    let track = format.default_track(TrackType::Audio)?;
    let params = track.codec_params.as_ref()?.audio()?.clone();
    Some((track.id, track.time_base, params))
}

/// AAC の 1 パケットを復号した長さ（時刻が 1 ms 刻みの Matroska で、時刻をならすため）。
fn packet_frames(params: &AudioCodecParameters) -> Option<u64> {
    // AudioSpecificConfig: 形式 5 ビット（2 = LC）・レート 4 ビット（15 = 別に書く）・
    // 配置 4 ビット・1 パケットが 960 の印 1 ビット。
    let head = params.extra_data.as_deref()?.get(..2)?;
    let rate = (head[0] & 7) << 1 | head[1] >> 7;
    (head[0] >> 3 == 2 && rate != 15 && head[1] & 4 == 0).then_some(1_024)
}

/// 動画 `source` の音声だけを、圧縮されたまま .m4a として `out`（読み書きできる空のファイル）へ書く。
///
/// `frames` は元の動画を開いたときの長さ。そのまま移せない形式・壊れた動画なら `false`
/// （途中まで書いていることがある）。`advance` には読んだバイト数を渡す。
pub fn copy_audio(
    source: &AudioSource,
    frames: u64,
    out: &File,
    advance: &mut dyn FnMut(u64),
) -> Result<bool, AudioError> {
    let Ok(mut format) = probe_format(source_media(source)?, source.extension()) else {
        return Ok(false);
    };
    let Some((track, time_base, params)) = audio_track(format.as_ref()) else {
        return Ok(false);
    };
    let (Some(rate), Some(entry)) = (params.sample_rate, sample_entry(&params)) else {
        return Ok(false);
    };
    // Matroska の時刻は 1 ms 刻みなので、1 フレーム刻みにならす。MP4 は刻みごと移す。
    let coarse = format.format_info().format == FORMAT_ID_MKV;
    let timescale = match time_base {
        _ if coarse => rate,
        Some(base) if base.numer.get() == 1 => base.denom.get(),
        _ => return Ok(false),
    };
    let rounding = 2 * ts_to_frame(Timestamp::new(1), time_base, rate);

    let failed = |e: io::Error| AudioError::io(tr!("audioExtract.write"), &e);
    let mut file = BufWriter::with_capacity(1 << 20, out);
    // 音声の入れ物（mdat）の大きさは、書き終えてから 64 ビットの欄に入れる。
    let mut head = atom(*b"ftyp", &[b"M4A \0\0\0\0M4A isom"]);
    head.extend_from_slice(b"\0\0\0\x01mdat\0\0\0\0\0\0\0\0");
    file.write_all(&head).map_err(failed)?;
    let start = head.len() as u64;

    let mut samples: Vec<Sample> = Vec::new();
    let mut written = Hasher::new();
    let (mut next, mut end, mut bytes) = (0, 0, 0_u64);
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            // 書きかけの Matroska は、読める所までを長さとしている。
            Err(e) if coarse && is_end_of_file(&e) => break,
            Err(_) => return Ok(false),
        };
        advance(packet.data.len() as u64);
        if packet.track_id != track {
            continue;
        }
        let size = u32::try_from(packet.data.len()).unwrap_or(0);
        if size == 0 || packet.trim_start.get() != 0 || packet.trim_end.get() != 0 {
            return Ok(false);
        }
        let mut at = u64::try_from(packet.pts.get()).unwrap_or(0);
        if coarse {
            let Some(length) = packet_frames(&params) else {
                return Ok(false);
            };
            // 読み手と同じく、丸めの範囲のずれは続きとみなす。
            at = ts_to_frame(packet.pts, time_base, rate);
            if at.abs_diff(next) <= rounding {
                at = next;
            }
            next = at.saturating_add(length);
            if at >= frames {
                // 長さの外（最後のパケットの長さが書かれていない）。読み手も渡さない。
                continue;
            }
        }
        if samples.is_empty() && at > 0 {
            // 遅れて始まる音声: 始まるまでの間を、中身の無いパケットで表す（読み手は無音にする）。
            samples.push(Sample { at: 0, size: 0 });
        }
        if samples.last().is_some_and(|last| at < last.at) {
            return Ok(false);
        }
        end = at.saturating_add(packet.dur.get());
        digest(&mut written, at, &packet.data);
        file.write_all(&packet.data).map_err(failed)?;
        bytes += u64::from(size);
        samples.push(Sample { at, size });
    }
    if coarse {
        end = frames;
    }
    let Some(movie) = movie(&samples, end, timescale, &entry, start) else {
        return Ok(false);
    };
    file.write_all(&movie).map_err(failed)?;
    file.seek(SeekFrom::Start(start - 8)).map_err(failed)?;
    file.write_all(&(bytes + 16).to_be_bytes())
        .map_err(failed)?;
    file.flush().map_err(failed)?;
    drop(file);

    let copy = || -> Result<Box<File>, AudioError> {
        let mut copy = out.try_clone().map_err(failed)?;
        copy.seek(SeekFrom::Start(0)).map_err(failed)?;
        Ok(Box::new(copy))
    };
    Ok(same_shape(copy()?, &params, frames) && same_packets(copy()?, &params, written))
}

/// 元の動画と同じ形の音声として開けるか。
fn same_shape(file: Box<File>, params: &AudioCodecParameters, frames: u64) -> bool {
    FileAudio::from_media(file, Some("m4a")).is_ok_and(|audio| {
        audio.frames() == frames
            && Some(audio.sample_rate()) == params.sample_rate
            && Some(usize::from(audio.channels()))
                == params
                    .channels
                    .as_ref()
                    .map(symphonia::core::audio::Channels::count)
    })
}

/// 書いたパケットと復号の設定を、そのまま読み戻せるか。
fn same_packets(file: Box<File>, params: &AudioCodecParameters, written: Hasher) -> bool {
    let Ok(mut format) = probe_format(file, Some("m4a")) else {
        return false;
    };
    let Some((track, _, copied)) = audio_track(format.as_ref()) else {
        return false;
    };
    if copied.codec != params.codec || copied.extra_data != params.extra_data {
        return false;
    }
    let mut read = Hasher::new();
    loop {
        match format.next_packet() {
            Ok(Some(packet)) if packet.track_id == track => {
                if !packet.data.is_empty() {
                    let at = u64::try_from(packet.pts.get()).unwrap_or(0);
                    digest(&mut read, at, &packet.data);
                }
            }
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(_) => return false,
        }
    }
    read.finalize() == written.finalize()
}

/// MP4 の箱（大きさ・種類・中身）。
fn atom(kind: [u8; 4], parts: &[&[u8]]) -> Vec<u8> {
    let body: usize = parts.iter().map(|p| p.len()).sum();
    let mut out = Vec::with_capacity(8 + body);
    out.extend_from_slice(&u32::try_from(8 + body).unwrap_or(0).to_be_bytes());
    out.extend_from_slice(&kind);
    for part in parts {
        out.extend_from_slice(part);
    }
    out
}

/// 32 ビットの数を並べる。
fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_be_bytes()).collect()
}

/// 音声の形式の記録（stsd の中身）。AAC 以外は `None`（MP4 に入れると読み手が開けないものがある）。
fn sample_entry(params: &AudioCodecParameters) -> Option<Vec<u8>> {
    if params.codec != CODEC_ID_AAC {
        return None;
    }
    let channels = u16::try_from(params.channels.as_ref()?.count()).ok()?;
    let rate = u16::try_from(params.sample_rate?).ok()?;
    Some(atom(
        *b"mp4a",
        &[
            &[0, 0, 0, 0, 0, 0, 0, 1],
            &[0; 8],
            &channels.to_be_bytes(),
            &[0, 16, 0, 0, 0, 0],
            &rate.to_be_bytes(),
            &[0, 0],
            &esds(params.extra_data.as_deref()?)?,
        ],
    ))
}

/// AAC の復号の設定（MPEG-4 の記述子を入れ子にしたもの）。
fn esds(config: &[u8]) -> Option<Vec<u8>> {
    let descriptor = |tag: u8, parts: &[&[u8]]| -> Option<Vec<u8>> {
        let body = parts.concat();
        let len = u8::try_from(body.len()).ok().filter(|len| *len < 0x80)?;
        Some([&[tag, len], body.as_slice()].concat())
    };
    let specific = descriptor(5, &[config])?;
    let decoder = descriptor(4, &[&[0x40, 0x15], &[0; 11], &specific])?;
    let stream = descriptor(3, &[&[0, 1, 0], &decoder, &[6, 1, 2]])?;
    Some(atom(*b"esds", &[&[0; 4], &stream]))
}

/// 音声の目次（moov）。`start` は最初のパケットの位置。表せない時刻・大きさなら `None`。
#[allow(clippy::too_many_lines)] // MP4 の箱を順に並べるだけ
fn movie(
    samples: &[Sample],
    end: u64,
    timescale: u32,
    entry: &[u8],
    start: u64,
) -> Option<Vec<u8>> {
    let count = u32::try_from(samples.len()).ok().filter(|n| *n > 0)?;
    // 続いて始まる同じ長さのパケットをまとめる。
    let mut times: Vec<[u32; 2]> = Vec::new();
    let ends = samples.iter().skip(1).map(|s| s.at).chain([end]);
    for (sample, end) in samples.iter().zip(ends) {
        let length = u32::try_from(end.checked_sub(sample.at)?).ok()?;
        match times.last_mut() {
            Some([n, same]) if *same == length => *n += 1,
            _ => times.push([1, length]),
        }
    }
    let (full, rest) = (count / SAMPLES_PER_CHUNK, count % SAMPLES_PER_CHUNK);
    let mut groups = Vec::new();
    if full > 0 {
        groups.push([1, SAMPLES_PER_CHUNK, 1]);
    }
    if rest > 0 {
        groups.push([full + 1, rest, 1]);
    }
    let mut position = start;
    let mut offsets = Vec::new();
    for chunk in samples.chunks(SAMPLES_PER_CHUNK as usize) {
        offsets.extend_from_slice(&position.to_be_bytes());
        position += chunk.iter().map(|s| u64::from(s.size)).sum::<u64>();
    }
    let sizes: Vec<u32> = samples.iter().map(|s| s.size).collect();
    let len = |n: usize| u32::try_from(n).ok();
    let table = atom(
        *b"stbl",
        &[
            &atom(*b"stsd", &[&words(&[0, 1]), entry]),
            &atom(
                *b"stts",
                &[
                    &words(&[0, len(times.len())?]),
                    &words(times.as_flattened()),
                ],
            ),
            &atom(
                *b"stsc",
                &[
                    &words(&[0, len(groups.len())?]),
                    &words(groups.as_flattened()),
                ],
            ),
            &atom(*b"stsz", &[&words(&[0, 0, count]), &words(&sizes)]),
            &atom(*b"co64", &[&words(&[0, len(offsets.len() / 8)?]), &offsets]),
        ],
    );

    let matrix = words(&[0x1_0000, 0, 0, 0, 0x1_0000, 0, 0, 0, 0x4000_0000]);
    let duration = end.to_be_bytes();
    let version1 = [1, 0, 0, 0];
    let header = atom(
        *b"mvhd",
        &[
            &version1,
            &[0; 16],
            &timescale.to_be_bytes(),
            &duration,
            &[0, 1, 0, 0, 1, 0],
            &[0; 10],
            &matrix,
            &[0; 24],
            &words(&[2]),
        ],
    );
    let track_header = atom(
        *b"tkhd",
        &[
            &[1, 0, 0, 7],
            &[0; 16],
            &words(&[1, 0]),
            &duration,
            &[0; 12],
            &[1, 0, 0, 0],
            &matrix,
            &[0; 8],
        ],
    );
    let media = atom(
        *b"mdia",
        &[
            // 言語は「不明」（und）。
            &atom(
                *b"mdhd",
                &[
                    &version1,
                    &[0; 16],
                    &timescale.to_be_bytes(),
                    &duration,
                    &[0x55, 0xc4, 0, 0],
                ],
            ),
            &atom(*b"hdlr", &[&[0; 8], b"soun", &[0; 12], b"\0"]),
            &atom(
                *b"minf",
                &[
                    &atom(*b"smhd", &[&[0; 8]]),
                    &atom(
                        *b"dinf",
                        &[&atom(
                            *b"dref",
                            &[&words(&[0, 1]), &atom(*b"url ", &[&[0, 0, 0, 1]])],
                        )],
                    ),
                    &table,
                ],
            ),
        ],
    );
    let movie = atom(
        *b"moov",
        &[&header, &atom(*b"trak", &[&track_header, &media])],
    );
    // 目次が 4 GB を超える長さは表せない。
    u32::try_from(movie.len()).ok().map(|_| movie)
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::{open_audio, read_all};

    /// 音声と映像の入った短い動画（ffmpeg で作成）。
    fn fixture(name: &str) -> AudioSource {
        AudioSource::file(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures")
                .join(name),
        )
    }

    fn extract(source: &AudioSource, tag: &str) -> Option<PathBuf> {
        let path =
            std::env::temp_dir().join(format!("audio-extract-{}-{tag}.m4a", std::process::id()));
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)
            .unwrap();
        let frames = open_audio(&source.path).unwrap().frames();
        let mut read = 0;
        let done = copy_audio(source, frames, &file, &mut |n| read += n).unwrap();
        assert!(!done || read > 0);
        done.then_some(path)
    }

    /// 取り出した音声は、元の動画と 1 サンプルも違わず、どこから読んでも同じ。
    fn assert_same(source: &AudioSource, copy: &Path) {
        let mut original = open_audio(&source.path).unwrap();
        let mut copy = open_audio(copy).unwrap();
        assert_eq!(
            (
                original.sample_rate(),
                original.channels(),
                original.frames()
            ),
            (copy.sample_rate(), copy.channels(), copy.frames())
        );
        let frames = usize::try_from(original.frames()).unwrap() * usize::from(copy.channels());
        let (a, b) = (
            read_all(original.as_mut()).unwrap(),
            read_all(copy.as_mut()).unwrap(),
        );
        assert!(a.len() >= frames && b.len() >= frames);
        assert!(a[..frames].iter().eq(&b[..frames]), "音が違う");
        assert_eq!(original.damaged(), copy.damaged());
        // 移った先の最初のパケットは、前のパケットとの重ね合わせが無いので少し違う。その後ろを比べる。
        for start in [40_000, 100, 70_000, 9_000] {
            let mut part = Vec::new();
            copy.read_at(start, 5_000, &mut part).unwrap();
            let channels = usize::from(copy.channels());
            let from = usize::try_from(start).unwrap() * channels;
            assert_eq!(part.len(), 5_000 * channels);
            let near = |(x, y): (&f32, &f32)| (x - y).abs() < 1e-4;
            let settled = 4_000 * channels;
            assert!(
                part[settled..].iter().zip(&b[from + settled..]).all(near),
                "{start}"
            );
        }
    }

    #[test]
    fn 動画の音声を圧縮されたまま取り出せる() {
        for name in ["video.mp4", "video.mkv", "video-late.mkv", "tone.mkv"] {
            let source = fixture(name);
            assert!(has_video(&source).unwrap(), "{name}");
            let copy = extract(&source, name).unwrap_or_else(|| panic!("{name}"));
            assert_same(&source, &copy);
            assert!(!has_video(&AudioSource::file(copy.clone())).unwrap());
            assert!(
                std::fs::metadata(&copy).unwrap().len()
                    < std::fs::metadata(&source.path).unwrap().len(),
                "{name}"
            );
            std::fs::remove_file(copy).unwrap();
        }
    }

    #[test]
    fn 音声だけのファイルは動画とみなさない() {
        assert!(!has_video(&fixture("tone.m4a")).unwrap());
    }

    /// 手元の動画で確かめる: `VIDEO=<path>[:<path>…] cargo test -p audio -- --ignored 手元の動画`
    #[test]
    #[ignore = "動画のファイルが要る"]
    fn 手元の動画から取り出した音声は元と同じ() {
        for (i, path) in std::env::split_paths(&std::env::var_os("VIDEO").unwrap()).enumerate() {
            let source = AudioSource::file(path.clone());
            print!("{} 映像={} ", path.display(), has_video(&source).unwrap());
            match extract(&source, &format!("local{i}")) {
                Some(copy) => {
                    assert_same(&source, &copy);
                    println!("{} バイト", std::fs::metadata(&copy).unwrap().len());
                    std::fs::remove_file(copy).unwrap();
                }
                None => println!("そのまま移せない"),
            }
        }
    }
}
