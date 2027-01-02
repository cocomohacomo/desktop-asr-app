//! 音声 I/O（P2）: 録音ジャーナル、部分読み込み、ASR 用の 16 kHz リサンプル、再生、音声デバイス。
//!
//! 再生は [`AudioReader`] で再生位置の周辺だけを読み、[`Player`] の専用スレッドが
//! 出力（[`OutputSink`]、製品は cpal）へ少し先まで送る（基本仕様 §5、16.21.6）。
//!
//! 録音の流れ（docs/implementation-code-plan.md §6.1）:
//!
//! ```text
//! [cpal 入力スレッド] → リングバッファ → [録音スレッド] ─→ 録音ジャーナル（永続化境界）
//!                                                    └→ 16 kHz mono → ASR へ供給
//! ```
//!
//! 録音の永続化は ASR の待ちに依存しない（ASR への供給は詰まらない `feed` で行う）。

mod device_info;
mod echo;
mod extract;
mod journal;
mod meeting;
mod playback;
mod player;
mod reader;
mod recorder;
mod resample;
mod rf64;
mod source_adapters;

#[cfg(feature = "device")]
mod capture;
#[cfg(feature = "device")]
mod device_worker;
#[cfg(feature = "device")]
mod host;
#[cfg(feature = "device")]
mod output;
#[cfg(all(feature = "device", target_os = "linux"))]
mod pulse;

#[cfg(feature = "device")]
pub use capture::{MicSource, input_devices, loopback_supported, open_input};
pub use device_info::{
    InputDevice, LOOPBACK_DEFAULT, LOOPBACK_PREFIX, MEETING_DEFAULT, MEETING_PREFIX, MIC_DEFAULT,
    loopback_silence_deficit, loopback_target, meeting_targets,
};
pub use echo::EchoRemover;
pub use extract::{copy_audio, has_video};
pub use journal::{
    JournalFormat, JournalReader, JournalSummary, JournalWriter, Recovered, Storage, merge_part,
    part_is_merged, recover,
};
pub use meeting::{MeetingInput, MeetingSource};
#[cfg(feature = "device")]
pub use output::DeviceOutput;
pub use playback::{PlayRange, Rendered, Renderer};
pub use player::{OutputSink, Player, PlayerReport};
pub use reader::{
    AudioProbe, AudioReader, AudioSource, ByteSlice, FileAudio, JournalAudio, ProbeError,
    open_audio, open_source, probe_file, read_all,
};
pub use recorder::{
    RecordedAudio, Recorder, RecorderConfig, RecorderEvent, RecorderHandlers, Source, SourceNotice,
    SourceNoticeKind, SourceRead, SourceSlot, UnsavedTail, emergency_part_path, emergency_parts,
    gaps_path, read_gaps, read_gaps_within_frames,
};
pub use resample::{ChannelResampler, Converter, StreamResampler, TARGET_RATE, to_target_rate};
pub use source_adapters::{Conform, Metered, PickChannels, SILENCE_DBFS, peak_dbfs};

/// 書き込み失敗の分類（画面の案内を分けるため, AT-003）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IoFailure {
    /// ディスクの空きがない。
    StorageFull,
    /// 書き込み権限がない。
    PermissionDenied,
    /// 媒体が外れた・見つからない。
    Disconnected,
    Other(String),
}

impl IoFailure {
    pub fn from_io(error: &std::io::Error) -> Self {
        use std::io::ErrorKind as K;
        match error.kind() {
            K::StorageFull | K::QuotaExceeded => Self::StorageFull,
            K::PermissionDenied | K::ReadOnlyFilesystem => Self::PermissionDenied,
            K::NotFound | K::NotConnected | K::BrokenPipe | K::StaleNetworkFileHandle => {
                Self::Disconnected
            }
            _ => Self::Other(error.to_string()),
        }
    }
}

/// 音声 I/O のエラー。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AudioError {
    Io {
        failure: IoFailure,
        message: String,
    },
    /// 形式が不正・未対応。
    Format(String),
    /// 録音デバイスを使えない・外れた。
    Device(String),
}

impl AudioError {
    pub(crate) fn io(context: &str, error: &std::io::Error) -> Self {
        Self::Io {
            failure: IoFailure::from_io(error),
            message: format!("{context}: {error}"),
        }
    }
}

impl std::fmt::Display for AudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io { message, .. } | Self::Format(message) | Self::Device(message) => {
                f.write_str(message)
            }
        }
    }
}

impl std::error::Error for AudioError {}
