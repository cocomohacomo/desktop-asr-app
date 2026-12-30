//! 音声の前後の切り取り（`TrimAudio`）: 保存するまで元に戻せ、保存で音声と本文を廃棄する。

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use app_core::{AudioTrack, Core, CoreHandle, EngineAvailability, FileLoader, Services};
use asr_adapter::{AsrEvent, Delivery, EventKind};
use contract::{
    Command, CommandResult, CoreEvent, PlaybackMode, RejectCode, SamplePos, SampleSpan,
};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

const RATE: u32 = 16_000;
const SECOND: u64 = 16_000;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("app-core-trim-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// `i` フレーム目の値が分かる 16 bit の WAV。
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

fn empty_core() -> Core {
    Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    )
}

/// 6 秒の音声に「はじめ」[0,2)・「なかほど」[2,4)・「おわり」[4,6) を確定した Core。
fn recognized(dir: &Path) -> Core {
    let wav = dir.join("会議.wav");
    write_wav(&wav, 6 * RATE);
    let mut core = empty_core();
    core.set_engine(EngineAvailability::Ready);
    core.import_audio(AudioTrack::open(wav.to_str().unwrap()).unwrap());
    let (job, _, _) = core.start_recognition().unwrap();
    for (text, t0) in [("はじめ", 0.0), ("なかほど", 2.0), ("おわり", 4.0)] {
        core.apply_delivery(Delivery::Event(AsrEvent {
            t0,
            t1: t0 + 2.0,
            speech_t0: t0,
            speech_t1: t0 + 2.0,
            ..AsrEvent::new(EventKind::Final, text)
        }));
    }
    core.finish_job(job.id, None);
    core
}

fn trim(start: u64, end: u64) -> Command {
    Command::TrimAudio {
        keep: Some(SampleSpan {
            start: SamplePos(start),
            end: SamplePos(end),
        }),
    }
}

fn accept(core: &mut Core, command: &Command) -> Vec<CoreEvent> {
    let (result, events) = core.execute(command);
    assert_eq!(result, CommandResult::Accepted);
    events
}

fn code(result: &CommandResult) -> Option<RejectCode> {
    match result {
        CommandResult::Rejected { code, .. } => Some(*code),
        CommandResult::Accepted => None,
    }
}

fn save_now(core: &mut Core, target: Option<&str>) -> Vec<CoreEvent> {
    let (request, _) = core.begin_save(target).unwrap();
    core.save_finished(vdoc::save(&request.target, &request.snapshot))
}

fn texts(document: &TranscriptDocument) -> Vec<(String, u64)> {
    let segments = document.segments().iter();
    segments
        .map(|s| (s.text().to_owned(), s.range().start().0))
        .collect()
}

#[test]
fn 保存するまでは本文も音声も変えず元に戻せる() {
    let dir = dir("undo");
    let mut core = recognized(&dir);
    let target = dir.join("会議.vdoc");
    save_now(&mut core, target.to_str());
    let before = texts(core.document());

    let events = accept(&mut core, &trim(2 * SECOND, 4 * SECOND));
    // 差分では切り取りが伝わらないので、文書全体を送る。
    let shown = events.iter().find_map(|e| match e {
        CoreEvent::DocumentSnapshot { document } => document.trim.clone(),
        _ => None,
    });
    let shown = shown.expect("切り取りを知らせる");
    let discarded: Vec<_> = shown.discarded.iter().map(|d| (d.start, d.end)).collect();
    assert_eq!(discarded, [(0, 3), (0, 3)], "「はじめ」と「おわり」の全体");
    assert_eq!(texts(core.document()), before);
    assert!(core.project_state().is_dirty());

    // 鳴らすのは残す範囲だけ。
    core.set_loop(contract::LoopMode::Off);
    let (_, _, actions) = core.set_playback_mode(PlaybackMode::Playing);
    let span = actions.iter().find_map(|a| match a {
        app_core::PlaybackAction::Play { range, .. } => Some((range.start, range.end)),
        _ => None,
    });
    assert_eq!(span, Some((2 * SECOND, 4 * SECOND)));

    // 戻せない保存を、利用者の知らないうちに行わない。
    core.set_autosave_interval(Some(10));
    let later = Instant::now() + Duration::from_secs(3_600);
    assert!(!core.autosave_due(later));

    accept(&mut core, &Command::Undo);
    assert_eq!(core.view().trim, None);
    assert!(!core.project_state().is_dirty(), "保存した内容に戻った");
    accept(&mut core, &Command::Redo);
    assert!(core.view().trim.is_some());
    accept(&mut core, &Command::TrimAudio { keep: None });
    assert_eq!(core.view().trim, None);

    // 短すぎる・音声が無い・範囲の全部。
    let (result, _) = core.execute(&trim(0, 10));
    assert_eq!(code(&result), Some(RejectCode::NoValidTime));
    accept(&mut core, &trim(0, 6 * SECOND));
    assert_eq!(core.view().trim, None);
    let (result, _) = empty_core().execute(&trim(0, SECOND));
    assert_eq!(code(&result), Some(RejectCode::FeatureUnavailable));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn 保存すると音声と本文を廃棄し時刻を数え直す() {
    let dir = dir("save");
    let mut core = recognized(&dir);
    let target = dir.join("会議.vdoc");
    let metadata = contract::ProjectMetadataView {
        title: None,
        description: None,
        author: None,
        recorded_at: Some("2026-12-30T10:00:00".into()),
        recorded_end_at: Some("2026-12-30T10:10:00".into()),
        location: None,
        participants: Vec::new(),
        tags: Vec::new(),
        custom: Vec::new(),
    };
    accept(&mut core, &Command::SetProjectMetadata { metadata });
    save_now(&mut core, target.to_str());
    accept(&mut core, &trim(2 * SECOND, 5 * SECOND));

    // 保存に失敗したら、切り取りも本文もそのまま。
    let (request, _) = core.begin_save(None).unwrap();
    core.save_finished(Err(vdoc::VdocError::new(
        vdoc::VdocErrorKind::Io,
        "容量不足".to_owned(),
    )));
    assert_eq!(texts(core.document()).len(), 3);
    assert!(core.view().trim.is_some());
    drop(request);

    let events = save_now(&mut core, None);
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::Notice { code, message, .. } if code == "saved" && message.contains("廃棄"))));
    // 6 秒の「おわり」は時刻の無い文字だけなので、一部でも残れば残す。
    let expected = [
        ("なかほど".to_owned(), 0),
        ("おわり".to_owned(), 2 * SECOND),
    ];
    assert_eq!(texts(core.document()), expected);
    assert_eq!(core.view().trim, None);
    let audio = core.view().audio.clone().unwrap();
    assert_eq!(audio.total_samples, SamplePos(3 * SECOND));
    assert!(!core.project_state().is_dirty());
    let (result, _) = core.execute(&Command::Undo);
    assert!(code(&result).is_some(), "切り取る前には戻らない");

    let saved = vdoc::open(&target).unwrap();
    assert_eq!(texts(&saved.document), expected);
    // 頭の 2 秒を切り取ったので、録音開始時刻も 2 秒遅らせる。
    let started = Some("2026-12-30T10:00:02");
    assert_eq!(saved.metadata.recorded_at.as_deref(), started);
    // 後ろの 1 秒も切り取ったので、終了時刻は 1 秒早める。
    let ended = saved.metadata.recorded_end_at.as_deref();
    assert_eq!(ended, Some("2026-12-30T10:09:59"));
    assert!(events.iter().any(|e| matches!(e,
        CoreEvent::ProjectChanged { project } if project.metadata.recorded_at.as_deref() == started)));
    let entry = saved.audio.as_ref().unwrap();
    assert_eq!(entry.meta.frames, 3 * SECOND);
    let mut reader = audio::open_source(&entry.source(&target)).unwrap();
    let mut first = Vec::new();
    reader.read_at(0, 2, &mut first).unwrap();
    #[allow(clippy::cast_precision_loss)]
    let at = |i: u64| (i % 1_000) as f32 / 32_768.0;
    assert_eq!(first, [at(2 * SECOND), at(2 * SECOND + 1)]);
    // 前の版の文書は切り取る前の音声の時刻なので、保存履歴には残さない。
    assert_eq!(saved.history.revisions.len(), 1);

    // 次の保存は、ふだんの保存。
    accept(
        &mut core,
        &Command::CreateSpeaker {
            name: "話者9".into(),
        },
    );
    save_now(&mut core, None);
    let again = vdoc::open(&target).unwrap();
    assert_eq!(again.audio.unwrap().sha256, entry.sha256);
    assert_eq!(again.history.revisions.len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn 切り取りを保存するまで音声全体の文字起こしを始めない() {
    let dir = dir("recognition");
    let wav = dir.join("会議.wav");
    write_wav(&wav, 6 * RATE);
    let mut core = empty_core();
    core.set_engine(EngineAvailability::Ready);
    core.import_audio(AudioTrack::open(wav.to_str().unwrap()).unwrap());
    accept(&mut core, &trim(SECOND, 5 * SECOND));
    let result = core.start_recognition().unwrap_err();
    assert_eq!(code(&result), Some(RejectCode::UnsavedChanges));

    save_now(&mut core, dir.join("会議.vdoc").to_str());
    core.start_recognition().unwrap();
    // 認識している間は切り取れない。
    let (result, _) = core.execute(&trim(SECOND, 2 * SECOND));
    assert_eq!(code(&result), Some(RejectCode::Locked));
    assert!(wav.exists(), "取り込んだ元のファイルは消さない");
    let _ = std::fs::remove_dir_all(&dir);
}

fn start(core: Core, data: &Path) -> (CoreHandle, Receiver<CoreEvent>) {
    let handle = CoreHandle::spawn(core);
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    handle.attach(
        Services {
            loader: Some(Arc::new(FileLoader)),
            data_dir: Some(data.to_path_buf()),
            journal_tick: Some(Duration::from_millis(20)),
            ..Services::default()
        },
        EngineAvailability::Unavailable("試験".into()),
    );
    (handle, rx)
}

fn wait_for(rx: &Receiver<CoreEvent>, pred: impl Fn(&CoreEvent) -> bool) -> CoreEvent {
    loop {
        let event = rx.recv_timeout(Duration::from_secs(10)).unwrap();
        if pred(&event) {
            return event;
        }
    }
}

fn wait_until(what: &str, cond: impl Fn() -> bool) {
    let start = Instant::now();
    while !cond() {
        assert!(start.elapsed() < Duration::from_secs(10), "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// `dir` の下にある、拡張子 `extension` のファイルの名前。
fn files(dir: &Path, extension: &str) -> Vec<String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.is_dir() {
            found.extend(files(&path, extension));
        } else if path.extension().is_some_and(|e| e == extension) {
            found.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    found.sort();
    found
}

#[test]
fn 切り取る前の音声はアプリの控えからも消し別名で保存したときは残す() {
    let dir = dir("copies");
    let data = dir.join("data");
    let mut core = recognized(&dir);
    let target = dir.join("会議.vdoc");
    save_now(&mut core, target.to_str());
    let opened = vdoc::open(&target).unwrap();
    let old = opened.audio.as_ref().unwrap().sha256.clone();
    let (handle, rx) = start(empty_core(), &data);
    let run = |command: Command| assert_eq!(handle.execute(command), CommandResult::Accepted);
    let saved = |path: Option<&Path>| {
        run(path.map_or(Command::Save, |path| Command::SaveAs {
            path: path.to_str().unwrap().into(),
        }));
        wait_for(
            &rx,
            |e| matches!(e, CoreEvent::Notice { code, .. } if code == "saved"),
        );
    };
    let open = |path: &Path| {
        run(Command::OpenProject {
            path: path.to_str().unwrap().into(),
            discard_unsaved: None,
        });
    };
    let backups = data.join("backups");
    let cache = data.join("cache").join("audio");
    let has = |place: &Path, extension: &str| {
        files(place, extension)
            .iter()
            .any(|name| name.starts_with(&old))
    };

    open(&target);
    wait_until("最初のバックアップ", || {
        files(&backups, "json").len() == 1
    });
    assert!(has(&backups, "audio") && has(&cache, "wav"));

    // 別名で保存: 元の .vdoc が残るので、その控えも残す。
    run(trim(2 * SECOND, 4 * SECOND));
    let copy = dir.join("短い会議.vdoc");
    saved(Some(&copy));
    assert!(has(&backups, "audio") && has(&cache, "wav"));
    assert_eq!(vdoc::open(&target).unwrap().audio.unwrap().sha256, old);

    // 上書き保存: 切り取る前の音声は、どの控えにも残さない。
    open(&target);
    run(trim(2 * SECOND, 4 * SECOND));
    saved(None);
    wait_until("切り取った後のバックアップ", || {
        !has(&backups, "audio") && !files(&backups, "json").is_empty()
    });
    wait_until("手元の写し", || !has(&cache, "wav"));
    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn 切り取りは異常終了の後も続けられる() {
    let dir = dir("recovery");
    let data = dir.join("data");
    let mut core = recognized(&dir);
    let target = dir.join("会議.vdoc");
    save_now(&mut core, target.to_str());
    let (handle, _rx) = start(core, &data);
    let result = handle.execute(trim(2 * SECOND, 4 * SECOND));
    assert_eq!(result, CommandResult::Accepted);
    let recovery = data.join("recovery");
    wait_until("記録する", || files(&recovery, "json").len() == 1);
    drop(handle);

    let (handle, rx) = start(empty_core(), &data);
    let found = wait_for(
        &rx,
        |e| matches!(e, CoreEvent::RecoveriesChanged { recoveries } if !recoveries.is_empty()),
    );
    let CoreEvent::RecoveriesChanged { recoveries } = found else {
        unreachable!()
    };
    let result = handle.execute(Command::ApplyRecovery {
        recovery_id: recoveries[0].id.clone(),
        discard_unsaved: None,
    });
    assert_eq!(result, CommandResult::Accepted);
    let keep = SampleSpan {
        start: SamplePos(2 * SECOND),
        end: SamplePos(4 * SECOND),
    };
    wait_for(&rx, |e| {
        matches!(e, CoreEvent::DocumentSnapshot { document }
            if document.trim.as_ref().is_some_and(|t| t.keep == keep) && document.segments.len() == 3)
    });
    drop(handle);
    let _ = std::fs::remove_dir_all(&dir);
}
