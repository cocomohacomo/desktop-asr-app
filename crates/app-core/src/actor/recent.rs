//! 最近開いたプロジェクト（APP-08）。アプリ管理 DB の設定 `recent_projects` に、開いた・保存した
//! .vdoc のパスと時刻を新しい順に持つ（最大 [`MAX_RECENT`] 件）。ファイルの状態（あるか・書けるか・
//! 他で編集中か）は一覧を出すたびに調べる（開いてみるまで確かではない）。

use messages::tr;
use std::path::Path;

use contract::{
    CommandResult, CoreEvent, Id16, ProjectSearchHit, ProjectSearchResult, RecentProjectState,
    RecentProjectView,
};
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

/// 1 プロジェクトで返す発話の数。
const MAX_HITS: usize = 20;
/// 抜き出しで語の前後に付ける文字数。
const SNIPPET_CONTEXT: usize = 18;

/// `text` の中の `query`（小文字にしたもの）の位置（文字単位）。
fn find_chars(text: &str, query: &[char]) -> Option<usize> {
    let lower: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    if query.is_empty() || lower.len() < query.len() {
        return None;
    }
    // 小文字にして文字数が変わる字（ẞ など）は位置がずれうるが、抜き出しの目安なので許す。
    (0..=lower.len() - query.len()).find(|&i| lower[i..i + query.len()] == *query)
}

/// 見つかった位置の前後を抜き出す。
fn snippet(text: &str, at: usize, len: usize) -> String {
    let chars: Vec<char> = text.chars().collect();
    let from = at.saturating_sub(SNIPPET_CONTEXT);
    let to = (at + len + SNIPPET_CONTEXT).min(chars.len());
    let mut out = String::new();
    if from > 0 {
        out.push('…');
    }
    out.extend(&chars[from..to]);
    if to < chars.len() {
        out.push('…');
    }
    out
}

/// 1 つの .vdoc の本文を探す（開けなければ無し）。
pub(crate) fn search_file(path: &Path, query: &str) -> Option<ProjectSearchResult> {
    let needle: Vec<char> = query.trim().chars().flat_map(char::to_lowercase).collect();
    if needle.is_empty() {
        return None;
    }
    let opened = vdoc::open(path).ok()?;
    let rate = opened.document.sample_rate();
    let mut hits = Vec::new();
    let mut total = 0u32;
    for segment in opened.document.segments() {
        let Some(at) = find_chars(segment.text(), &needle) else {
            continue;
        };
        total += 1;
        if hits.len() < MAX_HITS {
            hits.push(ProjectSearchHit {
                segment_id: Id16(segment.id().to_string()),
                at_sec: rate.to_elapsed(segment.range().start()).as_secs_f64(),
                snippet: snippet(segment.text(), at, needle.len()),
            });
        }
    }
    (total > 0).then(|| ProjectSearchResult {
        path: path.display().to_string(),
        name: path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        ),
        hits,
        total,
    })
}

impl Actor {
    /// 最近のプロジェクトを別スレッドで探し、`ProjectSearchResults` を届ける。
    pub(super) fn search_projects(&self, query: &str) -> (CommandResult, Vec<CoreEvent>) {
        let query = query.trim().to_owned();
        if query.is_empty() {
            return (
                CommandResult::Accepted,
                vec![CoreEvent::ProjectSearchResults {
                    query,
                    results: Vec::new(),
                }],
            );
        }
        let paths: Vec<String> = self.recent_entries().into_iter().map(|e| e.path).collect();
        let sender = self.sender.clone();
        let spawned = std::thread::Builder::new()
            .name("project-search".into())
            .spawn(move || {
                let results = paths
                    .iter()
                    .filter_map(|p| search_file(Path::new(p), &query))
                    .collect();
                let _ = sender.send(super::Message::ProjectSearch(Box::new((query, results))));
            });
        match spawned {
            Ok(_) => (CommandResult::Accepted, Vec::new()),
            Err(e) => crate::core::reject(
                contract::RejectCode::FileAccess,
                tr!("appActorRecent.searchProjects", e = e),
            ),
        }
    }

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

    /// 名前を変えた .vdoc を、一覧でも新しい場所にする。
    pub(super) fn replace_recent(&mut self, from: &Path, to: &Path) -> Vec<CoreEvent> {
        let from = std::path::absolute(from).unwrap_or_else(|_| from.to_path_buf());
        let mut entries = self.recent_entries();
        entries.retain(|e| Path::new(&e.path) != from);
        let mut events = self.core.settings.persist(KEY, &entries);
        events.extend(self.remember_recent(to));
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
                    Some(tr!("appActorRecent.view").to_owned()),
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
            Some(tr!("appActorRecent.view2").to_owned()),
            None,
        ),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (
            RecentProjectState::Unavailable,
            Some(tr!("appActorRecent.view3").to_owned()),
            None,
        ),
        Err(e) => (
            RecentProjectState::Unavailable,
            Some(tr!("appActorRecent.view4", e = e)),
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

#[cfg(test)]
mod search_tests {
    use super::{find_chars, snippet};

    #[test]
    fn 大文字小文字を区別せずに探し前後を抜き出す() {
        let needle: Vec<char> = "asr".chars().collect();
        assert_eq!(find_chars("今日は ASR の話", &needle), Some(4));
        assert_eq!(find_chars("無し", &needle), None);
        let text = "あ".repeat(30) + "議事録" + &"い".repeat(30);
        let s = snippet(&text, 30, 3);
        assert!(s.starts_with('…') && s.ends_with('…'));
        assert!(s.contains("議事録"));
        assert_eq!(snippet("短い文", 0, 2), "短い文");
    }
}
