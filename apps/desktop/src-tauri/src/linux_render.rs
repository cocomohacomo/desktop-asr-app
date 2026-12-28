//! Linux ＋ NVIDIA で画面が固まるのを避ける。
//!
//! `WebKitGTK` が GPU で描くと、NVIDIA のドライバーが描画の同期用のファイル（`sync_file`）を
//! 閉じずに増やし続ける。開けるファイルの上限（端末からの起動では 1024 が多い）に達すると、
//! 画面用プロセスがドライバーの中で回り続けて応答しなくなる（2026-12-26 に再現。録音と認識は続く）。
//! NVIDIA のドライバーがあるときだけ、画面の描画を CPU で行う。

use std::ffi::OsStr;
use std::os::unix::process::CommandExt;
use std::path::Path;

/// `WebKitGTK` の描画を CPU にする環境変数。利用者が値を決めていれば変えない。
const CPU_RENDERING: &str = "WEBKIT_SKIA_ENABLE_CPU_RENDERING";
const NVIDIA_DRIVER: &str = "/proc/driver/nvidia/version";

fn needs_cpu_rendering(current: Option<&OsStr>, nvidia: bool) -> bool {
    nvidia && current.is_none()
}

/// 必要なら、環境変数を足して自分自身へ置き換わる（プロセス番号は同じ）。
/// 画面用プロセスはこの環境を引き継ぐ。置き換えられなければ、そのまま起動を続ける。
pub fn prepare() {
    let current = std::env::var_os(CPU_RENDERING);
    if !needs_cpu_rendering(current.as_deref(), Path::new(NVIDIA_DRIVER).exists()) {
        return;
    }
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    let error = std::process::Command::new(exe)
        .args(std::env::args_os().skip(1))
        .env(CPU_RENDERING, "1")
        .exec();
    eprintln!("desktop-asr: 画面の描画を CPU に切り替えられません（{error}）");
}

/// 固まった画面用プロセスを終わらせる（ウィンドウを閉じても、回り続けるプロセスは残ることがある）。
pub fn end_page_process(window: &tauri::WebviewWindow) {
    use webkit2gtk::WebViewExt;
    let _ = window.with_webview(|webview| webview.inner().terminate_web_process());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cpu_rendering_only_for_nvidia_and_never_overrides_the_user() {
        assert!(needs_cpu_rendering(None, true));
        assert!(!needs_cpu_rendering(None, false));
        // 0 を指定した利用者は GPU のまま。置き換わった後の自分もここで止まる。
        assert!(!needs_cpu_rendering(Some(OsStr::new("0")), true));
        assert!(!needs_cpu_rendering(Some(OsStr::new("1")), true));
    }
}
