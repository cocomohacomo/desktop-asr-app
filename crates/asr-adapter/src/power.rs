//! OS の省電力による速度の制限（Windows の EcoQoS）を外す。
//!
//! Windows 11 は、前面にないプロセスや電池で動いているときに、プロセスを効率優先の
//! コアと低いクロックに寄せる（電源スロットリング）。文字起こしは録音中・ファイルの認識中に
//! 裏で CPU を使い続けるので、寄せられると RTF が落ち、ライブの確定が遅れる
//! （docs/asr-performance-plan.md §6.3）。プロセス全体で実行速度の制限を外す。
//! CPU を使っていない間は電力に影響しない。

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
        Err(format!(
            "電源スロットリングを外せません（{}）",
            std::io::Error::last_os_error()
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
