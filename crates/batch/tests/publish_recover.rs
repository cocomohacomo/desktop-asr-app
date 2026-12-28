//! 成果物の公開と起動時の回復（AT-019・AT-020, 16.33・16.34.15・16.35.6）。

use std::path::{Path, PathBuf};

use batch::{
    Fault, IdentityCheck, InputIdentity, JobDb, JobState, NewJob, PublishOutcome, Published,
    publish, recover, stage_path,
};
use domain::{Id16, SampleRate, TranscriptDocument};
use vdoc::{AppStamp, History, ProjectMeta, ProjectSnapshot, RevisionPlan};

fn dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("batch-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn app() -> AppStamp {
    AppStamp {
        app: "desktop-asr-app".into(),
        version: "0.1.0".into(),
    }
}

/// 中身のある .vdoc を書く（音声なし）。
fn write_vdoc(path: &Path, title: &str) {
    let snapshot = ProjectSnapshot {
        meta: ProjectMeta {
            project_id: Id16::parse("p00000000000000a").unwrap(),
            title: Some(title.into()),
            created_at: "2026-12-05T00:00:00Z".into(),
            created_by: app(),
        },
        document: TranscriptDocument::empty(SampleRate::new(16_000).unwrap()),
        speakers: Vec::new(),
        audio: None,
        settings: vdoc::ProjectSettings::default(),
        metadata: vdoc::ProjectMetadata::default(),
        preserved: vdoc::Preserved::default(),
        app: app(),
        expected: None,
        revision: RevisionPlan {
            note: None,
            history: History::default(),
            parent: None,
            new_id: Id16::parse("r000000000000001").unwrap(),
        },
        changes: vdoc::ChangeLog::default(),
    };
    vdoc::save(path, &snapshot).unwrap();
}

fn published(outcome: PublishOutcome) -> Published {
    match outcome {
        PublishOutcome::Completed(published) => published,
        PublishOutcome::Unconfirmed(message) => panic!("{message}"),
    }
}

struct Setup {
    root: PathBuf,
    out: PathBuf,
    input: PathBuf,
    db_path: PathBuf,
}

fn setup(name: &str) -> Setup {
    let root = dir(name);
    let out = root.join("out");
    std::fs::create_dir_all(&out).unwrap();
    let input = root.join("会議.wav");
    std::fs::write(&input, vec![7u8; 3 << 20]).unwrap();
    Setup {
        db_path: root.join("batch.db"),
        root,
        out,
        input,
    }
}

impl Setup {
    fn enqueue(&self, db: &mut JobDb) -> String {
        db.enqueue(&[NewJob {
            input: InputIdentity::capture(&self.input).unwrap(),
            output_dir: self.out.to_string_lossy().into_owned(),
        }])
        .unwrap()
        .remove(0)
    }

    /// 認識を終えて一時成果物を書いたところまで進める。
    fn stage(&self, db: &JobDb, id: &str, title: &str) -> PathBuf {
        db.start(id).unwrap();
        let staging = stage_path(&self.out, &self.input.to_string_lossy(), id);
        db.set_staging(id, &staging.to_string_lossy()).unwrap();
        write_vdoc(&staging, title);
        staging
    }

    fn outputs(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.out)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    }
}

#[test]
fn 公開は既存のファイルを上書きせず連番にする() {
    let s = setup("publish");
    let mut db = JobDb::open(&s.db_path).unwrap();
    // 利用者の既存のファイル。
    std::fs::write(s.out.join("会議.vdoc"), b"user file").unwrap();
    let id = s.enqueue(&mut db);
    let staging = s.stage(&db, &id, "一回目");
    let published = published(publish(&db, &id, &staging, None).unwrap());
    assert_eq!(published.path, s.out.join("会議 (2).vdoc"));
    assert_eq!(
        std::fs::read(s.out.join("会議.vdoc")).unwrap(),
        b"user file"
    );
    assert!(!staging.exists(), "一時成果物を残さない");
    let job = db.job(&id).unwrap().unwrap();
    assert_eq!(job.state, JobState::Completed);
    assert_eq!(
        job.output_path.as_deref(),
        Some(&*published.path.to_string_lossy())
    );
    assert!(vdoc::open(&published.path).is_ok());
    let _ = std::fs::remove_dir_all(&s.root);
}

#[test]
fn 検証できない成果物は公開しない() {
    let s = setup("verify");
    let mut db = JobDb::open(&s.db_path).unwrap();
    let id = s.enqueue(&mut db);
    db.start(&id).unwrap();
    let staging = stage_path(&s.out, &s.input.to_string_lossy(), &id);
    db.set_staging(&id, &staging.to_string_lossy()).unwrap();
    std::fs::write(&staging, b"not a vdoc").unwrap();
    assert!(publish(&db, &id, &staging, None).is_err());
    assert_eq!(s.outputs(), Vec::<String>::new(), "何も公開しない");
    assert_eq!(db.job(&id).unwrap().unwrap().state, JobState::Running);
    let _ = std::fs::remove_dir_all(&s.root);
}

/// AT-019: 公開の各地点で強制終了しても、起動時の照合で Job と成果物が合う（重複・上書きなし）。
#[test]
fn 公開の途中で落ちても照合して回復する() {
    for fault in [
        Fault::AfterRecord,
        Fault::AfterLink,
        Fault::AfterSync,
        Fault::AfterUnstage,
    ] {
        let s = setup(&format!("crash-{fault:?}"));
        let mut db = JobDb::open(&s.db_path).unwrap();
        let id = s.enqueue(&mut db);
        let staging = s.stage(&db, &id, "本番");
        assert!(publish(&db, &id, &staging, Some(fault)).is_err());
        assert_eq!(db.job(&id).unwrap().unwrap().state, JobState::Publishing);
        // 同期が終わるまで、一時成果物の名前を消さない。
        assert_eq!(staging.exists(), fault != Fault::AfterUnstage, "{fault:?}");
        drop(db);

        // 再起動。
        let db = JobDb::open(&s.db_path).unwrap();
        let report = recover(&db).unwrap();
        assert_eq!(report.completed, vec![id.clone()], "{fault:?}");
        let job = db.job(&id).unwrap().unwrap();
        assert_eq!(job.state, JobState::Completed, "{fault:?}");
        assert_eq!(
            s.outputs(),
            vec!["会議.vdoc"],
            "{fault:?}: 1 つだけ・一時成果物なし"
        );
        let output = PathBuf::from(job.output_path.unwrap());
        let (sha, _) = batch::file_sha256(&output).unwrap();
        assert_eq!(Some(sha), job.output_sha256);
        assert!(vdoc::open(&output).is_ok());
        // 何度回復しても同じ（冪等）。
        assert_eq!(recover(&db).unwrap(), batch::RecoveryReport::default());
        assert_eq!(s.outputs(), vec!["会議.vdoc"]);
        drop(db);
        let _ = std::fs::remove_dir_all(&s.root);
    }
}

/// 出力先の同期が入出力の失敗なら、完了にせず、一時成果物と記録を残す。
#[test]
fn 出力先の同期に失敗したら一時成果物と記録を残す() {
    // 続きを行う前に、公開先の名前が電源断で失われた場合と、残った場合。
    for lost in [false, true] {
        let s = setup(&format!("sync-fails-{lost}"));
        let mut db = JobDb::open(&s.db_path).unwrap();
        let id = s.enqueue(&mut db);
        let staging = s.stage(&db, &id, "本番");
        let PublishOutcome::Unconfirmed(message) =
            publish(&db, &id, &staging, Some(Fault::SyncFails)).unwrap()
        else {
            panic!("完了にしない");
        };
        assert!(message.contains("会議.vdoc"), "{message}");
        assert!(staging.exists(), "続きに使う一時成果物を消さない");
        let job = db.job(&id).unwrap().unwrap();
        assert_eq!(job.state, JobState::Unconfirmed);
        assert_eq!(job.error.as_deref(), Some(&*message));
        let (sha, size) = batch::file_sha256(&staging).unwrap();
        assert_eq!(job.output_sha256.as_deref(), Some(&*sha));
        assert_eq!(job.output_size, Some(size));
        assert_eq!(job.staging_path.as_deref(), staging.to_str());
        let target = s.out.join("会議.vdoc");
        assert_eq!(job.output_path.as_deref(), target.to_str());
        assert_eq!(db.next_runnable().unwrap(), None, "勝手に認識し直さない");
        drop(db);

        if lost {
            std::fs::remove_file(&target).unwrap();
        }
        let db = JobDb::open(&s.db_path).unwrap();
        assert_eq!(recover(&db).unwrap().completed, vec![id.clone()]);
        assert_eq!(s.outputs(), vec!["会議.vdoc"], "1 つだけ");
        assert_eq!(batch::file_sha256(&target).unwrap().0, sha);
        let _ = std::fs::remove_dir_all(&s.root);
    }
}

/// 一時成果物の名前に別のファイル（同じ中身でも）が置かれていれば、どの段階の回復でも残して知らせ、
/// やり直すときは別の名前に書く。
#[test]
fn 置き換わった一時成果物は消さない() {
    let s = setup("staging-replaced");
    let mut db = JobDb::open(&s.db_path).unwrap();
    for same in [true, false] {
        for (n, fault) in [None, Some(Fault::AfterRecord), Some(Fault::AfterLink)]
            .into_iter()
            .enumerate()
        {
            let id = s.enqueue(&mut db);
            let staging = s.stage(&db, &id, "本番");
            db.own_staging(&id, &staging).unwrap();
            if fault.is_some() {
                assert!(publish(&db, &id, &staging, fault).is_err());
            }
            let mut theirs = std::fs::read(&staging).unwrap();
            if !same {
                theirs.push(0);
            }
            let other = s.out.join("other");
            std::fs::write(&other, &theirs).unwrap();
            std::fs::remove_file(&staging).unwrap();
            std::fs::rename(&other, &staging).unwrap();
            let report = recover(&db).unwrap();
            // 公開の前に同じ中身のファイルへ置き換わったときは、それを公開する（名前が移る）。
            if same && fault == Some(Fault::AfterRecord) {
                assert_eq!(report.completed, vec![id.clone()]);
                assert!(!staging.exists());
                continue;
            }
            assert_eq!(std::fs::read(&staging).unwrap(), theirs, "{same} {n}");
            let job = db.job(&id).unwrap().unwrap();
            let name = staging.to_string_lossy().into_owned();
            let told = if fault == Some(Fault::AfterLink) {
                assert_eq!(job.state, JobState::Completed);
                job.error.unwrap()
            } else {
                assert_eq!(job.state, JobState::Interrupted);
                report.kept.concat()
            };
            assert!(told.contains(&name), "{told}");
            let next = batch::new_stage_path(&s.out, &s.input.to_string_lossy(), &id).unwrap();
            assert!(next != staging && !next.exists());
        }
    }
    let _ = std::fs::remove_dir_all(&s.root);
}

/// 出力先につながっていない間は、成果物が無いとはみなさない。つながれば完了にする。
#[test]
fn 出力先が見えない間は記録を残して待つ() {
    let s = setup("unplugged");
    let mut db = JobDb::open(&s.db_path).unwrap();
    let id = s.enqueue(&mut db);
    let staging = s.stage(&db, &id, "本番");
    assert!(publish(&db, &id, &staging, Some(Fault::AfterRecord)).is_err());
    let away = s.root.join("away");
    std::fs::rename(&s.out, &away).unwrap();
    for _ in 0..2 {
        let report = recover(&db).unwrap();
        assert_eq!(report.unconfirmed, vec![id.clone()]);
        assert_eq!(report.interrupted, Vec::<String>::new());
    }
    std::fs::rename(&away, &s.out).unwrap();
    assert_eq!(recover(&db).unwrap().completed, vec![id.clone()]);
    assert_eq!(s.outputs(), vec!["会議.vdoc"]);
    let _ = std::fs::remove_dir_all(&s.root);
}

/// 公開を記録した後に出力先へ書けなくなっても、検証済みの一時成果物を捨てない。
#[test]
fn 公開できなければ一時成果物を残し_続きは認識からにしない() {
    let s = setup("cannot-place");
    let mut db = JobDb::open(&s.db_path).unwrap();
    let id = s.enqueue(&mut db);
    let staging = s.stage(&db, &id, "本番");
    assert!(publish(&db, &id, &staging, Some(Fault::AfterRecord)).is_err());
    // 作れない場所を公開先として記録する。
    db.retarget(&id, &s.out.join("無い/会議.vdoc").to_string_lossy())
        .unwrap();
    assert_eq!(recover(&db).unwrap().unconfirmed, vec![id.clone()]);
    assert!(staging.exists());
    // 「再試行」: 公開の続きとして待つ。
    db.queue_publish(&id).unwrap();
    let job = db.next_runnable().unwrap().unwrap();
    assert!(job.resumes_publish());
    db.retarget(&id, &s.out.join("会議.vdoc").to_string_lossy())
        .unwrap();
    db.resume_publish(&id).unwrap();
    let job = db.job(&id).unwrap().unwrap();
    assert_eq!(
        batch::resume(&db, &job).unwrap(),
        batch::Resumed::Completed { partial: None }
    );
    assert_eq!(s.outputs(), vec!["会議.vdoc"]);
    let _ = std::fs::remove_dir_all(&s.root);
}

/// 公開先にあるファイルは、中身が一時成果物の先頭部分と同じでも消さない（ほかのアプリが作ったかも
/// しれない）。別の番号で公開し、書きかけとみられるときだけ知らせる。
#[test]
fn 回復は公開先にあるファイルを決して消さない() {
    let s = setup("never-delete");
    let mut db = JobDb::open(&s.db_path).unwrap();
    for case in 0..5 {
        let id = s.enqueue(&mut db);
        let staging = s.stage(&db, &id, "本番");
        let whole = std::fs::read(&staging).unwrap();
        let mut differs = whole[..100].to_vec();
        differs[99] ^= 1;
        let (theirs, partial) = match case {
            0 => (Vec::new(), false),
            1 => (whole[..1].to_vec(), true),
            2 => (whole[..whole.len() - 1].to_vec(), true),
            3 => (differs, false),
            _ => ([&whole[..], &[0]].concat(), false),
        };
        let target = s.out.join(format!("別 {case}.vdoc"));
        std::fs::write(&target, &theirs).unwrap();
        let (sha, size) = batch::file_sha256(&staging).unwrap();
        db.begin_publish(&id, &target.to_string_lossy(), size, &sha)
            .unwrap();
        let report = recover(&db).unwrap();
        assert_eq!(report.completed, vec![id.clone()], "{case}");
        assert_eq!(std::fs::read(&target).unwrap(), theirs, "{case}");
        let expected = Vec::from_iter(partial.then(|| target.to_string_lossy().into_owned()));
        assert_eq!(report.partial, expected, "{case}");
        let output = db.job(&id).unwrap().unwrap().output_path.unwrap();
        assert_eq!(std::fs::read(output).unwrap(), whole, "{case}");
    }
    let _ = std::fs::remove_dir_all(&s.root);
}

#[test]
fn 公開前に落ちた書きかけは消して先頭からやり直す() {
    let s = setup("running");
    let mut db = JobDb::open(&s.db_path).unwrap();
    let id = s.enqueue(&mut db);
    db.start(&id).unwrap();
    let staging = stage_path(&s.out, &s.input.to_string_lossy(), &id);
    db.set_staging(&id, &staging.to_string_lossy()).unwrap();
    std::fs::write(&staging, b"half written").unwrap();
    db.own_staging(&id, &staging).unwrap();
    drop(db);
    let db = JobDb::open(&s.db_path).unwrap();
    let report = recover(&db).unwrap();
    assert_eq!(report.interrupted, vec![id.clone()]);
    let job = db.job(&id).unwrap().unwrap();
    assert_eq!(job.state, JobState::Interrupted);
    assert!(job.state.runnable());
    assert_eq!(s.outputs(), Vec::<String>::new());
    let _ = std::fs::remove_dir_all(&s.root);
}

/// 公開先に、記録と違うファイルが置かれていた（上書きしない）。
#[test]
fn 公開の途中で公開先にほかのファイルができても上書きしない() {
    let s = setup("taken");
    let mut db = JobDb::open(&s.db_path).unwrap();
    let id = s.enqueue(&mut db);
    let staging = s.stage(&db, &id, "本番");
    assert!(publish(&db, &id, &staging, Some(Fault::AfterRecord)).is_err());
    std::fs::write(s.out.join("会議.vdoc"), b"someone else").unwrap();
    let report = recover(&db).unwrap();
    assert_eq!(report.completed, vec![id.clone()]);
    assert_eq!(
        std::fs::read(s.out.join("会議.vdoc")).unwrap(),
        b"someone else"
    );
    let job = db.job(&id).unwrap().unwrap();
    assert_eq!(
        job.output_path.as_deref(),
        Some(&*s.out.join("会議 (2).vdoc").to_string_lossy())
    );
    let _ = std::fs::remove_dir_all(&s.root);
}

/// AT-020: 完了した Job は再起動しても再処理・上書きしない。成果物が無ければ完了扱いにしない。
#[test]
fn 完了した_job_は再起動後も完了のまま_成果物が無ければ完了にしない() {
    let s = setup("completed");
    let mut db = JobDb::open(&s.db_path).unwrap();
    let id = s.enqueue(&mut db);
    let staging = s.stage(&db, &id, "本番");
    let published = published(publish(&db, &id, &staging, None).unwrap());
    let before = std::fs::read(&published.path).unwrap();
    drop(db);
    let db = JobDb::open(&s.db_path).unwrap();
    assert_eq!(recover(&db).unwrap(), batch::RecoveryReport::default());
    let job = db.job(&id).unwrap().unwrap();
    assert_eq!(job.state, JobState::Completed);
    assert!(!job.state.runnable());
    assert_eq!(std::fs::read(&published.path).unwrap(), before);

    std::fs::remove_file(&published.path).unwrap();
    let report = recover(&db).unwrap();
    assert_eq!(report.lost, vec![id.clone()]);
    let job = db.job(&id).unwrap().unwrap();
    assert_eq!(job.state, JobState::Failed);
    assert!(!job.state.runnable(), "自動では再処理しない");
    let _ = std::fs::remove_dir_all(&s.root);
}

#[test]
fn 入力の同一性() {
    let s = setup("identity");
    let identity = InputIdentity::capture(&s.input).unwrap();
    assert_eq!(identity.check(), IdentityCheck::Same);
    // 同じ大きさで中身だけ変える（末尾）。
    let mut bytes = std::fs::read(&s.input).unwrap();
    let last = bytes.len() - 1;
    bytes[last] = 9;
    std::fs::write(&s.input, &bytes).unwrap();
    assert!(matches!(identity.check(), IdentityCheck::Changed(_)));
    // 元に戻した内容を別の場所へ（再指定）: 内容が同じなら同じとみなす。
    bytes[last] = 7;
    let moved = s.root.join("移動先.wav");
    std::fs::write(&moved, &bytes).unwrap();
    assert_eq!(identity.check_at(&moved), IdentityCheck::Same);
    // 同名でも別の内容は違う。
    std::fs::remove_file(&s.input).unwrap();
    assert!(matches!(identity.check(), IdentityCheck::Missing(_)));
    std::fs::write(&s.input, vec![1u8; 3 << 20]).unwrap();
    assert!(matches!(identity.check(), IdentityCheck::Changed(_)));
    let _ = std::fs::remove_dir_all(&s.root);
}

#[test]
fn 状態と投入順を保つ() {
    let s = setup("db");
    let mut db = JobDb::open(&s.db_path).unwrap();
    let a = s.enqueue(&mut db);
    let b = s.enqueue(&mut db);
    db.set_state(&a, JobState::Cancelled, None).unwrap();
    db.set_meta("paused", "true").unwrap();
    drop(db);
    let db = JobDb::open(&s.db_path).unwrap();
    let jobs = db.jobs().unwrap();
    assert_eq!(
        jobs.iter()
            .map(|j| (j.id.clone(), j.state))
            .collect::<Vec<_>>(),
        vec![(a, JobState::Cancelled), (b.clone(), JobState::Queued)]
    );
    assert!(jobs[0].seq < jobs[1].seq);
    assert_eq!(db.meta("paused").unwrap().as_deref(), Some("true"));
    assert_eq!(jobs[1].input_name(), "会議.wav");
    db.remove(&b).unwrap();
    assert_eq!(db.jobs().unwrap().len(), 1);
    let _ = std::fs::remove_dir_all(&s.root);
}

#[test]
fn 次の_job_は待機か中断のうち投入が最も早いもの() {
    let s = setup("next-runnable");
    let mut db = JobDb::open(&s.db_path).unwrap();
    assert_eq!(db.next_runnable().unwrap(), None);
    let ids: Vec<String> = (0..4).map(|_| s.enqueue(&mut db)).collect();
    db.set_state(&ids[0], JobState::Failed, Some("読めません"))
        .unwrap();
    db.start(&ids[1]).unwrap();
    db.set_state(&ids[2], JobState::Interrupted, None).unwrap();
    let next = |db: &JobDb| db.next_runnable().unwrap().map(|job| job.id);
    assert_eq!(next(&db).as_deref(), Some(ids[2].as_str()));
    db.set_state(&ids[2], JobState::Cancelled, None).unwrap();
    assert_eq!(next(&db).as_deref(), Some(ids[3].as_str()));
    db.start(&ids[3]).unwrap();
    assert_eq!(next(&db), None);
}

/// 0.2.0 が作った表（変えない）。
const TABLES_0_2_0: &str = "
CREATE TABLE jobs (
    id             TEXT PRIMARY KEY NOT NULL,
    seq            INTEGER NOT NULL,
    input_path     TEXT NOT NULL,
    input_size     INTEGER NOT NULL,
    input_modified INTEGER NOT NULL,
    input_file_id  TEXT,
    fingerprint    TEXT NOT NULL,
    content_sha256 TEXT,
    output_dir     TEXT NOT NULL,
    state          TEXT NOT NULL,
    stage          TEXT,
    done           INTEGER NOT NULL DEFAULT 0,
    total          INTEGER NOT NULL DEFAULT 0,
    error          TEXT,
    attempts       INTEGER NOT NULL DEFAULT 0,
    staging_path   TEXT,
    output_path    TEXT,
    output_size    INTEGER,
    output_sha256  TEXT,
    created_at     TEXT NOT NULL,
    updated_at     TEXT NOT NULL
);
CREATE TABLE meta (key TEXT PRIMARY KEY NOT NULL, value TEXT NOT NULL);
PRAGMA user_version = 1;
";

/// 0.2.0 の記録を開いて回復でき、その後も 0.2.0 が読み書きできる形のまま。0.2.0 が足した Job も扱える。
#[test]
fn 前の版_0_2_0_と行き来しても_job_を失わない() {
    let dir = dir("from-0-2-0");
    let db_path = dir.join("batch.db");
    let old = rusqlite::Connection::open(&db_path).unwrap();
    old.execute_batch(TABLES_0_2_0).unwrap();
    let add = |id: &str, seq: i64, state: &str| {
        old.execute(
            "INSERT INTO jobs (id, seq, input_path, input_size, input_modified, fingerprint, \
             output_dir, state, created_at, updated_at) VALUES (?1, ?2, ?1, 1, 0, 'f', ?3, ?4, '', '')",
            rusqlite::params![id, seq, dir.to_string_lossy(), state],
        )
        .unwrap();
    };
    let states = [
        ("queued", JobState::Queued),
        ("running", JobState::Interrupted),
        ("publishing", JobState::Interrupted),
        ("completed", JobState::Failed),
        ("failed", JobState::Failed),
        ("interrupted", JobState::Interrupted),
        ("cancelled", JobState::Cancelled),
        ("needsInput", JobState::NeedsInput),
        // これより新しい版の知らない状態は、動かさない。
        ("futureState", JobState::Failed),
    ];
    for (seq, (state, _)) in (1..).zip(&states) {
        add(state, seq, state);
    }
    // 処理中だった Job の一時成果物: 印が無いので、消さずに知らせる。
    let staging = dir.join("staged");
    std::fs::write(&staging, "途中").unwrap();
    old.execute(
        "UPDATE jobs SET staging_path = ?1 WHERE id = 'running'",
        [staging.to_string_lossy()],
    )
    .unwrap();

    let db = JobDb::open(&db_path).unwrap();
    let report = recover(&db).unwrap();
    assert_eq!(report.kept.len(), 1);
    assert!(staging.exists());
    for (id, want) in &states {
        assert_eq!(db.job(id).unwrap().unwrap().state, *want, "{id}");
    }
    drop(db);

    // 0.2.0 に戻す: 版が同じで、知っている列と状態だけで読める。列を並べた書き込みもできる。
    let version: u32 = old
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap();
    assert_eq!(version, 1);
    add("added", 100, "queued");

    let db = JobDb::open(&db_path).unwrap();
    assert_eq!(db.jobs().unwrap().len(), states.len() + 1);
    let added = db.job("added").unwrap().unwrap();
    assert_eq!((added.state, added.staging_id), (JobState::Queued, None));
    drop((db, old));
    std::fs::remove_dir_all(dir).unwrap();
}
