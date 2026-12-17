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
    }
}

/// 2つの射影の差分。`before` と `after` で変わっていないSegmentは順序が保たれていること
/// （文書操作は順序を入れ替えない）。入れ替わっている場合は `None`（全体を送り直す）。
pub fn diff(before: &DocumentView, after: &DocumentView) -> Option<DocumentPatch> {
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
