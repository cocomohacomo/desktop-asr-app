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

### 4. Fixture drift caused by an over-broad source scanner
- Symptom: `notice_ipc_fixture_matches_the_core_serialization` fails on both Windows and Ubuntu.
- Observed cause: a lexical scanner treated a generic `code:` field on a non-Notice domain struct (`Issue`) as a serialized `CoreEvent::Notice` code. A fixture edit alone did not fix the source of the false positive.
- Prevention:
  - Keep scanner scope tied to the exact serialized construct (`CoreEvent::Notice { ... }`), not a generic field name or a nearby `NoticeLevel`.
  - Add regression cases for unrelated structs both before and after a valid Notice block, including an `Issue { level: NoticeLevel, code: ... }`.
  - Verify both directions: all discovered Notice codes have UI labels, and the committed IPC fixture exactly matches generated serialization.
  - When a fixture test fails, inspect the generated/expected set and scanner input before editing fixture JSON. Do not remove a fixture entry merely to make the test pass.
  - If the lexical scanner cannot reliably distinguish Rust syntax, replace it with a syntax-aware approach rather than adding increasingly fragile string heuristics.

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
