use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, FILETIME, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::System::Threading::{
    GetProcessId, GetProcessTimes, OpenProcess, PROCESS_ACCESS_RIGHTS,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, WaitForSingleObject,
};

/// .NET の `DateTime.Ticks`（西暦 1 年から）と `FILETIME`（1601 年から）の差。単位は 100 ns。
const FILETIME_EPOCH_TICKS: u64 = 504_911_232_000_000_000;

/// プロセスを開く。無ければ・開けなければ OS のエラー番号。
fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Result<OwnedHandle, Option<u32>> {
    // SAFETY: ポインタを渡さない。失敗は null で返る。
    let raw = unsafe { OpenProcess(access, 0, pid) };
    if raw.is_null() {
        return Err(std::io::Error::last_os_error()
            .raw_os_error()
            .and_then(|code| u32::try_from(code).ok()));
    }
    // SAFETY: 今開いた有効なハンドルで、ほかに持ち主はいない。
    let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
    // OpenProcess は PID を 4 の倍数へ切り捨てて探すので、別のプロセスが開けることがある。
    // SAFETY: handle は生きている。
    if unsafe { GetProcessId(handle.as_raw_handle()) } == pid {
        Ok(handle)
    } else {
        Err(Some(ERROR_INVALID_PARAMETER))
    }
}

/// プロセスが動いているか。確かめられなければ `None`。
///
/// 終わったプロセスは、誰かがハンドルを持っていて開ける間も「動いていない」とする。
pub fn is_running(pid: u32) -> Option<bool> {
    if pid == 0 {
        return Some(true); // System Idle Process。開けないが、いつもある。
    }
    match open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE) {
        // SAFETY: handle は生きている。待ち時間は 0。
        Ok(handle) => match unsafe { WaitForSingleObject(handle.as_raw_handle(), 0) } {
            WAIT_TIMEOUT => Some(true),
            WAIT_OBJECT_0 => Some(false),
            _ => None,
        },
        Err(Some(ERROR_INVALID_PARAMETER)) => Some(false),
        // 権限が無くて開けないのは、あるから。
        Err(Some(ERROR_ACCESS_DENIED)) => Some(true),
        Err(_) => None,
    }
}

/// プロセスの開始時刻（UTC の .NET ticks）。確かめられなければ `None`。
///
/// 以前の版が `(Get-Process).StartTime.ToUniversalTime().Ticks` で記録した値と同じになる。
pub fn start_ticks(pid: u32) -> Option<u64> {
    let handle = open(pid, PROCESS_QUERY_LIMITED_INFORMATION).ok()?;
    let zero = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: handle は生きていて、4 つとも書き込める FILETIME を渡す。
    let ok = unsafe {
        GetProcessTimes(
            handle.as_raw_handle(),
            &raw mut created,
            &raw mut exited,
            &raw mut kernel,
            &raw mut user,
        )
    };
    if ok == 0 {
        return None;
    }
    let since_1601 = u64::from(created.dwHighDateTime) << 32 | u64::from(created.dwLowDateTime);
    since_1601.checked_add(FILETIME_EPOCH_TICKS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_process_is_running_and_its_neighbor_pid_is_not() {
        let me = std::process::id();
        assert_eq!(is_running(me), Some(true));
        // OpenProcess の切り捨てで、隣の番号が自分として見えないこと。
        assert_eq!(is_running(me + 1), Some(false));
        assert_eq!(start_ticks(me + 1), None);
        assert_eq!(is_running(u32::MAX - 1), Some(false));
    }

    #[test]
    fn exited_process_is_not_running_even_while_its_handle_is_open() {
        let mut child = std::process::Command::new("cmd")
            .args(["/C", "pause"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        assert_eq!(is_running(child.id()), Some(true));
        assert!(start_ticks(child.id()) >= start_ticks(std::process::id()));
        child.kill().unwrap();
        child.wait().unwrap();
        // child がハンドルを持ったまま。
        assert_eq!(is_running(child.id()), Some(false));
    }

    /// 以前の版が書いたロックの持ち主を、今の版が同じプロセスと見分けられること。
    #[test]
    fn start_ticks_match_the_value_recorded_by_earlier_versions() {
        let me = std::process::id();
        let output = std::process::Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command"])
            .arg(format!(
                "(Get-Process -Id {me} -ErrorAction Stop).StartTime.ToUniversalTime().Ticks"
            ))
            .output()
            .unwrap();
        assert!(output.status.success());
        assert_eq!(
            start_ticks(me).unwrap().to_string(),
            String::from_utf8_lossy(&output.stdout).trim()
        );
    }
}
