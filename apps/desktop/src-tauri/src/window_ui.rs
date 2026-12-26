//! ウィンドウまわり: 録音のミニウィンドウ、タスクバーの状態表示、OS の通知（トースト）。
//!
//! ウェブビューの権限は `core:default` のまま（tools/check-no-network.sh）。ウィンドウの操作は
//! すべてこのアプリ独自のコマンドで行い、画面から OS の API を直接は呼ばない。

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Deserialize;
use tauri::window::{ProgressBarState, ProgressBarStatus};
use tauri::{
    AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder, Window, WindowEvent,
};
use tauri_plugin_notification::NotificationExt;

use crate::hung_page;

/// 主のウィンドウ。
pub const MAIN: &str = "main";
/// 録音のミニウィンドウ。
pub const RECORDER: &str = "recorder";

/// 主のウィンドウの題（タスクバーの状態表示を消したときに戻す）。
const MAIN_TITLE: &str = "VDoc Studio";

/// 主のウィンドウを閉じようとしたときに画面へ送るイベント（画面が確認してから `confirm_close`）。
pub const CLOSE_REQUESTED: &str = "app-close-requested";

/// 閉じる前の確認。画面が確認を引き受けている（`set_close_guard(true)`）あいだだけ、
/// 主のウィンドウを閉じる操作を止めて画面に聞く。画面が読み込めていないときは止めない
/// （閉じられなくならないように）。
#[derive(Default)]
pub struct CloseGuard {
    active: AtomicBool,
    confirmed: AtomicBool,
}

impl CloseGuard {
    /// 画面を作り直す: 新しい画面が引き受けるまでは、起動した直後と同じに扱う。
    pub fn reset(&self) {
        self.active.store(false, Ordering::Release);
        self.confirmed.store(false, Ordering::Release);
    }
}

/// 画面が閉じる前の確認を引き受ける・やめる。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub fn set_close_guard(guard: State<'_, CloseGuard>, active: bool) {
    guard.active.store(active, Ordering::Release);
}

/// 画面が確認した: 主のウィンドウを閉じる（ミニウィンドウも閉じ、アプリが終わる）。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub fn confirm_close(app: AppHandle, guard: State<'_, CloseGuard>) -> Result<(), String> {
    guard.confirmed.store(true, Ordering::Release);
    match app.get_webview_window(MAIN) {
        Some(window) => window.destroy().map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

/// ウィンドウのイベント: 主のウィンドウを閉じる前に画面へ確認を頼み、閉じたらミニウィンドウも閉じる
/// （ミニウィンドウだけが残って録音が続くことがないように）。
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    if window.label() != MAIN {
        return;
    }
    let app = window.app_handle();
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            let guard = app.state::<CloseGuard>();
            if guard.active.load(Ordering::Acquire) && !guard.confirmed.load(Ordering::Acquire) {
                api.prevent_close();
                let _ = app.emit_to(MAIN, CLOSE_REQUESTED, ());
                // 画面が固まっていて受け取れないときは、本体が確認する。
                hung_page::close_requested(app);
            }
        }
        WindowEvent::Destroyed => {
            if let Some(recorder) = app.get_webview_window(RECORDER) {
                let _ = recorder.destroy();
            }
        }
        _ => {}
    }
}

/// 持ち運び版のウェブビューのデータの置き場（主のウィンドウと同じにする）。
pub struct WebviewData(pub Option<PathBuf>);

/// 録音のミニウィンドウを開く（開いていれば前へ出す）。常に手前に表示する小さな窓。
///
/// `async` にするのは必須。同期のコマンドでウィンドウを作ると Windows では主のスレッドと
/// 取り合いになり、ミニウィンドウが白いまま（`about:blank`）止まる（Tauri の既知の制約）。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub async fn open_recorder_window(app: AppHandle) -> Result<(), String> {
    // キーボードのフォーカスは主のウィンドウに残す（常に手前の小窓が入力を奪うと、本文に打てない）。
    if let Some(window) = app.get_webview_window(RECORDER) {
        let _ = window.unminimize();
        return window.show().map_err(|e| e.to_string());
    }
    let mut builder =
        WebviewWindowBuilder::new(&app, RECORDER, WebviewUrl::App("index.html".into()))
            .title("録音 — VDoc Studio")
            .inner_size(380.0, 128.0)
            .min_inner_size(300.0, 120.0)
            .always_on_top(true)
            .maximizable(false)
            .focused(false);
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
            "● 録音中 00:12 — VDoc Studio"
        );
        assert_eq!(taskbar_title(Some("  ")), "VDoc Studio");
        assert_eq!(taskbar_title(None), "VDoc Studio");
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
