# APR-02: Lossless event queues and bounded memory execution plan

Date: 2026-12-12
Base: `fe683b91b841ebf51a730f3674f1f8d5a78ce8b8`
Branch: `test/apr-02-a-slow-consumer-integration-20261212`

## Status

APR-02-A cross-layer accounting and the deterministic slow-consumer integration test are merged in PRs #38 and #39 (`cb94e291fd0d949ecae4a73d18a979d8f86bed82`). `AsrPipelineStats` combines EventPump and Actor mailbox state without adding synchronization to ASR producer callbacks. The combined pending count is deliberately a conservative upper bound: while the single EventPump handler hands one delivery to Actor, that same item can briefly appear in both layer snapshots, so the count can overstate by at most one. Payload bytes remain a sum of layer estimates, not allocator-exact memory. Queue semantics remain unchanged; both queues are still unbounded and lossless.

APR-02-B journal format is merged in PR #37. It uses an explicit versioned DTO, stable event-kind codes (including lossless unknown-kind preservation), contiguous journal-global sequence beginning at 1, engine generation, stream identity, payload length, CRC32C, and fixed record framing. The current branch additionally rejects complete records whose journal sequence has a gap. Append calls `sync_data` before acknowledging; an I/O failure poisons the writer until reopen. Startup validation streams one bounded record at a time, truncates only an incomplete final header/payload, and fails closed on complete-record corruption. Partial remains in the in-memory coalescing slot. PR #48 connected journal identity and the Core applied-event cursor to the same ProjectSnapshot; PR #49 added stale-generation replay rejection; PR #51 persists semantic events before Actor delivery; PR #52 connects Actor receipts to Core application, drains accepted events before job completion/cancellation, and preserves newer cursor metadata across an in-flight save. Startup recovery of orphaned journals and bounded RAM/durable spill remain outstanding.

Current Actor metrics expose accepted, applied, stale-generation rejection, send failures, pending/peak pending, approximate queued payload bytes/peak, oldest pending age, and Partial/semantic/control counts. Payload-byte accounting covers the principal heap-backed fields of `AsrEvent` and is an estimate, not allocator-exact RSS. Failed sends are excluded from accepted and release their pending accounting. Deterministic unit tests cover normal completion, stale rejection, and send failure. EventPump and Actor metrics remain separate layer snapshots. The public AsrPipelineStats combines them conservatively. PR #39 adds a deterministic slow-consumer integration test across both layers, including Final ordering and zero pending counters after drain.

## Confirmed current topology

1. `crates/asr-adapter/src/live.rs`
   - ASR callbacks route non-Partial events to `EventPump<Item>`.
   - Partial is already coalesced in a single latest-value slot.
   - `FeedStats.events_pending/events_pending_peak` count only EventPump backlog.
2. `crates/events/src/pump.rs`
   - `EventPump` uses `std::sync::mpsc::channel`, which is unbounded.
   - Accepted events are sequenced and delivered in order; close drains accepted events.
   - Handler panics are isolated so later events continue.
3. `crates/app-core/src/actor.rs`
   - `CoreHandle` uses another unbounded `mpsc::channel<Message>`.
   - ASR deliveries are forwarded as `Message::Asr` to the actor.
   - During shutdown the actor joins feeder/recorder workers, drains queued Recording/ASR/JobFinished messages, then persists journals and tears down services.
4. `crates/app-core/src/actor/engine.rs`
   - Engine callbacks send `Message::Asr` directly to the actor mailbox.
5. The EventPump pending metric does not include messages already accepted by the actor mailbox. Therefore a low EventPump pending count does not prove that end-to-end backlog is low.

## Non-negotiable invariants

- A successfully accepted Final/semantic ASR event is never silently dropped.
- Per-producer and end-to-end event order is preserved; stream-generation filtering remains explicit.
- Partial may be coalesced to the latest value, but Final, speaker, normalization, readiness/failure, and input-loss notifications may not be coalesced or discarded.
- Shutdown must not report completion while accepted Final events remain unapplied or unreconciled.
- Any event moved out of RAM must have a durable, checksummed representation and a recoverable commit/applied state before its in-memory copy is released.
- A crash between persistence and application must cause replay or deterministic deduplication, never loss or duplicate document mutation.
- Slow consumers must not force ASR SDK callback threads to block indefinitely.
- Backpressure must be explicit and bounded. No hidden unbounded side queue may be introduced.
- Audio recording/journal durability remains independent of ASR event queue durability. A missing ASR result must remain detectable as an input/recognition gap, not be misreported as complete transcription.

## Why a simple bounded channel is unsafe

A bounded `sync_channel` at EventPump or Actor ingress would either block the producer (possibly an SDK callback / worker whose progress is required for finish or shutdown) or return a send failure. Dropping a Final on either path violates the product's data-integrity requirement. A second unbounded overflow queue merely moves the memory leak.

## Implementation sequence

### APR-02-A: End-to-end accounting and pressure observability

- [x] Add pending/peak and oldest-age accounting at EventPump; add accepted/applied/pending/peak/bytes/age and class accounting at Actor ASR ingress.
- [x] Add accepted/completed/estimated-byte accounting to EventPump and expose per-layer snapshots through FeedStats.
- [x] Provide a public cross-layer snapshot spanning EventPump and Actor ingress. Its pending count is a documented conservative upper bound with at most one handoff overlap; byte counts are estimates.
- [x] Track these metrics at Actor ASR ingress and EventPump ingress; snapshots remain layer-specific.
- Distinguish ASR Final/semantic events from coalescible Partial and non-ASR control messages.
- [x] Actor pending and byte counters release on normal handling, stale-generation rejection, shutdown drain, and send failure; panic/unwind releases pending via envelope Drop and leaves accepted/applied divergence visible.
- [x] Add and validate a deterministic slow-consumer integration test proving both queue layers contribute to the combined snapshot during sustained backlog, with ordered Final delivery and zero residual pending after drain (PR #39, Linux/Windows CI passed).
- Do not change delivery or dropping behavior in this phase.

### APR-02-B: Durable event journal format

- [x] Define a versioned append-only record format and explicit DTO for all `AsrEvent` semantic fields; reconstruct process-local `Instant` during replay.
- [x] Include journal sequence, engine generation, stream identity, event kind, payload length, CRC32C checksum, and fixed framing/version.
- [x] Call `sync_data` before acknowledging append; fail closed after append I/O errors until reopen.
- [x] Stream validation/recovery one bounded record at a time; truncate only incomplete final headers/payloads.
- [x] Fail closed on complete-record checksum/header corruption; preserve unknown event-kind values.
- [x] Exclude Partial from durable records.
- [x] Add an append-only, versioned, CRC32C-protected applied cursor with exclusive OS file locking, contiguous/idempotent advancement, durable sync, torn-tail repair, and fail-closed complete-record corruption handling.
- [x] Bind the production-facing cursor-open API to the journal's immutable instance ID using a checksummed cursor preamble; reject copied, legacy-unbound, and mismatched cursors without modifying their bytes.
- [x] Add journal iteration after a supplied applied sequence.
- [x] Apply journaled events idempotently in Core using `(journal_instance_id, sequence)` and persist the cursor in the same ProjectSnapshot as document state (PR #48). Actor applies receipt-bearing events through this path (PR #52).\n- [ ] Prove crash recovery across the `.vdoc` atomic replacement boundary with fault injection. The separate companion `.cursor` is not the canonical durable checkpoint; the ProjectSnapshot cursor is authoritative. Do not claim end-to-end exactly-once until restart replay and crash tests pass.
- [x] Sync the parent directory when a journal/cursor file is first created on Unix-like platforms after syncing the file header. Windows currently keeps the cross-platform helper as a no-op because directory-entry durability is not yet established there; do not claim the same power-loss guarantee on Windows.
- [ ] Add crash/fault injection and Linux/Windows validation.
- [ ] Bind journal lifetime/location to owning session/job and define recovery ownership.


### Applied cursor record contract (APR-02-B)

- The cursor is a companion file derived from the journal path with the `.cursor` extension.
- Each 20-byte record contains magic `ASRC`, version 1, zero flags, a little-endian applied journal sequence, and CRC32C over the first 16 bytes. The first sequence must be 1 and each later record must be exactly previous + 1.
- Cursor writers hold an exclusive OS file lock for the cursor object's lifetime, preventing cooperating processes from advancing the same cursor concurrently.
- Advances must be exactly contiguous from the last applied sequence. Repeating the current sequence is an idempotent no-op; regression and gaps are rejected, preventing a caller bug from skipping unhandled Final events. A successful advance is acknowledged only after `sync_data`.
- Recovery truncates only an incomplete final record and syncs the truncation. Complete malformed, non-contiguous, or checksum-invalid records fail closed.
- File record contents are synchronized with `sync_data`; first-creation parent-directory sync is performed on Unix-like platforms. Windows directory-entry durability remains unproven and is a gate before production recovery is enabled there.
- `next_record_after` fully validates records while skipping sequences already covered by the cursor, and fails closed if the cursor is ahead of the journal's validated last sequence.
- **Crash boundary:** Core application and cursor advancement are not one transaction. If the process crashes after Core mutation but before cursor sync, the event may be replayed. The Core must deduplicate by durable event identity (or share a transaction with cursor persistence) before this cursor can support an exactly-once claim.

### APR-02-C: Bounded in-memory queue with durable overflow

- Introduce a bounded RAM queue for non-coalescible deliveries.
- When RAM budget is reached, append to the durable journal before releasing the payload from memory.
- Maintain a single ordered sequence across RAM and spill records. The consumer must merge/read strictly by sequence.
- If durable append fails, retain the payload and enter explicit degraded/backpressure state. Never report successful acceptance and then discard it.
- Add configurable limits for RAM bytes, maximum spill bytes, and low-disk behavior. Limits must not silently delete unacknowledged records.

### APR-02-D: Actor mailbox integration

- Apply the same accepted/applied accounting to actor ASR ingress.
- Avoid a second independent ordering domain: the durable sequence and actor apply cursor must make replay idempotent.
- Preserve ordering relative to lifecycle messages (finish, job-finished, cancel, shutdown). Establish barriers so JobFinished cannot overtake earlier Final events.
- Keep ordinary synchronous command semantics and existing bounded command path unchanged.

### APR-02-E: Recovery, shutdown, and stress verification

- Recover unacknowledged records on startup/session recovery where the owning project/job can be identified.
- Persist the applied cursor only after Core state/journal changes are durable, or make Core application idempotent by event identity.
- Shutdown drains through the same ordered consumer and verifies accepted == applied (excluding explicitly rejected stale generations).
- Add fault injection at record append, fsync, read, checksum, cursor update, and compaction.
- Add long-session, Final flood, slow actor, slow UI subscriber, disk-full, abrupt process termination, and repeated shutdown tests.
- Run Linux and Windows CI plus stress workflow. Measure peak RSS and event latency; do not claim a memory bound until measurements include both queue layers and spill buffers.

## Acceptance criteria

- No accepted Final/semantic delivery is lost in normal operation, shutdown, or recoverable crash scenarios.
- No duplicate document mutation after replay.
- Global order is preserved across in-memory and spilled records, including the Final-before-JobFinished barrier.
- RAM backlog stays within the configured budget under a deliberately stalled consumer, apart from a documented single-record/producer transient bound.
- Disk usage is bounded by an explicit policy that never deletes unacknowledged events. On capacity exhaustion, the system reports a durable, actionable degraded state and retains data rather than silently dropping it.
- Metrics report end-to-end accepted/applied backlog, not only EventPump pending.
- Linux and Windows CI pass; stress tests demonstrate the above with reproducible assertions.

## Immediate next coding unit

APR-02-A is complete and merged in PR #39. The deterministic test exercises the actual EventPump and Actor mailbox envelope/accounting path. APR-02-B now has a durable monotonic cursor and journal filtering primitive. The remaining blockers are durable idempotent Core application, the crash boundary between Core application and cursor advancement, and session/job ownership. PR #52 has connected the live recognition journal to the Actor path: semantic events are appended and synced before Actor delivery; receipt identity is checked against the active `(job, generation, journal_id)`; Core applies the event and advances its snapshot cursor; recognition completion/cancellation drains the journal before lifecycle completion; save completion merges newer in-memory cursors forward. This is not yet a restart-recovery implementation. The outstanding implementation sequence is: (1) discover and safely recover journals by durable project/job owner, (2) inject crashes around journal append, Core mutation, snapshot replacement and cursor checkpoint, (3) introduce bounded RAM with durable spill and one global ordering domain, (4) enforce explicit disk-full/degraded behavior, (5) extend stress and lifecycle tests. Do not add a bounded `sync_channel` or drop accepted Finals as a shortcut.


### APR-02-B cursor identity binding status

The identity-bound cursor primitive is implemented on `feat/apr02b-bind-applied-cursor-journal-id-20261212`. New bound cursor files persist the journal's 128-bit instance ID in a checksummed 32-byte preamble. The journal exposes `open_applied_cursor()`, which cannot be used for legacy journals without an ID. The standalone `AppliedCursor::open` remains for compatibility but is not suitable for production replay. Identity mismatch, legacy cursor adoption, malformed header, torn-tail recovery, and matching reopen behavior have dedicated tests.

Still outstanding: transactional/idempotent Core application, session/job ownership and recovery semantics, fault injection, and Linux/Windows CI. Do not connect this primitive to EventPump/Actor or claim exactly-once application yet.

### APR-02-C Core application and snapshot cursor status

Implemented on `feat/apr02c-core-journaled-apply-20261212`:
- `Core::apply_journaled_event(journal_id, sequence, event)` validates the journal identity and contiguous sequence on a cloned `Preserved` value before mutating Core state.
- Replaying an already-covered sequence is a no-op. A gap or invalid identity fails before document mutation.
- Partial events are rejected because they are not durable journal records. A new event also requires an active recognition job whose generation matches the journal record, and is rejected during an in-flight project save, read-only mode, or staged re-recognition. The caller still remains responsible for proving that the journal identity belongs to that job/session.
- Document changes and the `Preserved` cursor are updated in the same single-writer Core operation. If the event is an intentional no-op, cursor metadata still marks the project dirty.
- `Core::begin_save` copies both the document and `Preserved` into one `ProjectSnapshot`. `vdoc::save` validates the staged container and atomically replaces the `.vdoc`, so the document and cursor round-trip together. Integration coverage verifies duplicate suppression, gap rejection, Partial rejection, active-job requirement, read-only and in-flight-save rejection, dirty-state publication for intentionally ignored durable events, and real `.vdoc` save/reopen.

Safety boundary: this is a Core/snapshot primitive, not production replay integration. The caller must not acknowledge or release a journal record merely because the in-memory method returned. Durable progress exists only after the snapshot containing both state components has been successfully committed. The companion `.cursor` file and the `.vdoc` `asrAppliedCursors` metadata must not be independently advanced as competing authorities; the durable project snapshot cursor is the candidate canonical checkpoint for replay.

Still outstanding: persist checkpoints on a controlled cadence without rewriting large embedded audio for every event; bind journal identity to the owning job/session; recover from the last verified snapshot; add crash injection around snapshot replacement and acknowledgement. EventPump/Actor replay and bounded queue integration remain disabled.

## Main reconciliation (2026-12-13)

The plan above began as an earlier implementation snapshot. The following merged changes supersede earlier statements that Core/Actor were not connected:

- PR #45/#46: immutable journal instance identity and identity-bound applied cursor.
- PR #48: Core journaled-event application with contiguous identity cursor stored in the same ProjectSnapshot as document state.
- PR #49: stale-generation replay guard.
- PR #51: semantic event persistence before Actor delivery.
- PR #52: Actor receipt validation and Core application; recognition completion/cancel drain barriers; save-in-flight cursor merge protection.
- PR #42: Cursor real-device verification plan and APR-02-B design status reconciliation.

Still not implemented or not proven: automatic process-restart discovery/replay for journals whose owner is a prior job, crash/fault injection proving durable convergence at every snapshot boundary, bounded RAM plus durable overflow, hard disk-capacity policy, and stress measurements for the current main commit. The companion cursor file is not a substitute for the ProjectSnapshot cursor as canonical durable applied state. The app must retain all unacknowledged journal records until a verified ProjectSnapshot covers them. Windows directory-entry durability is not established, so do not claim Unix-equivalent power-loss guarantees.
