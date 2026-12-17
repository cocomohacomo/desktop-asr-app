# Chunk–Segment validation benchmark

## Purpose

Measure the lookup kernel used by TranscriptDocument::new: the previous full linear scan and the current binary search over sorted, non-overlapping Chunk ranges. This is a microbenchmark of the range lookup only, not a measurement of full document construction or end-to-end ASR throughput.

## Run

```sh
cargo bench -p domain --bench chunk_validation
```

The benchmark runs with 256 sorted, non-overlapping Chunks and 10k, 100k, and 500k Segment ranges. Every Segment intersects only the final Chunk, intentionally exercising the worst case for the old linear scan. Each algorithm is measured three times and the median nanoseconds per lookup is printed. Inputs are constructed outside the timed region.

## Interpretation

- Linear scan: O(S × C) for S Segment lookups and C Chunks.
- Binary search: O(S log C), with O(1) auxiliary lookup memory.
- Results depend on CPU, compiler, optimization settings, and background load. Compare both algorithms on the same machine and toolchain.
- This benchmark does not include TranscriptDocument::new allocations, ID validation, sorting, or HashMap construction. Do not present it as an end-to-end document-construction speedup.
- No measured results are checked into this document yet. Record machine/OS, Rust version, and raw output when run on a controlled development machine.

## Follow-up

If lookup-only measurements confirm the expected scaling, add a separate full-constructor benchmark with identical validation and allocation costs before making product-level performance claims.
