//! バッチ文字起こし（P8, ADR-0006, AT-019〜AT-021）。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use app_core::{
    Core, CoreHandle, EngineAvailability, EngineConfig, EngineFactory, FileLoader, Recognizer,
    Services,
};
use asr_adapter::{AsrError, AsrEvent, Delivery, EngineInfo, EventKind};
use batch::{JobDb, JobState};
#[cfg(unix)]
use contract::BatchThrottle;
use contract::{
    BatchJobState, BatchView, Command, CommandResult, CoreEvent, NoticeLevel, RejectCode,
};
use domain::testing::SequentialIdSource;
use domain::{SampleRate, TranscriptDocument};

const RATE: u32 = 16_000;
/// この長さ（秒）の入力は認識に失敗させる。
const FAILING_SECONDS: u32 = 2;

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("app-core-batch-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 16 kHz mono 16 bit の WAV（`seed` で中身を変える）。
fn write_wav(path: &Path, seconds: u32, seed: u16) {
    let frames = seconds * RATE;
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
        let v = u16::try_from(i % 1_000).unwrap().wrapping_add(seed);
        bytes.extend_from_slice(&v.to_le_bytes());
    }
    std::fs::write(path, bytes).unwrap();
}

/// 44.1 kHz モノラルの MP3（中身は無音）。約 1.3 秒の所の 3 フレームが壊れている。
fn write_damaged_mp3(path: &Path) {
    let mut good = vec![0u8; 144_000 * 128 / 44_100];
    good[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0xC0]);
    let mut damaged = good.clone();
    damaged[6..21].fill(0xFF);
    let bytes = [good.repeat(50), damaged.repeat(3), good.repeat(200)].concat();
    std::fs::write(path, bytes).unwrap();
}

/// 偽の認識器: 供給した量を数え、確定で 1 つの Final を出す。
struct FakeRecognizer {
    sink: Mutex<Box<dyn FnMut(Delivery) + Send>>,
    fed: AtomicU64,
    /// 遅れ（秒, f64 のビット）。
    backlog: Arc<AtomicU64>,
    /// 画面の認識の確定を止めておく。
    hold: Arc<Mutex<Option<Receiver<()>>>>,
    during: Arc<Mutex<Option<Hook>>>,
    live: bool,
}

type Hook = Box<dyn FnOnce() + Send>;

impl Recognizer for FakeRecognizer {
    fn new_session(&self) -> Result<(), String> {
        self.fed.store(0, Ordering::Release);
        Ok(())
    }
    fn feed(&self, samples: Vec<f32>) -> Result<(), String> {
        self.fed.fetch_add(samples.len() as u64, Ordering::AcqRel);
        Ok(())
    }
    fn finish(&self) -> Result<(), String> {
        if self.live {
            if let Some(hold) = self.hold.lock().unwrap().as_ref() {
                let _ = hold.recv_timeout(Duration::from_secs(20));
            }
            return Ok(());
        }
        if let Some(hook) = self.during.lock().unwrap().take() {
            hook();
        }
        let fed = self.fed.load(Ordering::Acquire);
        if fed == u64::from(FAILING_SECONDS * RATE) {
            return Err("認識に失敗しました（試験）".into());
        }
        let event = AsrEvent {
            t0: 0.0,
            t1: 1.0,
            speech_t0: 0.0,
            speech_t1: 1.0,
            ..AsrEvent::new(EventKind::Final, "バッチの本文")
        };
        (self.sink.lock().unwrap())(Delivery::Event(event));
        Ok(())
    }
    fn cancel(&self) -> Result<(), String> {
        Ok(())
    }
    fn backlog_sec(&self) -> Option<f64> {
        Some(f64::from_bits(self.backlog.load(Ordering::Acquire)))
    }
}

/// 偽のエンジン生成: 最初に作るのが画面のエンジン、以後はバッチの Job のエンジン。
#[derive(Default)]
struct Factory {
    created: Mutex<Vec<Arc<FakeRecognizer>>>,
    backlog: Arc<AtomicU64>,
    hold: Arc<Mutex<Option<Receiver<()>>>>,
    /// バッチの認識の終わりぎわに、1 度だけ行うこと。
    during: Arc<Mutex<Option<Hook>>>,
}

impl EngineFactory for Factory {
    fn english_unavailable(&self) -> Option<String> {
        None
    }
    fn create(
        &self,
        _: &EngineConfig,
        mut sink: Box<dyn FnMut(Delivery) + Send>,
    ) -> Result<Arc<dyn Recognizer>, String> {
        sink(Delivery::Ready(EngineInfo {
            create_time: Duration::ZERO,
            init_warnings: Vec::new(),
            effective_options: serde_json::Value::Null,
        }));
        let mut created = self.created.lock().unwrap();
        let recognizer = Arc::new(FakeRecognizer {
            sink: Mutex::new(sink),
            fed: AtomicU64::new(0),
            backlog: Arc::clone(&self.backlog),
            hold: Arc::clone(&self.hold),
            during: Arc::clone(&self.during),
            live: created.is_empty(),
        });
        created.push(Arc::clone(&recognizer));
        Ok(recognizer)
    }
}

struct App {
    handle: CoreHandle,
    events: Receiver<CoreEvent>,
    factory: Arc<Factory>,
}

fn start(data: &Path, factory: Arc<Factory>) -> App {
    let core = Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    let handle = CoreHandle::spawn(core);
    let (tx, events) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    handle.attach(
        Services {
            engines: Some(factory.clone()),
            loader: Some(Arc::new(FileLoader)),
            data_dir: Some(data.to_path_buf()),
            ..Services::default()
        },
        EngineAvailability::Preparing,
    );
    App {
        handle,
        events,
        factory,
    }
}

fn wait_for(rx: &Receiver<CoreEvent>, pred: impl Fn(&CoreEvent) -> bool) -> CoreEvent {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let event = rx.recv_timeout(left).expect("イベントが届きません");
        if pred(&event) {
            return event;
        }
    }
}

fn wait_batch(rx: &Receiver<CoreEvent>, pred: impl Fn(&BatchView) -> bool) -> BatchView {
    let CoreEvent::BatchChanged { batch } = wait_for(
        rx,
        |e| matches!(e, CoreEvent::BatchChanged { batch } if pred(batch)),
    ) else {
        unreachable!()
    };
    batch
}

fn notice(rx: &Receiver<CoreEvent>, wanted: &str) -> (NoticeLevel, String) {
    let CoreEvent::Notice { level, message, .. } = wait_for(
        rx,
        |e| matches!(e, CoreEvent::Notice { code, .. } if code == wanted),
    ) else {
        unreachable!()
    };
    (level, message)
}

fn reject_code(result: &CommandResult) -> Option<RejectCode> {
    match result {
        CommandResult::Rejected { code, .. } => Some(*code),
        CommandResult::Accepted => None,
    }
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn enqueue(app: &App, inputs: &[&Path], out: &Path) -> CommandResult {
    app.handle.execute(Command::EnqueueBatch {
        paths: inputs.iter().map(|p| path_text(p)).collect(),
        output_dir: path_text(out),
    })
}

fn states(view: &BatchView) -> Vec<BatchJobState> {
    view.jobs.iter().map(|j| j.state).collect()
}

fn text_of(path: &Path) -> String {
    let opened = vdoc::open(path).unwrap();
    opened
        .document
        .segments()
        .iter()
        .map(|s| s.text())
        .collect()
}

#[test]
fn ファイルごとに_vdoc_を作り_既存のファイルを上書きしない() {
    let root = dir("complete");
    let (inputs, out) = (root.join("in"), root.join("out"));
    std::fs::create_dir_all(&inputs).unwrap();
    std::fs::create_dir_all(&out).unwrap();
    let a = inputs.join("会議A.wav");
    let b = inputs.join("会議B.wav");
    write_wav(&a, 3, 0);
    write_wav(&b, 4, 1);
    std::fs::write(out.join("会議A.vdoc"), b"user file").unwrap();
    let app = start(&root.join("data"), Arc::default());
    wait_batch(&app.events, |b| b.unavailable.is_none());

    // 出力先が無い・入力が読めない。
    assert_eq!(
        reject_code(&enqueue(&app, &[&a], &root.join("missing"))),
        Some(RejectCode::InvalidSetting)
    );
    let broken = inputs.join("壊れた.wav");
    std::fs::write(&broken, b"not audio").unwrap();
    assert_eq!(
        reject_code(&enqueue(&app, &[&broken], &out)),
        Some(RejectCode::InvalidSetting)
    );

    assert_eq!(
        enqueue(&app, &[&a, &broken, &b], &out),
        CommandResult::Accepted
    );
    let (level, message) = notice(&app.events, "batchEnqueued");
    assert_eq!(level, NoticeLevel::Warning, "{message}");
    assert!(message.contains("壊れた.wav"), "{message}");
    let done = wait_batch(&app.events, |b| {
        b.jobs.len() == 2 && b.jobs.iter().all(|j| j.state == BatchJobState::Completed)
    });
    assert_eq!((done.completed, done.total), (2, 2));
    assert_eq!(done.last_output_dir.as_deref(), Some(&*path_text(&out)));
    notice(&app.events, "batchFinished");

    assert_eq!(std::fs::read(out.join("会議A.vdoc")).unwrap(), b"user file");
    let first = PathBuf::from(done.jobs[0].output_path.clone().unwrap());
    assert_eq!(first, out.join("会議A (2).vdoc"));
    assert_eq!(text_of(&first), "バッチの本文");
    assert_eq!(text_of(&out.join("会議B.vdoc")), "バッチの本文");
    // 2 つの Job で同じエンジンを使い回す（画面のエンジン + バッチのエンジン 1 つ）。
    assert_eq!(app.factory.created.lock().unwrap().len(), 2);
    // 音声も入っている（音声 1 件につき .vdoc 1 件）。
    assert!(vdoc::open(&first).unwrap().audio.is_some());

    // 完了は再処理しない。一覧から外しても成果物は残る。
    let id = done.jobs[0].id.clone();
    assert_eq!(
        reject_code(
            &app.handle
                .execute(Command::RetryBatchJob { job_id: id.clone() })
        ),
        Some(RejectCode::InvalidSetting)
    );
    assert_eq!(
        app.handle.execute(Command::RemoveBatchJob {
            job_id: id,
            discard_result: None
        }),
        CommandResult::Accepted
    );
    wait_batch(&app.events, |b| b.jobs.len() == 1);
    assert!(first.exists());
    assert_eq!(
        app.factory.created.lock().unwrap().len(),
        2,
        "次の Job があるあいだはエンジンを使い回す"
    );
    drop(app);
    let _ = std::fs::remove_dir_all(root);
}

/// 壊れた所は無音として最後まで処理し、そのことを画面の認識でも一括処理でも知らせる。
#[test]
fn 音声の壊れた所を知らせる() {
    let dir = dir("damaged");
    let input = dir.join("会議.mp3");
    write_damaged_mp3(&input);
    let app = start(&dir.join("data"), Arc::new(Factory::default()));

    assert_eq!(enqueue(&app, &[&input], &dir), CommandResult::Accepted);
    let (level, message) = notice(&app.events, "audioDamaged");
    assert_eq!(level, NoticeLevel::Warning);
    assert!(
        message.starts_with("「会議.mp3」: ")
            && message.contains("1 か所")
            && message.contains("0:01"),
        "{message}"
    );
    let (_, finished) = notice(&app.events, "batchFinished");
    assert!(finished.contains("完了 1 件"), "{finished}");

    let accepted = |command| assert_eq!(app.handle.execute(command), CommandResult::Accepted);
    accepted(Command::ImportAudio {
        path: path_text(&input),
    });
    accepted(Command::SaveAs {
        path: path_text(&dir.join("画面.vdoc")),
    });
    notice(&app.events, "saved");
    accepted(Command::StartRecognition);
    let (_, message) = notice(&app.events, "audioDamaged");
    assert!(message.starts_with("音声ファイルに壊れて"), "{message}");
}

#[test]
fn 一件の失敗は他の_job_に波及せず_再試行できる() {
    let root = dir("isolation");
    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let bad = root.join("失敗.wav");
    let good = root.join("成功.wav");
    write_wav(&bad, FAILING_SECONDS, 0);
    write_wav(&good, 3, 0);
    let app = start(&root.join("data"), Arc::default());
    wait_batch(&app.events, |b| b.unavailable.is_none());
    assert_eq!(enqueue(&app, &[&bad, &good], &out), CommandResult::Accepted);
    let (_, message) = notice(&app.events, "batchJobFailed");
    assert!(message.contains("失敗.wav"), "{message}");
    let view = wait_batch(&app.events, |b| {
        states(b) == [BatchJobState::Failed, BatchJobState::Completed]
    });
    assert!(view.jobs[0].error.as_deref().unwrap().contains("試験"));
    let names: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["成功.vdoc"], "失敗した Job は何も残さない");

    assert_eq!(
        app.handle.execute(Command::RetryFailedBatch),
        CommandResult::Accepted
    );
    let view = wait_batch(&app.events, |b| {
        b.jobs[0].state == BatchJobState::Failed && b.jobs[0].attempts == 2
    });
    assert_eq!(view.jobs[1].state, BatchJobState::Completed);
    drop(app);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn 入力が変わったら再指定を待ち_同じ内容のときだけ再開する() {
    let root = dir("identity");
    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let input = root.join("会議.wav");
    write_wav(&input, 3, 0);
    let original = std::fs::read(&input).unwrap();
    let app = start(&root.join("data"), Arc::default());
    wait_batch(&app.events, |b| b.unavailable.is_none());
    assert_eq!(
        app.handle.execute(Command::PauseBatch),
        CommandResult::Accepted
    );
    assert_eq!(enqueue(&app, &[&input], &out), CommandResult::Accepted);
    let id = wait_batch(&app.events, |b| b.paused && b.jobs.len() == 1).jobs[0]
        .id
        .clone();
    // 同じ名前の別の内容に置き換わった。
    write_wav(&input, 3, 7);
    assert_eq!(
        app.handle.execute(Command::ResumeBatch),
        CommandResult::Accepted
    );
    notice(&app.events, "batchJobNeedsInput");
    wait_batch(&app.events, |b| {
        b.jobs[0].state == BatchJobState::NeedsInput
    });
    assert_eq!(
        std::fs::read_dir(&out).unwrap().count(),
        0,
        "別のファイルを処理していない"
    );

    // 別の内容を再指定しても差し替えない。
    let other = root.join("別.wav");
    write_wav(&other, 3, 9);
    assert_eq!(
        reject_code(&app.handle.execute(Command::RelocateBatchInput {
            job_id: id.clone(),
            path: path_text(&other),
        })),
        Some(RejectCode::InvalidSetting)
    );
    // 元の内容のファイル（移動先）を指定すると再開する。
    let moved = root.join("移動先.wav");
    std::fs::write(&moved, &original).unwrap();
    assert_eq!(
        app.handle.execute(Command::RelocateBatchInput {
            job_id: id,
            path: path_text(&moved),
        }),
        CommandResult::Accepted
    );
    let view = wait_batch(&app.events, |b| b.jobs[0].state == BatchJobState::Completed);
    assert_eq!(view.jobs[0].input_path, path_text(&moved));
    assert!(out.join("移動先.vdoc").exists());
    drop(app);
    let _ = std::fs::remove_dir_all(root);
}

/// 終了・異常終了の後、未完了の Job を復元して自動で先頭から処理し直す（16.17.5, AT-019）。
#[test]
fn 認識の間に入力が差し替わったら残さない() {
    let root = dir("identity-during");
    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let input = root.join("会議.wav");
    write_wav(&input, 3, 0);
    let factory = Arc::<Factory>::default();
    let replaced = input.clone();
    *factory.during.lock().unwrap() = Some(Box::new(move || write_wav(&replaced, 4, 7)));
    let app = start(&root.join("data"), factory);
    wait_batch(&app.events, |b| b.unavailable.is_none());
    assert_eq!(enqueue(&app, &[&input], &out), CommandResult::Accepted);
    wait_batch(&app.events, |b| {
        b.jobs
            .first()
            .is_some_and(|j| j.state == BatchJobState::NeedsInput)
    });
    assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0);
    drop(app);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn 再起動で未完了の_job_を復元して処理し直す() {
    let root = dir("restart");
    let (data, out) = (root.join("data"), root.join("out"));
    std::fs::create_dir_all(&out).unwrap();
    let a = root.join("a.wav");
    let b = root.join("b.wav");
    write_wav(&a, 3, 0);
    write_wav(&b, 3, 1);
    let app = start(&data, Arc::default());
    wait_batch(&app.events, |v| v.unavailable.is_none());
    app.handle.execute(Command::PauseBatch);
    assert_eq!(enqueue(&app, &[&a, &b], &out), CommandResult::Accepted);
    wait_batch(&app.events, |v| v.jobs.len() == 2);
    drop(app);

    // 処理中に落ちた（状態だけ処理中、一時成果物が書きかけ）。
    {
        let db = JobDb::open(&data.join("batch.db")).unwrap();
        let jobs = db.jobs().unwrap();
        db.start(&jobs[0].id).unwrap();
        let staging = batch::stage_path(&out, &jobs[0].input.path, &jobs[0].id);
        db.set_staging(&jobs[0].id, &path_text(&staging)).unwrap();
        std::fs::write(&staging, b"half").unwrap();
        db.own_staging(&jobs[0].id, &staging).unwrap();
    }
    let app = start(&data, Arc::default());
    let (_, message) = notice(&app.events, "batchRestored");
    assert!(message.contains("1 件"), "{message}");
    let view = wait_batch(&app.events, |v| v.paused && v.jobs.len() == 2);
    assert_eq!(
        states(&view),
        [BatchJobState::Interrupted, BatchJobState::Queued],
        "まだ再開していない Job を処理中と見せない"
    );
    assert_eq!(
        app.handle.execute(Command::ResumeBatch),
        CommandResult::Accepted
    );
    let view = wait_batch(&app.events, |v| {
        v.jobs.iter().all(|j| j.state == BatchJobState::Completed)
    });
    assert_eq!(view.jobs[0].attempts, 2, "先頭から処理し直した");
    let mut names: Vec<String> = std::fs::read_dir(&out)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    assert_eq!(names, ["a.vdoc", "b.vdoc"], "書きかけを残さない");
    drop(app);

    // 完了した Job は再起動しても再処理しない（AT-020）。
    let app = start(&data, Arc::default());
    let view = wait_batch(&app.events, |v| {
        v.unavailable.is_none() && v.jobs.len() == 2
    });
    assert!(
        view.jobs
            .iter()
            .all(|j| j.state == BatchJobState::Completed)
    );
    std::thread::sleep(Duration::from_millis(300));
    assert_eq!(
        app.factory.created.lock().unwrap().len(),
        1,
        "画面のエンジンだけ"
    );
    drop(app);
    let _ = std::fs::remove_dir_all(root);
}

/// 公開し終えたことを確かめられなかった Job は、エラーとして見せ、「再試行」で認識し直さずに続ける。
/// 公開の途中で落ちた Job。
struct Stranded {
    data: PathBuf,
    out: PathBuf,
    /// 次の起動のとき、出力先（`out`）の中身がある所。
    away: PathBuf,
    id: String,
    target: PathBuf,
    staging: PathBuf,
}

/// 1 件を終わらせてから、公開の途中で落ち、出力先にもつながっていない状態にする。
fn strand(root: &Path) -> Stranded {
    let (data, out) = (root.join("data"), root.join("out"));
    std::fs::create_dir_all(&out).unwrap();
    let input = root.join("a.wav");
    write_wav(&input, 3, 0);
    let app = start(&data, Arc::default());
    wait_batch(&app.events, |v| v.unavailable.is_none());
    assert_eq!(enqueue(&app, &[&input], &out), CommandResult::Accepted);
    wait_batch(&app.events, |v| states(v) == [BatchJobState::Completed]);
    drop(app);

    let db = JobDb::open(&data.join("batch.db")).unwrap();
    let job = db.jobs().unwrap().remove(0);
    let target = PathBuf::from(job.output_path.clone().unwrap());
    let staging = batch::stage_path(&out, &job.input.path, &job.id);
    std::fs::rename(&target, &staging).unwrap();
    db.set_staging(&job.id, &path_text(&staging)).unwrap();
    db.own_staging(&job.id, &staging).unwrap();
    let (sha, size) = batch::file_sha256(&staging).unwrap();
    db.begin_publish(&job.id, &path_text(&target), size, &sha)
        .unwrap();
    let away = root.join("away");
    std::fs::rename(&out, &away).unwrap();
    Stranded {
        data,
        out,
        away,
        id: job.id,
        target,
        staging,
    }
}

/// 一時成果物を消せたときだけ記録も消す。残ったら断って両方を残し、ファイルが片付けば外せる。
#[test]
fn 一時成果物が残る間は確かめられない_job_を一覧から外さない() {
    for case in ["gone", "kept", "failed"] {
        let root = dir(&format!("discard-{case}"));
        let Stranded {
            data,
            out,
            away,
            id,
            staging,
            ..
        } = strand(&root);
        let app = start(&data, Arc::default());
        wait_batch(&app.events, |v| states(v) == [BatchJobState::Unconfirmed]);
        std::fs::rename(&away, &out).unwrap();
        let remove = || {
            app.handle.execute(Command::RemoveBatchJob {
                job_id: id.clone(),
                discard_result: Some(true),
            })
        };
        let refused = || {
            let result = remove();
            assert_eq!(reject_code(&result), Some(RejectCode::FileAccess), "{case}");
            assert!(format!("{result:?}").contains("一覧から外せます"));
            let jobs = JobDb::open(&data.join("batch.db")).unwrap().jobs().unwrap();
            assert_eq!(
                (jobs.len(), jobs[0].state, jobs[0].staging_path.as_deref()),
                (1, JobState::Unconfirmed, staging.to_str()),
                "{case}"
            );
        };
        match case {
            "kept" => {
                // 中身が同じでも、ほかから置き換わったファイルは消さない。
                let copy = out.join("copy");
                std::fs::copy(&staging, &copy).unwrap();
                std::fs::remove_file(&staging).unwrap();
                std::fs::rename(&copy, &staging).unwrap();
                refused();
                assert!(staging.exists());
                std::fs::remove_file(&staging).unwrap();
            }
            #[cfg(unix)]
            "failed" => {
                // 調べられない（フォルダだった所がファイルになった）。
                std::fs::rename(&out, &away).unwrap();
                std::fs::write(&out, "").unwrap();
                refused();
                std::fs::remove_file(&out).unwrap();
                std::fs::rename(&away, &out).unwrap();
                assert!(staging.exists());
            }
            #[cfg(windows)]
            "failed" => {
                use std::os::windows::fs::OpenOptionsExt;
                // ほかのアプリが、名前の変更と削除を許さずに開いている（読むことだけ許す）。
                let held = std::fs::OpenOptions::new()
                    .read(true)
                    .share_mode(1)
                    .open(&staging)
                    .unwrap();
                refused();
                assert!(staging.exists());
                drop(held);
            }
            _ => {}
        }
        assert_eq!(remove(), CommandResult::Accepted, "{case}");
        wait_batch(&app.events, |v| v.jobs.is_empty());
        drop(app);
        let jobs = JobDb::open(&data.join("batch.db")).unwrap().jobs().unwrap();
        assert!(jobs.is_empty(), "{case}");
        assert_eq!(std::fs::read_dir(&out).unwrap().count(), 0, "{case}");
        let _ = std::fs::remove_dir_all(root);
    }
}

#[test]
fn 確かめられない成果物は再試行で認識し直さずに完了する() {
    let root = dir("unconfirmed");
    let Stranded {
        data,
        out,
        away,
        id,
        target,
        staging,
    } = strand(&root);
    let app = start(&data, Arc::default());
    let view = wait_batch(&app.events, |v| states(v) == [BatchJobState::Unconfirmed]);
    assert!(view.jobs[0].error.as_deref().unwrap().contains("再試行"));
    let retry = || {
        app.handle
            .execute(Command::RetryBatchJob { job_id: id.clone() })
    };
    // まだつながっていない: 記録を残したまま、もう一度エラーになる。
    assert_eq!(retry(), CommandResult::Accepted);
    notice(&app.events, "batchJobFailed");
    // 待っている間に取り消しても、成果物の記録は失わない。
    app.handle.execute(Command::PauseBatch);
    assert_eq!(retry(), CommandResult::Accepted);
    assert_eq!(
        app.handle.execute(Command::CancelBatch),
        CommandResult::Accepted
    );
    std::fs::rename(&away, &out).unwrap();
    assert!(staging.exists());
    // 確かめずに一覧から外して、結果を失うことはできない。
    assert_eq!(
        reject_code(&app.handle.execute(Command::RemoveBatchJob {
            job_id: id.clone(),
            discard_result: None,
        })),
        Some(RejectCode::InvalidSetting)
    );
    assert!(staging.exists());
    app.handle.execute(Command::ResumeBatch);
    assert_eq!(
        app.handle.execute(Command::RetryFailedBatch),
        CommandResult::Accepted
    );
    let view = wait_batch(&app.events, |v| states(v) == [BatchJobState::Completed]);
    assert_eq!(view.jobs[0].attempts, 1, "認識し直していない");
    assert_eq!(view.jobs[0].output_path.as_deref(), target.to_str());
    assert!(target.exists() && !staging.exists());
    drop(app);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn 取り消しと一時停止() {
    let root = dir("cancel");
    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let a = root.join("a.wav");
    write_wav(&a, 3, 0);
    let app = start(&root.join("data"), Arc::default());
    wait_batch(&app.events, |v| v.unavailable.is_none());
    app.handle.execute(Command::PauseBatch);
    enqueue(&app, &[&a, &a], &out);
    let view = wait_batch(&app.events, |v| v.jobs.len() == 2);
    let first = view.jobs[0].id.clone();
    assert_eq!(
        app.handle.execute(Command::CancelBatchJob {
            job_id: first.clone()
        }),
        CommandResult::Accepted
    );
    assert_eq!(
        reject_code(&app.handle.execute(Command::CancelBatchJob {
            job_id: first.clone()
        })),
        Some(RejectCode::InvalidSetting)
    );
    assert_eq!(
        reject_code(&app.handle.execute(Command::CancelBatchJob {
            job_id: "job-none".into()
        })),
        Some(RejectCode::UnknownItem)
    );
    assert_eq!(
        app.handle.execute(Command::CancelBatch),
        CommandResult::Accepted
    );
    let view = wait_batch(&app.events, |v| {
        v.jobs.iter().all(|j| j.state == BatchJobState::Cancelled)
    });
    assert_eq!(view.total, 0);
    assert_eq!(
        app.handle.execute(Command::RetryBatchJob { job_id: first }),
        CommandResult::Accepted
    );
    app.handle.execute(Command::ResumeBatch);
    wait_batch(&app.events, |v| v.jobs[0].state == BatchJobState::Completed);
    drop(app);
    let _ = std::fs::remove_dir_all(root);
}

/// AT-021: 画面の認識の間は縮退し、画面のエンジンが遅れたら待つ。終われば元の速さに戻る。
#[cfg(unix)]
// DirectorySyncUnavailable の環境では耐久開始バリアが意図的に認識を拒否する。
#[test]
fn リアルタイムの処理中は縮退し_遅れたら待機する() {
    let root = dir("throttle");
    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let live_audio = root.join("画面.wav");
    write_wav(&live_audio, 2, 0);
    let long = root.join("長い.wav");
    write_wav(&long, 60, 3);
    let factory = Arc::new(Factory::default());
    let (release, hold) = mpsc::channel();
    *factory.hold.lock().unwrap() = Some(hold);
    let app = start(&root.join("data"), Arc::clone(&factory));
    wait_batch(&app.events, |v| v.unavailable.is_none());

    // 画面の認識を始め、確定を止めておく（リアルタイム処理が続いている）。
    assert_eq!(
        app.handle.execute(Command::ImportAudio {
            path: path_text(&live_audio)
        }),
        CommandResult::Accepted
    );
    assert_eq!(
        app.handle.execute(Command::SaveAs {
            path: path_text(&root.join("live.vdoc"))
        }),
        CommandResult::Accepted
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    while app.handle.execute(Command::StartRecognition) != CommandResult::Accepted {
        assert!(Instant::now() < deadline, "画面の認識を開始できません");
        let _ = app.events.recv_timeout(Duration::from_millis(20));
    }
    assert_eq!(enqueue(&app, &[&long], &out), CommandResult::Accepted);
    wait_batch(&app.events, |v| {
        v.throttle == BatchThrottle::Reduced
            && v.jobs[0].state == BatchJobState::Running
            && matches!(v.jobs[0].progress, contract::Progress::Determinate { .. })
    });
    let batch_engine = || Arc::clone(&factory.created.lock().unwrap()[1]);
    // 縮退: 実時間の速さを大きく超えない。
    let t0 = Instant::now();
    std::thread::sleep(Duration::from_millis(1500));
    #[allow(clippy::cast_precision_loss)]
    let fed_sec = batch_engine().fed.load(Ordering::Acquire) as f64 / f64::from(RATE);
    assert!(
        fed_sec <= t0.elapsed().as_secs_f64() + 4.0,
        "縮退中に速すぎる: {fed_sec} 秒"
    );

    // 画面のエンジンが遅れた: 待機して供給を止める。
    factory.backlog.store(5.0f64.to_bits(), Ordering::Release);
    wait_batch(&app.events, |v| v.throttle == BatchThrottle::Waiting);
    let before = batch_engine().fed.load(Ordering::Acquire);
    std::thread::sleep(Duration::from_millis(800));
    assert_eq!(
        batch_engine().fed.load(Ordering::Acquire),
        before,
        "待機中は供給しない"
    );

    // 遅れが解け、画面の認識も終わる: 制限なしで最後まで。
    factory.backlog.store(0f64.to_bits(), Ordering::Release);
    release.send(()).unwrap();
    let view = wait_batch(&app.events, |v| v.jobs[0].state == BatchJobState::Completed);
    assert_eq!(view.throttle, BatchThrottle::Full);
    assert!(out.join("長い.vdoc").exists());
    drop(app);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn 認識エンジンが無ければ使えない() {
    let root = dir("unavailable");
    let core = Core::new(
        TranscriptDocument::empty(SampleRate::new(RATE).unwrap()),
        Vec::new(),
        Box::new(SequentialIdSource::default()),
    );
    let handle = CoreHandle::spawn(core);
    let (tx, rx) = mpsc::channel();
    handle.subscribe(Box::new(move |e| tx.send(e.clone()).is_ok()));
    handle.attach(
        Services {
            data_dir: Some(root.clone()),
            ..Services::default()
        },
        EngineAvailability::Unavailable("なし".into()),
    );
    wait_batch(&rx, |v| {
        v.unavailable
            .as_deref()
            .is_some_and(|r| r.contains("エンジン"))
    });
    assert_eq!(
        reject_code(&handle.execute(Command::PauseBatch)),
        Some(RejectCode::FeatureUnavailable)
    );
    drop(handle);
    let _ = std::fs::remove_dir_all(root);
    let _ = AsrError::Stopped;
    let _ = JobState::Queued;
}
