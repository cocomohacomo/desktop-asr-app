//! 成果物の検証後公開（16.17.6・16.34.15・16.35.6）。
//!
//! 順序（どこで落ちても [`crate::recover`] が冪等に再構成できる）:
//! 1. 一時成果物（[`stage_path`]）の場所を記録してから書く（呼び出し側, `JobDb::set_staging`）。
//! 2. 一時成果物を .vdoc として開いて検証し、大きさと SHA-256 を数える。
//! 3. 公開先の名前（既存のファイルと重ならない名前）と大きさ・SHA-256 を記録する（`publishing`）。
//! 4. 公開先へハードリンクを張る（既にあれば張れない = 上書きしない。重なったら連番を進める）。
//!    ハードリンクを張れないファイルシステム（FAT・exFAT など）では、既にあれば失敗する名前の変更を使う。
//! 5. 出力先のフォルダを同期する（公開した名前を電源断で失わない）。同期の要求そのものを受け付けない
//!    保存先（共有フォルダーなど）では、できないものとして続ける。入出力の失敗なら完了にせず、一時成果物も
//!    記録も残す（[`crate::JobState::Unconfirmed`]。次の起動と「再試行」で続きを行う）。
//! 6. 一時成果物の名前を消す。
//! 7. 完了を記録する。
//!
//! 5 より前に 6・7 を行うと、電源断の後に「完了の記録はあるが成果物も一時成果物も無い」ことがある。

use messages::tr;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use vdoc::SaveDurability;

use crate::{BatchError, BatchResult, JobDb, discard_staging, file_sha256};

/// 公開先の拡張子。
const EXTENSION: &str = "vdoc";
/// 連番の上限（これを超えたら公開しない）。
const MAX_NUMBER: u32 = 10_000;

/// 障害注入（試験用）: この地点の直後で処理を止める（強制終了の代わり）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fault {
    /// 公開の予定を記録した直後。
    AfterRecord,
    /// 公開先のリンクを張った直後（一時成果物が残り、DB は `publishing`）。
    AfterLink,
    /// 出力先のフォルダの同期が入出力の失敗になった。
    SyncFails,
    /// 出力先のフォルダを同期した直後（一時成果物が残り、DB は `publishing`）。
    AfterSync,
    /// 一時成果物を消した直後（DB は `publishing`）。
    AfterUnstage,
}

/// 公開の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Published {
    pub path: PathBuf,
    pub size: u64,
    pub sha256: String,
}

/// [`publish`] の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PublishOutcome {
    Completed(Published),
    /// 検証済みの成果物はあるが、公開し終えたことを確かめられない（記録済み。説明）。
    Unconfirmed(String),
}

/// 入力ファイルの名前から成果物の名前の元（拡張子なし）。
fn stem(input: &str) -> String {
    let stem = Path::new(input)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if stem.trim().is_empty() {
        tr!("batchPublish.stem").into()
    } else {
        stem
    }
}

/// 一時成果物の場所（出力先の中。公開と同じボリュームに置いてリンクを張れるようにする）。
pub fn stage_path(output_dir: &Path, input: &str, job_id: &str) -> PathBuf {
    output_dir.join(format!(".{}.{job_id}.batch-tmp", stem(input)))
}

/// 空き名を探す。NotFound だけを未使用とみなし、その他の検査失敗では安全側に倒す。
fn find_stage_path(
    first: &Path,
    mut inspect: impl FnMut(&Path) -> std::io::Result<()>,
) -> BatchResult<PathBuf> {
    for number in 1..=MAX_NUMBER {
        let path = if number == 1 {
            first.to_path_buf()
        } else {
            first.with_extension(format!("{number}.batch-tmp"))
        };
        match inspect(&path) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(path),
            Err(error) => {
                return Err(BatchError(tr!(
                    "batchPublish.findStagePath",
                    path = path.display(),
                    error = error
                )));
            }
        }
    }
    Err(BatchError(tr!("batchPublish.findStagePath2").into()))
}

/// これから書く一時成果物の場所。既存ファイルには重ねず、検査不能・全候補使用済みなら失敗する。
pub fn new_stage_path(output_dir: &Path, input: &str, job_id: &str) -> BatchResult<PathBuf> {
    let first = stage_path(output_dir, input, job_id);
    find_stage_path(&first, |path| std::fs::symlink_metadata(path).map(|_| ()))
}

/// `n` 番目の公開先の名前（1 は番号なし）。
fn candidate(output_dir: &Path, input: &str, n: u32) -> PathBuf {
    let stem = stem(input);
    if n <= 1 {
        output_dir.join(format!("{stem}.{EXTENSION}"))
    } else {
        output_dir.join(format!("{stem} ({n}).{EXTENSION}"))
    }
}

/// 今ある公開先と重ならない最初の名前。
fn first_free(output_dir: &Path, input: &str, from: u32) -> BatchResult<(PathBuf, u32)> {
    (from..=MAX_NUMBER)
        .map(|n| (candidate(output_dir, input, n), n))
        .find(|(path, _)| !path.exists())
        .ok_or_else(|| BatchError(tr!("batchPublish.firstFree").into()))
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// 検証して公開し、完了を記録する。
///
/// 一時成果物は呼び出し側が `vdoc::save` で書き終えたもの。検証に失敗したら一時成果物を消して
/// エラーを返す（Job の状態は呼び出し側が変える）。公開の予定を記録した後の失敗では、成果物と記録を残す。
pub fn publish(
    db: &JobDb,
    job_id: &str,
    staging: &Path,
    fault: Option<Fault>,
) -> BatchResult<PublishOutcome> {
    db.own_staging(job_id, staging)?;
    let job = db
        .job(job_id)?
        .ok_or_else(|| BatchError(tr!("batchPublish.publish").into()))?;
    if let Err(e) = vdoc::open(staging) {
        let kept = discard_staging(&job).note().unwrap_or_default();
        return Err(BatchError(tr!(
            "batchPublish.publish2",
            message = e.message,
            kept = kept
        )));
    }
    let (sha256, size) =
        file_sha256(staging).map_err(|e| BatchError(tr!("batchPublish.publish3", e = e)))?;
    let output_dir = Path::new(&job.output_dir);
    let (target, number) = first_free(output_dir, &job.input.path, 1)?;
    db.begin_publish(job_id, &path_text(&target), size, &sha256)?;
    if fault == Some(Fault::AfterRecord) {
        return Err(BatchError(tr!("batchPublish.publish4").into()));
    }
    let settled = finish(
        db,
        job_id,
        &job.input.path,
        output_dir,
        staging,
        (target, number),
        fault,
    );
    match settled {
        Ok(Settled::Completed) => {}
        Ok(Settled::Unconfirmed(message)) => return Ok(PublishOutcome::Unconfirmed(message)),
        // 障害注入は強制終了の代わりなので、何も片付けない。
        Err(e) if fault.is_some() => return Err(e),
        Err(e) => return Ok(PublishOutcome::Unconfirmed(keep(db, job_id, &e.0))),
    }
    let job = db
        .job(job_id)?
        .ok_or_else(|| BatchError(tr!("batchPublish.publish").into()))?;
    Ok(PublishOutcome::Completed(Published {
        path: PathBuf::from(job.output_path.unwrap_or_default()),
        size,
        sha256,
    }))
}

/// 公開した後の結果。
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Settled {
    Completed,
    /// 公開し終えたことを確かめられない（記録済み。説明）。
    Unconfirmed(String),
}

/// 検証済みの成果物と記録を残して、公開が終わっていないと記録する。利用者への説明を返す。
pub(crate) fn keep(db: &JobDb, job_id: &str, reason: &str) -> String {
    let message = tr!("batchPublish.keep", reason = reason);
    if let Err(e) = db.mark_unconfirmed(job_id, &message) {
        // 記録は公開の途中のまま残るので、次の起動で続きを行う。
        eprintln!("batch: 公開の状態を記録できません: {e}");
    }
    message
}

/// 公開の残り（リンク → 同期 → 一時成果物の削除 → 完了の記録）。回復でも使う。
pub(crate) fn finish(
    db: &JobDb,
    job_id: &str,
    input: &str,
    output_dir: &Path,
    staging: &Path,
    (mut target, mut number): (PathBuf, u32),
    fault: Option<Fault>,
) -> BatchResult<Settled> {
    loop {
        match link_new(staging, &target) {
            Ok(()) => break,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                // 公開先にほかのファイルができた: 上書きせず次の番号へ。
                (target, number) = first_free(output_dir, input, number + 1)?;
                db.retarget(job_id, &path_text(&target))?;
            }
            Err(e) => {
                return Err(BatchError(tr!("batchPublish.finish", e = e)));
            }
        }
    }
    if fault == Some(Fault::AfterLink) {
        return Err(BatchError(tr!("batchPublish.finish2").into()));
    }
    settle(db, job_id, &target, fault)
}

/// 公開先に成果物がある状態から完了まで（同期 → 一時成果物の削除 → 完了の記録）。
pub(crate) fn settle(
    db: &JobDb,
    job_id: &str,
    target: &Path,
    fault: Option<Fault>,
) -> BatchResult<Settled> {
    let durability = if fault == Some(Fault::SyncFails) {
        SaveDurability::Unconfirmed(tr!("batchPublish.settle").into())
    } else {
        vdoc::sync_parent_dir(target)
    };
    if fault == Some(Fault::AfterSync) {
        return Err(BatchError(tr!("batchPublish.settle2").into()));
    }
    if let SaveDurability::Unconfirmed(reason) = durability {
        // 公開先の名前は電源断で失われることがある。一時成果物は、続きに使えるので消さない。
        let reason = tr!(
            "batchPublish.settle3",
            target = target.display(),
            reason = reason
        );
        return Ok(Settled::Unconfirmed(keep(db, job_id, &reason)));
    }
    let note = db.job(job_id)?.and_then(|job| discard_staging(&job).note());
    if fault == Some(Fault::AfterUnstage) {
        return Err(BatchError(tr!("batchPublish.settle4").into()));
    }
    db.complete(job_id, note.as_deref())?;
    Ok(Settled::Completed)
}

/// `from` を `to` として公開する。`to` が既にあれば `AlreadyExists`（上書きしない）。
/// `from` が無くなる場合（名前の変更）もある。
fn link_new(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::hard_link(from, to) {
        Err(link) if link.kind() != ErrorKind::AlreadyExists => rename_new(from, to).map_err(|e| {
            if e.kind() == ErrorKind::AlreadyExists {
                e
            } else {
                std::io::Error::new(e.kind(), format!("{link} / {e}"))
            }
        }),
        result => result,
    }
}

/// `to` が無いときだけ `from` の名前を変える。無いことの確認と変更は OS が 1 つの操作で行うので、
/// その間にほかのアプリが同じ名前のファイルを作っても上書きしない。
fn rename_new(from: &Path, to: &Path) -> std::io::Result<()> {
    match tempfile::TempPath::try_from_path(from)?.persist_noclobber(to) {
        Ok(()) => Ok(()),
        Err(failed) => {
            // 一時成果物は残す（別の番号で公開し直す・回復で使う）。
            let _ = failed.path.keep();
            if failed.error.kind() == ErrorKind::AlreadyExists {
                Err(failed.error)
            } else {
                // 上書きしない名前の変更も使えないファイルシステム（一部のネットワーク・FUSE）。
                copy_new(from, to)
            }
        }
    }
}

/// 新しいファイルとして作れたときだけ中身を写す（作る操作は、既にあれば必ず失敗する）。
/// 写し終える前に落ちても、公開の記録の SHA-256 と合わないので完了とはみなさない。
fn copy_new(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut source = std::fs::File::open(from)?;
    let mut target = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(to)?;
    let copied = std::io::copy(&mut source, &mut target).and_then(|_| target.sync_all());
    if copied.is_err() {
        // 写す間に、ほかのアプリが同じ名前のファイルに置き換えていれば消さない。
        let ours = same_file::Handle::from_file(target)
            .and_then(|ours| Ok(ours == same_file::Handle::from_path(to)?));
        if ours.unwrap_or(false) {
            let _ = std::fs::remove_file(to);
        }
    }
    copied
}

/// `part` は、[`copy_new`] の途中で強制終了した写しとみられるか（中身が一時成果物の先頭部分と同じ）。
/// 中身が同じでも、このアプリが作ったとは言い切れない。利用者に知らせるためだけに使い、消さない。
pub(crate) fn looks_like_partial_copy(whole: &Path, part: &Path) -> std::io::Result<bool> {
    use std::io::Read;
    let info = std::fs::symlink_metadata(part)?;
    let length = info.len();
    if !info.is_file() || length == 0 || length >= std::fs::metadata(whole)?.len() {
        return Ok(false);
    }
    let mut whole = std::fs::File::open(whole)?.take(length);
    let mut part = std::fs::File::open(part)?.take(length);
    let (mut a, mut b) = (vec![0u8; 1 << 16], vec![0u8; 1 << 16]);
    let mut left = length;
    while left > 0 {
        let n = usize::try_from(left).unwrap_or(usize::MAX).min(a.len());
        whole.read_exact(&mut a[..n])?;
        part.read_exact(&mut b[..n])?;
        if a[..n] != b[..n] {
            return Ok(false);
        }
        left -= n as u64;
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;

    type Publish = fn(&Path, &Path) -> std::io::Result<()>;
    const WAYS: [(&str, Publish); 3] = [
        ("link", link_new),
        ("rename", rename_new),
        ("copy", copy_new),
    ];

    fn dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("batch-publish-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn stage_path_uses_only_not_found_as_an_available_name() {
        let first = PathBuf::from("meeting.job.batch-tmp");
        let mut checks = 0;
        let selected = find_stage_path(&first, |_| {
            checks += 1;
            if checks == 1 {
                Ok(())
            } else {
                Err(std::io::Error::from(ErrorKind::NotFound))
            }
        })
        .unwrap();
        assert_eq!(selected, PathBuf::from("meeting.job.2.batch-tmp"));
    }

    #[test]
    fn stage_path_propagates_metadata_errors() {
        let first = PathBuf::from("meeting.job.batch-tmp");
        let result = find_stage_path(&first, |_| {
            Err(std::io::Error::from(ErrorKind::PermissionDenied))
        });
        assert!(result.unwrap_err().0.contains("置き場所を確認できません"));
    }

    #[test]
    fn stage_path_fails_closed_when_every_candidate_is_occupied() {
        let first = PathBuf::from("meeting.job.batch-tmp");
        let result = find_stage_path(&first, |_| Ok(()));
        assert!(result.unwrap_err().0.contains("空きファイル名がありません"));
    }

    #[test]
    fn every_way_of_publishing_keeps_an_existing_file_and_the_staged_one() {
        let dir = dir("existing");
        for (name, publish) in WAYS {
            let (from, to) = (dir.join("staged"), dir.join(format!("{name}.vdoc")));
            std::fs::write(&from, "新しい").unwrap();
            std::fs::write(&to, "利用者のファイル").unwrap();
            assert_eq!(
                publish(&from, &to).unwrap_err().kind(),
                ErrorKind::AlreadyExists,
                "{name}"
            );
            assert_eq!(std::fs::read_to_string(&to).unwrap(), "利用者のファイル");
            assert_eq!(std::fs::read_to_string(&from).unwrap(), "新しい");
            std::fs::remove_file(&to).unwrap();
            publish(&from, &to).unwrap();
            assert_eq!(std::fs::read_to_string(&to).unwrap(), "新しい", "{name}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// 同時に同じ名前へ公開しても、成功するのは 1 つだけで、その中身が残る。
    #[test]
    fn only_one_of_many_simultaneous_publishers_wins() {
        const RIVALS: usize = 8;
        let dir = dir("race");
        for (name, publish) in WAYS {
            for round in 0..20 {
                let to = dir.join(format!("{name}-{round}.vdoc"));
                let start = Barrier::new(RIVALS);
                let winners: Vec<usize> = std::thread::scope(|scope| {
                    let rivals: Vec<_> = (0..RIVALS)
                        .map(|n| {
                            let from = dir.join(format!("staged-{n}"));
                            std::fs::write(&from, n.to_string()).unwrap();
                            let (to, start) = (&to, &start);
                            scope.spawn(move || {
                                start.wait();
                                publish(&from, to).is_ok().then_some(n)
                            })
                        })
                        .collect();
                    rivals
                        .into_iter()
                        .filter_map(|r| r.join().unwrap())
                        .collect()
                });
                assert_eq!(winners.len(), 1, "{name}");
                assert_eq!(
                    std::fs::read_to_string(&to).unwrap(),
                    winners[0].to_string(),
                    "{name}"
                );
            }
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
