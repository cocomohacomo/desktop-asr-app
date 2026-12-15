# CI failure patterns and preflight checklist

This document records failure modes observed in the repository CI and the checks required before pushing a change. Treat a green local check as necessary but not sufficient: the authoritative matrix is GitHub Actions on both Ubuntu and Windows plus the frontend job.

## Observed failure patterns

### 1. Rust formatting drift
- Symptom: `cargo fmt --all --check` fails before compilation.
- Observed cause: test assertions or multiline expressions were committed without running rustfmt.
- Prevention:
  - Run `cargo fmt --all` after Rust edits.
  - Review the formatted diff.
  - Run `cargo fmt --all --check` immediately before pushing.

### 2. Clippy warnings promoted to errors
- Symptom: Clippy fails with `-D warnings`, including `doc-markdown`.
- Observed cause: Markdown identifiers in Rust documentation/comments were escaped as `\\`` rather than using normal backticks.
- Prevention:
  - Run the exact CI command: `cargo clippy --workspace --all-targets --all-features --locked`.
  - Inspect every warning, including documentation lints. Do not suppress a lint without understanding the API/documentation consequence.

### 3. Borrowed versus owned identifier mismatch
- Symptom: Rust compile error such as E0308 in an Actor path.
- Observed cause: comparing/passing a borrowed identifier (for example `&job.id`) where the receiving API expects the owned identifier type.
- Prevention:
  - Normalize identity tuples at the boundary and make ownership explicit.
  - Check function signatures and enum payload ownership before changing call sites.
  - Run Clippy and the full workspace tests, not only the touched crate.

### 4. Notice fixture drift caused by source-scanner false negatives

- Symptom: `notice_ipc_fixture_matches_the_core_serialization` fails on both Ubuntu and Windows even though the fixture and UI labels already contain the missing Notice code.
- Observed causes:
  - The earlier lexical scanner used `source.split("#[cfg(test)]").next()`. This did not skip only test code; it discarded the entire remainder of the Rust file after the first test-only item.
  - In this incident, `actor.rs` contains a test-only module before the production `audio_cache_failed()` helper. The helper emits `CoreEvent::Notice { code: "audioCacheFailed", ... }`, but the scanner never reached it.
  - The missing code also changed the index used to generate deterministic Notice levels, so the assertion displayed a large downstream fixture mismatch. That larger diff was a consequence of one scanner false negative, not dozens of fixture edits.
  - Earlier substring heuristics also misclassified unrelated `Issue.code` fields and mishandled nested expressions. Adding more substring/brace heuristics does not provide a reliable Rust parser.
- Prevention:
  - Parse each Rust source file with the syntax-aware `syn` parser and visit Rust AST items/expressions.
  - Skip only nodes marked `#[cfg(test)]` or `#[test]`; never truncate the rest of a source file when a test-only item is encountered.
  - Identify `CoreEvent::Notice` struct fields structurally. For positional calls, inspect conditional `NoticeLevel` expressions recursively, collect literal codes passed to the repository's `notice(...)` helper even when its level is forwarded through a variable, recognize `(NoticeLevel, "code", message)` tuples, and parse `vec!` macro expression lists before visiting their Notice payloads. Do not scan arbitrary macro text as raw source.
  - Keep regression cases for non-Notice `Issue.code`, nested level expressions, comments/string literals that resemble Rust code, positional constructors, and production Notice items located after a `#[cfg(test)]` module.
  - When a fixture test fails, inspect the generated/expected set and the scanner before editing fixture JSON. Never delete a fixture entry solely to silence a mismatch. Confirm the exact code is emitted by a production Notice constructor. In the earlier `asrUnavailable` incident, that code was not in the generated Notice set and had to remain absent.
  - Regenerate the `known` array from the complete sorted code set emitted by the test (including codes inside `vec!`, tuple payloads, and conditional-level helper calls). Preserve the `edge` array verbatim; assign levels using the test's deterministic `Info` → `Warning` → `Error` rotation over the sorted complete set. Adding only the most recently discovered codes leaves stale omissions and produces an IPC fixture mismatch even when the label-coverage test passes.
  - Compare the generated fixture with the committed fixture byte-for-byte, normalizing only documented line endings. Do not accept a partial match or infer fixture correctness from UI labels alone.
  - When replacing the scanner implementation, preserve the source-file discovery traversal and account for `syn` AST enums being non-exhaustive: retain a wildcard fallback for `Item`, `ImplItem`, and `TraitItem`. Do not add a redundant explicit `Verbatim` arm beside the wildcard (Clippy `match_same_arms`). Compare `syn::Ident` directly with `&str`; converting it to an owned `String` only to compare triggers `cmp_owned`. Inspect the complete refactor diff, not only the new visitor.

### 5. Cross-platform test parity
- Symptom: a Rust workspace test fails on both Ubuntu and Windows while formatting and Clippy pass.
- Prevention:
  - Treat a failure reproduced on both operating systems as a code/fixture/test-contract issue until evidence shows otherwise.
  - Check platform-specific path, newline, filesystem, and process behavior separately when only one OS fails.
  - Do not report CI as passed based on the frontend job or one Rust platform.

## Required pre-push review

1. Inspect the complete diff for accidental scope changes, generated files, fixture drift, and unrelated UI changes.
2. Run `cargo fmt --all`, then `cargo fmt --all --check`.
3. Run `cargo clippy --workspace --all-targets --all-features --locked` with warnings treated as errors.
4. Run `cargo test --workspace --all-features --locked`.
5. Run `bash tools/check-no-network.sh` on a Unix environment.
6. Run frontend checks: `pnpm typecheck`, `pnpm test`, and `pnpm build`.
7. For source-scanned contracts and serialized fixtures, add negative regression cases for false positives and compare generated output byte-for-byte (normalizing only documented line endings).
8. After pushing, verify the exact head SHA and wait for all required Ubuntu, Windows, and frontend jobs. A previous green run for an older SHA does not validate the current head.

## Reporting rules

- Report each job separately and include the tested commit SHA.
- Distinguish queued/in-progress, failed, and passed. Never describe an in-progress run as successful.
- Do not merge while any required check is pending or failing.
- If a rerun is needed, identify whether it tests the same SHA or a newer commit.
