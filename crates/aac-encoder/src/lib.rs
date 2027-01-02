//! AAC（.m4a）の書き出し。
//!
//! AAC のエンコーダーは特許の許諾が要ることがあるため、アプリには入れず、OS に入っているものを使う。
//! Windows は Media Foundation。ほかの OS では使えない（[`AVAILABLE`]）。

#[cfg(any(windows, test))]
use messages::tr;

/// この OS で AAC を書き出せるか。
pub const AVAILABLE: bool = cfg!(windows);

/// 受け付ける標本化周波数。ほかの音は呼び出し側で直す。
pub const RATES: [u32; 2] = [44_100, 48_000];

/// 受け付けるチャンネル数（1 か 2）。
pub const MAX_CHANNELS: u16 = 2;

/// 1 回に変換へ渡すフレーム数の上限（48 kHz で約 1.4 秒）。これより長い音は分けて渡すので、
/// 途中の写しは音の長さによらず小さい。
#[cfg(any(windows, test))]
const MAX_FRAMES: usize = 65_536;

/// 交互に並べた音を、[`MAX_FRAMES`] 以下のまとまりに分ける。チャンネルの組が欠けていれば断る
/// （そのまま渡すと、左右が入れ替わる・時刻がずれる）。
#[cfg(any(windows, test))]
fn blocks(interleaved: &[f32], channels: u16) -> Result<std::slice::Chunks<'_, f32>, String> {
    let channels = usize::from(channels);
    if channels == 0 || interleaved.len() % channels != 0 {
        return Err(tr!(
            "aac.blocks",
            count = interleaved.len(),
            channels = channels
        ));
    }
    Ok(interleaved.chunks(MAX_FRAMES * channels))
}

/// 16 bit の整数にする。FLAC と同じ目盛り（1.0 = 32768）で、16 bit の原本の値はそのまま戻る。
/// 表せる範囲の外（±∞ を含む）は端の値、数でない値（NaN）は無音にする。
#[cfg(any(windows, test))]
#[allow(clippy::cast_possible_truncation)] // 範囲の外は端の値、NaN は 0 になる（`as` の決まり）
fn pcm16(sample: f32) -> i16 {
    (sample * 32_768.0).round() as i16
}

#[cfg(test)]
mod tests {
    use super::{MAX_FRAMES, blocks, pcm16};

    #[test]
    fn whole_frames_are_split_and_partial_ones_refused() {
        for channels in [1u16, 2] {
            let n = usize::from(channels);
            for frames in [0, 1, MAX_FRAMES, MAX_FRAMES + 1, 3 * MAX_FRAMES] {
                let sizes: Vec<_> = blocks(&vec![0.0; frames * n], channels)
                    .unwrap()
                    .map(<[f32]>::len)
                    .collect();
                assert_eq!(sizes.iter().sum::<usize>(), frames * n);
                assert!(
                    sizes
                        .iter()
                        .all(|len| len % n == 0 && *len <= MAX_FRAMES * n)
                );
            }
        }
        assert!(blocks(&[0.0; 3], 2).is_err());
        assert!(blocks(&[], 0).is_err());
    }

    #[test]
    fn every_sample_becomes_a_defined_integer() {
        for (sample, want) in [
            (0.0, 0),
            (-0.0, 0),
            (f32::MIN_POSITIVE, 0),
            (0.5, 16_384),
            (1.0, i16::MAX),
            (-1.0, i16::MIN),
            (1.5, i16::MAX),
            (-1.5, i16::MIN),
            (f32::MAX, i16::MAX),
            (f32::INFINITY, i16::MAX),
            (f32::NEG_INFINITY, i16::MIN),
            (f32::NAN, 0),
        ] {
            assert_eq!(pcm16(sample), want, "{sample}");
        }
        for value in i16::MIN..=i16::MAX {
            assert_eq!(pcm16(f32::from(value) / 32_768.0), value);
        }
    }

    #[test]
    fn no_sound_is_no_block() {
        assert_eq!(blocks(&[], 2).unwrap().count(), 0);
        assert_eq!(blocks(&[0.0; 2], 2).unwrap().count(), 1);
    }
}

#[cfg(windows)]
mod media_foundation;
#[cfg(windows)]
pub use media_foundation::AacWriter;

#[cfg(not(windows))]
mod unavailable {
    use std::path::Path;

    /// AAC を書けない OS での代わり（作れない）。
    #[derive(Debug)]
    pub enum AacWriter {}

    impl AacWriter {
        pub fn create(_: &Path, _: u32, _: u16) -> Result<Self, String> {
            Err("この OS では AAC で書き出せません。MP3 か FLAC を選んでください。".into())
        }

        pub fn write(&mut self, _: &[f32]) -> Result<(), String> {
            match *self {}
        }

        pub fn finish(self) -> Result<(), String> {
            match self {}
        }
    }
}
#[cfg(not(windows))]
pub use unavailable::AacWriter;
