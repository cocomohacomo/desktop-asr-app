# GPT Product-Level Review Remediation (2026-12-17)

## Scope and baseline

- Repository: `cocomohacomo/desktop-asr-app`
- Review baseline: `7a667515671ed68944ab331d66762ef055032689` (main)
- Branch: `fix/gpt-product-review-remediation-20261217`
- Review type: static product-level source review.
- No UI source changes.
- No physical-device, Windows power-loss, large-scale RSS, or real distribution-DLL validation was performed.
- This document is a remediation specification and status ledger. It does not claim that the code fixes below have been implemented.

## Current CI baseline

The latest main commit has successful CI runs:
- `50069077791`: success
- `50069072670`: success

This establishes a green baseline only. It does not validate the failure modes listed below.

## Findings and required remediation

### P1

#### GPT-MEM-002A: Actor mailbox remains unbounded

- Files: `crates/app-core/src/actor.rs`
- Evidence: `send_asr` still hands ASR deliveries to an unbounded `std::sync::mpsc::Sender<Message>`. `AsrMailboxMetrics` observes pending count and estimated bytes but does not enforce a capacity.
- Impact: EventPump's bounded queue can drain into an unbounded Actor mailbox. End-to-end retained ASR payload memory therefore remains unbounded under a slow Actor.
- Required fix:
  1. Preserve a durable journal receipt before acknowledging lossless ASR events.
  2. Replace the unbounded in-memory handoff with a bounded wake-up/sequence mechanism backed by the existing journal, or another design with a hard memory bound.
  3. Do not block the EventPump handler on a bounded Actor queue if the Actor may itself wait for EventPump drain.
  4. Keep Final/semantic events lossless and ordered; make Partial coalescing explicit.
  5. Define behavior for journal disk-full, journal write failure, Actor shutdown, and replay.
- Required tests: slow Actor, sustained producer overload, queue cap, journal replay, Final ordering/no loss/no duplication, shutdown while full, journal-full failure.
- Acceptance: bounded resident queue with durable replay semantics; metrics must distinguish queued, journaled, applied, and replayed events.

#### GPT-ROBUST-002: EventPump producer backpressure can deadlock shutdown

- Files: `crates/events/src/pump.rs`, `crates/asr-adapter/src/live.rs`
- Evidence: EventPump producers may block while the bounded queue is full. The LiveEngine shutdown path joins the engine worker before closing the EventPump. A worker blocked in `post` cannot exit until capacity is released or the pump is closed, while close occurs after join.
- Impact: shutdown can wait indefinitely when the handler stalls while the queue is full.
- Required fix:
  1. Introduce an explicit shutdown state machine: stop accepting native callbacks, request producer cancellation, close/wake blocked posters, drain already accepted durable events, then join workers.
  2. Ensure close/cancel wakes every blocked producer.
  3. Use a bounded timeout only as a final containment mechanism; do not silently discard accepted Final events on timeout.
  4. Make repeated shutdown idempotent.
- Required tests: full queue + blocked poster + shutdown; slow handler; handler panic; repeated shutdown; callback racing with shutdown; Final durability across drain.

#### GPT-ROBUST-001A: .vdoc fingerprint does not cover the complete ZIP central directory

- Files: `crates/vdoc/src/read.rs`, `crates/vdoc/src/write.rs`
- Evidence: FileStamp hashes only the final 64 KiB. ZIP central directories may exceed this size, particularly with the configured entry-count and filename limits. A same-size mutation to an earlier central-directory entry can be missed if mtime is preserved; this is especially relevant on platforms without a stable file identity.
- Impact: external modifications can evade conflict detection and be overwritten.
- Required fix:
  1. Locate and validate EOCD/ZIP64 structures.
  2. Hash the complete central-directory byte range, not a fixed tail window.
  3. Validate offsets and lengths with checked arithmetic and reject malformed/truncated archives.
  4. Keep the fingerprint cost bounded by archive metadata size, not audio payload size.
  5. Document any filesystem identity fallback and its limitations.
- Required tests: central directory >64 KiB; same-size mutation of an early entry with mtime restored; ZIP64; truncated EOCD; invalid offsets; atomic replacement; delete/recreate.

#### GPT-PERF-002A: chunk projection performs repeated linear segment scans

- Files: `crates/app-core/src/projection.rs`, `crates/domain/src/transcript/document.rs`
- Evidence: chunk projection obtains segments for each chunk, and representative-speaker calculation obtains the same chunk segments again. `segments_of` linearly scans the segment collection.
- Impact: projection can approach O(chunks × segments), with repeated temporary Vec allocations and Arc clones during recognition/edit updates.
- Required fix:
  1. Build chunk-to-segment ranges/groups in one pass, using the document's established ordering invariants.
  2. Reuse the grouped view for both segment projection and representative speaker aggregation.
  3. Avoid retaining redundant indexes unless measured memory cost is justified.
  4. Preserve behavior for empty chunks, equal timestamps, missing speaker, and malformed ordering.
- Required tests: equivalence against the current implementation; randomized document fixtures; empty and boundary cases.
- Required benchmarks: 10k/100k/500k segments and representative chunk counts; record allocations and latency.

#### GPT-ROBUST-004A: Windows .gaps parent-directory durability is reported as success without a sync

- File: `crates/audio/src/recorder.rs`
- Evidence: the non-Unix `sync_gap_parent` implementation returns `Ok(())` without issuing a Windows directory-entry durability operation.
- Impact: a successful result may overstate persistence guarantees. After power loss, PCM and gap metadata can diverge.
- Required fix:
  1. Implement the strongest supported Windows flush/durability operation using a reviewed Windows API path, or explicitly represent the operation as unsupported/unconfirmed.
  2. Never return a success status that implies a guarantee the platform did not provide.
  3. Document the exact durability contract and fallback behavior.
- Required tests: Windows-specific API tests and fault injection. Power-loss/reboot durability remains a device acceptance item.

### P2

#### GPT-MEM-001A: TranscriptDocument snapshots still clone Vec storage

- File: `crates/domain/src/transcript/document.rs`
- Evidence: immutable indexes are Arc-shared, but the document's primary `chunks`, `segments`, and `lineage` Vec storage remains owned by each cloned document.
- Impact: retaining many revisions can duplicate pointer arrays and increase peak memory even when the immutable indexes are shared.
- Required fix: evaluate Arc-backed slices/Vecs or persistent/COW storage for the primary collections. Preserve mutation ergonomics and avoid introducing per-item Arc indirection without measurements.
- Required tests: clone sharing, mutation isolation, serialization equality, ordering/index consistency.
- Required benchmark: RSS/allocation for 10k/100k/500k segments and 64 retained revisions.

#### GPT-MEM-003A: Undo byte accounting omits nested heap allocations

- File: `crates/editing/src/undo.rs`
- Evidence: the history estimate counts the inline size of generic extra payloads but not heap allocations owned by nested Vec/String data (including speaker operations).
- Impact: the advertised byte budget is not a hard bound for entries containing heap-backed payloads.
- Required fix: add a payload-size accounting contract (trait or explicit estimator for supported operation types), including nested Vec/String capacities or a conservative serialized-size estimate. Define handling for one entry larger than the entire budget.
- Required tests: large speaker merge/delete histories, nested strings, oversized single entry, undo/redo eviction symmetry.
- Required benchmark: compare estimate against measured retained memory and clearly label allocator overhead not captured.

#### GPT-ROBUST-003A: EventPump thread creation can still panic

- File: `crates/events/src/pump.rs` and callers
- Evidence: EventPump worker thread creation uses `expect`; LiveEngine constructs the pump before spawning the engine worker.
- Impact: resource exhaustion can panic during startup despite LiveEngine's Result-based worker spawn.
- Required fix: make EventPump construction return Result; propagate the error through LiveEngine and factory call sites; guarantee partial initialization cleanup.
- Required tests: injected EventPump spawn failure; injected engine worker spawn failure; no leaked thread/handler; normal and repeated shutdown.

#### GPT-CHANGE-001: DocumentChange chunk comparison is quadratic

- File: `crates/editing/src/change.rs`
- Evidence: chunk membership checks use Vec::contains inside filters.
- Impact: O(C²) comparisons for C chunks, potentially repeated during edit application.
- Required fix: use a HashSet/ID map or ordered merge where it improves measured performance; preserve deterministic output ordering.
- Required tests: equivalence/property tests for additions/removals/reorders/duplicate IDs; benchmark increasing chunk counts.

#### GPT-FFI-001: Native event/audio payload metadata needs explicit validation

- Files: `crates/asr-adapter/src/event.rs`, `crates/asr-adapter/src/library.rs`
- Evidence: native char count is used to form a slice without an explicit product-level maximum; audio metadata defaults invalid channel/frame/sample-rate values rather than consistently rejecting malformed payloads; frame × channel arithmetic needs checked overflow handling.
- Impact: malformed or buggy native DLL metadata can cause excessive allocation, invalid slice construction, overflow, or silent reinterpretation of invalid audio.
- Required fix:
  1. Define maximum event text/character-time payload sizes and validate before slice construction/copy.
  2. Validate pointer/count pairs (including null pointer with nonzero count).
  3. Validate channels, sample rate, frames, and checked frame×channel multiplication; reject invalid metadata rather than substituting plausible defaults.
  4. Keep the unsafe block small and document the native ABI preconditions.
- Required tests: null/non-null pointer combinations, zero/oversized counts, overflow, invalid channel/rate/frame values, valid boundary payloads, malformed native event injection.

## Previously identified items that must not be reopened without new evidence

The following items were already reported as implemented on main or as measurement-only. Verify current code before changing them:
- PERF-001 and PERF-003: implementation reportedly complete; performance measurements remain.
- ROBUST-003: LiveEngine worker spawn reportedly returns Result, but EventPump spawn still needs the separate fix above.
- TYPE-001 and TYPE-002: contract changes reportedly implemented; UI integration/device boundary verification remains.
- ABI-001: partial ABI checks reportedly implemented; real distribution DLL and C-side static_assert remain.
- MEM-002: EventPump has a bounded queue, but this does not solve the unbounded Actor mailbox or the shutdown ordering issue above.
- ROBUST-001: the fixed-tail fingerprint was added, but its coverage is incomplete as described above.

## Implementation order

1. GPT-ROBUST-002 shutdown protocol and GPT-ROBUST-003A fallible EventPump creation (shared lifecycle surface).
2. GPT-MEM-002A durable bounded Actor handoff (coordinate with the shutdown protocol).
3. GPT-ROBUST-001A complete central-directory fingerprint.
4. GPT-PERF-002A one-pass chunk projection.
5. GPT-MEM-003A accurate undo payload accounting.
6. GPT-MEM-001A shared primary document storage, only after benchmark baseline.
7. GPT-FFI-001 native boundary validation.
8. GPT-CHANGE-001 chunk diff complexity.
9. GPT-ROBUST-004A Windows durability contract and implementation.
10. Run full multi-pass review and all CI workflows; retain device-only acceptance items as open.

## Cross-cutting acceptance gates

- No UI files changed.
- No loss, duplication, or reordering of durable Final events.
- Every bounded queue has a documented full-capacity policy and shutdown wake-up behavior.
- Every unsafe FFI slice has validated pointer/count bounds before construction.
- No arithmetic on untrusted native metadata without checked operations.
- No performance claim without before/after benchmark data and environment details.
- Ubuntu Rust, Windows Rust, Frontend, formatting, Clippy, and relevant tests all pass.
- Device-only items remain explicitly open until measured on target hardware.

## Execution status

This commit records the independent review findings and actionable remediation contract only. Product code fixes have not been committed in this branch yet. Do not treat this document commit as remediation completion.

## Remediation progress (Claude, main)

| Item | Status | Commit | Notes / remaining |
|---|---|---|---|
| GPT-ROBUST-002 | Implemented | 2e717c2 | `EventPump::begin_shutdown` releases producers blocked on capacity (they are accepted, never dropped) before `LiveEngine::stop` joins the engine worker; then `close_within(10 s)` waits for delivery and, only as containment, detaches the delivery thread (accepted events are still delivered when the handler resumes). `stop` is idempotent. Tests: `begin_shutdown_releases_blocked_producers_without_dropping_events`, `close_wakes_blocked_producers_with_false`, `close_within_*`. Device: shutdown under a stalled UI. |
| GPT-ROBUST-003A | Implemented | 2e717c2 | `EventPump::{new,new_with_size,with_limits}` return `io::Result`; `LiveEngine::spawn` maps the failure to `AsrError::Create`. Injected failure test in `events` and a real-library test (`pump_spawn_failure_with_real_library_is_an_error`, passed locally with the 0.20.0 library). |
| GPT-MEM-002A | Implemented | 2e717c2 | ASR deliveries go to an ordered `AsrLane`; the Actor mpsc holds at most one `AsrWake`, sent under the lane lock (ordering with later messages such as `JobFinished` is preserved). Resident payloads are bounded by `AsrLaneLimits` (1024 items / 8 MiB). Above the bound, journaled semantic events drop their payload and keep the receipt; the Actor reads them back with `DurableEventJournal::read_record_at` (same writer handle, forward cursor). Partials replace the previous Partial and are dropped when full (`partial_coalesced`). The producer never blocks, so the Actor waiting on EventPump drain cannot deadlock. Non-journaled paths (rerecognition, control notices) stay resident: they are bounded by the job length. Metrics: `spilled`, `replayed`, `partial_coalesced`, `resident`, `resident_payload_bytes`. Journal write failure keeps the existing behaviour (explicit `Failed` delivery, job stops). Remaining: overload measurement on a device. |
| GPT-ROBUST-001A | Implemented | e935b63 | `FileStamp.directory_sha256` hashes from the start of the central directory to EOF (ZIP64 records, EOCD, comment). The start is derived from EOCD / ZIP64 EOCD with checked arithmetic; truncated EOCD, out-of-range ZIP64 locator, offset after the actual directory, entry/size mismatch and directories over 64 MiB are `InvalidData` (`NotVdoc` on open, `Conflict` on save). Cost is the metadata size only. Tests: same-size mutation of an early entry with mtime restored and a >64 KiB directory; synthetic ZIP64; prefixed data; truncation/invalid offsets. Identity fallback: Windows has no `(dev, inode)`, so replacement is detected by len/mtime/directory hash (any content change alters a CRC32). |
| GPT-PERF-002A | Implemented | e935b63 | `TranscriptDocument::chunk_summaries` walks segments once (binary search into the sorted, non-overlapping chunks) and yields `has_segments` + representative speaker for every chunk; `chunk_views` uses it. Equivalence: 200 randomized documents vs. `segments_of`/`representative_speaker_of`. Release-build timing (this container, x86-64 Linux, `chunk要約の計測`): 10k seg/500 chunks 11.1 ms → 0.83 ms; 100k/2,000 2.17 s → 8.3 ms; 500k/5,000 47 ms (old path not run). Allocation counts not measured. |
| GPT-MEM-003A | Implemented | e935b63 | `editing::HeapSize` (for `()`, `String`, `Option`, `Vec` with capacity, and app-core `SpeakerEntry`/`SpeakerOp`); `UndoHistory<X: HeapSize>` counts label, change and extra heap once (no double count of inline sizes). An entry larger than the whole budget is kept only as the newest entry and evicted by the next record. Allocator overhead is not included. |
| GPT-FFI-001 | Implemented | f173b34 | `char_times` is read only when the pointer is non-null and `0 < char_count <= MAX_EVENT_CHARS` (256 Ki); otherwise the event keeps its text and drops per-char times. Native strings are copied with a bounded scan (`sys::owned_bounded`, 1 MiB) instead of an unbounded `CStr::from_ptr`. `decode_file` rejects channels outside 1..=64, rates outside 1..=768 000, negative frames, `frames × channels` overflow and a null buffer with frames > 0 (the native buffer is freed on every rejection). `unseal_file` rejects negative sizes and a null buffer with a size. Unit tests cover null/count combinations, bounds, overflow and invalid metadata; the real 0.20.0 library passes `tests/live.rs` (decode + live recognition). A malformed-event injection through the real callback is not covered. |
| GPT-CHANGE-001 | Implemented | f173b34 | `chunk_difference` uses `HashSet<&Chunk>` (O(C)) and keeps the original order; `apply` checks presence/removal with sets. Equivalence test against the old `Vec::contains` definition (split, boundary move, reorder, duplicates, 5 000 chunks). No separate benchmark: the change removes the quadratic term only. |
| GPT-ROBUST-004A | Implemented (device check open) | f173b34 | `sync_gap_parent` returns `ParentSync::{Synced, Unconfirmed}`. Windows opens the parent with `FILE_FLAG_BACKUP_SEMANTICS` for write and calls `FlushFileBuffers` (`sync_all`); only success is `Synced`, a refusal is `Unconfirmed` (logged, recording continues: the gap is already represented by synced silence and the sidecar content is synced). Unix keeps `fsync` with errors as `Err`. Clippy passes for `x86_64-pc-windows-gnu`. Power-loss durability remains a device acceptance item. |
| GPT-MEM-001A | Measured; implementation deferred | f173b34 | Baseline (`版の保持の計測`, release, this container): retaining 64 revisions that each change one segment copies the segment/chunk pointer arrays per revision: 10k segments ≈ 93 KiB/revision (≈5 MiB for 64), 100k ≈ 937 KiB (≈58 MiB), 500k ≈ 4.6 MiB (≈292 MiB); per-revision rebuild time 1.1 ms / 14 ms / 118 ms (dominated by index rebuild, which is also per revision and not included in the byte figures). Typical recordings (≤20k segments, ~10 h) stay ≤12 MiB, so persistent/COW storage is deferred; revisit if documents beyond ~100k segments are in scope, together with sharing the per-revision indexes. |
