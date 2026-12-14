# APR-02 J2-1: Recognition-start persistence barrier

## Goal

Do not feed audio to the recognizer or accept semantic ASR events until the project snapshot durably contains the Active recovery binding for the exact journal, project, job, generation, session, and document revision.

## Current gap

The current Actor::start_recognition flow starts the Core job, opens the event journal, and immediately spawns the feeder. The journal is durable, but its ownership/lifecycle binding is not yet committed in the .vdoc snapshot. A process crash in this interval can leave a journal that cannot be safely associated with a project snapshot.

## Required ordering

1. Validate recognizer availability and all normal Core start preconditions.
2. Allocate the recognition job and open the owned durable event journal.
3. Construct an Active JournalRecoveryBinding from validated journal owner/header data. Do not synthesize identity fields or infer a session ID.
4. Insert the binding into Core preserved metadata.
5. Start the existing atomic .vdoc save transaction and wait for its completion.
6. Treat only a confirmed durable save as the start barrier. SaveDurability::Unconfirmed is not sufficient.
7. Revalidate that the pending start still owns the same project, job, generation, and journal.
8. Only then spawn the audio feeder and enable normal event delivery.

## Failure behavior

- Journal creation, owner validation, binding validation, snapshot save, or durability confirmation failure: do not start the feeder.
- Keep the journal and owner metadata for diagnosis/recovery. Do not delete it as cleanup after a failed barrier.
- Stop/finish the provisional Core job safely and report a stable error.
- If a project has no persisted .vdoc path, do not silently claim crash durability. The product decision for first-time/unsaved projects must be explicit. Initial safe policy: reject journal-backed recognition until the project has a save path, with a clear Save As instruction, unless a separately reviewed temporary-snapshot ownership design is implemented.
- A project switch, shutdown, cancellation, or stale completion while the save is in flight must invalidate the pending start. A stale save completion must never start a feeder for a different project/job.
- Unconfirmed directory durability must not release the barrier.

## Implementation constraints

- Keep the Actor as the single writer. Pending-start state and completion handling must be actor-owned.
- Reuse the existing save worker and Message::Saved path, but distinguish a recognition-start barrier save from an ordinary user save.
- Do not block the Actor thread waiting for filesystem I/O.
- Do not open the journal after feeder start.
- Do not mark a binding terminal on startup failure unless a valid terminal journal record and sequence are durably established.
- Preserve unknown project metadata and monotonic applied-event cursors.
- Avoid changing frontend/UI files. Cursor UI work remains authoritative in conflicts; backend changes must adapt without reverting UI work.
- Do not add replay behavior in this slice.

## Tests required before CI

1. Successful barrier: feeder is not started before durable save completion, and starts exactly once after it.
2. Snapshot save error: feeder never starts; journal remains available; job is not left running.
3. Unconfirmed durability: feeder never starts.
4. Read-only or missing save path: start is rejected before audio feed.
5. Project/job/generation changes while save is pending: stale completion cannot start the feeder.
6. Journal owner/session mismatch: fail closed, no feeder.
7. Thread-spawn failure after barrier: Active binding and journal remain recoverable; no false terminal state.
8. Existing ordinary Save and re-recognition flows remain unchanged.

## Review checklist

- Verify the exact session ID source from the journal header/owner API.
- Verify document revision identity for both saved and unsaved projects.
- Verify SaveDone distinguishes barrier save from ordinary save and handles cache errors independently from snapshot durability.
- Verify save completion cannot overwrite newer metadata or falsely report the barrier as durable.
- Verify cancellation/shutdown races and pending lock ownership.
- Run rustfmt, clippy, all workspace tests, frontend checks, and Windows CI.

## Scope boundary

This document defines J2-1 only. Terminal lifecycle persistence (completion/cancellation), interrupted recovery, replay planning/application, bounded event buffering, and crash/power-loss fault-injection remain separate follow-up work.
