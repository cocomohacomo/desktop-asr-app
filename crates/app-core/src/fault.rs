//! 故障注入点（R30 の最小の継ぎ目）。
//!
//! 永続化の各段の直前・直後に `point("名前")?` を置く。本番では何もしない。試験では
//! 選んだ点の n 回目に来たら、次のどちらかを起こす:
//! - [`arm`]: その操作の失敗（I/O エラー。呼び出し側の後始末・ロールバックは走る）。
//! - [`arm_crash`]: プロセスの停止の代わりに panic（その先の処理は走らない。値の Drop は走る）。
//!
//! [`record`] で通った点を順に集め、全ての点を試験で回せる。
//! 試験はスレッドごとに独立する（並列に走る他の試験に影響しない）。

/// 故障注入点。試験で選ばれた点なら失敗を返す。
// 本番の構成では常に `Ok` だが、呼び出し側は `?` で打ち切りを伝える必要がある。
#[allow(clippy::unnecessary_wraps)]
pub(crate) fn point(name: &'static str) -> Result<(), String> {
    #[cfg(test)]
    {
        test_support::pause_in_child(name);
        if test_support::hit(name) {
            return Err(format!("故障注入: {name}"));
        }
    }
    let _ = name;
    Ok(())
}

#[cfg(test)]
pub(crate) use test_support::{
    PAUSE_AT_ENV, PAUSE_DIR_ENV, arm, arm_crash, disarm, fail_from, record,
};

#[cfg(test)]
mod test_support {
    use std::cell::RefCell;
    use std::path::PathBuf;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// 子プロセスの試験（CODE-03/20）: この名前の点に来たら止まる。
    pub(crate) const PAUSE_AT_ENV: &str = "APP_CORE_PAUSE_AT";
    /// 止まったことを `reached` で知らせ、`release` が置かれるまで待つ置き場。
    pub(crate) const PAUSE_DIR_ENV: &str = "APP_CORE_PAUSE_DIR";

    /// 子プロセスとして起動され、`name` で止まるよう指定されていれば、親に到達を知らせて
    /// 親が `release` を置くまで（または親に強制終了されるまで）待つ。最初の 1 回だけ。
    /// 待つ間も、それまでに取ったロック・予約・書きかけのファイルはそのまま持ち続ける。
    pub(super) fn pause_in_child(name: &'static str) {
        static TARGET: OnceLock<Option<(String, PathBuf)>> = OnceLock::new();
        static DONE: AtomicBool = AtomicBool::new(false);
        let target = TARGET.get_or_init(|| {
            Some((
                std::env::var(PAUSE_AT_ENV).ok()?,
                PathBuf::from(std::env::var_os(PAUSE_DIR_ENV)?),
            ))
        });
        let Some((at, dir)) = target else {
            return;
        };
        if at != name || DONE.swap(true, Ordering::AcqRel) {
            return;
        }
        std::fs::write(dir.join("reached"), name).expect("到達を親へ知らせられません");
        while !dir.join("release").exists() {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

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
