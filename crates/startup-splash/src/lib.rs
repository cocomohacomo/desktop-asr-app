//! 起動中だと分かる小さな窓。
//!
//! 主の画面はウェブビュー（`WebView2`）の準備が済むまで何も描けない。準備には数秒かかることが
//! あるので、その間は OS の窓を直接出して「起動しています」と見せる。
//!
//! - 自分のスレッドとメッセージの処理を持つので、主のスレッドがウェブビューを作っていても動く。
//! - [`Splash`] を手放すと閉じる。閉じ忘れても `limit` で自分から閉じ、プロセスと一緒に消える。
//! - Windows 以外では何もしない（主の画面の中の表示だけを使う）。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[cfg(windows)]
mod win;

/// 窓に出す文字。
#[derive(Debug, Clone, Copy)]
pub struct Text {
    /// アプリの名前（窓の題にも使う）。
    pub name: &'static str,
    /// 状態（例「起動しています…」）。
    pub status: &'static str,
    /// 長引いたとき（[`SLOW_AFTER`]）に足す説明。
    pub slow: &'static str,
}

/// これを過ぎたら [`Text::slow`] を出す。
pub const SLOW_AFTER: Duration = Duration::from_secs(5);

/// 起動中の窓。手放すと閉じる（閉じ終わるのは待たない）。
#[derive(Debug)]
pub struct Splash {
    done: Arc<AtomicBool>,
}

impl Splash {
    /// 窓を出す。すぐに戻る。出せなくてもアプリの起動は続ける（理由は返さない）。
    pub fn show(text: Text, limit: Duration) -> Self {
        let done = Arc::new(AtomicBool::new(false));
        #[cfg(windows)]
        {
            let done = Arc::clone(&done);
            let _ = std::thread::Builder::new()
                .name("startup-splash".into())
                .spawn(move || win::run(text, limit, &done));
        }
        #[cfg(not(windows))]
        let _ = (text, limit);
        Self { done }
    }
}

impl Drop for Splash {
    fn drop(&mut self) {
        self.done.store(true, Ordering::Release);
    }
}

/// 進み具合の分からない帯の、塗る範囲（左端と右端）。`elapsed` ごとに左から右へ流れる。
#[cfg_attr(not(windows), allow(dead_code))]
fn band(width: i32, elapsed: Duration) -> (i32, i32) {
    const PERIOD_MS: i64 = 1_400;
    let length = i64::from(width) * 3 / 10;
    let phase = i64::try_from(elapsed.as_millis()).unwrap_or(0) % PERIOD_MS;
    let left = (i64::from(width) + length) * phase / PERIOD_MS - length;
    let clamp = |x: i64| i32::try_from(x.clamp(0, i64::from(width))).unwrap_or(0);
    (clamp(left), clamp(left + length))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 帯は枠の中を左から右へ流れて繰り返す() {
        for ms in (0..5_000).step_by(33) {
            let (left, right) = band(300, Duration::from_millis(ms));
            assert!(0 <= left && left <= right && right <= 300, "{ms}ms");
        }
        assert_eq!(band(300, Duration::ZERO), (0, 0));
        let (early, _) = band(300, Duration::from_millis(500));
        let (late, _) = band(300, Duration::from_millis(900));
        assert!(early < late);
        assert_eq!(
            band(300, Duration::from_millis(400)),
            band(300, Duration::from_millis(1_800))
        );
    }

    #[test]
    fn 手放すと閉じる合図が立つ() {
        let splash = Splash::show(
            Text {
                name: "試験",
                status: "起動しています…",
                slow: "",
            },
            Duration::from_secs(1),
        );
        let done = Arc::clone(&splash.done);
        assert!(!done.load(Ordering::Acquire));
        drop(splash);
        assert!(done.load(Ordering::Acquire));
    }
}
