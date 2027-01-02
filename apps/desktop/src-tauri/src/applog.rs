//! 診断用のログ（アプリ管理領域の `logs/desktop-asr.log`）。
//!
//! 配布ビルドの Windows には標準エラーが無いので、ASR を使えない理由・エラーの通知・断られた操作を
//! ファイルに残す。PC の外へは送らない。本文・音声・辞書の中身は書かない（通知の文面とコードだけ）。
//! 文面の「」の中には、利用者の用語・話者名・文書の名前が入りうるので伏せる。
//! 保存や読み込みの失敗を調べるのに要るので、ファイルの場所は書く。
//! 1 MB を超えたら `desktop-asr.log.1` へ回す（1 世代だけ残す）。

use messages::tr;
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use contract::{CommandResult, CoreEvent, NoticeLevel};

const MAX_BYTES: u64 = 1024 * 1024;

struct Sink {
    path: PathBuf,
    file: File,
}

static SINK: Mutex<Option<Sink>> = Mutex::new(None);

/// ログの置き場を決める（`data_dir` が無ければ標準エラーだけ）。panic もログに残す。
pub fn init(data_dir: Option<&Path>) {
    if let Some(dir) = data_dir.map(|d| d.join("logs"))
        && std::fs::create_dir_all(&dir).is_ok()
    {
        let path = dir.join("desktop-asr.log");
        if let Ok(file) = OpenOptions::new().create(true).append(true).open(&path)
            && let Ok(mut sink) = SINK.lock()
        {
            *sink = Some(Sink { path, file });
        }
    }
    let _ = std::panic::take_hook();
    std::panic::set_hook(Box::new(|info| {
        // 標準 hook は未加工の panic payload を stderr に出すため呼ばない。
        log(&panic_line(info));
    }));
}

/// 異常終了の場所と、コードに書かれた文面。組み立てた文面には、文字列の区切りの誤りのように本文が
/// そのまま入ることがあるので書かない。
fn panic_line(info: &std::panic::PanicHookInfo<'_>) -> String {
    let place = info.location().map_or_else(
        || tr!("shellApplog.panicLine").to_owned(),
        ToString::to_string,
    );
    let text = info
        .payload()
        .downcast_ref::<&'static str>()
        .copied()
        .unwrap_or(tr!("shellApplog.str"));
    let thread = std::thread::current();
    format!(
        "panic: {place}（{}）: {text}",
        thread.name().unwrap_or(tr!("shellApplog.str2"))
    )
}

/// 1 行書く（標準エラーにも出す）。利用者の言葉は、どこから来た文面でも伏せる。
pub fn log(message: &str) {
    let message = without_names(message);
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let line = format!("[{}] {}\n", utc(secs), message.replace('\n', " "));
    eprint!("desktop-asr: {line}");
    let Ok(mut guard) = SINK.lock() else { return };
    let Some(sink) = guard.as_mut() else { return };
    if sink.file.metadata().is_ok_and(|m| m.len() > MAX_BYTES) {
        let rotated = sink.path.with_extension("log.1");
        let _ = std::fs::rename(&sink.path, rotated);
        if let Ok(file) = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&sink.path)
        {
            sink.file = file;
        }
    }
    let _ = sink.file.write_all(line.as_bytes());
}

/// コアのイベントのうち、診断に要るもの（警告・エラーの通知と状態の問題）を書く。
pub fn event(event: &CoreEvent, seen: &mut Vec<String>) {
    match event {
        CoreEvent::Notice {
            level: level @ (NoticeLevel::Warning | NoticeLevel::Error),
            code,
            message,
        } => log(&format!(
            "notice {level:?} {code}: {}",
            without_names(message)
        )),
        CoreEvent::StatusChanged { status } => {
            // 状態の問題は変わったときだけ書く。
            let now: Vec<String> = status
                .issues
                .iter()
                .map(|i| format!("{:?} {}: {}", i.level, i.code, i.message))
                .collect();
            for issue in now.iter().filter(|i| !seen.contains(i)) {
                log(&format!("issue {issue}"));
            }
            *seen = now;
        }
        _ => {}
    }
}

/// 断られた操作を書く（操作の種類と理由だけ。引数は書かない）。
pub fn rejected(command: &str, result: &CommandResult) {
    if let CommandResult::Rejected { code, message } = result {
        log(&format!("rejected {command}: {code:?} {message}"));
    }
}

/// 「」と、部品のエラーが値を示すときの `"`・`` ` `` の中を伏せる。閉じていなければ、そこから先を
/// すべて伏せる。
fn without_names(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    // 開いた記号と、「」の重なり。
    let mut open: Option<(char, usize)> = None;
    let mut chars = message.chars();
    while let Some(c) = chars.next() {
        open = match (open, c) {
            (None, '「' | '"' | '`') => {
                out.push(c);
                out.push('…');
                Some((c, 1))
            }
            (Some(('「', depth)), '「') => Some(('「', depth + 1)),
            (Some(('「', depth)), '」') if depth > 1 => Some(('「', depth - 1)),
            (Some(('"', _)), '\\') => {
                // 値の中の `\"` は閉じる記号ではない。
                chars.next();
                open
            }
            // 外の文字と、閉じる記号。
            (None, _) | (Some(('「', _)), '」') | (Some(('"', _)), '"') | (Some(('`', _)), '`') =>
            {
                out.push(c);
                None
            }
            (Some(_), _) => open,
        };
    }
    out
}

/// UNIX 時刻（秒）を `YYYY-MM-DDTHH:MM:SSZ` にする。
fn utc(secs: u64) -> String {
    let days = secs / 86_400;
    let rem = secs % 86_400;
    // 1970-01-01 からの日数を暦日へ（Howard Hinnant の civil_from_days）。
    let z = i64::try_from(days).unwrap_or(0) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::{panic_line, utc, without_names};

    #[test]
    fn 利用者の言葉はログに書かない() {
        assert_eq!(
            without_names("同じ用語が 2 回あります: 「山田「仮」太郎」（読み「やまだ」）"),
            "同じ用語が 2 回あります: 「…」（読み「…」）"
        );
        assert_eq!(
            without_names("用語「閉じない 山田"),
            "用語「…",
            "閉じていなければ残りも伏せる"
        );
        assert_eq!(
            without_names(r#"invalid type: string "山\"田", expected u64; `本文` の途中"#),
            r#"invalid type: string "…", expected u64; `…` の途中"#
        );
        let plain = "開けません: C:\\文書\\a.vdoc（os error 5）";
        assert_eq!(without_names(plain), plain, "場所と理由は残す");
    }

    #[test]
    fn 異常終了の記録に本文を書かない() {
        let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let previous = std::panic::take_hook();
        let lines = std::sync::Arc::clone(&seen);
        std::panic::set_hook(Box::new(move |info| {
            if std::thread::current().name() == Some("ログの試験") {
                lines.lock().unwrap().push(panic_line(info));
            }
        }));
        let run = |work: fn()| {
            let thread = std::thread::Builder::new().name("ログの試験".into());
            assert!(thread.spawn(work).unwrap().join().is_err());
        };
        run(|| {
            // 文字の途中で切ると、標準ライブラリの文面に元の文字列が入る。
            let body = String::from("山田さんの本文");
            let _ = std::hint::black_box(&body[..std::hint::black_box(1)]);
        });
        run(|| panic!("{}", String::from("本文 山田")));
        run(|| panic!("コードの文面"));
        std::panic::set_hook(previous);
        let lines = seen.lock().unwrap();
        assert_eq!(lines.len(), 3);
        for line in lines.iter() {
            assert!(
                line.contains("applog.rs:") && !line.contains("山田"),
                "{line}"
            );
        }
        assert!(lines[2].ends_with("コードの文面"), "{}", lines[2]);
    }

    #[test]
    fn 日時の書式() {
        assert_eq!(utc(0), "1970-01-01T00:00:00Z");
        assert_eq!(utc(1_796_688_000), "2026-12-08T00:00:00Z");
        assert_eq!(utc(951_782_400 + 3661), "2000-02-29T01:01:01Z");
    }
}
