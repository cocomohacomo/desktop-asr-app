//! End-to-end actor orchestration tests for durable ASR restart recovery.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use app_core::{Core, CoreHandle, EngineAvailability, Services};
use asr_adapter::{AsrEvent, DurableEventJournal, EventKind, JournalOwner};
use contract::{Command, CommandResult, CoreEvent};
use domain::{SampleRate, TranscriptDocument, testing::SequentialIdSource};
use vdoc::{
    JournalRecoveryBinding, JournalRecoveryBindingInput, RecoveryLifecycle, RecoveryReplayPolicy,
};

fn temp_dir(label: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "app-core-asr-restart-{label}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&path);
    std::fs::create_dir_all(&path).unwrap();
    path
}

fn empty_core() -> Core {
    Core::new(
        TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    )
}

fn save_core(core: &mut Core, path: &Path) {
    let (request, _) = core.begin_save(path.to_str()).unwrap();
    let outcome = vdoc::save(&request.target, &request.snapshot).unwrap();
    core.save_finished_with_id(request.save_id, Ok(outcome), None)
        .unwrap();
}

fn subscribe(handle: &CoreHandle) -> Receiver<CoreEvent> {
    let (sender, receiver) = mpsc::channel();
    handle.subscribe(Box::new(move |event| sender.send(event.clone()).is_ok()));
    receiver
}

fn wait_for(receiver: &Receiver<CoreEvent>, predicate: impl Fn(&CoreEvent) -> bool) -> CoreEvent {
    let deadline = std::time::Instant::now() + Duration::from_secs(30);
    loop {
        let event = receiver
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .expect("expected actor event was not delivered");
        if predicate(&event) {
            return event;
        }
    }
}

struct ActiveJournalFixture {
    data_dir: PathBuf,
    project_path: PathBuf,
    journal_path: PathBuf,
    owner_path: PathBuf,
    journal_id: String,
}

fn active_journal_fixture(label: &str) -> ActiveJournalFixture {
    active_journal_fixture_with_event(label, &AsrEvent::new(EventKind::Final, ""))
}

fn active_journal_fixture_with_event(label: &str, event: &AsrEvent) -> ActiveJournalFixture {
    active_journal_fixture_with_options(label, event, false, false, false)
}

fn active_journal_fixture_with_event_and_stale_epoch(
    label: &str,
    event: &AsrEvent,
    stale_epoch: bool,
) -> ActiveJournalFixture {
    active_journal_fixture_with_options(label, event, stale_epoch, false, false)
}

fn active_journal_fixture_with_options(
    label: &str,
    event: &AsrEvent,
    stale_epoch: bool,
    cursor_ahead: bool,
    sequence_gap: bool,
) -> ActiveJournalFixture {
    let data_dir = temp_dir(label);
    let asr_dir = data_dir.join("asr").join("events");
    std::fs::create_dir_all(&asr_dir).unwrap();
    let project_path = data_dir.join("project.vdoc");
    let journal_path = asr_dir.join("owned.journal");

    let mut core = empty_core();
    // A user-originated mutation establishes the semantic content epoch.
    assert_eq!(
        core.execute(&Command::CreateSpeaker {
            name: "Speaker 1".into(),
        })
        .0,
        CommandResult::Accepted
    );
    let epoch = core
        .project_state()
        .content_epoch()
        .unwrap()
        .expect("new project must have a semantic content epoch");
    let project_id = core.project_state().project_id().to_string();
    let job_id = "job0000000000001";
    let generation = 7;
    let owner = JournalOwner::new(project_id.clone(), job_id, generation).unwrap();
    let (journal_id, session_id, owner_path) = {
        let mut journal = DurableEventJournal::open_owned(&journal_path, &owner).unwrap();
        journal.append(generation, event).unwrap();
        if sequence_gap {
            journal
                .append(
                    generation,
                    &AsrEvent::new(EventKind::Final, "second sequence gap fixture"),
                )
                .unwrap();
        }
        (
            journal.journal_id().unwrap().to_owned(),
            journal.session_id().unwrap().to_owned(),
            journal.owner_path(),
        )
    };
    if sequence_gap {
        // Keep the valid file preamble and second complete record. The resulting
        // journal begins at sequence 2, so the normal reader must reject the gap.
        let bytes = std::fs::read(&journal_path).unwrap();
        let records = bytes
            .windows(4)
            .enumerate()
            .filter_map(|(index, window)| (window == b"ASRJ").then_some(index))
            .collect::<Vec<_>>();
        assert_eq!(records.len(), 2, "fixture must contain exactly two records");
        let mut gapped = bytes[..records[0]].to_vec();
        gapped.extend_from_slice(&bytes[records[1]..]);
        std::fs::write(&journal_path, gapped).unwrap();
    }
    let binding = JournalRecoveryBinding::new(JournalRecoveryBindingInput {
        journal_id: journal_id.clone(),
        project_id,
        job_id: job_id.into(),
        generation,
        session_id,
        document_revision: "cccccccccccccccc".into(),
        lifecycle: RecoveryLifecycle::Active,
        replay_policy: RecoveryReplayPolicy::AppendOnly,
        terminal_sequence: None,
    })
    .unwrap()
    .with_content_epoch(epoch);
    core.upsert_journal_recovery_binding(binding).unwrap();
    if stale_epoch {
        // Persist a later semantic edit while retaining the original binding epoch.
        assert_eq!(
            core.execute(&Command::CreateSpeaker {
                name: "Speaker after journal binding".into(),
            })
            .0,
            CommandResult::Accepted
        );
    }
    if cursor_ahead {
        let (mut request, _) = core.begin_save(project_path.to_str()).unwrap();
        // Cursor advancement is monotonic and contiguous: establish sequence 1
        // before constructing the deliberately ahead-of-tail sequence 2 state.
        request
            .snapshot
            .preserved
            .advance_applied_event_cursor(&journal_id, 1)
            .unwrap();
        request
            .snapshot
            .preserved
            .advance_applied_event_cursor(&journal_id, 2)
            .unwrap();
        let outcome = vdoc::save(&request.target, &request.snapshot).unwrap();
        core.save_finished_with_id(request.save_id, Ok(outcome), None)
            .unwrap();
    } else {
        save_core(&mut core, &project_path);
    }

    ActiveJournalFixture {
        data_dir,
        project_path,
        journal_path,
        owner_path,
        journal_id,
    }
}

fn open_project_with_data_dir(
    project_path: &Path,
    data_dir: &Path,
) -> (CoreHandle, Receiver<CoreEvent>) {
    let handle = CoreHandle::spawn(empty_core());
    let events = subscribe(&handle);
    handle.attach(
        Services {
            data_dir: Some(data_dir.to_path_buf()),
            ..Services::default()
        },
        EngineAvailability::Unavailable("restart recovery test".into()),
    );
    assert_eq!(
        handle.execute(Command::OpenProject {
            path: project_path.to_string_lossy().into_owned(),
            discard_unsaved: Some(true),
        }),
        CommandResult::Accepted
    );
    (handle, events)
}

#[test]
fn actor_recovers_active_journal_only_after_boundary_and_final_snapshots_are_verified() {
    let fixture = active_journal_fixture("active-success");
    let (handle, events) = open_project_with_data_dir(&fixture.project_path, &fixture.data_dir);

    wait_for(&events, |event| {
        matches!(event, CoreEvent::AsrRecoveryCandidatesChanged { .. })
    });
    assert_eq!(
        handle.execute(Command::RecoverAsrJournal {
            journal_id: fixture.journal_id.clone(),
        }),
        CommandResult::Accepted
    );
    let completed = loop {
        let event = events
            .recv_timeout(Duration::from_secs(15))
            .expect("recovery did not emit a completion or failure notice");
        if let CoreEvent::Notice { code, message, .. } = &event {
            assert!(
                code != "asrRecoveryFailed",
                "recovery failed before completion: {message}"
            );
            if code == "asrRecoveryCompleted" {
                break event;
            }
        }
    };
    assert!(matches!(
        completed,
        CoreEvent::Notice { message, .. }
            if message.contains("最終スナップショット") && message.contains("保持")
    ));
    // The completion path refreshes the catalog asynchronously; wait before deleting the fixture.
    wait_for(&events, |event| {
        matches!(event, CoreEvent::AsrRecoveryCandidatesChanged { .. })
    });

    let reopened = vdoc::open(&fixture.project_path).unwrap();
    let bindings = reopened.preserved.journal_recovery_bindings().unwrap();
    let binding = bindings
        .iter()
        .find(|binding| binding.journal_id == fixture.journal_id)
        .expect("recovered binding must remain durable");
    assert_eq!(binding.lifecycle, RecoveryLifecycle::Interrupted);
    assert_eq!(
        reopened
            .preserved
            .applied_event_sequence(&fixture.journal_id)
            .unwrap(),
        binding.terminal_sequence.unwrap()
    );
    assert!(fixture.journal_path.exists(), "source journal is retained");
    assert!(fixture.owner_path.exists(), "owner sidecar is retained");

    drop(handle);
    std::fs::remove_dir_all(fixture.data_dir).unwrap();
}

#[test]
fn actor_rejects_recovery_when_project_has_uncommitted_changes() {
    let fixture = active_journal_fixture("dirty-reject");
    let (handle, events) = open_project_with_data_dir(&fixture.project_path, &fixture.data_dir);
    wait_for(&events, |event| {
        matches!(event, CoreEvent::AsrRecoveryCandidatesChanged { .. })
    });

    assert_eq!(
        handle.execute(Command::CreateSpeaker {
            name: "Unsaved speaker".into(),
        }),
        CommandResult::Accepted
    );
    let result = handle.execute(Command::RecoverAsrJournal {
        journal_id: fixture.journal_id.clone(),
    });
    assert!(matches!(
        result,
        CommandResult::Rejected {
            code: contract::RejectCode::Locked,
            ..
        }
    ));
    assert!(fixture.journal_path.exists());
    assert!(fixture.owner_path.exists());

    drop(handle);
    std::fs::remove_dir_all(fixture.data_dir).unwrap();
}

#[test]
fn actor_stops_on_unmatched_normalization_and_retains_the_source_journal() {
    let fixture = active_journal_fixture_with_event(
        "unmatched-normalization",
        &AsrEvent::new(EventKind::Normalized, "normalized without a Final"),
    );
    let (handle, events) = open_project_with_data_dir(&fixture.project_path, &fixture.data_dir);

    wait_for(&events, |event| {
        matches!(event, CoreEvent::AsrRecoveryCandidatesChanged { .. })
    });
    assert_eq!(
        handle.execute(Command::RecoverAsrJournal {
            journal_id: fixture.journal_id.clone(),
        }),
        CommandResult::Accepted
    );
    let failed = wait_for(
        &events,
        |event| matches!(event, CoreEvent::Notice { code, .. } if code == "asrRecoveryFailed"),
    );
    let CoreEvent::Notice { message, .. } = failed else {
        panic!("expected recovery failure notice");
    };
    assert!(
        message.contains("再適用") && message.contains("保持"),
        "unexpected recovery failure: {message}"
    );

    let reopened = vdoc::open(&fixture.project_path).unwrap();
    let binding = reopened
        .preserved
        .journal_recovery_bindings()
        .unwrap()
        .into_iter()
        .find(|binding| binding.journal_id == fixture.journal_id)
        .expect("boundary binding remains persisted after replay failure");
    assert_eq!(binding.lifecycle, RecoveryLifecycle::Interrupted);
    assert_eq!(
        reopened
            .preserved
            .applied_event_sequence(&fixture.journal_id)
            .unwrap(),
        0,
        "a rejected normalization record must not advance the durable cursor"
    );
    assert!(fixture.journal_path.exists(), "source journal is retained");
    assert!(fixture.owner_path.exists(), "owner sidecar is retained");

    drop(handle);
    std::fs::remove_dir_all(fixture.data_dir).unwrap();
}

/// P0-2-03: 候補を調べた後に journal / owner sidecar が変わったら（TOCTOU）、コマンド経路は
/// 開き直しの検査で止まり、完了を通知せず、元の journal と sidecar を残し、cursor を進めない。
fn assert_tampered_recovery_fails_closed(label: &str, tamper: impl FnOnce(&ActiveJournalFixture)) {
    let fixture = active_journal_fixture(label);
    let (handle, events) = open_project_with_data_dir(&fixture.project_path, &fixture.data_dir);
    wait_for(&events, |event| {
        matches!(event, CoreEvent::AsrRecoveryCandidatesChanged { .. })
    });
    tamper(&fixture);

    let result = handle.execute(Command::RecoverAsrJournal {
        journal_id: fixture.journal_id.clone(),
    });
    if result == CommandResult::Accepted {
        let failed = loop {
            let event = events
                .recv_timeout(Duration::from_secs(15))
                .expect("tampered recovery must report a failure");
            if let CoreEvent::Notice { code, .. } = &event {
                assert_ne!(code, "asrRecoveryCompleted", "{label}: must not complete");
                if code == "asrRecoveryFailed" {
                    break event;
                }
            }
        };
        assert!(matches!(failed, CoreEvent::Notice { .. }));
    }
    let reopened = vdoc::open(&fixture.project_path).unwrap();
    assert_eq!(
        reopened
            .preserved
            .applied_event_sequence(&fixture.journal_id)
            .unwrap(),
        0,
        "{label}: the durable cursor must not advance"
    );
    assert!(fixture.journal_path.exists(), "{label}: journal retained");
    assert!(
        fixture.owner_path.exists(),
        "{label}: owner sidecar retained"
    );
    drop(handle);
    std::fs::remove_dir_all(&fixture.data_dir).unwrap();
}

#[test]
fn actor_fails_closed_when_the_journal_changes_after_the_candidate_scan() {
    assert_tampered_recovery_fails_closed("journal-corrupted", |fixture| {
        let mut bytes = std::fs::read(&fixture.journal_path).unwrap();
        let last = bytes.len() - 1;
        bytes[last] ^= 0xff;
        std::fs::write(&fixture.journal_path, bytes).unwrap();
    });
    assert_tampered_recovery_fails_closed("journal-truncated", |fixture| {
        std::fs::write(&fixture.journal_path, b"").unwrap();
    });
}

/// P0-2-03: duplicate sequence records discovered after the read-only candidate scan
/// must be rejected by the command path without advancing the durable cursor.
/// P0-2-03: a journal whose first durable record is sequence 2 must fail closed.
#[test]
fn actor_rejects_recovery_when_journal_sequence_has_a_gap() {
    let fixture = active_journal_fixture_with_options(
        "cursor-gap",
        &AsrEvent::new(EventKind::Final, "first sequence gap fixture"),
        false,
        false,
        true,
    );
    let (handle, events) = open_project_with_data_dir(&fixture.project_path, &fixture.data_dir);
    wait_for(&events, |event| {
        matches!(event, CoreEvent::AsrRecoveryCandidatesChanged { .. })
    });

    let result = handle.execute(Command::RecoverAsrJournal {
        journal_id: fixture.journal_id.clone(),
    });
    assert!(
        matches!(result, CommandResult::Rejected { .. }),
        "a journal with a missing sequence must fail closed: {result:?}"
    );

    let reopened = vdoc::open(&fixture.project_path).unwrap();
    assert_eq!(
        reopened
            .preserved
            .applied_event_sequence(&fixture.journal_id)
            .unwrap(),
        0,
        "sequence gap must not advance the durable cursor"
    );
    assert!(fixture.journal_path.exists(), "source journal is retained");
    assert!(fixture.owner_path.exists(), "owner sidecar is retained");

    drop(handle);
    std::fs::remove_dir_all(&fixture.data_dir).unwrap();
}

/// P0-2-03: a durable binding from an older semantic content epoch must not be replayed.
/// P0-2-03: a persisted cursor beyond the validated journal tail must be rejected.
#[test]
fn actor_rejects_recovery_when_applied_cursor_is_ahead_of_journal() {
    let fixture = active_journal_fixture_with_options(
        "cursor-ahead",
        &AsrEvent::new(EventKind::Final, "cursor ahead fixture"),
        false,
        true,
        false,
    );
    let (handle, events) = open_project_with_data_dir(&fixture.project_path, &fixture.data_dir);
    wait_for(&events, |event| {
        matches!(event, CoreEvent::AsrRecoveryCandidatesChanged { .. })
    });

    let result = handle.execute(Command::RecoverAsrJournal {
        journal_id: fixture.journal_id.clone(),
    });
    assert!(
        matches!(result, CommandResult::Rejected { .. }),
        "a cursor ahead of the journal tail must fail closed: {result:?}"
    );

    let reopened = vdoc::open(&fixture.project_path).unwrap();
    assert_eq!(
        reopened
            .preserved
            .applied_event_sequence(&fixture.journal_id)
            .unwrap(),
        2,
        "rejected recovery must not rewrite the ahead cursor"
    );
    assert!(fixture.journal_path.exists(), "source journal is retained");
    assert!(fixture.owner_path.exists(), "owner sidecar is retained");

    drop(handle);
    std::fs::remove_dir_all(&fixture.data_dir).unwrap();
}

/// P0-2-03: a durable binding from an older semantic content epoch must not be replayed.
#[test]
fn actor_rejects_recovery_when_content_epoch_no_longer_matches_binding() {
    let fixture = active_journal_fixture_with_event_and_stale_epoch(
        "content-epoch-mismatch",
        &AsrEvent::new(EventKind::Final, "stale epoch fixture"),
        true,
    );
    let (handle, events) = open_project_with_data_dir(&fixture.project_path, &fixture.data_dir);
    wait_for(&events, |event| {
        matches!(event, CoreEvent::AsrRecoveryCandidatesChanged { .. })
    });

    let result = handle.execute(Command::RecoverAsrJournal {
        journal_id: fixture.journal_id.clone(),
    });
    assert!(
        matches!(
            result,
            CommandResult::Rejected {
                code: contract::RejectCode::StaleRevision,
                ..
            }
        ),
        "recovery must reject a binding from an older content epoch: {result:?}"
    );

    let reopened = vdoc::open(&fixture.project_path).unwrap();
    assert_eq!(
        reopened
            .preserved
            .applied_event_sequence(&fixture.journal_id)
            .unwrap(),
        0,
        "epoch mismatch must not advance the durable cursor"
    );
    assert!(fixture.journal_path.exists(), "source journal is retained");
    assert!(fixture.owner_path.exists(), "owner sidecar is retained");

    drop(handle);
    std::fs::remove_dir_all(&fixture.data_dir).unwrap();
}

/// P0-2-03: duplicate sequence records discovered after the read-only candidate scan
/// must be rejected by the command path without advancing the durable cursor.
#[test]
fn actor_rejects_duplicate_sequence_after_candidate_scan() {
    // Empty Final payloads are intentionally omitted by the journal writer. Use a
    // non-empty durable event so the fixture contains a complete first record.
    let fixture = active_journal_fixture_with_event(
        "duplicate-sequence-command",
        &AsrEvent::new(EventKind::Final, "duplicate sequence fixture"),
    );
    let (handle, events) = open_project_with_data_dir(&fixture.project_path, &fixture.data_dir);
    wait_for(&events, |event| {
        matches!(event, CoreEvent::AsrRecoveryCandidatesChanged { .. })
    });

    let mut bytes = std::fs::read(&fixture.journal_path).unwrap();
    // The fixture contains exactly one record. Locate its magic after the file
    // preamble and duplicate the complete encoded record, without decoding the
    // private binary header layout in this integration test.
    let record_start = bytes
        .windows(4)
        .position(|window| window == b"ASRJ")
        .expect("fixture must contain one encoded journal record");
    let first_record = bytes[record_start..].to_vec();
    bytes.extend_from_slice(&first_record);
    std::fs::write(&fixture.journal_path, bytes).unwrap();

    let result = handle.execute(Command::RecoverAsrJournal {
        journal_id: fixture.journal_id.clone(),
    });
    assert!(
        matches!(result, CommandResult::Rejected { .. }),
        "duplicate sequence must fail closed: {result:?}"
    );
    let reopened = vdoc::open(&fixture.project_path).unwrap();
    assert_eq!(
        reopened
            .preserved
            .applied_event_sequence(&fixture.journal_id)
            .unwrap(),
        0,
        "duplicate sequence must not advance the durable cursor"
    );
    assert!(fixture.journal_path.exists(), "source journal is retained");
    assert!(fixture.owner_path.exists(), "owner sidecar is retained");

    drop(handle);
    std::fs::remove_dir_all(fixture.data_dir).unwrap();
}

#[test]
fn actor_fails_closed_when_the_owner_sidecar_no_longer_matches() {
    assert_tampered_recovery_fails_closed("owner-mismatch", |fixture| {
        let other = active_journal_fixture("owner-mismatch-source");
        std::fs::copy(&other.owner_path, &fixture.owner_path).unwrap();
        std::fs::remove_dir_all(&other.data_dir).unwrap();
    });
}

/// P0-2-04: 同じRecovery要求を再送しても、適用済みcursorを二重に進めず、
/// source journal / owner sidecar を勝手に削除しない。
#[test]
fn actor_recovery_retry_after_durable_completion_is_idempotently_rejected() {
    let fixture = active_journal_fixture("recovery-retry-idempotent");
    let (handle, events) = open_project_with_data_dir(&fixture.project_path, &fixture.data_dir);
    wait_for(&events, |event| {
        matches!(event, CoreEvent::AsrRecoveryCandidatesChanged { .. })
    });

    assert_eq!(
        handle.execute(Command::RecoverAsrJournal {
            journal_id: fixture.journal_id.clone(),
        }),
        CommandResult::Accepted
    );
    loop {
        let event = events
            .recv_timeout(Duration::from_secs(15))
            .expect("initial recovery did not finish");
        if let CoreEvent::Notice { code, message, .. } = event {
            assert_ne!(code, "asrRecoveryFailed", "{message}");
            if code == "asrRecoveryCompleted" {
                break;
            }
        }
    }
    wait_for(&events, |event| {
        matches!(event, CoreEvent::AsrRecoveryCandidatesChanged { .. })
    });

    let before = vdoc::open(&fixture.project_path).unwrap();
    let cursor_before = before
        .preserved
        .applied_event_sequence(&fixture.journal_id)
        .unwrap();
    assert!(cursor_before > 0);

    let retry = handle.execute(Command::RecoverAsrJournal {
        journal_id: fixture.journal_id.clone(),
    });
    assert!(
        matches!(retry, CommandResult::Rejected { .. }),
        "a completed journal must not be replayed a second time: {retry:?}"
    );

    let after = vdoc::open(&fixture.project_path).unwrap();
    assert_eq!(
        after
            .preserved
            .applied_event_sequence(&fixture.journal_id)
            .unwrap(),
        cursor_before,
        "retry must not advance the durable cursor"
    );
    assert!(
        fixture.journal_path.exists(),
        "source journal remains available"
    );
    assert!(
        fixture.owner_path.exists(),
        "owner sidecar remains available"
    );

    drop(handle);
    std::fs::remove_dir_all(fixture.data_dir).unwrap();
}
