//! 保存履歴・バックアップ・残った一時ファイル（P4-04, AT-012, AT-014, AT-015）。

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use app_core::{AudioTrack, Core, CoreHandle, EngineAvailability, FileLoader, Services};
use asr_adapter::{AsrEvent, Delivery, EventKind};
use contract::{Command, CommandResult, CoreEvent, RejectCode, TextOp, TextPos};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

const RATE: u32 = 16_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("app-core-history-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_wav(path: &Path, frames: u32) {
    let data_len = frames * 2;
    let mut bytes = Vec::new();
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&RATE.to_le_bytes());
    bytes.extend_from_slice(&(RATE * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for i in 0..frames {
        bytes.extend_from_slice(&i16::try_from(i % 1_000).unwrap().to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

fn reject_code(result: &CommandResult) -> Option<RejectCode> {
    match result {
        CommandResult::Rejected { code, .. } => Some(*code),
        CommandResult::Accepted => None,
    }
}

fn final_event(text: &str, t: (f64, f64)) -> AsrEvent {
    AsrEvent {
        t0: t.0,
        t1: t.1,
        speech_t0: t.0,
        speech_t1: t.1,
        ..AsrEvent::new(EventKind::Final, text)
    }
}

fn empty_core() -> Core {
    Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    )
}

/// 3 秒の WAV を取り込み、2 つの Final を確定した Core。
fn recognized(dir: &Path) -> Core {
    let wav = dir.join("会議.wav");
    write_wav(&wav, 3 * RATE);
    let mut core = empty_core();
    core.set_engine(EngineAvailability::Ready);
    let (result, _) = core.import_audio(AudioTrack::open(wav.to_str().unwrap()).unwrap());
    assert_eq!(result, CommandResult::Accepted);
    let (job, _, _) = core.start_recognition().unwrap();
    core.apply_delivery(Delivery::Event(final_event("こんにちは", (0.0, 1.0))));
    core.apply_delivery(Delivery::Event(final_event("さようなら", (1.0, 2.0))));
    core.finish_job(job.id, None);
    core
}

fn save_now(core: &mut Core, target: Option<&str>) -> Vec<CoreEvent> {
    let (request, _) = core.begin_save(target).unwrap();
    core.save_finished(vdoc::save(&request.target, &request.snapshot))
}

fn insert(core: &mut Core, text: &str) {
    let command = Command::CommitSegmentEdit {
        base_doc_revision: core.revision(),
        ops: vec![TextOp::Insert {
            at: TextPos {
                segment_id: contract::Id16(core.document().segments()[0].id().to_string()),
                offset: 0,
            },
            text: text.into(),
        }],
    };
    assert_eq!(core.execute(&command).0, CommandResult::Accepted);
}

fn first_text(core: &Core) -> String {
    core.document().segments()[0].text().to_owned()
}

fn restore(core: &mut Core, id: &str, discard: bool) -> CommandResult {
    match core.check_revision_restore(id, discard) {
        Ok((path, id)) => {
            core.restore_revision(id, vdoc::load_revision(&path, id).unwrap())
                .0
        }
        Err(rejected) => rejected,
    }
}

#[test]
fn 保存ごとに履歴を残し戻した版を次の保存の親にする() {
    let dir = dir("revisions");
    let mut core = recognized(&dir);
    let target = dir.join("p.vdoc");
    save_now(&mut core, Some(target.to_str().unwrap()));
    let first = core.project_state().history().revisions[0].id;
    assert_eq!(core.project_state().base_revision(), Some(first));

    insert(&mut core, "はい、");
    save_now(&mut core, None);
    let history = core.project_state().history().clone();
    assert_eq!(history.revisions.len(), 2);
    let second = history.revisions[1].id;
    assert_eq!(history.revisions[1].parent, Some(first));
    assert_eq!(
        history.revisions[1].changed,
        vec!["transcript/transcript.json"]
    );

    // 未保存の変更があれば確認なしに戻さない。無い Revision は拒否する。
    insert(&mut core, "えー、");
    assert_eq!(
        reject_code(&restore(&mut core, first.as_str(), false)),
        Some(RejectCode::UnsavedChanges)
    );
    assert_eq!(
        reject_code(&restore(&mut core, "zzzzzzzzzzzzzzzz", true)),
        Some(RejectCode::UnknownItem)
    );

    // 戻す: 新しい Revision は作らず、未保存になり、戻した版が基点になる。
    assert_eq!(
        restore(&mut core, first.as_str(), true),
        CommandResult::Accepted
    );
    assert_eq!(first_text(&core), "こんにちは");
    assert!(core.project_state().is_dirty());
    assert_eq!(core.project_state().history(), &history);
    assert_eq!(core.project_state().base_revision(), Some(first));
    let view = core.snapshot_events().into_iter().find_map(|e| match e {
        CoreEvent::ProjectChanged { project } => Some(project),
        _ => None,
    });
    let view = view.unwrap();
    assert_eq!(view.revisions.len(), 2);
    assert_eq!(view.base_revision.unwrap().0, first.as_str());

    // 戻した版から編集して保存 → 親は戻した版。
    insert(&mut core, "分岐。");
    save_now(&mut core, None);
    let history = core.project_state().history();
    assert_eq!(history.revisions.len(), 3);
    assert_eq!(history.revisions[2].parent, Some(first));
    assert_eq!(history.current, Some(history.revisions[2].id));
    assert!(history.get(second).is_some());
    let reopened = vdoc::open(&target).unwrap();
    assert_eq!(reopened.history, *history);
}

#[test]
fn 自動バックアップの時期と周期の設定() {
    let dir = dir("due");
    let mut core = recognized(&dir);
    let later = |minutes: u64| Instant::now() + Duration::from_secs(minutes * 60);
    // 置き場が無ければ作らない。
    assert!(!core.backup_due(later(31)));
    assert_eq!(
        reject_code(&core.begin_backup(true).unwrap_err()),
        Some(RejectCode::FeatureUnavailable)
    );
    core.set_backup_store(Ok(()));
    // 保存していなければ作らない。
    assert!(!core.backup_due(later(31)));
    assert_eq!(
        reject_code(&core.begin_backup(true).unwrap_err()),
        Some(RejectCode::SaveLocationRequired)
    );
    save_now(&mut core, Some(dir.join("p.vdoc").to_str().unwrap()));
    assert!(!core.backup_due(later(29)));
    assert!(core.backup_due(later(31)));
    for bad in [0, 5, 70, 15] {
        assert_eq!(
            reject_code(&core.set_backup_interval(bad).0),
            Some(RejectCode::InvalidSetting)
        );
    }
    assert_eq!(core.set_backup_interval(10).0, CommandResult::Accepted);
    assert!(core.backup_due(later(11)));
    // 作成中は重ねない。
    core.begin_backup(false).unwrap();
    assert!(!core.backup_due(later(11)));
    assert_eq!(
        reject_code(&core.begin_backup(true).unwrap_err()),
        Some(RejectCode::Locked)
    );
}

// ---- アクター経由 ----

fn wait_for(rx: &Receiver<CoreEvent>, pred: impl Fn(&CoreEvent) -> bool) -> CoreEvent {
    loop {
        let event = rx
            .recv_timeout(Duration::from_secs(10))
            .expect("イベントが届きません");
        if pred(&event) {
            return event;
        }
    }
}

fn wait_notice(rx: &Receiver<CoreEvent>, code: &str) {
    wait_for(
        rx,
        |e| matches!(e, CoreEvent::Notice { code: c, .. } if c == code),
    );
}

fn actor(data_dir: &Path) -> (CoreHandle, Receiver<CoreEvent>) {
    let handle = CoreHandle::spawn(empty_core());
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    handle.attach(
        Services {
            loader: Some(std::sync::Arc::new(FileLoader)),
            data_dir: Some(data_dir.to_path_buf()),
            ..Services::default()
        },
        EngineAvailability::Unavailable("試験".into()),
    );
    (handle, rx)
}

#[test]
fn アクターでバックアップを作り_変わらなければ作らず_検査して復元して開く() {
    let dir = dir("backup");
    let data = dir.join("data");
    let wav = dir.join("in.wav");
    write_wav(&wav, RATE);
    let (handle, rx) = actor(&data);
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::BackupsChanged { backups } if backups.available),
    );
    assert_eq!(
        handle.execute(Command::ImportAudio {
            path: wav.to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    assert_eq!(
        reject_code(&handle.execute(Command::BackupProject)),
        Some(RejectCode::SaveLocationRequired)
    );
    let target = dir.join("p.vdoc");
    assert_eq!(
        handle.execute(Command::SaveAs {
            path: target.to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    wait_notice(&rx, "saved");
    // 保存が終われば目印は残らない。
    let pending: Vec<_> = std::fs::read_dir(data.join("pending-saves"))
        .unwrap()
        .collect();
    assert!(pending.is_empty());

    // 最初の世代は、指示も周期も待たずに作る。
    let CoreEvent::BackupsChanged { backups } = wait_for(
        &rx,
        |e| matches!(e, CoreEvent::BackupsChanged { backups } if !backups.items.is_empty()),
    ) else {
        unreachable!()
    };
    assert_eq!(backups.items.len(), 1);
    assert_eq!(backups.items[0].generation, 1);
    assert_eq!(backups.items[0].source, target.display().to_string());
    assert_eq!(
        handle.execute(Command::BackupProject),
        CommandResult::Accepted
    );
    wait_notice(&rx, "backupUnchanged");

    assert_eq!(
        reject_code(&handle.execute(Command::RestoreBackup {
            backup_id: "missing".into(),
            path: None,
            discard_unsaved: None,
        })),
        Some(RejectCode::UnknownItem)
    );
    // ほかの PC が編集中の文書は置き換えない。
    let busy = dir.join("busy.vdoc");
    std::fs::copy(&target, &busy).unwrap();
    std::fs::write(
        dir.join("busy.vdoc.lock"),
        r#"{"host":"ほかの PC","user":"u","pid":1,"instance":"x","acquiredAt":""}"#,
    )
    .unwrap();
    let before = std::fs::read(&busy).unwrap();
    assert_eq!(
        reject_code(&handle.execute(Command::RestoreBackup {
            backup_id: backups.items[0].id.clone(),
            path: Some(busy.to_str().unwrap().into()),
            discard_unsaved: None,
        })),
        Some(RejectCode::Locked)
    );
    assert_eq!(std::fs::read(&busy).unwrap(), before);
    let restored = dir.join("restored.vdoc");
    assert_eq!(
        handle.execute(Command::RestoreBackup {
            backup_id: backups.items[0].id.clone(),
            path: Some(restored.to_str().unwrap().into()),
            discard_unsaved: None,
        }),
        CommandResult::Accepted
    );
    wait_for(&rx, |e| {
        matches!(e, CoreEvent::ProjectChanged { project }
            if project.path.as_deref() == restored.to_str() && !project.dirty)
    });
    wait_notice(&rx, "backupRestored");
    assert!(target.exists());
    // 同じプロジェクトなので一覧は同じ。
    vdoc::open(&restored).unwrap();
}

#[test]
fn 保存してすぐ閉じても最初のバックアップを作り終える() {
    let dir = dir("backup-exit");
    let wav = dir.join("a.wav");
    write_wav(&wav, 16_000);
    let data = dir.join("data");
    let (handle, rx) = actor(&data);
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::BackupsChanged { backups } if backups.available),
    );
    handle.execute(Command::ImportAudio {
        path: wav.to_str().unwrap().into(),
    });
    let save_as = |name: &str| {
        let path = dir.join(name).to_str().unwrap().to_owned();
        assert_eq!(
            handle.execute(Command::SaveAs { path }),
            CommandResult::Accepted
        );
    };
    let records = || {
        let mut found = Vec::new();
        for project in std::fs::read_dir(data.join("backups")).unwrap() {
            let Ok(files) = std::fs::read_dir(project.unwrap().path()) else {
                continue;
            };
            found.extend(files.map(|f| f.unwrap().file_name().into_string().unwrap()));
        }
        assert!(
            !found.iter().any(|f| f.starts_with(".backup-")),
            "{found:?}"
        );
        found
            .iter()
            .filter(|f| Path::new(f).extension().is_some_and(|e| e == "json"))
            .count()
    };
    save_as("p.vdoc");
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::BackupsChanged { backups } if !backups.items.is_empty()),
    );
    // 世代があれば、保存しただけでは作らない。指示か周期か終了のときに作る。
    save_as("q.vdoc");
    wait_notice(&rx, "saved");
    assert_eq!(records(), 1);
    assert_eq!(
        handle.execute(Command::BackupProject),
        CommandResult::Accepted
    );
    wait_notice(&rx, "backupCreated");
    // 保存の知らせを待たずに閉じる。
    save_as("r.vdoc");
    handle.shutdown();
    assert_eq!(records(), 3);
}

#[test]
fn 起動時に残った一時ファイルを見つけ_回収と削除は利用者の操作で行う() {
    let dir = dir("leftover");
    let data = dir.join("data");
    let target = dir.join("p.vdoc");
    let mut core = recognized(&dir);
    save_now(&mut core, Some(target.to_str().unwrap()));
    let good = dir.join(".vdoc-save-00000000000000aa.tmp");
    let bad = dir.join(".vdoc-save-00000000000000bb.tmp");
    std::fs::copy(&target, &good).unwrap();
    std::fs::write(&bad, b"PK\x03\x04 truncated").unwrap();
    std::fs::create_dir_all(data.join("pending-saves")).unwrap();
    let marker = data.join("pending-saves").join("0000000000000001.json");
    std::fs::write(
        &marker,
        serde_json::to_vec(&serde_json::json!({ "target": target })).unwrap(),
    )
    .unwrap();
    let original = std::fs::read(&target).unwrap();

    let (handle, rx) = actor(&data);
    let CoreEvent::LeftoversChanged { leftovers } = wait_for(
        &rx,
        |e| matches!(e, CoreEvent::LeftoversChanged { leftovers } if !leftovers.is_empty()),
    ) else {
        unreachable!()
    };
    assert_eq!(leftovers.len(), 2);
    let good_view = leftovers.iter().find(|l| l.verified).unwrap();
    let bad_view = leftovers.iter().find(|l| !l.verified).unwrap();
    assert_eq!(good_view.path, good.display().to_string());
    assert_eq!(good_view.target, target.display().to_string());
    assert!(bad_view.problem.is_some());

    assert_eq!(
        reject_code(&handle.execute(Command::RecoverLeftover {
            leftover_id: bad_view.id.clone(),
            discard_unsaved: None,
        })),
        Some(RejectCode::ProjectUnreadable)
    );
    assert!(bad.exists());
    assert_eq!(
        handle.execute(Command::RecoverLeftover {
            leftover_id: good_view.id.clone(),
            discard_unsaved: None,
        }),
        CommandResult::Accepted
    );
    let recovered = dir.join("p (復旧).vdoc");
    wait_for(&rx, |e| {
        matches!(e, CoreEvent::ProjectChanged { project }
            if project.path.as_deref() == recovered.to_str())
    });
    wait_notice(&rx, "leftoverRecovered");
    assert!(!good.exists());
    assert_eq!(
        std::fs::read(&target).unwrap(),
        original,
        "元の .vdoc は変えない"
    );

    assert_eq!(
        handle.execute(Command::DiscardLeftover {
            leftover_id: bad_view.id.clone(),
        }),
        CommandResult::Accepted
    );
    assert!(!bad.exists());
    assert_eq!(
        reject_code(&handle.execute(Command::DiscardLeftover {
            leftover_id: bad_view.id.clone(),
        })),
        Some(RejectCode::UnknownItem)
    );
    drop(handle);

    // 次の起動: 一時ファイルが無くなった目印は消える。
    let (_handle, rx) = actor(&data);
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::LeftoversChanged { leftovers } if leftovers.is_empty()),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while marker.exists() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!marker.exists());
}
