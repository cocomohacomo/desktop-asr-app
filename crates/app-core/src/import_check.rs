//! 取り込む音声の事前検査（APP-09, UX-08）。
//!
//! 形式の判別と先頭・末尾の試しデコードだけを行い、原本は変えない。文書・プロジェクトにも触れない。

use std::path::Path;

use audio::{ProbeError, probe_file};
use contract::{AudioInspectionView, AudioVerdict};

/// OS・環境のデコーダーに依る拡張子（デコードできても、別の PC で同じとは限らない）。
const ENVIRONMENT_DEPENDENT: [&str; 4] = ["m4a", "aac", "mp4", "wma"];

pub(crate) fn inspect_audio(path: &str) -> AudioInspectionView {
    let file = Path::new(path);
    let file_name = file
        .file_name()
        .map_or_else(|| path.to_owned(), |n| n.to_string_lossy().into_owned());
    let extension = file
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    let format = extension.as_deref().map(str::to_ascii_uppercase);
    let size_bytes = std::fs::metadata(file).ok().map(|m| m.len());
    let mut view = AudioInspectionView {
        path: path.to_owned(),
        file_name,
        verdict: AudioVerdict::Unsupported,
        format,
        sample_rate: None,
        channels: None,
        frames: None,
        size_bytes,
        message: None,
    };
    match probe_file(file) {
        Ok(probe) => {
            view.sample_rate = Some(probe.sample_rate);
            view.channels = Some(probe.channels);
            view.frames = Some(probe.frames);
            if extension
                .as_deref()
                .is_some_and(|e| ENVIRONMENT_DEPENDENT.contains(&e))
            {
                view.verdict = AudioVerdict::EnvironmentDependent;
                view.message = Some(
                    "この PC ではデコードできました。形式は OS・環境のデコーダーに依ります。"
                        .into(),
                );
            } else {
                view.verdict = AudioVerdict::Supported;
            }
        }
        Err(ProbeError::Unreadable(message)) => {
            view.verdict = AudioVerdict::Unreadable;
            view.message = Some(message);
        }
        Err(ProbeError::Unsupported(message)) => {
            view.verdict = AudioVerdict::Unsupported;
            view.message = Some(message);
        }
        Err(ProbeError::Broken(message)) => {
            view.verdict = AudioVerdict::Broken;
            view.message = Some(message);
        }
    }
    view
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_file_is_unreadable_and_named() {
        let dir = std::env::temp_dir().join(format!("import-check-{}", std::process::id()));
        let path = dir.join("無い 音声.wav");
        let view = inspect_audio(path.to_str().unwrap());
        assert_eq!(view.verdict, AudioVerdict::Unreadable);
        assert_eq!(view.file_name, "無い 音声.wav");
        assert_eq!(view.format.as_deref(), Some("WAV"));
        assert_eq!(view.size_bytes, None);
        assert!(view.message.is_some());
    }

    #[test]
    fn non_audio_is_unsupported_and_left_untouched() {
        let dir = std::env::temp_dir().join(format!("import-check-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("memo.m4a");
        std::fs::write(&path, b"plain text").unwrap();
        let view = inspect_audio(path.to_str().unwrap());
        assert_eq!(view.verdict, AudioVerdict::Unsupported);
        assert_eq!(view.size_bytes, Some(10));
        assert_eq!(std::fs::read(&path).unwrap(), b"plain text");
    }
}
