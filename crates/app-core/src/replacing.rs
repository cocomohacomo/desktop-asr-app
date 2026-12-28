//! 同じフォルダの一時ファイルへ書き、同期してから置き換える。
//!
//! 一時ファイルは毎回ほかに無い名前で新しく作る。利用者の選んだフォルダにも書くので、前に残ったもの・
//! ほかのアプリや利用者のファイル・リンクを開いて上書きすることも、消すこともない。
//! 失敗したら、置き換え先はそのままで、自分の作った一時ファイルだけを消す。

use std::fs::OpenOptions;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};

/// 名前がたまたま重なったときに試す回数。
const ATTEMPTS: u32 = 16;

/// 自分で作った一時ファイル。落とすと消える。
struct Temp(PathBuf);

impl Temp {
    fn beside(path: &Path, mut tag: impl FnMut() -> u64) -> io::Result<Self> {
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut tried = 1;
        loop {
            let temp = dir.join(format!(".vdoc-write-{:016x}.tmp", tag()));
            match OpenOptions::new().write(true).create_new(true).open(&temp) {
                Ok(_) => return Ok(Self(temp)),
                Err(e) if e.kind() == ErrorKind::AlreadyExists && tried < ATTEMPTS => tried += 1,
                Err(e) => return Err(e),
            }
        }
    }

    /// 書いた大きさ（調べられなければ 0）。
    fn written(&self) -> u64 {
        std::fs::metadata(&self.0).map_or(0, |m| m.len())
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        // 置き換えた後は、もう無い。
        let _ = std::fs::remove_file(&self.0);
    }
}

/// 置き換えられなかった理由。
#[derive(Debug)]
pub(crate) enum ReplaceError<E> {
    /// 一時ファイルを作れない。
    Create(io::Error),
    /// `write` の失敗と、それまでに書いた大きさ。
    Write(E, u64),
    /// 書いたものをディスクに残せない。
    Sync(io::Error, u64),
    /// 置き換え先に置けない。
    Replace(io::Error),
}

/// 一時ファイル（空で作ってある）へ `write` に書かせ、同期してから `path` と置き換える。
/// 書いたバイト数を返す。
pub(crate) fn replace_with<E>(
    path: &Path,
    write: impl FnOnce(&Path) -> Result<(), E>,
) -> Result<u64, ReplaceError<E>> {
    let temp = Temp::beside(path, rand::random).map_err(ReplaceError::Create)?;
    write(&temp.0).map_err(|e| ReplaceError::Write(e, temp.written()))?;
    OpenOptions::new()
        .write(true)
        .open(&temp.0)
        .and_then(|file| file.sync_all())
        .map_err(|e| ReplaceError::Sync(e, temp.written()))?;
    let written = temp.written();
    std::fs::rename(&temp.0, path).map_err(ReplaceError::Replace)?;
    Ok(written)
}

/// `bytes` で `path` を置き換える。
pub(crate) fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace_with(path, |temp| std::fs::write(temp, bytes))
        .map(drop)
        .map_err(|e| match e {
            ReplaceError::Create(e)
            | ReplaceError::Write(e, _)
            | ReplaceError::Sync(e, _)
            | ReplaceError::Replace(e) => e,
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("replacing-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn count(dir: &Path) -> usize {
        std::fs::read_dir(dir).unwrap().count()
    }

    #[test]
    fn it_replaces_and_leaves_no_temporary_file() {
        let dir = scratch("ok");
        let path = dir.join("a.json");
        // 以前はこの名前を一時ファイルに使い、利用者のファイルでも上書きしていた。
        let bystander = dir.join("a.json.tmp");
        std::fs::write(&path, "old").unwrap();
        std::fs::write(&bystander, "利用者のファイル").unwrap();
        write_atomically(&path, b"new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert_eq!(
            std::fs::read_to_string(&bystander).unwrap(),
            "利用者のファイル"
        );
        assert_eq!(count(&dir), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_failure_keeps_the_target_and_removes_only_its_own_file() {
        let dir = scratch("fail");
        let path = dir.join("a.wav");
        std::fs::write(&path, "old").unwrap();
        let failed = replace_with(&path, |temp| {
            std::fs::write(temp, "part").unwrap();
            Err("読めません")
        });
        assert!(matches!(failed, Err(ReplaceError::Write("読めません", 4))));
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        assert_eq!(count(&dir), 1);
        // 置き換え先がフォルダなら置けない。
        let folder = dir.join("folder");
        std::fs::create_dir_all(folder.join("inside")).unwrap();
        let failed = replace_with(&folder, |temp| std::fs::write(temp, "new"));
        assert!(matches!(failed, Err(ReplaceError::Replace(_))));
        assert!(folder.join("inside").is_dir());
        assert_eq!(count(&dir), 2);
        let missing = dir.join("none").join("a.wav");
        let failed = replace_with(&missing, |_| Ok::<_, ()>(()));
        assert!(matches!(failed, Err(ReplaceError::Create(_))));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn an_existing_file_or_link_of_the_same_name_is_never_opened() {
        let dir = scratch("taken");
        let path = dir.join("a.wav");
        let taken = dir.join(format!(".vdoc-write-{:016x}.tmp", 1));
        std::fs::write(&taken, "前に残ったもの").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&path, dir.join(format!(".vdoc-write-{:016x}.tmp", 2))).unwrap();
        let mut tags = 1..;
        let temp = Temp::beside(&path, || tags.next().unwrap()).unwrap();
        assert!(temp.0 != taken && temp.0.exists());
        #[cfg(unix)]
        assert!(!path.exists(), "リンクの先に作らない");
        drop(temp);
        assert!(Temp::beside(&path, || 1).is_err());
        assert_eq!(std::fs::read_to_string(&taken).unwrap(), "前に残ったもの");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn writes_at_the_same_time_do_not_mix() {
        let dir = scratch("race");
        let path = dir.join("a.bin");
        std::thread::scope(|scope| {
            for byte in 0..8u8 {
                let path = &path;
                scope.spawn(move || {
                    for _ in 0..20 {
                        // Windows では、同時の置き換えが断られることがある（混ざりはしない）。
                        let _ = write_atomically(path, &[byte; 10_000]);
                    }
                });
            }
        });
        let bytes = std::fs::read(&path).unwrap();
        assert_eq!(bytes.len(), 10_000);
        assert!(bytes.iter().all(|b| *b == bytes[0]));
        assert_eq!(count(&dir), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
