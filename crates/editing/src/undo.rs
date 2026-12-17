//! アプリセッション内のUndo/Redo履歴（9.1, 16.29）。

use std::mem::size_of_val;

use domain::{DomainError, DomainResult, ErrorKind, TranscriptDocument};

use crate::change::DocumentChange;

/// Undo/Redo履歴の最大保持件数（UndoとRedoの合計）。
pub const MAX_HISTORY_ENTRIES: usize = 256;
/// Undo/Redo履歴の概算メモリ上限（UndoとRedoの合計）。
pub const MAX_HISTORY_BYTES: usize = 64 * 1024 * 1024;

/// Undo/Redoの1単位。extra は文書の外で同じ操作に含まれる変更（話者一覧など）。
#[derive(Debug, Clone)]
pub struct UndoEntry<X = ()> {
    pub label: String,
    pub change: DocumentChange,
    pub extra: X,
}

impl<X> UndoEntry<X> {
    /// 履歴が保持する概算バイト数。extraのヒープ領域とアロケータ管理領域は含まない。
    pub fn estimated_bytes(&self) -> usize {
        size_of_val(self)
            .saturating_add(self.label.capacity())
            .saturating_add(self.change.estimated_heap_bytes())
            .saturating_add(size_of_val(&self.extra))
    }
}

/// Undo/Redoスタック。永続化しない。保存・Backup・表示状態はここへ記録しない。
/// 適用に失敗した場合はスタックも文書も変えない。
#[derive(Debug)]
pub struct UndoHistory<X = ()> {
    undo: Vec<UndoEntry<X>>,
    redo: Vec<UndoEntry<X>>,
}

impl<X> Default for UndoHistory<X> {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }
}

impl UndoHistory {
    pub fn new() -> Self {
        Self::default()
    }

    /// 確定した操作を記録する。空の変更は記録しない。新しい操作はRedoスタックを破棄する。
    pub fn record(&mut self, label: impl Into<String>, change: DocumentChange) {
        if !change.is_empty() {
            self.record_with(label, change, ());
        }
    }
}

impl<X> UndoHistory<X> {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn peek_undo(&self) -> Option<&UndoEntry<X>> {
        self.undo.last()
    }

    pub fn peek_redo(&self) -> Option<&UndoEntry<X>> {
        self.redo.last()
    }

    /// 文書の変更と文書外の変更を1単位で記録する。新しい操作はRedoスタックを破棄する。
    /// 上限超過時は古い履歴から決定的に破棄する。
    pub fn record_with(&mut self, label: impl Into<String>, change: DocumentChange, extra: X) {
        self.undo.push(UndoEntry {
            label: label.into(),
            change,
            extra,
        });
        self.redo.clear();
        self.enforce_budget();
    }

    /// `Undo` と `Redo` を合わせた履歴の概算メモリ量。
    pub fn estimated_bytes(&self) -> usize {
        let stack_capacity_bytes = self
            .undo
            .capacity()
            .saturating_add(self.redo.capacity())
            .saturating_mul(std::mem::size_of::<UndoEntry<X>>());
        self.undo
            .iter()
            .chain(&self.redo)
            .fold(stack_capacity_bytes, |total, entry| {
                total.saturating_add(entry.estimated_bytes())
            })
    }

    /// `Undo` と `Redo` を合わせた保持件数。
    pub fn len(&self) -> usize {
        self.undo.len() + self.redo.len()
    }

    pub fn is_empty(&self) -> bool {
        self.undo.is_empty() && self.redo.is_empty()
    }

    fn enforce_budget(&mut self) {
        while self.len() > MAX_HISTORY_ENTRIES || self.estimated_bytes() > MAX_HISTORY_BYTES {
            // Undoの先頭が最も古い操作。Undoが空ならRedoの末尾が最も古い。
            if !self.undo.is_empty() {
                self.undo.remove(0);
            } else if !self.redo.is_empty() {
                self.redo.pop();
            } else {
                break;
            }
        }
    }

    pub fn undo(&mut self, current: &TranscriptDocument) -> DomainResult<TranscriptDocument> {
        let Some(entry) = self.undo.last() else {
            return Err(DomainError::new(
                ErrorKind::NothingToUndo,
                "取り消せる操作がありません。",
            ));
        };
        let document = entry.change.revert_from(current)?;
        self.redo.extend(self.undo.pop());
        Ok(document)
    }

    pub fn redo(&mut self, current: &TranscriptDocument) -> DomainResult<TranscriptDocument> {
        let Some(entry) = self.redo.last() else {
            return Err(DomainError::new(
                ErrorKind::NothingToRedo,
                "やり直せる操作がありません。",
            ));
        };
        let document = entry.change.apply_to(current)?;
        self.undo.extend(self.redo.pop());
        Ok(document)
    }

    /// プロジェクトを閉じる等でセッション内履歴を破棄する。
    pub fn clear(&mut self) {
        self.undo.clear();
        self.redo.clear();
        self.undo.shrink_to_fit();
        self.redo.shrink_to_fit();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_evicts_oldest_entries_at_count_limit() {
        let mut history = UndoHistory::new();
        for index in 0..=MAX_HISTORY_ENTRIES {
            history.record_with(index.to_string(), DocumentChange::default(), ());
        }
        assert_eq!(history.len(), MAX_HISTORY_ENTRIES);
        assert_eq!(
            history.peek_undo().map(|entry| entry.label.as_str()),
            Some("256")
        );
        assert!(history.estimated_bytes() <= MAX_HISTORY_BYTES);
    }

    #[test]
    fn recording_new_entry_clears_redo_stack() {
        let mut history = UndoHistory::new();
        history.record_with("first", DocumentChange::default(), ());
        history.redo.push(UndoEntry {
            label: "redo".into(),
            change: DocumentChange::default(),
            extra: (),
        });
        history.record_with("second", DocumentChange::default(), ());
        assert!(!history.can_redo());
        assert_eq!(
            history.peek_undo().map(|entry| entry.label.as_str()),
            Some("second")
        );
    }

    #[test]
    fn clear_releases_both_history_stacks() {
        let mut history = UndoHistory::new();
        history.record_with("undo", DocumentChange::default(), ());
        history.redo.push(UndoEntry {
            label: "redo".into(),
            change: DocumentChange::default(),
            extra: (),
        });
        history.clear();
        assert!(history.is_empty());
        assert_eq!(history.estimated_bytes(), 0);
    }
}
