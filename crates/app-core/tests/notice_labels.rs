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
        let code_field = before.ends_with("code:");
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

#[test]
fn every_notice_code_has_a_ui_title() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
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
