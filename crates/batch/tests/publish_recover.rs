//! 成果物の公開と起動時の回復（AT-019・AT-020, 16.33・16.34.15・16.35.6）。

use std::path::{Path, PathBuf};

use batch::{
    Fault, IdentityCheck, InputIdentity, JobDb, JobState, NewJob, publish, recover, stage_path,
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
    let published = publish(&db, &id, &staging, None).unwrap();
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

/// 出力先の同期が入出力の失敗なら、完了にしない。成果物は残し、場所を知らせる。
#[test]
fn 出力先の同期に失敗したら完了にしない() {
    let s = setup("sync-fails");
    let mut db = JobDb::open(&s.db_path).unwrap();
    let id = s.enqueue(&mut db);
    let staging = s.stage(&db, &id, "本番");
    let error = publish(&db, &id, &staging, Some(Fault::SyncFails)).unwrap_err();
    assert!(error.0.contains("会議.vdoc"), "{}", error.0);
    assert_eq!(db.job(&id).unwrap().unwrap().state, JobState::Publishing);
    assert_eq!(s.outputs(), vec!["会議.vdoc"], "一時成果物は残さない");
    // 次の起動で同期できれば完了にする。
    assert_eq!(recover(&db).unwrap().completed, vec![id.clone()]);
    assert_eq!(s.outputs(), vec!["会議.vdoc"]);
    let _ = std::fs::remove_dir_all(&s.root);
}

/// 写して公開する保存先で、写す途中に落ちた: 書きかけだけを消し、同じ名前で公開し直す。
#[test]
fn 途中まで写した公開先は消して公開し直す() {
    for cut in [1, 100, 70_000] {
        let s = setup(&format!("partial-{cut}"));
        let mut db = JobDb::open(&s.db_path).unwrap();
        let id = s.enqueue(&mut db);
        // 1 回の読み込みより大きい成果物で確かめる。
        let staging = s.stage(&db, &id, "本番");
        let mut whole = std::fs::read(&staging).unwrap();
        whole.extend((0..200_000u32).map(|n| n.to_le_bytes()[0]));
        std::fs::write(&staging, &whole).unwrap();
        let (sha, size) = batch::file_sha256(&staging).unwrap();
        let target = s.out.join("会議.vdoc");
        db.begin_publish(&id, &target.to_string_lossy(), size, &sha)
            .unwrap();
        std::fs::write(&target, &whole[..cut]).unwrap();
        assert_eq!(recover(&db).unwrap().completed, vec![id.clone()]);
        assert_eq!(s.outputs(), vec!["会議.vdoc"], "{cut}");
        assert_eq!(std::fs::read(&target).unwrap(), whole);
        let _ = std::fs::remove_dir_all(&s.root);
    }
}

/// 書きかけと見分けられないファイル・書きかけではないファイルは消さない。
#[test]
fn 書きかけと言い切れない公開先は消さない() {
    let s = setup("not-partial");
    let mut db = JobDb::open(&s.db_path).unwrap();
    let id = s.enqueue(&mut db);
    let staging = s.stage(&db, &id, "本番");
    let whole = std::fs::read(&staging).unwrap();
    let mut differs = whole[..100].to_vec();
    differs[99] ^= 1;
    let mut longer = whole.clone();
    longer.push(0);
    for (n, theirs) in [Vec::new(), differs, longer].into_iter().enumerate() {
        let id = if n == 0 {
            id.clone()
        } else {
            s.enqueue(&mut db)
        };
        let staging = if n == 0 {
            staging.clone()
        } else {
            s.stage(&db, &id, "本番")
        };
        let target = s.out.join(format!("別 {n}.vdoc"));
        std::fs::write(&target, &theirs).unwrap();
        let (sha, size) = batch::file_sha256(&staging).unwrap();
        db.begin_publish(&id, &target.to_string_lossy(), size, &sha)
            .unwrap();
        assert_eq!(recover(&db).unwrap().completed, vec![id.clone()]);
        assert_eq!(std::fs::read(&target).unwrap(), theirs, "{n}");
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
    let published = publish(&db, &id, &staging, None).unwrap();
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
