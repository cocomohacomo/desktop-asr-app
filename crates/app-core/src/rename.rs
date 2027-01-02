//! 開いている文書のファイル名を変える（名前の検査と、変えた後の状態）。
//!
//! ファイルを動かすのはアクター（`actor/rename.rs`）。ここは受け付けの判断だけ。

use messages::tr;
use std::path::{Path, PathBuf};

use contract::{CommandResult, CoreEvent, RejectCode};

use crate::core::Core;

const EXTENSION: &str = ".vdoc";
/// `<名前>.vdoc.lock.takeover.pending` まで、多くのファイルシステムの上限（255 バイト）に収める。
const MAX_BYTES: usize = 200;

fn invalid(message: impl Into<String>) -> CommandResult {
    CommandResult::rejected(RejectCode::InvalidSetting, message)
}

/// 利用者が入れた名前から、`.vdoc` の付いたファイル名を作る。共有先の PC でも開けるよう、
/// どの OS でも Windows で使えない名前は断る。
pub(crate) fn vdoc_file_name(name: &str) -> Result<String, CommandResult> {
    let name = name.trim();
    let split = name.len().saturating_sub(EXTENSION.len());
    let stem = match name.get(split..) {
        Some(end) if end.eq_ignore_ascii_case(EXTENSION) => name[..split].trim_end(),
        _ => name,
    };
    if stem.is_empty() {
        return Err(invalid(tr!("appRename.vdocFileName")));
    }
    if let Some(c) = stem
        .chars()
        .find(|c| c.is_control() || r#"\/:*?"<>|"#.contains(*c))
    {
        return Err(invalid(if c.is_control() {
            tr!("appRename.vdocFileName2").to_owned()
        } else {
            tr!("appRename.vdocFileName3", c = c)
        }));
    }
    let device = stem
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let numbered = |prefix: &str| {
        device
            .strip_prefix(prefix)
            .is_some_and(|n| n.len() == 1 && matches!(n.as_bytes()[0], b'1'..=b'9'))
    };
    if matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || numbered("COM")
        || numbered("LPT")
    {
        return Err(invalid(tr!("appRename.vdocFileName4", stem = stem)));
    }
    if stem.len() > MAX_BYTES {
        return Err(invalid(tr!("appRename.vdocFileName5")));
    }
    Ok(format!("{stem}{EXTENSION}"))
}

impl Core {
    /// 名前を変えたあとの場所。まだ保存していない文書は `None`（名前だけを覚える）。
    pub(crate) fn rename_target(&self, file_name: &str) -> Result<Option<PathBuf>, CommandResult> {
        let Some(path) = self.project_state().path() else {
            return Ok(None);
        };
        if let Some(rejection) = self.saving_rejection() {
            return Err(rejection);
        }
        if self.recording().is_some() || self.recognition_busy() {
            return Err(CommandResult::rejected(
                RejectCode::Locked,
                tr!("appRename.renameTarget"),
            ));
        }
        Ok(Some(path.with_file_name(file_name)))
    }

    /// ファイルの名前が変わった。音声を .vdoc の中から直接読んでいたら、読み出し元も替える。
    pub(crate) fn renamed(&mut self, from: &Path, to: PathBuf) -> Vec<CoreEvent> {
        if let Some(track) = &mut self.recognition.audio
            && track.source.path == from
        {
            track.source.path.clone_from(&to);
        }
        self.set_project_path(to);
        // 編集の自動記録は元の .vdoc の場所を持つので、書き直す。
        self.recovery.journaled = None;
        vec![self.project_event()]
    }
}

#[cfg(test)]
mod tests {
    use super::vdoc_file_name;

    #[test]
    fn 拡張子を補い_使えない名前を断る() {
        for (input, expected) in [
            ("会議", "会議.vdoc"),
            (" 会議.VDOC ", "会議.vdoc"),
            ("v1.2 会議", "v1.2 会議.vdoc"),
            ("コンソール", "コンソール.vdoc"),
            ("COM10", "COM10.vdoc"),
        ] {
            assert_eq!(vdoc_file_name(input).unwrap(), expected);
        }
        for bad in [
            "", "  ", ".vdoc", "a/b", r"a\b", "a:b", "a?", "a\nb", "con", "NUL.txt", "lpt1",
        ] {
            assert!(vdoc_file_name(bad).is_err(), "{bad:?}");
        }
        assert!(vdoc_file_name(&"あ".repeat(70)).is_err());
    }
}
