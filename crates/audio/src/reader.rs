//! 位置を指定して音声を読む（再生・部分読み込み, 基本仕様 §5）。
//!
//! 音声全体をメモリに載せず、要求された位置の周辺だけを読む。
//! - [`JournalAudio`] は録音ジャーナル。ブロックの索引を作り、必要なブロックだけ読む。
//! - [`FileAudio`] は取り込んだ音声ファイル（symphonia）。続きの位置なら順に、離れた位置ならシークして読む。
//! - 4 GB を超える WAV（RF64）は `rf64` で読む。

use messages::tr;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::{Error as SymphoniaError, SeekErrorKind};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::well_known::{
    FORMAT_ID_ADTS, FORMAT_ID_FLAC, FORMAT_ID_MKV, FORMAT_ID_MP1, FORMAT_ID_MP2, FORMAT_ID_MP3,
};
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{TimeBase, Timestamp};

use crate::AudioError;
use crate::journal::{BlockIndex, JournalFormat, index_blocks, read_block_at};
use crate::rf64::{self, Rf64Audio};

/// 位置を指定して読める音声。
pub trait AudioReader: Send {
    fn sample_rate(&self) -> u32;
    fn channels(&self) -> u16;
    /// 全体のフレーム数。
    fn frames(&self) -> u64;
    /// 長さがファイルに書かれておらず、数えて決めたか（MP3・AAC の一部など）。
    /// 以前の版は推定した長さを使っていたので、記録と違っても同じ音声のことがある。
    fn length_counted(&self) -> bool {
        false
    }
    /// これまでに読んだ中で、壊れて読めなかった所（先頭フレーム, フレーム数）。読んだ順。
    fn damaged(&self) -> &[(u64, u64)] {
        &[]
    }
    /// `start` から最大 `max` フレームを `out` へ追記する（インターリーブ）。読めたフレーム数を返す。
    /// 末尾より後ろなら 0。途中に読めない所があれば、その長さの無音を返す（後ろの位置をずらさない）。
    fn read_at(&mut self, start: u64, max: usize, out: &mut Vec<f32>) -> Result<usize, AudioError>;
}

/// 録音ジャーナルを読む。
#[derive(Debug)]
pub struct JournalAudio {
    file: File,
    format: JournalFormat,
    blocks: Vec<BlockIndex>,
    frames: u64,
    /// 直前に読んだブロック（続けて読むときに読み直さない）。
    cached: Option<(usize, Vec<f32>)>,
}

impl JournalAudio {
    /// 完全なブロックだけを索引する（書きかけの末尾は読まない）。
    pub fn open(path: &Path) -> Result<Self, AudioError> {
        let mut file = File::open(path).map_err(|e| AudioError::io(tr!("audioReader.open"), &e))?;
        let (format, blocks) = index_blocks(&mut file)?;
        let frames = blocks
            .last()
            .map_or(0, |b| b.first_frame + u64::from(b.frames));
        Ok(Self {
            file,
            format,
            blocks,
            frames,
            cached: None,
        })
    }
}

impl AudioReader for JournalAudio {
    fn sample_rate(&self) -> u32 {
        self.format.sample_rate
    }

    fn channels(&self) -> u16 {
        self.format.channels
    }

    fn frames(&self) -> u64 {
        self.frames
    }

    fn read_at(&mut self, start: u64, max: usize, out: &mut Vec<f32>) -> Result<usize, AudioError> {
        let channels = usize::from(self.format.channels);
        let mut position = start;
        let mut read = 0;
        while read < max && position < self.frames {
            let index = self
                .blocks
                .partition_point(|b| b.first_frame + u64::from(b.frames) <= position);
            let block = self.blocks[index];
            if self.cached.as_ref().is_none_or(|(i, _)| *i != index) {
                let samples = read_block_at(&mut self.file, &block, self.format)?;
                self.cached = Some((index, samples));
            }
            let samples = &self.cached.as_ref().expect("直前に読んだ").1;
            let offset = usize::try_from(position - block.first_frame).unwrap_or(usize::MAX);
            let take = (block.frames as usize - offset).min(max - read);
            out.extend_from_slice(&samples[offset * channels..(offset + take) * channels]);
            read += take;
            position += take as u64;
        }
        Ok(read)
    }
}

/// 次に渡す音声の直前にあったもの。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Before {
    /// 開いた・シークした（ここからのずれは形式によるもので、破損ではない）。
    Start,
    /// 渡した音声。
    Audio,
    /// デコードできずに飛ばしたパケット。
    Damage,
}

/// 音声ファイルを読む（WAV・FLAC・MP3・AAC・Ogg Vorbis 等）。
pub struct FileAudio {
    /// 開き直している間だけ `None`（開き直しに失敗すると `None` のまま）。
    format: Option<Box<dyn FormatReader>>,
    /// Matroska（mkv・webm）だけが持つ、最後に読んだパケットの先頭の次の位置。
    /// シークせず、ここからパケットを読み飛ばして移る。
    skipped: Option<u64>,
    extension: Option<String>,
    decoder: Box<dyn AudioDecoder>,
    track: u32,
    time_base: Option<TimeBase>,
    rate: u32,
    channels: u16,
    frames: u64,
    /// 長さが書かれていないので数えた。
    counted: bool,
    /// 1 つでもデコードできた（以後の「対応していない」は、壊れたパケットの読み違い）。
    decoded: bool,
    /// デコード済みでまだ渡していない音声と、その先頭のフレーム位置。
    pending: Vec<f32>,
    pending_start: u64,
    scratch: Vec<f32>,
    ended: bool,
    before: Before,
    damaged: Vec<(u64, u64)>,
    /// 最後に読んだパケットの先頭。
    last_packet: u64,
}

impl std::fmt::Debug for FileAudio {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FileAudio")
            .field("rate", &self.rate)
            .field("channels", &self.channels)
            .field("frames", &self.frames)
            .finish_non_exhaustive()
    }
}

/// 長さの推定をさせないために、必要な間だけ大きさを隠す読み出し元。
///
/// symphonia は長さの書かれていない MP3・AAC（ADTS）の長さを、始めの方のビットレートから推定する。
/// 可変ビットレートでは大きく外れ、短ければ末尾が失われる。大きさが分からなければ推定しない。
struct Measured {
    media: Box<dyn MediaSource>,
    hide_length: Arc<AtomicBool>,
}

impl Read for Measured {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.media.read(buf)
    }
}

impl Seek for Measured {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.media.seek(pos)
    }
}

impl MediaSource for Measured {
    fn is_seekable(&self) -> bool {
        self.media.is_seekable()
    }
    fn byte_len(&self) -> Option<u64> {
        if self.hide_length.load(Ordering::Relaxed) {
            return None;
        }
        self.media.byte_len()
    }
}

/// 形式を判別する。長さは、ファイルに書かれているときだけ入る（推定値は入らない）。
pub(crate) fn probe_format(
    media: Box<dyn MediaSource>,
    extension: Option<&str>,
) -> Result<Box<dyn FormatReader>, SymphoniaError> {
    let mut hint = Hint::new();
    if let Some(ext) = extension {
        hint.with_extension(ext);
    }
    let probe = |stream| {
        symphonia::default::get_probe().probe(
            &hint,
            stream,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
    };
    let hide_length = Arc::new(AtomicBool::new(false));
    let media = Measured {
        media,
        hide_length: Arc::clone(&hide_length),
    };
    let format = probe(MediaSourceStream::new(
        Box::new(media),
        MediaSourceStreamOptions::default(),
    ))?;
    let estimates = [FORMAT_ID_MP1, FORMAT_ID_MP2, FORMAT_ID_MP3, FORMAT_ID_ADTS]
        .contains(&format.format_info().format);
    if !estimates {
        return Ok(format);
    }
    let mut stream = format.into_inner();
    stream.seek(SeekFrom::Start(0))?;
    hide_length.store(true, Ordering::Relaxed);
    let format = probe(stream);
    hide_length.store(false, Ordering::Relaxed);
    format
}

pub(crate) fn is_end_of_file(error: &SymphoniaError) -> bool {
    matches!(error, SymphoniaError::IoError(e) if e.kind() == io::ErrorKind::UnexpectedEof)
}

fn decode_error(context: &str, e: &SymphoniaError) -> AudioError {
    match e {
        SymphoniaError::IoError(io) => AudioError::io(context, io),
        other => AudioError::Format(format!("{context}: {other}")),
    }
}

impl FileAudio {
    pub fn open(path: &Path) -> Result<Self, AudioError> {
        let file = File::open(path).map_err(|e| AudioError::io(tr!("audioReader.open2"), &e))?;
        let extension = path.extension().and_then(|e| e.to_str());
        Self::from_media(Box::new(file), extension)
    }

    /// 任意の読み出し元（ファイルの一部など）から開く。`extension` は形式の手がかり。
    pub fn from_media(
        media: Box<dyn MediaSource>,
        extension: Option<&str>,
    ) -> Result<Self, AudioError> {
        let mut format = probe_format(media, extension)
            .map_err(|e| decode_error(tr!("audioReader.fromMedia"), &e))?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or_else(|| AudioError::Format(tr!("audioReader.fromMedia2").into()))?;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or_else(|| AudioError::Format(tr!("audioReader.fromMedia3").into()))?
            .clone();
        let rate = params
            .sample_rate
            .ok_or_else(|| AudioError::Format(tr!("audioReader.fromMedia4").into()))?;
        let channels = params
            .channels
            .as_ref()
            .map(symphonia::core::audio::Channels::count)
            .and_then(|c| u16::try_from(c).ok())
            .filter(|c| *c > 0)
            .ok_or_else(|| AudioError::Format(tr!("audioReader.fromMedia5").into()))?;
        let (id, time_base, known) = (track.id, track.time_base, track.num_frames);
        let matroska = format.format_info().format == FORMAT_ID_MKV;
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(&params, &AudioDecoderOptions::default())
            .map_err(|e| decode_error(tr!("audioReader.fromMedia6"), &e))?;
        let frames = match known {
            Some(n) => n,
            // 長さが書かれていない形式は、デコードせずにパケットの長さを数える。
            None => count_frames(format.as_mut(), id, time_base, rate)?,
        };
        let mut audio = Self {
            format: Some(format),
            skipped: matroska.then_some(0),
            extension: extension.map(str::to_owned),
            decoder,
            track: id,
            time_base,
            rate,
            channels,
            frames,
            counted: known.is_none(),
            decoded: false,
            pending: Vec::new(),
            pending_start: 0,
            scratch: Vec::new(),
            // 長さを数えた後は、読み手が終わりにいる。
            ended: known.is_none(),
            before: Before::Start,
            damaged: Vec::new(),
            last_packet: 0,
        };
        if known.is_none() {
            audio.seek(0)?;
        }
        Ok(audio)
    }

    /// トラックの時刻 → フレーム位置。
    fn ts_to_frame(&self, ts: Timestamp) -> u64 {
        ts_to_frame(ts, self.time_base, self.rate)
    }

    fn reader(&mut self) -> Result<&mut Box<dyn FormatReader>, AudioError> {
        self.format
            .as_mut()
            .ok_or_else(|| AudioError::Format(tr!("audioReader.reader").into()))
    }

    /// 同じ音声を先頭から開き直す。
    fn reopen(&mut self) -> Result<(), AudioError> {
        self.reader()?;
        let Some(format) = self.format.take() else {
            return Ok(());
        };
        let mut stream = format.into_inner();
        stream
            .seek(SeekFrom::Start(0))
            .map_err(|e| AudioError::io(tr!("audioReader.reopen"), &e))?;
        self.format = Some(
            probe_format(Box::new(stream), self.extension.as_deref())
                .map_err(|e| decode_error(tr!("audioReader.reopen"), &e))?,
        );
        Ok(())
    }

    /// MPEG 音声（MP3 など）か。位置は先頭からパケットを数えて決まるので、途中が壊れて失われると、
    /// 書かれた長さより早く終わる。
    fn is_mpeg(&self) -> bool {
        self.format.as_ref().is_some_and(|format| {
            [FORMAT_ID_MP1, FORMAT_ID_MP2, FORMAT_ID_MP3].contains(&format.format_info().format)
        })
    }

    fn is_flac(&self) -> bool {
        self.format
            .as_ref()
            .is_some_and(|format| format.format_info().format == FORMAT_ID_FLAC)
    }

    /// FLAC で `frame` か、その少し手前へ移る。余りは読み出しで捨てる。
    fn seek_flac(&mut self, frame: u64) -> Result<(), AudioError> {
        // symphonia 0.6 の FLAC のシークは、探索の 1 回目がフレームの先頭ちょうどに当たると、前に読んだ
        // フレームの番号を忘れない。それより小さい番号のフレームは読み飛ばされ、音が大きく抜ける。
        // 後ろへ戻るときは、先に先頭のフレームを読んで番号を 0 に戻しておく。
        let back = frame < self.last_packet;
        let direct = (!back || self.seek_format(0).is_ok()) && {
            if back {
                let _ = self.reader()?.next_packet();
            }
            self.seek_format(frame).is_ok()
        };
        if direct {
            return Ok(());
        }
        // 最後のフレームが大きい（約 8 KB を超える）と、その近くへのシークがファイルの終わりに当たって
        // 失敗する。開き直して手前へ移る。
        self.reopen()?;
        let target = frame.saturating_sub(u64::from(self.rate));
        if target > 0 {
            self.seek_format(target)?;
        }
        Ok(())
    }

    /// `frame` へ移る。音声がその前で終わっていれば `false`。
    fn seek_format(&mut self, frame: u64) -> Result<bool, AudioError> {
        let ts = match self.time_base {
            Some(tb) => {
                let ticks = u128::from(frame) * u128::from(tb.denom.get())
                    / (u128::from(self.rate) * u128::from(tb.numer.get()));
                i64::try_from(ticks).unwrap_or(i64::MAX)
            }
            None => i64::try_from(frame).unwrap_or(i64::MAX),
        };
        let to = SeekTo::Timestamp {
            ts: Timestamp::new(ts),
            track_id: self.track,
        };
        match self.reader()?.seek(SeekMode::Accurate, to) {
            Ok(_) => Ok(true),
            Err(e)
                if self.is_mpeg()
                    && (is_end_of_file(&e)
                        || matches!(e, SymphoniaError::SeekError(SeekErrorKind::OutOfRange))) =>
            {
                Ok(false)
            }
            Err(e) => Err(decode_error(tr!("audioReader.reopen"), &e)),
        }
    }

    /// `frame` へ移る。音声がその前で終わっていれば `false`。
    fn seek(&mut self, frame: u64) -> Result<bool, AudioError> {
        if let Some(skipped) = self.skipped {
            self.skip_to(frame, skipped)?;
            return Ok(true);
        }
        // symphonia の MP4 は、終わりまで読んだ後にシークすると続きを読めない。
        if self.ended {
            self.reopen()?;
        }
        let found = if self.is_flac() {
            self.seek_flac(frame)?;
            true
        } else {
            self.seek_format(frame)?
        };
        self.restart();
        Ok(found)
    }

    /// パケットを読み飛ばして `frame` の少し手前へ移る（Matroska）。
    ///
    /// symphonia の Matroska のシークは、終わりまで読んだ後は失敗し、索引がクラスターの途中を
    /// 指すファイル（ffmpeg が書く動画など）ではパケットの時刻がずれるので使わない。
    fn skip_to(&mut self, frame: u64, mut skipped: u64) -> Result<(), AudioError> {
        // 手前から読み始めて、デコーダーを慣らす。余りは読み出しで捨てる。
        let target = frame.saturating_sub(u64::from(self.rate));
        if self.ended || skipped > target {
            self.reopen()?;
            skipped = 0;
        }
        self.restart();
        while skipped < target {
            match self.reader()?.next_packet() {
                Ok(Some(packet)) if packet.track_id == self.track => {
                    skipped = self.ts_to_frame(packet.pts) + 1;
                }
                Ok(Some(_)) => {}
                Ok(None) => break,
                Err(e) if is_end_of_file(&e) => break,
                Err(e) => return Err(decode_error(tr!("audioReader.reopen"), &e)),
            }
        }
        self.skipped = Some(skipped);
        Ok(())
    }

    /// 移った先から読み始める。
    fn restart(&mut self) {
        self.decoder.reset();
        self.pending.clear();
        // シーク後の最初のパケットの位置で正しい先頭が決まる。
        self.pending_start = u64::MAX;
        self.ended = false;
        self.before = Before::Start;
    }

    /// `at` から `len` フレームが読めない。破損によるものなら、今回の読み出しに入る `now` フレームを記録する。
    ///
    /// 壊れたパケットを飛ばしたときのほか、壊れたページごと読み手が捨てて位置が飛んだときも当たる。
    /// ごく短い飛び（時刻の刻みの丸め）は破損としない。
    fn note_missing(&mut self, at: u64, len: u64, now: u64) {
        if let Some((start, known)) = self.damaged.last_mut()
            && *start + *known == at
        {
            *known += now;
        } else if self.before == Before::Damage
            || (self.before == Before::Audio && len >= u64::from(self.rate) / 50)
        {
            self.damaged.push((at, now));
        }
    }

    /// 書かれた長さより早い `at` で終わった（MPEG 音声）。足りない分は、壊れて失われた所の長さに当たる。
    ///
    /// 失われた所の後ろは前へ詰まるので、壊れた所が分かっていれば、最後の所の長さに足す。
    /// 分かっていなければ、数パケットの差は長さの数え方の違いとして無視する。
    fn note_shortage(&mut self, at: u64) {
        let missing = self.frames.saturating_sub(at);
        if self.before != Before::Audio || missing == 0 {
            return;
        }
        match self.damaged.last_mut() {
            Some((_, known)) => *known += missing,
            None if missing >= u64::from(self.rate) / 5 => self.damaged.push((at, missing)),
            None => {}
        }
    }

    /// 次のパケットをデコードして `pending` に足す。終わりなら `false`。
    fn decode_next(&mut self) -> Result<bool, AudioError> {
        loop {
            let packet = match self.reader()?.next_packet() {
                Ok(Some(packet)) => packet,
                Ok(None) => return Ok(false),
                Err(SymphoniaError::ResetRequired) => {
                    self.decoder.reset();
                    continue;
                }
                // 長さの書かれていない音声と MPEG 音声は、書きかけの最後のパケットの前で終わる（数えたときと同じ）。
                Err(e) if (self.counted || self.is_mpeg()) && is_end_of_file(&e) => {
                    return Ok(false);
                }
                Err(e) => return Err(decode_error(tr!("audioReader.decodeNext"), &e)),
            };
            // 中身の無いパケットは、音声が始まるまでの間を表す（`extract`）。
            if packet.track_id != self.track || packet.data.is_empty() {
                continue;
            }
            let at = self.ts_to_frame(packet.pts);
            self.skipped = self.skipped.map(|_| at + 1);
            self.last_packet = at;
            match self.decoder.decode(&packet) {
                Ok(buffer) => {
                    self.scratch.clear();
                    buffer.copy_to_vec_interleaved(&mut self.scratch);
                    self.decoded = true;
                }
                // 壊れたパケットは飛ばす（位置は次のパケットで合わせ、間は `read_at` が無音で埋める）。
                Err(SymphoniaError::DecodeError(_) | SymphoniaError::IoError(_)) => {
                    self.before = Before::Damage;
                    continue;
                }
                Err(SymphoniaError::Unsupported(_)) if self.decoded => {
                    self.before = Before::Damage;
                    continue;
                }
                Err(e) => return Err(decode_error(tr!("audioReader.decodeNext2"), &e)),
            }
            let channels = usize::from(self.channels);
            let expected = self
                .pending_start
                .saturating_add((self.pending.len() / channels) as u64);
            // 時刻の目盛りが粗い形式（Matroska は 1 ms）では、続きのパケットの時刻も丸めでずれる。
            let rounding = 2 * ts_to_frame(Timestamp::new(1), self.time_base, self.rate);
            let continues = self.pending_start != u64::MAX
                && (at == expected
                    || (self.skipped.is_some() && at.abs_diff(expected) <= rounding));
            if !continues {
                self.pending.clear();
                self.pending_start = at;
            }
            self.pending.extend_from_slice(&self.scratch);
            return Ok(true);
        }
    }
}

/// 読み進めた方が速い距離（フレーム）。これより先はシークする。
const NEAR: u64 = 1 << 16;

impl AudioReader for FileAudio {
    fn sample_rate(&self) -> u32 {
        self.rate
    }

    fn channels(&self) -> u16 {
        self.channels
    }

    fn frames(&self) -> u64 {
        self.frames
    }

    fn length_counted(&self) -> bool {
        self.counted
    }

    fn damaged(&self) -> &[(u64, u64)] {
        &self.damaged
    }

    fn read_at(&mut self, start: u64, max: usize, out: &mut Vec<f32>) -> Result<usize, AudioError> {
        let channels = usize::from(self.channels);
        if start >= self.frames || max == 0 {
            return Ok(0);
        }
        let known = self.pending_start != u64::MAX;
        let buffered_end = self
            .pending_start
            .saturating_add((self.pending.len() / channels) as u64);
        // 読み込み済みの範囲か、その少し先なら読み進める。それ以外（後ろ・遠く）はシークする。
        let reachable = known && start >= self.pending_start && start < buffered_end + NEAR;
        if !reachable && !self.seek(start)? {
            // 書かれた長さより早く終わっている。下で、残りを読めなかった所として扱う。
            self.pending_start = start;
            self.ended = true;
            self.before = Before::Damage;
        }
        let mut read = 0;
        while read < max {
            let buffered_end = self
                .pending_start
                .saturating_add((self.pending.len() / channels) as u64);
            if self.pending_start != u64::MAX
                && start + read as u64 >= self.pending_start
                && (start + read as u64) < buffered_end
            {
                let offset =
                    usize::try_from(start + read as u64 - self.pending_start).unwrap_or(usize::MAX);
                let available = self.pending.len() / channels - offset;
                let take = available.min(max - read);
                out.extend_from_slice(&self.pending[offset * channels..(offset + take) * channels]);
                read += take;
                self.before = Before::Audio;
                // 渡した分より前は捨てる（バッファを小さく保つ）。
                let drop = (offset + take) * channels;
                self.pending.drain(..drop);
                self.pending_start += (offset + take) as u64;
                continue;
            }
            // 読めた音声が要求より後ろから始まる: 間は壊れて読めなかった所。無音で埋めて先へ進む。
            // 埋めないと、ここで音声が終わったように見え、残りが失われる。
            if !self.pending.is_empty() && start + (read as u64) < self.pending_start {
                let at = start + read as u64;
                let missing = self.pending_start - at;
                let gap = usize::try_from(missing)
                    .unwrap_or(usize::MAX)
                    .min(max - read);
                self.note_missing(at, missing, gap as u64);
                out.resize(out.len() + gap * channels, 0.0);
                read += gap;
                continue;
            }
            if self.ended || !self.decode_next()? {
                let at = start + read as u64;
                if self.is_mpeg() && !self.ended {
                    self.note_shortage(at);
                }
                self.ended = true;
                if self.before == Before::Damage && at < self.frames {
                    self.note_missing(at, self.frames - at, self.frames - at);
                    self.before = Before::Audio;
                }
                let rounded = at < self.frames && self.frames - at <= u64::from(self.rate) / 50;
                if self.counted || self.is_mpeg() || rounded {
                    // 数えた長さには、途中で切れた最後のパケットも入る。書かれた長さより早く終わる
                    // こともある。時刻の刻みの粗い動画から取り出した音声は、丸めの分だけ足りないことがある。
                    // どれも無音で長さをそろえる。
                    let rest = usize::try_from(self.frames.saturating_sub(at))
                        .unwrap_or(usize::MAX)
                        .min(max - read);
                    out.resize(out.len() + rest * channels, 0.0);
                    read += rest;
                    // 続けて読むときに、終わりを探し直さない。
                    self.pending.clear();
                    self.pending_start = at + rest as u64;
                }
                break;
            }
            // 要求より前で終わるパケットは捨てる。
            let end = self.pending_start + (self.pending.len() / channels) as u64;
            if end <= start + read as u64 {
                self.pending.clear();
                self.pending_start = end;
            }
        }
        Ok(read)
    }
}

pub(crate) fn ts_to_frame(ts: Timestamp, time_base: Option<TimeBase>, rate: u32) -> u64 {
    let ts = u64::try_from(ts.get()).unwrap_or(0);
    match time_base {
        Some(tb) => {
            let frames = u128::from(ts) * u128::from(tb.numer.get()) * u128::from(rate)
                / u128::from(tb.denom.get());
            u64::try_from(frames).unwrap_or(u64::MAX)
        }
        None => ts,
    }
}

fn count_frames(
    format: &mut dyn FormatReader,
    track: u32,
    time_base: Option<TimeBase>,
    rate: u32,
) -> Result<u64, AudioError> {
    let mut end = 0;
    loop {
        match format.next_packet() {
            Ok(Some(packet)) if packet.track_id == track => {
                let packet_end = packet
                    .pts
                    .get()
                    .saturating_add(i64::try_from(packet.dur.get()).unwrap_or(0));
                end = end.max(ts_to_frame(Timestamp::new(packet_end), time_base, rate));
            }
            Ok(Some(_)) => {}
            Ok(None) => return Ok(end),
            // 最後のパケットが途中で切れている: 読める所までを長さとする。
            Err(e) if is_end_of_file(&e) => return Ok(end),
            Err(e) => return Err(decode_error(tr!("audioReader.countFrames"), &e)),
        }
    }
}

/// 音声ファイルの中身を、形式に合う読み手で開く。
pub(crate) fn open_media(
    mut media: Box<dyn MediaSource>,
    extension: Option<&str>,
) -> Result<Box<dyn AudioReader>, AudioError> {
    if rf64::is_rf64(media.as_mut())? {
        Ok(Box::new(Rf64Audio::open(media)?))
    } else {
        Ok(Box::new(FileAudio::from_media(media, extension)?))
    }
}

/// 読み取り用に開く（拡張子 `.jrn` は録音ジャーナル）。
pub fn open_audio(path: &Path) -> Result<Box<dyn AudioReader>, AudioError> {
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("jrn"))
    {
        Ok(Box::new(JournalAudio::open(path)?))
    } else {
        let file = File::open(path).map_err(|e| AudioError::io(tr!("audioReader.open2"), &e))?;
        open_media(Box::new(file), path.extension().and_then(|e| e.to_str()))
    }
}

/// ファイルの一部のバイト範囲（.vdoc の無圧縮エントリ, 基本仕様 4.2）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ByteSlice {
    pub offset: u64,
    pub len: u64,
}

/// 音声の読み出し元: 音声ファイル・録音ジャーナル、またはファイル内の一部。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioSource {
    pub path: PathBuf,
    /// ファイルの一部だけが音声のとき（.vdoc 内の Stored エントリ）。
    pub slice: Option<ByteSlice>,
    /// 形式の手がかり（拡張子）。無ければ `path` の拡張子。
    pub extension: Option<String>,
}

impl AudioSource {
    /// ファイル全体が音声。
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            slice: None,
            extension: None,
        }
    }

    /// ファイル内の `slice` が音声（拡張子 `extension` の形式）。
    pub fn slice(path: impl Into<PathBuf>, slice: ByteSlice, extension: impl Into<String>) -> Self {
        Self {
            path: path.into(),
            slice: Some(slice),
            extension: Some(extension.into()),
        }
    }

    /// 形式の拡張子（小文字にしない）。
    pub fn extension(&self) -> Option<&str> {
        self.extension
            .as_deref()
            .or_else(|| self.path.extension().and_then(|e| e.to_str()))
    }

    /// 画面・ログ向けの表示。
    pub fn display(&self) -> String {
        match self.slice {
            None => self.path.display().to_string(),
            Some(s) => format!("{}@{}+{}", self.path.display(), s.offset, s.len),
        }
    }
}

/// ファイルの一部を 1 つのファイルとして読ませる。
#[derive(Debug)]
struct SliceFile {
    file: File,
    slice: ByteSlice,
    /// 範囲の先頭からの位置。
    position: u64,
}

impl Read for SliceFile {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let remaining = self.slice.len.saturating_sub(self.position);
        let want = usize::try_from(remaining).map_or(buf.len(), |r| r.min(buf.len()));
        if want == 0 {
            return Ok(0);
        }
        let n = self.file.read(&mut buf[..want])?;
        self.position += n as u64;
        Ok(n)
    }
}

impl Seek for SliceFile {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target = match pos {
            SeekFrom::Start(p) => Some(p),
            SeekFrom::End(d) => self.slice.len.checked_add_signed(d),
            SeekFrom::Current(d) => self.position.checked_add_signed(d),
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, tr!("audioReader.seek")))?;
        self.file
            .seek(SeekFrom::Start(self.slice.offset + target))?;
        self.position = target;
        Ok(target)
    }
}

impl MediaSource for SliceFile {
    fn is_seekable(&self) -> bool {
        true
    }
    fn byte_len(&self) -> Option<u64> {
        Some(self.slice.len)
    }
}

/// 読み出し元を開く。
pub fn open_source(source: &AudioSource) -> Result<Box<dyn AudioReader>, AudioError> {
    if source.slice.is_none() {
        return open_audio(&source.path);
    }
    open_media(source_media(source)?, source.extension())
}

/// 読み出し元のバイト列。
pub(crate) fn source_media(source: &AudioSource) -> Result<Box<dyn MediaSource>, AudioError> {
    let mut file =
        File::open(&source.path).map_err(|e| AudioError::io(tr!("audioReader.open2"), &e))?;
    let Some(slice) = source.slice else {
        return Ok(Box::new(file));
    };
    let size = file
        .metadata()
        .map_err(|e| AudioError::io(tr!("audioReader.open2"), &e))?
        .len();
    if slice
        .offset
        .checked_add(slice.len)
        .is_none_or(|end| end > size)
    {
        return Err(AudioError::Format(tr!("audioReader.openSource").into()));
    }
    file.seek(SeekFrom::Start(slice.offset))
        .map_err(|e| AudioError::io(tr!("audioReader.openSource2"), &e))?;
    Ok(Box::new(SliceFile {
        file,
        slice,
        position: 0,
    }))
}

/// 先頭から順に読む（取り込み時の ASR 供給・ハッシュ計算用）。
pub fn read_all(reader: &mut dyn AudioReader) -> Result<Vec<f32>, AudioError> {
    let mut out = Vec::new();
    let mut position = 0;
    loop {
        let n = reader.read_at(position, 1 << 16, &mut out)?;
        if n == 0 {
            return Ok(out);
        }
        position += n as u64;
    }
}

/// 取り込む前に調べた音声の形（UX-08）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AudioProbe {
    pub sample_rate: u32,
    pub channels: u16,
    pub frames: u64,
}

/// 事前検査で取り込めないと分かった理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProbeError {
    /// ファイルを開けない（見つからない・権限が無い・読めない）。
    Unreadable(String),
    /// 形式を判別できない・デコーダーが無い。
    Unsupported(String),
    /// 形式は分かるが中身をデコードできない・空・途中で切れている。
    Broken(String),
}

/// 先頭と末尾の近くを試しにデコードする長さ（フレーム）。
const PROBE_FRAMES: usize = 4_096;

/// MPEG 音声の先頭に書かれた大きさ（Xing・Info・VBRI の見出し）どおりのデータがあるか。
///
/// 大きさが書かれていなければ `false`。
fn has_all_mpeg_bytes(file: &mut File) -> io::Result<bool> {
    let len = file.metadata()?.len();
    let mut start = 0;
    // ID3v2 のタグ（画像などで大きいことがある）を飛ばす。
    loop {
        let mut tag = [0u8; 10];
        file.seek(SeekFrom::Start(start))?;
        file.read_exact(&mut tag)?;
        if &tag[..3] != b"ID3" {
            break;
        }
        let size = tag[6..]
            .iter()
            .fold(0, |n, b| (n << 7) | u64::from(b & 0x7F));
        start += 10 + size;
    }
    file.seek(SeekFrom::Start(start))?;
    let mut head = Vec::new();
    file.take(4_096).read_to_end(&mut head)?;
    let written = head.windows(16).enumerate().find_map(|(i, w)| {
        let size = match &w[..4] {
            // 旗の 2 ビット目が「大きさあり」、1 ビット目が「フレーム数あり」（大きさの前に入る）。
            b"Xing" | b"Info" if w[7] & 2 != 0 => &w[if w[7] & 1 != 0 { 12..16 } else { 8..12 }],
            b"VBRI" => &w[10..14],
            _ => return None,
        };
        let size = size.iter().fold(0, |n, b| (n << 8) | u64::from(*b));
        Some((start + i as u64, size))
    });
    // 大きさは見出しを含むフレームの先頭から数える。見出しはその先頭から最大 36 バイト後ろにある。
    Ok(written.is_some_and(|(at, size)| size > 0 && at.saturating_sub(36) + size <= len))
}

/// 音声ファイルを取り込む前に調べる。原本は読むだけで変えない。
///
/// 形式の判別に加え、先頭と末尾の近くを実際にデコードして、途中で切れたファイルを見つける。
/// MP3 は途中が壊れているだけでも書かれた長さより早く終わるので、データが全部あれば取り込める。
pub fn probe_file(path: &Path) -> Result<AudioProbe, ProbeError> {
    let file = File::open(path)
        .map_err(|e| ProbeError::Unreadable(tr!("audioReader.probeFile", e = e)))?;
    let extension = path.extension().and_then(|e| e.to_str());
    let mut audio = open_media(Box::new(file), extension).map_err(|e| match e {
        AudioError::Io { message, .. } => ProbeError::Unreadable(message),
        AudioError::Format(message) | AudioError::Device(message) => {
            ProbeError::Unsupported(message)
        }
    })?;
    let frames = audio.frames();
    if frames == 0 {
        return Err(ProbeError::Broken(tr!("audioReader.probeFile2").into()));
    }
    let mut scratch = Vec::new();
    let tail = frames.saturating_sub(PROBE_FRAMES as u64);
    for start in [0, tail] {
        scratch.clear();
        let read = audio
            .read_at(start, PROBE_FRAMES, &mut scratch)
            .map_err(|e| ProbeError::Broken(tr!("audioReader.probeFile3", e = e)))?;
        let rest = (start, frames - start);
        let ended = read == 0 || (!audio.length_counted() && audio.damaged().contains(&rest));
        if ended {
            if start > 0
                && File::open(path).is_ok_and(|mut f| has_all_mpeg_bytes(&mut f).unwrap_or(false))
            {
                break;
            }
            return Err(ProbeError::Broken(tr!("audioReader.probeFile4").into()));
        }
    }
    Ok(AudioProbe {
        sample_rate: audio.sample_rate(),
        channels: audio.channels(),
        frames,
    })
}

#[cfg(test)]
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// ブロック長 4096・24 bit・ステレオの、圧縮の効かない FLAC（1 フレーム約 24 KB）。
    fn incompressible_flac(frames: usize) -> (std::path::PathBuf, Vec<f32>) {
        let mut state = 0x1234_5678_u32;
        let samples: Vec<i32> = (0..frames * 2)
            .map(|_| {
                state ^= state << 13;
                state ^= state >> 17;
                state ^= state << 5;
                state.cast_signed() >> 8
            })
            .collect();
        let path =
            std::env::temp_dir().join(format!("audio-flac-{}-{frames}.flac", std::process::id()));
        let mut writer = flac_codec::encode::FlacSampleWriter::new(
            std::fs::File::create(&path).unwrap(),
            flac_codec::encode::Options::default()
                .no_seektable()
                .no_padding(),
            48_000,
            24_u32,
            2,
            None,
        )
        .unwrap();
        writer.write(&samples).unwrap();
        writer.finalize().unwrap();
        let mut reader = open_audio(&path).unwrap();
        let read = read_all(reader.as_mut()).unwrap();
        assert_eq!(read.len(), samples.len());
        (path, read)
    }

    #[test]
    fn flacはフレームの大きさや前に読んだ場所によらずどこへでも移れる() {
        // フレームの大きさがそろい、ファイルの真ん中がフレームの先頭に当たりうる長さも含む。
        for blocks in [1, 2, 3, 16, 31, 32] {
            let frames = blocks * 4_096;
            let (path, whole) = incompressible_flac(frames);
            let mut reader = open_audio(&path).unwrap();
            for step in (0..frames).step_by(2_048) {
                for start in [step, frames - 1 - step] {
                    // 終わりまで読んだ状態から戻る。
                    let mut out = Vec::new();
                    reader
                        .read_at((frames - 100) as u64, 100, &mut out)
                        .unwrap();
                    assert_eq!(out, whole[(frames - 100) * 2..]);
                    out.clear();
                    let n = reader.read_at(start as u64, 64, &mut out).unwrap();
                    assert_eq!(n, 64.min(frames - start), "{blocks}: {start}");
                    assert_eq!(out, whole[start * 2..(start + n) * 2], "{blocks}: {start}");
                    assert_eq!(reader.damaged(), []);
                }
            }
            std::fs::remove_file(path).unwrap();
        }
    }
    use crate::journal::JournalWriter;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("audio-reader-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        let _ = std::fs::remove_file(&path);
        path
    }

    /// 16 ビット PCM の WAV を書く。値はフレーム番号から決まる（位置の検証用）。
    fn write_wav(path: &Path, rate: u32, channels: u16, frames: u32) -> Vec<f32> {
        let samples: Vec<i16> = (0..frames * u32::from(channels))
            .map(|i| ((i * 37 % 20_000) as i16) - 10_000)
            .collect();
        let data_len = samples.len() as u32 * 2;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&channels.to_le_bytes());
        bytes.extend_from_slice(&rate.to_le_bytes());
        bytes.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
        bytes.extend_from_slice(&(channels * 2).to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        for s in &samples {
            bytes.extend_from_slice(&s.to_le_bytes());
        }
        std::fs::write(path, bytes).unwrap();
        samples.iter().map(|s| f32::from(*s) / 32_768.0).collect()
    }

    fn read(reader: &mut dyn AudioReader, start: u64, frames: usize) -> Vec<f32> {
        let mut out = Vec::new();
        let n = reader.read_at(start, frames, &mut out).unwrap();
        assert_eq!(out.len(), n * usize::from(reader.channels()));
        out
    }

    #[test]
    fn probe_reports_shape_and_rejects_bad_files() {
        let path = temp("probe.wav");
        write_wav(&path, 48_000, 2, 20_000);
        assert_eq!(
            probe_file(&path),
            Ok(AudioProbe {
                sample_rate: 48_000,
                channels: 2,
                frames: 20_000,
            })
        );

        let missing = temp("missing.wav");
        assert!(matches!(
            probe_file(&missing),
            Err(ProbeError::Unreadable(_))
        ));

        let text = temp("note.wav");
        std::fs::write(&text, b"not audio at all").unwrap();
        assert!(matches!(probe_file(&text), Err(ProbeError::Unsupported(_))));

        let empty = temp("empty.wav");
        write_wav(&empty, 16_000, 1, 0);
        assert!(matches!(
            probe_file(&empty),
            Err(ProbeError::Broken(_) | ProbeError::Unsupported(_))
        ));
        // ヘッダーより短く切れたファイルは、末尾を読めないので壊れていると判定する。
        let cut = temp("cut.wav");
        write_wav(&cut, 16_000, 1, 40_000);
        let bytes = std::fs::read(&cut).unwrap();
        std::fs::write(&cut, &bytes[..bytes.len() / 2]).unwrap();
        assert!(matches!(probe_file(&cut), Err(ProbeError::Broken(_))));

        // 元のファイルは変えない。
        let before = std::fs::read(&path).unwrap();
        let _ = probe_file(&path);
        assert_eq!(std::fs::read(&path).unwrap(), before);
    }

    /// 44.1 kHz モノラルの MP3 のフレーム（中身は無音、1152 サンプル）。長さの見出し（Xing）は付けない。
    fn mp3_frame(bitrate_index: u8, kbps: usize) -> Vec<u8> {
        let mut bytes = vec![0u8; 144_000 * kbps / 44_100];
        bytes[..4].copy_from_slice(&[0xFF, 0xFB, bitrate_index << 4, 0xC0]);
        bytes
    }

    fn read_to_end(path: &Path) -> (u64, u64) {
        let mut audio = FileAudio::open(path).unwrap();
        let (mut position, mut out) = (0, Vec::new());
        loop {
            let n = audio.read_at(position, 44_100, &mut out).unwrap();
            if n == 0 {
                return (audio.frames(), position);
            }
            position += n as u64;
        }
    }

    /// ビットレートが途中で変わると、始めの方から推定した長さは外れる。短ければ末尾が失われる。
    #[test]
    fn mp3_without_a_length_header_is_read_to_the_end() {
        let (high, low) = (mp3_frame(14, 320), mp3_frame(1, 32));
        for (name, first, rest) in [("short.mp3", &high, &low), ("long.mp3", &low, &high)] {
            let path = temp(name);
            let mut bytes = first.repeat(20);
            bytes.extend(rest.repeat(200));
            std::fs::write(&path, &bytes).unwrap();
            assert_eq!(read_to_end(&path), (220 * 1152, 220 * 1152), "{name}");
            assert!(FileAudio::open(&path).unwrap().length_counted());
            assert!(probe_file(&path).is_ok(), "{name}");
            // 最後のフレームが途中で切れていても、その前までは読める。
            std::fs::write(&path, &bytes[..bytes.len() - 10]).unwrap();
            let (frames, read) = read_to_end(&path);
            assert_eq!(frames, read, "{name}");
            assert!(frames >= 219 * 1152, "{name}: {frames}");
        }
    }

    /// 途中の壊れた所は無音にして、その後ろを同じ位置で読む（そこで終わりにしない）。
    #[test]
    fn audio_after_a_damaged_packet_is_still_read() {
        let path = temp("damaged.mp3");
        let good = mp3_frame(9, 128);
        let mut damaged = good.clone();
        // 見出しは正しいが、サイド情報が範囲外の値（big_values）でデコードできない。
        damaged[6..21].fill(0xFF);
        let mut bytes = good.repeat(50);
        bytes.extend(damaged.repeat(3));
        bytes.extend(good.repeat(50));
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(read_to_end(&path), (103 * 1152, 103 * 1152));
        // 読めなかった所は、読む単位によらず 1 か所として分かる。
        for step in [1_000, 44_100, 1 << 20] {
            let mut audio = FileAudio::open(&path).unwrap();
            let (mut position, mut out) = (0, Vec::new());
            loop {
                let n = audio.read_at(position, step, &mut out).unwrap();
                if n == 0 {
                    break;
                }
                position += n as u64;
            }
            assert_eq!(audio.damaged(), [(50 * 1152, 3 * 1152)], "{step}");
        }
        // 壊れた所より後ろだけを読むなら、何も無い。
        let mut audio = FileAudio::open(&path).unwrap();
        read(&mut audio, 60 * 1152, 5_000);
        assert_eq!(audio.damaged(), []);
    }

    /// 長さの書かれた MP3 は、途中が壊れて失われると早く終わる。データが全部あれば取り込め、
    /// 足りない長さが分かる。途中で切れたファイルは、これまでどおり取り込まない。
    #[test]
    fn mp3_with_lost_frames_can_be_imported_but_a_cut_one_cannot() {
        let good = mp3_frame(9, 128);
        let mut info = good.clone();
        let size = u32::try_from(good.len() * 301).unwrap();
        info[21..25].copy_from_slice(b"Xing");
        info[28] = 3;
        info[29..33].copy_from_slice(&300u32.to_be_bytes());
        info[33..37].copy_from_slice(&size.to_be_bytes());
        // 大きな ID3 のタグの後ろでも、見出しを見つける。
        let mut id3 = b"ID3\x04\0\0\0\0\x40\0".to_vec();
        id3.resize(10 + 0x2000, 0);
        let lost = vec![0u8; good.len() * 20];
        let whole = [id3, info, good.repeat(100), lost, good.repeat(180)].concat();

        let path = temp("lost.mp3");
        std::fs::write(&path, &whole).unwrap();
        assert_eq!(probe_file(&path).unwrap().frames, 300 * 1152);
        let mut audio = FileAudio::open(&path).unwrap();
        assert_eq!(read_all(&mut audio).unwrap().len(), 300 * 1152);
        let lost: u64 = audio.damaged().iter().map(|(_, len)| len).sum();
        assert!(lost.abs_diff(20 * 1152) <= 1152, "{lost}");
        // 音声が終わった後の位置を求めても失敗せず、その後も読める。
        assert_eq!(read(&mut audio, 299 * 1152, 100).len(), 100);
        assert_eq!(read(&mut audio, 1152, 100).len(), 100);

        std::fs::write(&path, &whole[..whole.len() - good.len() * 40]).unwrap();
        assert!(matches!(probe_file(&path), Err(ProbeError::Broken(_))));
        std::fs::write(&path, &whole[..whole.len() - good.len() * 40 - 9]).unwrap();
        assert!(matches!(probe_file(&path), Err(ProbeError::Broken(_))));
    }

    /// `start` からの 0.5 秒を読み、最も強い 100 Hz 刻みの高さを返す。
    fn tone_at(audio: &mut FileAudio, start: u64) -> u32 {
        let samples = read(audio, start, 8_000);
        assert_eq!(samples.len(), 8_000, "{start}");
        let power = |hz: u32| {
            let (mut re, mut im) = (0.0f64, 0.0f64);
            for (i, v) in samples.iter().enumerate() {
                let phase = std::f64::consts::TAU * f64::from(hz) * i as f64 / 16_000.0;
                re += f64::from(*v) * phase.cos();
                im += f64::from(*v) * phase.sin();
            }
            re.hypot(im)
        };
        (1..=9)
            .map(|k| k * 100)
            .max_by(|a, b| power(*a).total_cmp(&power(*b)))
            .unwrap()
    }

    /// 動画の音声（ffmpeg で作成）。k 秒目の音の高さは 200 + 100k Hz で、読めた場所が分かる。
    /// 長さが分からない mkv も、終わりまで読んだ後の mp4 も、好きな位置へ移って読める。
    #[test]
    fn video_files_can_be_read_from_any_position() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
        for name in ["tone.mkv", "tone.m4a"] {
            let path = fixtures.join(name);
            assert!(probe_file(&path).is_ok(), "{name}");
            let (frames, read) = read_to_end(&path);
            assert!(frames.abs_diff(96_000) < 2_048, "{name}: {frames}");
            assert!(read.abs_diff(frames) <= 1_024, "{name}: {read}");

            let mut audio = FileAudio::open(&path).unwrap();
            for second in [4u32, 1, 3, 0, 5, 2] {
                let start = u64::from(second) * 16_000 + 4_000;
                assert_eq!(
                    tone_at(&mut audio, start),
                    200 + 100 * second,
                    "{name} {second}"
                );
            }
            let mut out = Vec::new();
            while audio.read_at(frames - 1, 4_096, &mut out).unwrap() > 0
                && audio.read_at(frames + 48_000, 1, &mut out).unwrap() > 0
            {}
            assert_eq!(tone_at(&mut audio, 20_000), 300, "{name}: 終わりの後");
        }
    }

    #[test]
    fn wav_reads_any_position_without_loading_everything() {
        let path = temp("a.wav");
        let expected = write_wav(&path, 44_100, 2, 100_000);
        let mut audio = FileAudio::open(&path).unwrap();
        assert_eq!(
            (audio.sample_rate(), audio.channels(), audio.frames()),
            (44_100, 2, 100_000)
        );
        // 後ろ → 前 → 続き → 末尾をまたぐ、の順に読む。
        for (start, frames) in [
            (70_000u64, 500usize),
            (10, 300),
            (310, 4096),
            (99_900, 1000),
        ] {
            let got = read(&mut audio, start, frames);
            let s = start as usize * 2;
            let end = (s + frames * 2).min(expected.len());
            assert_eq!(got, expected[s..end], "{start}");
        }
        assert_eq!(read(&mut audio, 100_000, 10).len(), 0);
        assert_eq!(read_all(&mut audio).unwrap(), expected);
    }

    #[test]
    fn journal_reads_across_blocks() {
        let path = temp("b.jrn");
        let format = JournalFormat {
            sample_rate: 48_000,
            channels: 2,
        };
        let mut writer = JournalWriter::create(&path, format, 0).unwrap();
        let all: Vec<f32> = (0..30_000).map(|i| i as f32).collect();
        for piece in all.chunks(2_000) {
            writer.append(piece);
            writer.persist().unwrap();
        }
        writer.finish().unwrap();
        let mut audio = open_audio(&path).unwrap();
        assert_eq!(audio.frames(), 15_000);
        assert_eq!(read(audio.as_mut(), 900, 300), all[1_800..2_400]);
        assert_eq!(read(audio.as_mut(), 14_990, 100), all[29_980..]);
        assert_eq!(read(audio.as_mut(), 0, 15_000), all);
    }

    #[test]
    fn unknown_format_is_rejected() {
        let path = temp("c.bin");
        std::fs::write(&path, [7u8; 1000]).unwrap();
        assert!(matches!(FileAudio::open(&path), Err(AudioError::Format(_))));
    }
}
