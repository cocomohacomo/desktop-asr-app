//! 同じフォルダの一時ファイルへ書き、同期してから置き換える。
//!
//! 一時ファイルは毎回ほかに無い名前で新しく作る。利用者の選んだフォルダにも書くので、前に残ったもの・
//! ほかのアプリや利用者のファイル・リンクを開いて上書きすることも、消すこともない。
//! 失敗したら、置き換え先はそのままで、自分の作った一時ファイルだけを消す。
//!
//! 作ったときに開いたまま書く。場所でしか書けない相手（Windows の AAC）のためにも、書き終えたら、その場所に
//! あるのが作ったファイルのままかを確かめ、違えば置き換えず、消しもしない。

use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};

use same_file::Handle;

/// 名前がたまたま重なったときに試す回数。
const ATTEMPTS: u32 = 16;

/// 自分で作った一時ファイル。落とすと消える。
struct Temp {
    path: PathBuf,
    /// 作成時のハンドルを保持し、書き込み量を実体から取得する。
    file: File,
    /// 作ったファイル。開いたままなので、番号がほかのファイルに使い回されない。
    /// ファイルの番号が当てにならない保存先では None（確かめない）。
    made: Option<Handle>,
}

/// 書き込みの妨げにならない、見分けるためだけの 2 つ目の口。
#[cfg(windows)]
fn observe(_: &File, path: &Path) -> io::Result<Handle> {
    use std::os::windows::fs::OpenOptionsExt;
    // FILE_READ_ATTRIBUTES だけを要求し、読み書き・削除の共有を許す。
    // AAC (Media Foundation) が同じ一時ファイルを開く間も、識別用ハンドルが妨げない。
    let file = OpenOptions::new()
        .access_mode(0x80)
        .share_mode(0x1 | 0x2 | 0x4)
        .open(path)?;
    Handle::from_file(file)
}

#[cfg(not(windows))]
fn observe(file: &File, _: &Path) -> io::Result<Handle> {
    Handle::from_file(file.try_clone()?)
}

impl Temp {
    fn beside(path: &Path, mut tag: impl FnMut() -> u64) -> io::Result<(Self, File)> {
        let dir = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut tried = 1;
        loop {
            let temp = dir.join(format!(".vdoc-write-{:016x}.tmp", tag()));
            match OpenOptions::new().write(true).create_new(true).open(&temp) {
                Ok(file) => {
                    // 同じファイルの番号が 2 度とも同じに読めるときだけ、番号を当てにする。
                    let made = observe(&file, &temp)
                        .ok()
                        .filter(|made| Handle::from_path(&temp).is_ok_and(|now| now == *made));
                    let writer = match file.try_clone() {
                        Ok(writer) => writer,
                        Err(error) => {
                            if made.as_ref().is_some_and(|made| {
                                Handle::from_path(&temp).is_ok_and(|now| now == *made)
                            }) {
                                let _ = std::fs::remove_file(&temp);
                            }
                            return Err(error);
                        }
                    };
                    return Ok((
                        Self {
                            path: temp,
                            file,
                            made,
                        },
                        writer,
                    ));
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists && tried < ATTEMPTS => tried += 1,
                Err(e) => return Err(e),
            }
        }
    }

    /// 書いた大きさ（調べられなければ 0）。
    fn written(&self) -> u64 {
        self.file.metadata().map_or(0, |m| m.len())
    }

    /// `file` が、自分の作ったファイル。
    fn is_mine(&self, file: io::Result<Handle>) -> bool {
        self.made
            .as_ref()
            .is_some_and(|made| file.is_ok_and(|now| now == *made))
    }

    /// 書いたものをディスクに残す。ほかのファイルに置き換わっていたら断る。
    fn sync(&self) -> io::Result<()> {
        let file = OpenOptions::new().write(true).open(&self.path)?;
        file.sync_all()?;
        if self.is_mine(Handle::from_file(file)) {
            Ok(())
        } else {
            Err(io::Error::other(
                "書いている間に、一時ファイルがほかのファイルに置き換えられました",
            ))
        }
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        // 置き換えた後は、もう無い。ほかのファイルに置き換わっていたら残す。
        if self.is_mine(Handle::from_path(&self.path)) {
            let _ = std::fs::remove_file(&self.path);
        }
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

/// 空の一時ファイルと、その場所を渡して `write` に書かせ、同期してから `path` と置き換える。
/// 書いたバイト数を返す。
pub(crate) fn replace_with<E>(
    path: &Path,
    write: impl FnOnce(File, &Path) -> Result<(), E>,
) -> Result<u64, ReplaceError<E>> {
    let (temp, file) = Temp::beside(path, rand::random).map_err(ReplaceError::Create)?;
    write(file, &temp.path).map_err(|e| ReplaceError::Write(e, temp.written()))?;
    temp.sync()
        .map_err(|e| ReplaceError::Sync(e, temp.written()))?;
    let written = temp.written();
    std::fs::rename(&temp.path, path).map_err(ReplaceError::Replace)?;
    Ok(written)
}

/// `bytes` で `path` を置き換える。
pub(crate) fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace_with(path, |mut file, _| file.write_all(bytes))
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
    fn unknown_identity_never_authorizes_deletion() {
        let dir = scratch("unknown");
        let path = dir.join("unknown.tmp");
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
            .unwrap();
        let temp = Temp {
            path: path.clone(),
            file,
            made: None,
        };
        assert!(!temp.is_mine(Handle::from_path(&path)));
        drop(temp);
        assert!(path.exists(), "識別できないファイルは削除しない");
        std::fs::remove_dir_all(dir).unwrap();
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
        let failed = replace_with(&path, |mut file, _| {
            file.write_all(b"part").unwrap();
            Err("読めません")
        });
        assert!(matches!(failed, Err(ReplaceError::Write("読めません", 4))));
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        assert_eq!(count(&dir), 1);
        // 置き換え先がフォルダなら置けない。
        let folder = dir.join("folder");
        std::fs::create_dir_all(folder.join("inside")).unwrap();
        let failed = replace_with(&folder, |mut file, _| file.write_all(b"new"));
        assert!(matches!(failed, Err(ReplaceError::Replace(_))));
        assert!(folder.join("inside").is_dir());
        assert_eq!(count(&dir), 2);
        let missing = dir.join("none").join("a.wav");
        let failed = replace_with(&missing, |_, _| Ok::<_, ()>(()));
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
        let (temp, _) = Temp::beside(&path, || tags.next().unwrap()).unwrap();
        assert!(temp.path != taken && temp.path.exists());
        #[cfg(unix)]
        assert!(!path.exists(), "リンクの先に作らない");
        drop(temp);
        assert!(Temp::beside(&path, || 1).is_err());
        assert_eq!(std::fs::read_to_string(&taken).unwrap(), "前に残ったもの");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_file_put_in_place_of_the_temporary_one_is_neither_used_nor_removed() {
        let dir = scratch("swapped");
        let path = dir.join("a.wav");
        std::fs::write(&path, "old").unwrap();
        // 開いたままのファイルへ書いても、場所へ書いても同じ。
        for by_path in [false, true] {
            let mut swapped = PathBuf::new();
            let failed = replace_with(&path, |mut file, temp| {
                swapped = temp.to_path_buf();
                if by_path {
                    drop(file);
                    std::fs::write(temp, "new")?;
                } else {
                    file.write_all(b"new")?;
                }
                std::fs::rename(temp, dir.join("moved"))?;
                std::fs::write(temp, "ほかのファイル")
            });
            assert!(matches!(failed, Err(ReplaceError::Sync(..))), "{failed:?}");
            assert_eq!(std::fs::read(&path).unwrap(), b"old");
            assert_eq!(std::fs::read_to_string(&swapped).unwrap(), "ほかのファイル");
            std::fs::remove_file(swapped).unwrap();
            // 場所へ書く相手は、同じファイルの中身を入れ替えるだけなので通る。
            replace_with(&path, |file, temp| {
                if by_path {
                    drop(file);
                }
                std::fs::write(temp, "new")
            })
            .unwrap();
            assert_eq!(std::fs::read(&path).unwrap(), b"new");
            std::fs::write(&path, "old").unwrap();
        }
        assert_eq!(count(&dir), 2);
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
