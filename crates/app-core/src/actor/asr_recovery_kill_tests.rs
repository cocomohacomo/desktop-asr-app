//! P0-01〜P0-04（ASR journal 経路）: `RecoverAsrJournal` の境界保存・最終保存・保存の書き込みの
//! 各点で子プロセスを OS に強制終了させ、新しいプロセスで同じ journal から復旧し直せること、
//! source journal と owner sidecar が残ること、復旧を繰り返しても二重適用しないことを確かめる。

use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use asr_adapter::{AsrEvent, DurableEventJournal, EventKind, JournalOwner};
use contract::{Command, CommandResult, CoreEvent};
use vdoc::{
    JournalRecoveryBinding, JournalRecoveryBindingInput, RecoveryLifecycle, RecoveryReplayPolicy,
};

use super::{CoreHandle, Services};
use crate::core::Core;
use crate::recognition::EngineAvailability;

const TEST: &str =
    "actor::asr_recovery_kill_tests::killed_asr_recovery_restarts_from_the_retained_journal";
const WAIT: Duration = Duration::from_secs(15);
const POINTS: [&str; 3] = [
    "actor.recovery.boundary_save",
    "project.save_write",
    "actor.recovery.final_save",
];

fn empty_core() -> Core {
    Core::new(
        domain::TranscriptDocument::empty(domain::SampleRate::new(16_000).unwrap()),
        Vec::new(),
        Box::new(domain::testing::SequentialIdSource::default()),
    )
}

struct Paths {
    project: PathBuf,
    journal: PathBuf,
    owner: PathBuf,
}

fn paths(work: &Path) -> Paths {
    let journal = work.join("asr").join("events").join("owned.journal");
    Paths {
        project: work.join("project.vdoc"),
        owner: std::fs::read_to_string(work.join("owner-path"))
            .map_or_else(|_| journal.clone(), PathBuf::from),
        journal,
    }
}

/// 16 kHz・モノラルの WAV（認識結果を置く音声の時間軸）。
fn write_wav(path: &Path, frames: u32) {
    let rate: u32 = 16_000;
    let data_len = frames * 2;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&rate.to_le_bytes());
    bytes.extend_from_slice(&(rate * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        bytes.extend_from_slice(&i16::try_from(i % 1_000).unwrap().to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

/// 実データ相当の確定イベント（本文・時刻・話者を持つ）。
fn recognized_final() -> AsrEvent {
    let mut event = AsrEvent::new(EventKind::Final, "こんにちは世界");
    event.seq = 1;
    event.t0 = 0.5;
    event.t1 = 1.5;
    event.speech_t0 = 0.5;
    event.speech_t1 = 1.5;
    event.speaker = Some("spk1".into());
    event.speaker_name = Some("Speaker 1".into());
    event
}

/// 復旧の結果として比べる内容（本文・時刻・話者・話者一覧）。
fn content(project: &Path) -> String {
    let opened = vdoc::open(project).unwrap();
    format!("{:?}\n{:?}", opened.document.segments(), opened.speakers)
}

/// 親: Active の binding を持つ保存済みプロジェクトと、所有された ASR journal を作る。
fn fixture(work: &Path) -> String {
    std::fs::create_dir_all(work.join("asr").join("events")).unwrap();
    let p = paths(work);
    let mut core = empty_core();
    let wav = work.join("audio.wav");
    write_wav(&wav, 32_000);
    let track = crate::recognition::AudioTrack::open_source(audio::AudioSource {
        path: wav,
        slice: None,
        extension: Some("wav".into()),
    })
    .unwrap();
    core.set_audio(Some(track));
    let created = core.execute(&Command::CreateSpeaker {
        name: "Speaker 1".into(),
    });
    assert_eq!(created.0, CommandResult::Accepted);
    let epoch = core.project_state().content_epoch().unwrap().unwrap();
    let project_id = core.project_state().project_id().to_string();
    let (job_id, generation) = ("job0000000000001", 7);
    let owner = JournalOwner::new(project_id.clone(), job_id, generation).unwrap();
    let mut journal = DurableEventJournal::open_owned(&p.journal, &owner).unwrap();
    journal.append(generation, &recognized_final()).unwrap();
    let journal_id = journal.journal_id().unwrap().to_owned();
    let session_id = journal.session_id().unwrap().to_owned();
    std::fs::write(
        work.join("owner-path"),
        journal.owner_path().to_string_lossy().as_bytes(),
    )
    .unwrap();
    drop(journal);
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
    let (request, _) = core.begin_save(p.project.to_str()).unwrap();
    let outcome = vdoc::save(&request.target, &request.snapshot).unwrap();
    core.save_finished_with_id(request.save_id, Ok(outcome), None)
        .unwrap();
    journal_id
}

/// 子: プロジェクトを開いて復旧を始める。`expect_done` なら完了を待って確かめる。
fn recover(work: &Path, expect_done: bool) {
    let p = paths(work);
    let journal_id = std::fs::read_to_string(work.join("journal-id")).unwrap();
    let handle = CoreHandle::spawn(empty_core());
    let (tx, events) = mpsc::channel();
    handle.subscribe(Box::new(move |event| tx.send(event.clone()).is_ok()));
    handle.attach(
        Services {
            data_dir: Some(work.to_path_buf()),
            ..Services::default()
        },
        EngineAvailability::Unavailable("kill matrix".into()),
    );
    let opened = handle.execute(Command::OpenProject {
        path: p.project.to_string_lossy().into_owned(),
        discard_unsaved: Some(true),
    });
    assert_eq!(
        opened,
        CommandResult::Accepted,
        "古いロックを取り戻して開く"
    );
    let wait = |pick: &dyn Fn(&CoreEvent) -> bool| {
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let event = events.recv_timeout(left).expect("event");
            if pick(&event) {
                return event;
            }
        }
    };
    wait(&|e| matches!(e, CoreEvent::AsrRecoveryCandidatesChanged { .. }));
    let started = handle.execute(Command::RecoverAsrJournal {
        journal_id: journal_id.clone(),
    });
    if !expect_done {
        // 故障注入点で止まり、親に強制終了される。
        assert_eq!(started, CommandResult::Accepted);
        let deadline = Instant::now() + Duration::from_secs(60);
        while Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("親が強制終了しない");
    }
    assert_eq!(started, CommandResult::Accepted);
    let notice = wait(&|e| {
        matches!(e, CoreEvent::Notice { code, .. }
            if code == "asrRecoveryCompleted" || code == "asrRecoveryFailed")
    });
    assert!(
        matches!(&notice, CoreEvent::Notice { code, .. } if code == "asrRecoveryCompleted"),
        "{notice:?}"
    );
    let cursor = durable_cursor(&p.project, &journal_id);
    let recovered = content(&p.project);
    assert!(
        recovered.contains("こんにちは世界"),
        "認識結果の本文が戻る: {recovered}"
    );
    assert_eq!(
        recovered.matches("こんにちは世界").count(),
        1,
        "二重に適用しない"
    );

    // もう一度復旧しても二重適用しない（拒否されるか、何も進めない）。
    let again = handle.execute(Command::RecoverAsrJournal {
        journal_id: journal_id.clone(),
    });
    if again == CommandResult::Accepted {
        wait(&|e| {
            matches!(e, CoreEvent::Notice { code, .. }
                if code == "asrRecoveryCompleted" || code == "asrRecoveryFailed")
        });
    }
    assert_eq!(durable_cursor(&p.project, &journal_id), cursor);
    assert_eq!(
        content(&p.project),
        recovered,
        "本文・時刻・話者が変わらない"
    );
    assert!(p.journal.exists() && p.owner.exists(), "source は残す");
    handle.shutdown();
}

fn durable_cursor(project: &Path, journal_id: &str) -> (RecoveryLifecycle, u64, Option<u64>) {
    let opened = vdoc::open(project).unwrap();
    let binding = opened
        .preserved
        .journal_recovery_bindings()
        .unwrap()
        .into_iter()
        .find(|b| b.journal_id == journal_id)
        .unwrap();
    (
        binding.lifecycle,
        opened.preserved.applied_event_sequence(journal_id).unwrap(),
        binding.terminal_sequence,
    )
}

#[test]
fn killed_asr_recovery_restarts_from_the_retained_journal() {
    if let Some((scenario, work)) = crate::child_process::scenario() {
        match scenario.as_str() {
            "kill" => recover(&work, false),
            "recover" => recover(&work, true),
            other => panic!("unknown child scenario: {other}"),
        }
        return;
    }
    for point in POINTS {
        let work = std::env::temp_dir().join(format!(
            "app-core-asr-kill-{}-{}",
            point.replace('.', "-"),
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).unwrap();
        let journal_id = fixture(&work);
        std::fs::write(work.join("journal-id"), &journal_id).unwrap();
        let p = paths(&work);
        let journal_bytes = std::fs::read(&p.journal).unwrap();

        let mut child = crate::child_process::spawn(TEST, "kill", &work, Some(point));
        assert!(child.wait_reached(), "{point}: 止まる点に来ない");
        child.kill();
        assert_eq!(
            std::fs::read(&p.journal).unwrap(),
            journal_bytes,
            "{point}: source journal は変わらない"
        );
        assert!(p.owner.exists(), "{point}: owner sidecar は残る");
        let (_, applied, _) = durable_cursor(&p.project, &journal_id);
        assert!(applied <= 1, "{point}: cursor は journal を越えない");

        crate::child_process::spawn(TEST, "recover", &work, None).wait_success();
        let (lifecycle, applied, terminal) = durable_cursor(&p.project, &journal_id);
        assert_eq!(lifecycle, RecoveryLifecycle::Interrupted, "{point}");
        assert_eq!(Some(applied), terminal, "{point}: 最後まで適用");
        assert!(!crate::lock::lock_path(&p.project).exists(), "{point}");
        let _ = std::fs::remove_dir_all(&work);
    }
}
