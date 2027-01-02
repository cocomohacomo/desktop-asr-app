//! キーボードショートカットの割り当て（UX-11）。
//!
//! 操作の一覧と既定のキーは UI が持つ。コアは既定から変えた操作の割り当てだけを、アプリ共通の
//! 設定としてアプリ管理 DB に保存する（空の一覧は全部既定へ戻す）。保存する前に形を確かめる。
//! 操作どうしの競合は、効く場所（本文・範囲選択・境界など）を知っている UI が確かめる。

use messages::tr;
use std::path::Path;

use contract::{CommandResult, CoreEvent, KeyBinding, NoticeLevel, RejectCode};
use serde::{Deserialize, Serialize};

use crate::core::Core;
use crate::replacing::write_atomically;
use crate::settings_file::{read_versioned, rejected};

pub(crate) const KEY_BINDINGS: &str = "ui.keyBindings";

/// 変更できる割り当ての数・1 操作のキーの数・名前の長さの上限。
const MAX_BINDINGS: usize = 256;
const MAX_KEYS: usize = 4;
const MAX_NAME: usize = 64;

/// 書き出すファイルの種類と版（`settings_file` の設定とは別のファイル）。
const FILE_FORMAT: &str = "desktop-asr-key-bindings";
const FILE_VERSION: u32 = 1;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct KeyBindingsFile {
    format: String,
    version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    exported_by: Option<String>,
    /// 既定から変えた操作だけ（空なら全部既定）。
    bindings: Vec<KeyBinding>,
}

/// 割り当ての形を確かめる（同じ操作が二度・一つの操作に同じキーが二度、は拒否）。
pub(crate) fn check(bindings: &[KeyBinding]) -> Result<(), String> {
    if bindings.len() > MAX_BINDINGS {
        return Err(tr!("appKeyBindings.check", max_bindings = MAX_BINDINGS));
    }
    let mut actions = std::collections::HashSet::new();
    for binding in bindings {
        let action = binding.action.as_str();
        if action.is_empty() || action.chars().count() > MAX_NAME {
            return Err(tr!("appKeyBindings.check2").into());
        }
        if !actions.insert(action) {
            return Err(tr!("appKeyBindings.check3", action = action));
        }
        if binding.keys.len() > MAX_KEYS {
            return Err(tr!("appKeyBindings.check4", max_keys = MAX_KEYS));
        }
        let mut keys = std::collections::HashSet::new();
        for key in &binding.keys {
            let normalized = key.trim().to_lowercase();
            if normalized.is_empty() || key.chars().count() > MAX_NAME {
                return Err(tr!("appKeyBindings.check5").into());
            }
            if !keys.insert(normalized) {
                return Err(tr!("appKeyBindings.check6", key = key, action = action));
            }
        }
    }
    Ok(())
}

impl Core {
    pub(crate) fn key_bindings_event(&self) -> CoreEvent {
        CoreEvent::KeyBindingsChanged {
            bindings: self.settings.key_bindings.clone(),
        }
    }

    /// `SetKeyBindings`。今の変更の一覧と置き換える。
    pub fn set_key_bindings(
        &mut self,
        bindings: Vec<KeyBinding>,
    ) -> (CommandResult, Vec<CoreEvent>) {
        if let Err(message) = check(&bindings) {
            return (
                CommandResult::Rejected {
                    code: RejectCode::InvalidSetting,
                    message,
                },
                Vec::new(),
            );
        }
        if bindings == self.settings.key_bindings {
            return (CommandResult::Accepted, Vec::new());
        }
        let mut events = self.settings.persist(KEY_BINDINGS, &bindings);
        self.settings.key_bindings = bindings;
        events.push(self.key_bindings_event());
        (CommandResult::Accepted, events)
    }

    /// `ExportKeyBindings`。
    pub fn export_key_bindings(&mut self, path: &str) -> (CommandResult, Vec<CoreEvent>) {
        let stamp = crate::project::app_stamp();
        let file = KeyBindingsFile {
            format: FILE_FORMAT.into(),
            version: FILE_VERSION,
            exported_by: Some(format!("{} {}", stamp.app, stamp.version)),
            bindings: self.settings.key_bindings.clone(),
        };
        let json = match serde_json::to_vec_pretty(&file) {
            Ok(json) => json,
            Err(e) => return rejected(RejectCode::FileAccess, e.to_string()),
        };
        if let Err(e) = write_atomically(Path::new(path), &json) {
            return rejected(
                RejectCode::FileAccess,
                tr!("appKeyBindings.exportKeyBindings", e = e),
            );
        }
        let message = tr!(
            "appKeyBindings.exportKeyBindings2",
            count = file.bindings.len()
        );
        (
            CommandResult::Accepted,
            vec![notice("keyBindingsExported", message)],
        )
    }

    /// `ImportKeyBindings`。今の変更の一覧と置き換える。
    pub fn import_key_bindings(&mut self, path: &str) -> (CommandResult, Vec<CoreEvent>) {
        let file: KeyBindingsFile = match read_versioned(Path::new(path), FILE_FORMAT, FILE_VERSION)
        {
            Ok(file) => file,
            Err(rejection) => return rejection,
        };
        let count = file.bindings.len();
        let (result, mut events) = self.set_key_bindings(file.bindings);
        if result == CommandResult::Accepted {
            events.push(notice(
                "keyBindingsImported",
                tr!("appKeyBindings.importKeyBindings", count = count),
            ));
        }
        (result, events)
    }
}

fn notice(code: &str, message: String) -> CoreEvent {
    CoreEvent::Notice {
        level: NoticeLevel::Info,
        code: code.into(),
        message,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn binding(action: &str, keys: &[&str]) -> KeyBinding {
        KeyBinding {
            action: action.into(),
            keys: keys.iter().map(|k| (*k).to_owned()).collect(),
        }
    }

    fn core() -> Core {
        Core::new(
            domain::TranscriptDocument::empty(domain::SampleRate::new(16_000).unwrap()),
            Vec::new(),
            Box::new(domain::testing::SequentialIdSource::default()),
        )
    }

    #[test]
    fn 書き出して取り込むと同じ割り当てになり_違うファイルでは変えない() {
        let dir = std::env::temp_dir().join(format!("vdoc-key-bindings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
        let mine = vec![binding("save", &["Ctrl+K"]), binding("undo", &[])];
        let mut from = core();
        from.set_key_bindings(mine.clone());
        let (result, events) = from.export_key_bindings(&path("keys.json"));
        assert_eq!(result, CommandResult::Accepted);
        assert!(
            matches!(&events[..], [CoreEvent::Notice { code, .. }] if code == "keyBindingsExported")
        );

        // 今の変更は、取り込んだ内容に置き換わる。
        let mut to = core();
        to.set_key_bindings(vec![binding("redo", &["Ctrl+J"])]);
        let (result, events) = to.import_key_bindings(&path("keys.json"));
        assert_eq!(result, CommandResult::Accepted);
        assert_eq!(to.settings.key_bindings, mine);
        assert!(
            events.iter().any(
                |e| matches!(e, CoreEvent::KeyBindingsChanged { bindings } if *bindings == mine)
            )
        );

        for content in [
            "not json",
            r#"{"format":"desktop-asr-settings","version":1,"bindings":[]}"#,
            r#"{"format":"desktop-asr-key-bindings","version":2,"bindings":[]}"#,
            r#"{"format":"desktop-asr-key-bindings","version":1}"#,
            r#"{"format":"desktop-asr-key-bindings","version":1,"bindings":[{"action":"save","keys":[" "]}]}"#,
        ] {
            std::fs::write(path("bad.json"), content).unwrap();
            let (result, events) = to.import_key_bindings(&path("bad.json"));
            assert!(
                matches!(
                    result,
                    CommandResult::Rejected {
                        code: RejectCode::InvalidSetting,
                        ..
                    }
                ),
                "{content}"
            );
            assert_eq!(events.len(), 0);
            assert_eq!(to.settings.key_bindings, mine);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 形を確かめる() {
        assert!(check(&[binding("save", &["Ctrl+S"]), binding("undo", &[])]).is_ok());
        // 効く場所が違えば、同じキーを使える（本文の Shift+Enter は、範囲の有無で分割と結合）。
        assert!(
            check(&[
                binding("splitSpeaker", &["Alt+Enter"]),
                binding("mergeSelection", &["alt+enter"]),
            ])
            .is_ok()
        );
        assert!(check(&[binding("save", &["Ctrl+S", "ctrl+s"])]).is_err());
        assert!(check(&[binding("save", &["Ctrl+S"]), binding("save", &["Ctrl+K"])]).is_err());
        assert!(check(&[binding("", &["Ctrl+S"])]).is_err());
        assert!(check(&[binding("save", &[" "])]).is_err());
        assert!(check(&[binding("save", &["A", "B", "C", "D", "E"])]).is_err());
    }

    #[test]
    fn 置き換えて知らせ_不正なら変えない() {
        let mut core = core();
        let (result, events) = core.set_key_bindings(vec![binding("save", &["Ctrl+K"])]);
        assert_eq!(result, CommandResult::Accepted);
        assert!(
            matches!(&events[..], [CoreEvent::KeyBindingsChanged { bindings }] if bindings.len() == 1)
        );
        let (result, events) = core.set_key_bindings(vec![
            binding("save", &["Ctrl+K"]),
            binding("save", &["Ctrl+L"]),
        ]);
        assert!(matches!(
            result,
            CommandResult::Rejected {
                code: RejectCode::InvalidSetting,
                ..
            }
        ));
        assert_eq!(events.len(), 0);
        assert_eq!(core.settings.key_bindings.len(), 1);
        let (_, events) = core.set_key_bindings(Vec::new());
        assert!(
            matches!(&events[..], [CoreEvent::KeyBindingsChanged { bindings }] if bindings.is_empty())
        );
    }
}
