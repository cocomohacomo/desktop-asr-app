//! キーボードショートカットの割り当て（UX-11）。
//!
//! 操作の一覧と既定のキーは UI が持つ。コアは既定から変えた操作の割り当てだけを、アプリ共通の
//! 設定としてアプリ管理 DB に保存する（空の一覧は全部既定へ戻す）。保存する前に形と競合を確かめる。

use contract::{CommandResult, CoreEvent, KeyBinding, RejectCode};

use crate::core::Core;

pub(crate) const KEY_BINDINGS: &str = "ui.keyBindings";

/// 変更できる割り当ての数・1 操作のキーの数・名前の長さの上限。
const MAX_BINDINGS: usize = 64;
const MAX_KEYS: usize = 4;
const MAX_NAME: usize = 64;

/// 割り当ての形と競合を確かめる（同じ操作が二度・同じキーを二つの操作に、は拒否）。
pub(crate) fn check(bindings: &[KeyBinding]) -> Result<(), String> {
    if bindings.len() > MAX_BINDINGS {
        return Err(format!("割り当ては {MAX_BINDINGS} 個までです。"));
    }
    let mut actions = std::collections::HashSet::new();
    let mut keys: std::collections::HashMap<String, &str> = std::collections::HashMap::new();
    for binding in bindings {
        let action = binding.action.as_str();
        if action.is_empty() || action.chars().count() > MAX_NAME {
            return Err("操作の名前が正しくありません。".into());
        }
        if !actions.insert(action) {
            return Err(format!("操作「{action}」が二度あります。"));
        }
        if binding.keys.len() > MAX_KEYS {
            return Err(format!("1 つの操作のキーは {MAX_KEYS} 個までです。"));
        }
        for key in &binding.keys {
            let normalized = key.trim().to_lowercase();
            if normalized.is_empty() || key.chars().count() > MAX_NAME {
                return Err("キーの表記が正しくありません。".into());
            }
            if let Some(other) = keys.insert(normalized, action) {
                return Err(format!(
                    "「{key}」は「{other}」と「{action}」の両方に割り当てられています。"
                ));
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

    #[test]
    fn 競合と形を確かめる() {
        assert!(check(&[binding("save", &["Ctrl+S"]), binding("undo", &[])]).is_ok());
        assert!(check(&[binding("save", &["Ctrl+S"]), binding("home", &["ctrl+s"])]).is_err());
        assert!(check(&[binding("save", &["Ctrl+S"]), binding("save", &["Ctrl+K"])]).is_err());
        assert!(check(&[binding("", &["Ctrl+S"])]).is_err());
        assert!(check(&[binding("save", &[" "])]).is_err());
        assert!(check(&[binding("save", &["A", "B", "C", "D", "E"])]).is_err());
    }

    #[test]
    fn 置き換えて知らせ_不正なら変えない() {
        let mut core = Core::new(
            domain::TranscriptDocument::empty(domain::SampleRate::new(16_000).unwrap()),
            Vec::new(),
            Box::new(domain::testing::SequentialIdSource::default()),
        );
        let (result, events) = core.set_key_bindings(vec![binding("save", &["Ctrl+K"])]);
        assert_eq!(result, CommandResult::Accepted);
        assert!(
            matches!(&events[..], [CoreEvent::KeyBindingsChanged { bindings }] if bindings.len() == 1)
        );
        let (result, events) = core.set_key_bindings(vec![
            binding("save", &["Ctrl+K"]),
            binding("home", &["Ctrl+K"]),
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
