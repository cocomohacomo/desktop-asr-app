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
