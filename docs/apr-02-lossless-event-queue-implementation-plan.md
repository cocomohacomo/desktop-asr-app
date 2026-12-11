# APR-02: Lossless event queues and bounded memory execution plan

Date: 2026-12-12
Base: `8996f01d412df776b5d0a0523a80ebca21df1bfd`
Branch: `feat/apr-02-b-durable-asr-event-journal-20261212`

## Status

APR-02-A is merged. EventPump and Actor ASR mailbox expose separate per-layer accounting; a unified transfer-aware aggregate is still outstanding. Both queues remain unbounded and delivery semantics are unchanged.

APR-02-B is in progress. A first versioned durable-record implementation now defines an explicit ASR event DTO (excluding process-local `Instant`), stable event-kind codes, journal-global sequence, engine generation, stream identity, payload length, CRC32C, and record framing. Append calls `sync_data` before acknowledging. Recovery truncates only incomplete final headers/payloads; complete checksum/header corruption fails closed. Partial is rejected from the journal and remains an in-memory coalesced value. The journal is not yet connected to either queue, and there is no applied cursor/replay integration yet.

## Confirmed topology and invariants

- ASR callbacks route non-Partial events through EventPump; Partial remains in a latest-value slot.
- EventPump and Actor mailbox are currently unbounded. Do not replace either with a bounded queue until durable overflow and ordering barriers are complete.
- A successfully accepted Final/semantic event is never silently dropped.
- Per-producer and end-to-end order is preserved; stale generations remain explicit.
- Shutdown cannot complete while accepted Final events remain unapplied or unreconciled.
- Durable append must complete before a payload is released from RAM.
- Crash between persistence and application must replay or deduplicate deterministically.
- SDK callback threads must not block indefinitely.
- Audio journal durability is independent of ASR event journal durability.

## APR-02-B implementation scope

- [x] Explicit versioned DTO and stable event-kind encoding.
- [x] Record framing with monotonic journal sequence, generation, stream, payload length, and CRC32C.
- [x] Durable append with `sync_data`.
- [x] Torn final header/payload recovery.
- [x] Complete-record checksum corruption fails closed.
- [ ] Validate unknown event kind preservation and numeric edge cases.
- [ ] Add cross-platform crash/fault tests and bounded record allocation checks.
- [ ] Define applied cursor format and replay idempotency contract.
- [ ] Connect journal ownership to a session/job identity and recovery location.

## Implementation sequence

### APR-02-A: End-to-end accounting and pressure observability

- [x] EventPump and Actor per-layer accepted/applied/pending/bytes/age metrics.
- [ ] Transfer-aware end-to-end aggregate and deterministic two-layer slow-consumer tests.
- [x] Preserve queue semantics; no event dropping or blocking callback changes.

### APR-02-B: Durable event journal format

- [x] Versioned append-only record format and explicit DTO.
- [x] Fsync/commit boundary and torn-tail recovery.
- [x] Checksum validation; fail closed on complete-record corruption.
- [ ] Applied cursor and replay semantics.
- [ ] Crash/fault injection and Linux/Windows validation.

### APR-02-C: Bounded in-memory queue with durable overflow

Not started. Must append durably before releasing a payload; preserve one global sequence and fail closed on disk errors.

### APR-02-D: Actor mailbox integration

Not started. Must establish Final-before-JobFinished/Shutdown barriers and idempotent application.

### APR-02-E: Recovery, shutdown, and stress verification

Not started. Must cover disk-full, abrupt termination, replay, duplicate prevention, and peak RSS.

## Safety constraints

A bounded sync channel is unsafe here: it can block a callback/worker needed for finish or force a Final send failure. An unbounded overflow queue merely relocates the memory leak. Keep existing queue semantics until durable spill, ordered consumption, and lifecycle barriers are implemented and tested.
