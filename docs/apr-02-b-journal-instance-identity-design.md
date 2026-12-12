# APR-02-B: ASR journal instance identity design

Date: 2026-12-12
Base: `e9a4f7bdd633ecebdd466712ce6c2761abc16b2d`
Branch: `feat/apr02b-journal-instance-id-20261212`

## 1. Goal

Give every newly created durable ASR journal a stable, persisted 128-bit instance identity. The durable event identity is:

`EventIdentity = (journal_instance_id, journal_sequence)`

The identity must survive process restart, file rename, and ordinary append/reopen. A path, engine generation, stream number, or `AsrEvent.seq` is not a substitute.

## 2. Existing format facts

- Current journal records are fixed 40-byte version-1 headers followed by JSON DTO payloads.
- The first record begins at byte offset 0; the record header already uses all 40 bytes.
- The current applied cursor stores only a sequence and has no journal identity.
- Existing version-1 journals have no file-level instance identity.
- The vdoc 1.3 applied cursor metadata stores a 32-character lowercase hex journal ID and a contiguous sequence. It is not yet connected to Core application.

## 3. Proposed file framing

New journals use a file-level preamble before the existing record stream:

| Field | Size | Meaning |
|---|---:|---|
| Magic | 4 | `ASJF` |
| Format version | 2 | little-endian value 2 |
| Flags | 2 | zero for version 2 |
| Instance ID | 16 | cryptographically random 128-bit value |
| Reserved | 4 | zero |
| CRC32C | 4 | checksum over the preceding 28 bytes |

The preamble is exactly 32 bytes. Existing 40-byte record framing and DTO payloads remain unchanged. Record sequence still starts at 1. Readers begin record scanning at offset 32 only after validating the complete preamble.

The public API should expose the identity in a canonical 32-character lowercase hexadecimal form, matching vdoc's current validation contract. The binary 16-byte representation remains the on-disk source of truth.

## 4. Backward compatibility and fail-closed behavior

- Empty/new files receive the preamble before the journal handle is returned.
- A file beginning with the existing `ASRJ` record magic is recognized as legacy version 1 and remains readable and appendable using the old offset-zero framing.
- Legacy journals report `None` for instance identity. The implementation must never invent a random identity on each open or write a sidecar identity, because either behavior could change identity while retaining the old event bytes.
- Legacy journals must not be admitted to the future identity-based Core replay path until a separately reviewed, crash-safe migration assigns and durably commits identity without risking journal replacement or data loss.
- A partial or malformed new preamble fails closed. It must not be treated as an empty journal and must not be truncated as a torn record.
- A complete preamble is validated before any record recovery/truncation begins.
- A journal with a valid preamble but a corrupt complete record remains fail-closed. Only an incomplete final record may be truncated under the existing rules.

## 5. Creation durability

Creation must not be acknowledged until:
1. the preamble is fully written;
2. the file data is synchronized;
3. the parent directory entry is synchronized where the platform supports a correct durable directory sync.

Windows and Unix implementations must use platform-appropriate semantics. If directory durability cannot be guaranteed on a platform, the limitation must be explicit and covered by tests/documentation. A failed or uncertain initialization poisons the open attempt; callers must reopen and validate rather than append.

The ID generator must use the workspace's cryptographically secure random facility. No timestamp, process ID, path hash, counter, or non-cryptographic PRNG is acceptable.

## 6. Cursor identity binding

Before the cursor is used for production replay, its persisted header/records must bind to the same journal instance ID. A cursor copied from another journal, or a journal replaced while retaining a cursor, must fail closed. Sequence-only cursor APIs remain standalone compatibility primitives until this binding is implemented.

## 7. Required tests before merge

- New journal creation writes one valid preamble and exposes a stable ID.
- Reopen and rename preserve the same ID.
- Two independently created journals receive distinct IDs.
- Append/reopen/read preserve current event DTO behavior and record sequence.
- Legacy v1 fixtures remain readable and appendable, and expose no fabricated ID.
- Partial preamble, bad magic, unsupported version, nonzero flags/reserved bytes, and bad checksum all fail closed without truncating bytes.
- Torn final record recovery still works after the preamble.
- Preamble creation failure does not return a usable journal handle.
- Linux and Windows CI pass.

## 8. Explicit non-goals for this unit

- No EventPump or Actor integration.
- No bounded queue or spill policy changes.
- No claim of exactly-once Core application.
- No migration of existing v1 journals.
- No change to recording/audio durability.

The next unit after this identity foundation is cursor-to-journal binding, followed by a Core transaction design that commits document mutation and applied identity in the same vdoc snapshot. Only after those contracts and crash tests pass may journal replay be connected to Actor/EventPump.


## 9. Cursor identity binding implementation status

Implemented on branch `feat/apr02b-bind-applied-cursor-journal-id-20261212`:

- New identity-bound cursor files use a 32-byte `ASCI` preamble containing version, 16-byte journal instance ID, reserved bytes, and CRC32C.
- `DurableEventJournal::open_applied_cursor()` derives the companion cursor path and binds it to the journal's validated identity.
- `AppliedCursor::open_for_journal(path, journal_id)` validates canonical lowercase 32-character hexadecimal IDs.
- A cursor copied from another journal fails with an identity mismatch before any cursor record is changed.
- Existing sequence-only cursor files are rejected by the identity-bound API; no identity is inferred or retroactively attached.
- Legacy journals with no instance ID cannot open an identity-bound cursor.
- Cursor record scanning begins after the validated preamble; only a torn final record is truncated. A malformed preamble or complete record corruption fails closed.
- First creation synchronizes the cursor file and the parent directory where supported. Windows directory-entry durability remains explicitly unclaimed by the current shared platform helper.

This is still a storage-identity primitive only. It does not make Core document mutation and cursor advancement atomic, and it does not authorize production replay or EventPump/Actor integration.
