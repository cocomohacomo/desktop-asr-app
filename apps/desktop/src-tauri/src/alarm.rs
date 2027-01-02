//! 録音の予約の時計: 決めた時刻になったら画面へ知らせる。
//!
//! 画面のタイマーは、最小化しているあいだ遅れることがある。ここでは壁時計を見て待つので、PC の時刻を
//! 直したときや、スリープから戻ったときも、時刻を過ぎていればすぐに知らせる。予約の中身は画面が持つ。

use messages::tr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use tauri::{AppHandle, Emitter, Manager, State};

use crate::{applog, window_ui};

/// 時刻になったときに画面へ送るイベント。
const RANG: &str = "app-alarm";
/// 時計を見る間隔。
const TICK: Duration = Duration::from_millis(500);

/// 今の予約の番号。変わったら、前の時計は知らせずに終わる。
#[derive(Default)]
pub struct Alarm(Arc<AtomicU64>);

/// 知らせる時刻を決める（1970 年からのミリ秒）。無ければやめる。前の予約とは置き換わる。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub fn set_alarm(app: AppHandle, alarm: State<'_, Alarm>, at: Option<u64>) {
    let current = Arc::clone(&alarm.0);
    let mine = current.fetch_add(1, Ordering::AcqRel) + 1;
    let Some(at) = at else {
        return;
    };
    // 表せない先の時刻は、来ないのと同じ。
    let Some(at) = UNIX_EPOCH.checked_add(Duration::from_millis(at)) else {
        return;
    };
    std::thread::spawn(move || {
        // 待っている間に PC が眠ると、時刻になっても始められない。
        let _awake = asr_adapter::power::StayAwake::new();
        if wait_until(at, TICK, || current.load(Ordering::Acquire) == mine) {
            applog::log(tr!("shellAlarm.setAlarm"));
            let _ = app.emit_to(window_ui::MAIN, RANG, ());
        }
    });
}

/// 書類のフォルダー（予約の録音を始める前に、保存先の無い文書を残しておく所）。
#[tauri::command]
#[allow(clippy::needless_pass_by_value)] // Tauri のコマンド引数は値で受け取る決まり
pub fn documents_dir(app: AppHandle) -> Result<String, String> {
    app.path()
        .document_dir()
        .or_else(|_| app.path().home_dir())
        .map(|dir| dir.display().to_string())
        .map_err(|e| e.to_string())
}

/// `at` まで待つ。途中で `wanted` が偽になったら `false`。
fn wait_until(at: SystemTime, tick: Duration, wanted: impl Fn() -> bool) -> bool {
    while wanted() {
        match at.duration_since(SystemTime::now()) {
            Ok(rest) if !rest.is_zero() => std::thread::sleep(rest.min(tick)),
            _ => return true,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    #[test]
    fn 時刻まで待ち過ぎていればすぐに知らせる() {
        let tick = Duration::from_millis(5);
        let at = SystemTime::now() + Duration::from_millis(30);
        assert!(wait_until(at, tick, || true));
        assert!(SystemTime::now() >= at);
        assert!(wait_until(UNIX_EPOCH, tick, || true));
    }

    #[test]
    fn 置き換えたら知らせずに終わる() {
        let asked = Cell::new(0);
        let wanted = || {
            asked.set(asked.get() + 1);
            asked.get() < 3
        };
        let far = SystemTime::now() + Duration::from_secs(3600);
        assert!(!wait_until(far, Duration::from_millis(1), wanted));
    }
}
