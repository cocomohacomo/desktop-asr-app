//! 開く・保存の進み具合。
//!
//! 読み書き・検査したバイト数（録音の変換は 16 bit の大きさ）を数え、予定の合計に対する割合を知らせる。
//! 音声の読み書きは深い所で行うので、仕事をするスレッドごとに 1 つの計器を持ち、[`watch`] の中で
//! 動いた分だけを数える。[`watch`] の外（バックアップ・一括処理など）では何もしない。

use messages::tr;
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// 知らせる間隔の下限（段階が変わったときはすぐ知らせる）。
const INTERVAL: Duration = Duration::from_millis(100);

/// いま行っていること。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProgressStage {
    Reading,
    Writing,
    /// OS にディスクへの書き出しを求めている。
    Syncing,
    /// 書いたファイルを読み直して確かめている。
    Verifying,
    /// 音声の手元の写しを用意している。
    Caching,
}

/// `done` は `total` より小さく、戻らない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProgressStep {
    pub stage: ProgressStage,
    pub done: u64,
    pub total: u64,
}

struct Meter {
    report: Box<dyn FnMut(ProgressStep)>,
    stage: ProgressStage,
    done: u64,
    total: u64,
    /// 最後に知らせた百分率と時刻。
    shown: u64,
    at: Option<Instant>,
    /// 途中でやめてよくなったか。
    cancelled: Option<Box<dyn Fn() -> bool>>,
}

thread_local! {
    static METER: RefCell<Option<Meter>> = const { RefCell::new(None) };
}

impl Meter {
    fn tell(&mut self, now: bool) {
        let percent = (self.done.saturating_mul(100) / self.total.max(1)).min(99);
        let due = percent > self.shown && self.at.is_none_or(|at| at.elapsed() >= INTERVAL);
        if !now && !due {
            return;
        }
        self.shown = self.shown.max(percent);
        self.at = Some(Instant::now());
        // 見積もりを直しても割合は戻さない。
        (self.report)(ProgressStep {
            stage: self.stage,
            done: self.shown,
            total: 100,
        });
    }
}

fn with(change: impl FnOnce(&mut Meter)) {
    METER.with_borrow_mut(|meter| {
        if let Some(meter) = meter {
            change(meter);
        }
    });
}

/// `body` の間の進み具合を `report` へ知らせる（同じスレッドで呼ぶ。`report` の中で読み書きしない）。
pub fn watch<T>(
    stage: ProgressStage,
    report: impl FnMut(ProgressStep) + 'static,
    body: impl FnOnce() -> T,
) -> T {
    /// `body` が異常終了しても計器を外す。
    struct Off;
    impl Drop for Off {
        fn drop(&mut self) {
            METER.set(None);
        }
    }
    METER.set(Some(Meter {
        report: Box::new(report),
        stage,
        done: 0,
        total: 0,
        shown: 0,
        at: None,
        cancelled: None,
    }));
    let _off = Off;
    body()
}

/// 結果が要らなくなったら途中でやめる（[`watch`] の中で呼ぶ）。
pub fn cancel_when(cancelled: impl Fn() -> bool + 'static) {
    with(|m| m.cancelled = Some(Box::new(cancelled)));
}

/// やめてよくなったか。大きな読み込みの繰り返しの中で確かめる。
pub fn cancelled() -> bool {
    METER.with_borrow(|meter| {
        meter
            .as_ref()
            .and_then(|m| m.cancelled.as_ref())
            .is_some_and(|cancelled| cancelled())
    })
}

/// やめてよければ、そこで読み込みを終える。
pub(crate) fn check() -> crate::VdocResult<()> {
    if cancelled() {
        return crate::error::fail(crate::VdocErrorKind::Io, tr!("vdocProgress.check"));
    }
    Ok(())
}

/// これから行う仕事の大きさを足す。
pub fn reserve(units: u64) {
    with(|m| m.total = m.total.saturating_add(units));
}

/// 見積もりで足した分を取り消す（実際の大きさが分かり、改めて足すとき）。
pub fn release(units: u64) {
    with(|m| m.total = m.total.saturating_sub(units));
}

/// 仕事が進んだ。
pub fn advance(units: u64) {
    with(|m| {
        m.done = m.done.saturating_add(units);
        m.tell(false);
    });
}

/// 段階が変わった。
pub fn stage(stage: ProgressStage) {
    with(|m| {
        if m.stage != stage {
            m.stage = stage;
            m.tell(true);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::rc::Rc;

    #[test]
    fn reports_a_share_that_never_goes_back_or_reaches_the_end() {
        let steps = Rc::new(RefCell::new(Vec::new()));
        let seen = Rc::clone(&steps);
        watch(
            ProgressStage::Writing,
            move |step| seen.borrow_mut().push(step),
            || {
                reserve(100);
                advance(50);
                // すぐ続く分は間引く。
                advance(1);
                // 仕事が見積もりより多かった。
                reserve(300);
                stage(ProgressStage::Verifying);
                advance(10_000);
                stage(ProgressStage::Caching);
            },
        );
        // 終わった後は数えない。
        advance(1);
        let steps: Vec<_> = steps.borrow().iter().map(|s| (s.stage, s.done)).collect();
        assert_eq!(
            steps,
            [
                (ProgressStage::Writing, 50),
                (ProgressStage::Verifying, 50),
                (ProgressStage::Caching, 99),
            ]
        );
    }
}
