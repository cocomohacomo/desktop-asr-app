//! 成果物の検証後公開（16.17.6・16.34.15・16.35.6）。
//!
//! 順序（どこで落ちても [`crate::recover`] が冪等に再構成できる）:
//! 1. 一時成果物（[`stage_path`]）の場所を記録してから書く（呼び出し側, `JobDb::set_staging`）。
//! 2. 一時成果物を .vdoc として開いて検証し、大きさと SHA-256 を数える。
//! 3. 公開先の名前（既存のファイルと重ならない名前）と大きさ・SHA-256 を記録する（`publishing`）。
//! 4. 公開先へハードリンクを張る（既にあれば張れない = 上書きしない。重なったら連番を進める）。
//!    ハードリンクを張れないファイルシステムでは、直前に無いことを確かめて名前を変える。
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
        Ok(()) => Ok(()),
        Err(e) if e.kind() == ErrorKind::AlreadyExists => Err(e),
        Err(link_error) => {
            // ハードリンクの無いファイルシステム: 直前に無いことを確かめて名前を変える。
            if to.exists() {
                return Err(std::io::Error::new(
                    ErrorKind::AlreadyExists,
                    "公開先が既にあります",
                ));
            }
            std::fs::rename(from, to)
                .map_err(|e| std::io::Error::new(e.kind(), format!("{link_error} / {e}")))
        }
    }
}
