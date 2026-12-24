//! 起動中の窓だけを出して見た目を確かめる: `cargo run -p startup-splash --example show -- 7`（秒）。

use std::time::Duration;

fn main() {
    let seconds = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(7);
    let splash = startup_splash::Splash::show(
        startup_splash::Text {
            name: "VDoc Studio",
            status: "起動しています…",
            slow: "初めての起動は、時間がかかることがあります。",
        },
        Duration::from_secs(60),
    );
    std::thread::sleep(Duration::from_secs(seconds));
    drop(splash);
    std::thread::sleep(Duration::from_millis(200));
}
