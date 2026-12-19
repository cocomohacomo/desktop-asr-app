//! 書き出し（テキスト・字幕・Word・CSV）のファイル書き込み（W1-1）。
//!
//! - 書けるのは、書き出しの保存ダイアログで利用者が選んだパスだけ（選ぶたびに 1 回分の許可を足し、書いたら消す）。
//!   試験の設定（`DESKTOP_ASR_PATH_PROMPT`、ダイアログを出さず入力欄で聞く）では入力されたパスへ書ける。
//! - 同じフォルダの一時ファイルへ書いて flush してから置き換える。途中で失敗しても元のファイルを壊さない。

use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// 書き出しの保存ダイアログで選ばれ、まだ書いていないパス。
#[derive(Default)]
pub struct ExportGrants(Mutex<HashSet<PathBuf>>);

impl ExportGrants {
    pub fn grant(&self, path: PathBuf) {
        if let Ok(mut set) = self.0.lock() {
            set.insert(path);
        }
    }

    /// 許可があれば消費して `true`。比べるのは完全一致だけ（正規化しない）。相対パスは許さない（S2-004）。
    pub fn take(&self, path: &Path) -> bool {
        path.is_absolute() && self.0.lock().is_ok_and(|mut set| set.remove(path))
    }
}

/// 提案されたファイル名の拡張子（小文字、英数字だけ）。ダイアログの絞り込みに使う。
pub fn extension_of(name: &str) -> Option<String> {
    let ext = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
    (!ext.is_empty() && ext.len() <= 8 && ext.chars().all(|c| c.is_ascii_alphanumeric()))
        .then_some(ext)
}

/// `encodeURIComponent` で包んだ文字列を戻す（ヘッダーで UTF-8 のパスを渡すため）。
pub fn percent_decode(input: &str) -> Result<String, String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes
                .get(i + 1..i + 3)
                .and_then(|h| std::str::from_utf8(h).ok())
                .and_then(|h| u8::from_str_radix(h, 16).ok())
                .ok_or_else(|| "パスの符号化が正しくありません".to_string())?;
            out.push(hex);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| "パスが UTF-8 ではありません".to_string())
}

/// 一時ファイルに書いてから置き換える。
pub fn write_atomically(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = path.file_name().ok_or_else(|| {
        std::io::Error::new(std::io::ErrorKind::InvalidInput, "ファイル名がありません")
    })?;
    let mut temp_name = std::ffi::OsString::from(".");
    temp_name.push(name);
    temp_name.push(format!(".{}.tmp", std::process::id()));
    let temp = dir.join(temp_name);
    if path.is_dir() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "書き出し先がフォルダです",
        ));
    }
    let result = (|| {
        // 一時ファイルは新しく作るだけ（同じ名前の既存のファイルや、置かれたリンクの先を書き換えない, S2-004）。
        // 前回の失敗で残ったものだけは消してから作る。
        let _ = std::fs::remove_file(&temp);
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        std::fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "desktop-asr-export-test-{}-{name}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn 拡張子は小文字の英数字だけ() {
        assert_eq!(extension_of("会議.SRT").as_deref(), Some("srt"));
        assert_eq!(extension_of("a.docx").as_deref(), Some("docx"));
        assert_eq!(extension_of("拡張子なし"), None);
        assert_eq!(extension_of("a.t x"), None);
    }

    #[test]
    fn パーセント符号化を戻す() {
        assert_eq!(
            percent_decode("C%3A%5CUsers%5C%E5%B1%B1%E7%94%B0%5Ca%20b.txt").unwrap(),
            "C:\\Users\\山田\\a b.txt"
        );
        assert!(percent_decode("%E5%B1").is_err());
        assert!(percent_decode("%zz").is_err());
        assert!(percent_decode("abc%4").is_err());
    }

    #[test]
    fn 書き込みは置き換えで一時ファイルを残さない() {
        let dir = scratch("write");
        let path = dir.join("書き出し.txt");
        std::fs::write(&path, b"old").unwrap();
        write_atomically(&path, "新しい内容".as_bytes()).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "新しい内容");
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        assert_eq!(names.len(), 1, "{names:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 書けないフォルダでは失敗し何も残さない() {
        let dir = scratch("missing");
        let path = dir.join("無い").join("a.txt");
        assert!(write_atomically(&path, b"x").is_err());
        assert!(!path.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 許可は選んだパスに一度だけ() {
        let grants = ExportGrants::default();
        let path = std::env::temp_dir().join("a.txt");
        assert!(!grants.take(&path));
        grants.grant(path.clone());
        assert!(grants.take(&path));
        assert!(!grants.take(&path));
        // 相対パスは許可があっても書かない
        let relative = PathBuf::from("a.txt");
        grants.grant(relative.clone());
        assert!(!grants.take(&relative));
    }

    #[test]
    fn フォルダには書かない() {
        let dir = scratch("folder");
        let target = dir.join("out");
        std::fs::create_dir_all(&target).unwrap();
        assert!(write_atomically(&target, b"x").is_err());
        assert!(target.is_dir());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
