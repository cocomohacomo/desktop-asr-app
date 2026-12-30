//! 起動時の回復（16.16・16.17.5・16.34.15・16.35.6）。
//!
//! Job の状態と成果物を照合し、何度行っても同じ結果になるように再構成する:
//! - `running`: 一時成果物を（自分のものと確かめられれば）消し、中断（先頭から再実行）にする。
//! - `publishing`・`unconfirmed`: 公開先が記録した SHA-256 と合えば、同期してから完了。合わなくても
//!   一時成果物が記録と合えば公開をやり直す。公開先にあるファイルは、途中まで写したものに見えても
//!   消さず、別の番号で公開して知らせる。どちらも無いと確かめられたときだけ中断（再実行）。
//!   出力先を読めない・同期できない間は、記録と一時成果物を残す。
//! - `completed`: 公開先が無い・大きさが違えば完了扱いにしない（エラー。再処理はしない）。

use messages::tr;
use std::path::{Path, PathBuf};

use crate::publish::{Settled, finish, keep, looks_like_partial_copy, settle};
use crate::{BatchResult, Job, JobDb, JobState, discard_staging, file_sha256};

/// 回復の結果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecoveryReport {
    /// 中断として再実行を待つ Job（処理中だったもの）。
    pub interrupted: Vec<String>,
    /// 公開の途中から完了にした Job。
    pub completed: Vec<String>,
    /// 完了の記録はあるが成果物が見つからない Job。
    pub lost: Vec<String>,
    /// 公開し終えたことを確かめられない Job（完了にしない）。
    pub unconfirmed: Vec<String>,
    /// 途中まで写したとみられるファイル（消していない）。
    pub partial: Vec<String>,
    /// 消さずに残した一時成果物の説明（自分のものと確かめられない・消せない）。
    pub kept: Vec<String>,
}

/// 公開の続きの結果（記録済み）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resumed {
    /// 完了した。`partial` は、途中まで写したとみられるファイル（消していない）。
    Completed { partial: Option<String> },
    /// まだ確かめられない（説明）。
    Unconfirmed(String),
    /// 続きに使える成果物も一時成果物も無い（中断にした。先頭から処理し直す）。`kept` は、残したファイルの説明。
    Lost { kept: Option<String> },
}

/// `path` の中身が記録と合うか。読めずに分からないときはエラー（無い・フォルダなら合わない）。
fn matches(path: &Path, sha: Option<&str>) -> std::io::Result<bool> {
    let Some(sha) = sha else {
        return Ok(false);
    };
    if path.is_dir() {
        return Ok(false);
    }
    match file_sha256(path) {
        Ok((actual, _)) => Ok(actual == sha),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

/// 回復する。DB を読み書きできなければエラー（何も変えない Job は変えない）。
pub fn recover(db: &JobDb) -> BatchResult<RecoveryReport> {
    let mut report = RecoveryReport::default();
    for job in db.jobs()? {
        match job.state {
            JobState::Running => {
                report.kept.extend(discard_staging(&job).note());
                db.set_state(
                    &job.id,
                    JobState::Interrupted,
                    Some(tr!("batchRecover.recover")),
                )?;
                report.interrupted.push(job.id);
            }
            JobState::Publishing | JobState::Unconfirmed => match resume(db, &job)? {
                Resumed::Completed { partial } => {
                    report.completed.push(job.id);
                    report.partial.extend(partial);
                }
                Resumed::Unconfirmed(_) => report.unconfirmed.push(job.id),
                Resumed::Lost { kept } => {
                    report.interrupted.push(job.id);
                    report.kept.extend(kept);
                }
            },
            JobState::Completed => {
                let path = job.output_path.as_deref().map(PathBuf::from);
                let present = path.as_deref().is_some_and(|p| {
                    std::fs::metadata(p).is_ok_and(|m| Some(m.len()) == job.output_size)
                });
                if !present {
                    db.mark_output_lost(&job.id, tr!("batchRecover.recover2"))?;
                    report.lost.push(job.id);
                }
            }
            _ => {}
        }
    }
    Ok(report)
}

/// 公開の続きを行う（記録した公開先・一時成果物と照合する）。
pub fn resume(db: &JobDb, job: &Job) -> BatchResult<Resumed> {
    let unconfirmed = |reason: &str| Ok(Resumed::Unconfirmed(keep(db, &job.id, reason)));
    let output_dir = Path::new(&job.output_dir);
    if !output_dir.is_dir() {
        // 外付け・共有のフォルダにつながっていないだけかもしれない: 成果物が無いとはみなさない。
        return unconfirmed(&tr!(
            "batchRecover.resume",
            output_dir = output_dir.display()
        ));
    }
    let sha = job.output_sha256.as_deref();
    let staging = job.staging_path.as_deref().map(Path::new);
    let mut partial = None;
    let settled = if let Some(target) = job.output_path.as_deref().map(Path::new) {
        match matches(target, sha) {
            // 公開は済んでいた。同期の前に落ちたこともあるので、同期から行う。
            Ok(true) => Some(settle(db, &job.id, target, None)?),
            Ok(false) => match staging.map(|staging| (staging, matches(staging, sha))) {
                Some((staging, Ok(true))) => {
                    if looks_like_partial_copy(staging, target).unwrap_or(false) {
                        partial = Some(target.to_string_lossy().into_owned());
                    }
                    let start = (target.to_path_buf(), 1);
                    match finish(
                        db,
                        &job.id,
                        &job.input.path,
                        output_dir,
                        staging,
                        start,
                        None,
                    ) {
                        Ok(settled) => Some(settled),
                        Err(e) => return unconfirmed(&e.0),
                    }
                }
                Some((_, Err(e))) => {
                    return unconfirmed(&tr!("batchRecover.resume2", e = e));
                }
                Some((_, Ok(false))) | None => None,
            },
            Err(e) => {
                return unconfirmed(&tr!(
                    "batchRecover.resume3",
                    target = target.display(),
                    e = e
                ));
            }
        }
    } else {
        None
    };
    match settled {
        Some(Settled::Completed) => Ok(Resumed::Completed { partial }),
        Some(Settled::Unconfirmed(message)) => Ok(Resumed::Unconfirmed(message)),
        None => {
            let kept = discard_staging(job).note();
            db.set_state(
                &job.id,
                JobState::Interrupted,
                Some(tr!("batchRecover.resume4")),
            )?;
            Ok(Resumed::Lost { kept })
        }
    }
}
