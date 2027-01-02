//! P0-2-01: `CoreHandle` の終了 → OS によるプロセスの強制終了 → 新しいプロセスでの復旧を
//! 実際の子プロセスで通す（`crate::child_process`）。
//!
//! 定期の編集ジャーナルの書き手を、終了の共有期限を越えて故障注入点で止める。
//! - `kill`: 書き手が止まったまま `CoreHandle::shutdown` が期限で戻る。プロジェクトのロックと
//!   最後の正常な世代を保ったまま OS に終了させ（Drop も後始末も走らない）、新しいプロセスが
//!   古いロックを取り戻し、復旧の候補を見つけ、所有者・世代・中身を確かめて戻し、保存する。
//! - `release`: 期限の後に書き手が終わると、手放した書き手より後の変更まで終了時に書かれ、
//!   それからロックが外れる（期限切れで変更を落とさない）。
//!
//! 待ち合わせは到達の印・イベント・ファイルの状態で行い、決まった時間の sleep に頼らない。

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use contract::{Command, CommandResult, CoreEvent, ProjectMetadataView, RecoveryKind};

use super::shutdown::SHUTDOWN_SCALE_MS;
use super::{CoreHandle, Services};
use crate::core::Core;
use crate::edit_journal as journal;
use crate::recognition::EngineAvailability;

const TEST: &str =
    "actor::restart_recovery_tests::shutdown_kill_restart_recovers_the_durable_edit_journal";
/// 定期の書き手が止まる点（primary の組が正常なときだけ通る＝2 回目の書き込みの最初の段）。
const PAUSE_AT: &str = "edit_journal.backup_snapshot";
/// 条件を待つ上限（遅い CI でも十分な長さ。待ち合わせ自体は条件で行う）。
const WAIT: Duration = Duration::from_secs(15);

struct App {
    handle: CoreHandle,
    events: mpsc::Receiver<CoreEvent>,
}

impl App {
    fn start(data_dir: &Path) -> Self {
        Self::start_with(data_dir, Duration::from_millis(20))
    }

    fn start_with(data_dir: &Path, journal_tick: Duration) -> Self {
        let handle = CoreHandle::spawn(Core::new(
            domain::TranscriptDocument::empty(domain::SampleRate::new(16_000).unwrap()),
            Vec::new(),
            Box::new(domain::testing::SequentialIdSource::default()),
        ));
        let (tx, events) = mpsc::channel();
        handle.subscribe(Box::new(move |event| tx.send(event.clone()).is_ok()));
        handle.attach(
            Services {
                data_dir: Some(data_dir.to_path_buf()),
                journal_tick: Some(journal_tick),
                ..Services::default()
            },
            EngineAvailability::Ready,
        );
        Self { handle, events }
    }

    fn run(&self, command: Command) {
        let label = format!("{command:?}");
        assert_eq!(
            self.handle.execute(command),
            CommandResult::Accepted,
            "{label}"
        );
    }

    fn describe(&self, text: &str) {
        self.run(Command::SetProjectMetadata {
            metadata: ProjectMetadataView {
                description: Some(text.into()),
                ..ProjectMetadataView::default()
            },
        });
    }

    /// `pick` が値を返すイベントまで待つ。
    fn wait_for<T>(&self, what: &str, mut pick: impl FnMut(&CoreEvent) -> Option<T>) -> T {
        let deadline = Instant::now() + WAIT;
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            let event = self
                .events
                .recv_timeout(left)
                .unwrap_or_else(|_| panic!("{what} が届きません"));
            if let Some(found) = pick(&event) {
                return found;
            }
        }
    }

    fn wait_project(&self, what: &str, mut ok: impl FnMut(&contract::ProjectView) -> bool) {
        self.wait_for(what, |event| match event {
            CoreEvent::ProjectChanged { project } if ok(project) => Some(()),
            _ => None,
        });
    }
}

fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = Instant::now() + WAIT;
    while !ok() {
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// 置き場の正常な記録（このプロセスから見えるもの）の説明。
fn journaled_description(recovery: &Path) -> Option<String> {
    let found = journal::scan(recovery, "never-skip");
    let item = found.first()?;
    item.meta.as_ref().ok()?;
    vdoc::open(&item.path).ok()?.metadata.description
}

fn paths(work: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let data = work.join("app-data");
    (data.join("recovery"), data, work.join("meeting.vdoc"))
}

/// 子: 保存したプロジェクトを編集し、定期の書き手を止め、その後も編集してから終了させる。
fn edit_then_shutdown(work: &Path) {
    // 終了の期限を縮める（比は本番と同じ。書き手は期限を越えて止まったまま）。
    SHUTDOWN_SCALE_MS.store(300, Ordering::Relaxed);
    let (recovery, data, vdoc) = paths(work);
    std::fs::write(work.join("pid"), std::process::id().to_string()).unwrap();
    let app = App::start(&data);
    app.run(Command::SaveAs {
        path: vdoc.to_string_lossy().into_owned(),
    });
    let saved = vdoc.to_string_lossy().into_owned();
    app.wait_project("保存の完了", |p| {
        !p.dirty && p.path.as_deref() == Some(&saved)
    });
    assert!(
        crate::lock::lock_path(&vdoc).is_file(),
        "保存したプロジェクトのロックを持つ"
    );

    app.describe("gen-1");
    wait_until("最初の世代が記録されない", || {
        journaled_description(&recovery).as_deref() == Some("gen-1")
    });

    // 2 回目の定期の書き込みが backup を取る前に止まる（記録の書き込みの直列を持ったまま）。
    app.describe("gen-2");
    let control = PathBuf::from(std::env::var_os(crate::fault::PAUSE_DIR_ENV).unwrap());
    wait_until("定期の書き手が止まる点に来ない", || {
        control.join("reached").exists()
    });
    // 止まった書き手の後の変更（終了時に書くべき最後の写し）。
    app.describe("gen-3");

    let started = Instant::now();
    app.handle.shutdown();
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "書き手が止まっていても shutdown は期限で戻る"
    );
    std::fs::write(work.join("shutdown-returned"), b"").unwrap();
    // 親が強制終了するか、書き手を続けさせて終わりを許すまで待つ。
    wait_until("親の指示が来ない", || work.join("exit").exists());
}

/// 子: 開いたプロジェクトを編集して保存し、保存の書き込みが止まったまま終了させる。
/// 定期の記録は走らせない（終了時の記録だけが保存中の変更を残せる）。
fn save_hang_then_shutdown(work: &Path) {
    SHUTDOWN_SCALE_MS.store(300, Ordering::Relaxed);
    let (_, data, vdoc) = paths(work);
    std::fs::write(work.join("pid"), std::process::id().to_string()).unwrap();
    let app = App::start_with(&data, Duration::from_secs(3600));
    let path = vdoc.to_string_lossy().into_owned();
    app.run(Command::OpenProject {
        path: path.clone(),
        discard_unsaved: None,
    });
    app.wait_project("開く", |p| {
        p.path.as_deref() == Some(&path) && p.read_only.is_none()
    });
    app.describe("unsaved");
    app.run(Command::Save);
    let control = PathBuf::from(std::env::var_os(crate::fault::PAUSE_DIR_ENV).unwrap());
    wait_until("保存の書き込みが止まる点に来ない", || {
        control.join("reached").exists()
    });
    app.handle.shutdown();
    std::fs::write(work.join("shutdown-returned"), b"").unwrap();
    wait_until("親の指示が来ない", || work.join("exit").exists());
}

/// 親: 子が開く .vdoc を用意する（別の置き場の `CoreHandle` で保存し、ロックを外して終える）。
fn prepare_saved_project(work: &Path) {
    let (_, _, vdoc) = paths(work);
    let app = App::start(&work.join("prepare-data"));
    let path = vdoc.to_string_lossy().into_owned();
    app.run(Command::SaveAs { path: path.clone() });
    app.wait_project("用意の保存", |p| {
        !p.dirty && p.path.as_deref() == Some(&path)
    });
    app.handle.shutdown();
    assert!(!crate::lock::lock_path(&vdoc).exists());
}

/// 子（新しいプロセス）: 古いロックを取り戻し、残った記録を見つけて確かめ、戻して保存する。
fn restart_and_recover(work: &Path, expected: &str) {
    restart_and_recover_until(work, expected, false);
}

/// `stop_after_apply`: 戻した直後（保存前）に印を置き、親に強制終了されるまで待つ。
/// その間は定期の記録を走らせない（元の記録だけが残る）。
fn restart_and_recover_until(work: &Path, expected: &str, stop_after_apply: bool) {
    let (recovery, data, vdoc) = paths(work);
    let previous_pid: u32 = std::fs::read_to_string(work.join("pid"))
        .unwrap()
        .parse()
        .unwrap();
    let opened = vdoc::open(&vdoc).expect("元の .vdoc は保存のまま読める");
    let project_id = opened.meta.project_id.to_string();

    let tick = if stop_after_apply {
        Duration::from_secs(3600)
    } else {
        Duration::from_millis(20)
    };
    let app = App::start_with(&data, tick);
    let candidates = app.wait_for("起動時の復旧の候補", |event| match event {
        CoreEvent::RecoveriesChanged { recoveries } if !recoveries.is_empty() => {
            Some(recoveries.clone())
        }
        _ => None,
    });
    assert_eq!(candidates.len(), 1, "残った編集の記録が 1 件");
    let candidate = &candidates[0];
    assert_eq!(candidate.kind, Some(RecoveryKind::Edits));
    assert_eq!(
        candidate.project_path.as_deref(),
        Some(vdoc.to_string_lossy().as_ref()),
        "元の .vdoc を指す"
    );

    // 所有者・世代・中身の一致（情報が指すハッシュと中身が同じ組）。
    let found = journal::scan(&recovery, "never-skip");
    assert_eq!(found.len(), 1);
    let meta = found[0].meta.clone().expect("正常な組が残る");
    assert_eq!(meta.pid, Some(previous_pid), "強制終了した実行の記録");
    assert_eq!(meta.project_id, project_id, "同じプロジェクトの記録");
    assert_eq!(meta.vdoc_path.as_deref(), Some(vdoc.as_path()));
    assert_eq!(
        meta.base_revision,
        opened.history.current.map(|id| id.to_string()),
        "保存した Revision が基準"
    );
    assert_eq!(
        found[0].path.to_string_lossy(),
        candidate.path,
        "一覧は確かめた組そのものを指す"
    );
    let snapshot = vdoc::open(&found[0].path).unwrap();
    assert_eq!(snapshot.metadata.description.as_deref(), Some(expected));

    // 死んだ実行のロックを取り戻して開く（読み取り専用にならない）。
    app.run(Command::OpenProject {
        path: vdoc.to_string_lossy().into_owned(),
        discard_unsaved: None,
    });
    app.wait_project("古いロックを取り戻して開く", |p| {
        p.path.as_deref() == Some(vdoc.to_string_lossy().as_ref()) && p.read_only.is_none()
    });

    app.run(Command::ApplyRecovery {
        recovery_id: candidate.id.clone(),
        discard_unsaved: None,
    });
    app.wait_project("記録の内容に戻る", |p| {
        p.dirty && p.metadata.description.as_deref() == Some(expected)
    });
    // 保存が永続化されるまで記録は残る。保存の後に片付ける。
    assert!(found[0].path.exists(), "保存前に記録を消さない");
    // 保存の故障注入点で止める指定があれば、保存の途中（永続化の前）で親に強制終了させる。
    if stop_after_apply && std::env::var_os(crate::fault::PAUSE_AT_ENV).is_none() {
        std::fs::write(work.join("applied"), b"").unwrap();
        wait_until("親が強制終了しない", || false);
    }
    app.run(Command::Save);
    app.wait_project("戻した内容の保存", |p| {
        !p.dirty && p.metadata.description.as_deref() == Some(expected)
    });
    wait_until("保存した後に記録が片付かない", || {
        journal::scan(&recovery, "never-skip").is_empty()
    });
    assert_eq!(
        vdoc::open(&vdoc).unwrap().metadata.description.as_deref(),
        Some(expected),
        "保存した .vdoc を開き直すと戻した内容"
    );
    app.handle.shutdown();
    assert!(
        !crate::lock::lock_path(&vdoc).exists(),
        "終了でロックを外す"
    );
}

/// 子: 保存の後・片付けの前に落ちた実行の記録を見つけ、元を上書きしない扱いを確かめ、
/// 片付けを再実行する。
fn after_save_restart(work: &Path) {
    let (recovery, data, vdoc) = paths(work);
    let saved = std::fs::read(&vdoc).unwrap();
    let app = App::start_with(&data, Duration::from_secs(3600));
    let candidates = app.wait_for("片付け前の記録", |event| match event {
        CoreEvent::RecoveriesChanged { recoveries } if !recoveries.is_empty() => {
            Some(recoveries.clone())
        }
        _ => None,
    });
    assert_eq!(candidates.len(), 1);
    let found = journal::scan(&recovery, "never-skip");
    let meta = found[0].meta.clone().expect("記録は完全な組");
    // 戻しても保存した内容を失わない: 元に重ねるのは記録が保存と同じ内容のときだけ。
    // 基準が変わっていれば新しいプロジェクトとして戻す（元を上書きしない）。
    if matches!(
        journal::restore_mode(&meta),
        journal::EditRestore::OverOriginal(_)
    ) {
        assert_eq!(
            vdoc::open(&found[0].path).unwrap().metadata,
            vdoc::open(&vdoc).unwrap().metadata,
            "元に重ねる記録は保存した内容と同じ"
        );
    }
    app.run(Command::DeleteRecovery {
        recovery_id: candidates[0].id.clone(),
    });
    assert!(
        journal::scan(&recovery, "never-skip").is_empty(),
        "片付けの再実行"
    );
    assert_eq!(
        std::fs::read(&vdoc).unwrap(),
        saved,
        "保存した .vdoc は変わらない"
    );
    app.handle.shutdown();
}

fn work_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "app-core-restart-recovery-{label}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// 子を終了の直後まで進める。戻り値は（子・ロック・記録の置き場）。
fn shut_down_child(label: &str) -> (crate::child_process::Child, PathBuf, PathBuf, PathBuf) {
    shut_down_child_in(work_dir(label), label, "edit", PAUSE_AT)
}

fn shut_down_child_in(
    work: PathBuf,
    label: &str,
    scenario: &str,
    pause_at: &str,
) -> (crate::child_process::Child, PathBuf, PathBuf, PathBuf) {
    let (recovery, _, vdoc) = paths(&work);
    let mut child = crate::child_process::spawn(TEST, scenario, &work, Some(pause_at));
    assert!(
        child.wait_reached(),
        "{label}: 定期の書き手が止まる点に来ない"
    );
    wait_until("子の shutdown が期限で戻らない", || {
        work.join("shutdown-returned").exists()
    });
    let lock = crate::lock::lock_path(&vdoc);
    assert!(
        lock.is_file(),
        "{label}: 書き手が終わっていない間はプロジェクトのロックを保つ"
    );
    (child, work, lock, recovery)
}

/// 記録の置き場の primary（.bak でないもの）の説明（動いている子の記録も読む）。
fn primary_description(recovery: &Path) -> Option<String> {
    let entry = std::fs::read_dir(recovery).ok()?.flatten().find(|e| {
        let path = e.path();
        path.extension().is_some_and(|ext| ext == "vdoc")
            && !path.with_extension("").to_string_lossy().ends_with(".bak")
    })?;
    // 中身と情報の組が揃ったもの（ハッシュが一致）だけを見る。書き込みの途中は None。
    journal::inspect(&entry.path()).ok()?;
    vdoc::open(&entry.path()).ok()?.metadata.description
}

/// 置き場に、説明が `text` の正常な記録（中身と情報の組が揃ったもの）があるか。
fn journal_with(recovery: &Path, text: &str) -> bool {
    std::fs::read_dir(recovery).is_ok_and(|entries| {
        entries.flatten().any(|e| {
            let path = e.path();
            path.extension().is_some_and(|ext| ext == "vdoc")
                && !path.with_extension("").to_string_lossy().ends_with(".bak")
                && journal::inspect(&path).is_ok()
                && vdoc::open(&path).is_ok_and(|o| o.metadata.description.as_deref() == Some(text))
        })
    })
}

/// 子（R-15）: 別のプロジェクト B を開いて未保存の編集を持ち、記録が書かれたら合図して、
/// 親の合図まで待ってから保存して終わる。
fn hold_other_project(work: &Path) {
    let (recovery, data, _) = paths(work);
    let b = work.join("b.vdoc").to_string_lossy().into_owned();
    let app = App::start(&data);
    app.run(Command::SaveAs { path: b.clone() });
    app.wait_project("B の保存", |p| !p.dirty && p.path.as_deref() == Some(&b));
    app.describe("from-b");
    wait_until("B の記録", || journal_with(&recovery, "from-b"));
    std::fs::write(work.join("b-ready"), b"").unwrap();
    wait_until("親の合図", || work.join("b-done").exists());
    app.run(Command::Save);
    app.wait_project("B の保存", |p| !p.dirty);
    app.handle.shutdown();
}

#[test]
fn shutdown_kill_restart_recovers_the_durable_edit_journal() {
    if let Some((scenario, work)) = crate::child_process::scenario() {
        match scenario.as_str() {
            "edit" => edit_then_shutdown(&work),
            "save-hang" => save_hang_then_shutdown(&work),
            "restart:unsaved" => restart_and_recover(&work, "unsaved"),
            "restart:gen-1" => restart_and_recover(&work, "gen-1"),
            "after-save-restart" => after_save_restart(&work),
            "apply-kill:gen-1" => restart_and_recover_until(&work, "gen-1", true),
            "restart:gen-3" => restart_and_recover(&work, "gen-3"),
            "hold-b" => hold_other_project(&work),
            other => panic!("unknown child scenario: {other}"),
        }
        return;
    }

    // kill: 書き手が止まったまま OS に終了させる。最後の正常な世代（gen-1）が残る。
    let (child, work, lock, recovery) = shut_down_child("kill");
    assert_eq!(
        primary_description(&recovery).as_deref(),
        Some("gen-1"),
        "止まった書き手は正常な世代を壊していない"
    );
    child.kill();
    assert!(
        lock.is_file(),
        "強制終了ではロックが残る（次の起動が取り戻す）"
    );
    // P0-01: 戻した直後（保存前）に強制終了しても、元の記録は完全なまま残り、
    // 次のプロセスが同じ記録を見つけ直して戻し、保存できる（二重適用しない）。
    let applying = crate::child_process::spawn(TEST, "apply-kill:gen-1", &work, None);
    wait_until("戻した印が来ない", || work.join("applied").exists());
    applying.kill();
    // P0-02: 戻した内容の保存が永続化される前に強制終了しても、元の .vdoc と記録は残り、
    // 次のプロセスが同じ記録から戻して保存できる。
    let before = std::fs::read(work.join("meeting.vdoc")).unwrap();
    let mut saving =
        crate::child_process::spawn(TEST, "apply-kill:gen-1", &work, Some("project.save_write"));
    assert!(saving.wait_reached(), "保存の書き込みが止まる点に来ない");
    saving.kill();
    assert_eq!(
        std::fs::read(work.join("meeting.vdoc")).unwrap(),
        before,
        "永続化前の強制終了で元の .vdoc は変わらない"
    );
    // P0-02: 保存が永続化された後・記録の片付けの前に強制終了する。保存した内容は残り、
    // 記録も残る。次のプロセスは元の .vdoc を上書きしない扱い（新しいプロジェクトとして戻す）
    // を選び、片付けを再実行できる。
    let mut saved = crate::child_process::spawn(
        TEST,
        "apply-kill:gen-1",
        &work,
        Some("edit_journal.after_save_cleanup"),
    );
    assert!(saved.wait_reached(), "保存の後の片付けの前に来ない");
    saved.kill();
    assert_eq!(
        vdoc::open(&work.join("meeting.vdoc"))
            .unwrap()
            .metadata
            .description
            .as_deref(),
        Some("gen-1"),
        "永続化した保存は残る"
    );
    crate::child_process::spawn(TEST, "after-save-restart", &work, None).wait_success();
    // 開かなかったので古いロックは残る。所有者が無いので取り戻せる。
    let owner = crate::lock::Owner::current();
    let crate::lock::Acquired::Owned(reclaimed) =
        crate::lock::acquire(&work.join("meeting.vdoc"), &owner)
    else {
        panic!("強制終了した実行のロックを取り戻せる");
    };
    crate::lock::release(&reclaimed, &owner);
    assert!(!lock.exists());
    let _ = std::fs::remove_dir_all(work);

    // release: 期限の後に書き手が終わると、その後の変更（gen-3）まで書いてからロックを外す。
    let (child, work, lock, recovery) = shut_down_child("release");
    child.release();
    wait_until("書き手が終わってもロックが外れない", || !lock.exists());
    assert_eq!(
        primary_description(&recovery).as_deref(),
        Some("gen-3"),
        "期限切れの書き手より後の変更も記録される"
    );
    std::fs::write(work.join("exit"), b"").unwrap();
    child.wait_success();
    crate::child_process::spawn(TEST, "restart:gen-3", &work, None).wait_success();
    assert!(!lock.exists());
    let _ = std::fs::remove_dir_all(work);

    // P0-2-02: 保存の書き込みが期限までに終わらない。保存中の変更を終了時に記録し、
    // 保存スレッドが .vdoc を後から置き換えうる間はロックを保持する。
    let work = work_dir("save-hang");
    prepare_saved_project(&work);
    let (child, work, lock, recovery) =
        shut_down_child_in(work, "save-hang", "save-hang", "project.save_write");
    // shutdown は期限で戻る。終了スレッドはその後も最後の記録を書き続ける（プロセスは生きている）。
    wait_until(
        "保存が終わらないまま終えるときは、保存中の変更を記録する",
        || primary_description(&recovery).as_deref() == Some("unsaved"),
    );
    child.kill();
    crate::child_process::spawn(TEST, "restart:unsaved", &work, None).wait_success();
    assert!(!lock.exists());
    let _ = std::fs::remove_dir_all(work);
}

/// P1-01: 同じアプリ管理領域を使う 2 つの実行が別々のプロジェクトを編集しても、記録は
/// 混ざらず、相手が開いているプロジェクトは読み取り専用で開く（二重の書き手にならない）。
#[test]
fn two_instances_keep_projects_and_journals_independent() {
    let work = work_dir("two-instances");
    let data = work.join("app-data");
    let recovery = data.join("recovery");
    let (a, b) = (App::start(&data), App::start(&data));
    let (pa, pb) = (work.join("a.vdoc"), work.join("b.vdoc"));
    for (app, path) in [(&a, &pa), (&b, &pb)] {
        let path = path.to_string_lossy().into_owned();
        app.run(Command::SaveAs { path: path.clone() });
        app.wait_project("保存", |p| !p.dirty && p.path.as_deref() == Some(&path));
    }
    a.describe("from-a");
    b.describe("from-b");
    wait_until("両方の記録が書かれない", || {
        let mut found: Vec<_> = journal::scan(&recovery, "never-skip")
            .into_iter()
            .filter_map(|item| {
                item.meta.ok()?;
                vdoc::open(&item.path).ok()?.metadata.description
            })
            .collect();
        found.sort();
        found == ["from-a", "from-b"]
    });

    // b が a のプロジェクトを開くと読み取り専用（a がロックを持つ）。
    b.run(Command::Save);
    b.wait_project("b の保存", |p| !p.dirty);
    let a_path = pa.to_string_lossy().into_owned();
    b.run(Command::OpenProject {
        path: a_path.clone(),
        discard_unsaved: None,
    });
    b.wait_project("読み取り専用で開く", |p| {
        p.path.as_deref() == Some(&a_path) && p.read_only.is_some()
    });
    a.handle.shutdown();
    b.handle.shutdown();
    let _ = std::fs::remove_dir_all(work);
}

/// P1-03: 起動・編集・終了を繰り返しても、スレッドが増え続けない（Linux の /proc で数える。
/// 他の試験のスレッドに左右されないよう子プロセスで測る）。
#[test]
fn repeated_start_edit_shutdown_does_not_leak_threads() {
    const LEAK_TEST: &str =
        "actor::restart_recovery_tests::repeated_start_edit_shutdown_does_not_leak_threads";
    let threads = || std::fs::read_dir("/proc/self/task").map_or(0, Iterator::count);
    if let Some((_, work)) = crate::child_process::scenario() {
        let data = work.join("app-data");
        let cycle = |n: usize| {
            let app = App::start(&data);
            app.describe(&format!("cycle-{n}"));
            app.handle.shutdown();
        };
        for n in 0..3 {
            cycle(n);
        }
        // 周期の合図のスレッドは次の合図で終わる。落ち着くのを待ってから基準を取る。
        std::thread::sleep(Duration::from_millis(200));
        let baseline = threads();
        // 長時間の負荷試験は VDOC_STRESS_CYCLES で周期数を増やす（既定 20）。
        let cycles: usize = std::env::var("VDOC_STRESS_CYCLES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(20);
        let rss_kb = || {
            std::fs::read_to_string("/proc/self/status")
                .ok()
                .and_then(|s| {
                    s.lines()
                        .find(|l| l.starts_with("VmRSS:"))
                        .and_then(|l| l.split_whitespace().nth(1)?.parse::<u64>().ok())
                })
                .unwrap_or(0)
        };
        let rss_before = rss_kb();
        for n in 3..3 + cycles {
            cycle(n);
        }
        std::thread::sleep(Duration::from_millis(200));
        let after = threads();
        let names: Vec<String> = std::fs::read_dir("/proc/self/task")
            .unwrap()
            .flatten()
            .filter_map(|t| std::fs::read_to_string(t.path().join("comm")).ok())
            .map(|n| n.trim().to_owned())
            .collect();
        assert!(
            after <= baseline + 4,
            "スレッドが増え続ける: {baseline} → {after}: {names:?}"
        );
        // 周期数に比例して記憶域が増えない（1周期あたり 64 KiB 未満 + 固定 32 MiB）。
        let rss_after = rss_kb();
        let allowed = rss_before + 32 * 1024 + 64 * cycles as u64;
        assert!(
            rss_after <= allowed,
            "記憶域が増え続ける: {rss_before} KiB → {rss_after} KiB ({cycles} 周期)"
        );
        return;
    }
    if !Path::new("/proc/self/task").is_dir() {
        return;
    }
    let work = work_dir("thread-leak");
    crate::child_process::spawn(LEAK_TEST, "leak", &work, None).wait_success();
    let _ = std::fs::remove_dir_all(work);
}

/// P1-04: 実際の書き込み失敗（置き場がディレクトリでなくなる）を Actor の書き手が受け、
/// 置き場が戻った後の周期で同じ変更を書き直す。
#[test]
fn actor_rewrites_the_journal_after_a_real_write_failure() {
    let work = work_dir("real-write-failure");
    let (recovery, data, _) = paths(&work);
    let app = App::start(&data);
    let written = |recovery: &Path| -> Option<String> {
        std::fs::read_dir(recovery)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name().is_some_and(|n| {
                    let n = n.to_string_lossy();
                    n.ends_with(".vdoc") && !n.ends_with(".bak.vdoc") && !n.starts_with('.')
                })
            })
            .find_map(|p| vdoc::open(&p).ok()?.metadata.description)
    };
    wait_until("置き場が作られる", || recovery.is_dir());
    std::fs::remove_dir_all(&recovery).unwrap();
    std::fs::write(&recovery, b"not a directory").unwrap();
    app.describe("after-failure");
    let notice = |code: &'static str| {
        move |event: &CoreEvent| match event {
            CoreEvent::Notice { code: c, .. } if c == code => Some(()),
            _ => None,
        }
    };
    app.wait_for("書けないことの通知", notice("editJournalFailed"));
    // 4 回失敗するまで事実で待ち、失敗の間隔が周期（20 ms）の 1・2・4 倍以上に広がっていることを
    // 確かめる（下限だけを見るので、CI が遅くても結果は変わらない。固定の待ち時間なし, R-25）。
    wait_until("書き込みが 4 回失敗する", || {
        super::edit_journal::failed_writes::count_under(&recovery) >= 4
    });
    let times = super::edit_journal::failed_writes::times_under(&recovery);
    for (k, pair) in times.windows(2).take(3).enumerate() {
        let gap = pair[1] - pair[0];
        let floor = Duration::from_millis(20) * (1 << k);
        assert!(
            gap >= floor,
            "{k} 回目の後の間隔 {gap:?} が {floor:?} より短い"
        );
    }
    assert!(recovery.is_file(), "失敗中に置き場が置き換わってはいけない");
    std::fs::remove_file(&recovery).unwrap();
    std::fs::create_dir_all(&recovery).unwrap();
    wait_until("置き場が戻った後の周期で書き直す", || {
        written(&recovery).as_deref() == Some("after-failure")
    });
    app.wait_for("再開の通知", notice("editJournalRecovered"));
    app.handle.shutdown();
    let _ = std::fs::remove_dir_all(work);
}

/// 2 つの実行から同じ .vdoc を同時に開き（ロックの取得を競わせる）、それぞれが読み取り専用かを返す。
fn open_concurrently(apps: &[App; 2], path: &str) -> Vec<bool> {
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|s| {
        for handle in apps.iter().map(|app| &app.handle) {
            let barrier = &barrier;
            s.spawn(move || {
                barrier.wait();
                let result = handle.execute(Command::OpenProject {
                    path: path.to_owned(),
                    discard_unsaved: None,
                });
                assert_eq!(result, CommandResult::Accepted);
            });
        }
    });
    apps.iter()
        .map(|app| {
            app.wait_for("開いた結果", |event| match event {
                CoreEvent::ProjectChanged { project } if project.path.as_deref() == Some(path) => {
                    Some(project.read_only.is_some())
                }
                _ => None,
            })
        })
        .collect()
}

/// P1-01（R-01）: 同じプロジェクトを 2 つの実行が**同時に**開いて書き手を取り合う。
/// 毎周期、書き手はちょうど 1 つ。もう片方の保存は拒否され、ファイルのバイト列は変わらない。
/// 書き手を終えると、残った側が開き直して書き手を引き継げる。`VDOC_STRESS_CYCLES` で周期数を増やす（既定 5）。
#[test]
fn contended_project_has_exactly_one_writer_when_opened_concurrently() {
    let work = work_dir("contended");
    let data = work.join("app-data");
    let project = work.join("shared.vdoc");
    let path = project.to_string_lossy().into_owned();
    {
        let first = App::start(&data);
        first.run(Command::SaveAs { path: path.clone() });
        first.wait_project("最初の保存", |p| {
            !p.dirty && p.path.as_deref() == Some(&path)
        });
        first.handle.shutdown();
    }
    let cycles: usize = std::env::var("VDOC_STRESS_CYCLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);
    let open = |app: &App| {
        app.run(Command::OpenProject {
            path: path.clone(),
            discard_unsaved: None,
        });
    };
    for n in 0..cycles {
        let apps = [App::start(&data), App::start(&data)];
        let read_only = open_concurrently(&apps, &path);
        assert_eq!(
            read_only.iter().filter(|r| !**r).count(),
            1,
            "周期 {n}: 書き手はちょうど 1 つ: {read_only:?}"
        );
        let (writer, reader) = if read_only[0] {
            (&apps[1], &apps[0])
        } else {
            (&apps[0], &apps[1])
        };
        let before = std::fs::read(&project).unwrap();
        // 読み取り専用の側は、編集しても保存できない（拒否が返る）。
        let _ = reader.handle.execute(Command::SetProjectMetadata {
            metadata: ProjectMetadataView {
                description: Some("must-not-be-written".into()),
                ..ProjectMetadataView::default()
            },
        });
        assert_ne!(
            reader.handle.execute(Command::Save),
            CommandResult::Accepted,
            "周期 {n}: 読み取り専用の保存が受理された"
        );
        assert_eq!(
            std::fs::read(&project).unwrap(),
            before,
            "周期 {n}: ファイルが変わった"
        );
        // 書き手は保存できる。
        let text = format!("cycle-{n}");
        writer.describe(&text);
        writer.run(Command::Save);
        writer.wait_project("保存", |p| !p.dirty);
        // 書き手を終えると、残った側が開き直して書き手を引き継ぐ。
        let [a, b] = apps;
        let (writer, reader) = if read_only[0] { (b, a) } else { (a, b) };
        writer.handle.shutdown();
        open(&reader);
        reader.wait_project("引き継いだ書き手", |p| {
            p.path.as_deref() == Some(&path) && p.read_only.is_none()
        });
        reader.handle.shutdown();
        assert!(
            !crate::lock::lock_path(&project).exists(),
            "周期 {n}: 終了後に占有印が残った"
        );
        assert_eq!(
            vdoc::open(&project)
                .unwrap()
                .metadata
                .description
                .as_deref(),
            Some(text.as_str())
        );
    }
    let _ = std::fs::remove_dir_all(work);
}

/// P1-01（R-02）: 別々のプロジェクトを 2 つの実行が同時に保存・終了しても、占有印・記録・中身が
/// 混ざらない。保存済みなら復旧の記録も残らない。
#[test]
fn parallel_projects_stay_independent_across_concurrent_saves_and_shutdowns() {
    let work = work_dir("parallel-projects");
    let data = work.join("app-data");
    let recovery = data.join("recovery");
    let paths = [work.join("a.vdoc"), work.join("b.vdoc")];
    let cycles: usize = std::env::var("VDOC_STRESS_CYCLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);
    for n in 0..cycles {
        let apps = [App::start(&data), App::start(&data)];
        std::thread::scope(|s| {
            for (i, (app, path)) in apps.iter().zip(&paths).enumerate() {
                let handle = &app.handle;
                s.spawn(move || {
                    let path = path.to_string_lossy().into_owned();
                    let command = if n == 0 {
                        Command::SaveAs { path }
                    } else {
                        Command::OpenProject {
                            path,
                            discard_unsaved: None,
                        }
                    };
                    assert_eq!(handle.execute(command), CommandResult::Accepted, "{i}");
                });
            }
        });
        for (app, path) in apps.iter().zip(&paths) {
            let path = path.to_string_lossy().into_owned();
            app.wait_project("書き手として開く", |p| {
                p.path.as_deref() == Some(&path) && p.read_only.is_none() && !p.dirty
            });
        }
        for (i, app) in apps.iter().enumerate() {
            app.describe(&format!("{i}-{n}"));
        }
        std::thread::scope(|s| {
            for app in &apps {
                let handle = &app.handle;
                s.spawn(move || assert_eq!(handle.execute(Command::Save), CommandResult::Accepted));
            }
        });
        for app in &apps {
            app.wait_project("保存", |p| !p.dirty);
        }
        let [a, b] = apps;
        std::thread::scope(|s| {
            s.spawn(move || a.handle.shutdown());
            s.spawn(move || b.handle.shutdown());
        });
        for (i, path) in paths.iter().enumerate() {
            assert!(
                !crate::lock::lock_path(path).exists(),
                "周期 {n}: 占有印 {i}"
            );
            assert_eq!(
                vdoc::open(path).unwrap().metadata.description,
                Some(format!("{i}-{n}")),
                "周期 {n}: 中身が混ざった"
            );
        }
        assert!(
            journal::scan(&recovery, "never-skip").is_empty(),
            "周期 {n}: 保存済みなのに記録が残った"
        );
    }
    let _ = std::fs::remove_dir_all(work);
}

/// R-16: 2 つの**別プロセス**が、取得の直前で揃ってから同じ .vdoc のロックを取り合う。
/// 書き手はちょうど 1 つで、その終了後は別のプロセス（親）が取り直せる。
#[test]
fn two_processes_racing_for_the_same_lock_get_exactly_one_writer() {
    const LOCK_TEST: &str = "actor::restart_recovery_tests::two_processes_racing_for_the_same_lock_get_exactly_one_writer";
    if let Some((name, work)) = crate::child_process::scenario() {
        let vdoc = work.join("shared.vdoc");
        std::fs::write(work.join(format!("{name}.ready")), b"").unwrap();
        wait_until("開始の合図", || work.join("go").exists());
        let acquired = crate::lock::acquire(&vdoc, &crate::lock::Owner::current());
        let owned = matches!(acquired, crate::lock::Acquired::Owned(_));
        std::fs::write(
            work.join(format!("{name}.result")),
            if owned { "owned" } else { "read-only" },
        )
        .unwrap();
        wait_until("終わりの合図", || work.join("done").exists());
        if let crate::lock::Acquired::Owned(lock) = acquired {
            crate::lock::release(&lock, &crate::lock::Owner::current());
        }
        return;
    }
    let cycles: usize = std::env::var("VDOC_STRESS_CYCLES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(3);
    for n in 0..cycles {
        let work = work_dir(&format!("lock-race-{n}"));
        let vdoc = work.join("shared.vdoc");
        std::fs::write(&vdoc, b"fixture").unwrap();
        let children =
            ["a", "b"].map(|name| crate::child_process::spawn(LOCK_TEST, name, &work, None));
        wait_until("両方の子が揃う", || {
            ["a", "b"]
                .iter()
                .all(|name| work.join(format!("{name}.ready")).exists())
        });
        std::fs::write(work.join("go"), b"").unwrap();
        // 作られた直後のまだ空のファイルは、結果が無いものとして待つ。
        let read = |name: &str| {
            std::fs::read_to_string(work.join(format!("{name}.result")))
                .ok()
                .filter(|result| !result.is_empty())
        };
        wait_until("両方の結果", || {
            read("a").is_some() && read("b").is_some()
        });
        let results = [read("a").unwrap(), read("b").unwrap()];
        assert_eq!(
            results.iter().filter(|r| *r == "owned").count(),
            1,
            "周期 {n}: 書き手はちょうど 1 つ: {results:?}"
        );
        std::fs::write(work.join("done"), b"").unwrap();
        for child in children {
            child.wait_success();
        }
        let me = crate::lock::Owner::current();
        let crate::lock::Acquired::Owned(lock) = crate::lock::acquire(&vdoc, &me) else {
            panic!("周期 {n}: 書き手の終了後に取り直せない");
        };
        crate::lock::release(&lock, &me);
        let _ = std::fs::remove_dir_all(work);
    }
}

/// R-15: A（強制終了で記録と古い占有印が残った）の復旧・保存・片付けを、別プロセスの B が
/// 未保存の編集と記録を持ったまま動いている間に行う。A の片付けは B の記録に触れず、
/// B の記録は A の復旧の候補に出ず、その後の B の保存・終了で B の記録も片付く。
#[test]
fn recovering_one_project_leaves_a_live_other_project_and_its_journal_intact() {
    if crate::child_process::scenario().is_some() {
        return;
    }
    let (child, work, lock, recovery) = shut_down_child("cross-project");
    child.kill();
    assert!(lock.is_file(), "A の古い占有印が残る");
    let holder = crate::child_process::spawn(TEST, "hold-b", &work, None);
    wait_until("B が記録を書く", || work.join("b-ready").exists());
    // A を別プロセスで復旧する（候補は A の 1 件だけ。B は動いているので出ない）。
    crate::child_process::spawn(TEST, "restart:gen-1", &work, None).wait_success();
    assert!(!lock.exists(), "A の復旧後に A の占有印が片付く");
    assert!(
        journal_with(&recovery, "from-b"),
        "A の片付けが B の記録を消した"
    );
    assert!(
        crate::lock::lock_path(&work.join("b.vdoc")).is_file(),
        "B の占有印は B が持ち続ける"
    );
    std::fs::write(work.join("b-done"), b"").unwrap();
    holder.wait_success();
    assert!(
        journal::scan(&recovery, "never-skip").is_empty(),
        "両方の保存・終了の後に記録が残った"
    );
    assert!(!crate::lock::lock_path(&work.join("b.vdoc")).exists());
    assert_eq!(
        vdoc::open(&work.join("b.vdoc"))
            .unwrap()
            .metadata
            .description
            .as_deref(),
        Some("from-b")
    );
    let _ = std::fs::remove_dir_all(work);
}

/// R-21: 実際の起動経路（CoreHandle の起動 → 検査のスレッド → RecoveriesChanged）で、
/// 別プロセスが残した記録 200・500 件が目標時間内に全件届く。起動直後に終了しても
/// 検査は打ち切られ、終了後に候補が届かない。
#[test]
fn startup_path_delivers_hundreds_of_recovery_candidates_within_the_slo() {
    for (n, limit) in [
        (200_u64, Duration::from_secs(1)),
        (500, Duration::from_secs(3)),
    ] {
        let work = work_dir(&format!("startup-scan-{n}"));
        let data = work.join("app-data");
        let recovery = data.join("recovery");
        std::fs::create_dir_all(&recovery).unwrap();
        journal::crash_tests::write_foreign_journals(&recovery, n);
        // 混んだ CI の一度きりの揺れは許すが、劣化は見逃さない: 3 回中 2 回が目標内であること。
        let mut times = Vec::new();
        for _ in 0..3 {
            let started = Instant::now();
            let app = App::start(&data);
            let count = app.wait_for("起動時の候補", |event| match event {
                CoreEvent::RecoveriesChanged { recoveries } if !recoveries.is_empty() => {
                    Some(recoveries.len())
                }
                _ => None,
            });
            let elapsed = started.elapsed();
            eprintln!("起動経路の検査 {n} 件: {elapsed:?}");
            assert_eq!(count, usize::try_from(n).unwrap());
            app.handle.shutdown();
            times.push(elapsed);
            if times.iter().filter(|t| **t < limit).count() >= 2 {
                break;
            }
        }
        assert!(
            times.iter().filter(|t| **t < limit).count() >= 2,
            "{n} 件: {times:?}（目標 {limit:?}、3 回中 2 回）"
        );

        // 起動直後に終了: 検査は打ち切られ、終了の後に候補は届かない。
        let app = App::start(&data);
        app.handle.shutdown();
        let late = app.events.recv_timeout(Duration::from_millis(300));
        assert!(
            !matches!(late, Ok(CoreEvent::RecoveriesChanged { .. })),
            "終了後に候補が届いた"
        );
        let _ = std::fs::remove_dir_all(work);
    }
}

/// 置き場の正常な記録（.bak・一時ファイル以外）の説明。
fn written_description(recovery: &Path) -> Option<String> {
    std::fs::read_dir(recovery)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name().is_some_and(|n| {
                let n = n.to_string_lossy();
                n.ends_with(".vdoc") && !n.ends_with(".bak.vdoc") && !n.starts_with('.')
            })
        })
        .find_map(|p| vdoc::open(&p).ok()?.metadata.description)
}

fn notice_code(event: &CoreEvent) -> Option<String> {
    match event {
        CoreEvent::Notice { code, .. } => Some(code.clone()),
        _ => None,
    }
}

/// D-01: 記録が書けず再試行を待っている間に、永続化を確認できた保存をすると、その記録ファイルの
/// 待ちは消え、次の編集の記録は古い待ちに遅らされない。
#[test]
fn durable_save_clears_the_stale_journal_backoff() {
    let work = work_dir("save-clears-backoff");
    let (recovery, data, vdoc) = paths(&work);
    let app = App::start(&data);
    let path = vdoc.to_string_lossy().into_owned();
    app.run(Command::SaveAs { path: path.clone() });
    app.wait_project("保存", |p| !p.dirty && p.path.as_deref() == Some(&path));
    wait_until("置き場が作られる", || recovery.is_dir());
    std::fs::remove_dir_all(&recovery).unwrap();
    std::fs::write(&recovery, b"not a directory").unwrap();
    app.describe("before-save");
    wait_until("書き込みが 2 回失敗する", || {
        super::edit_journal::failed_writes::count_under(&recovery) >= 2
    });
    // 置き場はファイルのまま保存する（保存先は別の場所。記録の再試行とは競わない）。
    app.run(Command::Save);
    app.wait_project("保存", |p| !p.dirty);
    wait_until("保存の後に待ちが消える", || {
        super::edit_journal::failed_writes::cleared_under(&recovery) == 1
    });
    std::fs::remove_file(&recovery).unwrap();
    std::fs::create_dir_all(&recovery).unwrap();
    app.describe("after-save");
    wait_until("次の編集の記録が書かれる", || {
        written_description(&recovery).as_deref() == Some("after-save")
    });
    app.handle.shutdown();
    let _ = std::fs::remove_dir_all(work);
}

/// E-01: 書き手の起動に失敗しても、I/O の失敗と同じく 1 回だけ知らせて間隔を空けて再試行し、
/// 起動できたら記録を書いて再開を知らせる。
#[test]
fn writer_spawn_failure_is_notified_once_backed_off_and_recovers() {
    let work = work_dir("spawn-failure");
    let (recovery, data, _) = paths(&work);
    super::edit_journal::failed_writes::fail_spawns_under(&recovery, 3);
    let app = App::start(&data);
    app.describe("after-spawn-failures");
    let mut codes = Vec::new();
    app.wait_for("再開の通知", |event| {
        let code = notice_code(event)?;
        codes.push(code.clone());
        (code == "editJournalRecovered").then_some(())
    });
    assert_eq!(
        codes.iter().filter(|c| *c == "editJournalFailed").count(),
        1,
        "失敗の通知は 1 回だけ: {codes:?}"
    );
    let times = super::edit_journal::failed_writes::times_under(&recovery);
    assert_eq!(times.len(), 3, "起動の失敗 3 回が共通の失敗処理を通る");
    for (k, pair) in times.windows(2).enumerate() {
        let floor = Duration::from_millis(20) * (1 << k);
        assert!(pair[1] - pair[0] >= floor, "{k} 回目の後の間隔が短い");
    }
    wait_until("記録が書かれる", || {
        written_description(&recovery).as_deref() == Some("after-spawn-failures")
    });
    app.handle.shutdown();
    let _ = std::fs::remove_dir_all(work);
}

/// 開き直すと変更回数は 0 に戻る。前に記録した回数と同じになっても、最初の編集を記録する
/// （同じ文書 ID を持つファイルの写しを続けて開いたときも同じ）。
#[test]
fn reopening_the_same_document_journals_its_first_edit_again() {
    let work = work_dir("reopen-journal");
    prepare_saved_project(&work);
    let (recovery, data, vdoc) = paths(&work);
    let path = vdoc.to_string_lossy().into_owned();
    let app = App::start(&data);
    for text in ["first", "second"] {
        app.run(Command::OpenProject {
            path: path.clone(),
            discard_unsaved: None,
        });
        app.wait_project("開く", |p| {
            p.path.as_deref() == Some(&path) && p.read_only.is_none()
        });
        app.describe(text);
        wait_until("編集の記録が書かれない", || {
            journaled_description(&recovery).as_deref() == Some(text)
        });
        app.run(Command::NewProject {
            discard_unsaved: Some(true),
        });
        wait_until("記録が片付かない", || {
            journaled_description(&recovery).is_none()
        });
    }
    app.handle.shutdown();
    let _ = std::fs::remove_dir_all(&work);
}
