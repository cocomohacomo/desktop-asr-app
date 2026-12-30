//! 書き出し（テキスト・字幕・Word・CSV）のファイル書き込み（W1-1）。
//!
//! - 書けるのは、書き出しの保存ダイアログで利用者が選んだパスだけ（選ぶたびに 1 回分の許可を足し、書いたら消す）。
//!   試験の設定（`DESKTOP_ASR_PATH_PROMPT`、ダイアログを出さず入力欄で聞く）では入力されたパスへ書ける。
//! - 同じフォルダの一時ファイルへ書いて flush してから置き換える。途中で失敗しても元のファイルを壊さない。

use messages::tr;
use std::collections::HashSet;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

static EXPORT_TEMP_SERIAL: AtomicU64 = AtomicU64::new(0);

/// 保存ダイアログで選ばれたパスと、選択時点の実ディレクトリ。
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct ExportGrant {
    path: PathBuf,
    canonical_parent: PathBuf,
}

/// 書き出しの保存ダイアログで選ばれ、まだ書いていないパス。
#[derive(Default)]
pub struct ExportGrants(Mutex<HashSet<ExportGrant>>);

impl ExportGrants {
    pub fn grant(&self, path: PathBuf) {
        if !path.is_absolute() || path.file_name().is_none() {
            return;
        }
        let Some(parent) = path.parent() else {
            return;
        };
        let Ok(canonical_parent) = std::fs::canonicalize(parent) else {
            return;
        };
        if let Ok(mut set) = self.0.lock() {
            set.retain(|grant| grant.path != path);
            set.insert(ExportGrant {
                path,
                canonical_parent,
            });
        }
    }

    /// 許可があれば消費して `true`。完全一致に加え、選択時の親ディレクトリが同じ実体か確かめる。
    pub fn take(&self, path: &Path) -> Option<PathBuf> {
        if !path.is_absolute() || path.file_name().is_none() {
            return None;
        }
        let parent = path.parent()?;
        let Ok(canonical_parent) = std::fs::canonicalize(parent) else {
            return None;
        };
        let Ok(mut set) = self.0.lock() else {
            return None;
        };
        let grant = set.iter().find(|grant| grant.path == path).cloned()?;
        set.remove(&grant);
        (grant.canonical_parent == canonical_parent).then_some(grant.canonical_parent)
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
                .ok_or_else(|| tr!("shellExportFile.percentDecode").to_string())?;
            out.push(hex);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| tr!("shellExportFile.percentDecode2").to_string())
}

/// 一時ファイルに書いてから置き換える。
#[cfg(test)]
pub fn write_atomically(path: &Path, data: &[u8]) -> std::io::Result<()> {
    write_atomically_in_parent(path, data, None)
}

/// 許可時に記録した実ディレクトリと一致する場合だけ書き出す。
#[allow(clippy::too_many_lines)] // 文言の引数を改行して書く分だけ長い
pub fn write_atomically_in_parent(
    path: &Path,
    data: &[u8],
    expected_parent: Option<&Path>,
) -> std::io::Result<()> {
    if !path.is_absolute() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            tr!("shellExportFile.writeAtomicallyInParent"),
        ));
    }
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                tr!("shellExportFile.writeAtomicallyInParent2"),
            )
        })?;
    let canonical_dir = std::fs::canonicalize(dir)?;
    if expected_parent.is_some_and(|expected| expected != canonical_dir.as_path()) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            tr!("shellExportFile.writeAtomicallyInParent3"),
        ));
    }
    let name = path.file_name().ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            tr!("shellExportFile.writeAtomicallyInParent4"),
        )
    })?;
    // 親の symlink は選択時に解決した実ディレクトリへ固定し、対象ファイル自体の symlink は拒否する。
    let target = canonical_dir.join(name);
    match std::fs::symlink_metadata(&target) {
        Ok(metadata) if metadata.file_type().is_symlink() => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                tr!("shellExportFile.writeAtomicallyInParent5"),
            ));
        }
        Ok(metadata) if metadata.is_dir() => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                tr!("shellExportFile.writeAtomicallyInParent6"),
            ));
        }
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                tr!("shellExportFile.writeAtomicallyInParent7"),
            ));
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let mut temp_path = None;
    let result = (|| {
        // 固有名を create_new で確保し、予測可能な固定名の残骸を削除しない。
        let mut file = None;
        for _ in 0..128 {
            let serial = EXPORT_TEMP_SERIAL.fetch_add(1, Ordering::Relaxed);
            let mut temp_name = std::ffi::OsString::from(".");
            temp_name.push(name);
            temp_name.push(format!(".{}-{serial}.tmp", std::process::id()));
            let candidate = canonical_dir.join(temp_name);
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&candidate)
            {
                Ok(created) => {
                    temp_path = Some(candidate);
                    file = Some(created);
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        let temp = temp_path.as_ref().ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                tr!("shellExportFile.writeAtomicallyInParent8"),
            )
        })?;
        let mut file = file.ok_or_else(|| {
            std::io::Error::other(tr!("shellExportFile.writeAtomicallyInParent9"))
        })?;
        file.write_all(data)?;
        file.sync_all()?;
        drop(file);
        // 保存ダイアログの選択後に親 symlink が差し替わっていないか、確定直前にも再検査する。
        if std::fs::canonicalize(dir)? != canonical_dir {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                tr!("shellExportFile.writeAtomicallyInParent3"),
            ));
        }
        std::fs::rename(temp, &target)
    })();
    if result.is_err() {
        if let Some(temp) = temp_path {
            let _ = std::fs::remove_file(temp);
        }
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
        assert!(grants.take(&path).is_none());
        grants.grant(path.clone());
        assert!(grants.take(&path).is_some());
        assert!(grants.take(&path).is_none());
        // 相対パスは許可があっても書かない
        let relative = PathBuf::from("a.txt");
        grants.grant(relative.clone());
        assert!(grants.take(&relative).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn 書き出し先のシンボリックリンクは拒否して参照先を変更しない() {
        use std::os::unix::fs::symlink;
        let dir = scratch("target-symlink");
        let outside = dir.join("outside.txt");
        let link = dir.join("link.txt");
        std::fs::write(&outside, b"original").unwrap();
        symlink(&outside, &link).unwrap();
        assert!(write_atomically(&link, b"replacement").is_err());
        assert_eq!(std::fs::read(&outside).unwrap(), b"original");
        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn 許可後に親ディレクトリのsymlink先が変わったら許可を拒否する() {
        use std::os::unix::fs::symlink;
        let dir = scratch("parent-symlink");
        let first = dir.join("first");
        let second = dir.join("second");
        let link = dir.join("selected");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        symlink(&first, &link).unwrap();
        let path = link.join("out.txt");
        let grants = ExportGrants::default();
        grants.grant(path.clone());
        std::fs::remove_file(&link).unwrap();
        symlink(&second, &link).unwrap();
        assert!(grants.take(&path).is_none());
        assert!(!second.join("out.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn 許可を消費した後の親symlink差し替えも書き込み直前に拒否する() {
        use std::os::unix::fs::symlink;
        let dir = scratch("parent-symlink-after-take");
        let first = dir.join("first");
        let second = dir.join("second");
        let link = dir.join("selected");
        std::fs::create_dir_all(&first).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        symlink(&first, &link).unwrap();
        let path = link.join("out.txt");
        let grants = ExportGrants::default();
        grants.grant(path.clone());
        let expected_parent = grants.take(&path).unwrap();
        std::fs::remove_file(&link).unwrap();
        symlink(&second, &link).unwrap();
        assert!(write_atomically_in_parent(&path, b"x", Some(&expected_parent)).is_err());
        assert!(!second.join("out.txt").exists());
        let _ = std::fs::remove_dir_all(&dir);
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
