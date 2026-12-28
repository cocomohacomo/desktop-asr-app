//! 一時成果物の片付け。消すのは、自分が書いたファイルと確かめられたときだけ。
//!
//! 一時成果物の名前が記録にあっても、今そこにあるファイルが自分のものとは限らない（終わった後や落ちた後に、
//! ほかのアプリや利用者が置き換えたかもしれない）。中身が同じでも同じ。確かめられないファイルは残して知らせる。

use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

use crate::Job;
use crate::identity::stamp;

/// [`discard_staging`] の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Discarded {
    /// 消した、または始めから無い。
    Gone,
    /// 自分のものと確かめられないファイルがあるので残した（その場所）。
    Kept(PathBuf),
    /// 自分のものだが消せない（理由）。
    Failed(String),
}

impl Discarded {
    /// 利用者に知らせること（消したなら無い）。
    pub fn note(&self, job: &Job) -> Option<String> {
        match self {
            Self::Gone => None,
            Self::Kept(path) => Some(format!(
                "一時ファイル {} は、このアプリが作ったものと確かめられないため残しました。要らなければ消してください。",
                path.display()
            )),
            Self::Failed(reason) => Some(format!(
                "一時ファイル {} を消せません（{reason}）。要らなければ消してください。",
                job.staging_path.as_deref().unwrap_or_default()
            )),
        }
    }
}

/// Job の一時成果物を消す。
pub fn discard_staging(job: &Job) -> Discarded {
    discard(job, || {})
}

/// `before_move` は、確かめてから動かすまでの間に起きること（試験用）。
fn discard(job: &Job, before_move: impl FnOnce()) -> Discarded {
    let Some(staging) = job.staging_path.as_deref().map(Path::new) else {
        return Discarded::Gone;
    };
    match std::fs::symlink_metadata(staging) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Discarded::Gone,
        Err(e) => return Discarded::Failed(e.to_string()),
        Ok(_) => {}
    }
    if !is_ours(job, staging) {
        return Discarded::Kept(staging.to_path_buf());
    }
    before_move();

    // 検証済みファイルを、出力先と同じボリューム上の専用ディレクトリへ移す。
    // TempDir は Unix で 0700、名前はランダムで、移動先は persist_noclobber で予約する。
    // これにより共有ディレクトリ上の aside 名を第三者に先取り・差し替えられる経路を閉じる。
    let workspace = match aside_workspace(staging) {
        Ok(workspace) => workspace,
        Err(e) => return Discarded::Failed(e.to_string()),
    };
    let aside = workspace.path().join("staged");
    let source = match tempfile::TempPath::try_from_path(staging) {
        Ok(source) => source,
        Err(e) => return Discarded::Failed(e.to_string()),
    };
    if let Err(failed) = source.persist_noclobber(&aside) {
        let reason = failed.error.to_string();
        let _ = failed.path.keep();
        return Discarded::Failed(reason);
    }
    if !is_ours(job, &aside) {
        let kept = put_back(&aside, staging);
        if kept.as_path() != staging {
            let _ = workspace.keep();
        }
        return Discarded::Kept(kept);
    }
    match std::fs::remove_file(&aside) {
        Ok(()) => Discarded::Gone,
        Err(e) => {
            let kept = put_back(&aside, staging);
            if kept.as_path() != staging {
                let _ = workspace.keep();
            }
            Discarded::Failed(format!("{} ({e})", kept.display()))
        }
    }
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

/// 出力先と同じボリュームに作る、専用の作業場所。
fn aside_workspace(staging: &Path) -> io::Result<tempfile::TempDir> {
    let parent = staging
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let mut builder = tempfile::Builder::new();
    builder.prefix(".batch-discard-");

    // TempDir の既定値は umask に左右されるため、作成時点で 0700 を指定する。
    // 作成後 chmod では、その間に他ユーザーから閲覧できる窓が生じる。
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        builder.permissions(std::fs::Permissions::from_mode(0o700));
    }

    builder.tempdir_in(parent)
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

    #[test]
    fn a_file_replaced_after_the_check_is_put_back() {
        let c = case("race");
        let discarded = discard(&c.job, || replace(&c.staging, "成果物"));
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
        let workspace = aside_workspace(&c.staging).unwrap();
        let mode = std::fs::metadata(workspace.path())
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(mode, 0o700);
        drop(workspace);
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
