# APR-02 J2-1 Runtime Barrier Implementation

## Scope

This change implements the pre-recognition-start persistence barrier. It does not implement replay, terminal lifecycle persistence, cancellation terminalization, or startup recovery.

## Runtime ordering

1. For journal-backed full recognition, require an existing writable `.vdoc` and a saved base revision.
2. Allocate the Core recognition job.
3. Open the owned durable event journal and read its validated `journal_id` and independent `session_id`.
4. Build an Active `JournalRecoveryBinding` from project, job, generation, journal, session, and document revision identities.
5. Insert the binding into Core preserved metadata.
6. Start the existing project snapshot save worker with `SavePurpose::RecognitionStart(token)`.
7. Keep semantic ASR events gated while the save is pending.
8. On the matching save completion, require `SaveDurability::Confirmed` and revalidate the pending token, project path/ID, Core revision, job/generation, engine generation, active journal/session, and binding.
9. Only then start the audio feeder and release the semantic event gate.

Ordinary saves retain their existing save-completion behavior. Rerecognition without journal events remains on the existing path.

## Failure and cancellation behavior

- Save errors, `Unconfirmed`, or `DirectorySyncUnavailable` never start the feeder.
- Stale completion tokens never start the feeder.
- Project/job/engine/journal/binding identity mismatch never starts the feeder.
- Pending cancellation and shutdown close the journal handle only after the recognizer callback queue is drained; journal and owner files are retained.
- A failed start does not synthesize a terminal lifecycle or delete recovery artifacts.
- An uncertain save marks the in-memory project dirty again so a later save can retry.

## Platform durability

The barrier deliberately accepts only `SaveDurability::Confirmed`. In particular, Windows `DirectorySyncUnavailable` is not treated as confirmed durability. If the platform cannot flush the containing directory, full journal-backed recognition remains fail-closed rather than silently weakening the guarantee. A Windows durability implementation/acceptance test remains a release prerequisite.

## Cursor UI integration

- The UI must handle `SaveLocationRequired` from full recognition by directing the user to Save As before retrying recognition.
- The UI must not show the recognition session as actively feeding until the start-barrier save has completed and the backend reports the normal recognition state.
- Do not modify UI files in this PR; Cursor UI work is ongoing.
- Save failure or uncertain durability must be presented as a blocked start, not as a successful recognition start.

## Remaining J2 work

- J2-2: formalize barrier state/events and add deterministic actor-level ordering tests for success, error, uncertain durability, stale completion, cancellation, shutdown, and engine replacement.
- J2-3: persist terminal sequence/lifecycle only after a durable terminal journal record.
- J2-4: cancellation drain and terminal binding transition.
- J2-5: startup inspection/recovery behavior while preserving Active bindings after abnormal termination.
- J2-6: crash/fault-injection matrix and restart verification.

## Validation

CI is the source of truth for formatting, Clippy, workspace tests, and frontend checks. No local toolchain/build was run in this environment. Device-level Windows durability and real microphone acceptance remain separate manual validation items.
