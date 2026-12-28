//! 編集操作の応答の計測（W2-7: PERF-002/003, MEM-001/003 の手掛かり）。
//!
//! `cargo run --release -p app-core --example edit_bench [発話数...]`（既定 10000 50000 100000）
//! 発話数ぶんの文書を Core に持たせ、文書の中ほどの発話に対する操作を各 N 回行い、
//! 最初の WARMUP 回を捨て、1 回あたりの p50・p95・p99・最大を出す（最近順位法。SLO の p95 と比べる）。
//! 回数は `EDIT_BENCH_REPEAT`（既定 1 万発話 1000 回・それ以上 200 回）。音声・ASR は使わない。

use std::time::{Duration, Instant};

use app_core::Core;
use contract::{AssignSpeakerTarget, Command, CommandResult, Id16, TextOp, TextPos, TextSpan};
use domain::testing::{SequentialIdSource, aligned, chunk, doc};

/// 測る前に捨てる回数（キャッシュ・割り当ての立ち上がりを除く）。
const WARMUP: usize = 10;

/// 測る回数。`EDIT_BENCH_REPEAT` で上書き。既定は 1 万発話で 1000 回、それより大きい文書で 200 回。
fn repeat_for(segment_count: u32) -> usize {
    std::env::var("EDIT_BENCH_REPEAT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(if segment_count <= 10_000 { 1000 } else { 200 })
}

fn id(value: impl std::fmt::Display) -> Id16 {
    Id16(value.to_string())
}

fn stats(mut samples: Vec<Duration>) -> String {
    let mut samples = samples.split_off(WARMUP.min(samples.len()));
    samples.sort();
    let rank = |p: usize| samples[(samples.len() * p).div_ceil(100).max(1) - 1];
    let max = samples[samples.len() - 1];
    format!(
        "n={:<5} p50 {:>10.3?}  p95 {:>10.3?}  p99 {:>10.3?}  最大 {max:>10.3?}",
        samples.len(),
        rank(50),
        rank(95),
        rank(99)
    )
}

fn run(core: &mut Core, command: &Command) -> Duration {
    let started = Instant::now();
    let (result, events) = core.execute(command);
    let elapsed = started.elapsed();
    assert_eq!(result, CommandResult::Accepted, "{command:?}");
    std::hint::black_box(events);
    elapsed
}

fn document(segment_count: u32) -> (domain::TranscriptDocument, u32) {
    let chunk_count = (segment_count / 20).max(1);
    let chunk_len = 16_000 * 30;
    let chunks = (0..chunk_count)
        .map(|n| {
            chunk(
                n + 1,
                u64::from(n) * chunk_len,
                u64::from(n + 1) * chunk_len,
            )
        })
        .collect();
    let step = u64::from(chunk_count) * chunk_len / u64::from(segment_count);
    let segments = (0..segment_count)
        .map(|n| {
            aligned(
                chunk_count + 1 + n,
                u64::from(n) * step,
                u64::from(n + 1) * step,
                "今日は晴れです",
                None,
            )
        })
        .collect();
    (doc(chunks, segments), chunk_count)
}

#[allow(clippy::too_many_lines)] // 操作ごとの計測を順に並べる
fn bench(segment_count: u32) {
    let (document, chunk_count) = document(segment_count);
    let started = Instant::now();
    let mut core = Core::new(
        document,
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    let load = started.elapsed();
    let middle = segment_count as usize / 2;
    let rounds = WARMUP + repeat_for(segment_count);

    let mut edit = Vec::new();
    let mut undo = Vec::new();
    let mut redo = Vec::new();
    for _ in 0..rounds {
        let segment = core.document().segments()[middle].id();
        let rev = core.revision();
        edit.push(run(
            &mut core,
            &Command::CommitSegmentEdit {
                base_doc_revision: rev,
                ops: vec![TextOp::Insert {
                    at: TextPos {
                        segment_id: id(segment),
                        offset: 0,
                    },
                    text: "あ".into(),
                }],
            },
        ));
        undo.push(run(&mut core, &Command::Undo));
        redo.push(run(&mut core, &Command::Redo));
    }

    let mut split = Vec::new();
    let mut merge = Vec::new();
    for _ in 0..rounds {
        let segment = core.document().segments()[middle + 1].id();
        let rev = core.revision();
        split.push(run(
            &mut core,
            &Command::SplitSegment {
                base_doc_revision: rev,
                at: TextPos {
                    segment_id: id(segment),
                    offset: 2,
                },
            },
        ));
        let pair = &core.document().segments()[middle + 1..middle + 3];
        let ids = pair.iter().map(|s| id(s.id())).collect();
        let rev = core.revision();
        merge.push(run(
            &mut core,
            &Command::MergeSegments {
                base_doc_revision: rev,
                segment_ids: ids,
                join_chunks: None,
            },
        ));
    }

    let mut speaker = Vec::new();
    for _ in 0..rounds {
        let segment = core.document().segments()[middle].id();
        let rev = core.revision();
        speaker.push(run(
            &mut core,
            &Command::AssignSpeaker {
                base_doc_revision: rev,
                target: AssignSpeakerTarget::Segments {
                    segment_ids: vec![id(segment)],
                },
                speaker_id: None,
            },
        ));
    }

    // 全発話の一括置換（検索と置換の「すべて置換」）。1 回が重いので 3 回の最短だけを見る。
    let replace_all = (0..3)
        .map(|n| {
            let ops = core
                .document()
                .segments()
                .iter()
                .map(|s| TextOp::Replace {
                    range: TextSpan {
                        start: TextPos {
                            segment_id: id(s.id()),
                            offset: 1,
                        },
                        end: TextPos {
                            segment_id: id(s.id()),
                            offset: 2,
                        },
                    },
                    text: if n % 2 == 0 { "雨" } else { "日" }.into(),
                })
                .collect();
            let base_doc_revision = core.revision();
            run(
                &mut core,
                &Command::ReplaceInSegments {
                    base_doc_revision,
                    ops,
                },
            )
        })
        .min()
        .unwrap_or_default();

    let mut snapshot = Vec::new();
    for _ in 0..WARMUP + 20 {
        snapshot.push(run(&mut core, &Command::GetDocumentSnapshot));
    }

    println!("発話 {segment_count}・チャンク {chunk_count}（Core の作成 {load:.3?}）");
    println!("  本文の編集          {}", stats(edit));
    println!("  Undo                {}", stats(undo));
    println!("  Redo                {}", stats(redo));
    println!("  発話の分割          {}", stats(split));
    println!("  発話の結合          {}", stats(merge));
    println!("  話者の割り当て      {}", stats(speaker));
    println!("  全発話の一括置換    {replace_all:.3?}（1 回）");
    println!("  文書全体の取得      {}", stats(snapshot));
}

fn main() {
    let counts: Vec<u32> = std::env::args()
        .skip(1)
        .map(|a| a.parse().expect("発話数"))
        .collect();
    let counts = if counts.is_empty() {
        vec![10_000, 50_000, 100_000]
    } else {
        counts
    };
    for count in counts {
        bench(count);
    }
}
