//! 最近開いたプロジェクト（APP-08）。アプリ管理 DB の設定 `recent_projects` に、開いた・保存した
//! .vdoc のパスと時刻を新しい順に持つ（最大 [`MAX_RECENT`] 件）。ファイルの状態（あるか・書けるか・
//! 他で編集中か）は一覧を出すたびに調べる（開いてみるまで確かではない）。

use std::path::Path;

use contract::{CommandResult, CoreEvent, RecentProjectState, RecentProjectView};
use serde::{Deserialize, Serialize};

use super::Actor;

const KEY: &str = "recent_projects";
/// 覚えておく件数。
pub const MAX_RECENT: usize = 20;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    path: String,
    opened_at: String,
}

impl Actor {
    fn recent_entries(&self) -> Vec<Entry> {
        self.core
            .settings
            .store
            .as_ref()
            .and_then(|store| store.setting::<Vec<Entry>>(KEY).ok().flatten())
            .unwrap_or_default()
    }

    /// 一覧（ファイルの状態つき）。
    pub(super) fn recent_event(&self) -> CoreEvent {
        let open = self.core.project_state().path().map(Path::to_path_buf);
        CoreEvent::RecentProjectsChanged {
            projects: self
                .recent_entries()
                .into_iter()
                .map(|entry| {
                    let is_open = open.as_deref() == Some(Path::new(&entry.path));
                    view(entry, is_open, &self.lock_owner)
                })
                .collect(),
        }
    }

    /// 開いた・保存した .vdoc を一覧の先頭へ（DB に書けなければ知らせる）。
    pub(super) fn remember_recent(&mut self, path: &Path) -> Vec<CoreEvent> {
        let path = std::path::absolute(path)
            .unwrap_or_else(|_| path.to_path_buf())
            .display()
            .to_string();
        let mut entries = self.recent_entries();
        entries.retain(|e| e.path != path);
        entries.insert(
            0,
            Entry {
                path,
                opened_at: vdoc::now_iso8601(),
            },
        );
        entries.truncate(MAX_RECENT);
        let mut events = self.core.settings.persist(KEY, &entries);
        events.push(self.recent_event());
        events
    }

    /// 一覧から外す（ファイルは変えない）。無いパスでも受ける。
    pub(super) fn forget_recent(&mut self, path: &str) -> (CommandResult, Vec<CoreEvent>) {
        let mut entries = self.recent_entries();
        let before = entries.len();
        entries.retain(|e| e.path != path);
        let mut events = if entries.len() == before {
            Vec::new()
        } else {
            self.core.settings.persist(KEY, &entries)
        };
        events.push(self.recent_event());
        (CommandResult::Accepted, events)
    }
}

/// 1 件の表示（ファイルを調べる）。
fn view(entry: Entry, is_open: bool, me: &crate::lock::Owner) -> RecentProjectView {
    let path = Path::new(&entry.path);
    let name = path
        .file_name()
        .map_or_else(|| entry.path.clone(), |n| n.to_string_lossy().into_owned());
    let folder = path
        .parent()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    let (state, reason, modified_at) = match std::fs::metadata(path) {
        Ok(meta) if meta.is_file() => {
            let modified_at = meta
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| vdoc::format_utc(d.as_secs()));
            let folder_read_only = path
                .parent()
                .and_then(|p| std::fs::metadata(p).ok())
                .is_some_and(|m| m.permissions().readonly());
            let (state, reason) = if meta.permissions().readonly() || folder_read_only {
                (
                    RecentProjectState::ReadOnly,
                    Some("ファイルまたはフォルダが読み取り専用です".to_owned()),
                )
            } else if let Some(other) = (!is_open)
                .then(|| crate::lock::held_by_other(path, me))
                .flatten()
            {
                (RecentProjectState::ReadOnly, Some(other))
            } else {
                (RecentProjectState::Available, None)
            };
            (state, reason, modified_at)
        }
        Ok(_) => (
            RecentProjectState::Unavailable,
            Some("ファイルではありません".to_owned()),
            None,
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (
            RecentProjectState::Unavailable,
            Some("見つかりません（移動・削除、またはドライブ・共有先に届きません）".to_owned()),
            None,
        ),
        Err(e) => (
            RecentProjectState::Unavailable,
            Some(format!("読めません: {e}")),
            None,
        ),
    };
    RecentProjectView {
        path: entry.path,
        name,
        folder,
        opened_at: entry.opened_at,
        modified_at,
        state,
        reason,
    }
}
