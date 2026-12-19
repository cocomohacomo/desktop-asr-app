//! エクスプローラーで .vdoc を開いたとき（ファイルの関連付け）に渡るパスを、UI の「開く」へ渡す。
//!
//! - 起動時の引数のパスは、UI が準備できてから `take_launch_files` で受け取る。
//! - すでに起動しているときは、単一起動の仕組みが 2 つ目の起動の引数をここへ渡す。
//!   主のウィンドウへ `open-files` を知らせ、UI が同じく `take_launch_files` で受け取る。
//! - 開くのは UI の通常の手順（未保存の確認つき）。ここでは開かない。
//! - 一度に開けるプロジェクトは 1 つなので、UI は受け取ったうち最後のものを開く（製品の仕様）。
//!   溜めておくのは最近の [`MAX_PENDING`] 件まで、同じパスは 1 件にまとめる（REV5-005）。

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard, PoisonError};

use tauri::{AppHandle, Emitter, State};

/// 溜めておくパスの上限（古いものから捨てる）。UI が受け取れないまま起動を繰り返されても増え続けない。
pub const MAX_PENDING: usize = 16;

/// UI へ渡す前の .vdoc のパス（古い順）。
#[derive(Default)]
pub struct LaunchFiles(Mutex<Vec<String>>);

impl LaunchFiles {
    pub fn new(paths: Vec<String>) -> Self {
        let files = Self::default();
        files.push(paths);
        files
    }

    /// 中身は文字列の並びだけなので、ほかのスレッドが途中で落ちても使い続けてよい（黙って捨てない）。
    fn pending(&self) -> MutexGuard<'_, Vec<String>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn push(&self, paths: Vec<String>) {
        let mut pending = self.pending();
        for path in paths {
            // 同じファイルは最後に開かれた順へ移す。
            pending.retain(|p| p != &path);
            pending.push(path);
        }
        let excess = pending.len().saturating_sub(MAX_PENDING);
        pending.drain(..excess);
    }

    fn take(&self) -> Vec<String> {
        std::mem::take(&mut *self.pending())
    }
}

/// 起動の引数から .vdoc のパスを取り出す（先頭は実行ファイル）。相対パスは `cwd` から解く。
pub fn vdoc_paths<I>(args: I, cwd: &Path) -> Vec<String>
where
    I: IntoIterator<Item = String>,
{
    args.into_iter()
        .skip(1)
        .filter(|arg| !arg.starts_with('-'))
        .map(PathBuf::from)
        .filter(|path| {
            path.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case("vdoc"))
        })
        .map(|path| {
            if path.is_absolute() {
                path
            } else {
                cwd.join(path)
            }
        })
        .map(|path| path.to_string_lossy().into_owned())
        .collect()
}

/// 2 つ目の起動の引数を受け取り、主のウィンドウへ知らせる。
pub fn forward(app: &AppHandle, args: Vec<String>, cwd: &str) {
    let paths = vdoc_paths(args, Path::new(cwd));
    if paths.is_empty() {
        return;
    }
    if let Some(state) = tauri::Manager::try_state::<LaunchFiles>(app) {
        state.push(paths);
    }
    let _ = app.emit_to(crate::window_ui::MAIN, "open-files", ());
}

/// まだ開いていない .vdoc のパスを受け取る（受け取ると空になる）。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub fn take_launch_files(state: State<'_, LaunchFiles>) -> Vec<String> {
    state.take()
}

#[cfg(test)]
mod tests {
    use super::{LaunchFiles, MAX_PENDING, vdoc_paths};
    use std::path::Path;

    #[test]
    fn pending_files_are_deduplicated_and_capped() {
        let files = LaunchFiles::new(vec!["a.vdoc".into(), "b.vdoc".into()]);
        files.push(vec!["a.vdoc".into()]);
        assert_eq!(files.take(), ["b.vdoc", "a.vdoc"]);
        assert_eq!(files.take().len(), 0);
        files.push((0..100).map(|i| format!("{i}.vdoc")).collect());
        let kept = files.take();
        assert_eq!(kept.len(), MAX_PENDING);
        assert_eq!(kept.last().map(String::as_str), Some("99.vdoc"));
    }

    #[test]
    fn only_vdoc_arguments_are_taken_and_relative_ones_resolved() {
        // 絶対パスは OS ごとに形が違う（Windows はドライブ付き）ので、一時フォルダから作る。
        let cwd = std::env::temp_dir().join("work");
        let absolute = std::env::temp_dir().join("録音.vdoc");
        let args = vec![
            "desktop-asr".to_string(),
            "--flag".to_string(),
            "会議.VDOC".to_string(),
            absolute.to_string_lossy().into_owned(),
            "音声.wav".to_string(),
        ];
        let paths = vdoc_paths(args, &cwd);
        assert_eq!(
            paths,
            [
                cwd.join("会議.VDOC").to_string_lossy().into_owned(),
                absolute.to_string_lossy().into_owned(),
            ]
        );
        assert_eq!(
            vdoc_paths(["desktop-asr".to_string()], Path::new(".")).len(),
            0
        );
    }
}
