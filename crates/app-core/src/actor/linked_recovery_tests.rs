//! 録音の途中で落ちた後、同じ録音の音声と文字を 1 つの文書として戻す。

use std::path::{Path, PathBuf};
use std::sync::{Arc, mpsc};
use std::time::Duration;

use contract::{Command, CommandResult, CoreEvent, RecoveryKind, RecoveryView};

use super::{CoreHandle, Services};
use crate::core::{Core, SpeakerEntry};
use crate::edit_journal::{self as journal, EditJournalMeta};
use crate::recognition::EngineAvailability;

const RATE: u32 = 16_000;
/// 2025-12-07T00:00:00Z
const STARTED_MS: u64 = 1_765_065_600_000;
const DURING: &str = "2025-12-07T00:00:01Z";
const WAIT: Duration = Duration::from_secs(10);

/// 控えの情報を、録音ファイルの場所を見て変える。
type Change = fn(&mut EditJournalMeta, &Path);

struct Left {
    root: PathBuf,
    data: PathBuf,
    recording: PathBuf,
    edits: PathBuf,
    /// 文字の終わり（サンプル）。
    text_end: u64,
}

impl Drop for Left {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn write_recording(path: &Path, frames: u64) {
    let format = audio::JournalFormat {
        sample_rate: RATE,
        channels: 1,
    };
    let mut writer = audio::JournalWriter::create(path, format, STARTED_MS).unwrap();
    writer.append(&vec![0.1; usize::try_from(frames).unwrap()]);
    writer.persist().unwrap();
}

fn write_edits(path: &Path, change: impl FnOnce(&mut EditJournalMeta)) {
    let document = domain::testing::standard();
    let mut speakers: Vec<SpeakerEntry> = Vec::new();
    for id in document
        .segments()
        .iter()
        .flat_map(|s| s.speaker_spans())
        .filter_map(|span| span.speaker)
    {
        if speakers.iter().all(|s| s.id != id) {
            speakers.push(SpeakerEntry {
                id,
                name: "話者".into(),
                role: None,
            });
        }
    }
    let mut core = Core::new(document, speakers, Box::new(domain::RandomIdSource));
    let mut job = core.begin_edit_journal();
    // 別の実行が録音中に残した記録に見せる。
    job.meta.pid = None;
    job.meta.saved_at = DURING.into();
    change(&mut job.meta);
    journal::write(path, &job).unwrap();
}

/// 落ちた録音の残り: 音声は文字の終わりより `extra` サンプル長い（負なら短い）。
fn left(label: &str, extra: i64, change: impl FnOnce(&mut EditJournalMeta, &Path)) -> Left {
    let root = std::env::temp_dir().join(format!("linked-{label}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let data = root.join("data");
    std::fs::create_dir_all(data.join("recordings")).unwrap();
    let recording = data.join("recordings/recording-1.jrn");
    let edits = data.join("recovery/run-project.vdoc");
    write_edits(&edits, |meta| change(meta, &recording));
    let text_end = journal::scan(&data.join("recovery"), "never-skip")[0]
        .timeline
        .text_end;
    assert!(text_end > 0);
    write_recording(&recording, text_end.checked_add_signed(extra).unwrap());
    Left {
        root,
        data,
        recording,
        edits,
        text_end,
    }
}

struct App {
    handle: CoreHandle,
    events: mpsc::Receiver<CoreEvent>,
}

impl App {
    fn start(data: &Path) -> Self {
        let handle = CoreHandle::spawn(Core::new(
            domain::TranscriptDocument::empty(domain::SampleRate::new(RATE).unwrap()),
            Vec::new(),
            Box::new(domain::RandomIdSource),
        ));
        let (tx, events) = mpsc::channel();
        handle.subscribe(Box::new(move |event| tx.send(event.clone()).is_ok()));
        handle.attach(
            Services {
                loader: Some(Arc::new(crate::FileLoader)),
                data_dir: Some(data.to_path_buf()),
                ..Services::default()
            },
            EngineAvailability::Ready,
        );
        Self { handle, events }
    }

    fn wait<T>(&self, what: &str, mut pick: impl FnMut(CoreEvent) -> Option<T>) -> T {
        loop {
            let event = self
                .events
                .recv_timeout(WAIT)
                .unwrap_or_else(|_| panic!("{what} が届きません"));
            if let Some(found) = pick(event) {
                return found;
            }
        }
    }

    /// 録音と編集の検査は別々のスレッドなので、両方が届いた一覧まで待つ。
    fn recoveries(&self, ok: impl Fn(&[RecoveryView]) -> bool) -> Vec<RecoveryView> {
        self.wait("復旧の一覧", |event| match event {
            CoreEvent::RecoveriesChanged { recoveries } if ok(&recoveries) => Some(recoveries),
            _ => None,
        })
    }

    fn linked(&self) -> RecoveryView {
        let list = self.recoveries(|list| {
            list.iter()
                .any(|r| r.kind == Some(RecoveryKind::RecordingWithEdits))
        });
        assert_eq!(list.len(), 1, "1 件にまとまる: {list:?}");
        list.into_iter().next().unwrap()
    }

    fn run(&self, command: Command) -> CommandResult {
        self.handle.execute(command)
    }
}

fn separate(app: &App) {
    let list = app.recoveries(|list| list.len() == 2);
    let kinds: Vec<_> = list.iter().map(|r| r.kind).collect();
    assert_eq!(
        kinds,
        [Some(RecoveryKind::Recording), Some(RecoveryKind::Edits)]
    );
}

fn apply(id: &str) -> Command {
    Command::ApplyRecovery {
        recovery_id: id.into(),
        discard_unsaved: None,
    }
}

#[test]
fn a_crashed_recording_reopens_as_one_document_and_keeps_its_files_until_saved() {
    let left = left("one", 32_000, |meta, path| {
        meta.recording = Some(path.into());
    });
    let app = App::start(&left.data);
    let item = app.linked();
    assert_eq!(item.frames, left.text_end + 32_000);
    assert_eq!(item.created_at.as_deref(), Some("2025-12-07T00:00:00Z"));

    assert_eq!(app.run(apply(&item.id)), CommandResult::Accepted);
    let document = app.wait("音声と文字のある文書", |event| match event {
        CoreEvent::DocumentSnapshot { document } if !document.segments.is_empty() => Some(document),
        _ => None,
    });
    // 時刻はずれず、文字の後の音声もそのまま残る。
    let original = domain::testing::standard();
    let starts = |d: &contract::DocumentView| {
        d.segments
            .iter()
            .map(|s| (s.start.0, s.end.0))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        starts(&document),
        original
            .segments()
            .iter()
            .map(|s| (s.range().start().0, s.range().end().0))
            .collect::<Vec<_>>()
    );
    assert_eq!(
        document.audio.unwrap().total_samples.0,
        left.text_end + 32_000
    );
    app.recoveries(<[RecoveryView]>::is_empty);
    assert!(
        left.recording.exists() && left.edits.exists(),
        "保存前は残す"
    );

    let target = left.root.join("戻した.vdoc");
    assert_eq!(
        app.run(Command::SaveAs {
            path: target.to_string_lossy().into_owned()
        }),
        CommandResult::Accepted
    );
    app.wait("保存", |event| {
        matches!(&event, CoreEvent::Notice { code, .. } if code == "saved").then_some(())
    });
    app.handle.shutdown();
    let saved = vdoc::open(&target).unwrap();
    assert_eq!(saved.audio.unwrap().meta.frames, left.text_end + 32_000);
    assert_eq!(saved.document.segments().len(), original.segments().len());
    let note = saved
        .history
        .get(saved.history.current.unwrap())
        .unwrap()
        .note
        .clone()
        .unwrap();
    assert!(
        note.contains("編集の復旧") && note.contains("録音の復旧"),
        "{note}"
    );
    assert!(
        !left.recording.exists() && !left.edits.exists(),
        "保存の後に片付ける"
    );
}

#[test]
fn an_old_journal_is_linked_by_the_time_it_was_written() {
    let old = left("old", 32_000, |_, _| {});
    let json = std::fs::read_to_string(journal::meta_path(&old.edits)).unwrap();
    assert!(!json.contains("recording"), "項目の無い記録");
    let app = App::start(&old.data);
    app.linked();
    app.handle.shutdown();
    // 開いただけでは消えない。次の起動でも 1 件のまま。
    App::start(&old.data).linked();
}

#[test]
fn unrelated_or_misaligned_leftovers_stay_separate() {
    let cases: [(&str, i64, Change); 4] = [
        ("other-recording", 32_000, |meta, path| {
            meta.recording = Some(path.with_file_name("recording-2.jrn"));
        }),
        ("before", 32_000, |meta, _| {
            meta.saved_at = "2025-12-06T23:59:59Z".into();
        }),
        ("after", 32_000, |meta, _| {
            meta.saved_at = "2025-12-07T01:00:00Z".into();
        }),
        // 文字が音声より長い: 時刻が音声の外へ出るので組にしない。
        ("short-audio", -1, |meta, path| {
            meta.recording = Some(path.into());
        }),
    ];
    for (label, extra, change) in cases {
        let left = left(label, extra, change);
        separate(&App::start(&left.data));
        assert!(left.recording.exists() && left.edits.exists(), "{label}");
    }
}

#[test]
fn the_newest_journal_of_a_recording_is_linked_and_the_older_one_is_kept() {
    let left = left("newest", 32_000, |meta, path| {
        meta.recording = Some(path.into());
    });
    // 復旧して保存しないまま、もう一度落ちた（音声は録音ファイルから読んでいた）。
    write_edits(&left.data.join("recovery/again-project.vdoc"), |meta| {
        meta.saved_at = "2025-12-08T00:00:00Z".into();
        meta.audio = Some(journal::JournalAudio {
            path: left.recording.clone(),
            slice: None,
            extension: None,
            frames: left.text_end + 32_000,
        });
    });
    let app = App::start(&left.data);
    let list = app.recoveries(|list| {
        list.len() == 2
            && list
                .iter()
                .any(|r| r.kind == Some(RecoveryKind::RecordingWithEdits))
    });
    let older = list
        .iter()
        .find(|r| r.kind == Some(RecoveryKind::Edits))
        .expect("古い方も残す");
    assert_eq!(older.created_at.as_deref(), Some(DURING));
}

#[test]
fn later_and_delete_act_on_both_files() {
    let left = left("delete", 32_000, |meta, path| {
        meta.recording = Some(path.into());
    });
    let app = App::start(&left.data);
    let id = app.linked().id;
    assert_eq!(
        app.run(Command::DiscardRecoveryLater { recovery_id: id }),
        CommandResult::Accepted
    );
    app.recoveries(<[RecoveryView]>::is_empty);
    assert!(left.recording.exists() && left.edits.exists());
    app.handle.shutdown();

    let app = App::start(&left.data);
    let id = app.linked().id;
    assert_eq!(
        app.run(Command::DeleteRecovery { recovery_id: id }),
        CommandResult::Accepted
    );
    assert!(!left.recording.exists() && !left.edits.exists());
}

#[test]
fn audio_that_cannot_be_opened_falls_back_to_two_items() {
    let left = left("unreadable", 32_000, |meta, path| {
        meta.recording = Some(path.into());
    });
    let app = App::start(&left.data);
    let id = app.linked().id;
    let kept = left.root.join("kept.jrn");
    std::fs::rename(&left.recording, &kept).unwrap();
    assert!(matches!(
        app.run(apply(&id)),
        CommandResult::Rejected { .. }
    ));
    separate(&app);
    // 文字だけなら、今までどおり戻せる。
    assert_eq!(app.run(apply(&id)), CommandResult::Accepted);
    assert!(kept.exists() && left.edits.exists());
}
