//! プロジェクトのメタ情報（`project.json` の `metadata`, 版 1.7）。
//!
//! 基本メタ情報（説明・作成者・収録日時・場所・参加者・タグ）と、ユーザー定義の
//! 項目（名前と値の組、並び順を保つ）を持つ。題名は従来どおり `project.json` の `title`。
//! 知らない項目は `extra` に残し、保存し直しても消さない。

use messages::tr;
use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// 1 行で書く項目（題名・作成者・収録日時・場所・参加者・タグ・項目名）の最大文字数。
pub const MAX_META_LINE: usize = 200;
/// 複数行を書ける項目（説明・ユーザー定義の値）の最大文字数。
pub const MAX_META_TEXT: usize = 4000;
/// 参加者・タグ・ユーザー定義の項目の、それぞれの最大数。
pub const MAX_META_ITEMS: usize = 100;

/// ユーザー定義の項目 1 つ。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataField {
    pub key: String,
    pub value: String,
}

/// プロジェクトのメタ情報。空の項目は書かない。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMetadata {
    /// 説明・概要（複数行）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    /// 作成者・担当者。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    /// 録音開始時刻（自由な書き方。画面は `YYYY-MM-DDTHH:MM` を勧める）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorded_at: Option<String>,
    /// 録音終了時刻（休止を挟むと、開始時刻に音声の長さを足した時刻より後になる）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recorded_end_at: Option<String>,
    /// 収録場所。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    /// 参加者（話者の名前とは別に、記録として残す）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub participants: Vec<String>,
    /// 分類のためのタグ。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// ユーザー定義の項目（並び順を保つ）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom: Vec<MetadataField>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl ProjectMetadata {
    pub fn is_empty(&self) -> bool {
        self.description.is_none()
            && self.author.is_none()
            && self.recorded_at.is_none()
            && self.recorded_end_at.is_none()
            && self.location.is_none()
            && self.participants.is_empty()
            && self.tags.is_empty()
            && self.custom.is_empty()
            && self.extra.is_empty()
    }
}

/// 1 行の項目の検査（改行・制御文字なし、長さ上限）。
fn line_ok(text: &str) -> bool {
    text.chars().count() <= MAX_META_LINE && !text.chars().any(char::is_control)
}

/// 複数行の項目の検査（改行とタブだけ許す）。
fn text_ok(text: &str) -> bool {
    text.chars().count() <= MAX_META_TEXT
        && !text
            .chars()
            .any(|c| c.is_control() && c != '\n' && c != '\t')
}

/// 題名の検査（無し・空でもよい）。
pub fn check_title(title: Option<&str>) -> Result<(), String> {
    match title {
        Some(t) if !line_ok(t) => Err(tr!(
            "vdocMetadata.checkTitle",
            max_meta_line = MAX_META_LINE
        )),
        _ => Ok(()),
    }
}

/// メタ情報の検査。理由は画面にそのまま出せる文。
pub fn check_metadata(metadata: &ProjectMetadata) -> Result<(), String> {
    for (label, value) in [
        (tr!("vdocMetadata.checkMetadata"), &metadata.author),
        (tr!("vdocMetadata.checkMetadata2"), &metadata.recorded_at),
        (tr!("vdocMetadata.recordedEnd"), &metadata.recorded_end_at),
        (tr!("vdocMetadata.checkMetadata3"), &metadata.location),
    ] {
        if let Some(v) = value
            && !line_ok(v)
        {
            return Err(tr!(
                "vdocMetadata.checkMetadata4",
                label = label,
                max_meta_line = MAX_META_LINE
            ));
        }
    }
    if let Some(d) = &metadata.description
        && !text_ok(d)
    {
        return Err(tr!(
            "vdocMetadata.checkMetadata5",
            max_meta_text = MAX_META_TEXT
        ));
    }
    for (label, items) in [
        (tr!("vdocMetadata.checkMetadata6"), &metadata.participants),
        (tr!("vdocMetadata.checkMetadata7"), &metadata.tags),
    ] {
        if items.len() > MAX_META_ITEMS {
            return Err(tr!(
                "vdocMetadata.checkMetadata8",
                label = label,
                max_meta_items = MAX_META_ITEMS
            ));
        }
        let mut seen = HashSet::new();
        for item in items {
            if item.trim().is_empty() || !line_ok(item) {
                return Err(tr!(
                    "vdocMetadata.checkMetadata9",
                    label = label,
                    max_meta_line = MAX_META_LINE
                ));
            }
            if !seen.insert(item.as_str()) {
                return Err(tr!(
                    "vdocMetadata.checkMetadata10",
                    label = label,
                    item = item
                ));
            }
        }
    }
    if metadata.custom.len() > MAX_META_ITEMS {
        return Err(tr!(
            "vdocMetadata.checkMetadata11",
            max_meta_items = MAX_META_ITEMS
        ));
    }
    let mut keys = HashSet::new();
    for field in &metadata.custom {
        if field.key.trim().is_empty() || !line_ok(&field.key) {
            return Err(tr!(
                "vdocMetadata.checkMetadata12",
                max_meta_line = MAX_META_LINE
            ));
        }
        if !text_ok(&field.value) {
            return Err(tr!(
                "vdocMetadata.checkMetadata13",
                key = field.key,
                max_meta_text = MAX_META_TEXT
            ));
        }
        if !keys.insert(field.key.as_str()) {
            return Err(tr!("vdocMetadata.checkMetadata14", key = field.key));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 空のメタ情報は書かず_知らない項目は残す() {
        let empty = ProjectMetadata::default();
        assert!(empty.is_empty());
        assert_eq!(serde_json::to_string(&empty).unwrap(), "{}");
        let read: ProjectMetadata = serde_json::from_str(
            r#"{"author":"山田","custom":[{"key":"案件番号","value":"A-1"}],"future":1}"#,
        )
        .unwrap();
        assert_eq!(read.author.as_deref(), Some("山田"));
        assert_eq!(read.custom[0].key, "案件番号");
        assert_eq!(read.extra.get("future"), Some(&Value::from(1)));
        let back = serde_json::to_value(&read).unwrap();
        assert_eq!(back["future"], Value::from(1));
    }

    #[test]
    fn 検査は改行_重複_空の項目名を拒む() {
        let mut m = ProjectMetadata {
            description: Some("1行目\n2行目".into()),
            ..ProjectMetadata::default()
        };
        assert!(check_metadata(&m).is_ok());
        m.author = Some("a\nb".into());
        assert!(check_metadata(&m).is_err());
        m.author = None;
        m.tags = vec!["会議".into(), "会議".into()];
        assert!(check_metadata(&m).is_err());
        m.tags.clear();
        m.custom = vec![MetadataField {
            key: " ".into(),
            value: String::new(),
        }];
        assert!(check_metadata(&m).is_err());
        m.custom[0].key = "部署".into();
        assert!(check_metadata(&m).is_ok());
        assert!(check_title(Some("題\n名")).is_err());
        assert!(check_title(None).is_ok());
    }
}
