# APR-02 J2-1 prerequisite: durable journal session identity

## Decision

`session_id` is an independent 128-bit random identity for one recognition session. It MUST NOT be copied from or derived from `journal_id`, `job_id`, a path, a process ID, or a timestamp.

Create the session identity once for a new owned journal, persist it in the owner sidecar, and expose it only after validating the sidecar against the journal header. Reopening MUST return the persisted identity, never generate a replacement.

## Owner sidecar version 2

- Add a fixed-width 32-character lowercase hexadecimal `session_id` field.
- Generate it independently from the journal header's `journal_id`.
- Include it in the sidecar checksum.
- `DurableEventJournal::session_id()` exposes it only after the owner sidecar and journal identity have been validated.
- Creation order remains: initialize and sync journal header, then create and sync owner sidecar with project, job, generation, journal ID, and session ID.
- If a crash occurs between these operations, the orphan journal is not auto-adopted.
- Reopen validates project/job/generation and embedded journal ID, then returns the stored session ID.
- Discovery exposes the validated session identity without mutating files.

## Legacy sidecars

Version 1 sidecars have no independently stored session identity. They MUST NOT be silently upgraded by inventing an identity during discovery or reopen.

For J2-1, v1 journals remain discoverable as legacy inventory but are ineligible for a new J1 recovery binding. Return a typed identity-required/compatibility error when a session ID is required. Do not delete, rename, truncate, or rewrite the journal or sidecar. Any future migration requires a separate backup and crash-safe migration design.

## API and validation

- Add a validated session ID accessor to `DurableEventJournal` or its validated owner result.
- `ActiveJournal` captures the exact persisted value from that API.
- `JournalRecoveryBindingInput.session_id` receives only that value.
- Validate `journal_id` and `session_id` independently; test that new journals have distinct values.
- Reject missing, malformed, mismatched, or legacy-unavailable identity before recognition starts.
- Never generate a replacement identity on reopen.

## Required tests

1. New owned journal writes a v2 sidecar with distinct valid journal and session IDs.
2. Reopen returns the exact same session ID.
3. Wrong project/job/generation or journal ID is rejected without modifying either file.
4. Corrupt checksum, truncated sidecar, malformed session ID, and unsupported version fail closed.
5. A v1 sidecar remains byte-for-byte unchanged and cannot produce a recovery binding.
6. Crash between journal header sync and sidecar creation leaves an unowned journal that is not auto-adopted.
7. Discovery exposes identity only for validated v2 sidecars and does not mutate legacy files.
8. Unix and Windows tests cover identity and compatibility behavior.

## Scope boundary

This prerequisite does not start the ASR feeder, change event delivery, implement replay, or claim crash recovery. After this identity contract is implemented and CI passes, continue J2-1 with the Actor-owned pending-start token and confirmed `.vdoc` persistence barrier. Keep UI files untouched.
