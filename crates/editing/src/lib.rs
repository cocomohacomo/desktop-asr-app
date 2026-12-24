//! 本文の文字編集・未確定編集・差分によるUndo/Redo（16.21〜16.22.1, 16.29）。

pub mod change;
pub mod session;
pub mod text_edit;
pub mod undo;

pub use change::{DocumentChange, SegmentBlockChange};
pub use session::EditSession;
pub use text_edit::{SegmentReplacements, delete, insert, replace};
pub use undo::{HeapSize, UndoEntry, UndoHistory};
