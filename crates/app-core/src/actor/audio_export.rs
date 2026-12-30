//! 音声の書き出し（W1-2, `ExportAudio`）。
//!
//! - 開いているプロジェクトの音声（再生と同じ読み出し元）を選んだ形式で書く
//!   （`vdoc::export_audio`）。
//! - 長い音声でもアクターを止めないよう別スレッドで書き、終わったら `Notice` で知らせる。
//! - 同じフォルダの一時ファイルへ書いて同期してから置き換える。失敗しても既存のファイルを壊さない。
//! - 書いている間に次の書き出しは受け付けない（同じ先へ同時に書かない）。

use messages::tr;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::thread;

use contract::{AudioExportFormat, CommandResult, CoreEvent, NoticeLevel, RejectCode};

use super::{Actor, Message};
use crate::replacing::{ReplaceError, replace_with};

type Outcome = (CommandResult, Vec<CoreEvent>);

fn rejected(code: RejectCode, message: impl Into<String>) -> Outcome {
    (CommandResult::rejected(code, message), Vec::new())
}

/// 書き出しスレッドの結果。
#[derive(Debug)]
pub(super) struct AudioExportDone {
    pub path: PathBuf,
    pub result: Result<u64, String>,
}

/// [`replace_with`] で書き、失敗を利用者への説明にする。書いたバイト数を返す。
fn write_replacing(
    path: &Path,
    write: impl FnOnce(File, &Path) -> Result<(), String>,
) -> Result<u64, String> {
    replace_with(path, write).map_err(|error| {
        let (message, written) = match error {
            ReplaceError::Create(e) => (tr!("appActorAudioExport.writeReplacing", e = e), 0),
            ReplaceError::Write(message, written) => (message, written),
            ReplaceError::Sync(e, written) => {
                (tr!("appActorAudioExport.writeReplacing2", e = e), written)
            }
            ReplaceError::Replace(e) => (tr!("appActorAudioExport.writeReplacing3", e = e), 0),
        };
        crate::storage_error::single_file_limit(written).map_or(message, Into::into)
    })
}

impl Actor {
    pub(super) fn export_audio(&mut self, path: &str, format: AudioExportFormat) -> Outcome {
        if self.audio_exporting {
            return rejected(RejectCode::Locked, tr!("appActorAudioExport.exportAudio"));
        }
        if self.core.recording.is_some() {
            return rejected(RejectCode::Locked, tr!("appActorAudioExport.exportAudio2"));
        }
        if let Some(rejection) = self.core.trim_rejection() {
            return (rejection, Vec::new());
        }
        let Some(source) = self
            .core
            .recognition
            .audio
            .as_ref()
            .map(|a| a.source.clone())
        else {
            return rejected(
                RejectCode::FeatureUnavailable,
                tr!("appActorAudioExport.exportAudio3"),
            );
        };
        let target = PathBuf::from(path);
        if target.file_name().is_none() {
            return rejected(
                RejectCode::FileAccess,
                tr!("appActorAudioExport.exportAudio4"),
            );
        }
        let format = match format {
            AudioExportFormat::Wav => vdoc::AudioFormat::Wav,
            AudioExportFormat::Flac => vdoc::AudioFormat::Flac,
            AudioExportFormat::Mp3 => vdoc::AudioFormat::Mp3,
            AudioExportFormat::Aac if cfg!(windows) => vdoc::AudioFormat::Aac,
            AudioExportFormat::Aac => {
                return rejected(
                    RejectCode::FeatureUnavailable,
                    tr!("appActorAudioExport.exportAudio5"),
                );
            }
        };
        let sender = self.sender.clone();
        let thread_target = target.clone();
        let spawned = thread::Builder::new()
            .name("audio-export".into())
            .spawn(move || {
                let result = write_replacing(&thread_target, |file, temp| {
                    vdoc::export_audio(&source, format, file, temp).map_err(|e| e.to_string())
                });
                let _ = sender.send(Message::AudioExported(Box::new(AudioExportDone {
                    path: thread_target,
                    result,
                })));
            });
        match spawned {
            Ok(_) => {
                self.audio_exporting = true;
                (CommandResult::Accepted, Vec::new())
            }
            Err(e) => rejected(
                RejectCode::FileAccess,
                tr!("appActorAudioExport.exportAudio6", e = e),
            ),
        }
    }

    pub(super) fn audio_exported(&mut self, done: &AudioExportDone) -> Vec<CoreEvent> {
        self.audio_exporting = false;
        let (level, code, message) = match &done.result {
            Ok(bytes) => (
                NoticeLevel::Info,
                "audioExported",
                tr!(
                    "appActorAudioExport.audioExported",
                    _048_576 = bytes / 1_048_576,
                    _048_5762 = bytes % 1_048_576 * 10 / 1_048_576,
                    path = done.path.display()
                ),
            ),
            Err(e) => (
                NoticeLevel::Error,
                "audioExportFailed",
                tr!("appActorAudioExport.audioExported2", e = e),
            ),
        };
        vec![CoreEvent::Notice {
            level,
            code: code.into(),
            message,
        }]
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write as _;

    use super::*;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("audio-export-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// 16 kHz モノラル 16 bit の WAV。
    fn wav(path: &Path, seconds: u32) {
        let len = 16_000 * 2 * seconds;
        let mut bytes = b"RIFF".to_vec();
        bytes.extend((36 + len).to_le_bytes());
        bytes.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
        bytes.extend(16_000_u32.to_le_bytes());
        bytes.extend(32_000_u32.to_le_bytes());
        bytes.extend(b"\x02\0\x10\0data");
        bytes.extend(len.to_le_bytes());
        bytes.resize(44 + len as usize, 0);
        std::fs::write(path, bytes).unwrap();
    }

    /// どの形式でも、既にあるファイルを置き換え、一時ファイルを残さない（AAC は OS の書き手が開き直す）。
    #[test]
    fn 書けたら置き換え一時ファイルを残さない() {
        let dir = scratch("ok");
        let input = dir.join("in.wav");
        wav(&input, 3);
        let source = audio::AudioSource::file(&input);
        for format in [
            vdoc::AudioFormat::Wav,
            vdoc::AudioFormat::Flac,
            vdoc::AudioFormat::Mp3,
            vdoc::AudioFormat::Aac,
        ] {
            if format == vdoc::AudioFormat::Aac && !cfg!(windows) {
                continue;
            }
            let path = dir.join("out.bin");
            std::fs::write(&path, b"old").unwrap();
            let len = write_replacing(&path, |file, temp| {
                vdoc::export_audio(&source, format, file, temp).map_err(|e| e.to_string())
            })
            .unwrap();
            assert!(len > 100, "{format:?}");
            assert_eq!(std::fs::metadata(&path).unwrap().len(), len, "{format:?}");
            assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2, "{format:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 途中で失敗したら元のファイルを残し理由を伝える() {
        let dir = scratch("fail");
        let path = dir.join("a.wav");
        std::fs::write(&path, b"old").unwrap();
        let error = write_replacing(&path, |mut file, _| {
            file.write_all(b"partial").map_err(|e| e.to_string())?;
            Err("読めません".into())
        })
        .unwrap_err();
        assert!(error.contains("読めません"));
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
