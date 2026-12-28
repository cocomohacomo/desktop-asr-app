//! 音声の前後の切り取り（ADR-0003 §7.3）に合わせて、文書を残す範囲だけにする。

use std::ops::Range;
use std::sync::Arc;

use crate::error::DomainResult;
use crate::timeline::{SamplePosition, SampleRange};
use crate::transcript::{CharAlignment, Segment, TranscriptDocument};

fn overlap(a: SampleRange, b: SampleRange) -> Option<SampleRange> {
    SampleRange::from_positions(a.start().max(b.start()), a.end().min(b.end()))
}

/// 発話 `segment` のうち、音声の `keep` に残る文字（書記素の範囲）。無ければ `None`。
///
/// 時刻の無い文字は手前の時刻のある文字と（先頭なら次の文字と）一緒に扱う。どの文字にも時刻が無い
/// 発話は、一部でも `keep` に入れば全部残す。
pub fn kept_text(segment: &Segment, keep: SampleRange) -> Option<Range<usize>> {
    let part = overlap(segment.range(), keep)?;
    let chars = segment.chars();
    let mut at = chars.iter().find_map(|c| c.alignment);
    if part == segment.range() || at.is_none() {
        return Some(0..chars.len());
    }
    let (mut first, mut end) = (None, 0);
    for (i, c) in chars.iter().enumerate() {
        at = c.alignment.or(at);
        if at.is_some_and(|a| keep.contains(a.start)) {
            first = first.or(Some(i));
            end = i + 1;
        }
    }
    first.map(|first| first..end)
}

/// 音声を `keep` だけにしたときの文書。範囲の外の発話・文字・Chunk を除き、時刻を新しい音声の先頭から
/// 数え直す。残るものの ID は変えない。
pub fn trimmed(
    document: &TranscriptDocument,
    keep: SampleRange,
) -> DomainResult<TranscriptDocument> {
    let zero = keep.start().0;
    let moved = |range: SampleRange| {
        SampleRange::new(range.start().0 - zero, range.end().0 - zero).expect("空でない範囲")
    };
    let mut chunks: Vec<_> = document
        .chunks()
        .iter()
        .filter_map(|chunk| {
            let mut chunk = *chunk;
            chunk.range = moved(overlap(chunk.range, keep)?);
            Some(chunk)
        })
        .collect();
    let mut segments = Vec::new();
    for segment in document.segments() {
        let (Some(part), Some(text)) = (overlap(segment.range(), keep), kept_text(segment, keep))
        else {
            continue;
        };
        let range = moved(part);
        let last = SamplePosition(range.end().0 - 1);
        let chars = segment.chars()[text]
            .iter()
            .map(|c| {
                let alignment = c.alignment.map(|a| {
                    let at = SamplePosition(a.start.0.saturating_sub(zero));
                    CharAlignment::at(at.clamp(range.start(), last).0)
                });
                c.clone().with_alignment(alignment)
            })
            .collect();
        // 発話の一部だけに重なっていた Chunk が範囲の外で消えたら、発話の残りに合わせて残す。
        if !chunks.iter().any(|c| c.range.intersects(&range)) {
            let gone = document.chunks_intersecting(segment.range());
            let gone = gone.iter().find(|l| chunks.iter().all(|c| c.id != l.id));
            let Some(mut chunk) = gone.copied() else {
                continue;
            };
            chunk.range = range;
            chunks.push(chunk);
        }
        segments.push(Arc::new(segment.with_range(range).with_chars(chars)?));
    }
    document.with_parts(chunks, segments, document.lineage().to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{ChunkId, IdSource, SegmentId};
    use crate::testing::SequentialIdSource;
    use crate::timeline::SampleRate;
    use crate::transcript::{Chunk, TimePrecision, TranscriptChar};

    fn range(start: u64, end: u64) -> SampleRange {
        SampleRange::new(start, end).unwrap()
    }

    /// 100 サンプルごとに 1 文字の発話 3 つ（「あいう」[0,300)・「かきく」[300,600)・「さしす」[700,1000)）。
    /// 真ん中の文字には時刻が無い。Chunk は前の 2 つで 1 つ、後ろで 1 つ。
    fn document() -> TranscriptDocument {
        let mut ids = SequentialIdSource::default();
        let mut id = || ids.new_id(&|_| false);
        let chunks = vec![
            Chunk {
                id: ChunkId(id()),
                range: range(0, 650),
            },
            Chunk {
                id: ChunkId(id()),
                range: range(650, 1000),
            },
        ];
        let segments = [("あいう", 0), ("かきく", 300), ("さしす", 700)]
            .into_iter()
            .map(|(text, start)| {
                let chars = text
                    .chars()
                    .zip(0_u64..)
                    .map(|(c, i)| {
                        let at = (i != 1).then(|| CharAlignment::at(start + i * 100));
                        TranscriptChar::new(c.to_string()).with_alignment(at)
                    })
                    .collect();
                let range = range(start, start + 300);
                Arc::new(
                    Segment::new(SegmentId(id()), range, chars, TimePrecision::Segment, None)
                        .unwrap(),
                )
            })
            .collect();
        TranscriptDocument::new(
            SampleRate::new(16_000).unwrap(),
            chunks,
            segments,
            Vec::new(),
        )
        .unwrap()
    }

    fn shown(document: &TranscriptDocument) -> Vec<(String, u64, u64)> {
        let segments = document.segments().iter();
        segments
            .map(|s| (s.text().to_owned(), s.range().start().0, s.range().end().0))
            .collect()
    }

    #[test]
    fn 前後を除いて時刻を数え直す() {
        let cut = trimmed(&document(), range(150, 800)).unwrap();
        // 「い」は時刻が無いので「あ」と一緒に除く。「し」は「さ」と一緒に残る。
        let expected = [("う", 0, 150), ("かきく", 150, 450), ("さし", 550, 650)];
        assert_eq!(
            shown(&cut),
            expected.map(|(text, start, end)| (text.to_owned(), start, end))
        );
        let chunks: Vec<_> = cut.chunks().iter().map(|c| c.range).collect();
        assert_eq!(chunks, [range(0, 500), range(500, 650)]);
        let times: Vec<_> = cut.segments()[1]
            .chars()
            .iter()
            .map(|c| c.alignment)
            .collect();
        assert_eq!(
            times,
            [
                Some(CharAlignment::at(150)),
                None,
                Some(CharAlignment::at(350))
            ]
        );
        assert_eq!(cut.segments()[1].id(), document().segments()[1].id());
    }

    #[test]
    fn 全体を残せば変わらず外の発話は消える() {
        let whole = document();
        let same = trimmed(&whole, range(0, 1000)).unwrap();
        assert_eq!(shown(&same), shown(&whole));
        assert_eq!(kept_text(&whole.segments()[0], range(300, 1000)), None);
        assert_eq!(shown(&trimmed(&whole, range(600, 700)).unwrap()), []);
    }

    #[test]
    fn 残った発話のチャンクが外なら発話に合わせて残す() {
        let whole = document();
        let mut chunks = whole.chunks().to_vec();
        chunks[1].range = range(650, 750);
        let whole = whole
            .with_parts(chunks, whole.segments().to_vec(), Vec::new())
            .unwrap();
        let cut = trimmed(&whole, range(800, 1000)).unwrap();
        assert_eq!(shown(&cut), [("す".to_owned(), 0, 200)]);
        assert_eq!(cut.chunks()[0].range, range(0, 200));
    }
}
