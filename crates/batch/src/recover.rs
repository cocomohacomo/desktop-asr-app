//! 起動時の回復（16.16・16.17.5・16.34.15・16.35.6）。
//!
//! Job の状態と成果物を照合し、何度行っても同じ結果になるように再構成する:
//! - `running`: 書きかけの一時成果物を消し、中断（先頭から再実行）にする。
//! - `publishing`: 公開先が記録した SHA-256 と合えば完了。合わなくても一時成果物が記録と
//!   合えば公開をやり直す。どちらも無ければ中断（再実行）。
//! - `completed`: 公開先が無い・大きさが違えば完了扱いにしない（エラー。再処理はしない）。

use std::path::{Path, PathBuf};

use crate::publish::finish;
use crate::{BatchResult, Job, JobDb, JobState, file_sha256};

/// 回復の結果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecoveryReport {
    /// 中断として再実行を待つ Job（処理中だったもの）。
    pub interrupted: Vec<String>,
    /// 公開の途中から完了にした Job。
    pub completed: Vec<String>,
    /// 完了の記録はあるが成果物が見つからない Job。
    pub lost: Vec<String>,
}

fn matches(path: &Path, sha: Option<&str>) -> bool {
    sha.is_some_and(|sha| file_sha256(path).is_ok_and(|(actual, _)| actual == sha))
}

fn remove_staging(job: &Job) {
    if let Some(staging) = &job.staging_path {
        let _ = std::fs::remove_file(staging);
    }
}

/// 回復する。DB を読み書きできなければエラー（何も変えない Job は変えない）。
pub fn recover(db: &JobDb) -> BatchResult<RecoveryReport> {
    let mut report = RecoveryReport::default();
    for job in db.jobs()? {
        match job.state {
            JobState::Running => {
                remove_staging(&job);
                db.set_state(
                    &job.id,
                    JobState::Interrupted,
                    Some("前回の終了時に処理中でした。先頭から処理し直します。"),
                )?;
                report.interrupted.push(job.id);
            }
            JobState::Publishing => recover_publishing(db, &job, &mut report)?,
            JobState::Completed => {
                let path = job.output_path.as_deref().map(PathBuf::from);
                let present = path.as_deref().is_some_and(|p| {
                    std::fs::metadata(p).is_ok_and(|m| Some(m.len()) == job.output_size)
                });
                if !present {
                    db.mark_output_lost(
                        &job.id,
                        "完了の記録はありますが、成果物が見つからないか変わっています。",
                    )?;
                    report.lost.push(job.id);
                }
            }
            _ => {}
        }
    }
    Ok(report)
}

fn recover_publishing(db: &JobDb, job: &Job, report: &mut RecoveryReport) -> BatchResult<()> {
    let sha = job.output_sha256.as_deref();
    let target = job.output_path.as_deref().map(PathBuf::from);
    if let Some(target) = &target
        && matches(target, sha)
    {
        // 公開は済んでいた（完了の記録の前に落ちた）。
        remove_staging(job);
        db.complete(&job.id)?;
        report.completed.push(job.id.clone());
        return Ok(());
    }
    let staging = job.staging_path.as_deref().map(PathBuf::from);
    if let (Some(staging), Some(target)) = (&staging, target)
        && matches(staging, sha)
    {
        let output_dir = Path::new(&job.output_dir);
        if finish(
            db,
            &job.id,
            &job.input.path,
            output_dir,
            staging,
            (target, 1),
            None,
        )
        .is_ok()
        {
            report.completed.push(job.id.clone());
            return Ok(());
        }
    }
    remove_staging(job);
    db.set_state(
        &job.id,
        JobState::Interrupted,
        Some("前回の終了時に成果物の公開が終わっていませんでした。先頭から処理し直します。"),
    )?;
    report.interrupted.push(job.id.clone());
    Ok(())
}
