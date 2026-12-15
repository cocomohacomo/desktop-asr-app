# APR-02 J2-1 through J2-6: Runtime implementation execution contract

## Status

This document is an implementation gate, not a claim that runtime recovery is complete. The runtime currently starts the feeder before a project snapshot commits the Active binding. Do not merge runtime changes until the invariants and tests below pass.

## Confirmed source-level blockers

1. `JournalOwner` currently contains only `project_id`, `job_id`, and `generation`. The J1 binding requires a distinct 32-character hexadecimal `session_id`, but the owner sidecar and journal file header do not carry one. Do not substitute `journal_id` for `session_id` without an explicit schema decision. Add a versioned, durable session identity to the owner contract and validate it against the journal instance before constructing a binding. Existing owner sidecars must remain readable or fail closed with a documented migration policy.
2. `Actor::start_recognition` currently opens the journal and immediately sets `feeding` and spawns `asr-feed`. There is no pending-start state or persistence barrier.
3. `Message::Saved(SaveDone)` currently represents only ordinary saves. It has no operation identity, and `Core::save_finished_with` treats `SaveDurability::Unconfirmed` as a completed save with a warning. A start barrier must receive an explicit durable/undurable result and must not reuse the ordinary-save success path blindly.
4. `JournalOwner` validation and `open_owned` currently establish project/job/generation ownership, but not the complete J1 binding identity.
5. A start failure after `Core::start_recognition` allocates a job must reliably finish that provisional job while retaining the journal and owner files. Do not delete them as cleanup.

## Required architecture

- Keep all pending-start state in Actor. Give each pending start an opaque operation token and capture project identity, job ID, job generation, journal ID, owner/session ID, and document revision.
- Reject journal-backed full recognition before allocating/feeding when the project is read-only or has no durable .vdoc target. Unsaved-project temporary snapshots are out of scope until separately designed.
- Open and validate the owned journal, construct an Active binding only from validated owner/header data, apply it to Core metadata, and begin the existing atomic snapshot save on the save worker.
- Extend the save completion message with a purpose discriminator and operation token. The ordinary Save path must remain behaviorally unchanged.
- Only a successful save with confirmed durability may release the start barrier. On completion, revalidate the pending token and every captured identity against current Actor/Core state. Stale completion must be inert.
- Do not block the Actor thread on filesystem I/O. Do not accept semantic ASR events or start the feeder before the barrier is released.
- Keep journal/owner data after failed or stale starts. Finish the provisional job and surface a stable error.
- If feeder thread creation fails after the barrier, leave the Active binding and journal intact for recovery. Never synthesize a terminal sequence.

## J2-1: Start persistence barrier

Required tests:
- feeder cannot start before confirmed durable snapshot save;
- feeder starts exactly once after the matching durable completion;
- snapshot error and unconfirmed durability never start feeder;
- read-only and unsaved projects reject before feeder start;
- project switch, cancellation, shutdown, and generation/job replacement invalidate pending completion;
- owner/session mismatch fails closed;
- thread-spawn failure retains Active binding and journal;
- ordinary Save and rerecognition remain unchanged.

## J2-2: Event acceptance gate

- Keep semantic delivery disabled until J2-1 completes.
- Ensure callback paths cannot append or enqueue semantic events for a pending or stale job.
- Preserve the current durable-append-before-mailbox ordering.
- Any journal append failure stops feeding and prevents the affected event from being reported as accepted.

## J2-3: Normal completion

- Drain recognizer callbacks and accepted journal records before closing the job.
- Append and durably sync the terminal journal record first. The terminal record uses record format v2, the journal's monotonic sequence space, an empty payload and a dedicated record flag, and is the final record. Existing v1 semantic records remain readable; newly appended records use v2. Reopen/inspection must reject any bytes after it.
- The terminal sequence is lifecycle metadata, not a semantic ASR event. Snapshot applied-event cursors and unapplied semantic ranges must exclude the terminal marker; expose it separately as `terminal_sequence`.
- Only after a valid terminal sequence exists, transition the binding Active -> Completed and persist it through the normal atomic .vdoc transaction.
- If an immutable project save is already in flight when the job ends, append the terminal record but defer the binding transition until that save completes. Then persist the terminal binding in a second snapshot; never mutate the older save's snapshot in place.
- If metadata persistence fails or is unconfirmed, retain the Active binding and journal. Do not claim Completed.

## J2-4: Cancellation

- Preserve the existing cancel/drain ordering and make the terminal boundary explicit.
- The Actor calls the non-blocking recognizer `cancel()` first, then signals the feeder to stop. On cancel failure it sets `finalize_on_stop` before the stop signal so the feeder finishes accepted samples without a flag race. The Actor does not drain callbacks itself while the feeder may still be active.
- The feeder owns the final recognizer callback drain and sends JobFinished only after feed/cancel has settled. FIFO mailbox ordering ensures callback receipts sent during that drain precede JobFinished.
- At JobFinished, the Actor drains all accepted durable records, appends and syncs the terminal journal record, then persists the binding as Cancelled.
- Do not transition to Cancelled until all accepted callbacks are drained and the terminal record is durably appended.
- Persist the terminal binding only after the journal terminal boundary is established.
- Any failure leaves the binding recoverable as Active. Failed/unconfirmed Cancelled snapshot persistence must roll back only the exact matching terminal binding.

## J2-5: Abnormal termination

- Process death must leave the last durable Active binding and journal intact.
- Startup discovery must be read-only and match exact project/job/generation/session/journal identity.
- Do not mark Interrupted merely because a process restarted. Only transition when a separately validated recovery/claim procedure proves the old writer is gone and the journal boundary is sound.
- No replay or journal deletion is included in J2-5.

## J2-6: Fault-injection and integration verification

Add deterministic tests around:
- before/after journal creation and owner persistence;
- before/after Active binding snapshot replacement;
- confirmed vs unconfirmed directory durability;
- callback append vs Actor apply vs applied-cursor snapshot;
- terminal append vs terminal binding snapshot;
- cancellation and shutdown while save is in flight;
- stale save completion after project/job/generation changes;
- restart inspection of Active bindings, owner mismatch, corrupt headers, torn tails, and cursor-ahead conditions.

Run rustfmt, clippy, complete workspace tests, frontend typecheck/test/build, and Windows CI. Physical Windows power-loss/directory-durability and real-device checks remain explicit manual acceptance items.

## UI and data safety constraints

- Do not modify frontend/UI files in this workstream. If a conflict appears, preserve Cursor's UI changes and adapt backend interfaces.
- Never delete original audio, journal, or owner metadata as a failed-start/failed-save cleanup shortcut.
- Do not claim exactly-once delivery or crash durability beyond the fault boundaries actually tested.
- Do not implement replay in J2.
