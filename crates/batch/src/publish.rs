//! 成果物の検証後公開（16.17.6・16.34.15・16.35.6）。
//!
//! 順序（どこで落ちても [`crate::recover`] が冪等に再構成できる）:
//! 1. 一時成果物（[`stage_path`]）の場所を記録してから書く（呼び出し側, `JobDb::set_staging`）。
//! 2. 一時成果物を .vdoc として開いて検証し、大きさと SHA-256 を数える。
//! 3. 公開先の名前（既存のファイルと重ならない名前）と大きさ・SHA-256 を記録する（`publishing`）。
//! 4. 公開先へハードリンクを張る（既にあれば張れない = 上書きしない。重なったら連番を進める）。
//!    ハードリンクを張れないファイルシステム（FAT・exFAT など）では、既にあれば失敗する名前の変更を使う。
//! 5. 一時成果物の名前を消す。
//! 6. 完了を記録する。

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::{BatchError, BatchResult, JobDb, file_sha256};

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

/// 入力ファイルの名前から成果物の名前の元（拡張子なし）。
fn stem(input: &str) -> String {
    let stem = Path::new(input)
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    if stem.trim().is_empty() {
        "文字起こし".into()
    } else {
        stem
    }
}

/// 一時成果物の場所（出力先の中。公開と同じボリュームに置いてリンクを張れるようにする）。
pub fn stage_path(output_dir: &Path, input: &str, job_id: &str) -> PathBuf {
    output_dir.join(format!(".{}.{job_id}.batch-tmp", stem(input)))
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
        .ok_or_else(|| BatchError("出力先に同じ名前のファイルが多すぎます。".into()))
}

fn path_text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// 検証して公開し、完了を記録する。
///
/// 一時成果物は呼び出し側が `vdoc::save` で書き終えたもの。検証に失敗したら一時成果物を消して
/// エラーを返す（Job の状態は呼び出し側が変える）。
pub fn publish(
    db: &JobDb,
    job_id: &str,
    staging: &Path,
    fault: Option<Fault>,
) -> BatchResult<Published> {
    let job = db
        .job(job_id)?
        .ok_or_else(|| BatchError("そのバッチの Job はありません。".into()))?;
    if let Err(e) = vdoc::open(staging) {
        let _ = std::fs::remove_file(staging);
        return Err(BatchError(format!(
            "書いた成果物を検証できません: {}",
            e.message
        )));
    }
    let (sha256, size) =
        file_sha256(staging).map_err(|e| BatchError(format!("書いた成果物を読めません: {e}")))?;
    let output_dir = Path::new(&job.output_dir);
    let (target, number) = first_free(output_dir, &job.input.path, 1)?;
    db.begin_publish(job_id, &path_text(&target), size, &sha256)?;
    if fault == Some(Fault::AfterRecord) {
        return Err(BatchError("障害注入: 公開の予定を記録した直後".into()));
    }
    finish(
        db,
        job_id,
        &job.input.path,
        output_dir,
        staging,
        (target, number),
        fault,
    )?;
    let job = db
        .job(job_id)?
        .ok_or_else(|| BatchError("そのバッチの Job はありません。".into()))?;
    Ok(Published {
        path: PathBuf::from(job.output_path.unwrap_or_default()),
        size,
        sha256,
    })
}

/// 公開の残り（リンク → 一時成果物の削除 → 完了の記録）。回復でも使う。
pub(crate) fn finish(
    db: &JobDb,
    job_id: &str,
    input: &str,
    output_dir: &Path,
    staging: &Path,
    (mut target, mut number): (PathBuf, u32),
    fault: Option<Fault>,
) -> BatchResult<()> {
    loop {
        match link_new(staging, &target) {
            Ok(()) => break,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => {
                // 公開先にほかのファイルができた: 上書きせず次の番号へ。
                (target, number) = first_free(output_dir, input, number + 1)?;
                db.retarget(job_id, &path_text(&target))?;
            }
            Err(e) => {
                return Err(BatchError(format!("成果物を公開できません: {e}")));
            }
        }
    }
    if fault == Some(Fault::AfterLink) {
        return Err(BatchError("障害注入: 公開先のリンクを張った直後".into()));
    }
    match std::fs::remove_file(staging) {
        Ok(()) => {}
        Err(e) if e.kind() == ErrorKind::NotFound => {}
        Err(e) => {
            // 公開はできている。一時成果物が残るだけなので完了にする。
            eprintln!("batch: 一時成果物を消せません: {e}");
        }
    }
    if fault == Some(Fault::AfterUnstage) {
        return Err(BatchError("障害注入: 一時成果物を消した直後".into()));
    }
    db.complete(job_id)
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
        drop(target);
        // 自分が作った書きかけだけを消す。
        let _ = std::fs::remove_file(to);
    }
    copied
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
