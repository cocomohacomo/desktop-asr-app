//! OS の省電力による速度の制限（Windows の EcoQoS）を外す。予約した録音を待つ間は、自動のスリープを止める。
//!
//! Windows 11 は、前面にないプロセスや電池で動いているときに、プロセスを効率優先の
//! コアと低いクロックに寄せる（電源スロットリング）。文字起こしは録音中・ファイルの認識中に
//! 裏で CPU を使い続けるので、寄せられると RTF が落ち、ライブの確定が遅れる
//! （docs/asr-performance-plan.md §6.3）。プロセス全体で実行速度の制限を外す。
//! CPU を使っていない間は電力に影響しない。

#[cfg(windows)]
use messages::tr;

/// 実行速度の制限を外す。失敗しても動作は変わらない（ログだけ）。
#[cfg(windows)]
pub fn disable_power_throttling() -> Result<(), String> {
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        PROCESS_POWER_THROTTLING_EXECUTION_SPEED, PROCESS_POWER_THROTTLING_STATE,
        ProcessPowerThrottling, SetProcessInformation,
    };
    // ControlMask で実行速度の扱いを自分で決め、StateMask を 0 にして制限しない。
    let state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    let size = u32::try_from(std::mem::size_of_val(&state)).expect("小さな構造体");
    // SAFETY: 自プロセスの疑似ハンドルと、生きている構造体へのポインタと大きさを渡す。
    let ok = unsafe {
        SetProcessInformation(
            GetCurrentProcess(),
            ProcessPowerThrottling,
            std::ptr::from_ref(&state).cast(),
            size,
        )
    };
    if ok == 0 {
        Err(tr!(
            "asrPower.disablePowerThrottling",
            last_os_error = std::io::Error::last_os_error()
        ))
    } else {
        Ok(())
    }
}

/// Windows 以外では何もしない。
#[cfg(not(windows))]
#[allow(clippy::unnecessary_wraps)] // Windows と同じ形にする
pub fn disable_power_throttling() -> Result<(), String> {
    Ok(())
}

/// ある間、PC が自動でスリープしないようにする（画面は消えてよい）。作ったスレッドで持ち続け、落とすと戻る。
///
/// 利用者が自分でスリープさせたり、蓋を閉じたりするのは止められない。Windows 以外では何もしない。
#[derive(Debug)]
pub struct StayAwake {
    /// 効果はスレッドごとなので、ほかのスレッドへ渡させない。
    _thread: std::marker::PhantomData<*const ()>,
}

impl StayAwake {
    #[allow(clippy::new_without_default)] // 作るだけで効果があるので、既定の値にしない
    pub fn new() -> Self {
        set_awake(true);
        Self {
            _thread: std::marker::PhantomData,
        }
    }
}

impl Drop for StayAwake {
    fn drop(&mut self) {
        set_awake(false);
    }
}

#[cfg(windows)]
fn set_awake(awake: bool) {
    use windows_sys::Win32::System::Power::{
        ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
    };
    let state = if awake {
        ES_CONTINUOUS | ES_SYSTEM_REQUIRED
    } else {
        ES_CONTINUOUS
    };
    // SAFETY: ポインタを受け取らず、このスレッドの電源の要求だけを変える。
    unsafe { SetThreadExecutionState(state) };
}

#[cfg(not(windows))]
fn set_awake(_awake: bool) {}
