//! 認識への音声の供給（画面の認識・再認識・一括処理で共通）。
//!
//! 音声は先頭から順に、最後のサンプルまで渡す。どこまで渡すかは入力の範囲と `proceed` だけで決まる。

use messages::tr;
use std::cell::Cell;
use std::time::Duration;

use audio::AudioSource;
use contract::{CoreEvent, NoticeLevel};

use crate::recognition::{RecognitionInput, Recognizer};
use crate::speaker_check::GAP_SECONDS;

/// 渡した音声の中の、壊れて読めなかった所（無音として渡した）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Damage {
    /// 元の音声のサンプルレート。
    rate: u32,
    /// （先頭フレーム, フレーム数）。前から順。
    ranges: Vec<(u64, u64)>,
}

impl Damage {
    /// 利用者への説明。壊れた所が無ければ `None`。
    pub(crate) fn message(&self) -> Option<String> {
        const SHOWN: usize = 5;
        let rate = u64::from(self.rate.max(1));
        // 1 秒以内に続く所は、同じ破損として 1 か所に数える。
        let mut places: Vec<(u64, u64)> = Vec::new();
        for &(start, len) in &self.ranges {
            match places.last_mut() {
                Some((_, end)) if start <= *end + rate => *end = start + len,
                _ => places.push((start, start + len)),
            }
        }
        if places.is_empty() {
            return None;
        }
        let shown: Vec<String> = places
            .iter()
            .take(SHOWN)
            .map(|(start, _)| clock(start / rate))
            .collect();
        let more = if places.len() > SHOWN {
            tr!("appFeeding.shown")
        } else {
            ""
        };
        let total: u64 = self.ranges.iter().map(|(_, len)| len).sum();
        #[allow(clippy::cast_precision_loss)] // 表示用
        let seconds = (total as f64 / rate as f64).max(0.1);
        Some(tr!(
            "appFeeding.shown2",
            count = places.len(),
            seconds = format_args!("{:.1}", seconds),
            join = shown.join("、"),
            more = more
        ))
    }

    /// 画面への知らせ。`name` は一括処理の入力のファイル名。
    pub(crate) fn notice(&self, name: Option<&str>) -> Option<CoreEvent> {
        let message = self.message()?;
        Some(CoreEvent::Notice {
            level: NoticeLevel::Warning,
            code: "audioDamaged".into(),
            message: name.map_or(message.clone(), |name| format!("「{name}」: {message}")),
        })
    }
}

/// 再生位置の表示と同じ書き方（1:02:03、2:03）。
fn clock(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// 新しいセッションを始め、`input` を約 1 秒ずつ終わりまで渡す（確定は待たない）。
///
/// 渡す前に毎回、次に渡す長さで `proceed` を呼び、`false` ならそこで止める（取り消し・一括処理の
/// 速さの制限）。渡すたびに、`input` の先頭から何フレーム渡したかを `progress` で知らせる。
/// 渡した中に壊れて読めない所があれば返す（途中で止めたときも、そこまでの分を返す）。
///
/// `meeting`: Web会議の音声（左がマイク、右が PC の音）。左右の間の回り込みを除いて渡す。
pub(crate) fn supply(
    recognizer: &dyn Recognizer,
    input: &RecognitionInput,
    meeting: bool,
    proceed: &mut dyn FnMut(Duration) -> bool,
    progress: &dyn Fn(u64),
) -> Result<Damage, String> {
    let (input, muted) = if let RecognitionInput::Continued {
        seconds,
        rest,
        muted,
    } = input
    {
        recognizer.new_session_at(*seconds)?;
        (rest.as_ref(), muted.as_slice())
    } else {
        recognizer.new_session()?;
        (input, [].as_slice())
    };
    let RecognitionInput::Joined(parts) = input else {
        return supply_part(recognizer, (input, muted), 0, meeting, proceed, progress);
    };
    let (done, stopped) = (Cell::new(0), Cell::new(false));
    let mut damage = Damage::default();
    for (index, part) in parts.iter().enumerate() {
        let before = done.get();
        let gap = if index == 0 { 0 } else { GAP_SECONDS };
        let part = supply_part(
            recognizer,
            (part, &[]),
            gap,
            meeting,
            &mut |length| {
                stopped.set(stopped.get() || !proceed(length));
                !stopped.get()
            },
            &|fed| {
                done.set(before + fed);
                progress(before + fed);
            },
        )?;
        damage.rate = part.rate;
        damage.ranges.extend(part.ranges);
        if stopped.get() {
            break;
        }
    }
    Ok(damage)
}

/// `at` フレームから始まる `samples` のうち、`muted` の範囲を無音にする。
fn mute(samples: &mut [f32], channels: usize, at: u64, muted: &[(u64, u64)]) {
    let index = |frame: u64| {
        let frame = usize::try_from(frame.saturating_sub(at)).unwrap_or(usize::MAX);
        frame.saturating_mul(channels).min(samples.len())
    };
    let ranges: Vec<_> = muted.iter().map(|&(a, b)| index(a)..index(b)).collect();
    for range in ranges {
        samples[range].fill(0.0);
    }
}

/// 続きの指定の無い 1 つの入力を、`gap` 秒の無音の後に渡す。`muted` は入力の先頭からのフレーム。
fn supply_part(
    recognizer: &dyn Recognizer,
    (input, muted): (&RecognitionInput, &[(u64, u64)]),
    gap: usize,
    meeting: bool,
    proceed: &mut dyn FnMut(Duration) -> bool,
    progress: &dyn Fn(u64),
) -> Result<Damage, String> {
    match input {
        RecognitionInput::Continued { .. } | RecognitionInput::Joined(_) => {
            Err(tr!("appFeeding.supplyPart").into())
        }
        RecognitionInput::Samples(samples) => {
            if gap > 0 {
                recognizer.feed(vec![0.0; gap * asr_adapter::SAMPLE_RATE])?;
            }
            let mut done = 0;
            for piece in samples.chunks(asr_adapter::SAMPLE_RATE) {
                #[allow(clippy::cast_precision_loss)]
                let seconds = piece.len() as f64 / asr_adapter::SAMPLE_RATE as f64;
                if !proceed(Duration::from_secs_f64(seconds)) {
                    break;
                }
                let mut samples = piece.to_vec();
                mute(&mut samples, 1, done, muted);
                recognizer.feed(samples)?;
                done += piece.len() as u64;
                progress(done);
            }
            Ok(Damage::default())
        }
        RecognitionInput::File(source) => supply_file(
            recognizer,
            (source, gap),
            (0, u64::MAX, muted),
            meeting,
            proceed,
            progress,
        ),
        RecognitionInput::FileRange { source, start, end } => supply_file(
            recognizer,
            (source, gap),
            (*start, *end, muted),
            meeting,
            proceed,
            progress,
        ),
    }
}

/// 音声ファイルの `start..end`（元の音声のフレーム）を、`gap` 秒の無音の後に、16 kHz へ変換しながら渡す。
fn supply_file(
    recognizer: &dyn Recognizer,
    (source, gap): (&AudioSource, usize),
    (start, end, muted): (u64, u64, &[(u64, u64)]),
    meeting: bool,
    proceed: &mut dyn FnMut(Duration) -> bool,
    progress: &dyn Fn(u64),
) -> Result<Damage, String> {
    let mut reader = audio::open_source(source).map_err(|e| e.to_string())?;
    let rate = reader.sample_rate();
    let mut feeder = FileFeeder::new(recognizer, rate, reader.channels(), meeting)?;
    if gap > 0 {
        let channels = usize::from(feeder.converter.output_channels());
        feeder.deliver(
            recognizer,
            vec![0.0; gap * asr_adapter::SAMPLE_RATE * channels],
        )?;
    }
    let (mut position, mut raw) = (start, Vec::new());
    if start > 0 && feeder.echo.is_some() {
        // 途中からでは回り込みの遅れが分からないので、少し前から聞かせておく。
        let mut at = start.saturating_sub(u64::from(rate) * ECHO_LEAD_SECONDS);
        while at < start {
            raw.clear();
            let want = usize::try_from(u64::from(rate).min(start - at)).unwrap_or(usize::MAX);
            let n = reader
                .read_at(at, want, &mut raw)
                .map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            at += n as u64;
            feeder.learn(&raw)?;
        }
    }
    let mut stopped = false;
    while position < end {
        if !proceed(Duration::from_secs(1)) {
            stopped = true;
            break;
        }
        raw.clear();
        let want = usize::try_from(u64::from(rate).min(end - position)).unwrap_or(usize::MAX);
        let n = reader
            .read_at(position, want, &mut raw)
            .map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        let channels = usize::from(reader.channels());
        mute(&mut raw, channels, position - start, muted);
        position += n as u64;
        feeder.feed(recognizer, &raw)?;
        progress(position - start);
    }
    if !stopped {
        feeder.finish(recognizer)?;
    }
    Ok(Damage {
        rate,
        ranges: reader.damaged().to_vec(),
    })
}

/// 音声ファイルの読み出しを 16 kHz へ変換して認識器へ渡す。認識器がチャンネルを分けて
/// 扱えて、2 チャンネル以上なら分けたまま、そうでなければ mono に混ぜて渡す。
struct FileFeeder {
    converter: audio::Converter,
    /// Web会議の音声の、左右の間の回り込みを除く。
    echo: Option<audio::EchoRemover>,
    /// `echo` から出てくるうち、渡さない分（値の数）。
    skip: usize,
}

/// 途中から認識するとき、回り込みの遅れを知るために前から聞かせる長さ。
const ECHO_LEAD_SECONDS: u64 = 20;

impl FileFeeder {
    fn new(
        recognizer: &dyn Recognizer,
        rate: u32,
        channels: u16,
        meeting: bool,
    ) -> Result<Self, String> {
        let converter = audio::Converter::new(rate, channels, recognizer.keeps_channels())
            .map_err(|e| e.to_string())?;
        let echo = (meeting && converter.output_channels() == 2).then(audio::EchoRemover::default);
        Ok(Self {
            converter,
            echo,
            skip: 0,
        })
    }

    /// 渡さずに、回り込みの遅れだけを学ばせる。
    fn learn(&mut self, raw: &[f32]) -> Result<(), String> {
        let mut pcm = Vec::new();
        self.converter
            .process(raw, &mut pcm)
            .map_err(|e| e.to_string())?;
        self.skip += pcm.len();
        self.without_echo(pcm);
        Ok(())
    }

    /// 回り込みを除く（用意のできた分だけ返す）。
    fn without_echo(&mut self, pcm: Vec<f32>) -> Vec<f32> {
        let Some(echo) = &mut self.echo else {
            return pcm;
        };
        let mut cleaned = Vec::with_capacity(pcm.len());
        echo.process(&pcm, &mut cleaned);
        self.after_skip(cleaned)
    }

    fn after_skip(&mut self, mut cleaned: Vec<f32>) -> Vec<f32> {
        let skip = self.skip.min(cleaned.len());
        self.skip -= skip;
        cleaned.drain(..skip);
        cleaned
    }

    /// `raw`（インターリーブ）を変換して渡す。
    fn feed(&mut self, recognizer: &dyn Recognizer, raw: &[f32]) -> Result<(), String> {
        let mut pcm = Vec::new();
        self.converter
            .process(raw, &mut pcm)
            .map_err(|e| e.to_string())?;
        let pcm = self.without_echo(pcm);
        self.deliver(recognizer, pcm)
    }

    /// 残りを出し切って渡す。
    fn finish(&mut self, recognizer: &dyn Recognizer) -> Result<(), String> {
        let mut pcm = Vec::new();
        self.converter.finish(&mut pcm).map_err(|e| e.to_string())?;
        let mut pcm = self.without_echo(pcm);
        if let Some(echo) = &mut self.echo {
            let mut rest = Vec::new();
            echo.finish(&mut rest);
            pcm.extend(self.after_skip(rest));
        }
        self.deliver(recognizer, pcm)
    }

    fn deliver(&self, recognizer: &dyn Recognizer, pcm: Vec<f32>) -> Result<(), String> {
        match self.converter.output_channels() {
            _ if pcm.is_empty() => Ok(()),
            1 => recognizer.feed(pcm),
            channels => recognizer.feed_channels(pcm, channels),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recognition::mix_down;
    use std::sync::Mutex;

    /// 渡された（チャンネル数, 値の数）を記録する。
    struct Seen {
        keeps: bool,
        calls: Mutex<Vec<(u16, usize)>>,
    }

    impl Recognizer for Seen {
        fn new_session(&self) -> Result<(), String> {
            Ok(())
        }
        fn feed(&self, samples: Vec<f32>) -> Result<(), String> {
            self.calls.lock().unwrap().push((1, samples.len()));
            Ok(())
        }
        fn feed_channels(&self, interleaved: Vec<f32>, channels: u16) -> Result<(), String> {
            self.calls
                .lock()
                .unwrap()
                .push((channels, interleaved.len()));
            Ok(())
        }
        fn keeps_channels(&self) -> bool {
            self.keeps
        }
        fn finish(&self) -> Result<(), String> {
            Ok(())
        }
        fn cancel(&self) -> Result<(), String> {
            Ok(())
        }
    }

    fn fed(keeps: bool, channels: u16) -> Vec<(u16, usize)> {
        let seen = Seen {
            keeps,
            calls: Mutex::new(Vec::new()),
        };
        let mut feeder = FileFeeder::new(&seen, 16_000, channels, false).unwrap();
        let raw = vec![0.1f32; 1_600 * usize::from(channels)];
        feeder.feed(&seen, &raw).unwrap();
        feeder.finish(&seen).unwrap();
        seen.calls.into_inner().unwrap()
    }

    #[test]
    fn チャンネルを分ける認識器には多チャンネルのまま渡す() {
        assert_eq!(fed(true, 2), vec![(2, 3_200)]);
        // 多チャンネルを扱えない認識器・1 チャンネルの音声は mono。
        assert_eq!(fed(false, 2), vec![(1, 1_600)]);
        assert_eq!(fed(true, 1), vec![(1, 1_600)]);
    }

    /// 途中からの認識では、前を聞かせて遅れを知ってから、頼まれた範囲だけを渡す。
    #[test]
    fn web_会議の途中からでも範囲の長さだけを渡す() {
        let source = wav("meeting.wav", 16_000, 2, 480_000);
        for (start, end) in [(0, 480_000), (4_000, 52_001), (400_000, 480_000)] {
            let seen = Seen {
                keeps: true,
                calls: Mutex::new(Vec::new()),
            };
            let input = RecognitionInput::FileRange {
                source: source.clone(),
                start,
                end,
            };
            supply(&seen, &input, true, &mut |_| true, &|_| {}).unwrap();
            let calls = seen.calls.lock().unwrap();
            assert!(calls.iter().all(|(channels, _)| *channels == 2));
            let fed: usize = calls.iter().map(|(_, n)| n / 2).sum();
            assert_eq!(fed as u64, end - start);
        }
        let _ = std::fs::remove_file(&source.path);
    }

    #[test]
    fn 既定の多チャンネル供給は平均して_mono_にする() {
        assert_eq!(mix_down(&[0.2, 0.4, 1.0, 0.0], 2), vec![0.3, 0.5]);
    }

    #[test]
    fn 壊れた所の説明は_近い所をまとめて位置を示す() {
        let damage = |ranges: &[(u64, u64)]| Damage {
            rate: 10,
            ranges: ranges.to_vec(),
        };
        assert_eq!(damage(&[]).message(), None);
        let message = damage(&[(500, 10), (515, 5), (36_610, 5)])
            .message()
            .unwrap();
        assert!(message.contains("2 か所（計 約 2.0 秒）"), "{message}");
        assert!(message.contains("位置: 0:50、1:01:01）"), "{message}");
        let many: Vec<(u64, u64)> = (0..7).map(|i| (i * 100, 1)).collect();
        assert!(damage(&many).message().unwrap().contains("0:40 ほか）"));
    }

    /// 16 ビットの WAV を書く（44.1 kHz ステレオなど）。
    fn wav(name: &str, rate: u32, channels: u16, frames: u32) -> AudioSource {
        let data = frames * u32::from(channels) * 2;
        let mut bytes = b"RIFF".to_vec();
        bytes.extend((36 + data).to_le_bytes());
        bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0");
        bytes.extend(channels.to_le_bytes());
        bytes.extend(rate.to_le_bytes());
        bytes.extend((rate * u32::from(channels) * 2).to_le_bytes());
        bytes.extend((channels * 2).to_le_bytes());
        bytes.extend(b"\x10\0data");
        bytes.extend(data.to_le_bytes());
        bytes.resize(bytes.len() + data as usize, 1);
        let path = std::env::temp_dir().join(format!("feeding-{}-{name}", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        AudioSource::file(path)
    }

    #[test]
    fn 本文のある所だけを無音にする() {
        // 2 チャンネルの 10〜15 フレーム目。12 フレーム目までと、14 フレーム目からを消す。
        let mut samples = [1.0_f32; 10];
        mute(&mut samples, 2, 10, &[(3, 12), (14, 99), (0, 5)]);
        assert_eq!(samples, [0., 0., 0., 0., 1., 1., 1., 1., 0., 0.]);
    }

    /// 通し・範囲・続きのどれでも、入力の最後の端数まで 1 サンプルも残さず渡す。
    #[test]
    fn どの入力でも最後のサンプルまで渡す() {
        // 3.3 秒（1 秒の区切りで割り切れない）。
        let source = wav("a.wav", 44_100, 2, 145_530);
        let range = |start, end| RecognitionInput::FileRange {
            source: source.clone(),
            start,
            end,
        };
        let samples = RecognitionInput::Samples(vec![0.1; 52_801].into());
        let continued = RecognitionInput::Continued {
            seconds: 0.0,
            rest: Box::new(range(44_100, 145_530)),
            muted: Vec::new(),
        };
        for (input, expected, frames) in [
            (samples, 52_801, 52_801),
            (RecognitionInput::File(source.clone()), 52_800, 145_530),
            (range(44_100, 88_200), 16_000, 44_100),
            (continued, 36_800, 101_430),
            // つなぐ音の間に 1 秒の無音が入る。
            (
                RecognitionInput::Joined(vec![range(0, 44_100), range(88_200, 132_300)]),
                48_000,
                88_200,
            ),
        ] {
            let seen = Seen {
                keeps: false,
                calls: Mutex::new(Vec::new()),
            };
            let progress = std::cell::Cell::new(0);
            supply(&seen, &input, false, &mut |_| true, &|done| {
                progress.set(done);
            })
            .unwrap();
            let fed: usize = seen.calls.lock().unwrap().iter().map(|(_, n)| n).sum();
            assert_eq!((fed, progress.get()), (expected, frames), "{input:?}");
        }
        let _ = std::fs::remove_file(&source.path);
    }
}
