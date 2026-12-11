# APR-02: Lossless event queues and bounded memory execution plan

Date: 2026-12-12
Base: `8996f01d412df776b5d0a0523a80ebca21df1bfd`
Branch: `feat/apr-02-b-durable-asr-event-journal-20261212`

## Status

APR-02-A is merged. EventPump and Actor ASR mailbox expose separate per-layer accounting; a unified transfer-aware aggregate is still outstanding. Both queues remain unbounded and delivery semantics are unchanged.

APR-02-B is in progress. A first versioned durable-record implementation defines an explicit ASR event DTO excluding process-local `Instant`, stable event-kind codes with lossless unknown-kind preservation, journal-global sequence, engine generation, stream identity, payload length, CRC32C, and record framing. Append calls `sync_data` before acknowledging. Recovery truncates only incomplete final headers/payloads; complete checksum/header corruption fails closed. Partial is rejected from the journal and remains an in-memory coalesced value. The journal is not connected to either queue; applied cursor and replay integration remain outstanding.

## Invariants

- A successfully accepted Final/semantic event is never silently dropped.
- Per-producer and end-to-end order is preserved; stale generations remain explicit.
- Partial may be coalesced; Final and semantic/control notifications may not be dropped.
- Shutdown cannot complete while accepted Final events remain unapplied or unreconciled.
- Durable append must complete before a payload is released from RAM.
- Crash between persistence and application must replay or deduplicate deterministically.
- SDK callback threads must not block indefinitely.
- Audio journal durability is independent of ASR event journal durability.
- Keep both existing queues unbounded until durable spill, ordered consumption, and lifecycle barriers are complete.

## APR-02-A

- [x] EventPump and Actor per-layer accepted/applied/pending/bytes/age metrics.
- [ ] Transfer-aware end-to-end aggregate and deterministic two-layer slow-consumer tests.
- [x] Preserve queue semantics; no event dropping or blocking callback changes.

## APR-02-B

- [x] Versioned append-only record framing and explicit DTO.
- [x] Journal sequence, generation, stream identity, payload length, and CRC32C.
- [x] Durable append with `sync_data`.
- [x] Torn final header/payload recovery; complete-record corruption fails closed.
- [x] Partial exclusion and unknown event-kind roundtrip.
- [ ] Applied cursor and replay idempotency.
- [ ] Cross-platform crash/fault tests and bounded record allocation checks.
- [ ] Session/job ownership and recovery location.

## APR-02-C: Bounded RAM and durable overflow

Not started. Append durably before releasing payloads; preserve one global sequence and fail closed on disk errors. Never introduce an unbounded side queue.

## APR-02-D: Actor mailbox integration

Not started. Establish Final-before-JobFinished/Shutdown barriers and idempotent application.

## APR-02-E: Recovery and stress verification

Not started. Cover disk-full, abrupt termination, replay, duplicate prevention, and peak RSS.

