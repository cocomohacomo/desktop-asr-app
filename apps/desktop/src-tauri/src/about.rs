//! 「このアプリについて」（W3-2・W3-3）: 版、音声認識の版と状態、同梱のライセンス文書。
//!
//! ライセンス文書は 2 か所: アプリと依存のもの（`licenses/`、`tools/package/third-party-notices.mjs`
//! が作る）と、音声認識一式のもの（`asr/licenses/`、`stage-asr` が集める）。画面が読めるのは、
//! その 2 つのフォルダに直接あるファイルだけ（名前で選び、パスは受け取らない）。

use std::path::{Path, PathBuf};

use serde::Serialize;

/// 読み込むライセンス文書の上限（同梱の一覧は 1 MB 弱）。
const MAX_NOTICE_BYTES: u64 = 4 * 1024 * 1024;

/// 起動時に決まる情報。
#[derive(Debug, Default)]
pub struct AboutState {
    pub asr_version: Option<String>,
    /// 音声認識を使えない理由（使えるなら `None`）。
    pub asr_problem: Option<String>,
    /// `(グループ, フォルダ)`。グループは `app` か `asr`。
    pub notice_dirs: Vec<(&'static str, PathBuf)>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NoticeFile {
    /// `グループ/ファイル名`。[`read`] に渡す。
    pub id: String,
    pub group: &'static str,
    pub name: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub version: &'static str,
    pub asr_version: Option<String>,
    pub asr_problem: Option<String>,
    pub notices: Vec<NoticeFile>,
}

/// アプリのライセンス文書の場所: 実行ファイルの隣（持ち運び版）、インストール先のリソース。
pub fn app_notice_dirs(resource_dir: Option<&Path>) -> Vec<PathBuf> {
    let exe = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("licenses")));
    exe.into_iter()
        .chain(resource_dir.map(|d| d.join("licenses")))
        .filter(|d| d.is_dir())
        .collect()
}

fn list(dirs: &[(&'static str, PathBuf)]) -> Vec<(NoticeFile, PathBuf)> {
    let mut files = Vec::new();
    for (group, dir) in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        let mut names: Vec<(String, PathBuf)> = entries
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
            .filter_map(|e| Some((e.file_name().into_string().ok()?, e.path())))
            .collect();
        names.sort();
        for (name, path) in names {
            let id = format!("{group}/{name}");
            // 同じグループの同じ名前は先に見つけた場所のもの（実行ファイルの隣を優先）。
            if files
                .iter()
                .any(|(f, _): &(NoticeFile, PathBuf)| f.id == id)
            {
                continue;
            }
            files.push((NoticeFile { id, group, name }, path));
        }
    }
    files
}

pub fn info(state: &AboutState) -> AppInfo {
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        asr_version: state.asr_version.clone(),
        asr_problem: state.asr_problem.clone(),
        notices: list(&state.notice_dirs)
            .into_iter()
            .map(|(f, _)| f)
            .collect(),
    }
}

/// 一覧にある文書だけを読む（UTF-8 でない部分は置き換える）。
pub fn read(state: &AboutState, id: &str) -> Result<String, String> {
    let Some((_, path)) = list(&state.notice_dirs)
        .into_iter()
        .find(|(f, _)| f.id == id)
    else {
        return Err(format!("ライセンス文書がありません: {id}"));
    };
    let len = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
    if len > MAX_NOTICE_BYTES {
        return Err(format!(
            "ライセンス文書が大きすぎます: {id}（{len} バイト）"
        ));
    }
    let bytes = std::fs::read(&path).map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 一覧のファイルだけを読み_パスや隠れた場所は読まない() {
        let dir = std::env::temp_dir().join(format!("desktop-asr-about-{}", std::process::id()));
        let app = dir.join("app");
        let asr = dir.join("asr");
        std::fs::create_dir_all(app.join("sub")).unwrap();
        std::fs::create_dir_all(&asr).unwrap();
        std::fs::write(app.join("b.txt"), "B").unwrap();
        std::fs::write(app.join("a.txt"), "A").unwrap();
        std::fs::write(app.join("sub").join("hidden.txt"), "H").unwrap();
        std::fs::write(asr.join("onnx.txt"), "O").unwrap();
        std::fs::write(dir.join("secret.txt"), "S").unwrap();
        let state = AboutState {
            asr_version: Some("0.20.0".into()),
            asr_problem: None,
            notice_dirs: vec![("app", app), ("asr", asr)],
        };
        let ids: Vec<String> = info(&state).notices.into_iter().map(|f| f.id).collect();
        assert_eq!(ids, ["app/a.txt", "app/b.txt", "asr/onnx.txt"]);
        assert_eq!(read(&state, "asr/onnx.txt").unwrap(), "O");
        for bad in [
            "app/sub/hidden.txt",
            "app/../secret.txt",
            "app/sub",
            "../secret.txt",
            "x/a.txt",
        ] {
            assert!(read(&state, bad).is_err(), "{bad}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
