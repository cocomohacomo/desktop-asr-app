# J5 restart recovery actor orchestration plan

Status: implementation branch opened from the CI-green J3/J4 primitives. Actor/Contract orchestration is the next backend slice. UI remains owned by Cursor and must not be edited here.

## Baseline and merge gate

- Source PR: #93, head `2730a686676a9f0f4eba327363c5214bd2ef0735`.
- CI run #886 passed Frontend, Windows Rust, and Ubuntu Rust, including formatting, Clippy, and workspace tests.
- Do not merge the source PR yet: it explicitly lacks the actor command that invokes the Core recovery primitives.
- The source branch is 119 commits ahead and 23 commits behind current main. Reconcile that divergence before proposing a merge; preserve all main/UI changes.

## Remaining work, in dependency order

1. **Actor/Contract command**
   - Add a narrowly scoped command to request recovery for an exact journal identity, not a filesystem path supplied by the UI.
   - Validate that the current project is open, writable, clean, not saving/recording/recognizing/re-recognizing, and owns the edit lock.
   - Resolve the candidate only from the project's owned-journal discovery result and exact persisted binding. Never adopt unbound or legacy journals.
   - Return deterministic rejection codes/messages for stale candidate, owner mismatch, unsupported lifecycle/policy, lock conflict, and I/O failure.
   - Regenerate/verify contract TypeScript bindings from Rust; do not hand-edit generated UI files.

2. **Actor-owned recovery transaction**
   - Retain an explicit transaction state keyed by a monotonic token and exact project identity/revision/binding.
   - Reopen and revalidate the journal under the lock-owning reader before mutating Core.
   - For Active bindings, stage Active -> Interrupted at the validated journal end, then persist and reopen-verify that boundary snapshot before replay.
   - For already Interrupted/Completed bindings, open the existing durable boundary plan and verify its exact boundary before replay.
   - Replay records sequentially through the separate Core restart-replay API. Never route through the live recognition callback path.
   - Stop immediately on sequence gaps, changed-after-validation, invalid generation/stream/payload, unresolved speaker mapping, or unavailable normalization target.
   - Keep the reader lock and source journal/owner sidecar until the final save is confirmed and reopened verification succeeds.
   - Persist the final snapshot and verify project ID, document, content epoch, exact binding, terminal sequence, and applied cursor.
   - On any failure, do not delete or acknowledge source data. Restore/retain a safe dirty or unresolved state and emit a typed notice; never report success based only on in-memory mutation.

3. **Actor tests**
   - End-to-end command tests for Active and Interrupted candidates.
   - Rejection tests for dirty/read-only/saving/recording/recognizing projects, wrong project/job/session/generation, stale epoch, missing journal, owner sidecar mismatch, unsupported policy, and lock contention.
   - Fault injection at boundary save, boundary reopen verification, each replay record, final save, and final reopen verification.
   - Assert no source journal or owner sidecar is removed in any failure path.
   - Assert duplicate invocation cannot start a second transaction and stale completions cannot mutate a switched project.

4. **Contract/UI handoff**
   - Document the new command and notice/rejection contract for Cursor.
   - Cursor owns the UI trigger, confirmation UX, progress display, and generated frontend integration. Do not modify UI source files in this branch.

5. **Integration and release gates**
   - Reconcile this branch with the latest main without overwriting Cursor changes.
   - Run three independent deep-review passes: state machine/invariants; concurrency and crash windows; API compatibility/error taxonomy.
   - Fix all findings, inspect the complete diff, and only then submit CI.
   - Require green formatting, no-network guard, Linux Rust, Windows Rust, and Frontend checks before merge.

## State machine to implement

`Idle -> Validating -> BoundarySaving (Active only) -> BoundaryVerified -> Replaying -> FinalSaving -> FinalVerified -> Completed`

Every nonterminal state may transition to `FailedRetained`. `FailedRetained` keeps source journal data and emits a reasoned notice. A transaction token, project ID, snapshot revision, binding equality, content epoch, and journal identity must be rechecked at every asynchronous completion boundary.

## Non-goals for this slice

- No journal or sidecar cleanup/deletion.
- No UI implementation in this branch.
- No change to the live ASR apply path.
- No automatic replay during project open; startup inspection remains read-only.


## J5 implementation handoff (backend)

The first backend orchestration slice is now implemented on `feat/j5-restart-recovery-actor-orchestration`.

### Contract surface

- `RefreshAsrRecoveryCandidates`: refreshes the read-only catalog for the currently open project.
- `AsrRecoveryCandidatesChanged`: returns only replayable candidates, with `journalId`, `jobId`, `generation`, and `lifecycle`. It never exposes filesystem paths.
- `RecoverAsrJournal { journalId }`: requests replay of one exact candidate after explicit user confirmation.
- Contract version is now `0.30.0`.

### Actor behavior

- Requires the currently opened project to be writable, clean, not saving, not recording/recognizing, and to have this process's matching edit lock.
- Re-discovers the journal under the project's ASR directory, then revalidates the exact owner, session, generation, content epoch, binding and persisted cursor.
- Active journals are frozen as Interrupted and the boundary snapshot is durably saved and verified before replay.
- Interrupted/Completed journals are reopened through the Core recovery-plan API.
- Records are replayed sequentially through `Core::apply_recovered_journal_record`; final save verification is required before success is announced.
- Failure notices explicitly retain the source journal and owner sidecar. No cleanup/deletion is attempted.

### Cursor UI integration required

- On project open and when the recovery panel is shown, send `RefreshAsrRecoveryCandidates`.
- Render `AsrRecoveryCandidatesChanged.candidates`; do not parse the aggregate Notice text to discover IDs.
- Require explicit confirmation before sending `RecoverAsrJournal { journalId }`.
- Treat `asrRecoveryCompleted` as success only after the final durable verification; treat `asrRecoveryFailed` as retained/unresolved data.
- Regenerate TypeScript contract bindings from the Rust contract source. UI files remain Cursor-owned and were not edited in this backend branch.

### Review notes / remaining validation

- Sequential replay is bounded to 128 records per actor turn and mutating commands are gated while recovery is pending.
- Initial full-journal validation remains synchronous on the actor thread. Profile large journals before production merge; move validation to a worker only if measured mailbox latency is material.
- Actor integration coverage now includes success, dirty-project rejection, replay semantic failure, boundary-save failure, final-save failure, duplicate recovery invocation, and stale project-open completion.
- (2026-12-25: `DirectorySyncUnavailable` is now accepted; see apr-02-j2-1 "Platform durability".) Recovery remains fail-closed unless the containing directory entry is confirmed durable. The Windows directory-flush path now requests write access as required by `FlushFileBuffers`; the Windows CI integration tests verify whether this removes the platform limitation.
- Latest `main` is reconciled into the branch; the J3/J4/J5 series is now one PR against `main`, preserving Cursor-owned UI files.
- Require final rustfmt, Clippy, Linux/Windows Rust tests, and Frontend CI on the current reconciled head.


### Three-pass deep review record (pre-CI)

1. **State machine / persistence invariants**
   - Found and fixed a phase bug where the Active-to-Interrupted boundary flag was not advanced before final-save verification.
   - Added a current-save-ID guard before recovery verification so stale/duplicate save completions cannot mutate the transaction.
   - Added an audio-tail precondition before staging the Interrupted binding.
   - Revalidated project ID, exact binding, owner/session/generation, semantic epoch, and snapshot cursor at command start and save completion.
   - Added a post-success candidate refresh so the UI does not retain a stale actionable candidate.

2. **Concurrency / shutdown / mailbox behavior**
   - Bounded replay to 128 records per actor turn and gated mutating commands while recovery is pending.
   - Invalidated project-open workers that began before recovery, preventing a delayed open result from replacing the active recovery project.
   - Added shutdown-drain handling for queued recovery continuation messages.
   - Remaining limitation: initial full-journal reader validation is still synchronous on the actor thread. Profile large journals before production release; move this validation to a worker if it causes meaningful mailbox latency.

3. **Contract / compatibility / failure semantics**
   - Added exact candidate metadata events and refresh/replay commands; paths remain private.
   - Bumped contract version and updated generated TypeScript contract artifacts.
   - Added Rust contract serialization tests for the new command/event payloads and a Core save-identity regression assertion.
   - Cursor still needs to update the MockBackend behavior and UI confirmation/progress/error handling. No UI source files were edited.
   - Added Actor-thread fault injection for boundary-save and final-save failures; both verify that the last durable snapshot, journal, and owner sidecar remain intact.

### Actor integration coverage added during merge preparation

The merge-preparation pass added `crates/app-core/tests/asr_restart_recovery.rs` with three end-to-end CoreHandle/Actor tests:

1. Active journal success path: open the persisted project, inspect the candidate, request recovery, wait for the completion notice, reopen the .vdoc, and assert the Interrupted binding, applied cursor, source journal, and owner sidecar.
2. Dirty-project rejection: make an unsaved speaker change, request recovery, assert the Locked rejection, and verify the journal and owner sidecar remain.
3. Replay semantic failure: provide a Normalized record without its persisted Final target, assert `asrRecoveryFailed`, reopen the boundary snapshot, and verify the cursor remains at zero while the journal and owner sidecar remain.
4. Boundary-save failure: inject an actor-thread save failure and verify the last durable snapshot remains Active with cursor zero.
5. Final-save failure: inject an actor-thread save failure and verify the Interrupted boundary remains durable with cursor zero.
6. Duplicate invocation: invoke recovery twice before the boundary save completion is consumed and verify the second request is Locked.
7. Stale open completion: hold an older project-open worker, start recovery, release the worker, and verify its result is rejected as StaleRevision.

### Merge preparation reconciliation

- Compared the 119 files changed on latest `main` since the common base with the 26 backend/contract files changed by J3/J4/J5.
- The changed-path intersection was empty. A merge commit was therefore constructed with latest `main` as first parent and the J5 branch head as second parent, overlaying only the 26 non-overlapping feature blobs onto the main tree.
- PR #94 was retargeted to `main`, so its diff now includes the complete J3/J4/J5 backend series and preserves the Cursor-owned UI changes from main.
- The merge commit is a reconciliation commit, not a merge of the pull request into main. Required post-reconciliation CI is still pending.

### Remaining explicit pre-merge gates

- Add deterministic Actor-level injected save/reopen failure tests for both the Active boundary save and final snapshot save.
- Add deterministic duplicate-recovery invocation and stale project-open completion tests while a recovery transaction is pending.
- Profile synchronous full-journal validation with large journals and move it off the actor thread if mailbox latency is material.
- Cursor-owned UI work remains external: MockBackend command/event behavior, confirmation, progress, and retained-failure UX. No UI files were edited in this backend PR.
- Run the final three-pass review and require green formatting, no-network guard, Linux Rust, Windows Rust, and Frontend CI on the reconciled head.

