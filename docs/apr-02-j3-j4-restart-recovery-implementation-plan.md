# J3/J4 restart recovery implementation plan

Status: design gate; implementation must not bypass the revision-lineage blocker.

## Scope

Complete the read-only J3 recovery planner, then add the separate J4 Core apply path. Keep the existing live-recognition apply path unchanged. Do not modify UI files.

## Verified current behavior

- Startup inspection discovers project-owned journals and compares owner/session/job/generation/binding/cursor metadata.
- It currently aggregates candidates into pending, unresolved, and invalid counts and emits a review notice.
- The inspection helper does not yet expose the complete typed outcome matrix required by the roadmap.
- `Core::apply_journaled_event` requires the active in-process recognition job and is not a restart-replay API.
- Recovery bindings persist the recognition-start `document_revision`.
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

The planner must compare the exact snapshot binding, project/job/generation/session/journal identities, content epoch, lifecycle, replay policy, terminal boundary, and snapshot cursor. Hold a validated shared journal lock while streaming. It must remain read-only and retain every source file.

## J4 implementation

Add a distinct Core method for restart recovery. It must:
- Require exact immutable binding identity and the validated content epoch.
- Permit only explicitly supported lifecycle/replay-policy combinations.
- Reject ReplaceExisting/re-recognition journals from the append-only path.
- Reject Partial and terminal records as transcript events.
- Deduplicate by (journal_id, sequence), require contiguous cursor advancement, and mutate document plus cursor atomically in Core memory.
- Leave the live apply method and active-job guard unchanged.

## J5 persistence boundary

Use the existing atomic .vdoc save path. Acknowledge nothing based on in-memory mutation alone. Retain journal and owner sidecar until the saved snapshot is reopened and verified to contain the resulting document, cursor, binding, epoch, and terminal boundary. Cleanup is a later independent operation.

## Required tests

- Same project but different job/session/generation/journal is rejected before mutation.
- User edit or re-recognition after recognition start invalidates the content epoch.
- Checkpoint-only saves preserve the content epoch and remain recoverable.
- Duplicate sequence is a no-op; gaps and cursor-ahead fail closed.
- Crash before snapshot replacement safely replays; crash after replacement does not duplicate.
- Torn/corrupt/changed journal and legacy ownership remain unresolved; all source files are retained.
- Fault injection around replacement, reopen verification, and cleanup.
- Linux, Windows, and frontend CI; no UI changes in this workstream.

## Review gates before CI

1. Design review: invariants, state transitions, persistence boundaries, and compatibility.
2. Correctness review: concurrency, stale identity, replay idempotency, crash windows, and lock lifetime.
3. Maintainability review: API boundaries, error taxonomy, test completeness, and CI/lint risks.

CI must not be submitted until all three reviews have been recorded and every finding fixed. Do not merge until all required CI jobs are green.
