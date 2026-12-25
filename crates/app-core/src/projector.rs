//! 画面向けの射影を、前の版から変わった発話・Chunk だけ作り直して求める。
//!
//! 文書の版はどれも `Arc<Segment>` を共有するので、同じ `Arc` の発話は中身も同じ。前の版の射影を
//! 発話ごとに持っておき、同じなら使い回す。1 件の変更で全体の文字列を写し直さないので、長い文書でも
//! 認識の反映・編集の重さが文書の長さにほとんど依らなくなる。
//!
//! 発話の射影は、発話そのもののほかに 2 つのものから決まる。
//! - 時間範囲が交差する Chunk。変わった Chunk の時間範囲（`chunk_window`）に触れる発話は作り直す。
//! - 認識の印・提案・再認識のロック（[`Overlay`]）。毎回求め、変わったときだけ作り直す。
//!
//! 結果は [`projection::document_view`] で全体を作ったときと同じ。デバッグビルドでは毎回比べる。

use std::ops::Range;
use std::sync::Arc;

use contract::{AutoReplaced, ChunkView, SegmentView, SuggestionView};
use domain::{Chunk, SampleRange, Segment, TranscriptDocument};

use crate::projection;

/// 発話の射影に重ねる、文書に無い表示。
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Overlay {
    pub locked: bool,
    pub auto_replaced: Option<AutoReplaced>,
    pub suggestions: Vec<SuggestionView>,
}

impl Overlay {
    fn is_shown_in(&self, view: &SegmentView) -> bool {
        view.locked == self.locked
            && view.auto_replaced == self.auto_replaced
            && view.suggestions == self.suggestions
    }

    fn apply(self, view: &mut SegmentView) {
        view.locked = self.locked;
        view.auto_replaced = self.auto_replaced;
        view.suggestions = self.suggestions;
    }
}

/// 前の版の発話 1 つと、その射影。
#[derive(Debug)]
struct Row {
    segment: Arc<Segment>,
    view: Arc<SegmentView>,
}

/// 前の版の射影。
#[derive(Debug, Default)]
pub(crate) struct Projector {
    rows: Vec<Row>,
    chunks: Vec<Chunk>,
    chunk_views: Vec<Arc<ChunkView>>,
}

/// 並びの共通の先頭・末尾を除いた、変わった部分（前の版・新しい版それぞれの範囲）。
fn changed_part(
    before: usize,
    after: usize,
    same: impl Fn(usize, usize) -> bool,
) -> (Range<usize>, Range<usize>) {
    let shorter = before.min(after);
    let prefix = (0..shorter).take_while(|&i| same(i, i)).count();
    let suffix = (1..=shorter - prefix)
        .take_while(|&i| same(before - i, after - i))
        .count();
    (prefix..before - suffix, prefix..after - suffix)
}

/// 範囲すべてを含む最小の範囲。
fn hull(ranges: impl Iterator<Item = SampleRange>) -> Option<SampleRange> {
    ranges.reduce(|a, b| a.hull(&b))
}

impl Projector {
    /// 新しい版の Chunk と発話の射影（時間順の Chunk・本文順の発話）。
    pub(crate) fn project(
        &mut self,
        document: &TranscriptDocument,
        overlay: impl Fn(&Segment) -> Overlay,
    ) -> (Vec<Arc<ChunkView>>, Vec<Arc<SegmentView>>) {
        let (segments, chunks) = (document.segments(), document.chunks());
        let (old_segments, new_segments) =
            changed_part(self.rows.len(), segments.len(), |old, new| {
                Arc::ptr_eq(&self.rows[old].segment, &segments[new])
            });
        let (old_chunks, new_chunks) = changed_part(self.chunks.len(), chunks.len(), |old, new| {
            self.chunks[old] == chunks[new]
        });
        // 変わった Chunk の時間範囲。ここに触れない発話は、交差する Chunk も前と同じ。
        let chunk_window = hull(
            self.chunks[old_chunks.clone()]
                .iter()
                .chain(&chunks[new_chunks.clone()])
                .map(|chunk| chunk.range),
        );
        // 変わった発話の時間範囲。ここに触れない Chunk は、状態も代表話者も前と同じ。
        let segment_window = hull(
            self.rows[old_segments.clone()]
                .iter()
                .map(|row| &row.segment)
                .chain(&segments[new_segments.clone()])
                .map(|segment| segment.range()),
        );

        self.chunk_views.splice(
            old_chunks,
            projection::chunk_views(document, new_chunks.clone())
                .into_iter()
                .map(Arc::new),
        );
        if let Some(window) = segment_window {
            let first = chunks.partition_point(|c| c.range.end() <= window.start());
            let last = chunks.partition_point(|c| c.range.start() < window.end());
            // 上で作ったばかりの範囲は除く。
            for part in [
                first..last.min(new_chunks.start),
                first.max(new_chunks.end)..last,
            ] {
                if part.is_empty() {
                    continue;
                }
                for (index, view) in part
                    .clone()
                    .zip(projection::chunk_views(document, part.clone()))
                {
                    if *self.chunk_views[index] != view {
                        self.chunk_views[index] = Arc::new(view);
                    }
                }
            }
        }
        self.chunks.clear();
        self.chunks.extend_from_slice(chunks);

        let fresh = new_segments.clone();
        self.rows.splice(
            old_segments,
            segments[new_segments].iter().map(|segment| Row {
                segment: Arc::clone(segment),
                view: Arc::new(projection::segment_view(document, segment)),
            }),
        );
        for (index, row) in self.rows.iter_mut().enumerate() {
            if !fresh.contains(&index)
                && chunk_window.is_some_and(|w| w.intersects(&row.segment.range()))
            {
                let chunk_ids = projection::chunk_ids(document, &row.segment);
                if row.view.chunk_ids != chunk_ids {
                    Arc::make_mut(&mut row.view).chunk_ids = chunk_ids;
                }
            }
            let overlay = overlay(&row.segment);
            if !overlay.is_shown_in(&row.view) {
                overlay.apply(Arc::make_mut(&mut row.view));
            }
        }
        (
            self.chunk_views.clone(),
            self.rows.iter().map(|row| Arc::clone(&row.view)).collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use domain::testing::{aligned, chunk, doc, sp};
    use rand::{Rng, SeedableRng, rngs::StdRng};

    use super::*;

    fn overlay_of(segment: &Segment, marked: Option<domain::SegmentId>) -> Overlay {
        Overlay {
            locked: marked == Some(segment.id()),
            ..Overlay::default()
        }
    }

    /// 発話と Chunk の追加・差し替え・削除・区切り直し・話者の変更・印の付け外しを混ぜても、
    /// 毎回、全体を作り直したものと同じになる。同時発話のように時間順でない並びも含む。
    #[test]
    fn incremental_projection_matches_the_full_projection() {
        let mut rng = StdRng::seed_from_u64(0x5eed);
        for _ in 0..40 {
            let mut projector = Projector::default();
            let mut next = 1;
            let mut fresh = || {
                next += 1;
                next
            };
            // 各 Chunk は 100 刻みの枠の中。発話は枠の中か、隣の枠へまたがる。
            let mut chunks: Vec<_> = (0..12)
                .map(|n| chunk(fresh(), n * 100, n * 100 + 100))
                .collect();
            let mut segments = Vec::new();
            for _ in 0..40 {
                match rng.random_range(0..6) {
                    0 | 1 => {
                        let start = rng.random_range(0..1100);
                        let speaker = [None, Some(sp('a')), Some(sp('b'))][rng.random_range(0..3)];
                        let made = aligned(
                            fresh(),
                            start,
                            start + rng.random_range(10..90),
                            "本文",
                            speaker,
                        );
                        segments.insert(rng.random_range(0..=segments.len()), made);
                    }
                    2 if !segments.is_empty() => {
                        segments.remove(rng.random_range(0..segments.len()));
                    }
                    3 if !segments.is_empty() => {
                        let at = rng.random_range(0..segments.len());
                        let range = segments[at].range();
                        segments[at] = aligned(
                            fresh(),
                            range.start().0,
                            range.end().0,
                            "差し替え",
                            Some(sp('c')),
                        );
                    }
                    4 => {
                        // Chunk を別の ID にする（境界は同じ）。
                        let at = rng.random_range(0..chunks.len());
                        let range = chunks[at].range;
                        chunks[at] = chunk(fresh(), range.start().0, range.end().0);
                    }
                    5 => {
                        // 隣り合う Chunk の境界を動かす。
                        let at = rng.random_range(0..chunks.len() - 1);
                        let to = (at as u64 + 1) * 100 + rng.random_range(0..40);
                        let (a, b) = (chunks[at].range, chunks[at + 1].range);
                        chunks[at] = chunk(fresh(), a.start().0, to);
                        chunks[at + 1] = chunk(fresh(), to, b.end().0);
                    }
                    _ => {}
                }
                let document = doc(chunks.clone(), segments.clone());
                // 文書の版は `Arc` を共有する。
                segments = document.segments().to_vec();
                let marked = segments
                    .get(rng.random_range(0..=segments.len()))
                    .map(|s: &Arc<Segment>| s.id());
                let (chunk_views, segment_views) =
                    projector.project(&document, |segment| overlay_of(segment, marked));
                let mut full = projection::document_view(&document, 1, &[]);
                for (view, segment) in full.segments.iter_mut().zip(document.segments()) {
                    overlay_of(segment, marked).apply(Arc::make_mut(view));
                }
                assert_eq!(chunk_views, full.chunks);
                assert_eq!(segment_views, full.segments);
            }
        }
    }
}
