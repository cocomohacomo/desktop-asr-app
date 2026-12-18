//! 発話単位の変更履歴（`history/changes.json`, 版 1.6 で追加）。
//!
//! - 元に戻せる操作 1 回（本文の確定・置換・分割・結合・話者・境界・校正済み・見出しメモ）と、
//!   元に戻す・やり直しを 1 件ずつ記録する。過去の記録は書き換えない（元に戻すも 1 件として足す）。
//! - 各記録は日時・編集者名・操作の名前と、変わった発話ごとの前後の本文を持つ。
//! - 各記録の `hash` は「前の記録の `hash`」と記録の中身の SHA-256。途中の書き換え・削除は
//!   [`ChangeLog::verify`] で見つかる（防ぐものではない。編集者名は利用者の名乗り）。
//! - 最大 [`MAX_CHANGE_RECORDS`] 件。超えたら古い順に消す（残った最初の記録の `prev` はそのまま）。
//! - 無くても開ける任意のエントリ。読めない・形が違うときは空の履歴として開く。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::read::hex;

/// 変更履歴のエントリ名。
pub(crate) const CHANGES: &str = "history/changes.json";

/// 残す記録の最大数。
pub const MAX_CHANGE_RECORDS: usize = 5000;

/// 1 つの記録で前後を残す発話の最大数（それ以上は数だけ残す）。
pub const MAX_SEGMENTS_PER_RECORD: usize = 200;

/// 発話 1 つの変化。新しくできた発話は `before` が無く、消えた発話は `after` が無い。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SegmentChangeRecord {
    pub segment_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// 変更の 1 件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeRecord {
    /// UTC の ISO 8601。
    pub at: String,
    /// 編集者名（設定の名前。既定は OS のログイン名）。
    pub author: String,
    /// 操作の名前（例「本文編集」「置換」「元に戻す: 結合」）。
    pub label: String,
    pub segments: Vec<SegmentChangeRecord>,
    /// `segments` に入りきらなかった発話の数。
    #[serde(default, skip_serializing_if = "is_zero")]
    pub omitted: u32,
    /// 前の記録の `hash`（最初の記録は空）。
    #[serde(default)]
    pub prev: String,
    /// `prev` と中身の SHA-256（16 進）。
    #[serde(default)]
    pub hash: String,
}

#[allow(clippy::trivially_copy_pass_by_ref)] // serde の skip_serializing_if
fn is_zero(value: &u32) -> bool {
    *value == 0
}

/// 中身だけ（`hash` を除く）。ハッシュの計算に使う。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Body<'a> {
    at: &'a str,
    author: &'a str,
    label: &'a str,
    segments: &'a [SegmentChangeRecord],
    omitted: u32,
    prev: &'a str,
}

impl ChangeRecord {
    fn digest(&self) -> String {
        let body = Body {
            at: &self.at,
            author: &self.author,
            label: &self.label,
            segments: &self.segments,
            omitted: self.omitted,
            prev: &self.prev,
        };
        let bytes = serde_json::to_vec(&body).unwrap_or_default();
        hex(&Sha256::digest(bytes))
    }
}

/// 変更履歴（古い順）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChangeLog {
    pub records: Vec<ChangeRecord>,
    /// 知らない欄（新しい版のもの）を保つ。
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl ChangeLog {
    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    /// 記録を足す（`prev` と `hash` はここで付ける）。上限を超えたら古い順に消す。
    pub fn append(
        &mut self,
        at: String,
        author: String,
        label: String,
        mut segments: Vec<SegmentChangeRecord>,
    ) {
        let omitted = segments.len().saturating_sub(MAX_SEGMENTS_PER_RECORD);
        segments.truncate(MAX_SEGMENTS_PER_RECORD);
        let mut record = ChangeRecord {
            at,
            author,
            label,
            segments,
            omitted: u32::try_from(omitted).unwrap_or(u32::MAX),
            prev: self
                .records
                .last()
                .map(|r| r.hash.clone())
                .unwrap_or_default(),
            hash: String::new(),
        };
        record.hash = record.digest();
        self.records.push(record);
        if self.records.len() > MAX_CHANGE_RECORDS {
            let excess = self.records.len() - MAX_CHANGE_RECORDS;
            self.records.drain(..excess);
        }
    }

    /// 記録が書き換えられていないか（各記録のハッシュと、前の記録とのつながり）。
    pub fn verify(&self) -> bool {
        self.records.iter().enumerate().all(|(i, record)| {
            record.hash == record.digest() && (i == 0 || record.prev == self.records[i - 1].hash)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seg(id: &str, before: Option<&str>, after: Option<&str>) -> SegmentChangeRecord {
        SegmentChangeRecord {
            segment_id: id.into(),
            before: before.map(Into::into),
            after: after.map(Into::into),
        }
    }

    #[test]
    fn 記録はつながり_書き換えると検証で分かる() {
        let mut log = ChangeLog::default();
        log.append(
            "t1".into(),
            "佐藤".into(),
            "本文編集".into(),
            vec![seg("a", Some("x"), Some("y"))],
        );
        log.append(
            "t2".into(),
            "鈴木".into(),
            "結合".into(),
            vec![seg("b", Some("p"), None)],
        );
        assert!(log.verify());
        assert_eq!(log.records[1].prev, log.records[0].hash);

        let mut forged = log.clone();
        forged.records[0].author = "田中".into();
        assert!(!forged.verify());
        let mut removed = log.clone();
        removed.records.remove(0);
        removed.records.insert(0, log.records[1].clone());
        removed.records.push(log.records[1].clone());
        assert!(!removed.verify());
    }

    #[test]
    fn 上限を超えたら古い順に消し_残りは検証できる() {
        let mut log = ChangeLog::default();
        for i in 0..MAX_CHANGE_RECORDS + 3 {
            log.append(format!("t{i}"), "a".into(), "本文編集".into(), Vec::new());
        }
        assert_eq!(log.records.len(), MAX_CHANGE_RECORDS);
        assert_eq!(log.records[0].at, "t3");
        assert!(log.verify());
    }

    #[test]
    fn 発話が多すぎる記録は数だけ残す() {
        let mut log = ChangeLog::default();
        let many = (0..MAX_SEGMENTS_PER_RECORD + 5)
            .map(|i| seg(&i.to_string(), Some("a"), Some("b")))
            .collect();
        log.append("t".into(), "a".into(), "置換".into(), many);
        assert_eq!(log.records[0].segments.len(), MAX_SEGMENTS_PER_RECORD);
        assert_eq!(log.records[0].omitted, 5);
    }
}
