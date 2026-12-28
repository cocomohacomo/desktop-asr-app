# VDoc Studio プロダクトレベル統合コードレビュー

- Repository: `cocomohacomo/desktop-asr-app`
- Review date: 2026-12-22
- Review baseline: `946ff9a3b6b21219b46dacda2f95eee37f2c3c8a`
- Previous architecture review baseline: `cda746381b7d95f70ada5ac7afbfc32ac178ccce`
- Historical whole-tree inventory baseline: `6f50e887e420146b700d2c488ea57e7a1b39d493`
- Document status: Active review ledger. This document replaces the former append-only review format.

---

## 1. Executive assessment

### Product-level verdict

**Not yet eligible for a release-ready verdict.** The architecture has a sound foundation, but several data-protection, shutdown, audio timeline, UI synchronization, packaging, and device-acceptance risks remain open or require fresh verification against the current main SHA.

The recommended direction is **targeted hardening and responsibility reduction**, not a wholesale rewrite.

Preserve:
- Rust domain/core as the authoritative state owner.
- Single-writer Actor ordering for document mutations.
- Explicit contract boundary between Rust and TypeScript.
- ASR native implementation isolation behind adapters.
- Separate document persistence, recording journal, edit journal, and recovery responsibilities.
- Bounded event queues and stream-specific UI update path.

Avoid:
- Moving domain rules into React or Tauri commands.
- Merging distinct persistence/recovery mechanisms merely because their code looks similar.
- Broad generic abstractions that hide error policy, ordering, ownership, or durability.
- Performance optimizations without profiler evidence.
- Deleting symbols based only on textual search.

### Release gate

The following must be true before product acceptance:
1. P0/P1 data-loss and shutdown findings are fixed or have verified mitigations.
2. Every fixed finding has a regression test and a tested commit SHA.
3. Windows audio-device, loopback, IME, recovery, and installer scenarios have evidence on real Windows environments.
4. All release artifacts pass the same model/resource/license manifest validation.
5. Acceptance status is based on current evidence, not inherited PASS labels from older commits.

---

## 2. Review scope, evidence, and limitations

### 2.1 Scope

This review consolidates the historical 734-entry repository inventory and subsequent review of the changed journal/retry paths. The historical inventory covered:
- Rust workspace and domain/editing/contract crates.
- Audio capture, playback, recorder, and journals.
- ASR adapters, native FFI, model loading and feature availability.
- App Core, Actor, EventPump, persistence, backup and recovery.
- Tauri commands, OS integration, filesystem access and capabilities.
- React application, hooks, backend bridge, stream store and components.
- CSS, accessibility, tests, fixtures and benchmarks.
- CI, release workflows, packaging scripts, dependencies and documentation.

Current-main spot checks for this revision included:
- `crates/app-core/src/actor.rs`
- `crates/app-core/src/actor/edit_journal.rs`
- `crates/events/src/pump.rs`
- `crates/audio/src/capture.rs`
- `apps/desktop/src/app/useDocumentSession.ts`
- `apps/desktop/src/app/useStreamVisuals.ts`
- `apps/desktop/src/backend/tauriBackend.ts`
- `apps/desktop/src-tauri/src/lib.rs`

Historical whole-tree review and current-main spot checks are not equivalent to a fresh, line-by-line audit of every file. This document does not claim that every line, every UI screen, every feature combination, or every Windows hardware path was re-executed during this revision. Findings are explicitly classified as:
- **Confirmed**: supported by reviewed implementation or test evidence.
- **Likely / needs trace**: structural concern; all call sites or full control flow still need inspection.
- **Device verification**: cannot be closed by source review or Linux CI alone.
- **Historical**: originated in an older baseline and must be revalidated before being treated as current.

### 2.2 Priority definitions

| Priority | Meaning |
|---|---|
| P0 | Direct risk of losing user audio/text, unrecoverable project, indefinite shutdown, or essential release functionality missing |
| P1 | Serious reliability, data-protection window, concurrency, security, or product usability risk |
| P2 | Maintainability, architecture, testability, observability, performance or operational quality |
| P3 | Low-risk cleanup or consistency improvement |
| VERIFY | Requires real device, Windows/WebView2, packaging, or measured performance evidence |

### 2.3 Review principles

- Trace ownership, state transitions, and durability boundaries, not only function bodies.
- For concurrency, inspect spawn, cancellation, timeout, panic, late completion, join and shutdown paths.
- For persistence, distinguish written, flushed, atomically replaced, directory-synced and verified states.
- For UI, distinguish Core-authoritative state from ephemeral presentation state.
- For duplicate-code candidates, compare semantics and failure policy before proposing common code.
- A finding is not closed by implementation alone. It requires regression evidence and a tested SHA.

---

## 3. Architecture assessment

### 3.1 Layering and dependency direction

| Layer | Responsibility | Assessment |
|---|---|---|
| Domain / Editing | Document invariants, edits, undo/redo | Keep independent of UI and OS |
| Contract | Commands, events, snapshots, Rust/TS boundary | Correct boundary; enforce generation/version sync |
| Audio | Capture, playback, recording payload and frame accounting | High-risk timing and device lifecycle boundary |
| ASR Adapter | Native engine, model and FFI isolation | Preserve adapter boundary; unify feature availability |
| Events | Queueing, backpressure and delivery | Validate end-to-end capacity and shutdown semantics |
| App Core | Application state, Actor, orchestration | Correct authority; Actor coordination is too concentrated |
| Persistence / VDoc | Project files, database, journal and recovery | Keep durability domains explicit; clarify cross-store commit order |
| Tauri | OS integration and IPC adapter | Composition root and command adapter can be separated |
| React | Presentation and user interaction | Keep Core as source of truth; reduce oversized session hook |
| CI / Release | Reproducible checks and distribution | Manifest validation and evidence freshness need stronger guarantees |

### 3.2 Key architectural risks

1. **Actor orchestration concentration (P2)**: module splitting exists, but the Actor remains the coordination point for multiple workers and state machines. Extract coordinators only after transition tests exist.
2. **Durability boundary ambiguity (P1)**: normal save, edit journal, recording journal, backup and recovery cleanup must agree on what “durable” means and in what order.
3. **Audio time/frame accounting (P1)**: device frames, captured frames, synthetic silence, persisted frames and wall-clock duration must never be conflated.
4. **UI synchronization complexity (P1/P2)**: snapshot resync, asynchronous subscriptions and the large session hook create race and change-impact risks.
5. **Release resource completeness (P0/P1 historical)**: every distribution format needs final-artifact validation, not merely staging-directory checks.

---

## 4. Block-by-block review

### Block A: Domain, Editing, Contract and generated TypeScript

**Assessment:** Keep the layer separation. The principal risk is not duplicate type names by themselves, but duplicated invariants or conversion logic across Domain, persistence DTO, IPC DTO and UI ViewModel.

Refactor and verification:
- Create a type ownership matrix: domain type, persisted representation, wire contract, UI projection.
- Keep validation at untrusted boundaries; do not remove validation when reading persisted files.
- Centralize repeated conversions only where semantics are identical.
- Generate TypeScript contract types from the Rust source of truth and make CI fail on drift.
- Test null/optional distinction, unknown enum variants, integer bounds and contract version compatibility.
- Use Rust dead-code and TypeScript unused checks, but account for serde, IPC, generated code and dynamic references before deletion.

**Candidates:** duplicated conversion functions, manually maintained generated types, repeated numeric range checks. No specific production symbol is confirmed safe to delete in this review.

### Block B: Audio Capture, Playback, Recorder and Recording Journal

**Assessment:** This is a product-critical subsystem. The design must preserve bounded worker ownership, deterministic stop semantics, exact frame accounting and recoverable persistence.

Refactor and verification:
- Ensure capture worker reservation is released through one ownership/RAII path on spawn failure, panic, open error, close timeout and normal exit.
- Keep active-worker count distinct from orphan-worker count.
- Give device frames, captured frames, dropped frames, synthetic silence frames and persisted frames explicit units/names.
- Specify how loopback silence synthesis ends when Stop is requested.
- Verify journal manifest frame count, payload bytes, gap sidecar and document timeline against a single authoritative committed boundary.
- Property-test playback cursor behavior across repeated loop wraps, seek, range changes and speed changes.
- Keep audio callbacks free of blocking I/O, expensive formatting and avoidable allocation.

**Historical high-risk findings requiring current-status reconciliation:**
- Recording stop / driver close / worker join deadline consistency (P0).
- Loopback synthetic silence versus timeline length mismatch (P1).
- Recording journal / recovery binding / document timeline boundary (P0).
- WSOLA loop-wrap continuity under combined operations (P1/VERIFY).

The capture worker naming/reservation refactor is partially reflected in current code through `MAX_ACTIVE_CAPTURE_WORKERS` and `CaptureWorkerReservation`; this supersedes the old naming-only concern, but does not prove every failure path or device behavior is correct.

### Block C: ASR Adapter, Native FFI, Engine and Model Availability

**Assessment:** Native isolation is appropriate. Product risk comes from inconsistent model/feature availability, FFI assumptions and divergent live/batch setup.

Refactor and verification:
- Build a feature-availability source of truth consumed by startup, runtime, UI capability reporting and diagnostics.
- Compare Live and Batch EngineOptions; share only genuinely common options while preserving intentional warmup, partial, thread-pool and offline differences.
- Validate pointer/null, length, UTF-8, array count and numeric ranges at both inbound and outbound FFI boundaries.
- Preserve typed internal errors until the UI/logging boundary.
- Test missing model, corrupt model, incompatible native library, panic and partial feature availability.

**Candidates:** repeated feature predicates, duplicated option construction, early String conversion of typed errors. These require call-site tracing before consolidation.

### Block D: App Core, Actor, Save, Journal, Recovery and Persistence

**Assessment:** Core ownership is sound, but the coordination surface and durability policy need explicit state machines.

Refactor and verification:
- Gradually extract RecordingCoordinator, SaveCoordinator, RecoveryCoordinator and AsrCoordinator with explicit ownership.
- Keep normal-operation finite retry separate from shutdown data-preservation retry.
- Represent journal writer lifecycle as a coherent state rather than loosely coupled booleans/optional handles/path keys.
- Define when a successful normal save makes an older edit journal obsolete and when retry state/notice can be cleared.
- Centralize recovery cleanup ordering for applied journal, recording journal, temporary files and backup markers.
- Keep storage error categories useful and bounded; do not force every subsystem into one oversized error enum.

#### Finding D-01 / P1: journal retry state may survive a successful normal save

**Status: FIXED / verified on main at 855f187 (2026-12-22)**

Current-main verification:
- Durable normal-save completion calls `journal_after_save(durable)`; only a confirmed durable save clears the retry wait for the saved project's journal.
- Failed or unconfirmed saves preserve retry state.
- Regression test: `durable_save_clears_the_stale_journal_backoff` exercises journal write failures, successful normal save, and an immediate subsequent edit that is journaled.
- Commit `872908621c151319d9ecd582cca51a82539da668`; CI subsequently passed on `855f1870891e1a3b22ab0aa2800d02bee4e26320`.

The earlier 320-second estimate describes the historical concern only and is not a current measured delay.

### Block E: EventPump, Mailbox, Worker Concurrency and Shutdown

**Assessment:** Queue limits and event coalescing are valuable, but queue-local limits do not by themselves prove end-to-end memory or latency bounds.

Refactor and verification:
- Define capacity, payload budget, max age and overflow behavior for EventPump, Actor ASR lane and journal spill.
- Keep estimated queued bytes distinct from process RSS.
- Document the semantic difference between posted, accepted, completed, pending and barrier sequence counters; remove only truly duplicate metrics.
- Model shutdown order: stop producers → drain required Final events → flush journals → persist final state → clean markers → release project lock → exit.
- Bound every blocking wait and specify ownership of timed-out workers.
- Inject spawn failure, panic, timeout, late completion, disk full and subscriber stall.

#### Finding E-01 / P2: journal writer spawn failure

**Fixed and regression-tested** on current main. A test-only spawn-failure seam routes thread creation failure through the common journal failure path. `writer_spawn_failure_is_notified_once_backed_off_and_recovers` verifies one failure notice, exponential retry spacing, successful writer restart and journal persistence. Implementation commit: `872908621c151319d9ecd582cca51a82539da668`; CI baseline: `855f1870891e1a3b22ab0aa2800d02bee4e26320`.

#### Finding E-02 / P1: bounded shutdown

**Fixed and regression-tested** on current main. Shutdown-path worker joins share a deadline. Child-process tests hang the capture source and recognizer, verify the shared wait budget and caller return bound, and confirm the active-recording marker remains for recovery. Journal-writer/save hangs are covered by `shutdown_kill_restart_recovers_the_durable_edit_journal`. The test bound was tightened in `855f187` to require at least the 200 ms shared budget and less than 300 ms plus 400 ms CI scheduling slack. Permanent storage failure may intentionally leave the actor retrying durable preservation work after the caller's bounded wait; that is a data-safety tradeoff, not proof that all worker threads have terminated.

### Block F: Tauri, OS Integration and Filesystem Security

**Assessment:** Tauri should remain an adapter/composition boundary, not a second application core.

Refactor and verification:
- Separate engine/model bootstrap and environment discovery from command registration.
- Maintain a command-to-frontend Backend interface inventory.
- Normalize and authorize filesystem paths consistently; document symlink and TOCTOU policy.
- Treat export grants as capabilities tied to the selected destination and verify the destination at write time.
- Test delayed subscription resolution, unmount, window close, registration failure and duplicate subscription.
- Avoid logging transcript text, audio content, voiceprints or sensitive filesystem paths.

**Candidates:** composition-root code in `lib.rs`, repeated path validation, duplicated error-to-string conversion. These are refactor candidates, not confirmed defects until all command paths are compared.

### Block G: React UI, Hooks, Backend Bridge and Stream Store

**Assessment:** The high-frequency stream store is a good separation from ordinary document state. The main maintainability concern is session state concentration and event lifecycle complexity.

Refactor and verification:
- Split `useDocumentSession` by ownership domains: editor/document, project/home, settings/library, and notices/command lifecycle.
- Preserve event ordering and Core-authoritative state while extracting hooks/reducers.
- Keep `subscribe` and `subscribeStream` on the existing shared `channelSubscription` helper. Further generic abstraction is not automatically beneficial.
- Test snapshot resync in-flight deduplication and revision mismatch behavior.
- Profile StreamStore allocations and React commits before optimizing immutable snapshots or selector behavior.
- Audit duplicate derived state, unused selectors and unreachable UI branches using static analysis and runtime coverage.

**Finding G-01 / P2: Fixed and regression-tested.** `createResyncGate` allows one snapshot request in flight; incoming patches are held off while it is pending, and settled/failed requests release the gate. Tests are in `resyncGate.test.ts`. Implementation commit: `872908621c151319d9ecd582cca51a82539da668`.

### Block H: Components, CSS, Accessibility and Interaction

Refactor and verification:
- Consolidate repeated design tokens only when semantic role and theme behavior match.
- Share dialog/popover focus, Escape, focus-return and scroll-lock lifecycle where behavior is identical.
- Use CSS coverage and build analysis to identify unused selectors/variants; dynamic class construction prevents safe grep-only deletion.
- Verify keyboard-only operation, focus order, screen reader announcements, IME behavior, high DPI and contrast.

No specific CSS class or component export is confirmed safe to delete from the current spot-check.

### Block I: Tests, Fixtures, Benchmarks and Fault Injection

Refactor and verification:
- Prefer virtual time, barriers and channels over arbitrary sleeps for retry and concurrency tests.
- Keep fixture generators as the single source of truth where generated fixtures are used.
- Share fixture factories only when doing so does not hide scenario-specific differences.
- Record benchmark dataset, warmup, iterations, OS, hardware and tested SHA.
- Keep Core microbenchmarks separate from WebView2 end-to-end UI measurements.
- Add fault injection for audio driver stalls, device unplug, disk full, crash-at-flush, writer spawn failure, worker panic and delayed event subscribers.

### Block J: CI, Release, Packaging and Documentation

**Assessment:** Build success does not establish artifact completeness or Windows product acceptance.

Refactor and verification:
- Define one versioned manifest for required models, dictionaries, native DLLs, notices and licenses.
- Reuse the same validator for staging directories and final ZIP/MSI/NSIS artifacts.
- Extract each artifact in a clean Windows VM and validate contents, hashes and feature availability.
- Add docs-only validation for links, duplicate finding IDs, baseline SHA and status freshness.
- Pin CI actions and maintain lockfiles, SBOM and third-party notices.
- Keep one authoritative acceptance ledger; other docs should link to it rather than maintain separate status truth.

**Historical high-risk finding:** package staging and final artifact validation were not fully equivalent, and a previous device record reported a missing language resource. Revalidate every current release format before closure.


### Block K: Performance, Allocation and Memory Safety

**Assessment:** The current design already contains meaningful performance work (incremental projection diff, bounded event payload accounting, stream-specific UI updates, and throttled OS memory sampling). The next step is measurement-led optimization, not broad allocation removal. The existing performance record is useful but mixes Linux reference measurements with unmeasured Windows acceptance criteria; keep those verdicts separate.

#### K.1 Confirmed measurements and limits

- docs/performance.md reports Core edit-operation measurements on Linux 4 vCPU: p95 worst 12.7 ms at 10k utterances, 66.3 ms at 50k, and 151.7 ms at 100k. These are Core execution measurements, not React render or WebView2 end-to-end latency.
- The same record reports a 60-minute ASR run with Core RSS peak 1.22 GB (startup 0.56 GB), with the increase attributed primarily to the model/inference working set. This is a Linux reference result, not a Windows target-device guarantee.
- Long-recording RSS growth after the first 10 minutes remains unmeasured on the target Windows device. Do not infer bounded recording memory from the ASR measurement.
- EventPump defaults cap pending payload estimates at 32 MiB and pending event count at 4096. Its own source explicitly excludes allocator overhead and queue-node memory from the byte estimate. Therefore this is a payload backpressure threshold, not a process RSS ceiling.
- The performance record still marks 10k-utterance UI scrolling, long-recording RSS growth, and fixed-environment EventPump backlog measurements as unmeasured. These are acceptance gaps, not passes.

#### K.2 Current-source findings

**K-01 / P2: EventPump per-event accounting has measurable-cost potential; profile before redesign**

Current crates/events/src/pump.rs retains each pending event's (Instant, estimated_bytes) in a HashMap, locks that map on post and completion, and scans values to compute oldest age. This provides useful end-to-end queue-age telemetry, but creates per-event map storage and synchronization on the event hot path. Do not remove age telemetry or weaken Final-event delivery based on source inspection alone.

Action:
- Benchmark post/completion throughput and p50/p95/p99 latency with realistic event payload distributions and concurrent producers.
- Compare metrics enabled versus a benchmark-only no-age-tracking variant; retain production correctness and observability unless the measured cost is material.
- If material, evaluate a FIFO timestamp queue or sequence-indexed ring only if ordering, failed-send rollback, drain barriers and shutdown behavior remain equivalent.
- Include allocator/RSS measurements; payload bytes alone are insufficient.

**K-02 / P2: StreamStore allocates on high-frequency InputLevel and each animation-frame flush**

Current apps/desktop/src/app/useStreamVisuals.ts computes the channel maximum in the same loop (the spread-call cost was removed in `8729086`). It still allocates a channel array for each InputLevel event and clones the latest snapshot at each animation-frame flush. The real cost depends on event rate, channel count and browser implementation.

Action:
- Measure InputLevel events/sec, allocated bytes/sec, GC pauses and React commits under real capture workloads.
- Retain immutable published snapshots; do not mutate a snapshot currently observable through useSyncExternalStore.
- Profile before attempting buffer reuse or snapshot pooling, because reuse can violate snapshot stability.
- Keep tests for channel-count changes, listener notification coalescing, dispose-before-rAF and stable snapshot semantics.

**K-03 / P2: Document session event fan-out and state updates need UI profiling**

Current useDocumentSession owns many independent state domains and applies document patches before setting React state. This is primarily a render/fan-out and ownership concern, not proof of a memory leak. Splitting hooks can reduce change coupling, but may add subscriptions or duplicate retained state if done mechanically.

Action:
- Profile event bursts (Partial, Final, DocumentPatch, status and notices) with React Profiler and browser performance tooling.
- Record renders per event, commit duration, retained heap and GC pause at 1k/10k/50k/100k utterances.
- Preserve one backend subscription per intended lifecycle and avoid copying the full document into multiple hook-local stores.
- Extract by state ownership only after profiling identifies avoidable render fan-out.

**K-04 / P1-VERIFY: Recording memory growth and audio buffering require a real Windows soak test**

The current performance record has no target-device measurement for RSS growth during a 60-minute recording. The EventPump payload ceiling does not cover all recording buffers, audio ring buffers, journal writer buffers, ASR queues, model memory, WebView heap, native allocations or allocator fragmentation.

Action:
- Run 60-minute and multi-hour recording on the target Windows device, with and without concurrent ASR.
- Sample process and WebView2 RSS/private bytes at fixed intervals; record audio duration, persisted frame count, queue peaks, journal size, dropped frames and GC activity.
- Repeat with device unplug/reconnect, slow storage and subscriber stalls.
- Verify memory reaches a stable envelope after warm-up and that stop/recovery does not retain worker or buffer ownership.
- Do not lower queue limits or drop Final events as a memory workaround; use explicit backpressure and preserve data.

**K-05 / P2: Core projection and validation remain document-size-scaled**

The performance record attributes the remaining large-document cost to full projection reconstruction, previous projection release and document validation. At 100k utterances the measured Core p95 is 151.7 ms. This is within the current provisional Linux SLO but can become user-visible on slower Windows CPUs; UI rendering is not included.

Action:
- Add a separate benchmark for patch generation/application, projection, validation and React rendering.
- Consider reusing unchanged Arc<Segment> projections only if lock state, text runs, speaker metadata and all derived UI fields are proven unchanged.
- Consider incremental validation only with an invariant-preserving API and differential/property tests against full validation.
- Keep full validation as the correctness oracle. Do not trade document integrity for a benchmark win.

**K-06 / P2: Memory telemetry must distinguish estimated payload, process RSS and native/WebView memory**

EventPump exposes estimated pending payload bytes, while the application also samples OS available memory. These metrics answer different questions. Label dashboards and logs explicitly; never present the 32 MiB EventPump threshold as a whole-process memory cap. Include process private bytes/RSS, WebView2 process memory, native ASR working set and queue payload estimates as separate series.

#### K.3 Performance and memory refactor decision

1. Preserve the current bounded backpressure and Final-event delivery semantics.
2. Instrument before optimizing EventPump, StreamStore or React state fan-out.
3. Prioritize Windows recording memory soak and long-document UI profiling because those are currently unmeasured.
4. Keep benchmark baselines tied to hardware, OS, build mode, dataset, warmup, sample count and commit SHA.
5. Require before/after measurements and correctness tests for every performance refactor. A lower allocation count alone is not sufficient if latency, memory retention or data safety regresses.

---

## 5. Consolidated finding register

| ID | Priority | Area | Finding / action | Status |
|---|---|---|---|---|
| D-01 | P1 | Save / Journal | Stale journal retry state after durable normal save | **Fixed（2026-12-22）**: 現行 main で再現を確認（永続化を確認した保存の後も記録ファイルの再試行の待ちが残り、次の編集の記録が最大 64 周期遅れる）。`journal_after_save(durable)` が確認済みの保存のときだけ、そのプロジェクトの記録ファイルの待ちを消す。未確認・失敗の保存では残す。試験 `durable_save_clears_the_stale_journal_backoff` |
| E-01 | P2 | Journal worker | Direct spawn-failure fault injection missing | **Fixed（2026-12-22）**: 試験専用の起動失敗の差し込み口を追加。`writer_spawn_failure_is_notified_once_backed_off_and_recovers`（失敗の通知 1 回、3 回の失敗が共通処理を通り間隔が 1・2 倍以上、起動できたら記録を書いて再開を通知） |
| E-02 | P1 | Shutdown | End-to-end bounded shutdown and join graph | Fixed: every shutdown-path join uses the shared deadline (`join_worker_within`, `join_workers_by`, `join_worker_result_within`); child-process test `shutdown_returns_by_the_deadline_when_a_dependency_hangs` hangs the capture driver and recognizer forever and asserts the shared budget was actually waited (≥ 200 ms) and the caller limit held (< 300 ms + 400 ms CI slack) with the recording marker kept. Journal-writer and save hangs are covered by `shutdown_kill_restart_recovers_the_durable_edit_journal` |
| B-01 | P0 | Audio / Recovery | Recording journal, recovery binding and timeline single committed boundary | Fixed (revalidated): `audio::recover` truncates to the last persisted block and is the single frame authority; gaps are accepted only within it (`read_gaps_within_frames`, else fail-closed notice); open rechecks the length; ASR replay requires the binding's terminal sequence and content epoch (`validate_recovery_binding`) |
| B-02 | P1 | Audio | Loopback synthetic silence and frame accounting | Historical, device evidence required |
| B-03 | P1 | Playback | WSOLA cursor continuity across combined operations | Historical, device evidence required |
| C-01 | P1 | ASR | Model/feature availability has one authoritative policy | Candidate, trace required |
| F-01 | P1 | Filesystem | Path authorization, symlink and TOCTOU policy | Candidate, command-by-command audit |
| G-01 | P2 | UI sync | Snapshot resync single-flight behavior | **Fixed（2026-12-22）**: 現行 main で、差分の適用に続けて失敗するとそのたびに文書全体を取り直していた。`createResyncGate` で取り直しを同時に 1 回にし、応答までの差分は捨てる（応答に含まれる）。受け付けられない・失敗なら待ちを解く。`resyncGate.test.ts` |
| A-01 | P2 | Architecture | Actor orchestration concentration | Ongoing |
| A-02 | P2 | UI architecture | useDocumentSession state ownership concentration | Ongoing |
| A-03 | P2 | Tauri | Composition root and command adapter separation | Candidate |
| A-04 | P2 | Contract | Generated Rust/TS contract drift prevention | CI enforcement required |
| A-05 | P2 | Observability | EventPump metric semantics and duplicate counters | Inventory required |
| A-06 | P2 | Audio | Frame/time unit types and conversion ownership | Inventory required |
| R-01 | P1 | Release | Final artifact manifest validation for all formats | Fixed: ZIP, MSI and NSIS are each extracted and compared with the staged ASR manifest and must contain the app executable; NSIS no longer degrades to a warning (falls back to a silent install, else fails). Not yet exercised by a Release run |
| R-02 | P2 | Docs | Single acceptance status source and docs freshness CI | Improvement required |
| K-01 | P2 | EventPump | Per-event timestamp map/locking/age scan hot-path cost | Profile required; no defect proven |
| K-02 | P2 | Stream UI | InputLevel array mapping and per-flush snapshot allocations | 部分対応（2026-12-22）: 最大値を引数展開でなく同じ走査で求める。配列は購読者のスナップショットなので毎回作る（不変性を保つ）。rAF ごとの複製の見直しは計測後 |
| K-03 | P2 | React UI | Session event fan-out and render/heap behavior | Profile required |
| K-04 | P1-VERIFY | Recording | Target-Windows long-recording RSS envelope unmeasured | Open; device soak required |
| K-05 | P2 | Core | Full projection rebuild and document validation scale with document size | Measured Linux; incremental refactor gated by correctness |
| K-06 | P2 | Observability | Payload estimate must not be confused with process memory | Documentation/telemetry clarity required |

### Previous journal retry findings

| Previous ID | Description | Current assessment |
|---|---|---|
| R-22 | Retry state shared between projects | Resolved in reviewed change: retry state keyed by journal path, with project-isolation test |
| R-23 | Writer thread spawn failure bypassed common failure handling | Implementation path unified; direct injection test remains missing |
| R-25 | Fixed sleep in retry tests | Replaced by virtual-time scheduling in reviewed change |
| R-24 | Performance document iteration mismatch | Documentation updated to warmup 10, 10k utterances 1000 iterations, 50k/100k 200 iterations |

Do not treat historical statuses as proof of current-main behavior without checking the corresponding implementation and CI run.

---

## 6. Duplicate, redundant and deletion-candidate policy

### 6.1 High-value refactor candidates

| Refactor ID | Area | Candidate | Recommended decision |
|---|---|---|---|
| RF-01 | Actor | Repeated orchestration/state ownership | Extract coordinators gradually, preserving event order |
| RF-02 | Persistence | Retry/backoff/durability policy repeated across save/journal/backup | Inventory semantics first; share policy only where equivalent |
| RF-03 | EventPump | Similar-looking counters | Document semantics; remove only proven duplicate counters |
| RF-04 | Tauri | Bootstrap and IPC registration mixed in composition root | Separate modules without moving domain rules to shell |
| RF-05 | React | Session hook owns unrelated state domains | Extract feature hooks/reducers |
| RF-06 | Stream UI | Per-flush object/array allocations | Profile first; optimize only measured bottlenecks |
| RF-07 | Backend bridge | subscribe / subscribeStream similar wrappers | Existing common helper is sufficient; avoid over-abstraction |
| RF-08 | ASR | Live/Batch option construction | Shared builder for common options, explicit intentional differences |
| RF-09 | ASR/Tauri/UI | Repeated feature/model availability predicates | Central feature registry |
| RF-10 | Audio | Multiple frame/time/persisted representations | Explicit units and single conversion ownership |
| RF-11 | Filesystem | Path validation/authorization repeated across commands | Shared security policy and tests |
| RF-12 | Tests | Generated and hand-maintained fixture duplication | Generator as source of truth |
| RF-13 | CSS | Repeated tokens/dialog lifecycle/selectors | Coverage-led consolidation |
| RF-14 | Release | Bash/PowerShell artifact validation drift | Shared manifest and equivalent validators |
| RF-15 | Docs | Acceptance/review status maintained in multiple places | Single authoritative ledger |
| RF-16 | EventPump | Per-event queue-age HashMap and lock overhead | Benchmark first; retain correctness and age telemetry |
| RF-17 | Stream UI | InputLevel mapping and per-frame object allocations | Profile first; preserve immutable snapshot contract |
| RF-18 | React | Session event fan-out and retained document state | Profile first; extract by ownership, avoid duplicated stores |
| RF-19 | Core projection | Full projection/validation on large documents | Incremental reuse only with differential tests |
| RF-20 | Memory telemetry | Payload bytes, process RSS, WebView/native memory conflated | Separate metrics and labels |

### 6.2 Safe deletion verdict

**No production code is approved for deletion based on the evidence gathered for this revision.**

Before deleting any symbol/file:
1. Check all Rust call sites, public exports, feature-gated builds and tests.
2. Check serde reflection, Tauri command registration, IPC strings and generated code.
3. Check TypeScript dynamic imports/registries, CSS dynamic class names and runtime route registries.
4. Check packaging scripts, resources and release workflows.
5. Run all relevant feature combinations and regression tests.

A code block that looks duplicated may encode different durability, ordering, retry, security or user-notification semantics. Consolidate only after those semantics are documented.

---

## 7. Prioritized implementation roadmap

### Gate 1: Data safety and shutdown
1. Revalidate and, if present, fix D-01.
2. Revalidate B-01 recording journal/recovery/timeline consistency.
3. Revalidate E-02 bounded shutdown; add deterministic hang/panic/timeout injection.
4. Add E-01 spawn-failure injection.
5. Confirm all save and journal cleanup paths preserve recoverability.

### Gate 2: Audio correctness and native reliability
1. Reconcile device/captured/persisted/synthetic frame accounting.
2. Add property tests for playback cursor and loop transitions.
3. Verify device unplug, loopback silence, stop latency and long-duration recording on Windows.
4. Test native model load failures and feature availability combinations.

### Gate 3: Security and release integrity
1. Audit each Tauri filesystem command and capability.
2. Centralize path authorization and test symlink/TOCTOU cases.
3. Validate final ZIP/MSI/NSIS artifacts against one manifest.
4. Verify clean Windows install, WebView2 availability and offline model availability.

### Gate 4: UI synchronization and product usability
1. Confirm G-01 and add single-flight snapshot resync if needed.
2. Test subscription races and StrictMode lifecycle.
3. Test IME composition with concurrent ASR Final and Undo/Redo.
4. Measure 10k/50k/100k utterance UI performance before virtualization changes.

### Gate 5: Performance, memory and maintainability
1. Measure target-Windows recording RSS/private bytes for 60-minute and multi-hour sessions.
2. Add 1k/10k/50k/100k utterance UI profiling, separate from Core microbenchmarks.
3. Profile EventPump hot-path accounting and StreamStore allocations before changing either.
4. Split Actor and useDocumentSession by ownership boundaries only after transition/render behavior is covered.
5. Establish contract generation CI; inventory counters and unused state.
6. Run dead-code, dependency, CSS coverage and package-resource analysis.
7. Consolidate docs and acceptance ledger.

---

## 8. Required evidence for closing findings

Every finding closure must include:
- Finding ID and root cause.
- Exact files/functions changed.
- Regression test name and failure mode covered.
- CI workflow run URL and tested commit SHA.
- Windows/device evidence where applicable.
- Whether the finding is fixed, fixed-but-unverified, mitigated, or intentionally retained.

Status meanings:
- **OPEN**: issue remains.
- **FIXED-UNVERIFIED**: code changed, evidence insufficient.
- **FIXED-VERIFIED**: regression test and required CI/device evidence pass.
- **MITIGATED**: risk reduced but not removed.
- **WONTFIX**: explicit rationale and accepted risk.
- **HISTORICAL-REVALIDATE**: older finding whose current status is unknown.

Never convert a historical FAIL into PASS merely because a related code change merged.

---

## 9. CI and evidence record

For Claude code commit `a600b71d2f101b89226728c186dff5c229bf7c8e`:
- Code CI run 50863454887: PASS.
- Documentation run 50863454772: PASS.

For Claude ledger/documentation commit `cda746381b7d95f70ada5ac7afbfc32ac178ccce`:
- Documentation runs 50864540980 and 50864535127: PASS.

These runs establish the results for their respective commits and workflows only. They do not establish Windows hardware acceptance, WebView2 performance, clean installer acceptance, or the status of later commits.

The review document replacement commit `bc17b5100a194e08951af807929c82d19289629f` and this performance/memory integration commit `37182bcf4b7bb782016cdb37abedd3b9bb71eb52` are recorded in Git history. No push-triggered workflow run was returned for the latest integration commit at verification time; CI status is therefore unconfirmed.

---

## 10. Final decision

- Keep the current layered architecture and Rust/Core source-of-truth model.
- Prioritize data safety, recording recovery, shutdown bounds, audio frame correctness and final-artifact completeness over cosmetic cleanup.
- Treat Actor/UI state concentration as a maintainability risk, not a reason for a rewrite.
- Treat EventPump's payload budget as backpressure accounting, not a total memory cap.
- Require Windows long-recording memory evidence and UI profiling before declaring performance/memory acceptance.
- Do not implement speculative allocation optimizations without before/after profiling and correctness tests.
- Avoid merging superficially similar code when failure policy or ordering differs.
- No production deletion is approved without complete reference and build-configuration analysis.
- Product release readiness remains **NOT ESTABLISHED** until P0/P1 items and Windows/device acceptance have current, SHA-linked evidence.

This document is the consolidated active review ledger. Historical review documents remain historical evidence; new findings and status changes should be maintained here or in a single linked acceptance ledger, not appended as independent competing status lists.


---

## 11. Follow-up review and corrective changes (2026-12-28)

Reviewed the current main after PR #180, PR #181 and the v27 acceptance updates. The following two source-level issues were confirmed and corrected.

### 11.1 AUD-180-02 / P2: OutputSink default reopen falsely reported success

**Root cause:** `OutputSink::reopen()` returned `Ok(())` by default. A future or test sink that reports a device failure but does not implement reopening could be treated as recovered even though its output remains unavailable.

**Correction:**
- Default implementation now returns an explicit `AudioError::Device` stating that reopening is unsupported.
- DeviceOutput continues to implement real reopening and volume preservation.
- Added `reopen_not_supported_by_default_fails_closed` using a sink that intentionally relies on the trait default.

**Status:** FIXED-UNVERIFIED pending CI. Windows device-loss/reconnect remains a separate hardware acceptance item and is not closed by this unit test.

### 11.2 ASR-181-03 / P2: LCS allocation budget excluded matrix borders

**Root cause:** the guard checked `a.len() * b.len()`, but the allocated DP matrix is `(a.len() + 1) * (b.len() + 1)`. The actual allocation could therefore exceed the stated 4,000,000-cell ceiling. Saturating arithmetic on the old product did not account for the extra row and column.

**Correction:**
- Added `within_cell_budget` and checked the full matrix dimensions, including the border row and column.
- Saturating arithmetic makes overflow fail closed.
- Added `DP表は境界行と列を含めて上限を守る` for exact-boundary, over-boundary and overflow cases.
- Added `繰り返し文字でも順序を保って対応する` to pin down deterministic ordered matching for repeated characters.

**Status:** FIXED-UNVERIFIED pending CI. Above-budget input intentionally retains only common prefix/suffix alignment; this behavior remains a documented accuracy tradeoff rather than an allocation failure.

### 11.3 Remaining review actions

| ID | Priority | Action | Status |
|---|---|---|---|
| AUD-180-01 | P1-DEVICE | Verify playback after USB/Bluetooth output removal, reconnection and default-device change on Windows | OPEN / hardware required |
| ASR-181-01 | P2 | Add rerecognition regression cases for repeated identical utterance text and ambiguous time-order matching | OPEN |
| ASR-181-02 | P2 | Add out-of-order Normalized/correction and duplicate correction delivery tests; establish idempotency contract | OPEN |
| PERF-181-01 | P2 | Benchmark LCS time and peak allocation near the 4,000,000-cell limit on representative Windows hardware | OPEN / measure first |
| UI-181-01 | P2 | Profile timeline render and retained heap at 10k/50k/100k segments | OPEN / measure first |
| K-04 | P1-VERIFY | Windows 60-minute and multi-hour recording RSS/private-bytes/WebView2/native-ASR soak | OPEN / hardware required |

Do not close the device or performance findings based solely on unit tests. Record the exact tested commit, Windows build, device, workload and artifact for any acceptance result.

**Code changes in this follow-up:**
- `137a4ef99597982ec69c0ccaa6bc4fc85a910c94`: fail-closed default for output reopening and regression test.
- `1c783539ff92d574d618b7a9d55044ed71f6c6dc`: LCS matrix budget and matching tests.
- `d9381d42e01e3f3bc86e5e271966bda70a6e4272` and `60595f87d3597e1b7a3b4ac4dd971baab78d450d`: test imports and formatting.

CI for these commits was not yet verified when this review note was prepared.
