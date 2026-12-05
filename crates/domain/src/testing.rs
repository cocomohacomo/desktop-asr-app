//! テスト用の文書組み立てヘルパー（`test-support` 機能でのみ有効）。

use std::sync::Arc;

use crate::ids::{ChunkId, ID_LENGTH, Id16, IdSource, SegmentId, SpeakerId};
use crate::text;
use crate::timeline::{SampleRange, SampleRate};
use crate::transcript::{
    CharAlignment, Chunk, Segment, TimePrecision, TranscriptChar, TranscriptDocument,
};

/// 決定的なIDを返すテスト用ID供給源（`n000…001`, `n000…002`, …）。
#[derive(Debug, Default)]
pub struct SequentialIdSource {
    next: u64,
}

impl IdSource for SequentialIdSource {
    fn new_id(&mut self, is_taken: &dyn Fn(Id16) -> bool) -> Id16 {
        loop {
            self.next += 1;
            let id = Id16::parse(&format!("n{:0width$}", self.next, width = ID_LENGTH - 1))
                .expect("有効なID");
            if !is_taken(id) {
                return id;
            }
        }
    }
}

pub fn rate() -> SampleRate {
    SampleRate::new(16_000).expect("非ゼロ")
}

pub fn range(start: u64, end: u64) -> SampleRange {
    SampleRange::new(start, end).expect("有効な範囲")
}

pub fn c(n: u32) -> ChunkId {
    ChunkId::parse(&format!("c{n:015}")).expect("有効なID")
}

pub fn s(n: u32) -> SegmentId {
    SegmentId::parse(&format!("s{n:015}")).expect("有効なID")
}

/// 同じ文字16個の話者ID（例: `sp('a')` = `aaaaaaaaaaaaaaaa`）。
pub fn sp(name: char) -> SpeakerId {
    SpeakerId::parse(&name.to_string().repeat(ID_LENGTH)).expect("有効なID")
}

pub fn chunk(n: u32, start: u64, end: u64) -> Chunk {
    Chunk {
        id: c(n),
        range: range(start, end),
    }
}

pub fn seg(
    n: u32,
    start: u64,
    end: u64,
    text_value: &str,
    speaker: Option<SpeakerId>,
) -> Arc<Segment> {
    Arc::new(
        Segment::from_text(
            s(n),
            range(start, end),
            text_value,
            speaker,
            TimePrecision::Segment,
            None,
        )
        .expect("有効なSegment"),
    )
}

/// 各文字に等間隔の文字時刻を付けたSegment（テスト用。製品コードでは推測で時刻を付けない）。
pub fn aligned(
    n: u32,
    start: u64,
    end: u64,
    text_value: &str,
    speaker: Option<SpeakerId>,
) -> Arc<Segment> {
    let clusters = text::graphemes(text_value);
    let step = (end - start) / clusters.len() as u64;
    let chars = clusters
        .iter()
        .enumerate()
        .map(|(i, g)| {
            TranscriptChar::new(*g)
                .with_alignment(Some(CharAlignment::at(start + i as u64 * step)))
                .with_speaker(speaker)
        })
        .collect();
    Arc::new(
        Segment::new(s(n), range(start, end), chars, TimePrecision::Segment, None)
            .expect("有効なSegment"),
    )
}

/// 部分ごとに話者を指定したSegment（文字時刻なし）。
pub fn with_speakers(
    n: u32,
    start: u64,
    end: u64,
    parts: &[(&str, Option<SpeakerId>)],
) -> Arc<Segment> {
    let chars = parts
        .iter()
        .flat_map(|(t, speaker)| {
            text::graphemes(t)
                .into_iter()
                .map(|g| TranscriptChar::new(g).with_speaker(*speaker))
        })
        .collect();
    Arc::new(
        Segment::new(s(n), range(start, end), chars, TimePrecision::Segment, None)
            .expect("有効なSegment"),
    )
}

pub fn doc(chunks: Vec<Chunk>, segments: Vec<Arc<Segment>>) -> TranscriptDocument {
    TranscriptDocument::new(rate(), chunks, segments, Vec::new()).expect("有効な文書")
}

/// Chunk 1: `[0,16000)` / Chunk 2: `[16000,32000)` に Segment 1〜3 を置いた標準文書。
///
/// S1「こんにちは」(a) `[0,8000)` / S2「今日は」(b) `[8000,20000)` / S3「晴れです」(a) `[20000,32000)`
pub fn standard() -> TranscriptDocument {
    doc(
        vec![chunk(1, 0, 16_000), chunk(2, 16_000, 32_000)],
        vec![
            seg(1, 0, 8_000, "こんにちは", Some(sp('a'))),
            seg(2, 8_000, 20_000, "今日は", Some(sp('b'))),
            seg(3, 20_000, 32_000, "晴れです", Some(sp('a'))),
        ],
    )
}

/// Segmentの本文を `|` で連結した文字列。
pub fn texts(document: &TranscriptDocument) -> String {
    document
        .segments()
        .iter()
        .map(|s| s.text())
        .collect::<Vec<_>>()
        .join("|")
}
