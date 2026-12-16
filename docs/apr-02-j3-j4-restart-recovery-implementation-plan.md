# J3/J4 restart recovery implementation plan

Status: backend implementation in progress. Content-epoch, typed inspection, lock-owning replay, and save-verification primitives are implemented on this branch. Actor command orchestration/UI trigger, full CI, and merge remain outstanding.

## Scope

Complete the read-only J3 recovery planner, then add the separate J4 Core apply path. Keep the existing live-recognition apply path unchanged. Do not modify UI files.

## Verified current behavior

- Startup inspection discovers project-owned journals and compares owner/session/job/generation/binding/cursor metadata.
- Startup inspection now classifies replayable, interrupted candidates, already-applied, stale epoch, unknown legacy ownership, owner mismatch, corruption, changed journal, unsupported lifecycle/policy, and cursor failures.
- The inspection remains read-only and reports counts; it does not auto-replay or remove source files.
- `Core::apply_journaled_event` requires the active in-process recognition job and is not a restart-replay API.
- Recovery bindings persist the recognition-start `document_revision` and optional `content_epoch`. New bindings capture the epoch; legacy bindings without one remain unresolved.
- Checkpoint saves can advance the project's current base revision while recognition continues.
- Revision history is bounded to ten entries and may prune ancestry. A retained parent chain is therefore not a permanent proof of lineage.

## Mandatory design gate: content epoch

A simple equality check between binding.document_revision and current base_revision rejects valid checkpointed jobs. Ignoring the mismatch permits replay into a document that may have been edited or re-recognized after the job began.

Before J4 can apply records, introduce a durable content-epoch proof that:
1. Is captured atomically when the durable recognition binding is created.
2. Advances on user edits and replacement/re-recognition operations.
3. Remains stable across metadata-only/checkpoint saves and append-only mutations from the bound recognition job.
4. Is persisted in the same atomic .vdoc snapshot as document state, applied cursor, and recovery binding.
5. Is validated exactly during restart planning and apply.
6. Has an explicit legacy policy: missing epoch means unresolved and never replayable.

Do not infer this proof from a bounded revision history, filenames, timestamps, current project identity, or journal owner sidecars.

## J3 implementation

Introduce a typed planner result with explicit outcomes:
- Replayable
- AlreadyApplied
- StaleRevision
- UnknownLegacyOwnership
- OwnerMismatch
- JournalCorruption
- JournalChanged
- UnsupportedLifecycleOrReplayPolicy
- CursorUnavailableOrAhead

The read-only inspection compares the exact snapshot binding, project/job/generation/session/journal identities, content epoch, lifecycle, replay policy, terminal boundary, and snapshot cursor. It retains every source file. The subsequent apply plan reopens and revalidates under a shared lock; the plan owns that lock through streaming and save verification.

## J4 implementation

Add a distinct Core method for restart recovery. It must:
- Require exact immutable binding identity and the validated content epoch.
- Permit only explicitly supported lifecycle/replay-policy combinations.
- Reject ReplaceExisting/re-recognition journals from the append-only path.
- Reject Partial and terminal records as transcript events.
- Deduplicate by (journal_id, sequence), require contiguous cursor advancement, and mutate document plus cursor atomically in Core memory.
- Leave the live apply method and active-job guard unchanged.
- Added `JournalRecoveryPlan`, which owns the validated reader, binding, cursor, and terminal-boundary mode.
- Added an explicit Active-to-Interrupted staging path. It freezes the validated journal end, requires a clean writable project and exact snapshot cursor, and requires a durable boundary save before replay.
- Added a separate Core apply method with exact owner/session/generation/epoch checks, contiguous cursor advancement, duplicate no-op behavior, terminal-record handling, and fail-closed handling for missing normalized/correction targets and ambiguous speaker mappings.

## J5 persistence boundary

Use the existing atomic .vdoc save path. Acknowledge nothing based on in-memory mutation alone. Added separate verification methods for the Interrupted boundary snapshot and the final replay snapshot. Both require confirmed durability and verify the reopened document, cursor, binding, epoch, and terminal boundary. Journals and owner sidecars are retained; cleanup is not implemented and remains a separate future operation.

## Required tests

- Same project but different job/session/generation/journal is rejected before mutation.
- User edit or re-recognition after recognition start invalidates the content epoch.
- Checkpoint-only saves preserve the content epoch and remain recoverable.
- Duplicate sequence is a no-op; gaps and cursor-ahead fail closed.
- Crash before snapshot replacement safely replays; crash after replacement does not duplicate.
- Torn/corrupt/changed journal and legacy ownership remain unresolved; all source files are retained.
- Fault injection around replacement, reopen verification, and cleanup.
- Linux, Windows, and frontend CI; no UI changes in this workstream.

## Three implementation-code review passes before CI

### Pass 1: design and compatibility

- Found that an ASR-discovered speaker was routed through the same helper as a user speaker edit. That would rotate the epoch during the owning job. Fixed by preserving the epoch for ASR-originated speaker additions and rotating only on user speaker operations.
- Found that rebuilding a terminal binding from input fields could drop the captured epoch. Fixed by cloning the validated Active binding and changing only lifecycle and terminal sequence.
- Added the .vdoc 1.5 minor-version marker and kept missing legacy epochs unresolved.
- Confirmed checkpoint saves and ASR-owned appends preserve the epoch; user edit, Undo/Redo, reset/replacement, and speaker-list operations rotate it.

### Pass 2: concurrency, replay, and crash windows

- Added a lock-owning, non-cloneable recovery plan. The reader exposes the validated owner, journal/session identity, terminal boundary, last sequence, and snapshot cursor.
- Require the reader cursor to equal the exact snapshot cursor. Reopen and revalidate after discovery to close the inspection/apply TOCTOU window.
- Freeze Active bindings as Interrupted only after full journal validation; persist and verify that boundary before replay. Support journals with or without a terminal marker.
- Require contiguous cursor advancement, make duplicates no-ops, reject cursor gaps/ahead, and verify the final reopened snapshot before considering replay durable.
- Found that a checkpoint can persist a Final while its in-memory normalization target is lost. Fixed by rejecting Normalized/Correction events without a live Final target instead of silently advancing the cursor.
- Found that speaker-label mappings can be lost across a checkpoint. Fixed by reconstructing only unambiguous mappings from persisted speaker names and failing closed otherwise.
- Added tests for duplicate replay, stale epochs, interrupted journals with/without terminal markers, durable boundary saves, and missing normalization targets.

### Pass 3: maintainability, error taxonomy, and CI risks

- Separated legacy ownership, owner mismatch, cursor failure, corruption, and journal-changed outcomes; made outcome reporting deterministic.
- Narrowed recovery-plan internals and kept the live recognition path unchanged.
- Found and fixed a cross-crate visibility error by mapping journal I/O errors through the public VdocError constructor.
- Added a monotonic uniqueness check against existing binding epochs.
- Confirmed UI files are untouched and source journals are never deleted by this implementation.

## Remaining integration and verification

- The Core/J3/J4/J5 backend primitives are present, but the actor does not yet expose a user-invoked recovery command that wires candidate selection, Active-to-Interrupted staging, boundary save, replay loop, and final save together. The UI trigger is intentionally left to the Cursor UI workstream.
- No cleanup or journal deletion is implemented.
- No local `cargo fmt`, `cargo test`, or CI run has been claimed. Run formatting checks and the full Linux, Windows, and Frontend CI only after the remaining actor/contract integration is complete.
- Do not merge until all required CI jobs are green.


## Three-pass plan review

### Review 1: design invariants

Finding: a single monotonically increasing project epoch is not sufficient unless mutation origin is explicit. Ordinary transcript edits must invalidate the epoch, while append-only events from the owning recognition job must not. Metadata-only saves and checkpoint saves must preserve it. Re-recognition/replacement must invalidate it even if the resulting text happens to be byte-identical.

Resolution: the epoch must be advanced by semantic mutation entry points, not by generic save/revision creation. The live and recovery ASR append paths must carry an explicit owning journal identity and be the only paths allowed to preserve the active epoch. This is a prerequisite API audit across all document-mutating Core methods.

### Review 2: concurrency and crash windows

Finding: returning a plain planner enum and dropping the reader after inspection reopens a TOCTOU window. A cooperating writer could append after inspection and before replay. The shared-lock reader must remain alive through record streaming and the apply/save verification boundary. The reader's changed-after-validation error must abort the whole recovery attempt without acknowledging or deleting anything.

Resolution: represent a replayable plan as an owning, non-cloneable object that retains the validated reader/lock and the exact binding/cursor/epoch snapshot. Do not separate inspect and reopen into independent operations. Any reader error invalidates the plan; partial in-memory work is discarded or remains dirty but is never acknowledged until atomic save and reopen verification succeed.

### Review 3: lifecycle, compatibility, and maintainability

Finding: the planner needs an explicit policy matrix, not a generic "terminal lifecycle" allowance. Active bindings are not restart-replayable by default; Completed/Cancelled/Interrupted must be individually specified. ReplaceExisting must never enter append-only replay. Terminal records define an upper bound and are not transcript events. Legacy bindings without a valid content epoch must remain unresolved. Error categories must distinguish malformed/corrupt bytes from owner/session mismatch and from post-validation mutation without parsing human-readable error strings.

Resolution: define a closed lifecycle × replay-policy matrix and typed journal error mapping before implementation. Keep the live `apply_journaled_event` path and its active-job guard unchanged. Add compile-time ownership of the reader lock to the plan type and tests that prove the lock remains held until the recovery transaction exits.

### Review exit decision

All three review passes agree that the implementation must not proceed by comparing only Revision IDs or by releasing the journal lock between inspection and replay. The current code does not yet expose a durable content epoch or a Core mutation-origin contract, so coding J4 now would be unsafe. The next implementation slice is the content-epoch and mutation-origin foundation, followed by typed J3 planning, then J4 apply and J5 verified persistence. No CI was submitted for this documentation/design-only change.
