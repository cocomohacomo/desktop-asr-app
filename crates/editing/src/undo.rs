//! アプリセッション内のUndo/Redo履歴（9.1, 16.29）。

use messages::tr;
use std::sync::Arc;

use domain::{DomainError, DomainResult, ErrorKind, Segment, SegmentId, TranscriptDocument};

use crate::change::DocumentChange;

/// Undo/Redo履歴の最大保持件数（UndoとRedoの合計）。
pub const MAX_HISTORY_ENTRIES: usize = 256;
/// Undo/Redo履歴の概算メモリ上限（UndoとRedoの合計）。
pub const MAX_HISTORY_BYTES: usize = 64 * 1024 * 1024;

/// 値が持つヒープ領域の概算バイト数（GPT-MEM-003A）。Undo の `extra` は履歴の予算に
/// 入れるため、これを実装する。`Vec`・`String` は確保済みの容量（capacity）で数え、
/// 要素が持つヒープも足す。アロケータの管理領域は含まない。
pub trait HeapSize {
    fn heap_bytes(&self) -> usize;
}

impl HeapSize for () {
    fn heap_bytes(&self) -> usize {
        0
    }
}

impl HeapSize for String {
    fn heap_bytes(&self) -> usize {
        self.capacity()
    }
}

impl<T: HeapSize> HeapSize for Option<T> {
    fn heap_bytes(&self) -> usize {
        self.as_ref().map_or(0, HeapSize::heap_bytes)
    }
}

impl<T: HeapSize> HeapSize for Vec<T> {
    fn heap_bytes(&self) -> usize {
        self.iter().fold(
            self.capacity().saturating_mul(std::mem::size_of::<T>()),
            |total, item| total.saturating_add(item.heap_bytes()),
        )
    }
}

/// Undo/Redoの1単位。extra は文書の外で同じ操作に含まれる変更（話者一覧など）。
#[derive(Debug, Clone)]
pub struct UndoEntry<X = ()> {
    /// 履歴の中で一意な番号（[`UndoHistory::position`] に使う）。中身を差し替えたら振り直す。
    id: u64,
    pub label: String,
    pub change: DocumentChange,
    pub extra: X,
}

impl<X: HeapSize> UndoEntry<X> {
    /// この単位がヒープに持つ概算バイト数（ラベル・文書の変更・extra のヒープ）。
    /// 単位そのものの大きさは履歴の Vec の容量として [`UndoHistory::estimated_bytes`] が数える。
    /// アロケータの管理領域は含まない。
    pub fn estimated_bytes(&self) -> usize {
        self.label
            .capacity()
            .saturating_add(self.change.estimated_heap_bytes())
            .saturating_add(self.extra.heap_bytes())
    }
}

/// Undo/Redoスタック。永続化しない。保存・Backup・表示状態はここへ記録しない。
/// 適用に失敗した場合はスタックも文書も変えない。
#[derive(Debug)]
pub struct UndoHistory<X = ()> {
    undo: Vec<UndoEntry<X>>,
    redo: Vec<UndoEntry<X>>,
    /// 次に記録する単位の番号。
    next_id: u64,
    /// Undo をすべて戻したときの位置（捨てた最古の単位・破棄のたびに変わる）。
    floor: u64,
}

impl<X> Default for UndoHistory<X> {
    fn default() -> Self {
        Self {
            undo: Vec::new(),
            redo: Vec::new(),
            next_id: 1,
            floor: 0,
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

impl<X: HeapSize> UndoHistory<X> {
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// 今の位置。同じ値なら、同じ記録の並びを適用した同じ文書（保存した位置へ戻ったかの判定に使う）。
    /// 新しい記録・Undo・Redo・古い記録の破棄・[`Self::clear`] で変わる。
    pub fn position(&self) -> u64 {
        self.undo.last().map_or(self.floor, |entry| entry.id)
    }

    pub fn peek_undo(&self) -> Option<&UndoEntry<X>> {
        self.undo.last()
    }

    pub fn peek_redo(&self) -> Option<&UndoEntry<X>> {
        self.redo.last()
    }

    /// 発話 `old` を作った単位の中で、`old` を `new`（同じID）に差し替える。改段落の後に届く再認識の
    /// 結果のように、後から決まる中身を元の操作と1回で戻せるようにする。
    ///
    /// やり直しの単位は残す。その発話を変える単位は、差し替えた後の発話から始まるようにする（やり直した
    /// 後の姿は変わらない）。`old` を作った単位が残っていなければ何もせず `false`（呼び出し側は
    /// [`Self::record_result`] で別の単位として記録する）。
    pub fn amend_segment(&mut self, old: &Arc<Segment>, new: &Arc<Segment>) -> bool {
        let amended = self.amend(old, new);
        if amended {
            self.enforce_budget();
        }
        amended
    }

    fn amend(&mut self, old: &Arc<Segment>, new: &Arc<Segment>) -> bool {
        debug_assert_eq!(old.id(), new.id());
        let id = old.id();
        let Some(index) = self
            .undo
            .iter()
            .rposition(|e| e.change.segments_after().any(|s| s == id))
        else {
            return false;
        };
        let later = |e: &UndoEntry<X>| e.change.segments_before().any(|s| s == id);
        if self.undo[index + 1..].iter().any(later)
            || !self.undo[index].change.replace_after(old, new)
        {
            return false;
        }
        self.rebase_redo(old, new);
        // 文書が変わったので、この単位から後の位置はどれも前と違う位置になる。
        self.renumber(index);
        true
    }

    /// [`Self::amend_segment`] を、ぜんぶできるときだけ行う。1つでもできなければ何も変えずに `false`
    /// （一部だけ差し替えると、呼び出し側が記録する単位と重なって戻せなくなる）。
    pub fn amend_segments(&mut self, replaced: &[(Arc<Segment>, Arc<Segment>)]) -> bool {
        for (i, (old, new)) in replaced.iter().enumerate() {
            if !self.amend(old, new) {
                for (old, new) in replaced[..i].iter().rev() {
                    self.amend(new, old);
                }
                return false;
            }
        }
        self.enforce_budget();
        true
    }

    /// 発話 `id` を最後に作った・変えた単位の、文書の外の変更。[`Self::amend_segment`] で差し替えた
    /// 中身と一緒に戻すものを足す。
    pub fn extra_of_mut(&mut self, id: SegmentId) -> Option<&mut X> {
        self.undo
            .iter_mut()
            .rev()
            .find(|e| e.change.segments_after().any(|s| s == id))
            .map(|e| &mut e.extra)
    }

    /// 利用者の操作でない変更（裏の再認識の結果など）を1単位で記録する。`replaced` は差し替えた発話
    /// （前、後）。[`Self::record_with`] と違い、やり直しを残す。
    pub fn record_result(
        &mut self,
        label: impl Into<String>,
        change: DocumentChange,
        extra: X,
        replaced: &[(Arc<Segment>, Arc<Segment>)],
    ) {
        for (old, new) in replaced {
            self.rebase_redo(old, new);
        }
        let index = self.undo.len();
        self.undo.push(UndoEntry {
            id: self.next_id,
            label: label.into(),
            change,
            extra,
        });
        self.renumber(index);
        self.enforce_budget();
    }

    /// 次にやり直す単位のうち、最初に `old` を変えるものを、`new` から始まるようにする。
    fn rebase_redo(&mut self, old: &Arc<Segment>, new: &Arc<Segment>) {
        let id = old.id();
        let touching = |e: &UndoEntry<X>| e.change.segments_before().any(|s| s == id);
        if let Some(index) = self.redo.iter().rposition(touching)
            && !self.redo[index].change.replace_before(old, new)
        {
            debug_assert!(false, "やり直しの単位が今の発話から始まっていない");
            // やり直せない単位と、その後の単位を残さない。
            self.redo.drain(..=index);
        }
    }

    /// `index` 番目の Undo から後（やり直しを含む）の番号を振り直す。
    fn renumber(&mut self, index: usize) {
        for entry in self.undo[index..].iter_mut().chain(&mut self.redo) {
            entry.id = self.next_id;
            self.next_id += 1;
        }
    }

    /// 文書の変更と文書外の変更を1単位で記録する。新しい操作はRedoスタックを破棄する。
    /// 上限超過時は古い履歴から決定的に破棄する。記録した直後の操作は、それ1つで
    /// [`MAX_HISTORY_BYTES`] を超えても残す（直前の操作は取り消せる。予算を超えるのはその1件分だけ）。
    pub fn record_with(&mut self, label: impl Into<String>, change: DocumentChange, extra: X) {
        let id = self.next_id;
        self.next_id += 1;
        self.undo.push(UndoEntry {
            id,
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

    /// 記録・差し替えの直後だけ呼ぶ。最も古い Undo から捨て、最新の1件は残す。まだ超えていれば、いちばん後で
    /// やり直す単位から捨てる。
    /// Undo・Redo の移動は合計を変えないので、そこでは呼ばない。
    fn enforce_budget(&mut self) {
        while self.len() > MAX_HISTORY_ENTRIES || self.estimated_bytes() > MAX_HISTORY_BYTES {
            if self.undo.len() > 1 {
                self.floor = self.undo.remove(0).id;
            } else if !self.redo.is_empty() {
                self.redo.remove(0);
            } else {
                break;
            }
        }
    }

    pub fn undo(&mut self, current: &TranscriptDocument) -> DomainResult<TranscriptDocument> {
        let Some(entry) = self.undo.last() else {
            return Err(DomainError::new(
                ErrorKind::NothingToUndo,
                tr!("editingUndo.undo"),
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
                tr!("editingUndo.redo"),
            ));
        };
        let document = entry.change.apply_to(current)?;
        self.undo.extend(self.redo.pop());
        Ok(document)
    }

    /// プロジェクトを閉じる等でセッション内履歴を破棄する。
    pub fn clear(&mut self) {
        self.floor = self.next_id;
        self.next_id += 1;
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
            id: 99,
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
            id: 99,
            label: "redo".into(),
            change: DocumentChange::default(),
            extra: (),
        });
        history.clear();
        assert!(history.is_empty());
        assert_eq!(history.estimated_bytes(), 0);
    }

    #[test]
    fn position_returns_when_undo_and_redo_reach_the_same_entry() {
        let mut history = UndoHistory::new();
        let start = history.position();
        history.record_with("a", DocumentChange::default(), ());
        let after_a = history.position();
        assert_ne!(after_a, start);
        history.record_with("b", DocumentChange::default(), ());
        let after_b = history.position();
        history.redo.extend(history.undo.pop());
        assert_eq!(history.position(), after_a);
        history.undo.extend(history.redo.pop());
        assert_eq!(history.position(), after_b);
        // 戻してから別の操作をしたら、同じ深さでも別の位置。
        history.undo.pop();
        history.record_with("c", DocumentChange::default(), ());
        assert_ne!(history.position(), after_b);
        // 破棄すると、どの位置にも戻らない。
        let before_clear = history.position();
        history.clear();
        assert_ne!(history.position(), before_clear);
        assert_ne!(history.position(), start);
    }

    #[test]
    fn a_result_keeps_the_redo_stack_within_the_limit() {
        let mut history = UndoHistory::new();
        for index in 0..MAX_HISTORY_ENTRIES {
            history.record_with(index.to_string(), DocumentChange::default(), ());
        }
        while let Some(entry) = history.undo.pop() {
            history.redo.push(entry);
        }
        let before = history.position();
        history.record_result("結果", DocumentChange::default(), (), &[]);
        assert_ne!(history.position(), before);
        assert_eq!(history.len(), MAX_HISTORY_ENTRIES);
        assert_eq!(history.peek_undo().map(|e| e.label.as_str()), Some("結果"));
        // 次にやり直す単位は残り、いちばん後のものが無くなる。
        assert_eq!(history.peek_redo().map(|e| e.label.as_str()), Some("0"));
        assert_eq!(history.redo[0].label, "254");
    }

    /// GPT-MEM-003A: extra のヒープ（入れ子の Vec・String）も予算に入る。
    #[test]
    fn nested_extra_heap_counts_against_the_budget() {
        let small: UndoEntry<Vec<String>> = UndoEntry {
            id: 0,
            label: String::new(),
            change: DocumentChange::default(),
            extra: Vec::new(),
        };
        let big = UndoEntry {
            id: 0,
            label: String::new(),
            change: DocumentChange::default(),
            extra: vec!["x".repeat(1000); 10],
        };
        assert!(big.estimated_bytes() >= small.estimated_bytes() + 10_000);

        // 1件 20 MiB の extra: 64 MiB の予算に収まるのは 3 件まで。
        let mut history: UndoHistory<Vec<String>> = UndoHistory::default();
        for index in 0..6 {
            history.record_with(
                index.to_string(),
                DocumentChange::default(),
                vec!["y".repeat(20 << 20)],
            );
            assert!(history.estimated_bytes() <= MAX_HISTORY_BYTES);
        }
        assert_eq!(history.len(), 3);
        assert_eq!(history.peek_undo().map(|e| e.label.as_str()), Some("5"));
    }

    /// 予算より大きい1件は、直前の操作として残る（それより古いものは捨てる）。
    #[test]
    fn a_single_entry_larger_than_the_budget_is_kept_alone() {
        let mut history: UndoHistory<Vec<String>> = UndoHistory::default();
        history.record_with("small", DocumentChange::default(), Vec::new());
        history.record_with(
            "huge",
            DocumentChange::default(),
            vec!["z".repeat(MAX_HISTORY_BYTES + 1)],
        );
        assert_eq!(history.len(), 1);
        assert_eq!(history.peek_undo().map(|e| e.label.as_str()), Some("huge"));
        assert!(history.estimated_bytes() > MAX_HISTORY_BYTES);
        // 次の記録で、その大きな1件は捨てられる。
        history.record_with("next", DocumentChange::default(), Vec::new());
        assert_eq!(history.len(), 1);
        assert!(history.estimated_bytes() <= MAX_HISTORY_BYTES);
    }
}
