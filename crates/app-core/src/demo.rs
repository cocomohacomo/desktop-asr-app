//! 音声の取り込み（P2）・ASR連携（P3）ができるまで、アプリの骨格を動かすための見本文書。
//!
//! 製品の動作には使わない。値は表示確認用の作り物で、音声データは伴わない。

use std::sync::Arc;

use domain::{
    CharAlignment, Chunk, ChunkId, SampleRange, SampleRate, Segment, SegmentId, SpeakerId,
    TimePrecision, TranscriptChar, TranscriptDocument, text,
};

use crate::core::SpeakerEntry;

fn chunk(n: u32, start: u64, end: u64) -> Chunk {
    Chunk {
        id: ChunkId::parse(&format!("democ{n:011}")).expect("有効なID"),
        range: SampleRange::new(start, end).expect("有効な範囲"),
    }
}

fn speaker(name: char) -> SpeakerId {
    SpeakerId::parse(&format!("demosp{}", name.to_string().repeat(10))).expect("有効なID")
}

/// 文字時刻つきのSegment（時刻は表示確認用に等間隔で置いた作り物）。
fn segment(n: u32, start: u64, end: u64, parts: &[(&str, char)]) -> Arc<Segment> {
    let clusters: Vec<(&str, char)> = parts
        .iter()
        .flat_map(|(t, who)| text::graphemes(t).into_iter().map(move |g| (g, *who)))
        .collect();
    let step = (end - start) / clusters.len() as u64;
    let chars = clusters
        .iter()
        .enumerate()
        .map(|(i, (g, who))| {
            TranscriptChar::new(*g)
                .with_alignment(Some(CharAlignment::at(start + i as u64 * step)))
                .with_speaker(Some(speaker(*who)))
        })
        .collect();
    Arc::new(
        Segment::new(
            SegmentId::parse(&format!("demos{n:011}")).expect("有効なID"),
            SampleRange::new(start, end).expect("有効な範囲"),
            chars,
            TimePrecision::Segment,
            Some("ja".into()),
        )
        .expect("有効なSegment"),
    )
}

/// 16kHz・約40秒分の見本。2話者、複数話者の結合Segment、Chunk精度のSegmentを含む。
pub fn document() -> (TranscriptDocument, Vec<SpeakerEntry>) {
    const S: u64 = 16_000;
    let chunks = vec![
        chunk(1, 0, 10 * S),
        chunk(2, 10 * S, 20 * S),
        chunk(3, 20 * S, 30 * S),
        chunk(4, 30 * S, 40 * S),
    ];
    let fallback = Segment::from_text(
        SegmentId::parse("demos00000000005").expect("有効なID"),
        SampleRange::new(30 * S, 40 * S).expect("有効な範囲"),
        "ここは文字時刻のない区間です",
        Some(speaker('b')),
        TimePrecision::ChunkFallback,
        Some("ja".into()),
    )
    .expect("有効なSegment");
    let segments = vec![
        segment(1, 0, 4 * S, &[("本日の打ち合わせを始めます。", 'a')]),
        segment(
            2,
            4 * S,
            12 * S,
            &[("よろしくお願いします。まず前回の確認からです。", 'b')],
        ),
        segment(
            3,
            12 * S,
            22 * S,
            &[
                ("資料は共有済みですね。", 'a'),
                ("はい、昨日送りました。", 'b'),
            ],
        ),
        segment(4, 22 * S, 30 * S, &[("では議題に入りましょう。", 'a')]),
        Arc::new(fallback),
    ];
    let document = TranscriptDocument::new(
        SampleRate::new(16_000).expect("非ゼロ"),
        chunks,
        segments,
        Vec::new(),
    )
    .expect("見本文書は不変条件を満たす");
    let speakers = vec![
        SpeakerEntry {
            id: speaker('a'),
            name: "話者A".into(),
            role: None,
        },
        SpeakerEntry {
            id: speaker('b'),
            name: "話者B".into(),
            role: None,
        },
    ];
    (document, speakers)
}
