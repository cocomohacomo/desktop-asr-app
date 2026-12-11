//! アプリセッション内のUndo/Redo履歴（9.1, 16.29）。

use domain::{DomainError, DomainResult, ErrorKind, TranscriptDocument};

use crate::change::DocumentChange;

/// Undo/Redoの1単位。`extra` は文書の外で同じ操作に含まれる変更（話者一覧など）。
#[derive(Debug, Clone)]
pub struct UndoEntry<X = ()> {
    pub label: String,
    pub change: DocumentChange,
    pub extra: X,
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
        if change.is_empty() {
            return;
        }
        self.record_with(label, change, ());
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

    /// 文書の変更と文書外の変更を 1 単位で記録する。文書の変更が空でも記録する
    /// （話者の作成・改名など）。新しい操作はRedoスタックを破棄する。
    pub fn record_with(&mut self, label: impl Into<String>, change: DocumentChange, extra: X) {
        self.undo.push(UndoEntry {
            label: label.into(),
            change,
            extra,
        });
        self.redo.clear();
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
    }
}
