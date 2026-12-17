//! Chunk–Segment交差判定の旧線形探索と二分探索を比較するマイクロベンチマーク。
//!
//! 実行: cargo bench -p domain --bench chunk_validation
//! 各Segmentは最後のChunkにのみ交差するため、線形探索の最悪側を測る。

use std::hint::black_box;
use std::time::Instant;

use domain::SampleRange;

const CHUNK_COUNT: usize = 256;
const SAMPLE_COUNT: usize = 3;
const SEGMENT_COUNTS: [usize; 3] = [10_000, 100_000, 500_000];

fn linear_lookup(chunks: &[SampleRange], range: SampleRange) -> bool {
    chunks.iter().any(|chunk| chunk.intersects(&range))
}

fn binary_lookup(chunks: &[SampleRange], range: SampleRange) -> bool {
    let first_possible = chunks.partition_point(|chunk| chunk.end() <= range.start());
    chunks
        .get(first_possible)
        .is_some_and(|chunk| chunk.intersects(&range))
}

fn measure<F>(chunks: &[SampleRange], segments: &[SampleRange], mut lookup: F) -> u128
where
    F: FnMut(&[SampleRange], SampleRange) -> bool,
{
    let started = Instant::now();
    let mut matched = 0_u64;
    for range in segments.iter().copied() {
        matched += u64::from(lookup(black_box(chunks), black_box(range)));
    }
    black_box(matched);
    let segment_count =
        u128::try_from(segments.len()).expect("segment count fits u128");
    started.elapsed().as_nanos() / segment_count
}

fn median_ns_per_lookup<F>(chunks: &[SampleRange], segments: &[SampleRange], lookup: F) -> u128
where
    F: FnMut(&[SampleRange], SampleRange) -> bool + Copy,
{
    let mut samples = [0_u128; SAMPLE_COUNT];
    for sample in &mut samples {
        *sample = measure(chunks, segments, lookup);
    }
    samples.sort_unstable();
    samples[SAMPLE_COUNT / 2]
}

fn main() {
    let chunks: Vec<_> = (0..CHUNK_COUNT)
        .map(|index| {
            let start = u64::try_from(index).expect("chunk index fits u64") * 1_000;
            SampleRange::new(start, start + 1_000).expect("non-empty chunk range")
        })
        .collect();

    println!("Chunk–Segment validation lookup microbenchmark");
    println!("chunks={CHUNK_COUNT}, samples={SAMPLE_COUNT}, hit=last chunk (linear worst case)");
    println!("segments | linear ns/lookup | binary ns/lookup | speedup");

    for count in SEGMENT_COUNTS {
        let last_chunk_start =
            u64::try_from(CHUNK_COUNT - 1).expect("chunk index fits u64") * 1_000;
        let segments: Vec<_> = (0..count)
            .map(|index| {
                let offset = u64::try_from(index % 100).expect("offset fits u64");
                let start = last_chunk_start + offset;
                SampleRange::new(start, last_chunk_start + 900).expect("non-empty segment range")
            })
            .collect();

        let linear = median_ns_per_lookup(&chunks, &segments, linear_lookup);
        let binary = median_ns_per_lookup(&chunks, &segments, binary_lookup);
        let speedup = linear / binary.max(1);
        println!("{count:>8} | {linear:>16} | {binary:>15} | {speedup:>7}x");
    }
}
