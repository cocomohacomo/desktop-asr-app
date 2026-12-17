//! 16.24.2, 16.30, 16.36.1: Segmentの時間・Chunk関連の不変条件。

use std::sync::Arc;

use domain::testing::{c, chunk, doc, range, rate, s, seg, sp, standard, with_speakers};
use domain::{
    ErrorKind, Id16, LineageKind, LineageRecord, RepresentativeSpeaker, Segment, SegmentId,
    SpeakerSpan, TimePrecision, TranscriptChar, TranscriptDocument,
};

fn create(
    chunks: Vec<domain::Chunk>,
    segments: Vec<Arc<Segment>>,
) -> Result<TranscriptDocument, ErrorKind> {
    TranscriptDocument::new(rate(), chunks, segments, Vec::new()).map_err(|e| e.kind)
}

fn segment(chars: &[&str]) -> Result<Segment, ErrorKind> {
    let chars = chars.iter().map(|t| TranscriptChar::new(*t)).collect();
    Segment::new(s(1), range(0, 10), chars, TimePrecision::Segment, None).map_err(|e| e.kind)
}

#[test]
fn chunkと交差しないsegmentは確定できない() {
    let result = create(
        vec![chunk(1, 0, 1_000)],
        vec![seg(1, 2_000, 3_000, "孤立", None)],
    );
    assert_eq!(result.unwrap_err(), ErrorKind::SegmentWithoutChunk);
}

#[test]
fn 空のsegmentは作れない() {
    let result = Segment::from_text(s(1), range(0, 10), "", None, TimePrecision::Segment, None);
    assert_eq!(result.unwrap_err().kind, ErrorKind::SegmentEmpty);
    assert_eq!(segment(&[""]).unwrap_err(), ErrorKind::SegmentEmpty);
}

#[test]
fn 改行を含むsegmentは作れない() {
    assert_eq!(
        segment(&["\n"]).unwrap_err(),
        ErrorKind::SegmentContainsLineBreak
    );
}

#[test]
fn 書記素境界が崩れる文字列のsegmentは作れない() {
    assert_eq!(
        segment(&["e", "\u{0301}"]).unwrap_err(),
        ErrorKind::GraphemeBoundary
    );
    assert_eq!(segment(&["ab"]).unwrap_err(), ErrorKind::GraphemeBoundary);
}

#[test]
fn idの重複とchunkの重なりは拒否する() {
    assert_eq!(
        create(vec![chunk(1, 0, 10), chunk(1, 10, 20)], vec![]).unwrap_err(),
        ErrorKind::DuplicateId
    );
    assert_eq!(
        create(vec![chunk(1, 0, 10), chunk(2, 5, 20)], vec![]).unwrap_err(),
        ErrorKind::ChunksOverlap
    );
    assert_eq!(
        create(
            vec![chunk(1, 0, 10)],
            vec![seg(1, 0, 5, "a", None), seg(1, 5, 10, "b", None)]
        )
        .unwrap_err(),
        ErrorKind::DuplicateId
    );
}

#[test]
fn chunkとsegmentは時間範囲の交差から多対多で関連する() {
    let d = standard();
    // Segment 2 [8000,20000) は Chunk 1, 2 の両方にまたがる
    assert_eq!(
        d.chunks_of(s(2)).iter().map(|c| c.id).collect::<Vec<_>>(),
        [c(1), c(2)]
    );
    // Chunk 1 には Segment 1, 2、Chunk 2 には Segment 2, 3
    assert_eq!(
        d.segments_of(c(1))
            .iter()
            .map(|x| x.id())
            .collect::<Vec<_>>(),
        [s(1), s(2)]
    );
    assert_eq!(
        d.segments_of(c(2))
            .iter()
            .map(|x| x.id())
            .collect::<Vec<_>>(),
        [s(2), s(3)]
    );
}

#[test]
fn chunkは開始位置順に並ぶ() {
    let d = doc(vec![chunk(2, 10, 20), chunk(1, 0, 10)], vec![]);
    assert_eq!(
        d.chunks().iter().map(|c| c.id).collect::<Vec<_>>(),
        [c(1), c(2)]
    );
}

#[test]
fn chunk検索indexと範囲検索は半開区間境界を維持する() {
    let d = doc(
        vec![chunk(1, 0, 10), chunk(2, 20, 30), chunk(3, 40, 50)],
        vec![],
    );

    assert_eq!(d.chunk(c(2)).map(|value| value.id), Some(c(2)));
    assert!(d.chunk(c(9)).is_none());

    assert_eq!(
        d.chunks_intersecting(range(10, 40))
            .iter()
            .map(|value| value.id)
            .collect::<Vec<_>>(),
        [c(2)]
    );
    assert_eq!(
        d.chunks_intersecting(range(5, 45))
            .iter()
            .map(|value| value.id)
            .collect::<Vec<_>>(),
        [c(1), c(2), c(3)]
    );
    assert_eq!(d.chunks_intersecting(range(50, 60)), []);
}

#[test]
fn 同時発話は時間範囲が重なる複数segmentとして保持できる() {
    let d = doc(
        vec![chunk(1, 0, 10_000)],
        vec![
            seg(1, 0, 6_000, "はい", Some(sp('a'))),
            seg(2, 4_000, 9_000, "ええ", Some(sp('b'))),
        ],
    );
    assert_eq!(d.segments().len(), 2);
    assert_eq!(d.segments()[0].chars()[0].speaker, Some(sp('a')));
    assert_eq!(d.segments()[1].chars()[0].speaker, Some(sp('b')));
}

#[test]
fn chunkの代表話者はsegment話者から導出する補助情報() {
    let d = doc(
        vec![
            chunk(1, 0, 10),
            chunk(2, 10, 20),
            chunk(3, 20, 30),
            chunk(4, 30, 40),
        ],
        vec![
            seg(1, 0, 10, "あ", Some(sp('a'))),
            seg(2, 10, 15, "い", Some(sp('a'))),
            seg(3, 15, 20, "う", Some(sp('b'))),
            seg(4, 20, 30, "え", None),
        ],
    );
    assert_eq!(
        d.representative_speaker_of(c(1)),
        RepresentativeSpeaker::Uniform(sp('a'))
    );
    assert_eq!(
        d.representative_speaker_of(c(2)),
        RepresentativeSpeaker::Mixed(vec![sp('a'), sp('b')])
    );
    assert_eq!(
        d.representative_speaker_of(c(3)),
        RepresentativeSpeaker::Unknown
    ); // 未割り当て
    assert_eq!(
        d.representative_speaker_of(c(4)),
        RepresentativeSpeaker::Unknown
    ); // Segmentなし
}

#[test]
fn speaker_spanは同じ話者の連続範囲として導出される() {
    let segment = with_speakers(
        1,
        0,
        100,
        &[("ab", Some(sp('a'))), ("cd", Some(sp('b'))), ("e", None)],
    );
    assert_eq!(
        segment.speaker_spans(),
        [
            SpeakerSpan {
                start: 0,
                len: 2,
                speaker: Some(sp('a'))
            },
            SpeakerSpan {
                start: 2,
                len: 2,
                speaker: Some(sp('b'))
            },
            SpeakerSpan {
                start: 4,
                len: 1,
                speaker: None
            },
        ]
    );
}

#[test]
fn 使用済みidには系譜の旧idも含む() {
    let old = Id16::parse("oldoldoldoldold1").unwrap();
    let d = TranscriptDocument::new(
        rate(),
        vec![chunk(1, 0, 10)],
        vec![seg(1, 0, 10, "a", None)],
        vec![Arc::new(LineageRecord {
            kind: LineageKind::SegmentMerge,
            source_ids: vec![old],
            result_ids: vec![s(1).0],
        })],
    )
    .unwrap();
    assert!(d.is_id_taken(old));
    assert!(d.is_id_taken(s(1).0));
    assert!(d.is_id_taken(c(1).0));
    assert!(!d.is_id_taken(SegmentId::parse("zzzzzzzzzzzzzzzz").unwrap().0));
}

#[test]
fn segmentの文書順が時間順でなくてもchunk関連を検証できる() {
    let result = create(
        vec![chunk(2, 20, 30), chunk(1, 0, 10)],
        vec![seg(2, 20, 30, "後", None), seg(1, 0, 10, "先", None)],
    );
    let document = result.expect("文書順と時間順が異なっても有効");
    assert_eq!(
        document
            .chunks_of(s(2))
            .iter()
            .map(|c| c.id)
            .collect::<Vec<_>>(),
        [c(2)]
    );
    assert_eq!(
        document
            .chunks_of(s(1))
            .iter()
            .map(|c| c.id)
            .collect::<Vec<_>>(),
        [c(1)]
    );
}

#[test]
fn chunkの端点が接するだけのsegmentは関連なしとして拒否する() {
    let result = create(
        vec![chunk(1, 0, 10), chunk(2, 20, 30)],
        vec![seg(1, 10, 20, "間", None)],
    );
    assert_eq!(result.unwrap_err(), ErrorKind::SegmentWithoutChunk);
}

/// GPT-PERF-002A: 一度の走査の要約は、Chunk ごとの `segments_of`・`representative_speaker_of` と一致する
/// （乱数の文書・空の Chunk・境界ちょうど・話者なし・文書順と時間順の食い違いを含む）。
#[test]
#[allow(clippy::cast_possible_truncation)] // 小さな乱数の型変換
fn chunk要約は従来の求め方と一致する() {
    let mut state: u64 = 0x2545_f491_4f6c_dd1d;
    let mut next = |n: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % n
    };
    let speakers = [None, Some(sp('a')), Some(sp('b')), Some(sp('c'))];
    for round in 0..200 {
        let chunk_count = 1 + next(12) as u32;
        let mut chunks = Vec::new();
        let mut at = 0;
        for n in 0..chunk_count {
            let len = 50 + next(100);
            chunks.push(chunk(n + 1, at, at + len));
            at += len;
        }
        let total = at;
        let mut segments = Vec::new();
        for n in 0..next(30) as u32 {
            // 境界ちょうどで始まる・終わるものも作る。
            let start = if next(4) == 0 {
                chunks[next(chunks.len() as u64) as usize].range.start().0
            } else {
                next(total - 1)
            };
            let end = (start + 1 + next(150)).min(total);
            let parts: Vec<(&str, Option<domain::SpeakerId>)> = (0..=next(4))
                .map(|_| ("あ", speakers[next(4) as usize]))
                .collect();
            segments.push(with_speakers(1000 + n, start, end, &parts));
        }
        let document = TranscriptDocument::new(rate(), chunks, segments, Vec::new()).unwrap();
        let summaries = document.chunk_summaries();
        assert_eq!(summaries.len(), document.chunks().len());
        for (chunk, summary) in document.chunks().iter().zip(&summaries) {
            assert_eq!(
                summary.has_segments,
                !document.segments_of(chunk.id).is_empty(),
                "round {round}"
            );
            assert_eq!(
                summary.representative_speaker,
                document.representative_speaker_of(chunk.id),
                "round {round}"
            );
        }
    }
}

/// GPT-PERF-002A の計測（`cargo test --release -p domain --test document -- --ignored --nocapture`）。
#[test]
#[ignore = "計測用"]
fn chunk要約の計測() {
    use std::time::Instant;
    for (segment_count, chunk_count) in [(10_000_u32, 500_u32), (100_000, 2_000), (500_000, 5_000)]
    {
        let chunk_len = 16_000 * 30;
        let chunks: Vec<_> = (0..chunk_count)
            .map(|n| {
                chunk(
                    n + 1,
                    u64::from(n) * chunk_len,
                    u64::from(n + 1) * chunk_len,
                )
            })
            .collect();
        let total = u64::from(chunk_count) * chunk_len;
        let step = total / u64::from(segment_count);
        let segments: Vec<_> = (0..segment_count)
            .map(|n| {
                let start = u64::from(n) * step;
                with_speakers(
                    chunk_count + 1 + n,
                    start,
                    start + step,
                    &[("あ", Some(sp('a'))), ("い", None)],
                )
            })
            .collect();
        let document = TranscriptDocument::new(rate(), chunks, segments, Vec::new()).unwrap();
        let started = Instant::now();
        let summaries = document.chunk_summaries();
        let one_pass = started.elapsed();
        let old = if segment_count <= 100_000 {
            let started = Instant::now();
            for c in document.chunks() {
                std::hint::black_box((
                    document.segments_of(c.id),
                    document.representative_speaker_of(c.id),
                ));
            }
            format!("{:?}", started.elapsed())
        } else {
            "（省略）".into()
        };
        println!(
            "segments={segment_count} chunks={chunk_count}: 一度の走査 {one_pass:?} / Chunk ごと {old} ({})",
            summaries.len()
        );
    }
}

/// GPT-MEM-001A の計測: 1 発話だけ変えた版を 64 個持つときの、版ごとに複製される主記憶の配列の大きさと時間。
#[test]
#[ignore = "計測用"]
fn 版の保持の計測() {
    use std::time::Instant;
    for segment_count in [10_000_u32, 100_000, 500_000] {
        let chunk_len = 16_000 * 30;
        let chunk_count = segment_count / 20;
        let chunks: Vec<_> = (0..chunk_count)
            .map(|n| {
                chunk(
                    n + 1,
                    u64::from(n) * chunk_len,
                    u64::from(n + 1) * chunk_len,
                )
            })
            .collect();
        let step = u64::from(chunk_count) * chunk_len / u64::from(segment_count);
        let segments: Vec<_> = (0..segment_count)
            .map(|n| {
                seg(
                    chunk_count + 1 + n,
                    u64::from(n) * step,
                    u64::from(n + 1) * step,
                    "あいう",
                    None,
                )
            })
            .collect();
        let mut document = TranscriptDocument::new(rate(), chunks, segments, Vec::new()).unwrap();
        let mut kept = Vec::new();
        let started = Instant::now();
        for revision in 0..64_u32 {
            let mut segments = document.segments().to_vec();
            let i = (revision as usize * 997) % segments.len();
            let old = &segments[i];
            segments[i] = seg(
                9_000_000 + revision,
                old.range().start().0,
                old.range().end().0,
                "えお",
                None,
            );
            document = document.with_segments(segments).unwrap();
            kept.push(document.clone());
        }
        let elapsed = started.elapsed();
        let per_revision =
            std::mem::size_of_val(document.segments()) + std::mem::size_of_val(document.chunks());
        println!(
            "segments={segment_count}: 64 版 {elapsed:?}（1 版 {:?}）, 版ごとの配列 {} KiB, 64 版で {} MiB",
            elapsed / 64,
            per_revision / 1024,
            per_revision * 64 / (1024 * 1024)
        );
    }
}
