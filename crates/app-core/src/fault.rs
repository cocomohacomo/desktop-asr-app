//! 故障注入点（R30 の最小の継ぎ目）。
//!
//! 永続化の各段の直前・直後に `point("名前")?` を置く。本番では何もしない。試験では
//! 選んだ点の n 回目に来たら、次のどちらかを起こす:
//! - [`arm`]: その操作の失敗（I/O エラー。呼び出し側の後始末・ロールバックは走る）。
//! - [`arm_crash`]: プロセスの停止の代わりに panic（後始末を一切走らせない）。
//!
//! [`record`] で通った点を順に集め、全ての点を試験で回せる。
//! 試験はスレッドごとに独立する（並列に走る他の試験に影響しない）。

/// 故障注入点。試験で選ばれた点なら失敗を返す。
// 本番の構成では常に `Ok` だが、呼び出し側は `?` で打ち切りを伝える必要がある。
#[allow(clippy::unnecessary_wraps)]
pub(crate) fn point(name: &'static str) -> Result<(), String> {
    #[cfg(test)]
    {
        if test_support::hit(name) {
            return Err(format!("故障注入: {name}"));
        }
    }
    let _ = name;
    Ok(())
}

#[cfg(test)]
pub(crate) use test_support::{arm, arm_crash, disarm, fail_from, record};

#[cfg(test)]
mod test_support {
    use std::cell::RefCell;

    #[derive(Default)]
    struct State {
        /// 点の名前・残りの通過回数・panic するか。
        armed: Option<(&'static str, usize, bool)>,
        /// この点の n 回目以降を毎回失敗させる（連続失敗・ロールバックの失敗）。
        from: Option<(&'static str, usize)>,
        hits: usize,
        recording: Option<Vec<&'static str>>,
    }

    thread_local! {
        static STATE: RefCell<State> = RefCell::new(State::default());
    }

    pub(super) fn hit(name: &'static str) -> bool {
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            if let Some(points) = state.recording.as_mut() {
                points.push(name);
            }
            if let Some((from, nth)) = state.from
                && from == name
            {
                state.hits += 1;
                if state.hits >= nth {
                    return true;
                }
            }
            match state.armed {
                Some((armed, 1, crash)) if armed == name => {
                    state.armed = None; // 1 回だけ落とす（復旧の再実行は通す）
                    drop(state);
                    assert!(!crash, "故障注入（停止）: {name}");
                    true
                }
                Some((armed, left, crash)) if armed == name => {
                    state.armed = Some((armed, left - 1, crash));
                    false
                }
                _ => false,
            }
        })
    }

    /// `name` の `nth` 回目（1 から）を失敗させる。
    pub(crate) fn arm(name: &'static str, nth: usize) {
        STATE.with(|state| state.borrow_mut().armed = Some((name, nth.max(1), false)));
    }

    /// `name` の `nth` 回目（1 から）以降を、解除するまで毎回失敗させる。
    pub(crate) fn fail_from(name: &'static str, nth: usize) {
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.from = Some((name, nth.max(1)));
            state.hits = 0;
        });
    }

    /// 仕掛けを全て外す。
    pub(crate) fn disarm() {
        STATE.with(|state| {
            let mut state = state.borrow_mut();
            state.armed = None;
            state.from = None;
            state.hits = 0;
        });
    }

    /// `name` の `nth` 回目（1 から）で処理を止める（panic。後始末を走らせない）。
    pub(crate) fn arm_crash(name: &'static str, nth: usize) {
        STATE.with(|state| state.borrow_mut().armed = Some((name, nth.max(1), true)));
    }

    /// `f` の間に通った点を順に返す。
    pub(crate) fn record(f: impl FnOnce()) -> Vec<&'static str> {
        STATE.with(|state| state.borrow_mut().recording = Some(Vec::new()));
        f();
        STATE.with(|state| state.borrow_mut().recording.take().unwrap_or_default())
    }
}
