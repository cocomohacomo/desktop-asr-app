//! 音声の書き出し（W1-2, `ExportAudio`）。
//!
//! - 開いているプロジェクトの音声（再生と同じ読み出し元）を選んだ形式で書く
//!   （`vdoc::export_audio`）。
//! - 長い音声でもアクターを止めないよう別スレッドで書き、終わったら `Notice` で知らせる。
//! - 同じフォルダの一時ファイルへ書いて同期してから置き換える。失敗しても既存のファイルを壊さない。
//! - 書いている間に次の書き出しは受け付けない（同じ先へ同時に書かない）。

use std::path::{Path, PathBuf};
use std::thread;

use contract::{AudioExportFormat, CommandResult, CoreEvent, NoticeLevel, RejectCode};

use super::{Actor, Message};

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

/// 同じフォルダの一時ファイルへ `write` に書かせ、同期してから置き換える。書いたバイト数を返す。
fn write_replacing(
    path: &Path,
    write: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<u64, String> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path
        .file_name()
        .ok_or_else(|| "書き出し先のファイル名がありません。".to_string())?;
    let mut temp_name = std::ffi::OsString::from(".");
    temp_name.push(name);
    temp_name.push(format!(".{}.tmp", std::process::id()));
    let temp = dir.join(temp_name);
    let result = (|| {
        write(&temp)?;
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(&temp)
            .map_err(|e| format!("書き出し先に書けません: {e}"))?;
        file.sync_all()
            .map_err(|e| format!("書き出せませんでした: {e}"))?;
        let len = file.metadata().map_or(0, |m| m.len());
        drop(file);
        std::fs::rename(&temp, path).map_err(|e| format!("書き出し先に置けません: {e}"))?;
        Ok(len)
    })();
    result.map_err(|error| {
        let written = std::fs::metadata(&temp).map_or(0, |m| m.len());
        let _ = std::fs::remove_file(&temp);
        crate::storage_error::single_file_limit(written).map_or(error, Into::into)
    })
}

impl Actor {
    pub(super) fn export_audio(&mut self, path: &str, format: AudioExportFormat) -> Outcome {
        if self.audio_exporting {
            return rejected(
                RejectCode::Locked,
                "音声を書き出しています。終わってからもう一度試してください。",
            );
        }
        if self.core.recording.is_some() {
            return rejected(
                RejectCode::Locked,
                "録音中は音声を書き出せません。録音を止めてから書き出してください。",
            );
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
            return rejected(RejectCode::FeatureUnavailable, "書き出す音声がありません。");
        };
        let target = PathBuf::from(path);
        if target.file_name().is_none() {
            return rejected(
                RejectCode::FileAccess,
                "書き出し先のファイル名がありません。",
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
                    "AAC で書き出せるのは Windows だけです。MP3 か FLAC を選んでください。",
                );
            }
        };
        let sender = self.sender.clone();
        let thread_target = target.clone();
        let spawned = thread::Builder::new()
            .name("audio-export".into())
            .spawn(move || {
                let result = write_replacing(&thread_target, |temp| {
                    vdoc::export_audio(&source, format, temp).map_err(|e| e.to_string())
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
                format!("音声の書き出しを始められません: {e}"),
            ),
        }
    }

    pub(super) fn audio_exported(&mut self, done: &AudioExportDone) -> Vec<CoreEvent> {
        self.audio_exporting = false;
        let (level, code, message) = match &done.result {
            Ok(bytes) => (
                NoticeLevel::Info,
                "audioExported",
                format!(
                    "音声を書き出しました（{}.{} MB）: {}",
                    bytes / 1_048_576,
                    bytes % 1_048_576 * 10 / 1_048_576,
                    done.path.display()
                ),
            ),
            Err(e) => (
                NoticeLevel::Error,
                "audioExportFailed",
                format!("音声を書き出せませんでした: {e}"),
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
    use super::write_replacing;

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("audio-export-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn 書けたら置き換え一時ファイルを残さない() {
        let dir = scratch("ok");
        let path = dir.join("a.wav");
        std::fs::write(&path, b"old").unwrap();
        let len = write_replacing(&path, |temp| {
            std::fs::write(temp, b"new-content").map_err(|e| e.to_string())
        })
        .unwrap();
        assert_eq!(len, 11);
        assert_eq!(std::fs::read(&path).unwrap(), b"new-content");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 途中で失敗したら元のファイルを残し一時ファイルを消す() {
        let dir = scratch("fail");
        let path = dir.join("a.wav");
        std::fs::write(&path, b"old").unwrap();
        let error = write_replacing(&path, |temp| {
            std::fs::write(temp, b"partial").map_err(|e| e.to_string())?;
            Err("読めません".into())
        })
        .unwrap_err();
        assert!(error.contains("読めません"));
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
