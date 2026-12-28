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
    /// Undo/Redo保持分の概算メモリ量。共有Arcの中身も履歴が保持する分として数える。
    /// アロケータ管理領域などは含まないため、厳密なRSS値ではない。
    pub fn estimated_heap_bytes(&self) -> usize {
        use std::mem::{size_of, size_of_val};

        let mut bytes = size_of_val(self)
            .saturating_add(self.segment_blocks.capacity() * size_of::<SegmentBlockChange>())
            .saturating_add(self.chunks_before.capacity() * size_of::<Chunk>())
            .saturating_add(self.chunks_after.capacity() * size_of::<Chunk>())
            .saturating_add(self.lineage_added.capacity() * size_of::<Arc<LineageRecord>>());

        for block in &self.segment_blocks {
            bytes = bytes
                .saturating_add(block.before.capacity() * size_of::<Arc<Segment>>())
                .saturating_add(block.after.capacity() * size_of::<Arc<Segment>>());
            for segment in block.before.iter().chain(&block.after) {
                bytes = bytes.saturating_add(size_of_val(segment.as_ref()));
                bytes = bytes.saturating_add(segment.text().len());
                for character in segment.chars() {
                    bytes = bytes.saturating_add(size_of_val(character));
                    bytes = bytes.saturating_add(character.text.capacity());
                }
            }
        }
        for record in &self.lineage_added {
            bytes = bytes
                .saturating_add(size_of_val(record.as_ref()))
                .saturating_add(record.source_ids.capacity() * size_of::<domain::Id16>())
                .saturating_add(record.result_ids.capacity() * size_of::<domain::Id16>());
        }
        bytes
    }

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

    /// 変更後の発話 `old`（同じ `Arc`）を `new` に差し替える。無ければ `false`。
    pub(crate) fn replace_after(&mut self, old: &Arc<Segment>, new: &Arc<Segment>) -> bool {
        let found = self
            .segment_blocks
            .iter_mut()
            .flat_map(|b| &mut b.after)
            .find(|s| Arc::ptr_eq(s, old));
        let Some(found) = found else { return false };
        *found = Arc::clone(new);
        true
    }

    /// 変更前の発話 `old`（同じ `Arc`）を `new` に差し替える。無ければ `false`。
    pub(crate) fn replace_before(&mut self, old: &Arc<Segment>, new: &Arc<Segment>) -> bool {
        let found = self
            .segment_blocks
            .iter_mut()
            .flat_map(|b| &mut b.before)
            .find(|s| Arc::ptr_eq(s, old));
        let Some(found) = found else { return false };
        *found = Arc::clone(new);
        true
    }

    /// 2つの文書の差分を求める。
    ///
    /// `after` は `before` に編集操作を適用したもので、変更されていないSegment・系譜は
    /// 同じ `Arc` を共有していること。
    ///
    /// # Panics
    /// 変更されていないSegmentの順序が入れ替わっている、または系譜が追記でない場合（呼び出し側の誤り）。
    pub fn compute(before: &TranscriptDocument, after: &TranscriptDocument) -> Self {
        let (all_before, all_after) = (before.segments(), after.segments());
        // 先頭と末尾の共有された発話（同じ `Arc`）は、集合を作らずに並びのまま外す（GPT-REV-005）。
        // 1 つの文書の中で同じ発話が 2 度現れることはないので、結果は全体を比べたときと同じ。
        let prefix = all_before
            .iter()
            .zip(all_after)
            .take_while(|(b, a)| Arc::ptr_eq(b, a))
            .count();
        let suffix = all_before[prefix..]
            .iter()
            .rev()
            .zip(all_after[prefix..].iter().rev())
            .take_while(|(b, a)| Arc::ptr_eq(b, a))
            .count();
        let b = &all_before[prefix..all_before.len() - suffix];
        let a = &all_after[prefix..all_after.len() - suffix];
        let in_before: HashSet<*const Segment> = b.iter().map(ptr).collect();
        let in_after: HashSet<*const Segment> = a.iter().map(ptr).collect();

        let mut blocks = Vec::new();
        let mut anchor = prefix.checked_sub(1).map(|i| all_before[i].id());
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
                    "発話の順序が入れ替わる変更は差分として表現できません。"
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

        let (chunks_before, chunks_after) = chunk_difference(before.chunks(), after.chunks());
        Self {
            segment_blocks: blocks,
            chunks_before,
            chunks_after,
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
        let segments = match self.splice_in_order(current.segments(), forward) {
            Some(result) => result?,
            None => self.splice_by_search(current.segments(), forward)?,
        };
        self.finish_apply(current, segments, forward)
    }

    /// 変更の範囲を文書の先頭から 1 回の走査で置き換える（GPT-REV-006）。範囲は文書の順に並び、
    /// 位置決めの発話は変わらない発話なので、前から順に探せば見つかる。見つからない
    /// （範囲が文書の順に並んでいない）ときは `None` を返し、呼び出し側は 1 つずつ探す方法に戻る。
    fn splice_in_order(
        &self,
        current: &[Arc<Segment>],
        forward: bool,
    ) -> Option<DomainResult<Vec<Arc<Segment>>>> {
        let mut out = Vec::with_capacity(current.len());
        let mut pos = 0;
        for (n, block) in self.segment_blocks.iter().enumerate() {
            let (expected, replacement) = if forward {
                (&block.before, &block.after)
            } else {
                (&block.after, &block.before)
            };
            let start = match block.anchor {
                Some(anchor) => pos + current[pos..].iter().position(|s| s.id() == anchor)? + 1,
                None if n == 0 => 0,
                None => return None,
            };
            let start = block_start(current, expected, start, start);
            let Some(actual) = current.get(start..start + expected.len()) else {
                return Some(conflict("変更対象の発話が見つかりません。"));
            };
            if let Some((_, e)) = actual
                .iter()
                .zip(expected)
                .find(|(x, e)| !Arc::ptr_eq(x, e))
            {
                return Some(conflict(format!(
                    "変更対象の発話が別の操作で変更されています: {}",
                    e.id()
                )));
            }
            out.extend_from_slice(&current[pos..start]);
            out.extend(replacement.iter().cloned());
            pos = start + expected.len();
        }
        out.extend_from_slice(&current[pos..]);
        Some(Ok(out))
    }

    /// 範囲ごとに位置決めの発話を文書全体から探して置き換える（順に並ばない変更の場合）。
    fn splice_by_search(
        &self,
        current: &[Arc<Segment>],
        forward: bool,
    ) -> DomainResult<Vec<Arc<Segment>>> {
        let mut segments = current.to_vec();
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
                        return conflict(format!("位置決めに使う発話が見つかりません: {anchor}"));
                    }
                },
                None => 0,
            };
            let start = block_start(&segments, expected, start, 0);
            let Some(actual) = segments.get(start..start + expected.len()) else {
                return conflict("変更対象の発話が見つかりません。");
            };
            if let Some((_, e)) = actual
                .iter()
                .zip(expected)
                .find(|(x, e)| !Arc::ptr_eq(x, e))
            {
                return conflict(format!(
                    "変更対象の発話が別の操作で変更されています: {}",
                    e.id()
                ));
            }
            segments.splice(start..start + expected.len(), replacement.iter().cloned());
        }
        Ok(segments)
    }

    fn finish_apply(
        &self,
        current: &TranscriptDocument,
        segments: Vec<Arc<Segment>>,
        forward: bool,
    ) -> DomainResult<TranscriptDocument> {
        let (chunks_expected, chunks_replacement) = if forward {
            (&self.chunks_before, &self.chunks_after)
        } else {
            (&self.chunks_after, &self.chunks_before)
        };
        let present: HashSet<&Chunk> = current.chunks().iter().collect();
        if chunks_expected.iter().any(|c| !present.contains(c)) {
            return conflict("変更対象のチャンクが別の操作で変更されています。");
        }
        let expected: HashSet<&Chunk> = chunks_expected.iter().collect();
        let mut chunks: Vec<Chunk> = current
            .chunks()
            .iter()
            .filter(|c| !expected.contains(c))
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

/// 置き換える範囲の先頭。普段は位置決めの発話の直後（`start`）。同時発話の Final は開始時刻の順に
/// 間へ入るので、そこに無ければ `from` より後ろで対象そのもの（同じ `Arc`）を探す。
fn block_start(
    current: &[Arc<Segment>],
    expected: &[Arc<Segment>],
    start: usize,
    from: usize,
) -> usize {
    let Some(first) = expected.first() else {
        return start;
    };
    if current.get(start).is_some_and(|s| Arc::ptr_eq(s, first)) {
        return start;
    }
    current
        .iter()
        .skip(from)
        .position(|s| Arc::ptr_eq(s, first))
        .map_or(start, |at| at + from)
}

fn conflict<T>(message: impl Into<String>) -> DomainResult<T> {
    Err(DomainError::new(ErrorKind::StaleRevision, message))
}

/// 2 つの Chunk 列の差（`before` にだけある・`after` にだけある）。それぞれ元の並び順のまま。
/// 集合で引くので O(C)（GPT-CHANGE-001。以前は `Vec::contains` で O(C²)）。
fn chunk_difference(before: &[Chunk], after: &[Chunk]) -> (Vec<Chunk>, Vec<Chunk>) {
    let in_before: HashSet<&Chunk> = before.iter().collect();
    let in_after: HashSet<&Chunk> = after.iter().collect();
    (
        before
            .iter()
            .filter(|c| !in_after.contains(c))
            .copied()
            .collect(),
        after
            .iter()
            .filter(|c| !in_before.contains(c))
            .copied()
            .collect(),
    )
}

#[cfg(test)]
mod chunk_difference_tests {
    use super::*;
    use domain::testing::chunk;

    /// 以前の `Vec::contains` による求め方と同じ結果（順序も）になる。
    #[test]
    fn matches_the_quadratic_definition() {
        let old = |x: &[Chunk], y: &[Chunk]| -> Vec<Chunk> {
            x.iter().filter(|c| !y.contains(c)).copied().collect()
        };
        let cases: Vec<(Vec<Chunk>, Vec<Chunk>)> = vec![
            (vec![], vec![]),
            (vec![chunk(1, 0, 10)], vec![]),
            (vec![], vec![chunk(1, 0, 10)]),
            // 分割: 1 → 2・3
            (
                vec![chunk(1, 0, 20), chunk(4, 20, 30)],
                vec![chunk(2, 0, 10), chunk(3, 10, 20), chunk(4, 20, 30)],
            ),
            // 同じ ID で範囲だけ変わった（境界移動）
            (
                vec![chunk(1, 0, 10), chunk(2, 10, 20)],
                vec![chunk(1, 0, 12), chunk(2, 12, 20)],
            ),
            // 並びの入れ替え・重複
            (
                vec![chunk(1, 0, 10), chunk(2, 10, 20)],
                vec![chunk(2, 10, 20), chunk(1, 0, 10), chunk(1, 0, 10)],
            ),
        ];
        for (before, after) in &cases {
            let (removed, added) = chunk_difference(before, after);
            assert_eq!(removed, old(before, after));
            assert_eq!(added, old(after, before));
        }
        let many_before: Vec<Chunk> = (0..5_000)
            .map(|n| chunk(n + 1, u64::from(n) * 10, u64::from(n) * 10 + 10))
            .collect();
        let mut many_after = many_before.clone();
        many_after[2_500] = chunk(9_999, 25_000, 25_010);
        let (removed, added) = chunk_difference(&many_before, &many_after);
        assert_eq!(removed, vec![many_before[2_500]]);
        assert_eq!(added, vec![many_after[2_500]]);
    }
}

#[cfg(test)]
mod splice_tests {
    use super::*;
    use domain::testing::{chunk, doc, seg};

    /// 試験用の簡単な疑似乱数（依存を足さない）。
    struct Lcg(u64);

    impl Lcg {
        fn next(&mut self, below: u64) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (self.0 >> 33) % below
        }
    }

    /// GPT-REV-006: 1 回の走査で置き換えた結果が、範囲ごとに探して置き換えた結果と同じで、
    /// 適用・取り消しが元の文書に戻る。散らばった書き換え・削除・挿入を混ぜる。
    #[test]
    fn in_order_splice_matches_search_and_round_trips() {
        const SLOTS: u32 = 60;
        let mut rng = Lcg(7);
        let originals: Vec<Arc<Segment>> = (0..SLOTS)
            .map(|n| seg(n + 1, u64::from(n) * 10, u64::from(n) * 10 + 10, "元", None))
            .collect();
        for _ in 0..300 {
            let before: Vec<Arc<Segment>> = originals
                .iter()
                .filter(|_| rng.next(4) != 0)
                .cloned()
                .collect();
            // 後: 前にある発話を残す・消す・書き換える、前に無い発話を足す。
            let after: Vec<Arc<Segment>> = originals
                .iter()
                .enumerate()
                .filter_map(|(n, original)| {
                    let present = before.iter().any(|s| Arc::ptr_eq(s, original));
                    let n = u32::try_from(n).unwrap();
                    match (present, rng.next(6)) {
                        (true, 0) => None,
                        (true, 1) => Some(seg(
                            n + 1,
                            u64::from(n) * 10,
                            u64::from(n) * 10 + 10,
                            "改",
                            None,
                        )),
                        (true, _) | (false, 0) => Some(Arc::clone(original)),
                        (false, _) => None,
                    }
                })
                .collect();
            let chunks = vec![chunk(1, 0, u64::from(SLOTS) * 10)];
            let (b, a) = (doc(chunks.clone(), before), doc(chunks, after));
            let change = DocumentChange::compute(&b, &a);
            for (forward, from, to) in [(true, &b, &a), (false, &a, &b)] {
                let fast = change
                    .splice_in_order(from.segments(), forward)
                    .expect("順に並んだ変更")
                    .unwrap();
                let slow = change.splice_by_search(from.segments(), forward).unwrap();
                assert!(fast.iter().zip(&slow).all(|(x, y)| Arc::ptr_eq(x, y)));
                assert_eq!(fast.len(), slow.len());
                assert!(
                    fast.len() == to.segments().len()
                        && fast
                            .iter()
                            .zip(to.segments())
                            .all(|(x, y)| Arc::ptr_eq(x, y))
                );
            }
            assert!(change.apply_to(&b).is_ok());
            assert!(change.revert_from(&a).is_ok());
        }
    }
}
