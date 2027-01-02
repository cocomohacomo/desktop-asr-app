//! ウィンドウまわり: 録音のミニウィンドウ、タスクバーの状態表示、OS の通知（トースト）。
//!
//! ウェブビューの権限は `core:default` のまま（tools/check-no-network.sh）。ウィンドウの操作は
//! すべてこのアプリ独自のコマンドで行い、画面から OS の API を直接は呼ばない。

use messages::tr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde::Deserialize;
use tauri::window::{ProgressBarState, ProgressBarStatus};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalRect, PhysicalSize, State, WebviewUrl,
    WebviewWindow, WebviewWindowBuilder, Window, WindowEvent, Wry,
};
use tauri_plugin_notification::NotificationExt;

use crate::{alarm, applog, hung_page};

/// 主のウィンドウ。
pub const MAIN: &str = "main";
/// 録音のミニウィンドウ。
pub const RECORDER: &str = "recorder";

/// 主のウィンドウの題（タスクバーの状態表示を消したときに戻す）。
const MAIN_TITLE: &str = "VDoc Studio";

/// 主のウィンドウを閉じようとしたときに画面へ送るイベント（画面が確認してから `confirm_close`）。
pub const CLOSE_REQUESTED: &str = "app-close-requested";

/// 最大化・元に戻したときに画面へ送るイベント（最大化しているか）。
pub const MAXIMIZED: &str = "app-maximized";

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
    let app = window.app_handle();
    if window.label() == RECORDER {
        let recorder = app.state::<RecorderWindow>();
        match event {
            // 録音中であることが見えなくならないように、録音が終わるまで閉じない。
            WindowEvent::CloseRequested { api, .. } if recorder.pinned.load(Ordering::Acquire) => {
                api.prevent_close();
            }
            WindowEvent::Moved(at) => *locked(&recorder.position) = Some(*at),
            _ => {}
        }
        return;
    }
    if window.label() != MAIN {
        return;
    }
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            let guard = app.state::<CloseGuard>();
            if guard.active.load(Ordering::Acquire) && !guard.confirmed.load(Ordering::Acquire) {
                api.prevent_close();
                applog::log(tr!("shellWindowUi.onWindowEvent"));
                let _ = app.emit_to(MAIN, CLOSE_REQUESTED, ());
                // 画面が固まっていて受け取れないときは、本体が確認する。
                hung_page::close_requested(app);
            }
        }
        // 最小化・最大化・元に戻すと、大きさかフォーカスが変わる。
        WindowEvent::Resized(_) | WindowEvent::Focused(_) => {
            if let Ok(maximized) = window.is_maximized()
                && app
                    .state::<MainMaximized>()
                    .0
                    .swap(maximized, Ordering::AcqRel)
                    != maximized
            {
                let _ = app.emit_to(MAIN, MAXIMIZED, maximized);
            }
            if let Some(title) = window.state::<MainTitle>().now(window.is_minimized()) {
                let _ = window.set_title(&title);
            }
        }
        WindowEvent::Destroyed => {
            app.state::<RecorderWindow>()
                .pinned
                .store(false, Ordering::Release);
            if let Some(recorder) = app.get_webview_window(RECORDER) {
                let _ = recorder.destroy();
            }
        }
        _ => {}
    }
}

/// 持ち運び版のウェブビューのデータの置き場（主のウィンドウと同じにする）。
pub struct WebviewData(pub Option<PathBuf>);

/// ミニウィンドウを画面の端から離す幅（論理ピクセル）。
const RECORDER_MARGIN: f64 = 16.0;

/// ウィンドウまわりの状態を用意する。
pub fn manage(app: &impl Manager<Wry>, webview_data: Option<PathBuf>) {
    app.manage(WebviewData(webview_data));
    app.manage(CloseGuard::default());
    app.manage(RecorderWindow::default());
    app.manage(MainTitle::default());
    app.manage(MainMaximized::default());
    app.manage(alarm::Alarm::default());
}

/// 録音のミニウィンドウの状態。
#[derive(Default)]
pub struct RecorderWindow {
    /// 録音中: 閉じさせない。
    pinned: AtomicBool,
    /// 録音が始まって自動で出した（録音が終わったら閉じる）。
    opened_by_recording: AtomicBool,
    /// 利用者が最後に置いた位置。次に出すときも同じ所に出す。
    position: Mutex<Option<PhysicalPosition<i32>>>,
    /// 開く・閉じるを順に行う（ウィンドウのイベントを受ける主のスレッドでは取らない）。
    turn: Mutex<()>,
}

/// 録音のミニウィンドウを開く（開いていれば見えるようにする）。常に手前に表示する小さな窓。
///
/// `async` にするのは必須。同期のコマンドでウィンドウを作ると Windows では主のスレッドと
/// 取り合いになり、ミニウィンドウが白いまま（`about:blank`）止まる（Tauri の既知の制約）。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub async fn open_recorder_window(app: AppHandle) -> Result<(), String> {
    let state = app.state::<RecorderWindow>();
    let _turn = locked(&state.turn);
    // 利用者が自分で開いた窓は、録音が終わっても閉じない。
    state.opened_by_recording.store(false, Ordering::Release);
    show_recorder(&app, &state).map(|_| ())
}

/// 録音中はミニウィンドウを必ず出しておく。終わったら、自動で出した窓だけを閉じる。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub async fn keep_recorder_window(app: AppHandle, recording: bool) -> Result<(), String> {
    let state = app.state::<RecorderWindow>();
    let _turn = locked(&state.turn);
    state.pinned.store(recording, Ordering::Release);
    if recording {
        if show_recorder(&app, &state)? {
            state.opened_by_recording.store(true, Ordering::Release);
        }
        return Ok(());
    }
    if !state.opened_by_recording.swap(false, Ordering::AcqRel) {
        return Ok(());
    }
    match app.get_webview_window(RECORDER) {
        Some(window) => window.close().map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

/// ミニウィンドウを見えるようにする。新しく作ったら `true`。
fn show_recorder(app: &AppHandle, state: &RecorderWindow) -> Result<bool, String> {
    // キーボードのフォーカスは主のウィンドウに残す（常に手前の小窓が入力を奪うと、本文に打てない）。
    if let Some(window) = app.get_webview_window(RECORDER) {
        let _ = window.unminimize();
        return window.show().map(|()| false).map_err(|e| e.to_string());
    }
    let last = *locked(&state.position);
    // 枠・題名・影の無い透明な窓に、画面側が角の丸い面だけを描く。
    let mut builder =
        WebviewWindowBuilder::new(app, RECORDER, WebviewUrl::App("index.html".into()))
            .title(tr!("shellWindowUi.showRecorder"))
            .inner_size(380.0, 142.0)
            .min_inner_size(300.0, 142.0)
            .always_on_top(true)
            .decorations(false)
            .shadow(false)
            .maximizable(false)
            .minimizable(false)
            .skip_taskbar(true)
            .focused(false);
    #[cfg(not(target_os = "macos"))]
    {
        builder = builder.transparent(true);
    }
    if let Some(dir) = app.state::<WebviewData>().0.as_ref() {
        builder = builder.data_directory(dir.clone());
    }
    let window = builder.build().map_err(|e| e.to_string())?;
    // 中身を描く前（透明なうち）に置き場所を決める。決められない環境では OS に任せる。
    if let Some(at) = recorder_position(app, &window, last) {
        let _ = window.set_position(at);
    }
    Ok(true)
}

/// 前に置いた位置（今の画面に収まるとき）、無ければ主のウィンドウがある画面の右下。
fn recorder_position(
    app: &AppHandle,
    window: &WebviewWindow,
    last: Option<PhysicalPosition<i32>>,
) -> Option<PhysicalPosition<i32>> {
    let size = window.outer_size().ok()?;
    if let Some(at) = last
        && window
            .available_monitors()
            .ok()?
            .iter()
            .any(|m| fits(m.work_area(), at, size))
    {
        return Some(at);
    }
    let monitor = app.get_webview_window(MAIN)?.current_monitor().ok()??;
    Some(bottom_right(
        monitor.work_area(),
        size,
        monitor.scale_factor(),
    ))
}

/// 窓の全体が作業領域に入る。
fn fits(area: &PhysicalRect<i32, u32>, at: PhysicalPosition<i32>, size: PhysicalSize<u32>) -> bool {
    let inside = |at: i32, len: u32, start: i32, span: u32| {
        at >= start && i64::from(at) + i64::from(len) <= i64::from(start) + i64::from(span)
    };
    inside(at.x, size.width, area.position.x, area.size.width)
        && inside(at.y, size.height, area.position.y, area.size.height)
}

/// 作業領域の右下（端から少し離す）。
fn bottom_right(
    area: &PhysicalRect<i32, u32>,
    size: PhysicalSize<u32>,
    scale: f64,
) -> PhysicalPosition<i32> {
    #[allow(clippy::cast_possible_truncation)] // 端から離す幅は小さい
    let margin = (RECORDER_MARGIN * scale).round() as i64;
    let place = |start: i32, span: u32, len: u32| {
        let at = i64::from(start) + i64::from(span) - i64::from(len) - margin;
        i32::try_from(at.max(i64::from(start))).unwrap_or(start)
    };
    PhysicalPosition::new(
        place(area.position.x, area.size.width, size.width),
        place(area.position.y, area.size.height, size.height),
    )
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 押している間、ミニウィンドウを動かす（題名の帯が無いので、画面側の上の段をつかむ）。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub fn drag_recorder_window(app: AppHandle) -> Result<(), String> {
    match app.get_webview_window(RECORDER) {
        Some(window) => window.start_dragging().map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

/// 主のウィンドウを最後に見たときに最大化していたか。
#[derive(Default)]
pub struct MainMaximized(AtomicBool);

/// 画面が描くタイトルバーの操作。
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FrameAction {
    /// 押している間、ウィンドウを動かす。
    Drag,
    Minimize,
    /// 最大化と元の大きさを切り替える。
    ToggleMaximize,
    /// OS の × と同じ（録音中・未保存なら、画面が確認してから閉じる）。
    Close,
}

/// 主のウィンドウを動かす・最小化・最大化・閉じる（OS のタイトルバーを出さないので、画面から行う）。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub fn main_window_action(app: AppHandle, action: FrameAction) -> Result<(), String> {
    let Some(window) = app.get_webview_window(MAIN) else {
        return Ok(());
    };
    match action {
        FrameAction::Drag => window.start_dragging(),
        FrameAction::Minimize => window.minimize(),
        FrameAction::ToggleMaximize => match window.is_maximized() {
            Ok(true) => window.unmaximize(),
            Ok(false) => window.maximize(),
            Err(e) => Err(e),
        },
        FrameAction::Close => window.close(),
    }
    .map_err(|e| e.to_string())
}

/// 主のウィンドウを最大化しているか。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub fn main_window_maximized(app: AppHandle) -> bool {
    app.get_webview_window(MAIN)
        .is_some_and(|window| window.is_maximized().unwrap_or(false))
}

/// 主のウィンドウを前へ出す（ミニウィンドウの「本体を開く」、録音を始められなかったとき）。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub fn show_main_window(app: AppHandle) -> Result<(), String> {
    let window = app
        .get_webview_window(MAIN)
        .ok_or_else(|| tr!("shellWindowUi.showMainWindow").to_string())?;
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
    /// 最小化しているときに出す状態（例「録音中 01:23」）。
    pub minimized_label: String,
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

/// 最小化しているときの題。タスクバーで切れても状態が読めるように、短い名前を頭に置く。
fn minimized_title(label: &str) -> String {
    format!("VDoc - {label}")
}

/// 主のウィンドウの題（ふだんと、最小化しているとき）。
#[derive(Debug, Default)]
pub struct MainTitle(Mutex<Option<(String, String)>>);

impl MainTitle {
    /// 最小化しているかに合わせた題（分からない環境では、ふだんの題）。
    fn now(&self, minimized: tauri::Result<bool>) -> Option<String> {
        let (shown, short) = locked(&self.0).clone()?;
        Some(if minimized.unwrap_or(false) {
            short
        } else {
            shown
        })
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
    *locked(&app.state::<MainTitle>().0) = Some((
        taskbar_title(status.label.as_deref()),
        minimized_title(&status.minimized_label),
    ));
    if let Some(title) = app.state::<MainTitle>().now(window.is_minimized()) {
        window.set_title(&title).map_err(|e| e.to_string())?;
    }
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
        assert_eq!(minimized_title("録音中 00:12"), "VDoc - 録音中 00:12");
    }

    #[test]
    fn ミニウィンドウは右下に出し画面の外の位置は使わない() {
        let area = PhysicalRect {
            position: PhysicalPosition::new(1920, 0),
            size: PhysicalSize::new(1920, 1040),
        };
        let size = PhysicalSize::new(380, 160);
        let at = bottom_right(&area, size, 1.0);
        assert_eq!(at, PhysicalPosition::new(3444, 864));
        assert!(fits(&area, at, size));
        // 画面を外した後・最小化の位置。
        assert!(!fits(&area, PhysicalPosition::new(100, 100), size));
        assert!(!fits(&area, PhysicalPosition::new(-32000, -32000), size));
        assert!(!fits(&area, PhysicalPosition::new(3600, 864), size));
    }

    #[test]
    fn 録音中は赤の満タンで進み具合は100までに抑える() {
        let recording = progress_state(&TaskbarStatus {
            label: None,
            minimized_label: String::new(),
            progress: TaskbarProgress::Recording,
            value: None,
        });
        assert!(matches!(recording.status, Some(ProgressBarStatus::Error)));
        assert_eq!(recording.progress, Some(100));
        let normal = progress_state(&TaskbarStatus {
            label: None,
            minimized_label: String::new(),
            progress: TaskbarProgress::Normal,
            value: Some(250),
        });
        assert_eq!(normal.progress, Some(100));
        let none = progress_state(&TaskbarStatus {
            label: None,
            minimized_label: String::new(),
            progress: TaskbarProgress::None,
            value: Some(3),
        });
        assert!(matches!(none.status, Some(ProgressBarStatus::None)));
        assert_eq!(none.progress, None);
    }
}
