//! 異常終了で残った録音の復旧（基本仕様 16.26.1・16.26.4・16.26.5, AT-002, APP-17）。
//!
//! - 録音ファイル（`.jrn`）は、保存した .vdoc に音声が入ったことを確かめた後で消す（保存の成功後）。
//!   それより前に落ちると残るので、起動時に録音の置き場を調べ、最後の永続化境界まで戻して一覧にする。
//! - 起動時に調べるのは、その時点で置き場にあったファイルだけ（起動後に始めた録音は対象外）。
//! - 復旧は新しいプロジェクトとして開くだけ（録音ファイルはそのまま。保存した後に消す）。
//!   一覧から外す（今回だけ）・利用者が選んだ削除はできるが、自動では消さない。

#[cfg(unix)]
use std::fs::File;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use contract::{CommandResult, CoreEvent, RecoveryView, RejectCode};

use crate::lock::{self, Owner};

use crate::core::{Core, Outcome, reject};
use crate::recognition::AudioTrack;

/// 録音ファイルの拡張子。
pub const JOURNAL_EXTENSION: &str = "jrn";

/// 残っていた録音 1 件。
#[derive(Debug, Clone)]
pub struct Recovery {
    pub id: String,
    pub path: PathBuf,
    /// 検査の結果（戻した範囲）。開けなければ理由。
    pub info: Result<audio::Recovered, String>,
}

/// 復旧の状態（Core が持つ）。
#[derive(Debug, Default)]
pub struct RecoveryState {
    items: Vec<Recovery>,
    /// 残っていた未保存の編集（16.26.3）。
    pub(crate) edits: Vec<crate::edit_journal::EditRecovery>,
    /// 最後に記録した（プロジェクト ID, 変更回数）。
    pub(crate) journaled: Option<(domain::Id16, u64)>,
    /// 保存で .vdoc に入り、もう要らなくなった録音ファイル（アクターが消す）。
    released: Option<PathBuf>,
}

/// 録音中のファイルを他プロセスの起動時スキャンから保護するマーカー。
/// ジャーナル本体より先に作成・fsync し、録音終了・末尾の再永続化後に削除する。
pub(crate) fn active_marker_path(journal: &Path) -> PathBuf {
    journal.with_extension("active.json")
}

/// 録音ジャーナルの所有マーカーを排他的に作成する。
pub(crate) fn create_active_marker(journal: &Path, owner: &Owner) -> io::Result<PathBuf> {
    if let Some(parent) = journal.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let marker = active_marker_path(journal);
    let body = serde_json::to_vec(owner).map_err(io::Error::other)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&marker)?;
    let written = file.write_all(&body).and_then(|()| file.sync_all());
    #[cfg(unix)]
    let written = written.and_then(|()| sync_parent(&marker));
    if let Err(error) = written {
        drop(file);
        let _ = std::fs::remove_file(&marker);
        return Err(error);
    }
    Ok(marker)
}

/// 所有マーカーを解除する。ジャーナル本体を残す場合にも使用する。
pub(crate) fn remove_active_marker(marker: &Path) -> io::Result<()> {
    match std::fs::remove_file(marker) {
        Ok(()) => {
            #[cfg(unix)]
            if let Some(parent) = marker.parent() {
                File::open(if parent.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    parent
                })?
                .sync_all()?;
            }
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

/// 所有者が実行中、他ホスト、または状態不明ならアクティブとして保護する。
/// 壊れたマーカーも安全側に倒してスキャンしない。
fn recording_is_active(journal: &Path) -> bool {
    let marker = active_marker_path(journal);
    let bytes = match std::fs::read(marker) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return false,
        Err(_) => return true,
    };
    let Ok(owner) = serde_json::from_slice::<Owner>(&bytes) else {
        return true;
    };
    if owner.host != lock::host_name() {
        return true;
    }
    !matches!(lock::process_alive(owner.pid), Some(false))
}

#[cfg(unix)]
fn sync_parent(path: &Path) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    File::open(parent)?.sync_all()
}

/// 置き場にある録音ファイル（起動時の一覧）。
/// 実行中・所有者不明のジャーナルは、検査時の切り詰めで現行録音を壊さないよう除外する。
pub fn journals_in(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case(JOURNAL_EXTENSION))
                && !recording_is_active(p)
        })
        .collect();
    found.sort();
    found
}

/// 録音ファイルを検査し、壊れた末尾を切り詰める（最後の永続化境界まで戻す）。
pub fn inspect(paths: Vec<PathBuf>) -> Vec<Recovery> {
    paths
        .into_iter()
        .enumerate()
        .map(|(n, path)| Recovery {
            id: format!("rec-{n}"),
            info: audio::recover(&path).map_err(|e| e.to_string()),
            path,
        })
        .collect()
}

fn view(item: &Recovery) -> RecoveryView {
    let path = item.path.to_string_lossy().into_owned();
    match &item.info {
        Ok(info) => RecoveryView {
            id: item.id.clone(),
            kind: Some(contract::RecoveryKind::Recording),
            path,
            project_path: None,
            title: None,
            created_at: (info.created_ms > 0).then(|| iso8601(info.created_ms)),
            sample_rate: info.format.sample_rate,
            channels: info.format.channels,
            frames: info.frames,
            discarded_bytes: info.discarded_bytes,
            problem: (info.frames == 0).then(|| "音声がありません。".to_owned()),
        },
        Err(problem) => RecoveryView {
            id: item.id.clone(),
            kind: Some(contract::RecoveryKind::Recording),
            path,
            project_path: None,
            title: None,
            created_at: None,
            sample_rate: 0,
            channels: 0,
            frames: 0,
            discarded_bytes: 0,
            problem: Some(problem.clone()),
        },
    }
}

/// UNIX ミリ秒 → ISO 8601（UTC）。
fn iso8601(ms: u64) -> String {
    let secs = ms / 1000;
    let days = i64::try_from(secs / 86_400).unwrap_or(0);
    let rem = secs % 86_400;
    // 1970-01-01 からの日数 → 年月日（Howard Hinnant の civil_from_days）。
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

impl Core {
    pub(crate) fn recoveries_event(&self) -> CoreEvent {
        CoreEvent::RecoveriesChanged {
            recoveries: self
                .recovery
                .items
                .iter()
                .map(view)
                .chain(self.recovery.edits.iter().map(crate::edit_journal::view))
                .collect(),
        }
    }

    /// 起動時の検査の結果。
    pub fn set_recoveries(&mut self, items: Vec<Recovery>) -> Vec<CoreEvent> {
        self.recovery.items = items;
        vec![self.recoveries_event()]
    }

    /// 復旧できる録音ファイルの場所。
    pub fn recovery_path(&self, id: &str) -> Result<PathBuf, CommandResult> {
        let Some(item) = self.recovery.items.iter().find(|r| r.id == id) else {
            return Err(reject(RejectCode::UnknownItem, "残った録音が見つかりません。").0);
        };
        match &item.info {
            Ok(info) if info.frames > 0 => Ok(item.path.clone()),
            Ok(_) => Err(reject(RejectCode::InvalidSetting, "音声が無いため復旧できません。").0),
            Err(problem) => {
                Err(reject(RejectCode::FileAccess, format!("復旧できません: {problem}")).0)
            }
        }
    }

    /// 残った録音を新しいプロジェクトとして開く（`track` はアクターが開いた録音ファイル）。
    pub fn apply_recovery(
        &mut self,
        id: &str,
        track: AudioTrack,
        discard_unsaved: bool,
    ) -> Outcome {
        if let Err(rejection) = self.check_project_switch(discard_unsaved) {
            return (rejection, Vec::new());
        }
        let Some(rate) = domain::SampleRate::new(track.sample_rate) else {
            return reject(
                RejectCode::FeatureUnavailable,
                "音声のサンプルレートが不正です。",
            );
        };
        self.set_audio(None, None);
        self.start_new_project(None);
        let mut events = self.start_new_document(rate);
        let path = track.source.path.clone();
        self.set_audio(Some(track), None);
        if let Some(Ok(info)) = self
            .recovery
            .items
            .iter()
            .find(|r| r.id == id)
            .map(|r| &r.info)
        {
            self.project.pending_note = Some(format!(
                "録音の復旧: {}（{} フレーム、捨てた末尾 {} バイト）",
                path.display(),
                info.frames,
                info.discarded_bytes
            ));
        }
        // 保存していない（復旧した音声はまだ .vdoc に無い）。
        self.mark_changed();
        self.recovery.items.retain(|r| r.id != id);
        events.extend([
            self.status_event(),
            self.project_event(),
            self.waveform_event(),
            self.recoveries_event(),
            CoreEvent::Notice {
                level: contract::NoticeLevel::Info,
                code: "recoveryOpened".into(),
                message: "残っていた録音を開きました。保存すると録音ファイルは片付けます。".into(),
            },
        ]);
        (CommandResult::Accepted, events)
    }

    /// 今回は一覧から外す（ファイルは残す）。
    pub fn hide_recovery(&mut self, id: &str) -> Outcome {
        let before = self.recovery.items.len() + self.recovery.edits.len();
        self.recovery.items.retain(|r| r.id != id);
        self.recovery.edits.retain(|r| r.id != id);
        if self.recovery.items.len() + self.recovery.edits.len() == before {
            return reject(RejectCode::UnknownItem, "残った録音が見つかりません。");
        }
        (CommandResult::Accepted, vec![self.recoveries_event()])
    }

    /// 削除できる録音ファイル（今開いている音声のものは消させない）。
    pub fn deletable_recovery(&self, id: &str) -> Result<PathBuf, CommandResult> {
        let Some(item) = self.recovery.items.iter().find(|r| r.id == id) else {
            return Err(reject(RejectCode::UnknownItem, "残った録音が見つかりません。").0);
        };
        if self.audio_source().is_some_and(|s| s.path == item.path) {
            return Err(reject(
                RejectCode::Locked,
                "開いている音声の録音ファイルは消せません。",
            )
            .0);
        }
        Ok(item.path.clone())
    }

    /// 削除した（アクターがファイルを消した）。
    pub fn recovery_deleted(&mut self, id: &str) -> Vec<CoreEvent> {
        self.recovery.items.retain(|r| r.id != id);
        vec![self.recoveries_event()]
    }

    /// 保存で .vdoc に入った録音ファイル（もう要らない）。
    pub(crate) fn release_journal(&mut self, path: PathBuf) {
        self.recovery.released = Some(path);
    }

    /// アクターが消す録音ファイル。
    pub fn take_released_journal(&mut self) -> Option<PathBuf> {
        self.recovery.released.take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "app-core-recording-recovery-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn startup_scan_skips_a_live_recording_journal() {
        let dir = temp_dir("live");
        let journal = dir.join("recording-live.jrn");
        std::fs::write(&journal, b"active recording").unwrap();
        let owner = Owner::current();
        let marker = create_active_marker(&journal, &owner).unwrap();

        let found = journals_in(&dir);
        assert_eq!(found, Vec::<PathBuf>::new());
        assert!(inspect(found).is_empty());
        assert_eq!(
            std::fs::read(&journal).unwrap(),
            b"active recording",
            "起動時スキャンはライブジャーナルを変更しない"
        );

        remove_active_marker(&marker).unwrap();
        assert_eq!(journals_in(&dir), vec![journal]);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn startup_scan_includes_a_journal_owned_by_a_dead_local_process() {
        let dir = temp_dir("stale");
        let journal = dir.join("recording-stale.jrn");
        std::fs::write(&journal, b"stale recording").unwrap();
        let mut child = std::process::Command::new(if cfg!(windows) { "cmd" } else { "true" })
            .args(if cfg!(windows) {
                &["/C", "exit"][..]
            } else {
                &[][..]
            })
            .spawn()
            .unwrap();
        let dead_pid = child.id();
        child.wait().unwrap();
        let owner = Owner {
            pid: dead_pid,
            instance: "dead-recording-instance".into(),
            ..Owner::current()
        };
        let marker = create_active_marker(&journal, &owner).unwrap();

        assert_eq!(journals_in(&dir), vec![journal]);
        remove_active_marker(&marker).unwrap();
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn startup_scan_conservatively_skips_an_unreadable_owner_marker() {
        let dir = temp_dir("broken");
        let journal = dir.join("recording-broken.jrn");
        std::fs::write(&journal, b"recording").unwrap();
        std::fs::write(active_marker_path(&journal), b"not-json").unwrap();

        assert_eq!(journals_in(&dir), Vec::<PathBuf>::new());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn iso8601_from_unix_ms() {
        assert_eq!(super::iso8601(0), "1970-01-01T00:00:00Z");
        assert_eq!(super::iso8601(1_765_065_600_000), "2025-12-07T00:00:00Z");
    }
}
