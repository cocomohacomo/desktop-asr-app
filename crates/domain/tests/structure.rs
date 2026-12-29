//! 16.21.7, 16.22.3, 6.5 / AT-007, AT-008: 構造編集。

use domain::structure::{
    ChunkEdge, assign_speaker, assign_speaker_to_span_at, break_paragraph, extract_chunk,
    group_contiguous, is_one_chunk, join_into_chunk, join_paragraph, merge_chunks, merge_segments,
    move_chunk_edge, move_segment_boundary, needs_estimated_split, set_paragraph,
    set_paragraph_starts, split_segment,
};
use domain::testing::{
    SequentialIdSource, aligned, c, chunk, doc, range, s, seg, sp, standard, texts, with_speakers,
};
use domain::{
    CharAlignment, ErrorKind, LineageKind, RepresentativeSpeaker, SamplePosition, Segment,
    SpeakerSpan, TextPosition, TimePrecision, TranscriptChar,
};
use std::sync::Arc;

fn at(segment: u32, offset: usize) -> TextPosition {
    TextPosition::new(s(segment), offset)
}

#[test]
fn segment分割は文字時刻から境界を決め新idと系譜を記録する() {
    let d = doc(
        vec![chunk(1, 0, 16_000)],
        vec![aligned(1, 0, 16_000, "abcd", Some(sp('a')))],
    ); // 文字時刻 0,4000,8000,12000
    let result = split_segment(&d, at(1, 2), &mut SequentialIdSource::default()).unwrap();
    let (left, right) = (
        &result.document.segments()[0],
        &result.document.segments()[1],
    );
    assert_eq!(texts(&result.document), "ab|cd");
    assert_eq!(left.range(), range(0, 8_000));
    assert_eq!(right.range(), range(8_000, 16_000));
    assert_ne!(left.id(), s(1));
    assert_ne!(right.id(), s(1));
    assert_eq!(result.caret, Some(TextPosition::new(right.id(), 0)));
    let [lineage] = result.document.lineage() else {
        panic!("系譜は1件")
    };
    assert_eq!(lineage.kind, LineageKind::SegmentSplit);
    // Chunk も同じ位置で分かれ、元と結果が発話の後に並ぶ。
    let chunks = result.document.chunks();
    assert_eq!(chunks.len(), 2);
    assert_eq!(chunks[0].range, range(0, 8_000));
    assert_eq!(chunks[1].range, range(8_000, 16_000));
    assert_eq!(lineage.source_ids, [s(1).0, c(1).0]);
    assert_eq!(
        lineage.result_ids,
        [left.id().0, right.id().0, chunks[0].id.0, chunks[1].id.0]
    );
}

#[test]
fn at008_音の長さが足りず分割位置を決められない場合は元の状態を維持する() {
    let d = doc(vec![chunk(1, 0, 16_000)], vec![seg(1, 0, 1, "abcd", None)]);
    let error = split_segment(&d, at(1, 2), &mut SequentialIdSource::default()).unwrap_err();
    assert_eq!(error.kind, ErrorKind::SplitTimeUndetermined);
    assert_eq!(texts(&d), "abcd");
}

#[test]
fn 分割位置の直後の文字に時刻がなければ近くの時刻のある文字で分ける() {
    let split = |untimed: &[usize], offset: usize| {
        // 文字時刻 0,2000,4000,…,14000。
        let mut chars = aligned(1, 0, 16_000, "abcdefgh", None).chars().to_vec();
        for &i in untimed {
            chars[i].alignment = None;
        }
        let segment =
            Segment::new(s(1), range(0, 16_000), chars, TimePrecision::Segment, None).unwrap();
        let d = doc(vec![chunk(1, 0, 16_000)], vec![Arc::new(segment)]);
        let split = split_segment(&d, at(1, offset), &mut SequentialIdSource::default())?;
        let document = split.document;
        assert_eq!(
            document.chunks()[1].range.start(),
            document.segments()[1].range().start()
        );
        Ok::<_, domain::DomainError>((texts(&document), document.chunks()[1].range.start().0))
    };
    let at = |text: &str, time| (text.to_owned(), time);
    // 本文はキャレットの位置で分け、音だけを近い文字で分ける（同じ近さなら後ろ）。
    assert_eq!(split(&[4], 4).unwrap(), at("abcd|efgh", 10_000));
    assert_eq!(split(&[4, 5], 4).unwrap(), at("abcd|efgh", 6_000));
    assert_eq!(split(&[4, 5, 6, 7], 4).unwrap(), at("abcd|efgh", 6_000));
    // 使える時刻がひとつも無ければ、文字の割合で分ける。
    let all = [0, 1, 2, 3, 4, 5, 6, 7];
    assert_eq!(split(&all[1..], 4).unwrap(), at("abcd|efgh", 8_000));
    assert_eq!(split(&all, 2).unwrap(), at("ab|cdefgh", 4_000));
}

#[test]
fn 時刻のある文字が無い発話は_文字の長さの割合でchunkごと分ける() {
    // 漢字はかなの2文字分、空白は数えない。
    let d = doc(
        vec![chunk(1, 0, 16_000)],
        vec![seg(1, 0, 16_000, "今日 はよい", None)],
    );
    assert!(needs_estimated_split(&d, at(1, 2)));
    let mut ids = SequentialIdSource::default();
    let cut = split_segment(&d, at(1, 2), &mut ids).unwrap().document;
    assert_eq!(chunk_ranges(&cut).len(), 2);
    assert_eq!(cut.segments()[1].range(), range(9_142, 16_000));
    assert!(
        cut.segments()
            .iter()
            .all(|s| s.chars().iter().all(|c| c.alignment.is_none()))
    );
    // 分けた後も、また分けられる。
    let again = TextPosition::new(cut.segments()[1].id(), 2);
    let cut = split_segment(&cut, again, &mut ids).unwrap().document;
    assert_eq!(chunk_ranges(&cut).len(), 3);
}

#[test]
fn 範囲を共有する発話は_見積もった位置の前後に合わせる() {
    let shared = |n, text| {
        let precision = TimePrecision::ChunkFallback;
        let range = range(0, 16_000);
        Arc::new(Segment::from_text(s(n), range, text, None, precision, None).unwrap())
    };
    let d = doc(
        vec![chunk(1, 0, 16_000)],
        vec![shared(1, "abcd"), shared(2, "efgh"), shared(3, "ijklmnop")],
    );
    let mut ids = SequentialIdSource::default();
    let cut = split_segment(&d, at(2, 2), &mut ids).unwrap().document;
    assert_eq!(texts(&cut), "abcd|ef|gh|ijklmnop");
    let (before, after) = (range(0, 6_000), range(6_000, 16_000));
    let ranges: Vec<_> = cut.segments().iter().map(|s| s.range()).collect();
    assert_eq!(ranges, [before, before, after, after]);
    assert_eq!(cut.chunks()[1].range, after);
}

#[test]
fn 音の長さが足りないchunk精度のsegmentは分割後も同じchunk範囲を共有する() {
    let segment = Segment::from_text(
        s(1),
        range(0, 1),
        "abcd",
        None,
        TimePrecision::ChunkFallback,
        None,
    )
    .unwrap();
    let d = doc(vec![chunk(1, 0, 16_000)], vec![Arc::new(segment)]);
    let result = split_segment(&d, at(1, 1), &mut SequentialIdSource::default())
        .unwrap()
        .document;
    assert_eq!(result.segments().len(), 2);
    for x in result.segments() {
        assert_eq!(x.range(), range(0, 1));
        assert_eq!(x.precision(), TimePrecision::ChunkFallback);
    }
}

#[test]
fn 先頭末尾では分割しない() {
    let d = doc(
        vec![chunk(1, 0, 16_000)],
        vec![aligned(1, 0, 16_000, "abcd", None)],
    );
    for offset in [0, 4] {
        let error =
            split_segment(&d, at(1, offset), &mut SequentialIdSource::default()).unwrap_err();
        assert_eq!(error.kind, ErrorKind::SplitAtEdge);
    }
}

#[test]
fn 複数話者の結合segmentを再分割するとspanも分割位置で分かれる() {
    let chars = ["a", "b", "c", "d"]
        .iter()
        .enumerate()
        .map(|(i, t)| {
            TranscriptChar::new(*t)
                .with_alignment(Some(CharAlignment::at(i as u64 * 100)))
                .with_speaker(Some(if i < 3 { sp('a') } else { sp('b') }))
        })
        .collect();
    let segment = Segment::new(s(1), range(0, 400), chars, TimePrecision::Segment, None).unwrap();
    let d = doc(vec![chunk(1, 0, 400)], vec![Arc::new(segment)]);
    let result = split_segment(&d, at(1, 1), &mut SequentialIdSource::default())
        .unwrap()
        .document;
    assert_eq!(
        result.segments()[0].speaker_spans(),
        [SpeakerSpan {
            start: 0,
            len: 1,
            speaker: Some(sp('a'))
        }]
    );
    assert_eq!(
        result.segments()[1].speaker_spans(),
        [
            SpeakerSpan {
                start: 0,
                len: 2,
                speaker: Some(sp('a'))
            },
            SpeakerSpan {
                start: 2,
                len: 1,
                speaker: Some(sp('b'))
            }
        ]
    );
}

#[test]
fn at007_異なる話者のsegment結合で話者spanと時刻と関連を保持する() {
    let d = standard(); // S1(a) [0,8000) / S2(b) [8000,20000) / S3(a) [20000,32000)
    let result = merge_segments(&d, &[s(1), s(2)], &mut SequentialIdSource::default()).unwrap();
    let merged = &result.document.segments()[0];
    assert_eq!(texts(&result.document), "こんにちは今日は|晴れです");
    assert_eq!(merged.range(), range(0, 20_000));
    assert_eq!(
        merged.speaker_spans(),
        [
            SpeakerSpan {
                start: 0,
                len: 5,
                speaker: Some(sp('a'))
            },
            SpeakerSpan {
                start: 5,
                len: 3,
                speaker: Some(sp('b'))
            }
        ]
    );
    assert_eq!(
        result
            .document
            .chunks_of(merged.id())
            .iter()
            .map(|x| x.id)
            .collect::<Vec<_>>(),
        [c(1), c(2)]
    );
    assert!(![s(1), s(2)].contains(&merged.id()));
    assert_eq!(result.caret, Some(TextPosition::new(merged.id(), 5)));
    let [lineage] = result.document.lineage() else {
        panic!("系譜は1件")
    };
    assert_eq!(lineage.kind, LineageKind::SegmentMerge);
    assert_eq!(lineage.source_ids, [s(1).0, s(2).0]);
}

#[test]
fn 結合の精度と言語はadr0002_i5に従う() {
    let fallback = Segment::from_text(
        s(2),
        range(10, 20),
        "b",
        None,
        TimePrecision::ChunkFallback,
        Some("ja".into()),
    )
    .unwrap();
    let exact = Segment::from_text(
        s(1),
        range(0, 10),
        "a",
        None,
        TimePrecision::Segment,
        Some("en".into()),
    )
    .unwrap();
    let d = doc(
        vec![chunk(1, 0, 100)],
        vec![Arc::new(exact), Arc::new(fallback)],
    );
    let merged = merge_segments(&d, &[s(1), s(2)], &mut SequentialIdSource::default())
        .unwrap()
        .document;
    assert_eq!(
        merged.segments()[0].precision(),
        TimePrecision::ChunkFallback
    );
    assert_eq!(merged.segments()[0].language(), None);
}

#[test]
fn 隣接していないsegmentは結合しない() {
    let error = merge_segments(
        &standard(),
        &[s(1), s(3)],
        &mut SequentialIdSource::default(),
    )
    .unwrap_err();
    assert_eq!(error.kind, ErrorKind::MergeNotAdjacent);
    let error = merge_segments(
        &standard(),
        &[s(1), s(1)],
        &mut SequentialIdSource::default(),
    )
    .unwrap_err();
    assert_eq!(error.kind, ErrorKind::MergeTooFew);
}

#[test]
fn 非連続の選択は連続グループに分けて扱う() {
    let d = doc(
        vec![chunk(1, 0, 100)],
        vec![
            seg(1, 0, 10, "a", None),
            seg(2, 10, 20, "b", None),
            seg(3, 20, 30, "c", None),
            seg(4, 30, 40, "d", None),
            seg(5, 40, 50, "e", None),
        ],
    );
    let groups = group_contiguous(&d, &[s(5), s(1), s(2), s(4)]);
    assert_eq!(groups, [vec![s(1), s(2)], vec![s(4), s(5)]]);
}

#[test]
fn 結合で書記素クラスタが結合してしまう場合は確定しない() {
    let d = doc(
        vec![chunk(1, 0, 100)],
        vec![seg(1, 0, 10, "e", None), seg(2, 10, 20, "\u{0301}x", None)],
    );
    let error = merge_segments(&d, &[s(1), s(2)], &mut SequentialIdSource::default()).unwrap_err();
    assert_eq!(error.kind, ErrorKind::GraphemeBoundary);
}

#[test]
fn 結合segment内の話者変更は既定でキャレットのspanだけを変更する() {
    let d = doc(
        vec![chunk(1, 0, 100)],
        vec![with_speakers(
            1,
            0,
            100,
            &[("ab", Some(sp('a'))), ("cd", Some(sp('b')))],
        )],
    );
    let result = assign_speaker_to_span_at(&d, at(1, 3), Some(sp('c')))
        .unwrap()
        .document;
    assert_eq!(
        result.segments()[0].speaker_spans(),
        [
            SpeakerSpan {
                start: 0,
                len: 2,
                speaker: Some(sp('a'))
            },
            SpeakerSpan {
                start: 2,
                len: 2,
                speaker: Some(sp('c'))
            }
        ]
    );
    // span境界上のキャレットは直前文字のspan（ADR-0002 I-9）
    let result = assign_speaker_to_span_at(&d, at(1, 2), Some(sp('c')))
        .unwrap()
        .document;
    assert_eq!(
        result.segments()[0].speaker_spans()[0].speaker,
        Some(sp('c'))
    );
}

#[test]
fn 複数segmentの一括話者変更と未割り当てへの変更() {
    let d = standard();
    let assigned = assign_speaker(&d, &[s(1), s(2)], Some(sp('z')))
        .unwrap()
        .document;
    assert!(
        assigned.segments()[..2]
            .iter()
            .flat_map(|x| x.chars())
            .all(|x| x.speaker == Some(sp('z')))
    );
    assert_eq!(assigned.segments()[2].chars()[0].speaker, Some(sp('a')));
    let cleared = assign_speaker(&d, &[s(3)], None).unwrap().document;
    assert!(
        cleared.segments()[2]
            .chars()
            .iter()
            .all(|x| x.speaker.is_none())
    );
}

#[test]
fn chunk結合はsegmentの時刻と話者を変えず関連だけを再導出する() {
    let d = standard();
    let merged = merge_chunks(&d, &[c(1), c(2)], &mut SequentialIdSource::default()).unwrap();
    let [merged_chunk] = merged.chunks() else {
        panic!("チャンクは1つ")
    };
    assert_eq!(merged_chunk.range, range(0, 32_000));
    assert!(Arc::ptr_eq(&d.segments()[0], &merged.segments()[0])); // Segmentはそのまま
    assert!(
        d.segments()
            .iter()
            .zip(merged.segments())
            .all(|(a, b)| a.range() == b.range())
    );
    assert_eq!(
        merged
            .segments_of(merged_chunk.id)
            .iter()
            .map(|x| x.id())
            .collect::<Vec<_>>(),
        [s(1), s(2), s(3)]
    );
    assert!(matches!(
        merged.representative_speaker_of(merged_chunk.id),
        RepresentativeSpeaker::Mixed(_)
    ));
    let [lineage] = merged.lineage() else {
        panic!("系譜は1件")
    };
    assert_eq!(lineage.kind, LineageKind::ChunkMerge);
}

#[test]
fn 接していないchunkは結合しない() {
    let d = doc(vec![chunk(1, 0, 10), chunk(2, 20, 30)], vec![]);
    let error = merge_chunks(&d, &[c(1), c(2)], &mut SequentialIdSource::default()).unwrap_err();
    assert_eq!(error.kind, ErrorKind::ChunksNotAdjacent);
}

#[test]
fn 編集済みの印は分割と結合で引き継ぐ() {
    let edited = Arc::new(
        Segment::from_text(
            s(1),
            range(0, 10),
            "ab",
            None,
            TimePrecision::ChunkFallback,
            None,
        )
        .unwrap()
        .mark_edited(true),
    );
    let d = doc(
        vec![chunk(1, 0, 100)],
        vec![edited, seg(2, 10, 20, "c", None)],
    );
    assert!(!d.segments()[1].is_edited());
    let split = split_segment(&d, at(1, 1), &mut SequentialIdSource::default())
        .unwrap()
        .document;
    assert!(split.segments()[..2].iter().all(|x| x.is_edited()));
    let merged = merge_segments(&d, &[s(1), s(2)], &mut SequentialIdSource::default())
        .unwrap()
        .document;
    assert!(merged.segments()[0].is_edited());
    let assigned = assign_speaker(&d, &[s(1)], Some(sp('a'))).unwrap().document;
    assert!(assigned.segments()[0].is_edited());
}

fn pos(n: u64) -> domain::SamplePosition {
    domain::SamplePosition(n)
}

/// S1「abcd」[0,8000) 文字時刻 0,2000,4000,6000 / 無音 / S2「efgh」[10000,18000) 文字時刻 10000…16000
fn two_aligned() -> domain::TranscriptDocument {
    doc(
        vec![chunk(1, 0, 32_000)],
        vec![
            aligned(1, 0, 8_000, "abcd", Some(sp('a'))),
            aligned(2, 10_000, 18_000, "efgh", Some(sp('b'))),
        ],
    )
}

#[test]
fn w1_3_発話境界の移動は前の終わりと後の始まりだけを変え本文と話者とidを保つ() {
    let d = two_aligned();
    for to in [6_001, 9_000, 10_000] {
        let result = move_segment_boundary(&d, s(1), pos(to)).unwrap();
        let [left, right] = result.document.segments() else {
            panic!("発話は2つのまま")
        };
        assert_eq!(left.range(), range(0, to));
        assert_eq!(right.range(), range(to, 18_000));
        assert_eq!((left.id(), right.id()), (s(1), s(2)));
        assert_eq!(texts(&result.document), "abcd|efgh");
        assert_eq!(left.chars(), d.segments()[0].chars());
        assert_eq!(right.chars(), d.segments()[1].chars());
        assert!(
            result.document.lineage().is_empty(),
            "IDは変えないので系譜も増やさない"
        );
    }
}

#[test]
fn w1_3_文字時刻と矛盾する位置や範囲の外には動かさない() {
    let d = two_aligned();
    for to in [0, 6_000, 10_001, 18_000, 40_000] {
        let error = move_segment_boundary(&d, s(1), pos(to)).unwrap_err();
        assert_eq!(error.kind, ErrorKind::NoValidTime, "to={to}");
    }
}

#[test]
fn w1_3_最後の発話_重なる発話_チャンクをまたぐ発話の境界は動かさない() {
    let d = two_aligned();
    let error = move_segment_boundary(&d, s(2), pos(17_000)).unwrap_err();
    assert_eq!(error.kind, ErrorKind::SegmentsNotAdjacent);

    let overlapping = doc(
        vec![chunk(1, 0, 32_000)],
        vec![
            seg(1, 0, 12_000, "abc", None),
            seg(2, 8_000, 16_000, "def", None),
        ],
    );
    let error = move_segment_boundary(&overlapping, s(1), pos(10_000)).unwrap_err();
    assert_eq!(error.kind, ErrorKind::SegmentsNotAdjacent);

    // standard: S2 は Chunk 1 で始まり、S3 は Chunk 2 で始まる。
    let error = move_segment_boundary(&standard(), s(2), pos(21_000)).unwrap_err();
    assert_eq!(error.kind, ErrorKind::SegmentsNotAdjacent);
    let error = move_segment_boundary(&standard(), s(9), pos(1)).unwrap_err();
    assert_eq!(error.kind, ErrorKind::UnknownSegment);
}

#[test]
fn w1_3_チャンク精度の発話は時刻を推測しないので動かさない() {
    let fallback = |n, text: &str| {
        Arc::new(
            Segment::from_text(
                s(n),
                range(0, 16_000),
                text,
                None,
                TimePrecision::ChunkFallback,
                None,
            )
            .unwrap(),
        )
    };
    let d = doc(
        vec![chunk(1, 0, 16_000)],
        vec![fallback(1, "ab"), fallback(2, "cd")],
    );
    let error = move_segment_boundary(&d, s(1), pos(8_000)).unwrap_err();
    assert_eq!(error.kind, ErrorKind::NoValidTime);
}

#[test]
fn w1_3_文字時刻のない発話は範囲の中ならどこでも動かせ編集済みの印を保つ() {
    let edited = Arc::new(
        seg(1, 0, 8_000, "ab", None)
            .as_ref()
            .clone()
            .mark_edited(true),
    );
    let d = doc(
        vec![chunk(1, 0, 16_000)],
        vec![edited, seg(2, 8_000, 16_000, "cd", None)],
    );
    let result = move_segment_boundary(&d, s(1), pos(1)).unwrap();
    assert_eq!(result.document.segments()[0].range(), range(0, 1));
    assert!(result.document.segments()[0].is_edited());
    assert!(!result.document.segments()[1].is_edited());
}

#[test]
fn 改段落は話者を変えずに後ろの発話へ印を付け段落の結合で外れる() {
    let d = doc(
        vec![chunk(1, 0, 32_000)],
        vec![
            aligned(1, 0, 16_000, "abcd", Some(sp('a'))),
            aligned(2, 16_000, 32_000, "efgh", Some(sp('b'))),
        ],
    );
    // 発話の途中: 分割して後ろに印を付ける。話者はそのまま。
    let mut ids = SequentialIdSource::default();
    let (split, right) = break_paragraph(&d, at(1, 2), &mut ids).unwrap();
    assert_eq!(texts(&split), "ab|cd|efgh");
    assert_eq!((split.segments()[1].id(), 0), (right.segment, right.offset));
    assert!(!split.segments()[0].marks().paragraph);
    assert!(split.segments()[1].marks().paragraph);
    assert_eq!(
        split.segments()[1].speaker_spans()[0].speaker,
        Some(sp('a'))
    );
    // 発話の先頭: 分割しない。
    let (marked, target) = break_paragraph(&d, at(2, 0), &mut ids).unwrap();
    assert_eq!((texts(&marked).as_str(), target), ("abcd|efgh", at(2, 0)));
    assert!(marked.segments()[1].marks().paragraph);
    // つなげる: 発話と一緒に分けた Chunk も 1 つに戻し、話者は前の段落にそろえる。
    let (joined, merged) = join_paragraph(&marked, &[s(2)], Some(sp('a')), &mut ids).unwrap();
    assert_eq!(texts(&joined), "abcdefgh");
    assert_eq!(chunk_ranges(&joined), chunk_ranges(&d));
    let segment = &joined.segments()[0];
    assert_eq!(merged, Some(segment.id()));
    assert!(segment.marks().is_empty());
    assert_eq!(segment.speaker_spans().len(), 1);
    assert_eq!(segment.speaker_spans()[0].speaker, Some(sp('a')));
    // もともと同じ Chunk の中なら、発話は 1 つにしない。
    let (joined, merged) = join_paragraph(&d, &[s(2)], Some(sp('a')), &mut ids).unwrap();
    assert_eq!((texts(&joined).as_str(), merged), ("abcd|efgh", None));
}

#[test]
fn 音の長さが足りない発話の改段落は発話を分けずに文字へ印を付ける() {
    let d = doc(
        vec![chunk(1, 0, 32_000)],
        vec![
            seg(1, 0, 1, "abcd", Some(sp('a'))),
            aligned(2, 16_000, 32_000, "efgh", Some(sp('a'))),
        ],
    );
    let mut ids = SequentialIdSource::default();
    let (marked, caret) = break_paragraph(&d, at(1, 2), &mut ids).unwrap();
    assert_eq!((texts(&marked).as_str(), caret), ("abcd|efgh", at(1, 2)));
    assert_eq!(marked.segments()[0].paragraph_starts(), [2]);
    assert_eq!(marked.segments()[0].range(), d.segments()[0].range());
    assert_eq!(marked.lineage(), []);
    let (twice, _) = break_paragraph(&marked, at(1, 3), &mut ids).unwrap();
    assert_eq!(twice.segments()[0].paragraph_starts(), [2, 3]);
    // 末尾では区切れない。
    assert_eq!(
        break_paragraph(&d, at(1, 4), &mut ids).unwrap_err().kind,
        ErrorKind::SplitAtEdge
    );
    // 印だけを外す。発話の中でない位置は断る。
    let joined = set_paragraph_starts(&twice, s(1), &[3]).unwrap();
    assert_eq!(joined.segments()[0].paragraph_starts(), [3]);
    for bad in [0, 4] {
        assert_eq!(
            set_paragraph_starts(&d, s(1), &[bad]).unwrap_err().kind,
            ErrorKind::InvalidPosition
        );
    }
    // 話者を変えても残る。
    let assigned = assign_speaker(&twice, &[s(1)], None).unwrap().document;
    assert_eq!(assigned.segments()[0].paragraph_starts(), [2, 3]);
}

#[test]
fn 発話の途中の段落の印は分割と結合に付いて動く() {
    let d = doc(
        vec![chunk(1, 0, 32_000)],
        vec![
            aligned(1, 0, 16_000, "abcd", None),
            aligned(2, 16_000, 32_000, "efgh", None),
        ],
    );
    let d = set_paragraph_starts(&d, s(1), &[2]).unwrap();
    let d = set_paragraph_starts(&d, s(2), &[1, 3]).unwrap();
    let mut ids = SequentialIdSource::default();
    // 段落の頭で分けると、後ろの発話の印になる。
    let split = split_segment(&d, at(1, 2), &mut ids).unwrap().document;
    assert_eq!(split.segments()[0].paragraph_starts(), [] as [usize; 0]);
    assert!(split.segments()[1].marks().paragraph);
    assert_eq!(split.segments()[1].paragraph_starts(), [] as [usize; 0]);
    let split = split_segment(&d, at(2, 2), &mut ids).unwrap().document;
    assert_eq!(split.segments()[1].paragraph_starts(), [1]);
    assert_eq!(split.segments()[2].paragraph_starts(), [1]);
    assert!(!split.segments()[2].marks().paragraph);
    // 結合: つなぎ目の印は外れ、途中の印は残る。
    let d = set_paragraph(&d, s(2), true).unwrap();
    let merged = merge_segments(&d, &[s(1), s(2)], &mut ids)
        .unwrap()
        .document;
    assert_eq!(merged.segments()[0].paragraph_starts(), [2, 5, 7]);
}

fn chunk_ranges(document: &domain::TranscriptDocument) -> Vec<(u64, u64)> {
    document
        .chunks()
        .iter()
        .map(|c| (c.range.start().0, c.range.end().0))
        .collect()
}

#[test]
fn 改段落で発話と一緒にchunkも分かれ_つなげると両方が戻る() {
    let d = doc(
        vec![chunk(1, 0, 4000), chunk(2, 4000, 8000)],
        vec![
            aligned(1, 0, 4000, "あいうえ", None),
            aligned(2, 4000, 8000, "かきくけ", None),
        ],
    );
    let mut ids = SequentialIdSource::default();
    let (split, right) = break_paragraph(&d, at(1, 2), &mut ids).unwrap();
    assert_eq!(
        chunk_ranges(&split),
        [(0, 2000), (2000, 4000), (4000, 8000)]
    );
    // 右側をもう一度分けても、作った境目だけを順に戻せる。
    let (twice, last) =
        break_paragraph(&split, TextPosition::new(right.segment, 1), &mut ids).unwrap();
    assert_eq!(
        chunk_ranges(&twice),
        [(0, 2000), (2000, 3000), (3000, 4000), (4000, 8000)]
    );
    let (once, _) = join_paragraph(&twice, &[last.segment], None, &mut ids).unwrap();
    assert_eq!(chunk_ranges(&once), chunk_ranges(&split));
    assert_eq!(texts(&once), "あい|うえ|かきくけ");
    // 残った最初の境目も、つなげ直した発話から戻せる。
    let joined = once.segments()[1].id();
    let (none, _) = join_paragraph(&once, &[joined], None, &mut ids).unwrap();
    assert_eq!(chunk_ranges(&none), chunk_ranges(&d));
    assert_eq!(texts(&none), texts(&d));
    let all: Vec<_> = twice.segments().iter().map(|s| s.id()).collect();
    let merged = merge_segments(&twice, &all, &mut ids).unwrap().document;
    // 認識が作った境界（4000）は残す。
    assert_eq!(chunk_ranges(&merged), chunk_ranges(&d));
    assert_eq!(texts(&merged), "あいうえかきくけ");
}

#[test]
fn 発話の先頭の改段落は同じchunkの発話の間を分け_つなげるとchunkも1つに戻る() {
    let d = doc(
        vec![chunk(1, 0, 8000)],
        vec![
            aligned(1, 0, 3000, "あいう", None),
            aligned(2, 4000, 8000, "かきくけ", None),
        ],
    );
    let mut ids = SequentialIdSource::default();
    let (marked, caret) = break_paragraph(&d, at(2, 0), &mut ids).unwrap();
    assert_eq!(caret, at(2, 0));
    assert_eq!(chunk_ranges(&marked), [(0, 4000), (4000, 8000)]);
    let (joined, merged) = join_paragraph(&marked, &[s(2)], None, &mut ids).unwrap();
    assert_eq!(chunk_ranges(&joined), [(0, 8000)]);
    assert_eq!(texts(&joined), "あいうかきくけ");
    assert_eq!(merged, Some(joined.segments()[0].id()));
}

/// 0〜16000 と 24000〜40000 のChunk（間は無音）。文字の間隔は 4000。
fn with_gap() -> domain::TranscriptDocument {
    doc(
        vec![chunk(1, 0, 16_000), chunk(2, 24_000, 40_000)],
        vec![
            aligned(1, 0, 16_000, "abcd", Some(sp('a'))),
            aligned(2, 24_000, 40_000, "efgh", Some(sp('b'))),
        ],
    )
}

#[test]
fn 別のchunkの段落をつなげると無音ごと1つのchunkになり話者は前の段落になる() {
    let d = with_gap();
    let mut ids = SequentialIdSource::default();
    let (joined, merged) = join_paragraph(&d, &[s(2)], Some(sp('a')), &mut ids).unwrap();
    assert_eq!(chunk_ranges(&joined), [(0, 40_000)]);
    assert_eq!(texts(&joined), "abcdefgh");
    assert_eq!(merged, Some(joined.segments()[0].id()));
    let spans = joined.segments()[0].speaker_spans();
    assert_eq!(spans.len(), 1);
    assert_eq!(spans[0].speaker, Some(sp('a')));
}

#[test]
fn 同時に話した段落はつなげても発話を1つにしない() {
    let d = doc(
        vec![chunk(1, 0, 16_000), chunk(2, 16_000, 32_000)],
        vec![
            aligned(1, 0, 20_000, "abcd", Some(sp('a'))),
            aligned(2, 12_000, 32_000, "efgh", Some(sp('b'))),
        ],
    );
    let mut ids = SequentialIdSource::default();
    let (joined, merged) = join_paragraph(&d, &[s(2)], Some(sp('a')), &mut ids).unwrap();
    assert_eq!((texts(&joined).as_str(), merged), ("abcd|efgh", None));
    assert_eq!(chunk_ranges(&joined), chunk_ranges(&d));
}

#[test]
fn chunkの端は離れた隣まで動かせて文字を失わない() {
    let d = with_gap();
    let edge = |chunk, edge, to| {
        move_chunk_edge(
            &d,
            c(chunk),
            edge,
            domain::SamplePosition(to),
            48_000,
            8_000,
        )
    };
    // 無音へ広げる: 発話もそこから始まる。
    let (moved, changed) = edge(2, ChunkEdge::Start, 20_000).unwrap();
    assert_eq!(moved.chunks()[1].range, range(20_000, 40_000));
    assert_eq!(moved.segments()[1].range(), range(20_000, 40_000));
    assert_eq!(changed, [s(2)]);
    // 縮める: 移す先が無いので文字は残し、時刻を中に収める。
    let (moved, _) = edge(2, ChunkEdge::Start, 30_000).unwrap();
    assert_eq!(texts(&moved), "abcd|efgh");
    let first = moved.segments()[1].chars()[0].alignment.unwrap();
    assert_eq!(first.start.0, 30_000);
    assert!(edge(2, ChunkEdge::End, 48_000).is_ok());
    for (chunk, side, to) in [
        (2, ChunkEdge::Start, 15_000),
        (2, ChunkEdge::Start, 33_000),
        (2, ChunkEdge::End, 48_001),
        (1, ChunkEdge::End, 7_000),
        (1, ChunkEdge::End, 16_000),
    ] {
        assert_eq!(
            edge(chunk, side, to).unwrap_err().kind,
            ErrorKind::NoValidTime
        );
    }
}

#[test]
fn 接した境界を動かすと越えた文字が隣の発話へ移り話者も隣に合わせる() {
    let d = doc(
        vec![chunk(1, 0, 16_000), chunk(2, 16_000, 32_000)],
        vec![
            aligned(1, 0, 16_000, "abcd", Some(sp('a'))),
            aligned(2, 16_000, 32_000, "efgh", Some(sp('b'))),
        ],
    );
    let to = |to| {
        let to = domain::SamplePosition(to);
        move_chunk_edge(&d, c(1), ChunkEdge::End, to, 32_000, 8_000).unwrap()
    };
    let (later, changed) = to(21_000);
    assert_eq!(texts(&later), "abcdef|gh");
    assert_eq!(changed, [s(1), s(2)]);
    assert_eq!(later.segments()[0].range(), range(0, 21_000));
    assert_eq!(later.segments()[1].range(), range(21_000, 32_000));
    assert!(
        later.segments()[0]
            .chars()
            .iter()
            .all(|x| x.speaker == Some(sp('a')))
    );
    assert_eq!(texts(&to(8_000).0), "ab|cdefgh");
}

#[test]
fn 離れたchunkも間の無音ごと1つに結合する() {
    let d = with_gap();
    let mut ids = SequentialIdSource::default();
    let (joined, id) = join_into_chunk(&d, &[s(1), s(2)], &mut ids).unwrap();
    assert_eq!(texts(&joined), "abcdefgh");
    assert_eq!(joined.segments()[0].id(), id);
    assert_eq!(joined.chunks().len(), 1);
    assert_eq!(joined.chunks()[0].range, range(0, 40_000));
    let error = join_into_chunk(&d, &[s(1)], &mut ids).unwrap_err();
    assert_eq!(error.kind, ErrorKind::MergeTooFew);
}

#[test]
fn 選択を1つのchunkに切り出すと離れたchunkも結合し_選択の外は残る() {
    let d = with_gap();
    let mut ids = SequentialIdSource::default();
    let (cut, chosen, _) = extract_chunk(&d, at(1, 2), at(2, 2), &mut ids).unwrap();
    assert_eq!(texts(&cut), "ab|cdef|gh");
    assert_eq!(cut.segments()[1].id(), chosen[0]);
    assert_eq!(cut.chunks().len(), 3);
    assert_eq!(cut.chunks()[1].range, cut.segments()[1].range());
    // 切り出した所は、もう1つのChunk。
    let whole = |from, to| is_one_chunk(&cut, from, to);
    let start = TextPosition::new(chosen[0], 0);
    assert!(whole(start, TextPosition::new(chosen[0], 4)));
    assert!(!whole(start, TextPosition::new(chosen[0], 3)));
    // 前の発話の終わりから次の発話の先頭まで選んでも同じ。
    let segments = cut.segments();
    let (before, after) = (
        TextPosition::new(segments[0].id(), 2),
        TextPosition::new(segments[2].id(), 0),
    );
    assert!(whole(before, after));
    let (same, _, _) = extract_chunk(&cut, before, after, &mut ids).unwrap();
    assert_eq!(chunk_ranges(&same), chunk_ranges(&cut));
}

#[test]
fn 端の時刻が分からない選択は_文字の割合で切り出す() {
    let segment = Segment::from_text(
        s(1),
        range(0, 16_000),
        "abcd",
        None,
        TimePrecision::ChunkFallback,
        None,
    )
    .unwrap();
    let d = doc(vec![chunk(1, 0, 16_000)], vec![Arc::new(segment)]);
    let mut ids = SequentialIdSource::default();
    let (cut, chosen, _) = extract_chunk(&d, at(1, 1), at(1, 3), &mut ids).unwrap();
    assert_eq!(texts(&cut), "a|bc|d");
    let middle = cut.segment(chosen[0]).unwrap().range();
    assert_eq!(middle, range(4_000, 12_000));
    assert_eq!(cut.chunks()[1].range, middle);
    let error = extract_chunk(&d, at(1, 1), at(1, 1), &mut ids).unwrap_err();
    assert_eq!(error.kind, ErrorKind::MergeTooFew);
    assert!(is_one_chunk(&d, at(1, 0), at(1, 4)));
}

#[test]
fn 文字時刻が前後や重なりをしていても_どこでもchunkごと分けられる() {
    // 認識器の文字時刻は、同じ値が続いたり少し戻ったりすることがある。
    for times in [
        [0, 0, 0, 6000, 6000, 5000, 9000, 9000],
        [0, 8000, 7000, 6000, 5000, 4000, 3000, 2000],
        [0, 4000, 2000, 8000, 6000, 12_000, 10_000, 14_000],
        [0, 0, 0, 0, 0, 0, 0, 5000],
    ] {
        for offset in 1..8 {
            let mut chars = aligned(1, 0, 16_000, "abcdefgh", None).chars().to_vec();
            for (c, at) in chars.iter_mut().zip(times) {
                c.alignment = Some(CharAlignment::at(at));
            }
            let segment =
                Segment::new(s(1), range(0, 16_000), chars, TimePrecision::Segment, None).unwrap();
            let d = doc(vec![chunk(1, 0, 16_000)], vec![Arc::new(segment)]);
            let split = split_segment(&d, at(1, offset), &mut SequentialIdSource::default())
                .unwrap()
                .document;
            assert_eq!(split.chunks().len(), 2, "{times:?} {offset}");
            for (chunk, segment) in split.chunks().iter().zip(split.segments()) {
                assert_eq!(chunk.range, segment.range());
                let mut times = segment.chars().iter().filter_map(|c| c.alignment);
                assert!(times.all(|a| chunk.range.contains(a.start)));
            }
        }
    }
}

#[test]
fn 前の発話と時間が重なっていても_発話の始まりでchunkを分ける() {
    let d = doc(
        vec![chunk(1, 0, 8000)],
        vec![
            aligned(1, 0, 5000, "あいう", None),
            aligned(2, 4000, 8000, "かきくけ", None),
        ],
    );
    let (cut, _) = break_paragraph(&d, at(2, 0), &mut SequentialIdSource::default()).unwrap();
    assert_eq!(chunk_ranges(&cut), [(0, 4000), (4000, 8000)]);
}

#[test]
fn 境界を越えて移った手直しの文字は_移った先でも手直しとして残る() {
    let hand = aligned(1, 0, 8_000, "abcd", None);
    let hand = hand.as_ref().clone().mark_edited(true);
    let d = doc(
        vec![chunk(1, 0, 8_000), chunk(2, 8_000, 16_000)],
        vec![Arc::new(hand), aligned(2, 8_000, 16_000, "efgh", None)],
    );
    let to = SamplePosition(6_000);
    let (moved, _) = move_chunk_edge(&d, c(1), ChunkEdge::End, to, 16_000, 1).unwrap();
    assert_eq!(texts(&moved), "abc|defgh");
    assert!(moved.segments()[1].is_edited());
    // 文字が移らなければ、直していない発話のまま。
    let to = SamplePosition(7_000);
    let (moved, _) = move_chunk_edge(&d, c(1), ChunkEdge::End, to, 16_000, 1).unwrap();
    assert_eq!(texts(&moved), "abcd|efgh");
    assert!(!moved.segments()[1].is_edited());
}

#[test]
fn 切り出しの前の端だけが見積もりになっても知らせる() {
    // 時刻があるのは選択の後ろの1文字だけ。後ろの端を分けると、前の端には時刻のある文字が残らない。
    let mut chars: Vec<_> = "abcdef".chars().map(TranscriptChar::new).collect();
    chars[4] = chars[4]
        .clone()
        .with_alignment(Some(CharAlignment::at(8_000)));
    let segment = Segment::new(s(1), range(0, 12_000), chars, TimePrecision::Segment, None);
    let d = doc(vec![chunk(1, 0, 12_000)], vec![Arc::new(segment.unwrap())]);
    assert!(!needs_estimated_split(&d, at(1, 2)) && !needs_estimated_split(&d, at(1, 4)));
    let mut ids = SequentialIdSource::default();
    let (cut, _, estimated) = extract_chunk(&d, at(1, 2), at(1, 4), &mut ids).unwrap();
    assert_eq!(texts(&cut), "ab|cd|ef");
    assert!(estimated);
}
