//! ウィンドウまわり: 録音のミニウィンドウ、タスクバーの状態表示、OS の通知（トースト）。
//!
//! ウェブビューの権限は `core:default` のまま（tools/check-no-network.sh）。ウィンドウの操作は
//! すべてこのアプリ独自のコマンドで行い、画面から OS の API を直接は呼ばない。

use std::path::PathBuf;

use serde::Deserialize;
use tauri::window::{ProgressBarState, ProgressBarStatus};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_notification::NotificationExt;

/// 主のウィンドウ。
pub const MAIN: &str = "main";
/// 録音のミニウィンドウ。
pub const RECORDER: &str = "recorder";

/// 主のウィンドウの題（タスクバーの状態表示を消したときに戻す）。
const MAIN_TITLE: &str = "Desktop ASR";

/// 持ち運び版のウェブビューのデータの置き場（主のウィンドウと同じにする）。
pub struct WebviewData(pub Option<PathBuf>);

/// 録音のミニウィンドウを開く（開いていれば前へ出す）。常に手前に表示する小さな窓。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub fn open_recorder_window(app: AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(RECORDER) {
        let _ = window.unminimize();
        window.show().map_err(|e| e.to_string())?;
        return window.set_focus().map_err(|e| e.to_string());
    }
    let mut builder =
        WebviewWindowBuilder::new(&app, RECORDER, WebviewUrl::App("index.html".into()))
            .title("録音 — Desktop ASR")
            .inner_size(380.0, 128.0)
            .min_inner_size(300.0, 120.0)
            .always_on_top(true)
            .maximizable(false)
            .focused(true);
    if let Some(dir) = app.state::<WebviewData>().0.as_ref() {
        builder = builder.data_directory(dir.clone());
    }
    builder.build().map(|_| ()).map_err(|e| e.to_string())
}

/// 主のウィンドウを前へ出す（ミニウィンドウの「本体を開く」、録音を始められなかったとき）。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub fn show_main_window(app: AppHandle) -> Result<(), String> {
    let window = app
        .get_webview_window(MAIN)
        .ok_or_else(|| "主のウィンドウがありません。".to_string())?;
    let _ = window.unminimize();
    window.show().map_err(|e| e.to_string())?;
    window.set_focus().map_err(|e| e.to_string())
}

/// ミニウィンドウを閉じる。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub fn close_recorder_window(app: AppHandle) -> Result<(), String> {
    match app.get_webview_window(RECORDER) {
        Some(window) => window.close().map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

/// タスクバーの進み具合の表示。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TaskbarProgress {
    /// 出さない。
    None,
    /// 進み具合（`value` %）。
    Normal,
    /// 進み具合が分からない処理中。
    Indeterminate,
    /// 一時停止（黄）。
    Paused,
    /// 録音中の印（赤）。
    Recording,
}

/// タスクバーの状態表示（最小化しても見える: 題とボタンの進み具合）。
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskbarStatus {
    /// 題の頭に付ける状態（例「● 録音中 01:23」）。無ければアプリ名だけに戻す。
    pub label: Option<String>,
    pub progress: TaskbarProgress,
    /// 0〜100（`Normal` のとき）。
    pub value: Option<u64>,
}

/// 題を組み立てる（状態があれば「状態 — アプリ名」）。
pub fn taskbar_title(label: Option<&str>) -> String {
    match label.map(str::trim).filter(|l| !l.is_empty()) {
        Some(label) => format!("{label} — {MAIN_TITLE}"),
        None => MAIN_TITLE.to_owned(),
    }
}

fn progress_state(status: &TaskbarStatus) -> ProgressBarState {
    let (status_kind, progress) = match status.progress {
        TaskbarProgress::None => (ProgressBarStatus::None, None),
        TaskbarProgress::Normal => (
            ProgressBarStatus::Normal,
            Some(status.value.unwrap_or(0).min(100)),
        ),
        TaskbarProgress::Indeterminate => (ProgressBarStatus::Indeterminate, None),
        TaskbarProgress::Paused => (
            ProgressBarStatus::Paused,
            Some(status.value.unwrap_or(100).min(100)),
        ),
        // 赤い満タンの帯を「録音中」の印に使う（Windows のタスクバーで目立つ）。
        TaskbarProgress::Recording => (ProgressBarStatus::Error, Some(100)),
    };
    ProgressBarState {
        status: Some(status_kind),
        progress,
    }
}

/// 主のウィンドウの題とタスクバーの進み具合を変える。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub fn set_taskbar_status(app: AppHandle, status: TaskbarStatus) -> Result<(), String> {
    let Some(window) = app.get_webview_window(MAIN) else {
        return Ok(());
    };
    window
        .set_title(&taskbar_title(status.label.as_deref()))
        .map_err(|e| e.to_string())?;
    // 進み具合を出せない OS（Linux の一部）では題だけにする。
    let _ = window.set_progress_bar(progress_state(&status));
    Ok(())
}

/// OS の通知（トースト）を出す。出せなくても処理は続ける（画面の通知は別に出す）。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub fn notify(app: AppHandle, title: String, body: String) -> Result<(), String> {
    app.notification()
        .builder()
        .title(title)
        .body(body)
        .show()
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 題は状態があれば頭に付けて無ければアプリ名だけ() {
        assert_eq!(
            taskbar_title(Some("● 録音中 00:12")),
            "● 録音中 00:12 — Desktop ASR"
        );
        assert_eq!(taskbar_title(Some("  ")), "Desktop ASR");
        assert_eq!(taskbar_title(None), "Desktop ASR");
    }

    #[test]
    fn 録音中は赤の満タンで進み具合は100までに抑える() {
        let recording = progress_state(&TaskbarStatus {
            label: None,
            progress: TaskbarProgress::Recording,
            value: None,
        });
        assert!(matches!(recording.status, Some(ProgressBarStatus::Error)));
        assert_eq!(recording.progress, Some(100));
        let normal = progress_state(&TaskbarStatus {
            label: None,
            progress: TaskbarProgress::Normal,
            value: Some(250),
        });
        assert_eq!(normal.progress, Some(100));
        let none = progress_state(&TaskbarStatus {
            label: None,
            progress: TaskbarProgress::None,
            value: Some(3),
        });
        assert!(matches!(none.status, Some(ProgressBarStatus::None)));
        assert_eq!(none.progress, None);
    }
}
