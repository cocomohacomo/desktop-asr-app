//! ドメインの文書 → 画面向けの表示用射影（契約 §4.2）と、その差分（`DocumentPatch`）。

use std::collections::{HashMap, HashSet};

use contract::{
    ChunkState, ChunkView, DocumentPatch, DocumentView, Id16, RepresentativeSpeakerView, SamplePos,
    SegmentBlockPatch, SegmentView, SpeakerSpanView, SpeakerView, TimePrecisionView,
};
use domain::{
    Chunk, RepresentativeSpeaker, SamplePosition, Segment, TimePrecision, TranscriptDocument,
};

/// サンプル位置を契約の値へ変換する。
///
/// # Panics
/// JavaScript の `number` で表せない位置（2^53 以上）。実在する音声では起きない。
pub fn sample_pos(position: SamplePosition) -> SamplePos {
    assert!(
        position.0 <= SamplePos::MAX_SAFE,
        "サンプル位置が契約の上限を超えています: {}",
        position.0
    );
    SamplePos(position.0)
}

fn id(value: impl std::fmt::Display) -> Id16 {
    Id16(value.to_string())
}

fn offset(value: usize) -> u32 {
    u32::try_from(value).expect("1つの発話の書記素数は u32 に収まる")
}

/// 文書全体の射影。
pub fn document_view(
    document: &TranscriptDocument,
    revision: u64,
    speakers: &[SpeakerView],
) -> DocumentView {
    DocumentView {
        doc_revision: revision,
        audio: None,
        chunks: chunk_views(document),
        segments: document
            .segments()
            .iter()
            .map(|s| segment_view(document, s))
            .collect(),
        speakers: speakers.to_vec(),
        locks: Vec::new(),
    }
}

/// Chunk の射影。Segment は一度だけ走査する（GPT-PERF-002A, [`TranscriptDocument::chunk_summaries`]）。
pub fn chunk_views(document: &TranscriptDocument) -> Vec<ChunkView> {
    document
        .chunks()
        .iter()
        .zip(document.chunk_summaries())
        .map(|(c, summary)| ChunkView {
            id: id(c.id),
            start: sample_pos(c.range.start()),
            end: sample_pos(c.range.end()),
            // 認識状態はASR連携（P3）で持つ。それまでは本文の有無から決める。
            state: if summary.has_segments {
                ChunkState::Recognized
            } else {
                ChunkState::Unrecognized
            },
            representative_speaker: match summary.representative_speaker {
                RepresentativeSpeaker::Uniform(sp) => {
                    RepresentativeSpeakerView::Single { id: id(sp) }
                }
                RepresentativeSpeaker::Mixed(sps) => RepresentativeSpeakerView::Mixed {
                    ids: sps.into_iter().map(id).collect(),
                },
                RepresentativeSpeaker::Unknown => RepresentativeSpeakerView::Unknown,
            },
        })
        .collect()
}

/// 時間範囲が交差するChunk。Chunkは開始位置順で互いに重ならないため二分探索で求める。
fn intersecting_chunks<'a>(chunks: &'a [Chunk], segment: &Segment) -> &'a [Chunk] {
    let range = segment.range();
    let first = chunks.partition_point(|c| c.range.end() <= range.start());
    let last = chunks.partition_point(|c| c.range.start() < range.end());
    &chunks[first..last.max(first)]
}

pub fn segment_view(document: &TranscriptDocument, segment: &Segment) -> SegmentView {
    SegmentView {
        id: id(segment.id()),
        text: segment.text().to_owned(),
        start: sample_pos(segment.range().start()),
        end: sample_pos(segment.range().end()),
        time_precision: match segment.precision() {
            TimePrecision::Segment => TimePrecisionView::Segment,
            TimePrecision::ChunkFallback => TimePrecisionView::Chunk,
        },
        chunk_ids: intersecting_chunks(document.chunks(), segment)
            .iter()
            .map(|c| id(c.id))
            .collect(),
        speaker_spans: segment
            .speaker_spans()
            .into_iter()
            .map(|s| SpeakerSpanView {
                from: offset(s.start),
                to: offset(s.end()),
                speaker_id: s.speaker.map(id),
            })
            .collect(),
        language: segment.language().map(str::to_owned),
        edit_protected: segment.is_edited(),
        locked: false,
        auto_replaced: None,
        suggestions: Vec::new(),
        reviewed: segment.marks().reviewed,
        heading: segment.marks().heading.clone(),
        note: segment.marks().note.clone(),
    }
}

/// 2つの射影の差分。`before` と `after` で変わっていないSegmentは順序が保たれていること
/// （文書操作は順序を入れ替えない）。入れ替わっている場合は `None`（全体を送り直す）。
pub fn diff(before: &DocumentView, after: &DocumentView) -> Option<DocumentPatch> {
    let (all_before, all_after) = (&before.segments, &after.segments);
    // 先頭と末尾の変わっていない発話は、ハッシュを作らずに並びのまま比べて外す（GPT-REV-005）。
    // 1 回の操作で変わるのは文書の一部なので、残りの比較は変わった辺りだけになる。
    // 1 つの射影の中で発話の ID は重ならないので、外した発話が残りと対応することはなく、
    // 結果は全体を比べたときと同じ。
    let prefix = all_before
        .iter()
        .zip(all_after.iter())
        .take_while(|(b, a)| b == a)
        .count();
    let suffix = all_before[prefix..]
        .iter()
        .rev()
        .zip(all_after[prefix..].iter().rev())
        .take_while(|(b, a)| b == a)
        .count();
    let b = &all_before[prefix..all_before.len() - suffix];
    let a = &all_after[prefix..all_after.len() - suffix];

    let after_by_id: HashMap<&Id16, &SegmentView> = a.iter().map(|s| (&s.id, s)).collect();
    let unchanged: HashSet<&Id16> = b
        .iter()
        .filter(|s| after_by_id.get(&s.id).is_some_and(|a| *a == *s))
        .map(|s| &s.id)
        .collect();

    let mut blocks = Vec::new();
    let mut anchor: Option<Id16> = prefix.checked_sub(1).map(|i| all_before[i].id.clone());
    let (mut i, mut j) = (0, 0);
    while i < b.len() || j < a.len() {
        let (removed_from, added_from) = (i, j);
        while i < b.len() && !unchanged.contains(&b[i].id) {
            i += 1;
        }
        while j < a.len() && !unchanged.contains(&a[j].id) {
            j += 1;
        }
        if i > removed_from || j > added_from {
            blocks.push(SegmentBlockPatch {
                after_id: anchor.clone(),
                remove_ids: b[removed_from..i].iter().map(|s| s.id.clone()).collect(),
                insert: a[added_from..j].to_vec(),
            });
        }
        if i < b.len() && j < a.len() {
            if b[i].id != a[j].id {
                return None;
            }
            anchor = Some(b[i].id.clone());
            i += 1;
            j += 1;
        }
    }

    Some(DocumentPatch {
        base_revision: before.doc_revision,
        doc_revision: after.doc_revision,
        segment_blocks: blocks,
        chunks: (before.chunks != after.chunks).then(|| after.chunks.clone()),
        speakers: (before.speakers != after.speakers).then(|| after.speakers.clone()),
    })
}

/// `diff` の結果を射影へ適用する（UI側の適用手順の参照実装。テストで往復を確かめる）。
pub fn apply_patch(view: &DocumentView, patch: &DocumentPatch) -> Option<DocumentView> {
    if view.doc_revision != patch.base_revision {
        return None;
    }
    let mut segments = view.segments.clone();
    for block in &patch.segment_blocks {
        let start = match &block.after_id {
            Some(anchor) => segments.iter().position(|s| &s.id == anchor)? + 1,
            None => 0,
        };
        let end = start + block.remove_ids.len();
        if end > segments.len()
            || segments[start..end]
                .iter()
                .zip(&block.remove_ids)
                .any(|(s, r)| &s.id != r)
        {
            return None;
        }
        segments.splice(start..end, block.insert.iter().cloned());
    }
    Some(DocumentView {
        doc_revision: patch.doc_revision,
        segments,
        chunks: patch.chunks.clone().unwrap_or_else(|| view.chunks.clone()),
        speakers: patch
            .speakers
            .clone()
            .unwrap_or_else(|| view.speakers.clone()),
        ..view.clone()
    })
}

#[cfg(test)]
mod diff_tests {
    use super::*;
    use rand::{Rng, SeedableRng, rngs::StdRng};

    /// 先頭・末尾を外す前の `diff`（GPT-REV-005 の前の実装）。結果が変わらないことの基準。
    fn diff_reference(before: &DocumentView, after: &DocumentView) -> Option<DocumentPatch> {
        let after_by_id: HashMap<&Id16, &SegmentView> =
            after.segments.iter().map(|s| (&s.id, s)).collect();
        let unchanged: HashSet<&Id16> = before
            .segments
            .iter()
            .filter(|s| after_by_id.get(&s.id).is_some_and(|a| *a == *s))
            .map(|s| &s.id)
            .collect();
        let (b, a) = (&before.segments, &after.segments);
        let mut blocks = Vec::new();
        let mut anchor: Option<Id16> = None;
        let (mut i, mut j) = (0, 0);
        while i < b.len() || j < a.len() {
            let (removed_from, added_from) = (i, j);
            while i < b.len() && !unchanged.contains(&b[i].id) {
                i += 1;
            }
            while j < a.len() && !unchanged.contains(&a[j].id) {
                j += 1;
            }
            if i > removed_from || j > added_from {
                blocks.push(SegmentBlockPatch {
                    after_id: anchor.clone(),
                    remove_ids: b[removed_from..i].iter().map(|s| s.id.clone()).collect(),
                    insert: a[added_from..j].to_vec(),
                });
            }
            if i < b.len() && j < a.len() {
                if b[i].id != a[j].id {
                    return None;
                }
                anchor = Some(b[i].id.clone());
                i += 1;
                j += 1;
            }
        }
        Some(DocumentPatch {
            base_revision: before.doc_revision,
            doc_revision: after.doc_revision,
            segment_blocks: blocks,
            chunks: (before.chunks != after.chunks).then(|| after.chunks.clone()),
            speakers: (before.speakers != after.speakers).then(|| after.speakers.clone()),
        })
    }

    fn segment(id: u32, text: &str) -> SegmentView {
        SegmentView {
            id: Id16(format!("s{id:015}")),
            text: text.into(),
            start: SamplePos(u64::from(id) * 10),
            end: SamplePos(u64::from(id) * 10 + 10),
            time_precision: TimePrecisionView::Segment,
            chunk_ids: Vec::new(),
            speaker_spans: Vec::new(),
            language: None,
            edit_protected: false,
            locked: false,
            auto_replaced: None,
            suggestions: Vec::new(),
            reviewed: false,
            heading: None,
            note: None,
        }
    }

    fn view(revision: u64, segments: Vec<SegmentView>) -> DocumentView {
        DocumentView {
            doc_revision: revision,
            audio: None,
            chunks: Vec::new(),
            segments,
            speakers: Vec::new(),
            locks: Vec::new(),
        }
    }

    /// 書き換え・挿入・削除を散らばった位置に混ぜた変更で、基準の実装と同じパッチになり、
    /// 適用すると変更後の射影に戻る。並びが入れ替わったときは両方とも `None`。
    #[test]
    fn trimmed_diff_matches_the_reference_on_random_changes() {
        let mut rng = StdRng::seed_from_u64(0x5eed);
        let mut next_id = 1000;
        for round in 0..400 {
            let len = rng.random_range(0..40);
            let before: Vec<SegmentView> = (0..len).map(|n| segment(n, "本文")).collect();
            let mut after = before.clone();
            for _ in 0..rng.random_range(0..5) {
                match rng.random_range(0..4) {
                    0 if !after.is_empty() => {
                        let at = rng.random_range(0..after.len());
                        after[at].text.push('改');
                    }
                    1 => {
                        let at = rng.random_range(0..=after.len());
                        next_id += 1;
                        after.insert(at, segment(next_id, "新"));
                    }
                    2 if !after.is_empty() => {
                        let at = rng.random_range(0..after.len());
                        after.remove(at);
                    }
                    3 if after.len() >= 2 && round % 10 == 0 => {
                        // まれに並びを入れ替える（パッチにできない）。
                        let at = rng.random_range(0..after.len() - 1);
                        after.swap(at, at + 1);
                    }
                    _ => {}
                }
            }
            let (b, a) = (view(round, before), view(round + 1, after));
            let got = diff(&b, &a);
            assert_eq!(got, diff_reference(&b, &a), "round {round}");
            if let Some(patch) = got {
                assert_eq!(apply_patch(&b, &patch).unwrap().segments, a.segments);
            }
        }
    }
}
