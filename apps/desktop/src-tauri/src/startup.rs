//! 起動中の表示と、起動にかかった時間の記録。
//!
//! Windows ではウェブビュー（`WebView2`）の準備が済むまで画面に何も出ないので、先に小さな窓で
//! 起動中だと見せる（`startup-splash`）。主の画面は、中身を読み終えたら出して小さな窓を閉じる。
//! 読み終わった知らせが来ないとき（[`SHOW_ANYWAY`]）も主の画面を出し、隠れたままにしない。
//! 起動に失敗したときは、プロセスと一緒に小さな窓も消える。

use messages::tr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use contract::{CoreEvent, LiveEngineState};
use tauri::{AppHandle, Manager, WebviewWindow};

use crate::{applog, window_ui};

/// 主の画面を、中身を読み終えるまで隠しておくか（起動中の窓を出せる OS だけ）。
const HIDE_UNTIL_LOADED: bool = cfg!(windows);

/// 中身を読み終えた知らせが来なくても、主の画面を出すまでの時間。
const SHOW_ANYWAY: Duration = Duration::from_secs(20);

/// 画面の知らせが来なくても、音声認識のモデルを読み込み始めるまでの時間。
const PAGE_WAIT: Duration = Duration::from_secs(5);

static STARTED: OnceLock<Instant> = OnceLock::new();
static SPLASH: Mutex<Option<startup_splash::Splash>> = Mutex::new(None);
static SHOWN: AtomicBool = AtomicBool::new(false);
/// 主の画面の中身を読み終えた（`wait_for_page` が待つ）。
static PAGE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
static ENGINE_READY: AtomicBool = AtomicBool::new(false);

/// 時間を測り始める。
pub fn begin() {
    let _ = STARTED.set(Instant::now());
}

/// `begin` からの時間をログに残す（どこで待たせているかを利用者の PC で確かめるため）。
pub fn mark(stage: &str) {
    if let Some(started) = STARTED.get() {
        applog::log(&tr!(
            "shellStartup.mark",
            stage = stage,
            as_millis = started.elapsed().as_millis()
        ));
    }
}

/// 起動中の窓を出す。
pub fn show_splash(app: &AppHandle) {
    let splash = startup_splash::Splash::show(
        startup_splash::Text {
            name: "VDoc Studio",
            status: tr!("shellStartup.showSplash"),
            slow: tr!("shellStartup.showSplash2"),
        },
        SHOW_ANYWAY,
    );
    *SPLASH.lock().unwrap_or_else(PoisonError::into_inner) = Some(splash);
    if HIDE_UNTIL_LOADED {
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(SHOW_ANYWAY);
            if let Some(window) = app.get_webview_window(window_ui::MAIN) {
                reveal(&window, tr!("shellStartup.showSplash3"));
            }
        });
    }
}

/// 主の画面の中身を読み終えた。
pub fn page_loaded(window: &WebviewWindow) {
    reveal(window, tr!("shellStartup.pageLoaded"));
    let (loaded, changed) = &PAGE;
    *loaded.lock().unwrap_or_else(PoisonError::into_inner) = true;
    changed.notify_all();
}

/// 画面が出るまで待つ。来ないときも [`PAGE_WAIT`] で戻る。画面が出た後はすぐ戻る。
pub fn wait_for_page() {
    let (loaded, changed) = &PAGE;
    let loaded = loaded.lock().unwrap_or_else(PoisonError::into_inner);
    let _ = changed
        .wait_timeout_while(loaded, PAGE_WAIT, |loaded| !*loaded)
        .unwrap_or_else(PoisonError::into_inner);
}

/// 主の画面を隠して作るか。いちど出した後に作り直す画面は隠さない（[`reveal`] は最初の 1 回だけ）。
pub fn hide_until_loaded() -> bool {
    HIDE_UNTIL_LOADED && !SHOWN.load(Ordering::Acquire)
}

/// 主の画面を出し、起動中の窓を閉じる（最初の 1 回だけ）。
fn reveal(window: &WebviewWindow, stage: &str) {
    if SHOWN.swap(true, Ordering::AcqRel) {
        return;
    }
    if HIDE_UNTIL_LOADED {
        let _ = window.show();
        let _ = window.set_focus();
    }
    // 主の画面を出してから閉じる（何も無い瞬間を作らない）。
    drop(SPLASH.lock().unwrap_or_else(PoisonError::into_inner).take());
    mark(stage);
}

/// コアのイベントから、音声認識の準備ができた時を記録する（最初の 1 回だけ）。
pub fn engine_event(event: &CoreEvent) {
    if let CoreEvent::StatusChanged { status } = event
        && status.engines.live == LiveEngineState::Ready
        && !ENGINE_READY.swap(true, Ordering::AcqRel)
    {
        mark(tr!("shellStartup.engineEvent"));
    }
}
