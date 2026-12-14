# APR-02-J: Restart recovery ownership binding

Date: 2026-12-14
Base: `main` after PR #60 (`ab5f1711df7f39969218eafa1470d3876db5f0e0`)

## Purpose

Prepare safe process-restart replay of ASR event journals without applying a prior job's events to an unrelated or newer transcript state.

This unit is deliberately a prerequisite contract, not an activation of automatic replay. The current code can discover project-owned journals and stream validated records, but `Core::apply_journaled_event` requires the owning recognition job to be active. Removing that guard without durable session/job binding would permit a journal from an earlier recognition attempt to mutate a project after later edits or re-recognition.

## Current verified primitives

- Journal owner sidecar binds `project_id`, `job_id`, and recognition `generation`.
- Journal header binds immutable `journal_id`; records are checksummed and contiguous.
- `discover_owned_journals_for_project` filters candidates by project identity.
- `inspect_owned_journals_for_project` compares each journal with the applied cursors read from the durable `.vdoc` snapshot.
- `open_owned_journal_reader` validates the complete journal and holds a shared lock while streaming records after the snapshot cursor.
- `Core::apply_journaled_event` is safe for the active in-process job, but intentionally rejects events when that job is no longer active.

## Blocking correctness gap

The snapshot currently records applied sequence by journal ID, but does not durably record enough ownership/lifecycle context to decide whether an orphan journal is still eligible to mutate the current document. The journal's sidecar proves who created the journal; it does not prove that replaying its events remains semantically valid after the process restarted, the job ended, the user edited the transcript, or a later recognition replaced the relevant content.

Therefore:
- Do not remove the active-job/generation guard from the existing apply method.
- Do not replay all project-owned journals merely because their project IDs match.
- Do not use the companion `.cursor` as the authoritative checkpoint.
- Do not delete or acknowledge journal records based only on in-memory Core application.

## Required design

Add a durable per-journal recovery binding to `ProjectSnapshot`/ `Preserved`, atomically saved with the document and applied cursor. The binding must include:

1. `journal_id`, `project_id`, `job_id`, and recognition `generation`.
2. A stable recognition-session identity and the document revision (or equivalent content epoch) against which the job was started.
3. Lifecycle state: active, completed, cancelled, or interrupted. Only interrupted/completed states with a well-defined replay policy may be considered on restart.
4. A replay policy that distinguishes append-only continuation from re-recognition/replacement. Re-recognition must not be replayed as ordinary append events.
5. A durable upper bound / terminal sequence when the job is closed, so a journal that changes after recovery inspection is rejected.
6. A compatibility rule for older snapshots with cursors but no binding: report as unresolved; never infer ownership from filename or current project alone.

The binding and applied cursor must be committed in the same `.vdoc` replacement as the transcript mutation. A journal record is acknowledged only when a verified snapshot contains both the resulting document state and its cursor.

## Implementation sequence

### J1. Snapshot binding model
- Add a versioned, bounded collection of journal recovery bindings to `Preserved`.
- Validate IDs, duplicate journal IDs, project identity, generation, lifecycle transitions, and maximum entry count.
- Preserve unknown fields/versions according to the existing vdoc preservation rules; reject unsafe known-version corruption.
- Add serialization, round-trip, migration, and limit tests.

### J2. Lifecycle persistence
- Persist the binding before the first semantic journal append can be acknowledged.
- Persist terminal state and terminal sequence before a job is considered recoverable as interrupted/completed.
- Ensure cancellation, normal completion, engine failure, and shutdown use explicit transitions.
- Keep the existing active-job guard for live delivery.

### J3. Read-only recovery planner
- On opening a project, compare snapshot bindings, snapshot cursors, owner sidecars, journal headers, and validated record ranges.
- Return explicit outcomes: replayable, already applied, stale revision, unknown legacy ownership, owner mismatch, journal corruption, and journal changed.
- Hold the validated shared journal lock during planning/streaming.
- Do not mutate or repair files during planning.

### J4. Separate restart-apply path
- Add a distinct Core method for recovered events. It must require an exact binding match and a permitted lifecycle/replay policy.
- It must deduplicate by `(journal_id, sequence)` and update document + cursor + binding state in one Core mutation.
- It must reject stale document revision, changed job binding, generation mismatch, and re-recognition journals.
- The existing active-job path remains unchanged.

### J5. Durable commit and retention
- Save recovered state through the existing atomic `.vdoc` path.
- Retain the journal and owner sidecar until the saved snapshot is reopened and verified to cover the terminal sequence.
- Only then may a separate cleanup policy remove the journal pair.
- Add fault injection before/after snapshot replacement and during verification.

## Acceptance tests

- A prior job's journal cannot be applied to another project, another job binding, or another generation.
- A journal created against an older document revision is rejected after user edits or re-recognition.
- A crash after Core mutation but before snapshot replacement causes safe replay; a crash after replacement but before cleanup does not duplicate document mutation.
- A journal with a torn tail, invalid checksum, owner mismatch, cursor ahead, or post-inspection mutation fails closed and retains all source files.
- Legacy snapshots without bindings are visible as unresolved recovery candidates, not silently replayed.
- Linux and Windows CI pass. Windows directory-entry power-loss guarantees remain explicitly unclaimed until separately proven.

## Non-goals

- No automatic replay in this unit.
- No bounded RAM queue or durable spill implementation in this unit.
- No use of the companion cursor as canonical state.
- No deletion of unacknowledged journal data.
