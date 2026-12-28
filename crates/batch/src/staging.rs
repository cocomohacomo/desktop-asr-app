//! 一時成果物の片付け。消すのは、自分が書いたファイルと確かめられたときだけ。
//!
//! 一時成果物の名前が記録にあっても、今そこにあるファイルが自分のものとは限らない（終わった後や落ちた後に、
//! ほかのアプリや利用者が置き換えたかもしれない）。中身が同じでも同じ。確かめられないファイルは残して知らせる。

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::Job;
use crate::identity::stamp;

/// 動かした先のファイル名（[`workspace`] の中）。
const ASIDE: &str = "staged";

/// [`discard_staging`] の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Discarded {
    /// 消した、または始めから無い。
    Gone,
    /// 自分のものと確かめられないファイルがあるので残した（その場所）。
    Kept(PathBuf),
    /// 消せない（今の場所と理由）。
    Failed(PathBuf, String),
    /// 前の片付けで移したファイルと今のファイルなど、2 つ以上が残った。
    Several(Vec<Discarded>),
}

impl Discarded {
    /// 残ったものを合わせる。
    fn and(self, other: Self) -> Self {
        match (self, other) {
            (Self::Gone, one) | (one, Self::Gone) => one,
            (Self::Several(mut all), one) => {
                all.push(one);
                Self::Several(all)
            }
            (one, other) => Self::Several(vec![one, other]),
        }
    }

    /// 利用者に知らせること（消したなら無い）。残ったものすべての場所を示す。
    pub fn note(&self) -> Option<String> {
        match self {
            Self::Gone => None,
            Self::Kept(path) => Some(format!(
                "一時ファイル {} は、このアプリが作ったものと確かめられないため残しました。要らなければ消してください。",
                path.display()
            )),
            Self::Failed(path, reason) => Some(format!(
                "一時ファイル {} を消せません（{reason}）。要らなければ消してください。",
                path.display()
            )),
            Self::Several(all) => Some(all.iter().filter_map(Self::note).collect()),
        }
    }
}

/// 片付けの途中の地点（試験で、割り込みと強制終了を起こす）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// 自分のものと確かめた直後。
    Checked,
    /// 動かす先のフォルダを作った直後。
    Prepared,
    /// 動かした直後（もう一度確かめる前）。
    Moved,
    /// もう一度確かめた直後（消す・元へ戻す前）。
    Rechecked,
    /// 消した・元へ戻した直後（フォルダが残っている）。
    Settled,
}

/// Job の一時成果物を消す。前の片付けの途中で強制終了して残ったものも片付ける。
pub fn discard_staging(job: &Job) -> Discarded {
    discard(job, &mut |_| false)
}

/// `stop` が true を返した地点で、何も片付けずに止める（試験用。強制終了の代わり）。
fn discard(job: &Job, stop: &mut dyn FnMut(Step) -> bool) -> Discarded {
    let Some(staging) = job.staging_path.as_deref().map(Path::new) else {
        return Discarded::Gone;
    };
    let mut left = Discarded::Gone;
    for workspace in leftovers(job, staging) {
        left = left.and(clear(job, &workspace, staging, stop));
    }
    let failed = |e: &std::io::Error| Discarded::Failed(staging.to_path_buf(), e.to_string());
    match std::fs::symlink_metadata(staging) {
        Err(e) if e.kind() == ErrorKind::NotFound => return left,
        Err(e) => return left.and(failed(&e)),
        Ok(_) => {}
    }
    if !is_ours(job, staging) {
        return left.and(Discarded::Kept(staging.to_path_buf()));
    }
    if stop(Step::Checked) {
        return stopped(staging);
    }
    // 確かめてから消すまでに置き換えられても消さないよう、ほかから使われない場所に移してから
    // もう一度確かめる。
    let workspace = match workspace(job, staging) {
        Ok(workspace) => workspace,
        Err(e) => return left.and(failed(&e)),
    };
    if stop(Step::Prepared) {
        return stopped(staging);
    }
    // 作ったばかりの専用のフォルダの中なので、上書きするものは無い（上書きしない名前の変更は、
    // 使えないファイルシステムがある）。
    if let Err(e) = std::fs::rename(staging, workspace.join(ASIDE)) {
        let _ = std::fs::remove_dir(&workspace);
        return if e.kind() == ErrorKind::NotFound {
            left
        } else {
            left.and(failed(&e))
        };
    }
    if stop(Step::Moved) {
        return stopped(staging);
    }
    left.and(clear(job, &workspace, staging, stop))
}

fn stopped(staging: &Path) -> Discarded {
    Discarded::Failed(staging.to_path_buf(), "障害注入".into())
}

/// `workspace` に移したファイルを、自分のものなら消し、そうでなければ元の名前へ戻す。
/// フォルダは空になったときだけ消す（中身ごとは消さない）。
fn clear(
    job: &Job,
    workspace: &Path,
    staging: &Path,
    stop: &mut dyn FnMut(Step) -> bool,
) -> Discarded {
    let aside = workspace.join(ASIDE);
    let ours = is_ours(job, &aside);
    if stop(Step::Rechecked) {
        return stopped(staging);
    }
    let result = if ours {
        match std::fs::remove_file(&aside) {
            Ok(()) => Discarded::Gone,
            Err(e) => Discarded::Failed(put_back(&aside, staging), e.to_string()),
        }
    } else {
        match std::fs::symlink_metadata(&aside) {
            Err(e) if e.kind() == ErrorKind::NotFound => Discarded::Gone,
            Err(e) => Discarded::Failed(aside, e.to_string()),
            Ok(_) => Discarded::Kept(put_back(&aside, staging)),
        }
    };
    if stop(Step::Settled) {
        return stopped(staging);
    }
    let _ = std::fs::remove_dir(workspace);
    result
}

/// 書き終えたときの印と同じか、公開先と同じファイル（ハードリンク）。後者は名前が 1 つ減るだけ。
fn is_ours(job: &Job, path: &Path) -> bool {
    let Some(now) = stamp(path) else {
        return false;
    };
    job.staging_id.as_ref() == Some(&now)
        || job
            .output_path
            .as_ref()
            .is_some_and(|target| same_file::is_same_file(path, target).unwrap_or(false))
}

fn parent(staging: &Path) -> &Path {
    staging
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// 動かす先のフォルダの名前の始まり。強制終了で残っても、どの Job のものか分かる。
fn workspace_prefix(job: &Job) -> String {
    format!(".{}.discard-", job.id)
}

/// 一時成果物と同じ場所（同じボリューム）に作る、専用のフォルダ。
/// Unix ではほかの利用者から使えない（作成時から 0700）。Windows では出力先の権限を引き継ぐ。
fn workspace(job: &Job, staging: &Path) -> std::io::Result<PathBuf> {
    let prefix = workspace_prefix(job);
    let mut builder = tempfile::Builder::new();
    builder.prefix(&prefix);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }
    // 中身ごと消す後始末は使わない（元へ戻せなかったファイルを失わない）。
    Ok(builder.tempdir_in(parent(staging))?.keep())
}

/// 前の片付けの途中で強制終了して残ったフォルダ。フォルダを読めなければ探さない（害は無い）。
/// 同じ名前のフォルダをほかの利用者が作っていても、消すのは自分のものと確かめたファイルだけ。
fn leftovers(job: &Job, staging: &Path) -> Vec<PathBuf> {
    let prefix = workspace_prefix(job);
    let Ok(entries) = std::fs::read_dir(parent(staging)) else {
        return Vec::new();
    };
    entries
        .flatten()
        .filter(|entry| {
            entry.file_name().to_string_lossy().starts_with(&prefix)
                && entry.file_type().is_ok_and(|kind| kind.is_dir())
        })
        .map(|entry| entry.path())
        .collect()
}

/// 元の名前へ戻す。その間に同じ名前のファイルができていれば上書きせず、移した先に残す。今の場所を返す。
fn put_back(aside: &Path, staging: &Path) -> PathBuf {
    match tempfile::TempPath::try_from_path(aside).map(|path| path.persist_noclobber(staging)) {
        Ok(Ok(())) => return staging.to_path_buf(),
        // 破棄のときに消されないようにする。
        Ok(Err(failed)) => {
            let _ = failed.path.keep();
        }
        Err(_) => {}
    }
    aside.to_path_buf()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{InputIdentity, JobDb, NewJob};

    struct Case {
        dir: PathBuf,
        staging: PathBuf,
        job: Job,
    }

    /// 一時成果物を書き終えて印を記録した Job。
    fn case(name: &str) -> Case {
        let dir = std::env::temp_dir().join(format!("batch-staging-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let staging = dir.join("staged");
        std::fs::write(&staging, "成果物").unwrap();
        let mut db = JobDb::open_in_memory().unwrap();
        let input = InputIdentity::capture(&staging).unwrap();
        let output_dir = dir.to_string_lossy().into_owned();
        let id = db
            .enqueue(&[NewJob { input, output_dir }])
            .unwrap()
            .remove(0);
        db.set_staging(&id, &staging.to_string_lossy()).unwrap();
        db.own_staging(&id, &staging).unwrap();
        let job = db.job(&id).unwrap().unwrap();
        Case { dir, staging, job }
    }

    fn names(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect()
    }

    /// 中身を変えずに、別のファイルへ置き換える（ほかのアプリが同じ中身のファイルを置いた）。
    fn replace(staging: &Path, text: &str) {
        let other = staging.with_file_name("other");
        std::fs::write(&other, text).unwrap();
        std::fs::remove_file(staging).unwrap();
        std::fs::rename(other, staging).unwrap();
    }

    #[test]
    fn only_the_file_it_wrote_is_removed() {
        let c = case("own");
        assert_eq!(discard_staging(&c.job), Discarded::Gone);
        assert_eq!(names(&c.dir), Vec::<String>::new());
        assert_eq!(discard_staging(&c.job), Discarded::Gone, "始めから無い");
        std::fs::remove_dir_all(c.dir).unwrap();
    }

    #[test]
    fn a_replaced_file_is_kept_even_with_the_same_content() {
        for text in ["成果物", "別の中身"] {
            let c = case("replaced");
            replace(&c.staging, text);
            assert_eq!(discard_staging(&c.job), Discarded::Kept(c.staging.clone()));
            assert_eq!(std::fs::read_to_string(&c.staging).unwrap(), text);
            assert_eq!(names(&c.dir), ["staged"]);
            std::fs::remove_dir_all(c.dir).unwrap();
        }
    }

    /// 確かめてから動かすまでの間に `act` が起きたときの結果。
    fn interrupted_by(c: &Case, act: impl Fn()) -> Discarded {
        discard(&c.job, &mut |step| {
            if step == Step::Checked {
                act();
            }
            false
        })
    }

    #[test]
    fn a_file_removed_after_the_check_is_gone() {
        let c = case("vanished");
        let discarded = interrupted_by(&c, || std::fs::remove_file(&c.staging).unwrap());
        assert_eq!(discarded, Discarded::Gone);
        assert_eq!(names(&c.dir), Vec::<String>::new());
        std::fs::remove_dir_all(c.dir).unwrap();
    }

    const STEPS: [Step; 5] = [
        Step::Checked,
        Step::Prepared,
        Step::Moved,
        Step::Rechecked,
        Step::Settled,
    ];

    #[test]
    fn a_crash_at_any_step_is_finished_the_next_time() {
        for at in STEPS {
            let c = case("crash-own");
            let crashed = discard(&c.job, &mut |step| step == at);
            assert!(matches!(crashed, Discarded::Failed(..)), "{at:?}");
            assert_eq!(discard_staging(&c.job), Discarded::Gone, "{at:?}");
            assert_eq!(names(&c.dir), Vec::<String>::new(), "{at:?}");
            std::fs::remove_dir_all(c.dir).unwrap();
        }
    }

    #[test]
    fn a_crash_never_loses_a_file_put_there_by_others() {
        for at in STEPS {
            for reoccupied in [false, true] {
                let c = case("crash-other");
                discard(&c.job, &mut |step| {
                    if step == Step::Checked {
                        replace(&c.staging, "ほかのファイル");
                    }
                    step == at
                });
                // 落ちた後に、元の名前にさらに別のファイルができた。
                let again = reoccupied && !c.staging.exists();
                if again {
                    std::fs::write(&c.staging, "さらに別").unwrap();
                }
                let note = discard_staging(&c.job).note().expect("残したと知らせる");
                let mut texts = Vec::new();
                for entry in std::fs::read_dir(&c.dir).unwrap() {
                    let path = entry.unwrap().path();
                    let file = if path.is_dir() {
                        path.join(ASIDE)
                    } else {
                        path
                    };
                    assert!(
                        note.contains(&*file.to_string_lossy()),
                        "残ったものの場所をすべて知らせる: {at:?} {note}"
                    );
                    texts.push(std::fs::read_to_string(file).unwrap());
                }
                texts.sort();
                let mut want = vec!["ほかのファイル"];
                if again {
                    want.push("さらに別");
                }
                want.sort_unstable();
                assert_eq!(texts, want, "{at:?}");
                std::fs::remove_dir_all(c.dir).unwrap();
            }
        }
    }

    #[test]
    fn a_file_replaced_after_the_check_is_put_back() {
        let c = case("race");
        let discarded = interrupted_by(&c, || replace(&c.staging, "成果物"));
        assert_eq!(discarded, Discarded::Kept(c.staging.clone()));
        assert_eq!(std::fs::read_to_string(&c.staging).unwrap(), "成果物");
        assert_eq!(names(&c.dir), ["staged"]);
        std::fs::remove_dir_all(c.dir).unwrap();
    }

    #[test]
    fn a_file_without_a_recorded_mark_is_kept() {
        let mut c = case("unknown");
        for id in [None, Some("壊れた印".to_owned())] {
            c.job.staging_id = id;
            assert_eq!(discard_staging(&c.job), Discarded::Kept(c.staging.clone()));
            assert!(c.staging.exists());
        }
        std::fs::remove_dir_all(c.dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn aside_workspace_is_private_to_the_current_user() {
        use std::os::unix::fs::PermissionsExt;

        let c = case("private-workspace");
        let workspace = workspace(&c.job, &c.staging).unwrap();
        let mode = std::fs::metadata(&workspace).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        std::fs::remove_dir_all(c.dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_leftover_is_reported() {
        use std::os::unix::fs::PermissionsExt;

        let c = case("unreadable");
        let crashed = discard(&c.job, &mut |step| step == Step::Moved);
        assert!(matches!(crashed, Discarded::Failed(..)));
        let workspace = leftovers(&c.job, &c.staging).remove(0);
        let allow = |mode| {
            std::fs::set_permissions(&workspace, std::fs::Permissions::from_mode(mode)).unwrap();
        };
        allow(0o000);
        // 管理者には権限が効かないので、確かめられない。
        if std::fs::read_dir(&workspace).is_err() {
            let note = discard_staging(&c.job).note().expect("知らせる");
            assert!(note.contains(&*workspace.to_string_lossy()), "{note}");
        }
        allow(0o700);
        assert_eq!(
            discard_staging(&c.job),
            Discarded::Gone,
            "読めるようになれば続ける"
        );
        std::fs::remove_dir_all(c.dir).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn a_symbolic_link_and_its_target_are_kept() {
        let c = case("symlink");
        let own = c.dir.join("moved");
        std::fs::rename(&c.staging, &own).unwrap();
        std::os::unix::fs::symlink(&own, &c.staging).unwrap();
        assert_eq!(discard_staging(&c.job), Discarded::Kept(c.staging.clone()));
        assert!(c.staging.is_symlink() && own.exists());
        std::fs::remove_dir_all(c.dir).unwrap();
    }
}
