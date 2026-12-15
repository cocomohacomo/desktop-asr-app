//! R29-4: コアが出す全ての Notice コードに、画面の見出し（`noticeLabels.ts`）がある。
//! 見出しの無いコードは「お知らせ」になり、重要な失敗が埋もれるため。

use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// `NoticeLevel::X, "code"` と `code: "code"` の形で書かれたコード（試験のコードは除く）。
fn codes_in(source: &str) -> Vec<String> {
    let source = source.split("#[cfg(test)]").next().unwrap_or_default();
    let mut codes = Vec::new();
    let mut rest = source;
    while let Some(at) = rest.find('"') {
        let before = rest[..at].trim_end();
        let tail = &rest[at + 1..];
        let Some(end) = tail.find('"') else { break };
        let literal = &tail[..end];
        let level_arg = before.ends_with(',')
            && before[..before.len() - 1]
                .rsplit(|c: char| c.is_whitespace() || c == '(')
                .next()
                .is_some_and(|word| word.starts_with("NoticeLevel::"));
        // A plain `code:` field is not necessarily a Notice code (other IPC and
        // domain structs also carry a `code`). Only accept it when it belongs to
        // the currently open Notice struct and that struct declares a NoticeLevel.
        let notice_start = before.rfind("CoreEvent::Notice {");
        // Count braces from the Notice literal, rather than looking for the last
        // closing brace. Notice fields may contain nested blocks (for example a
        // conditional expression for the level) before the code field.
        let code_field = before.ends_with("code:")
            && notice_start.is_some_and(|start| {
                let depth = before[start..].chars().fold(0_i32, |depth, ch| match ch {
                    '{' => depth + 1,
                    '}' => depth - 1,
                    _ => depth,
                });
                depth > 0
            });
        let camel = literal
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_lowercase())
            && literal.chars().all(|c| c.is_ascii_alphanumeric());
        if (level_arg || code_field) && camel {
            codes.push(literal.to_owned());
        }
        rest = &tail[end + 1..];
    }
    codes
}

#[cfg(test)]
mod scanner_tests {
    use super::codes_in;

    #[test]
    fn only_notice_struct_code_fields_are_collected() {
        let source = r#"
            struct Other { code: "ordinaryCode" }
            struct Issue { level: NoticeLevel, code: String }
            let issue = Issue {
                level: NoticeLevel::Warning,
                code: "statusIssueOnly".into(),
            };
            let event = CoreEvent::Notice {
                level: NoticeLevel::Warning,
                code: "actualNotice".into(),
                message: "message".into(),
            };
            let positional = make_notice(NoticeLevel::Info, "positionalNotice");
            let nested_level = CoreEvent::Notice {
                level: if enabled {
                    NoticeLevel::Info
                } else {
                    NoticeLevel::Warning
                },
                code: "nestedLevelNotice".into(),
                message: "message".into(),
            };
            // A later Issue must not inherit the earlier CoreEvent::Notice context.
            let later_issue = Issue {
                level: NoticeLevel::Warning,
                code: "laterStatusIssueOnly".into(),
            };
        "#;
        assert_eq!(
            codes_in(source),
            ["actualNotice", "positionalNotice", "nestedLevelNotice"]
        );
    }
}

/// コアが出す全ての Notice コード（重複なし・並べ替え済み）。
fn all_codes(root: &Path) -> Vec<String> {
    let mut files = Vec::new();
    rust_files(&root.join("crates"), &mut files);
    rust_files(&root.join("apps/desktop/src-tauri/src"), &mut files);
    let mut codes: Vec<String> = files
        .iter()
        .filter(|path| path.components().any(|c| c.as_os_str() == "src"))
        .flat_map(|path| codes_in(&std::fs::read_to_string(path).unwrap()))
        .collect();
    codes.sort();
    codes.dedup();
    codes
}

#[test]
fn every_notice_code_has_a_ui_title() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let codes = all_codes(&root);
    assert!(codes.len() > 40, "見つかったコード: {codes:?}");
    let labels =
        std::fs::read_to_string(root.join("apps/desktop/src/app/noticeLabels.ts")).unwrap();
    let missing: Vec<&String> = codes
        .iter()
        .filter(|code| !labels.contains(&format!("  {code}: ")))
        .collect();
    assert!(
        missing.is_empty(),
        "見出しの無い Notice コード: {missing:?}"
    );
}

/// 画面の試験（`noticeIpc.test.tsx`）が読む IPC の実データ。
const FIXTURE: &str = "apps/desktop/src/app/fixtures/noticeIpc.json";

/// CODE-17: コアの Notice を IPC（Tauri の Channel は serde の JSON をそのまま渡す）で
/// 送る形に直した実データを、画面の試験の入力として固定する。全てのコードと、境界の例
/// （未知のコード・空の本文・HTML を含む本文・同じ知らせの重複・順序）を含む。
/// コードが増える・形が変わると一致しなくなる（`UPDATE_IPC_FIXTURES=1` で書き直す）。
#[test]
fn notice_ipc_fixture_matches_the_core_serialization() {
    use contract::{CoreEvent, NoticeLevel};
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let notice = |level, code: &str, message: &str| {
        serde_json::to_value(CoreEvent::Notice {
            level,
            code: code.into(),
            message: message.into(),
        })
        .unwrap()
    };
    let levels = [NoticeLevel::Info, NoticeLevel::Warning, NoticeLevel::Error];
    let mut known: Vec<serde_json::Value> = Vec::new();
    for (i, code) in all_codes(&root).iter().enumerate() {
        known.push(notice(levels[i % 3], code, &format!("{code} の詳細")));
    }
    let edge = vec![
        notice(NoticeLevel::Warning, "futureNoticeV2", "新しい版の知らせ"),
        notice(NoticeLevel::Info, "constructor", "継承した名前のコード"),
        notice(NoticeLevel::Info, "saved", ""),
        notice(
            NoticeLevel::Error,
            "saveFailed",
            "<img src=x onerror=alert(1)> を保存できません",
        ),
        notice(NoticeLevel::Info, "saved", "保存しました。"),
        notice(NoticeLevel::Info, "saved", "保存しました。"),
        notice(NoticeLevel::Warning, "backupFailed", "1 件目"),
        notice(NoticeLevel::Warning, "backupFailed", "2 件目"),
    ];
    for value in known.iter().chain(&edge) {
        // IPC で渡るのは種別・水準・コード・本文の 4 つだけ（音声・文字起こし本文などの
        // 大きな・秘密のデータを載せる場所が無い）。
        let keys: Vec<&String> = value.as_object().unwrap().keys().collect();
        assert_eq!(keys, ["code", "level", "message", "type"]);
    }
    let body = serde_json::to_string_pretty(&serde_json::json!({ "known": known, "edge": edge }))
        .unwrap()
        + "\n";
    let path = root.join(FIXTURE);
    if std::env::var_os("UPDATE_IPC_FIXTURES").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &body).unwrap();
    }
    let committed = std::fs::read_to_string(&path).unwrap_or_default();
    assert_eq!(
        committed.replace("\r\n", "\n"),
        body,
        "{FIXTURE} がコアの Notice と合いません。生成コード一覧: {:?}。UPDATE_IPC_FIXTURES=1 で書き直す前に差分を確認してください",
        all_codes(&root),
    );
}
