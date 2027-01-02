//! 未確定の本文編集（16.21.1, 16.22.1, ADR-0002 I-8）。1 回の `CommitSegmentEdit` の中で使う。
//!
//! - 編集は作業用コピーにだけ適用し、[`EditSession::commit`] で確定する。確定しなければ文書は変わらない。
//! - 未確定の変更がある間、編集対象外のSegmentへのキャレット移動・編集を抑止する。
//! - 確定は1つのUndo単位。編集中に届いた変更範囲外の更新（ASRのFinal等）を保持したまま適用する。

use messages::tr;
use std::collections::HashSet;

use domain::{
    DomainError, DomainResult, EditResult, ErrorKind, SegmentId, TextPosition, TextRange,
    TranscriptDocument,
};

use crate::change::DocumentChange;
use crate::text_edit;

#[derive(Debug, Clone)]
pub struct EditSession {
    base: TranscriptDocument,
    working: TranscriptDocument,
    has_changes: bool,
    /// 未確定の変更を含むSegment（`base`→`working` の差分の変更後側）。
    /// `working` を変える唯一の経路 [`EditSession::apply`] で計算し直し、読み取りでは差分を再計算しない（PERF-003）。
    scope: HashSet<SegmentId>,
    caret: Option<TextPosition>,
}

fn pending_message() -> &'static str {
    tr!("editingSession.pendingMessage")
}

impl EditSession {
    pub fn begin(document: &TranscriptDocument, caret: TextPosition) -> Self {
        Self {
            base: document.clone(),
            working: document.clone(),
            has_changes: false,
            scope: HashSet::new(),
            caret: Some(caret),
        }
    }

    /// 編集開始時点の文書。
    pub fn base(&self) -> &TranscriptDocument {
        &self.base
    }

    /// 未確定の変更を含む作業用文書（表示用）。
    pub fn working(&self) -> &TranscriptDocument {
        &self.working
    }

    pub fn caret(&self) -> Option<TextPosition> {
        self.caret
    }

    pub fn has_changes(&self) -> bool {
        self.has_changes
    }

    /// 未確定の変更を含むSegment（作業用文書上のID）。変更がなければ空。
    pub fn scope(&self) -> &HashSet<SegmentId> {
        &self.scope
    }

    /// キャレットを移動できるか。未確定の変更がない、または移動先が未確定変更のSegment内なら可。
    pub fn can_move_caret_to(&self, position: TextPosition) -> bool {
        self.working.contains(position.segment)
            && (!self.has_changes || self.scope().contains(&position.segment))
    }

    pub fn move_caret(&mut self, position: TextPosition) -> DomainResult<TextPosition> {
        if !self.can_move_caret_to(position) {
            return Err(DomainError::new(ErrorKind::PendingEdit, pending_message()));
        }
        self.caret = Some(position);
        Ok(position)
    }

    pub fn insert(&mut self, input: &str) -> DomainResult<EditResult> {
        let Some(caret) = self.caret else {
            return Err(DomainError::new(
                ErrorKind::NoTargetSegment,
                tr!("editingSession.insert"),
            ));
        };
        let result = text_edit::insert(&self.working, caret, input);
        self.apply(result)
    }

    pub fn delete(&mut self, range: TextRange) -> DomainResult<EditResult> {
        let result = text_edit::delete(&self.working, range);
        self.apply(result)
    }

    pub fn replace(&mut self, range: TextRange, input: &str) -> DomainResult<EditResult> {
        let result = text_edit::replace(&self.working, range, input);
        self.apply(result)
    }

    /// 発話の途中の段落の始まりを差し替える（本文は変えない）。
    pub fn set_paragraph_starts(
        &mut self,
        segment: SegmentId,
        starts: &[usize],
    ) -> DomainResult<EditResult> {
        let caret = self.caret;
        let result = domain::structure::set_paragraph_starts(&self.working, segment, starts)
            .map(|document| EditResult { document, caret });
        self.apply(result)
    }

    /// 未確定の変更を `current`（編集中に他の更新が入った可能性のある最新文書）へ確定する。
    /// 戻り値の変更をUndo履歴へ1単位として記録する。
    pub fn commit(
        &self,
        current: &TranscriptDocument,
    ) -> DomainResult<(TranscriptDocument, DocumentChange)> {
        let change = DocumentChange::compute(&self.base, &self.working);
        let document = change.apply_to(current)?;
        Ok((document, change))
    }

    fn apply(&mut self, result: DomainResult<EditResult>) -> DomainResult<EditResult> {
        let result = result?;
        let touched = DocumentChange::compute(&self.working, &result.document);
        if touched.is_empty() {
            self.caret = result.caret;
            return Ok(result);
        }
        if self.has_changes {
            // 未確定の変更がある間は、編集対象外のSegmentへ変更を広げない。
            if touched
                .segments_before()
                .any(|id| !self.scope.contains(&id))
            {
                return Err(DomainError::new(ErrorKind::PendingEdit, pending_message()));
            }
        }
        // 最初の変更では working == base なので、今回の差分がそのまま scope になる。
        self.scope = if self.has_changes {
            DocumentChange::compute(&self.base, &result.document)
                .segments_after()
                .collect()
        } else {
            touched.segments_after().collect()
        };
        self.working = result.document.clone();
        self.has_changes = true;
        self.caret = result.caret;
        Ok(result)
    }
}
