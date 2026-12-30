//! 「このアプリについて」（W3-2・W3-3）: 版、音声認識の版と状態、同梱のライセンス文書。
//!
//! ライセンス文書は 2 か所: アプリと依存のもの（`licenses/`、`tools/package/third-party-notices.mjs`
//! が作る）と、音声認識一式のもの（`asr/licenses/`、`stage-asr` が集める）。画面が読めるのは、
//! その 2 つのフォルダに直接あるファイルだけ（名前で選び、パスは受け取らない）。

use messages::tr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::Serialize;

/// 読み込むライセンス文書の上限（同梱の一覧は 1 MB 弱）。
const MAX_NOTICE_BYTES: u64 = 4 * 1024 * 1024;

/// 起動時に決まる情報。音声認識の分は、ライブラリを裏で読み込んでから入る。
#[derive(Debug, Clone, Default)]
pub struct AboutState(Arc<Mutex<About>>);

#[derive(Debug, Clone, Default)]
struct About {
    asr_version: Option<String>,
    /// 音声認識を使えない理由（使えるなら `None`）。
    asr_problem: Option<String>,
    /// `(グループ, フォルダ)`。グループは `app` か `asr`。
    notice_dirs: Vec<(&'static str, PathBuf)>,
}

impl AboutState {
    /// `app`: アプリのライセンス文書の場所、`asr`: 音声認識が決まるまで探す場所。
    pub fn new(app: Vec<PathBuf>, asr: Vec<PathBuf>) -> Self {
        let group = |name, dirs: Vec<PathBuf>| dirs.into_iter().map(move |dir| (name, dir));
        Self(Arc::new(Mutex::new(About {
            asr_version: None,
            asr_problem: Some(tr!("shellAbout.aboutStateNew").into()),
            notice_dirs: group("app", app).chain(group("asr", asr)).collect(),
        })))
    }

    /// 音声認識の状態が決まった（使えるなら版とモデルの場所、使えなければ理由）。
    pub fn set_asr(&self, asr: Result<(String, PathBuf), String>) {
        let mut about = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match asr {
            Ok((version, root)) => {
                about.asr_version = Some(version);
                about.asr_problem = None;
                about.notice_dirs.retain(|(group, _)| *group != "asr");
                about.notice_dirs.push(("asr", root.join("licenses")));
            }
            Err(reason) => about.asr_problem = Some(reason),
        }
    }

    fn get(&self) -> About {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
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
    let state = state.get();
    AppInfo {
        version: env!("CARGO_PKG_VERSION"),
        asr_version: state.asr_version,
        asr_problem: state.asr_problem,
        notices: list(&state.notice_dirs)
            .into_iter()
            .map(|(f, _)| f)
            .collect(),
    }
}

/// 一覧にある文書だけを読む（UTF-8 でない部分は置き換える）。
pub fn read(state: &AboutState, id: &str) -> Result<String, String> {
    let Some((_, path)) = list(&state.get().notice_dirs)
        .into_iter()
        .find(|(f, _)| f.id == id)
    else {
        return Err(tr!("shellAbout.read", id = id));
    };
    let len = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
    if len > MAX_NOTICE_BYTES {
        return Err(tr!("shellAbout.read2", id = id, len = len));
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
        let state = AboutState::new(vec![app], vec![asr]);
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
    #[test]
    fn 音声認識の状態は決まってから入る() {
        let state = AboutState::new(Vec::new(), vec![PathBuf::from("bundled/licenses")]);
        assert_eq!(info(&state).asr_version, None);
        assert!(info(&state).asr_problem.is_some_and(|p| p.contains("準備")));
        state.set_asr(Err("欠けています".into()));
        assert_eq!(info(&state).asr_problem.as_deref(), Some("欠けています"));
        assert_eq!(state.get().notice_dirs.len(), 1);
        state.set_asr(Ok(("0.20.0".into(), PathBuf::from("root"))));
        let about = state.get();
        assert_eq!(about.asr_version.as_deref(), Some("0.20.0"));
        assert_eq!(about.asr_problem, None);
        assert_eq!(
            about.notice_dirs,
            vec![("asr", PathBuf::from("root").join("licenses"))]
        );
    }
}
