//! ほかのプロセスの生存と開始時刻（Windows）。
//!
//! 編集ロックの持ち主を確かめるために使う。`tasklist` や `PowerShell` を起動して調べると
//! 1 回に数百ミリ秒から数秒かかり、アプリの起動・文書を開く操作・復旧がその分だけ待たされる。
//! ここでは同じことを OS に直接たずねる。
//!
//! Windows 以外では何も公開しない（呼び出し側が `/proc` や `ps` で調べる）。

#[cfg(windows)]
mod win;

#[cfg(windows)]
pub use win::{is_running, start_ticks};
