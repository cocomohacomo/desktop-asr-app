//! 画面（ウェブビュー）が固まったときの逃げ道。
//!
//! 閉じる操作は、ふだん画面が受け取って確認する（[`window_ui::CloseGuard`]）。画面が固まると
//! その確認が出ず、録音も止められない。そこで、受け取った返事が [`ANSWER_WAIT`] 来ないときだけ、
//! OS の確認画面を本体から出す。選べば録音を通常の道（`StopRecording`）で止め、画面だけを
//! 作り直す。文書・認識・控えは本体にあるので、作り直した画面にそのまま出る。

use messages::tr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use app_core::CoreHandle;
use contract::{Command, CommandResult, CoreEvent, RecordingState};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

use crate::{CoreState, applog, window_ui};

/// 閉じる操作を画面が受け取った返事を待つ時間。
///
/// 返事は受け取ってすぐ（確認の前に）返るので、ふだんは数ミリ秒で届く。大きな文書を開く・置き換える
/// などで画面が一時的に忙しいだけなら数秒で返るので、それより長くする。長すぎると、× を押しても
/// 何も起きないように見える。
const ANSWER_WAIT: Duration = Duration::from_secs(5);

/// 画面へ送る、動いているかの問い合わせ（画面は `page_alive` で答える）。
const PING: &str = "app-page-ping";

/// 問い合わせの間隔。
const PING_EVERY: Duration = Duration::from_secs(4);

/// 続けてこの回数だけ返事が無ければ、OS のタイトルバーを出す。
const PINGS_MISSED: u32 = 3;

/// 作り直す前に、古いウィンドウが消えるのを待つ上限。
const DESTROY_WAIT: Duration = Duration::from_secs(5);

/// 閉じる操作への返事と、画面の作り直しの状態。
#[derive(Default)]
pub struct HungPage {
    /// 閉じる操作を画面へ送った回数。
    asked: AtomicU64,
    /// 画面が受け取ったと返事をした、最後の回。
    answered: AtomicU64,
    /// 返事を待っている・確認画面を出している（重ねて出さない）。
    watching: AtomicBool,
    /// 画面を作り直している（ウィンドウが無くなってもアプリを終わらせない）。
    reopening: AtomicBool,
    recording: AtomicBool,
    /// 画面がタイトルバーを描いている（問い合わせに答えられる）。
    framed: AtomicBool,
    /// 問い合わせの返事を待っている。
    pinged: AtomicBool,
}

impl HungPage {
    /// 閉じる操作を画面へ送った。見張りを始めるなら true。
    fn ask(&self) -> bool {
        self.asked.fetch_add(1, Ordering::SeqCst);
        !self.watching.swap(true, Ordering::SeqCst)
    }

    /// 画面が受け取った（それまでに送った分すべて）。
    fn answer(&self) {
        self.answered
            .store(self.asked.load(Ordering::Acquire), Ordering::Release);
    }

    /// 見張りを終える。`seen` より後に頼んだ分が残っていれば、続けて見張る（`true`）。
    /// 終わりぎわの操作は [`Self::ask`] が「もう見張っている」と見て、見張りを始めていない。
    fn rewatch(&self, seen: u64) -> bool {
        self.watching.store(false, Ordering::SeqCst);
        self.asked.load(Ordering::SeqCst) > seen
            && self.unanswered()
            && !self.watching.swap(true, Ordering::SeqCst)
    }

    fn unanswered(&self) -> bool {
        self.answered.load(Ordering::Acquire) < self.asked.load(Ordering::Acquire)
    }

    pub fn reopening(&self) -> bool {
        self.reopening.load(Ordering::Acquire)
    }

    fn observe(&self, event: &CoreEvent) {
        if let CoreEvent::StatusChanged { status } = event {
            self.recording.store(
                matches!(
                    status.recording.state,
                    RecordingState::Starting | RecordingState::Recording | RecordingState::Paused
                ),
                Ordering::Release,
            );
        }
    }
}

/// 録音中かどうかと、画面が動いているかを、画面に頼らずに知る。
pub fn watch(app: &AppHandle, core: &CoreHandle) {
    app.manage(HungPage::default());
    watch_frame(app);
    let app = app.clone();
    core.subscribe_posted(Box::new(move |event| {
        app.state::<HungPage>().observe(event);
        true
    }));
}

/// 画面が動いている（タイトルバーを描いたとき、問い合わせを受け取ったとき）。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub fn page_alive(page: State<'_, HungPage>) {
    page.framed.store(true, Ordering::Release);
    page.pinged.store(false, Ordering::Release);
}

/// 画面が固まると、画面が描いているタイトルバー（移動・最小化・閉じる）も効かなくなる。
/// 返事が続けて無いあいだだけ OS のタイトルバーを出し、戻ったら隠す。
fn watch_frame(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        let mut missed = 0;
        loop {
            std::thread::sleep(PING_EVERY);
            let page = app.state::<HungPage>();
            let Some(window) = app.get_webview_window(window_ui::MAIN) else {
                missed = 0;
                continue;
            };
            if !page.framed.load(Ordering::Acquire) {
                missed = 0;
                continue;
            }
            if page.pinged.swap(true, Ordering::AcqRel) {
                missed += 1;
                if missed == PINGS_MISSED {
                    applog::log(tr!("shellHungPage.watchFrame"));
                    let _ = window.set_decorations(true);
                }
                continue;
            }
            if missed >= PINGS_MISSED {
                applog::log(tr!("shellHungPage.watchFrame2"));
                let _ = window.set_decorations(false);
            }
            missed = 0;
            let _ = app.emit_to(window_ui::MAIN, PING, ());
        }
    });
}

/// 画面が閉じる操作を受け取った（確認を出すのはこの後）。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub fn close_request_received(page: State<'_, HungPage>) {
    page.answer();
}

/// 閉じる操作を画面へ送った: 返事が来なければ、OS の確認画面を出す。
pub fn close_requested(app: &AppHandle) {
    if !app.state::<HungPage>().ask() {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(ANSWER_WAIT);
        let page = app.state::<HungPage>();
        loop {
            let mut seen = page.asked.load(Ordering::SeqCst);
            if page.unanswered() {
                applog::log(tr!("shellHungPage.closeRequested"));
                offer_reopen(&app, &page);
                // 確認画面を出している間の操作は、その返事で済んでいる。
                seen = page.asked.load(Ordering::SeqCst);
            }
            if !page.rewatch(seen) {
                return;
            }
            // 見ている終わりぎわに、もう一度閉じる操作があった。
            std::thread::sleep(ANSWER_WAIT);
        }
    });
}

fn offer_reopen(app: &AppHandle, page: &HungPage) {
    let recording = page.recording.load(Ordering::Acquire);
    let (message, action) = if recording {
        (
            tr!("shellHungPage.offerReopen"),
            tr!("shellHungPage.offerReopen2"),
        )
    } else {
        (
            tr!("shellHungPage.offerReopen3"),
            tr!("shellHungPage.offerReopen4"),
        )
    };
    let accepted = app
        .dialog()
        .message(message)
        .title("VDoc Studio")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::OkCancelCustom(
            action.into(),
            tr!("shellHungPage.offerReopen5").into(),
        ))
        .blocking_show();
    if !accepted {
        applog::log(tr!("shellHungPage.offerReopen6"));
        return;
    }
    if recording {
        let core = app.state::<CoreState>().0.clone();
        if let CommandResult::Rejected { message, .. } = core.execute(Command::StopRecording) {
            applog::log(&tr!("shellHungPage.offerReopen7", message = message));
        }
    }
    // 確認画面を出している間に画面が戻っていたら、作り直さない（画面の側の確認が出ている）。
    if !page.unanswered() {
        return;
    }
    if let Err(e) = reopen(app, page) {
        // 画面を出せないままでは使えない。通常の終了で録音の末尾と控えを書き切る。
        applog::log(&tr!("shellHungPage.offerReopen8", e = e));
        app.exit(1);
    }
}

fn reopen(app: &AppHandle, page: &HungPage) -> Result<(), String> {
    applog::log(tr!("shellHungPage.reopen"));
    page.reopening.store(true, Ordering::Release);
    let result = replace_window(app);
    page.answer();
    page.reopening.store(false, Ordering::Release);
    result
}

fn replace_window(app: &AppHandle) -> Result<(), String> {
    if let Some(window) = app.get_webview_window(window_ui::MAIN) {
        #[cfg(target_os = "linux")]
        crate::linux_render::end_page_process(&window);
        window.destroy().map_err(|e| e.to_string())?;
    }
    let step = Duration::from_millis(50);
    let mut waited = Duration::ZERO;
    while app.get_webview_window(window_ui::MAIN).is_some() {
        if waited >= DESTROY_WAIT {
            return Err(tr!("shellHungPage.replaceWindow").into());
        }
        std::thread::sleep(step);
        waited += step;
    }
    app.state::<window_ui::CloseGuard>().reset();
    // 新しい画面がタイトルバーを描くまでは問い合わせない。
    let page = app.state::<HungPage>();
    page.framed.store(false, Ordering::Release);
    page.pinged.store(false, Ordering::Release);
    crate::open_main_window(app).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_that_answers_is_never_treated_as_hung() {
        let page = HungPage::default();
        assert!(!page.unanswered());
        assert!(page.ask());
        assert!(page.unanswered());
        page.answer();
        assert!(!page.unanswered());
    }

    #[test]
    fn repeated_close_requests_share_one_watch_and_one_answer() {
        let page = HungPage::default();
        assert!(page.ask());
        assert!(!page.ask());
        assert!(page.unanswered());
        page.answer();
        assert!(!page.unanswered());
    }

    #[test]
    fn a_request_at_the_end_of_a_watch_is_watched_again() {
        let page = HungPage::default();
        assert!(page.ask());
        let seen = page.asked.load(Ordering::Acquire);
        // 「このまま待つ」を選んだ分は、もう聞かない。
        assert!(!page.rewatch(seen));
        assert!(page.ask());
        let seen = page.asked.load(Ordering::Acquire);
        assert!(!page.ask());
        assert!(page.rewatch(seen));
        assert!(!page.ask());
    }

    #[test]
    fn recording_is_known_without_the_page() {
        let page = HungPage::default();
        let mut status = contract::StatusView::idle();
        status.recording.state = RecordingState::Paused;
        page.observe(&CoreEvent::StatusChanged {
            status: status.clone(),
        });
        assert!(page.recording.load(Ordering::Acquire));
        status.recording.state = RecordingState::Stopping;
        page.observe(&CoreEvent::StatusChanged { status });
        assert!(!page.recording.load(Ordering::Acquire));
    }
}
