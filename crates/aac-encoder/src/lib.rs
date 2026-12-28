//! AAC（.m4a）の書き出し。
//!
//! AAC のエンコーダーは特許の許諾が要ることがあるため、アプリには入れず、OS に入っているものを使う。
//! Windows は Media Foundation。ほかの OS では使えない（[`AVAILABLE`]）。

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
        return Err(format!(
            "音の並びが途中で切れています（{} 個・{channels} チャンネル）。",
            interleaved.len()
        ));
    }
    Ok(interleaved.chunks(MAX_FRAMES * channels))
}

#[cfg(any(windows, test))]
fn write_blocks<'a, E>(
    blocks: impl Iterator<Item = &'a [f32]>,
    channels: u16,
    mut write: impl FnMut(&[f32]) -> Result<(), E>,
) -> Result<(), (u64, E)> {
    let mut committed_frames = 0u64;
    for block in blocks {
        if let Err(error) = write(block) {
            return Err((committed_frames, error));
        }
        #[allow(clippy::cast_possible_truncation)] // 各まとまりは MAX_FRAMES 以下
        {
            committed_frames += (block.len() / usize::from(channels)) as u64;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{MAX_FRAMES, blocks, write_blocks};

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
    fn a_later_block_failure_reports_previously_committed_frames() {
        let samples = vec![0.0; (MAX_FRAMES + 1) * 2];
        let mut calls = 0;
        let result = write_blocks(blocks(&samples, 2).unwrap(), 2, |_| {
            calls += 1;
            if calls == 2 {
                Err("sink failed")
            } else {
                Ok(())
            }
        });
        assert_eq!(
            result,
            Err((u64::try_from(MAX_FRAMES).unwrap(), "sink failed"))
        );
        assert_eq!(calls, 2);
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
