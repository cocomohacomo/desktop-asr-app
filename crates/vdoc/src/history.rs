//! 保存履歴（Revision, 10.1・16.4・16.34.7, AT-014）。版 1.1 で追加。
//!
//! - 保存のたびに、文書の JSON 一式（Chunk・本文・文字時刻・話者・系譜）を 1 つの Revision として
//!   `history/revisions.json` に記録する。中身は `history/blobs/<SHA-256>.json` に置き、
//!   同じ中身のファイルは Revision の間で共有する（ファイル単位の差分）。
//! - どの Revision もそれだけで復元できる（差分の連鎖をたどらない）。そのため枝刈りで
//!   残す Revision の復元に必要なものが消えることはない（16.34.7）。
//! - 最大 [`MAX_REVISIONS`] 件。超えたら古い順に消す。今の Revision とその親は消さない。
//!   親を消した Revision は親無しにする（参照切れを残さない）。
//! - 過去の Revision へ戻しても新しい Revision は作らない。戻した Revision が次の保存の
//!   親になる（16.4）。中身が親と同じ保存では Revision を増やさない。

use messages::tr;
use std::collections::{BTreeMap, HashSet};

use domain::Id16;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::convert::MAX_NUMBER;
use crate::error::{VdocErrorKind, VdocResult, fail};
use crate::model::{ALIGNMENT, AppStamp, CHUNKS, LINEAGE, SPEAKERS, TRANSCRIPT};

/// 既定の最大 Revision 数（ユーザー確定, 16.34.7）。
pub const MAX_REVISIONS: usize = 10;

/// Revision の一覧。
pub(crate) const REVISIONS: &str = "history/revisions.json";
/// Revision の中身の置き場所。
pub(crate) const BLOB_PREFIX: &str = "history/blobs/";

/// Revision に入れる文書のファイル。
pub(crate) const DOCUMENT_FILES: [&str; 5] = [CHUNKS, TRANSCRIPT, ALIGNMENT, SPEAKERS, LINEAGE];

pub(crate) fn blob_name(sha256: &str) -> String {
    format!("{BLOB_PREFIX}{sha256}.json")
}

/// `history/blobs/<sha256>.json` の SHA-256 の部分。
pub(crate) fn blob_sha(name: &str) -> Option<&str> {
    name.strip_prefix(BLOB_PREFIX)?.strip_suffix(".json")
}

pub(crate) fn is_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RevisionDto {
    pub id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<String>,
    pub created_at: String,
    pub generation: u64,
    pub updated_by: AppStamp,
    /// 親から変わったファイル（親が無ければすべて）。
    pub changed: Vec<String>,
    /// ファイル → 中身の SHA-256。
    pub files: BTreeMap<String, String>,
    /// 注記（復旧から作ったときの復旧元など, 16.26.4）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RevisionsFile {
    /// 本体のエントリと同じ中身の Revision。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current: Option<String>,
    /// 古い順。
    pub revisions: Vec<RevisionDto>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// 1 つの Revision（保存した時点の文書）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision {
    pub id: Id16,
    /// この Revision の元にした Revision（枝刈りで消えていれば無し）。
    pub parent: Option<Id16>,
    pub created_at: String,
    /// 保存世代（1 から増える）。
    pub generation: u64,
    pub updated_by: AppStamp,
    /// 親から変わったファイル（`transcript/transcript.json` など）。
    pub changed: Vec<String>,
    /// 注記（復旧から作ったときの復旧元など, 16.26.4）。
    pub note: Option<String>,
    pub(crate) files: BTreeMap<String, String>,
}

/// .vdoc の保存履歴。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct History {
    /// 古い順。
    pub revisions: Vec<Revision>,
    /// 本体と同じ中身の Revision（版 1.0 のファイル・新規なら無し）。
    pub current: Option<Id16>,
}

impl History {
    pub fn get(&self, id: Id16) -> Option<&Revision> {
        self.revisions.iter().find(|r| r.id == id)
    }

    /// 残っている Revision の中身（重複なし）。
    pub(crate) fn blobs(&self) -> HashSet<&str> {
        self.revisions
            .iter()
            .flat_map(|r| r.files.values().map(String::as_str))
            .collect()
    }
}

/// 次の保存で作る Revision の指定。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RevisionPlan {
    /// 保存元の履歴（開いた・前回保存したファイルのもの）。
    pub history: History,
    /// 親にする Revision（今の Revision、または戻した Revision）。
    pub parent: Option<Id16>,
    /// 中身が変わっていたときに使う新しい Revision の ID。
    pub new_id: Id16,
    /// 新しい Revision の注記（作るときだけ付ける）。
    pub note: Option<String>,
}

fn reference<T>(message: impl Into<String>) -> VdocResult<T> {
    fail(VdocErrorKind::Reference, message)
}

/// 読んだ一覧を検査する。`blob_listed` は Manifest に中身があるか。
pub(crate) fn from_file(
    file: &RevisionsFile,
    max: usize,
    blob_listed: impl Fn(&str) -> bool,
) -> VdocResult<History> {
    if file.revisions.len() > max {
        return fail(VdocErrorKind::Unsafe, tr!("vdocHistory.fromFile"));
    }
    let expected: HashSet<&str> = DOCUMENT_FILES.into_iter().collect();
    let mut seen = HashSet::new();
    let mut revisions = Vec::with_capacity(file.revisions.len());
    for dto in &file.revisions {
        let Some(id) = Id16::parse(&dto.id) else {
            return reference(tr!(
                "vdocHistory.fromFile2",
                id = format_args!("{:?}", dto.id)
            ));
        };
        if !seen.insert(id) {
            return reference(tr!("vdocHistory.fromFile3", id = id));
        }
        // 親は一覧の前にあること（循環しない）。
        let parent = match &dto.parent {
            None => None,
            Some(p) => match Id16::parse(p).filter(|p| *p != id && seen.contains(p)) {
                Some(p) => Some(p),
                None => {
                    return reference(tr!(
                        "vdocHistory.fromFile4",
                        id = id,
                        p = format_args!("{:?}", p)
                    ));
                }
            },
        };
        let keys: HashSet<&str> = dto.files.keys().map(String::as_str).collect();
        if keys != expected {
            return reference(tr!("vdocHistory.fromFile5", id = id));
        }
        for sha in dto.files.values() {
            if !is_sha256(sha) || !blob_listed(sha) {
                return reference(tr!("vdocHistory.fromFile6", id = id, sha = sha));
            }
        }
        if dto.changed.iter().any(|c| !expected.contains(c.as_str())) {
            return reference(tr!("vdocHistory.fromFile7", id = id));
        }
        revisions.push(Revision {
            id,
            parent,
            created_at: dto.created_at.clone(),
            // 表示の順と新しい番号のためだけの値なので、大きすぎても本文は開けるようにする。
            generation: dto.generation.min(MAX_NUMBER),
            updated_by: dto.updated_by.clone(),
            changed: dto.changed.clone(),
            note: dto.note.clone(),
            files: dto.files.clone(),
        });
    }
    let current = match &file.current {
        None => None,
        Some(c) => match Id16::parse(c).filter(|c| seen.contains(c)) {
            Some(c) => Some(c),
            None => return reference(tr!("vdocHistory.fromFile8", c = format_args!("{:?}", c))),
        },
    };
    Ok(History { revisions, current })
}

pub(crate) fn to_file(history: &History, extra: Map<String, Value>) -> RevisionsFile {
    RevisionsFile {
        current: history.current.map(|c| c.to_string()),
        revisions: history
            .revisions
            .iter()
            .map(|r| RevisionDto {
                id: r.id.to_string(),
                parent: r.parent.map(|p| p.to_string()),
                created_at: r.created_at.clone(),
                generation: r.generation,
                updated_by: r.updated_by.clone(),
                changed: r.changed.clone(),
                files: r.files.clone(),
                note: r.note.clone(),
            })
            .collect(),
        extra,
    }
}

/// 保存する文書の中身（ファイル → SHA-256）から、保存後の履歴を作る。
pub(crate) fn next(
    plan: &RevisionPlan,
    files: BTreeMap<String, String>,
    created_at: String,
    app: &AppStamp,
) -> History {
    let mut revisions = plan.history.revisions.clone();
    let parent = plan.parent.and_then(|p| plan.history.get(p));
    if let Some(parent) = parent
        && parent.files == files
    {
        // 中身が親と同じ: Revision を増やさない。
        return History {
            revisions,
            current: Some(parent.id),
        };
    }
    let changed = DOCUMENT_FILES
        .into_iter()
        .filter(|name| parent.is_none_or(|p| p.files.get(*name) != files.get(*name)))
        .map(str::to_owned)
        .collect();
    let generation = revisions.iter().map(|r| r.generation).max().unwrap_or(0);
    let generation = generation.saturating_add(1).min(MAX_NUMBER);
    let parent = parent.map(|p| p.id);
    revisions.push(Revision {
        id: plan.new_id,
        parent,
        created_at,
        generation,
        updated_by: app.clone(),
        changed,
        note: plan.note.clone(),
        files,
    });
    prune(&mut revisions, &[Some(plan.new_id), parent]);
    History {
        revisions,
        current: Some(plan.new_id),
    }
}

/// 古い順に消して [`MAX_REVISIONS`] 件にする。`keep` は消さない。消した親を指す Revision は親無しにする。
fn prune(revisions: &mut Vec<Revision>, keep: &[Option<Id16>]) {
    while revisions.len() > MAX_REVISIONS {
        let Some(index) = revisions.iter().position(|r| !keep.contains(&Some(r.id))) else {
            break;
        };
        let removed = revisions.remove(index).id;
        for r in revisions.iter_mut() {
            if r.parent == Some(removed) {
                r.parent = None;
            }
        }
    }
}
