//! 差分によるUndo/Redoの単位（16.29）。

use std::collections::HashSet;
use std::sync::Arc;

use domain::{
    Chunk, DomainError, DomainResult, ErrorKind, LineageRecord, Segment, SegmentId,
    TranscriptDocument,
};

/// 文書順で連続するSegment群の置き換え。
///
/// `anchor` はブロック直前の「変更されていない」Segment（文書先頭なら `None`）で、
/// Undo/Redo適用時の位置決めに使う。
#[derive(Debug, Clone)]
pub struct SegmentBlockChange {
    pub anchor: Option<SegmentId>,
    pub before: Vec<Arc<Segment>>,
    pub after: Vec<Arc<Segment>>,
}

/// 1つの意味的操作による文書変更（Undo/Redoの単位）。
///
/// 文書全体のスナップショットではなく、変更されたSegment・Chunk・系譜だけを保持する。
/// これにより、操作後に届いたASRのFinal等（変更範囲外）をUndo/Redoで消さない。
#[derive(Debug, Clone, Default)]
pub struct DocumentChange {
    pub segment_blocks: Vec<SegmentBlockChange>,
    pub chunks_before: Vec<Chunk>,
    pub chunks_after: Vec<Chunk>,
    pub lineage_added: Vec<Arc<LineageRecord>>,
}

fn ptr<T>(value: &Arc<T>) -> *const T {
    Arc::as_ptr(value)
}

impl DocumentChange {
    pub fn is_empty(&self) -> bool {
        self.segment_blocks.is_empty()
            && self.chunks_before.is_empty()
            && self.chunks_after.is_empty()
            && self.lineage_added.is_empty()
    }

    /// 変更後のSegment ID（未確定編集の対象範囲判定に使う）。
    pub fn segments_after(&self) -> impl Iterator<Item = SegmentId> + '_ {
        self.segment_blocks
            .iter()
            .flat_map(|b| b.after.iter().map(|s| s.id()))
    }

    /// 変更前のSegment ID。
    pub fn segments_before(&self) -> impl Iterator<Item = SegmentId> + '_ {
        self.segment_blocks
            .iter()
            .flat_map(|b| b.before.iter().map(|s| s.id()))
    }

    /// 2つの文書の差分を求める。
    ///
    /// `after` は `before` に編集操作を適用したもので、変更されていないSegment・系譜は
    /// 同じ `Arc` を共有していること。
    ///
    /// # Panics
    /// 変更されていないSegmentの順序が入れ替わっている、または系譜が追記でない場合（呼び出し側の誤り）。
    pub fn compute(before: &TranscriptDocument, after: &TranscriptDocument) -> Self {
        let (b, a) = (before.segments(), after.segments());
        let in_before: HashSet<*const Segment> = b.iter().map(ptr).collect();
        let in_after: HashSet<*const Segment> = a.iter().map(ptr).collect();

        let mut blocks = Vec::new();
        let mut anchor = None;
        let (mut i, mut j) = (0, 0);
        while i < b.len() || j < a.len() {
            let removed_from = i;
            while i < b.len() && !in_after.contains(&ptr(&b[i])) {
                i += 1;
            }
            let added_from = j;
            while j < a.len() && !in_before.contains(&ptr(&a[j])) {
                j += 1;
            }
            if i > removed_from || j > added_from {
                blocks.push(SegmentBlockChange {
                    anchor,
                    before: b[removed_from..i].to_vec(),
                    after: a[added_from..j].to_vec(),
                });
            }
            if i < b.len() && j < a.len() {
                assert!(
                    Arc::ptr_eq(&b[i], &a[j]),
                    "Segmentの順序が入れ替わる変更は差分として表現できません。"
                );
                anchor = Some(b[i].id());
                i += 1;
                j += 1;
            }
        }

        let (lb, la) = (before.lineage(), after.lineage());
        assert!(
            la.len() >= lb.len() && lb.iter().zip(la).all(|(x, y)| Arc::ptr_eq(x, y)),
            "系譜は追記のみ可能です。"
        );

        Self {
            segment_blocks: blocks,
            chunks_before: before
                .chunks()
                .iter()
                .filter(|c| !after.chunks().contains(c))
                .copied()
                .collect(),
            chunks_after: after
                .chunks()
                .iter()
                .filter(|c| !before.chunks().contains(c))
                .copied()
                .collect(),
            lineage_added: la[lb.len()..].to_vec(),
        }
    }

    /// 変更を現在の文書へ適用する（Redo・未確定編集の確定）。
    pub fn apply_to(&self, current: &TranscriptDocument) -> DomainResult<TranscriptDocument> {
        self.apply(current, true)
    }

    /// 変更を取り消す（Undo）。
    pub fn revert_from(&self, current: &TranscriptDocument) -> DomainResult<TranscriptDocument> {
        self.apply(current, false)
    }

    /// 変更範囲が現在の文書で想定どおりの状態であることを検証してから置き換える。
    /// 一致しない場合（他の操作で対象が変化した等）は何も適用せず失敗を返す（16.29.4）。
    fn apply(
        &self,
        current: &TranscriptDocument,
        forward: bool,
    ) -> DomainResult<TranscriptDocument> {
        let mut segments = current.segments().to_vec();
        for block in &self.segment_blocks {
            let (expected, replacement) = if forward {
                (&block.before, &block.after)
            } else {
                (&block.after, &block.before)
            };
            let start = match block.anchor {
                Some(anchor) => match segments.iter().position(|s| s.id() == anchor) {
                    Some(i) => i + 1,
                    None => {
                        return conflict(format!(
                            "位置決めに使うSegmentが見つかりません: {anchor}"
                        ));
                    }
                },
                None => 0,
            };
            let Some(actual) = segments.get(start..start + expected.len()) else {
                return conflict("変更対象のSegmentが見つかりません。");
            };
            if let Some((_, e)) = actual
                .iter()
                .zip(expected)
                .find(|(x, e)| !Arc::ptr_eq(x, e))
            {
                return conflict(format!(
                    "変更対象のSegmentが別の操作で変更されています: {}",
                    e.id()
                ));
            }
            segments.splice(start..start + expected.len(), replacement.iter().cloned());
        }

        let (chunks_expected, chunks_replacement) = if forward {
            (&self.chunks_before, &self.chunks_after)
        } else {
            (&self.chunks_after, &self.chunks_before)
        };
        if chunks_expected
            .iter()
            .any(|c| !current.chunks().contains(c))
        {
            return conflict("変更対象のChunkが別の操作で変更されています。");
        }
        let mut chunks: Vec<Chunk> = current
            .chunks()
            .iter()
            .filter(|c| !chunks_expected.contains(c))
            .copied()
            .collect();
        chunks.extend_from_slice(chunks_replacement);

        let lineage = if forward {
            let mut lineage = current.lineage().to_vec();
            lineage.extend(self.lineage_added.iter().cloned());
            lineage
        } else {
            let removing: HashSet<*const LineageRecord> =
                self.lineage_added.iter().map(ptr).collect();
            current
                .lineage()
                .iter()
                .filter(|l| !removing.contains(&ptr(l)))
                .cloned()
                .collect()
        };

        current.with_parts(chunks, segments, lineage).or_else(|e| {
            conflict(format!(
                "適用後の文書が不変条件を満たしません: {}",
                e.message
            ))
        })
    }
}

fn conflict<T>(message: impl Into<String>) -> DomainResult<T> {
    Err(DomainError::new(ErrorKind::StaleRevision, message))
}
