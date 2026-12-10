//! 子プロセスを使う試験の道具（CODE-03/20）。
//!
//! panic（[`crate::fault::arm_crash`]）は同じプロセスの中の停止で、OS が持つロックの解放・
//! 開いたファイル・Drop の挙動を再現しない。ここでは試験の実行ファイル自身を子プロセスとして
//! 起動し、指定した故障注入点で止めてから、親が「続けさせる」か「強制終了する」かを選ぶ。
//!
//! - 子は `scenario()` が `Some` を返す試験の中で、その筋書きを実行して戻る。
//! - 故障注入点に来た子は、持っているロック・予約・書きかけのファイルをそのまま持って待つ
//!   （[`crate::fault`] の `pause_in_child`）。到達は置き場の `reached` で親に伝わる。
//! - 親は [`Child::release`] で続けさせるか、[`Child::kill`] で OS に終了させる
//!   （Unix は SIGKILL、Windows は TerminateProcess。後始末は一切走らない）。

use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::time::{Duration, Instant};

use crate::fault::{PAUSE_AT_ENV, PAUSE_DIR_ENV};

const SCENARIO_ENV: &str = "APP_CORE_CHILD_SCENARIO";
const WORK_ENV: &str = "APP_CORE_CHILD_WORK";
/// 子が止まる・終わるのを待つ上限（遅い CI でも十分な長さ。待ち合わせは到達の印で行う）。
const DEADLINE: Duration = Duration::from_secs(60);

/// 子として起動されていれば、その筋書きの名前と作業場所。
pub(crate) fn scenario() -> Option<(String, PathBuf)> {
    Some((
        std::env::var(SCENARIO_ENV).ok()?,
        PathBuf::from(std::env::var_os(WORK_ENV)?),
    ))
}

/// 起動した子プロセス。
pub(crate) struct Child {
    process: std::process::Child,
    control: PathBuf,
    status: Option<ExitStatus>,
}

/// `test`（完全な試験名）を子として起動し、`scenario` を `work` で実行させる。
/// `pause_at` を渡すと、その故障注入点の最初の通過で止まる。
pub(crate) fn spawn(test: &str, scenario: &str, work: &Path, pause_at: Option<&str>) -> Child {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let control = work.join(format!(
        ".child-{}",
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&control);
    std::fs::create_dir_all(&control).unwrap();
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .env(SCENARIO_ENV, scenario)
        .env(WORK_ENV, work)
        .env(PAUSE_DIR_ENV, &control)
        .env_remove(PAUSE_AT_ENV)
        // 子の試験の出力（試験名・結果の行）で親の出力を埋めない。失敗の理由（panic）は
        // 標準エラーに残る。
        .stdout(std::process::Stdio::null());
    if let Some(point) = pause_at {
        command.env(PAUSE_AT_ENV, point);
    }
    Child {
        process: command.spawn().unwrap(),
        control,
        status: None,
    }
}

impl Child {
    /// 子が止まる点に来るまで待つ。来る前に終わったら `false`。
    pub(crate) fn wait_reached(&mut self) -> bool {
        let deadline = Instant::now() + DEADLINE;
        loop {
            if self.control.join("reached").exists() {
                return true;
            }
            if let Some(status) = self.process.try_wait().unwrap() {
                self.status = Some(status);
                // 終わる直前に印を置いた場合も取りこぼさない。
                return self.control.join("reached").exists();
            }
            assert!(Instant::now() < deadline, "子プロセスが止まる点に来ません");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// 止まっている子を続けさせる。
    pub(crate) fn release(&self) {
        std::fs::write(self.control.join("release"), b"").unwrap();
    }

    /// 子を OS に強制終了させ、終わったことを確かめる（後始末は走らない）。
    pub(crate) fn kill(mut self) {
        assert!(
            self.status.is_none(),
            "止まっているはずの子が既に終わっています"
        );
        self.process.kill().unwrap();
        let status = self.process.wait().unwrap();
        assert!(!status.success(), "強制終了した子が成功で終わっています");
    }

    /// 子が終わるのを待ち、成功で終わったことを確かめる。
    pub(crate) fn wait_success(mut self) {
        let status = if let Some(status) = self.status.take() {
            status
        } else {
            let deadline = Instant::now() + DEADLINE;
            loop {
                if let Some(status) = self.process.try_wait().unwrap() {
                    break status;
                }
                if Instant::now() >= deadline {
                    let _ = self.process.kill();
                    panic!("子プロセスが終わりません");
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        self.status = Some(status);
        assert!(status.success(), "子プロセスが失敗しました: {status}");
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        // 試験が途中で失敗しても、子を残さない。
        if self.status.is_none() && matches!(self.process.try_wait(), Ok(None)) {
            let _ = self.process.kill();
            let _ = self.process.wait();
        }
    }
}
