//! プロジェクト（.vdoc）の新規・開く・保存（P4, AT-011〜013, AT-017）。

use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver};
use std::time::Duration;

use app_core::{AudioTrack, Core, CoreHandle, EngineAvailability, FileLoader, Services};
use asr_adapter::{AsrEvent, Delivery, EventKind};
use contract::{Command, CommandResult, CoreEvent, Id16, RejectCode, SaveState, TextOp, TextPos};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

const RATE: u32 = 16_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("app-core-project-{}-{name}", std::process::id()));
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

fn notice(events: &[CoreEvent]) -> Option<&str> {
    events.iter().find_map(|e| match e {
        CoreEvent::Notice { code, .. } => Some(code.as_str()),
        _ => None,
    })
}

fn insert(core: &Core, text: &str) -> Command {
    Command::CommitSegmentEdit {
        base_doc_revision: core.revision(),
        ops: vec![TextOp::Insert {
            at: TextPos {
                segment_id: contract::Id16(core.document().segments()[0].id().to_string()),
                offset: 0,
            },
            text: text.into(),
        }],
    }
}

fn texts(core: &Core) -> Vec<String> {
    core.document()
        .segments()
        .iter()
        .map(|s| s.text().to_owned())
        .collect()
}

#[test]
fn 保存の場所が無ければ別名保存を求め_保存すると未保存でなくなる() {
    let dir = dir("save");
    let mut core = recognized(&dir);
    assert!(core.project_state().is_dirty());
    assert_eq!(core.status().save.state, SaveState::Dirty);
    let err = core.begin_save(None).unwrap_err();
    assert_eq!(reject_code(&err), Some(RejectCode::SaveLocationRequired));

    let target = dir.join("会議.vdoc");
    let events = save_now(&mut core, target.to_str());
    assert_eq!(notice(&events), Some("saved"));
    assert_eq!(core.status().save.state, SaveState::Saved);
    assert!(core.status().save.last_saved_at.is_some());
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::ProjectChanged { project } if project.name == "会議.vdoc" && !project.dirty)));
    // 音声は保存したファイルの中から読む。
    let source = &core.audio_source().unwrap();
    assert_eq!(source.path, target);
    assert!(source.slice.is_some());

    // 2 回目は同じファイルへ（場所は聞かない）。
    let (result, _) = core.execute(&insert(&core, "あ"));
    assert_eq!(result, CommandResult::Accepted);
    assert_eq!(core.status().save.state, SaveState::Dirty);
    assert_eq!(notice(&save_now(&mut core, None)), Some("saved"));
    assert_eq!(core.status().save.state, SaveState::Saved);
}

#[test]
fn 保存中は編集と文書の切り替えを拒否する() {
    let dir = dir("during");
    let mut core = recognized(&dir);
    let target = dir.join("p.vdoc");
    let (request, events) = core.begin_save(target.to_str()).unwrap();
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::StatusChanged { status } if status.save.state == SaveState::Saving)));
    assert_eq!(
        reject_code(&core.execute(&insert(&core, "あ")).0),
        Some(RejectCode::Saving)
    );
    assert_eq!(
        reject_code(&core.execute(&Command::Undo).0),
        Some(RejectCode::Saving)
    );
    assert_eq!(
        reject_code(&core.begin_save(None).unwrap_err()),
        Some(RejectCode::Saving)
    );
    assert_eq!(
        reject_code(&core.new_project(true).0),
        Some(RejectCode::Saving)
    );
    let events = core.save_finished(vdoc::save(&request.target, &request.snapshot));
    assert_eq!(notice(&events), Some("saved"));
    assert_eq!(
        core.execute(&insert(&core, "あ")).0,
        CommandResult::Accepted
    );
}

#[test]
fn 保存中に届いたfinalは文書へ入り次の保存で保存する() {
    let dir = dir("final");
    let wav = dir.join("in.wav");
    write_wav(&wav, 3 * RATE);
    let mut core = empty_core();
    core.set_engine(EngineAvailability::Ready);
    core.import_audio(AudioTrack::open(wav.to_str().unwrap()).unwrap());
    let (job, _, _) = core.start_recognition().unwrap();
    core.apply_delivery(Delivery::Event(final_event("一つ目", (0.0, 1.0))));

    let target = dir.join("p.vdoc");
    let (request, _) = core.begin_save(target.to_str()).unwrap();
    // 写しを作った後の Final（AT-011: 保存の境界の後なので次の世代）。
    core.apply_delivery(Delivery::Event(final_event("二つ目", (1.0, 2.0))));
    core.finish_job(job.id, None);
    assert_eq!(texts(&core), ["一つ目", "二つ目"]);

    core.save_finished(vdoc::save(&request.target, &request.snapshot));
    assert_eq!(core.status().save.state, SaveState::Dirty);
    let saved: Vec<String> = vdoc::open(&target)
        .unwrap()
        .document
        .segments()
        .iter()
        .map(|s| s.text().to_owned())
        .collect();
    assert_eq!(saved, ["一つ目"]);
    save_now(&mut core, None);
    assert_eq!(vdoc::open(&target).unwrap().document.segments().len(), 2);
    assert_eq!(core.status().save.state, SaveState::Saved);
}

#[test]
fn 開くと文書と話者と音声が戻り_未保存の変更は確認なしに捨てない() {
    let dir = dir("open");
    let mut core = recognized(&dir);
    let target = dir.join("p.vdoc");
    save_now(&mut core, target.to_str());
    let expected = texts(&core);

    let mut other = empty_core();
    let opened = vdoc::open(&target).unwrap();
    let track = AudioTrack::open_source(opened.audio.as_ref().unwrap().source(&target)).unwrap();
    let (result, events) = other.open_project(opened, Some(track), false);
    assert_eq!(result, CommandResult::Accepted);
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::ProjectChanged { project }
        if project.path.as_deref() == target.to_str() && !project.dirty))
    );
    assert_eq!(texts(&other), expected);
    assert_eq!(other.speakers().len(), core.speakers().len());
    assert_eq!(other.status().save.state, SaveState::Saved);
    assert_eq!(
        other.view().audio.as_ref().unwrap().total_samples.0,
        u64::from(3 * RATE)
    );

    // 編集すると未保存。新規・取り込みは確認なしには捨てない。
    assert_eq!(
        other.execute(&insert(&other, "あ")).0,
        CommandResult::Accepted
    );
    assert_eq!(
        reject_code(&other.new_project(false).0),
        Some(RejectCode::UnsavedChanges)
    );
    let wav = dir.join("別.wav");
    write_wav(&wav, RATE);
    assert_eq!(
        reject_code(
            &other
                .import_audio(AudioTrack::open(wav.to_str().unwrap()).unwrap())
                .0
        ),
        Some(RejectCode::UnsavedChanges)
    );
    assert_eq!(other.new_project(true).0, CommandResult::Accepted);
    assert_eq!(other.document().segments().len(), 0);
    assert!(other.project_state().path().is_none());
    assert!(!other.project_state().is_dirty());
}

#[test]
fn 開いた後に外部で更新されたら保存を止めて元のファイルを残す() {
    let dir = dir("conflict");
    let mut core = recognized(&dir);
    let target = dir.join("p.vdoc");
    save_now(&mut core, target.to_str());
    assert_eq!(
        core.execute(&insert(&core, "あ")).0,
        CommandResult::Accepted
    );
    std::thread::sleep(Duration::from_millis(20));
    let mut bytes = std::fs::read(&target).unwrap();
    bytes.push(0);
    std::fs::write(&target, &bytes).unwrap();

    let events = save_now(&mut core, None);
    assert_eq!(notice(&events), Some("saveConflict"));
    assert_eq!(core.status().save.state, SaveState::Failed);
    assert_eq!(std::fs::read(&target).unwrap(), bytes);
    // 別名でなら保存できる。
    let other = dir.join("q.vdoc");
    assert_eq!(notice(&save_now(&mut core, other.to_str())), Some("saved"));
    assert_eq!(core.status().save.state, SaveState::Saved);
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

#[test]
fn アクターで取り込み_別名保存_開き直しができ_壊れたファイルは拒否する() {
    let dir = dir("actor");
    let wav = dir.join("in.wav");
    write_wav(&wav, RATE);
    let handle = CoreHandle::spawn(empty_core());
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    handle.attach(
        Services {
            loader: Some(std::sync::Arc::new(FileLoader)),
            ..Services::default()
        },
        EngineAvailability::Unavailable("試験".into()),
    );
    assert_eq!(
        handle.execute(Command::ImportAudio {
            path: wav.to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    assert_eq!(
        reject_code(&handle.execute(Command::Save)),
        Some(RejectCode::SaveLocationRequired)
    );
    let target = dir.join("p.vdoc");
    assert_eq!(
        handle.execute(Command::SaveAs {
            path: target.to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "saved"),
    );

    let broken = dir.join("broken.vdoc");
    std::fs::write(&broken, b"PK\x03\x04 broken").unwrap();
    assert_eq!(
        reject_code(&handle.execute(Command::OpenProject {
            path: broken.to_str().unwrap().into(),
            discard_unsaved: None,
        })),
        Some(RejectCode::ProjectUnreadable)
    );
    assert_eq!(std::fs::read(&broken).unwrap(), b"PK\x03\x04 broken");
    assert_eq!(
        handle.execute(Command::OpenProject {
            path: target.to_str().unwrap().into(),
            discard_unsaved: None,
        }),
        CommandResult::Accepted
    );
    wait_for(&rx, |e| {
        matches!(e, CoreEvent::ProjectChanged { project }
        if project.path.as_deref() == target.to_str())
    });
    assert_eq!(
        handle.execute(Command::CloseProject {
            discard_unsaved: None
        }),
        CommandResult::Accepted
    );
}

/// AT-018: 共有先（.vdoc のあるフォルダー）が切れても、手元の作業状態から別の場所へ保存できる
/// （音声は開いたとき・保存した後にアプリ管理領域へ写してあり、そこから読む, 16.18.7）。
#[test]
fn 共有先が切れても手元の写しから別の場所へ保存できる() {
    let dir = dir("share");
    let wav = dir.join("会議.wav");
    write_wav(&wav, RATE);
    let data = dir.join("data");
    let handle = CoreHandle::spawn(empty_core());
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    handle.attach(
        Services {
            loader: Some(std::sync::Arc::new(FileLoader)),
            data_dir: Some(data.clone()),
            ..Services::default()
        },
        EngineAvailability::Unavailable("試験".into()),
    );
    let save_as = |path: &Path| {
        assert_eq!(
            handle.execute(Command::SaveAs {
                path: path.to_str().unwrap().into()
            }),
            CommandResult::Accepted
        );
        let event = wait_for(
            &rx,
            |e| matches!(e, CoreEvent::Notice { code, .. } if code.starts_with("save")),
        );
        assert!(
            matches!(&event, CoreEvent::Notice { code, .. } if code == "saved"),
            "{event:?}"
        );
    };
    let audio_frames = |path: &Path| vdoc::open(path).unwrap().audio.unwrap().meta.frames;

    // 1) 取り込んで共有先へ保存した後に、共有先が切れる。
    assert_eq!(
        handle.execute(Command::ImportAudio {
            path: wav.to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    let share = dir.join("share");
    std::fs::create_dir_all(&share).unwrap();
    save_as(&share.join("会議.vdoc"));
    // Windows では、裏のバックアップが .vdoc を読んでいる間はフォルダーを動かせない。
    wait_until(
        "バックアップが保存先を手放しません",
        || std::fs::rename(&share, dir.join("share-moved")).is_ok(),
    );
    std::fs::remove_file(&wav).unwrap();
    let local = dir.join("手元.vdoc");
    save_as(&local);
    assert_eq!(audio_frames(&local), u64::from(RATE));

    // 2) 共有先の .vdoc を開いた後に、共有先が切れる。
    let share2 = dir.join("share2");
    std::fs::create_dir_all(&share2).unwrap();
    std::fs::copy(&local, share2.join("会議.vdoc")).unwrap();
    assert_eq!(
        handle.execute(Command::OpenProject {
            path: share2.join("会議.vdoc").to_str().unwrap().into(),
            discard_unsaved: Some(true),
        }),
        CommandResult::Accepted
    );
    wait_until(
        "バックアップが開いた文書を手放しません",
        || std::fs::remove_dir_all(&share2).is_ok() || !share2.exists(),
    );
    let local2 = dir.join("手元2.vdoc");
    save_as(&local2);
    assert_eq!(audio_frames(&local2), u64::from(RATE));

    // 同じ音声の写しは 1 つ。
    let copies = std::fs::read_dir(data.join("cache").join("audio"))
        .unwrap()
        .flatten()
        .count();
    assert_eq!(copies, 1);
    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 動画を取り込んで保存すると、文書にも手元の写しにも音声だけが残り、保存し直しても変わらない。
#[test]
fn 動画を取り込むと文書と手元の写しに音声だけが残る() {
    let dir = dir("video");
    let video = dir.join("会議.mp4");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../audio/tests/fixtures/video.mp4");
    std::fs::copy(fixture, &video).unwrap();
    let size = std::fs::metadata(&video).unwrap().len();
    let data = dir.join("data");
    let handle = CoreHandle::spawn(empty_core());
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    handle.attach(
        Services {
            loader: Some(std::sync::Arc::new(FileLoader)),
            data_dir: Some(data.clone()),
            ..Services::default()
        },
        EngineAvailability::Unavailable("試験".into()),
    );
    let accept = |command: Command| assert_eq!(handle.execute(command), CommandResult::Accepted);
    accept(Command::ImportAudio {
        path: video.to_str().unwrap().into(),
    });
    let mut shas = Vec::new();
    for name in ["一.vdoc", "二.vdoc"] {
        let target = dir.join(name);
        accept(Command::SaveAs {
            path: target.to_str().unwrap().into(),
        });
        wait_for(
            &rx,
            |e| matches!(e, CoreEvent::Notice { code, .. } if code == "saved"),
        );
        let audio = vdoc::open(&target).unwrap().audio.unwrap();
        assert_eq!(audio.extension, "m4a");
        assert!(audio.slice.len < size);
        shas.push(audio.sha256);
        // 1 度保存すれば、元の動画が無くても続けられる。
        let _ = std::fs::remove_file(&video);
    }
    assert_eq!(shas[0], shas[1]);
    let copies: Vec<_> = std::fs::read_dir(data.join("cache").join("audio"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().into_string().unwrap())
        .collect();
    assert_eq!(copies, [format!("{}.m4a", shas[0])]);
    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 16.26.4・AT-002: 異常終了で残った録音を起動時に見つけ、最後の永続化境界まで戻して開ける。
/// 保存して .vdoc に入ったら録音ファイルを片付ける。壊れたものは消すかどうかを利用者が選ぶ。
#[test]
#[allow(clippy::too_many_lines)] // 起動・検査・復旧・保存・片付けを 1 つの流れで確かめる
fn 残った録音を起動時に見つけて復旧し_保存したら片付ける() {
    use audio::{JournalFormat, JournalWriter};
    use std::io::Write as _;

    let dir = dir("recovery");
    let data = dir.join("data");
    let recordings = data.join("recordings");
    std::fs::create_dir_all(&recordings).unwrap();
    // 1 秒を永続化した後、書きかけのブロックを残して落ちた録音。
    let journal = recordings.join("recording-1.jrn");
    let mut writer = JournalWriter::create(
        &journal,
        JournalFormat {
            sample_rate: RATE,
            channels: 1,
        },
        1_765_065_600_000,
    )
    .unwrap();
    writer.append(&vec![0.1_f32; RATE as usize]);
    writer.persist().unwrap();
    drop(writer);
    std::fs::OpenOptions::new()
        .append(true)
        .open(&journal)
        .unwrap()
        .write_all(b"BLK1 half written")
        .unwrap();
    // 録音ではないファイル。
    let broken = recordings.join("recording-2.jrn");
    std::fs::write(&broken, b"not a journal").unwrap();

    let handle = CoreHandle::spawn(empty_core());
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    handle.attach(
        Services {
            loader: Some(std::sync::Arc::new(FileLoader)),
            data_dir: Some(data.clone()),
            ..Services::default()
        },
        EngineAvailability::Unavailable("試験".into()),
    );
    let CoreEvent::RecoveriesChanged { recoveries } = wait_for(
        &rx,
        |e| matches!(e, CoreEvent::RecoveriesChanged { recoveries } if !recoveries.is_empty()),
    ) else {
        unreachable!()
    };
    assert_eq!(recoveries.len(), 2);
    let good = recoveries
        .iter()
        .find(|r| r.path.ends_with("recording-1.jrn"))
        .unwrap()
        .clone();
    assert_eq!(good.frames, u64::from(RATE));
    assert!(good.discarded_bytes > 0, "書きかけの末尾を捨てる");
    assert_eq!(good.problem, None);
    assert_eq!(good.created_at.as_deref(), Some("2025-12-07T00:00:00Z"));
    let bad = recoveries
        .iter()
        .find(|r| r.path.ends_with("recording-2.jrn"))
        .unwrap()
        .clone();
    assert!(bad.problem.is_some());

    // 壊れたものは開けない。消すのは利用者が選んだときだけ。
    assert_eq!(
        reject_code(&handle.execute(Command::ApplyRecovery {
            recovery_id: bad.id.clone(),
            discard_unsaved: None,
        })),
        Some(RejectCode::FileAccess)
    );
    assert!(broken.exists());
    assert_eq!(
        handle.execute(Command::DeleteRecovery {
            recovery_id: bad.id.clone()
        }),
        CommandResult::Accepted
    );
    assert!(!broken.exists());

    // 開くと未保存のプロジェクトになり、録音ファイルは保存まで残す。
    assert_eq!(
        handle.execute(Command::ApplyRecovery {
            recovery_id: good.id.clone(),
            discard_unsaved: None,
        }),
        CommandResult::Accepted
    );
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::ProjectChanged { project } if project.dirty),
    );
    assert!(journal.exists());
    let target = dir.join("復旧.vdoc");
    assert_eq!(
        handle.execute(Command::SaveAs {
            path: target.to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "saved"),
    );
    assert_eq!(
        vdoc::open(&target).unwrap().audio.unwrap().meta.frames,
        u64::from(RATE)
    );
    // 保存の結果の処理の後に片付ける（同じアクターの中なので、次のコマンドの応答の時点で済んでいる）。
    handle.execute(Command::GetDocumentSnapshot);
    assert!(!journal.exists(), "保存した録音ファイルは片付ける");
    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 10.2: 自動保存は既定で無効。有効にすると、保存先があり変更があるときだけ間隔ごとに保存の時期になる。
#[test]
fn 自動保存は有効にしたときだけ_保存先と変更があれば時期になる() {
    use std::time::{Duration, Instant};
    let dir = dir("autosave");
    let mut core = recognized(&dir);
    let later = |minutes: u64| Instant::now() + Duration::from_secs(minutes * 60 + 1);
    assert!(!core.autosave_due(later(600)), "既定は無効");
    assert_eq!(
        reject_code(&core.set_autosave_interval(Some(15)).0),
        Some(RejectCode::InvalidSetting)
    );
    assert_eq!(
        core.set_autosave_interval(Some(10)).0,
        CommandResult::Accepted
    );
    assert!(
        !core.autosave_due(later(10)),
        "保存先が無ければ（無題）しない"
    );

    let target = dir.join("会議.vdoc");
    save_now(&mut core, target.to_str());
    assert!(!core.autosave_due(later(10)), "変更が無ければしない");
    let (result, _) = core.execute(&insert(&core, "あ"));
    assert_eq!(result, CommandResult::Accepted);
    assert!(!core.autosave_due(Instant::now()), "間隔の前はしない");
    assert!(core.autosave_due(later(10)));
    // 保存すると起点が進む。
    save_now(&mut core, None);
    let (result, _) = core.execute(&insert(&core, "い"));
    assert_eq!(result, CommandResult::Accepted);
    assert!(!core.autosave_due(Instant::now() + Duration::from_secs(9 * 60)));
    assert_eq!(core.set_autosave_interval(None).0, CommandResult::Accepted);
    assert!(!core.autosave_due(later(600)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// 16.17.7・16.18.7: 共有 .vdoc は最初に開いた実行が編集権を持ち、ほかの PC が持つものは読み取り専用で開く。
/// 読み取り専用では編集も上書き保存もできず、別名で保存すると編集できる。
#[test]
fn ほかのpcが編集中の共有vdocは読み取り専用で開き_別名保存で編集できる() {
    let dir = dir("lock");
    let wav = dir.join("in.wav");
    write_wav(&wav, RATE);
    let handle = CoreHandle::spawn(empty_core());
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    handle.attach(
        Services {
            loader: Some(std::sync::Arc::new(FileLoader)),
            ..Services::default()
        },
        EngineAvailability::Unavailable("試験".into()),
    );
    handle.execute(Command::ImportAudio {
        path: wav.to_str().unwrap().into(),
    });
    let mine = dir.join("p.vdoc");
    assert_eq!(
        handle.execute(Command::SaveAs {
            path: mine.to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "saved"),
    );
    let my_lock = dir.join("p.vdoc.lock");
    assert!(my_lock.exists(), "保存した .vdoc の編集権を持つ");

    // ほかの PC が編集中の .vdoc。
    let shared = dir.join("shared.vdoc");
    std::fs::copy(&mine, &shared).unwrap();
    let foreign = r#"{"host":"other-pc","user":"someone","pid":1,"instance":"x","acquiredAt":"2026-01-01T00:00:00Z"}"#;
    std::fs::write(dir.join("shared.vdoc.lock"), foreign).unwrap();
    assert_eq!(
        handle.execute(Command::OpenProject {
            path: shared.to_str().unwrap().into(),
            discard_unsaved: None,
        }),
        CommandResult::Accepted
    );
    wait_for(&rx, |e| {
        matches!(e, CoreEvent::ProjectChanged { project }
            if project.read_only.as_deref().is_some_and(|r| r.contains("other-pc")))
    });
    assert!(!my_lock.exists(), "前の .vdoc の編集権は手放す");
    assert_eq!(
        reject_code(&handle.execute(Command::Save)),
        Some(RejectCode::Locked)
    );
    assert_eq!(
        reject_code(&handle.execute(Command::SetProjectKnownSpeakers { profile_ids: None })),
        Some(RejectCode::Locked)
    );
    assert_eq!(
        reject_code(&handle.execute(Command::SaveAs {
            path: shared.to_str().unwrap().into()
        })),
        Some(RejectCode::Locked)
    );
    assert_eq!(
        std::fs::read_to_string(dir.join("shared.vdoc.lock")).unwrap(),
        foreign,
        "ほかの PC のロックは消さない"
    );

    let copy = dir.join("copy.vdoc");
    assert_eq!(
        handle.execute(Command::SaveAs {
            path: copy.to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    wait_for(&rx, |e| {
        matches!(e, CoreEvent::ProjectChanged { project }
            if project.read_only.is_none() && project.path.as_deref() == copy.to_str())
    });
    assert!(dir.join("copy.vdoc.lock").exists());
    assert_eq!(
        handle.execute(Command::CloseProject {
            discard_unsaved: None
        }),
        CommandResult::Accepted
    );
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::ProjectChanged { project } if project.path.is_none()),
    );
    assert!(!dir.join("copy.vdoc.lock").exists(), "閉じたら手放す");
}

fn wait_until(what: &str, cond: impl Fn() -> bool) {
    let start = std::time::Instant::now();
    while !cond() {
        assert!(start.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn journals(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.extension().is_some_and(|e| e == "vdoc")
                        && !p
                            .file_name()
                            .is_some_and(|n| n.to_string_lossy().ends_with(".bak.vdoc"))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn journaling_handle(core: Core, data: &Path) -> (CoreHandle, Receiver<CoreEvent>) {
    let handle = CoreHandle::spawn(core);
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    handle.attach(
        Services {
            loader: Some(std::sync::Arc::new(FileLoader)),
            data_dir: Some(data.to_path_buf()),
            journal_tick: Some(Duration::from_millis(20)),
            ..Services::default()
        },
        EngineAvailability::Unavailable("試験".into()),
    );
    (handle, rx)
}

fn edit_recovery_id(rx: &Receiver<CoreEvent>) -> (String, Option<String>) {
    match wait_for(rx, |e| {
        matches!(e, CoreEvent::RecoveriesChanged { recoveries }
            if recoveries.iter().any(|r| r.kind == Some(contract::RecoveryKind::Edits)))
    }) {
        CoreEvent::RecoveriesChanged { recoveries } => {
            let r = recoveries
                .into_iter()
                .find(|r| r.kind == Some(contract::RecoveryKind::Edits))
                .unwrap();
            assert_eq!(r.problem, None);
            (r.id, r.project_path)
        }
        _ => unreachable!(),
    }
}

/// 16.26.3・16.26.4: 未保存の編集は数秒ごとに記録し、異常終了の後に戻せる。元の .vdoc が記録の
/// 基準のままならそれに重ね、変わっていれば新しいプロジェクトとして開く。保存したら記録は片付く。
#[test]
fn 未保存の編集を記録し_次の起動で戻せる() {
    let dir = dir("edit-journal");
    let data = dir.join("data");
    let recovery = data.join("recovery");
    let target = dir.join("会議.vdoc");
    let mut core = recognized(&dir);
    save_now(&mut core, target.to_str());
    let edit = insert(&core, "追記");
    let (handle, _rx) = journaling_handle(core, &data);
    assert_eq!(handle.execute(edit), CommandResult::Accepted);
    wait_until("編集を記録する", || journals(&recovery).len() == 1);
    // 異常終了の代わり（未保存のまま終えると記録は残る）。
    drop(handle);
    assert_eq!(journals(&recovery).len(), 1);

    // 次の起動: 元の .vdoc は記録の基準のまま → 重ねて戻す。
    let (handle, rx) = journaling_handle(empty_core(), &data);
    let (id, project_path) = edit_recovery_id(&rx);
    assert_eq!(project_path.as_deref(), target.to_str());
    assert_eq!(
        handle.execute(Command::ApplyRecovery {
            recovery_id: id,
            discard_unsaved: None,
        }),
        CommandResult::Accepted
    );
    wait_for(&rx, |e| {
        matches!(e, CoreEvent::DocumentSnapshot { document }
            if document.segments.first().is_some_and(|s| s.text.starts_with("追記こんにちは")))
    });
    wait_for(&rx, |e| {
        matches!(e, CoreEvent::ProjectChanged { project }
            if project.path.as_deref() == target.to_str())
    });
    assert_eq!(handle.execute(Command::Save), CommandResult::Accepted);
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "saved"),
    );
    wait_until("保存したら記録を片付ける", || {
        journals(&recovery).is_empty()
    });
    // 16.26.4: 復旧したものを保存した Revision に復旧元を残す。
    let saved = vdoc::open(&target).unwrap();
    let current = saved.history.get(saved.history.current.unwrap()).unwrap();
    assert!(
        current
            .note
            .as_deref()
            .is_some_and(|n| n.starts_with("編集の復旧") && n.contains("重ねた")),
        "{:?}",
        current.note
    );
    drop(handle);
    assert!(journals(&recovery).is_empty(), "未保存でなければ残さない");

    // もう一度編集して落ちる。その後で元の .vdoc が無くなった → 新しいプロジェクトとして開く。
    let reopened = vdoc::open(&target).unwrap();
    let mut core = empty_core();
    core.open_project(reopened, None, false);
    let edit = insert(&core, "再");
    let (handle, _rx) = journaling_handle(core, &data);
    assert_eq!(handle.execute(edit), CommandResult::Accepted);
    wait_until("編集を記録する", || journals(&recovery).len() == 1);
    drop(handle);
    std::fs::remove_file(&target).unwrap();
    let (handle, rx) = journaling_handle(empty_core(), &data);
    let (id, _) = edit_recovery_id(&rx);
    assert_eq!(
        handle.execute(Command::ApplyRecovery {
            recovery_id: id,
            discard_unsaved: None,
        }),
        CommandResult::Accepted
    );
    wait_for(&rx, |e| {
        matches!(e, CoreEvent::DocumentSnapshot { document }
            if document.segments.first().is_some_and(|s| s.text.starts_with("再追記")))
    });
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::ProjectChanged { project } if project.path.is_none() && project.dirty),
    );
    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}

fn recent(
    rx: &Receiver<CoreEvent>,
    pred: impl Fn(&[contract::RecentProjectView]) -> bool,
) -> Vec<contract::RecentProjectView> {
    match wait_for(
        rx,
        |e| matches!(e, CoreEvent::RecentProjectsChanged { projects } if pred(projects)),
    ) {
        CoreEvent::RecentProjectsChanged { projects } => projects,
        _ => unreachable!(),
    }
}

/// 最近開いたプロジェクト（APP-08）: 保存・開くで先頭に入り、アプリ管理 DB に残り、状態を調べ、外せる。
#[test]
fn 最近開いたプロジェクトを覚え_状態を調べ_外せる() {
    use contract::RecentProjectState::{Available, ReadOnly, Unavailable};
    let dir = dir("recent");
    let data = dir.join("data");
    let wav = dir.join("in.wav");
    write_wav(&wav, RATE);
    let (handle, rx) = journaling_handle(empty_core(), &data);
    handle.execute(Command::ImportAudio {
        path: wav.to_str().unwrap().into(),
    });
    let a = dir.join("a.vdoc");
    let b = dir.join("b.vdoc");
    for target in [&a, &b] {
        assert_eq!(
            handle.execute(Command::SaveAs {
                path: target.to_str().unwrap().into()
            }),
            CommandResult::Accepted
        );
        wait_for(
            &rx,
            |e| matches!(e, CoreEvent::Notice { code, .. } if code == "saved"),
        );
    }
    let list = recent(&rx, |p| p.len() == 2);
    assert_eq!(list[0].name, "b.vdoc", "新しい順");
    assert_eq!(list[1].path, a.to_str().unwrap());
    assert!(
        list.iter()
            .all(|p| p.state == Available && p.modified_at.is_some())
    );

    // 横断検索は別スレッドで探して結果を届ける（音声だけの文書なので見つからない）。
    assert_eq!(
        handle.execute(Command::SearchProjects {
            query: "議事録".into()
        }),
        CommandResult::Accepted
    );
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::ProjectSearchResults { query, results } if query == "議事録" && results.is_empty()),
    );

    // 開き直すと先頭へ（重複しない）。
    handle.execute(Command::OpenProject {
        path: a.to_str().unwrap().into(),
        discard_unsaved: None,
    });
    let list = recent(&rx, |p| p.first().is_some_and(|f| f.name == "a.vdoc"));
    assert_eq!(list.len(), 2);

    // 他の PC が編集中・消えたファイルの状態。
    std::fs::write(
        dir.join("b.vdoc.lock"),
        r#"{"host":"other-pc","user":"someone","pid":1,"instance":"x","acquiredAt":"2026-01-01T00:00:00Z"}"#,
    )
    .unwrap();
    handle.execute(Command::RefreshRecentProjects);
    let list = recent(&rx, |p| p.iter().any(|x| x.state == ReadOnly));
    assert!(
        list[1]
            .reason
            .as_deref()
            .is_some_and(|r| r.contains("other-pc"))
    );
    std::fs::remove_file(dir.join("b.vdoc.lock")).unwrap();
    std::fs::remove_file(&b).unwrap();
    handle.execute(Command::RefreshRecentProjects);
    recent(&rx, |p| {
        p.iter()
            .any(|x| x.name == "b.vdoc" && x.state == Unavailable)
    });

    // 外す（ファイルは変えない）。次の起動でも残る（アプリ管理 DB）。
    handle.execute(Command::ForgetRecentProject {
        path: b.to_str().unwrap().into(),
    });
    recent(&rx, |p| p.len() == 1);
    drop(handle);
    let (handle, rx) = journaling_handle(empty_core(), &data);
    let list = recent(&rx, |p| !p.is_empty());
    assert_eq!(list[0].path, a.to_str().unwrap());
    assert!(a.exists());
    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn rename_success_with_unconfirmed_directory_sync_updates_project_state_and_warns() {
    let dir = dir("directory-sync-warning");
    let mut core = recognized(&dir);
    let target = dir.join("warning.vdoc");
    let (request, _) = core.begin_save(target.to_str()).unwrap();
    let mut outcome = vdoc::save(&request.target, &request.snapshot).unwrap();
    outcome.durability =
        vdoc::SaveDurability::Unconfirmed("injected directory sync failure".into());

    let events = core.save_finished_with(Ok(outcome), None);
    assert_eq!(core.project_state().path(), Some(target.as_path()));
    assert_eq!(core.status().save.state, SaveState::Saved);
    assert!(target.is_file());
    assert!(events.iter().any(|event| matches!(
        event,
        CoreEvent::Notice {
            level: contract::NoticeLevel::Warning,
            code,
            message,
        } if code == "saved" && message.contains("永続化を確認できませんでした")
    )));
    let (request, _) = core.begin_save(target.to_str()).unwrap();
    let mut outcome = vdoc::save(&request.target, &request.snapshot).unwrap();
    outcome.durability =
        vdoc::SaveDurability::DirectorySyncUnavailable("Access is denied. (os error 5)".into());
    let events = core.save_finished_with(Ok(outcome), None);
    assert!(events.iter().any(|event| matches!(
        event,
        CoreEvent::Notice {
            level: contract::NoticeLevel::Info,
            code,
            message,
        } if code == "saved" && message == "保存しました。"
    )));
    core.execute(&insert(&core, "次"));
    assert_eq!(notice(&save_now(&mut core, None)), Some("saved"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn journaled_final_and_cursor_are_committed_in_the_same_vdoc_snapshot() {
    let dir = dir("journaled-apply");
    let wav = dir.join("input.wav");
    write_wav(&wav, 3 * RATE);
    let mut core = empty_core();
    core.set_engine(EngineAvailability::Ready);
    let (result, _) = core.import_audio(AudioTrack::open(wav.to_str().unwrap()).unwrap());
    assert_eq!(result, CommandResult::Accepted);
    let (job, _, _) = core.start_recognition().unwrap();

    let journal_id = "0123456789abcdef0123456789abcdef";
    let (applied, events) = core
        .apply_journaled_event(
            journal_id,
            job.generation.0,
            1,
            final_event("永続化対象", (0.0, 1.0)),
        )
        .unwrap();
    assert!(applied);
    assert!(
        events
            .iter()
            .any(|event| matches!(event, CoreEvent::FinalCommitted { .. }))
    );
    assert_eq!(core.status().save.state, SaveState::Dirty);
    assert_eq!(texts(&core), vec!["永続化対象"]);
    assert_eq!(
        core.project_state()
            .applied_event_sequence(journal_id)
            .unwrap(),
        1
    );

    // Replaying the same sequence is a no-op, even if a caller supplies different payload.
    let (duplicate, duplicate_events) = core
        .apply_journaled_event(
            journal_id,
            job.generation.0,
            1,
            final_event("二重適用禁止", (1.0, 2.0)),
        )
        .unwrap();
    assert!(!duplicate);
    assert_eq!(duplicate_events, Vec::<CoreEvent>::new());
    assert_eq!(texts(&core), vec!["永続化対象"]);

    // A sequence gap is rejected before the document can be changed.
    assert!(
        core.apply_journaled_event(
            journal_id,
            job.generation.0,
            3,
            final_event("欠番", (1.0, 2.0)),
        )
        .is_err()
    );
    assert_eq!(texts(&core), vec!["永続化対象"]);

    let target = dir.join("journaled.vdoc");
    let (request, _) = core.begin_save(target.to_str()).unwrap();
    assert_eq!(request.snapshot.document.segments().len(), 1);
    assert_eq!(
        request
            .snapshot
            .preserved
            .applied_event_sequence(journal_id)
            .unwrap(),
        1
    );

    // The real .vdoc replacement persists the document and cursor together.
    let outcome = vdoc::save(&request.target, &request.snapshot).unwrap();
    assert_eq!(outcome.project.document.segments().len(), 1);
    assert_eq!(
        outcome
            .project
            .preserved
            .applied_event_sequence(journal_id)
            .unwrap(),
        1
    );
    let reopened = vdoc::open(&target).unwrap();
    assert_eq!(reopened.document.segments().len(), 1);
    assert_eq!(
        reopened
            .preserved
            .applied_event_sequence(journal_id)
            .unwrap(),
        1
    );
}

#[test]
fn partial_event_cannot_advance_a_durable_journal_cursor() {
    let dir = dir("journaled-partial");
    let wav = dir.join("input.wav");
    write_wav(&wav, 3 * RATE);
    let mut core = empty_core();
    core.set_engine(EngineAvailability::Ready);
    let (result, _) = core.import_audio(AudioTrack::open(wav.to_str().unwrap()).unwrap());
    assert_eq!(result, CommandResult::Accepted);
    let (job, _, _) = core.start_recognition().unwrap();

    let journal_id = "0123456789abcdef0123456789abcdef";
    assert!(
        core.apply_journaled_event(
            journal_id,
            job.generation.0,
            1,
            AsrEvent::new(EventKind::Partial, "途中"),
        )
        .is_err()
    );
    assert_eq!(
        core.project_state()
            .applied_event_sequence(journal_id)
            .unwrap(),
        0
    );
    assert_eq!(core.document().segments(), []);
}

#[test]
fn journaled_event_requires_an_active_recognition_job() {
    let dir = dir("journaled-no-job");
    let wav = dir.join("input.wav");
    write_wav(&wav, 3 * RATE);
    let mut core = empty_core();
    core.set_engine(EngineAvailability::Ready);
    let (result, _) = core.import_audio(AudioTrack::open(wav.to_str().unwrap()).unwrap());
    assert_eq!(result, CommandResult::Accepted);

    let journal_id = "0123456789abcdef0123456789abcdef";
    assert!(
        core.apply_journaled_event(journal_id, 1, 1, final_event("まだ適用しない", (0.0, 1.0)),)
            .is_err()
    );
    assert_eq!(
        core.project_state()
            .applied_event_sequence(journal_id)
            .unwrap(),
        0
    );
    assert_eq!(core.document().segments(), []);
}

#[test]
fn journaled_event_rejects_stale_recognition_generation_before_mutation() {
    let dir = dir("journaled-stale-generation");
    let wav = dir.join("input.wav");
    write_wav(&wav, 3 * RATE);
    let mut core = empty_core();
    core.set_engine(EngineAvailability::Ready);
    let (result, _) = core.import_audio(AudioTrack::open(wav.to_str().unwrap()).unwrap());
    assert_eq!(result, CommandResult::Accepted);
    let (job, _, _) = core.start_recognition().unwrap();

    let journal_id = "0123456789abcdef0123456789abcdef";
    let stale_generation = job.generation.0.wrapping_add(1);
    assert!(
        core.apply_journaled_event(
            journal_id,
            stale_generation,
            1,
            final_event("古い世代の結果", (0.0, 1.0)),
        )
        .is_err()
    );
    assert_eq!(texts(&core), Vec::<String>::new());
    assert_eq!(
        core.project_state()
            .applied_event_sequence(journal_id)
            .unwrap(),
        0
    );
}

#[test]
fn journaled_event_during_inflight_snapshot_is_checkpointed_by_the_next_save() {
    let dir = dir("journaled-saving");
    let wav = dir.join("input.wav");
    write_wav(&wav, 3 * RATE);
    let mut core = empty_core();
    core.set_engine(EngineAvailability::Ready);
    let (result, _) = core.import_audio(AudioTrack::open(wav.to_str().unwrap()).unwrap());
    assert_eq!(result, CommandResult::Accepted);
    let (job, _, _) = core.start_recognition().unwrap();

    let target = dir.join("before-event.vdoc");
    let (request, _) = core.begin_save(target.to_str()).unwrap();
    let journal_id = "0123456789abcdef0123456789abcdef";
    assert!(
        core.apply_journaled_event(
            journal_id,
            job.generation.0,
            1,
            final_event("保存中に適用", (0.0, 1.0)),
        )
        .unwrap()
        .0
    );
    assert_eq!(texts(&core), vec!["保存中に適用"]);
    assert_eq!(
        core.project_state()
            .applied_event_sequence(journal_id)
            .unwrap(),
        1
    );

    // The older immutable snapshot cannot contain the event or its cursor.
    assert_eq!(request.snapshot.document.segments(), []);
    assert_eq!(
        request
            .snapshot
            .preserved
            .applied_event_sequence(journal_id)
            .unwrap(),
        0
    );
    let saved = vdoc::save(&request.target, &request.snapshot);
    core.save_finished(saved);
    assert!(core.project_state().is_dirty());

    // The next snapshot checkpoints the live document and its matching cursor together.
    let (next, _) = core.begin_save(target.to_str()).unwrap();
    assert_eq!(next.snapshot.document.segments().len(), 1);
    assert_eq!(
        next.snapshot
            .preserved
            .applied_event_sequence(journal_id)
            .unwrap(),
        1
    );
    let saved = vdoc::save(&next.target, &next.snapshot).unwrap();
    core.save_finished(Ok(saved));
    let reopened = vdoc::open(&target).unwrap();
    assert_eq!(reopened.document.segments().len(), 1);
    assert_eq!(
        reopened
            .preserved
            .applied_event_sequence(journal_id)
            .unwrap(),
        1
    );
}

#[test]
fn journaled_event_is_not_applied_to_a_read_only_project() {
    let dir = dir("journaled-read-only");
    let wav = dir.join("input.wav");
    write_wav(&wav, 3 * RATE);
    let mut core = empty_core();
    core.set_engine(EngineAvailability::Ready);
    let (result, _) = core.import_audio(AudioTrack::open(wav.to_str().unwrap()).unwrap());
    assert_eq!(result, CommandResult::Accepted);
    let (job, _, _) = core.start_recognition().unwrap();
    core.set_read_only(Some("test lock".into()));

    let journal_id = "0123456789abcdef0123456789abcdef";
    assert!(
        core.apply_journaled_event(
            journal_id,
            job.generation.0,
            1,
            final_event("読み取り専用", (0.0, 1.0)),
        )
        .is_err()
    );
    assert_eq!(
        core.project_state()
            .applied_event_sequence(journal_id)
            .unwrap(),
        0
    );
    assert_eq!(core.document().segments(), []);
}

#[test]
fn ignored_journaled_event_still_persists_cursor_and_marks_project_dirty() {
    let dir = dir("journaled-ignored-event");
    let wav = dir.join("input.wav");
    write_wav(&wav, 3 * RATE);
    let mut core = empty_core();
    core.set_engine(EngineAvailability::Ready);
    let (result, _) = core.import_audio(AudioTrack::open(wav.to_str().unwrap()).unwrap());
    assert_eq!(result, CommandResult::Accepted);
    let (job, _, _) = core.start_recognition().unwrap();

    let journal_id = "0123456789abcdef0123456789abcdef";
    let (advanced, events) = core
        .apply_journaled_event(
            journal_id,
            job.generation.0,
            1,
            AsrEvent::new(EventKind::Speaker, "speaker"),
        )
        .unwrap();
    assert!(advanced);
    assert_eq!(core.document().segments(), []);
    assert_eq!(
        core.project_state()
            .applied_event_sequence(journal_id)
            .unwrap(),
        1
    );
    assert!(core.project_state().is_dirty());
    // 取り込みで既に未保存。画面に見えるものは変わらないので、何も送らない。
    assert_eq!(core.status().save.state, SaveState::Dirty);
    assert_eq!(events, Vec::<CoreEvent>::new());

    let target = dir.join("ignored-event.vdoc");
    let (request, _) = core.begin_save(target.to_str()).unwrap();
    vdoc::save(&request.target, &request.snapshot).unwrap();
    let reopened = vdoc::open(&target).unwrap();
    assert_eq!(reopened.document.segments(), []);
    assert_eq!(
        reopened
            .preserved
            .applied_event_sequence(journal_id)
            .unwrap(),
        1
    );
}

/// W1-2: 開いたプロジェクトの音声を WAV で書き出す。WAV の原本はバイト単位で同じ。
/// 開き直した .vdoc（音声は .vdoc の中）からでも同じものを書き出せる。音声が無いときは拒否する。
#[test]
fn 音声を書き出すと原本のwavと同じで_vdocから開いても同じ() {
    let dir = dir("export-audio");
    let wav = dir.join("in.wav");
    write_wav(&wav, RATE * 2);
    let original = std::fs::read(&wav).unwrap();
    let handle = CoreHandle::spawn(empty_core());
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    handle.attach(
        Services {
            loader: Some(std::sync::Arc::new(FileLoader)),
            ..Services::default()
        },
        EngineAvailability::Unavailable("試験".into()),
    );
    let out = dir.join("書き出し.wav");
    assert_eq!(
        reject_code(&handle.execute(Command::ExportAudio {
            path: out.to_str().unwrap().into(),
            format: contract::AudioExportFormat::Wav,
        })),
        Some(RejectCode::FeatureUnavailable),
        "音声が無ければ拒否"
    );
    assert_eq!(
        handle.execute(Command::ImportAudio {
            path: wav.to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    assert_eq!(
        handle.execute(Command::ExportAudio {
            path: out.to_str().unwrap().into(),
            format: contract::AudioExportFormat::Wav,
        }),
        CommandResult::Accepted
    );
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "audioExported"),
    );
    assert_eq!(std::fs::read(&out).unwrap(), original);

    // 保存して開き直す（音声は .vdoc の中の一部から読む）。
    let target = dir.join("p.vdoc");
    assert_eq!(
        handle.execute(Command::SaveAs {
            path: target.to_str().unwrap().into()
        }),
        CommandResult::Accepted
    );
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "saved"),
    );
    assert_eq!(
        handle.execute(Command::OpenProject {
            path: target.to_str().unwrap().into(),
            discard_unsaved: None,
        }),
        CommandResult::Accepted
    );
    wait_for(&rx, |e| {
        matches!(e, CoreEvent::ProjectChanged { project }
        if project.path.as_deref() == target.to_str())
    });
    let again = dir.join("again.wav");
    assert_eq!(
        handle.execute(Command::ExportAudio {
            path: again.to_str().unwrap().into(),
            format: contract::AudioExportFormat::Wav,
        }),
        CommandResult::Accepted
    );
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "audioExported"),
    );
    assert_eq!(std::fs::read(&again).unwrap(), original);

    // 書けない場所なら失敗を知らせ、何も残さない。
    let missing = dir.join("無いフォルダ").join("x.wav");
    assert_eq!(
        handle.execute(Command::ExportAudio {
            path: missing.to_str().unwrap().into(),
            format: contract::AudioExportFormat::Wav,
        }),
        CommandResult::Accepted
    );
    wait_for(
        &rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == "audioExportFailed"),
    );
    assert!(!missing.exists());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn 変更履歴は保存して開き直すと残り_新しいプロジェクトでは空になる() {
    let dir = dir("changes");
    let mut core = recognized(&dir);
    assert_eq!(
        core.execute(&insert(&core, "え")).0,
        CommandResult::Accepted
    );
    let target = dir.join("c.vdoc");
    save_now(&mut core, target.to_str());

    let mut other = empty_core();
    let opened = vdoc::open(&target).unwrap();
    assert_eq!(opened.changes.records.len(), 1);
    let track = AudioTrack::open_source(opened.audio.as_ref().unwrap().source(&target)).unwrap();
    other.open_project(opened, Some(track), false);
    let (_, events) = other.execute(&Command::GetChangeHistory { segment_id: None });
    let Some(CoreEvent::ChangeHistory {
        records, verified, ..
    }) = events.first()
    else {
        panic!("ChangeHistory が届く");
    };
    assert!(*verified);
    assert_eq!(records.len(), 1);
    assert_eq!(
        records[0].segments[0].after.as_deref(),
        Some("えこんにちは")
    );

    assert_eq!(other.new_project(true).0, CommandResult::Accepted);
    let (_, events) = other.execute(&Command::GetChangeHistory { segment_id: None });
    assert!(matches!(
        events.first(),
        Some(CoreEvent::ChangeHistory { total: 0, .. })
    ));
}

#[test]
fn 保存したあとの本文編集で未保存の知らせが届く() {
    let dir = dir("dirty-event");
    let mut core = recognized(&dir);
    let target = dir.join("会議.vdoc");
    save_now(&mut core, target.to_str());
    assert_eq!(core.status().save.state, SaveState::Saved);
    let (result, events) = core.execute(&insert(&core, "あ"));
    assert_eq!(result, CommandResult::Accepted);
    assert_eq!(core.status().save.state, SaveState::Dirty);
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::StatusChanged { status } if status.save.state == SaveState::Dirty)));
    assert!(
        events
            .iter()
            .any(|e| matches!(e, CoreEvent::ProjectChanged { .. }))
    );
}

#[test]
fn 元に戻すで保存した内容に戻ると未保存でなくなる_履歴に残らない変更の後は戻らない() {
    let base = dir("undo-clean");
    let mut core = recognized(&base);
    let target = base.join("会議.vdoc");
    assert_eq!(notice(&save_now(&mut core, target.to_str())), Some("saved"));

    // 直す → 元に戻す: 保存済みに戻り、知らせる。
    core.execute(&insert(&core, "あ"));
    assert!(core.project_state().is_dirty());
    let (result, events) = core.execute(&Command::Undo);
    assert_eq!(result, CommandResult::Accepted);
    assert!(!core.project_state().is_dirty());
    assert_eq!(core.status().save.state, SaveState::Saved);
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::ProjectChanged { project } if !project.dirty)));

    // やり直す → 未保存。もう一度元に戻す → 保存済み。
    core.execute(&Command::Redo);
    assert!(core.project_state().is_dirty());
    core.execute(&Command::Undo);
    assert!(!core.project_state().is_dirty());

    // 保存より前まで戻す → 未保存（保存した内容と違う）。
    core.execute(&insert(&core, "い"));
    assert_eq!(notice(&save_now(&mut core, None)), Some("saved"));
    core.execute(&Command::Undo);
    assert!(core.project_state().is_dirty());
    core.execute(&Command::Redo);
    assert!(!core.project_state().is_dirty());

    // 戻した後に別の編集をしたら、同じ深さでも保存済みにはならない。
    core.execute(&Command::Undo);
    core.execute(&insert(&core, "う"));
    core.execute(&Command::Undo);
    assert!(core.project_state().is_dirty());

    // 話者の操作も履歴に残るので、元に戻せば保存済みに戻る。
    assert_eq!(notice(&save_now(&mut core, None)), Some("saved"));
    let (result, _) = core.execute(&Command::CreateSpeaker {
        name: "佐藤".into(),
    });
    assert_eq!(result, CommandResult::Accepted);
    assert!(core.project_state().is_dirty());
    core.execute(&Command::Undo);
    assert!(!core.project_state().is_dirty());

    // 履歴に残らない変更（ASR の追記）の後は、元に戻しても未保存のまま。
    let dir2 = dir("undo-clean-asr");
    let wav = dir2.join("追記.wav");
    write_wav(&wav, 3 * RATE);
    let mut core = empty_core();
    core.set_engine(EngineAvailability::Ready);
    core.import_audio(AudioTrack::open(wav.to_str().unwrap()).unwrap());
    let (job, _, _) = core.start_recognition().unwrap();
    core.apply_delivery(Delivery::Event(final_event("こんにちは", (0.0, 1.0))));
    let target = dir2.join("追記.vdoc");
    assert_eq!(notice(&save_now(&mut core, target.to_str())), Some("saved"));
    core.execute(&insert(&core, "あ"));
    core.apply_delivery(Delivery::Event(final_event("またね", (1.0, 2.0))));
    core.finish_job(job.id, None);
    core.execute(&Command::Undo);
    assert!(core.project_state().is_dirty());
}

fn project_metadata(events: &[CoreEvent]) -> Option<contract::ProjectMetadataView> {
    events.iter().find_map(|e| match e {
        CoreEvent::ProjectChanged { project } => Some(project.metadata.clone()),
        _ => None,
    })
}

#[test]
fn メタ情報は整えて保存し_開き直すと戻り_不正な値は拒否する() {
    let dir = dir("metadata");
    let mut core = recognized(&dir);
    let target = dir.join("m.vdoc");
    save_now(&mut core, target.to_str());
    assert!(!core.project_state().is_dirty());

    let input = contract::ProjectMetadataView {
        title: Some("  定例会議  ".into()),
        description: Some("議題\r\n予算\n".into()),
        author: Some("山田".into()),
        recorded_at: Some("2026-12-01T10:00".into()),
        recorded_end_at: Some("2026-12-01T11:00".into()),
        location: Some(" ".into()),
        participants: vec!["山田".into(), " ".into(), "佐藤".into()],
        tags: vec!["会議".into()],
        custom: vec![
            contract::MetadataFieldView {
                key: "案件番号".into(),
                value: "A-1".into(),
            },
            contract::MetadataFieldView::default(),
        ],
    };
    let (result, events) = core.execute(&Command::SetProjectMetadata {
        metadata: input.clone(),
    });
    assert_eq!(result, CommandResult::Accepted);
    let view = project_metadata(&events).expect("ProjectChanged が届く");
    assert_eq!(view.title.as_deref(), Some("定例会議"));
    assert_eq!(view.description.as_deref(), Some("議題\n予算"));
    assert_eq!(view.location, None);
    assert_eq!(view.participants, ["山田", "佐藤"]);
    assert_eq!(view.custom.len(), 1);
    assert!(core.project_state().is_dirty());
    // 同じ内容をもう一度送っても何も届かない。
    let (_, events) = core.execute(&Command::SetProjectMetadata { metadata: input });
    assert_eq!(events.len(), 0);

    let mut bad = view.clone();
    bad.custom.push(bad.custom[0].clone());
    let (result, _) = core.execute(&Command::SetProjectMetadata { metadata: bad });
    assert_eq!(reject_code(&result), Some(RejectCode::InvalidSetting));

    save_now(&mut core, None);
    let opened = vdoc::open(&target).unwrap();
    assert_eq!(opened.meta.title.as_deref(), Some("定例会議"));
    assert_eq!(opened.metadata.author.as_deref(), Some("山田"));
    let ended = opened.metadata.recorded_end_at.as_deref();
    assert_eq!(ended, Some("2026-12-01T11:00"));
    let track = AudioTrack::open_source(opened.audio.as_ref().unwrap().source(&target)).unwrap();
    let mut other = empty_core();
    let (_, events) = other.open_project(opened, Some(track), false);
    let reopened = events
        .iter()
        .find_map(|e| match e {
            CoreEvent::ProjectChanged { project } => Some(project.clone()),
            _ => None,
        })
        .unwrap();
    assert_eq!(reopened.metadata, view);
    assert!(reopened.info.updated_at.is_some());
    assert!(reopened.info.created_by.starts_with("desktop-asr"));
}

/// R-11: 置き換え前の失敗（保存先のフォルダーが無い）は保存失敗として種類付きで伝わり、
/// 「元のファイルは変更していない」と言える。置き換え後の未確認（上の試験）・確認済みと混同しない。
#[test]
fn failure_before_replace_is_a_typed_save_failure_that_leaves_the_target_untouched() {
    let dir = dir("before-replace-failure");
    let mut core = recognized(&dir);
    let target = dir.join("missing-folder").join("x.vdoc");
    let (request, _) = core.begin_save(target.to_str()).unwrap();
    let error = vdoc::save(&request.target, &request.snapshot).unwrap_err();
    assert_eq!(error.kind, vdoc::VdocErrorKind::Io);
    assert_eq!(
        error.storage,
        Some(vdoc::storage_error::StorageProblem::Missing)
    );
    let events = core.save_finished_with(Err(error), None);
    assert_eq!(core.status().save.state, SaveState::Failed);
    assert!(!target.exists());
    assert!(events.iter().any(|event| matches!(
        event,
        CoreEvent::Notice { code, message, .. }
            if code == "saveFailedMissing" && message.contains("元のファイルは変更していません")
    )));
    // R-14: 理由は状態と同じ更新に載り、次の保存を始めると消える。
    let failure = core
        .status()
        .save
        .failure
        .clone()
        .expect("失敗の理由が状態に載る");
    assert_eq!(failure.code, "saveFailedMissing");
    let retry = dir.join("retry.vdoc");
    let (_request, _) = core.begin_save(retry.to_str()).unwrap();
    assert_eq!(core.status().save.state, SaveState::Saving);
    assert!(core.status().save.failure.is_none());
    let _ = std::fs::remove_dir_all(&dir);
}

/// 最後に届いた保存状態が「未保存」（UI は最後の `StatusChanged`・`ProjectChanged` を表示する）。
fn assert_shows_unsaved(events: &[CoreEvent]) {
    let state = events.iter().rev().find_map(|e| match e {
        CoreEvent::StatusChanged { status } => Some(status.save.state),
        _ => None,
    });
    assert_eq!(state, Some(SaveState::Dirty));
    let dirty = events.iter().rev().find_map(|e| match e {
        CoreEvent::ProjectChanged { project } => Some(project.dirty),
        _ => None,
    });
    assert_eq!(dirty, Some(true));
}

/// 再認識は結果をロックの解除の後に反映するので、解除の時の「保存済み」のままにしない。
#[test]
fn re_recognition_of_a_saved_project_shows_unsaved() {
    let dir = dir("rerecognition-unsaved");
    let mut core = recognized(&dir);
    save_now(&mut core, dir.join("p.vdoc").to_str());
    let chunk = Id16(core.document().chunks()[0].id.to_string());
    let (job, _, _) = core.request_rerecognition(&[chunk]).unwrap();
    core.apply_delivery(Delivery::Event(final_event("こんばんは", (0.0, 1.0))));
    let events = core.finish_job(job.id, None);
    assert_eq!(texts(&core)[0], "こんばんは");
    assert_shows_unsaved(&events);
}

/// 保存の後に届いた確定の結果も、届いた時に「未保存」を知らせる。
#[test]
fn a_final_after_saving_shows_unsaved() {
    let dir = dir("final-unsaved");
    let wav = dir.join("a.wav");
    write_wav(&wav, 2 * RATE);
    let mut core = empty_core();
    core.set_engine(EngineAvailability::Ready);
    core.import_audio(AudioTrack::open(wav.to_str().unwrap()).unwrap());
    core.start_recognition().unwrap();
    core.apply_delivery(Delivery::Event(final_event("一つ目", (0.0, 1.0))));
    save_now(&mut core, dir.join("p.vdoc").to_str());
    let events = core.apply_delivery(Delivery::Event(final_event("二つ目", (1.0, 2.0))));
    assert_shows_unsaved(&events);
}

/// 記録つきの反映は、画面に見える状態が変わったとき（保存済み→未保存）だけ、1 度だけ知らせる。
#[test]
fn journaled_events_notify_the_shown_state_once_when_it_changes() {
    let dir = dir("journaled-notify");
    let wav = dir.join("a.wav");
    write_wav(&wav, 3 * RATE);
    let mut core = empty_core();
    core.set_engine(EngineAvailability::Ready);
    core.import_audio(AudioTrack::open(wav.to_str().unwrap()).unwrap());
    let (job, _, _) = core.start_recognition().unwrap();
    save_now(&mut core, dir.join("p.vdoc").to_str());

    let journal_id = "0123456789abcdef0123456789abcdef";
    let mut apply = |sequence, event| {
        core.apply_journaled_event(journal_id, job.generation.0, sequence, event)
            .unwrap()
            .1
    };
    let first = apply(1, AsrEvent::new(EventKind::Speaker, "speaker"));
    assert_shows_unsaved(&first);
    assert_eq!(first.len(), 2, "{first:?}");
    assert_eq!(
        apply(2, AsrEvent::new(EventKind::Metrics, "")),
        Vec::<CoreEvent>::new()
    );
    let last = apply(3, final_event("一つ目", (0.0, 1.0)));
    assert!(!last.iter().any(|event| matches!(
        event,
        CoreEvent::StatusChanged { .. } | CoreEvent::ProjectChanged { .. }
    )));
}

/// 位置・範囲を受け取る操作は、極端な値でも異常終了せず、断るか収める。届いた知らせは画面へ渡せる。
#[test]
#[allow(clippy::too_many_lines)] // 操作の種類の一覧
fn 位置の指定が極端でも異常終了しない() {
    use contract::{
        AssignSpeakerTarget, ChunkEdge, Id16, LoopMode, PlaybackMode, SamplePos, SampleSpan,
        TextSpan,
    };
    let dir = dir("extreme-commands");
    let mut core = recognized(&dir);
    let target = dir.join("元.vdoc");
    save_now(&mut core, target.to_str());
    let (mut accepted, mut refused) = (0, 0);
    for value in [
        0,
        1,
        47_999,
        48_000,
        u64::from(u32::MAX),
        (1 << 53) - 1,
        u64::MAX,
    ] {
        let position = SamplePos(value);
        let offset = u32::try_from(value).unwrap_or(u32::MAX);
        for step in 0.. {
            let opened = vdoc::open(&target).unwrap();
            let track = AudioTrack::open(dir.join("会議.wav").to_str().unwrap()).unwrap();
            let mut core = empty_core();
            core.set_engine(EngineAvailability::Ready);
            let _ = core.open_project(opened, Some(track), true);
            let segment = |n: usize| Id16(core.document().segments()[n].id().to_string());
            let base_doc_revision = core.revision();
            let segment_id = segment(1);
            let chunk_id = Id16(core.document().chunks()[0].id.to_string());
            let at = TextPos {
                segment_id: segment_id.clone(),
                offset,
            };
            let from = TextPos {
                segment_id: segment(0),
                offset: 1,
            };
            let command = match step {
                0 => Command::Seek { position },
                1 => Command::SetLoopPoints {
                    a: Some(SamplePos(1)),
                    b: Some(position),
                },
                2 => Command::SetLoopPoints {
                    a: Some(position),
                    b: Some(SamplePos(u64::MAX)),
                },
                3 => Command::PlayFromText {
                    at,
                    loop_mode: LoopMode::Segment,
                },
                4 => Command::LocateText { at },
                5 => Command::ReRecognizeRange {
                    from: SamplePos(0),
                    to: position,
                },
                6 => Command::ReRecognizeRange {
                    from: position,
                    to: SamplePos(u64::MAX),
                },
                7 => Command::TrimAudio {
                    keep: Some(SampleSpan {
                        start: SamplePos(0),
                        end: position,
                    }),
                },
                8 => Command::TrimAudio {
                    keep: Some(SampleSpan {
                        start: position,
                        end: SamplePos(u64::MAX),
                    }),
                },
                9 | 10 => Command::MoveChunkBoundary {
                    base_doc_revision,
                    chunk_id,
                    edge: if step == 9 {
                        ChunkEdge::Start
                    } else {
                        ChunkEdge::End
                    },
                    to: position,
                },
                11 => Command::MoveSegmentBoundary {
                    base_doc_revision,
                    segment_id: segment(0),
                    to: position,
                },
                12 => Command::SplitSegment {
                    base_doc_revision,
                    at,
                },
                13 => Command::BreakParagraph {
                    base_doc_revision,
                    at,
                    speakers: None,
                },
                14 => Command::ExtractChunk {
                    base_doc_revision,
                    from,
                    to: at,
                },
                15 => Command::ReRecognizeSelection {
                    base_doc_revision,
                    from,
                    to: at,
                },
                16 => Command::AssignSpeaker {
                    base_doc_revision,
                    target: AssignSpeakerTarget::SpanAt { at },
                    speaker_id: None,
                },
                17 => Command::CommitSegmentEdit {
                    base_doc_revision,
                    ops: vec![TextOp::Insert {
                        at,
                        text: "字".into(),
                    }],
                },
                18 => Command::CommitSegmentEdit {
                    base_doc_revision,
                    ops: vec![TextOp::Replace {
                        range: TextSpan {
                            start: from,
                            end: at,
                        },
                        text: "字".into(),
                    }],
                },
                19 => Command::CommitSegmentEdit {
                    base_doc_revision,
                    ops: vec![TextOp::Paragraphs {
                        segment_id,
                        starts: vec![offset],
                    }],
                },
                20 => Command::CommitSegmentEdit {
                    base_doc_revision: value,
                    ops: Vec::new(),
                },
                _ => break,
            };
            let (result, mut events) = core.execute(&command);
            if result == CommandResult::Accepted {
                accepted += 1;
            } else {
                refused += 1;
            }
            // 続けて鳴らしても、位置の計算はあふれない。
            events.extend(
                core.execute(&Command::SetPlaybackMode {
                    mode: PlaybackMode::Playing,
                })
                .1,
            );
            for event in &events {
                serde_json::to_string(event)
                    .unwrap_or_else(|e| panic!("{command:?}: 画面へ渡せない: {e}"));
            }
        }
    }
    assert!(accepted > 20 && refused > 50, "{accepted}・{refused}");
    let _ = std::fs::remove_dir_all(dir);
}

/// `RenameProject`: 開いたままファイル名を変え、未保存の変更・編集ロック・音声・最近の一覧がついてくる。
#[test]
fn 開いている文書のファイル名を変えて続けて保存できる() {
    let dir = dir("rename");
    let wav = dir.join("in.wav");
    write_wav(&wav, RATE);
    let handle = CoreHandle::spawn(empty_core());
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    // 手元の写しは作らない（音声を .vdoc の中から直接読む）。
    handle.attach(
        Services {
            loader: Some(std::sync::Arc::new(FileLoader)),
            ..Services::default()
        },
        EngineAvailability::Unavailable("試験".into()),
    );
    let rename = |name: &str| handle.execute(Command::RenameProject { name: name.into() });
    let named = |name: &str| {
        wait_for(
            &rx,
            |e| matches!(e, CoreEvent::ProjectChanged { project } if project.name == name),
        )
    };
    let save = |command: Command| {
        assert_eq!(handle.execute(command), CommandResult::Accepted);
        let event = wait_for(
            &rx,
            |e| matches!(e, CoreEvent::Notice { code, .. } if code.starts_with("save")),
        );
        assert!(
            matches!(&event, CoreEvent::Notice { code, .. } if code == "saved"),
            "{event:?}"
        );
    };
    handle.execute(Command::ImportAudio {
        path: wav.to_str().unwrap().into(),
    });
    // 保存の前は、名前だけが変わる。
    assert_eq!(rename("下書き"), CommandResult::Accepted);
    named("下書き.vdoc");
    assert!(!dir.join("下書き.vdoc").exists());

    let old = dir.join("会議.vdoc");
    save(Command::SaveAs {
        path: old.to_str().unwrap().into(),
    });
    let lock = |path: &Path| path.with_extension("vdoc.lock").exists();
    assert!(lock(&old));
    // 未保存の変更があるまま変える。
    handle.execute(Command::CreateSpeaker {
        name: "佐藤".into(),
    });
    let taken = dir.join("既にある.vdoc");
    std::fs::write(&taken, b"other").unwrap();
    assert_eq!(
        reject_code(&rename("既にある")),
        Some(RejectCode::FileAccess)
    );
    assert_eq!(
        reject_code(&rename("a/b")),
        Some(RejectCode::InvalidSetting)
    );
    assert_eq!(std::fs::read(&taken).unwrap(), b"other");
    assert!(old.exists() && lock(&old) && !lock(&taken));

    assert_eq!(rename("定例会議"), CommandResult::Accepted);
    let new = dir.join("定例会議.vdoc");
    let CoreEvent::ProjectChanged { project } = named("定例会議.vdoc") else {
        unreachable!()
    };
    assert!(project.dirty, "未保存の変更はそのまま");
    assert!(new.exists() && lock(&new));
    assert!(!old.exists() && !lock(&old));

    // 上書き保存は新しい名前へ。外部での更新とは見なさない。
    save(Command::Save);
    let saved = vdoc::open(&new).unwrap();
    assert_eq!(saved.speakers.len(), 1);
    assert_eq!(saved.audio.unwrap().meta.frames, u64::from(RATE));
    assert!(!old.exists());
    drop(handle);
    assert!(!lock(&new), "終わったらロックを手放す");
    let _ = std::fs::remove_dir_all(&dir);
}
