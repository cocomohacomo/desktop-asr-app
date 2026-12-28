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

/// Stable file identity captured without retaining an OS handle.
/// A retained handle can prevent Media Foundation from opening the same temp file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileIdentity {
    volume: u64,
    index: u64,
}

#[cfg(unix)]
fn identity(metadata: &std::fs::Metadata) -> Option<FileIdentity> {
    use std::os::unix::fs::MetadataExt;
    Some(FileIdentity {\n        volume: metadata.dev(),\n        index: metadata.ino(),\n    })
}

#[cfg(windows)]
fn identity(metadata: &std::fs::Metadata) -> Option<FileIdentity> {
    use std::os::windows::fs::MetadataExt;
    // Rust 1.85 の MetadataExt で安定して取得できる作成時刻を識別子に使う。
    // 一時ファイルは create_new で作るため、通常の置換では作成時刻が変わる。
    let created = metadata.creation_time();
    (created != 0).then_some(FileIdentity {
        volume: 0,
        index: created,
    })
}

#[cfg(not(any(unix, windows)))]
fn identity(_: &std::fs::Metadata) -> Option<FileIdentity> {
    None
}

fn path_identity(path: &Path) -> Option<FileIdentity> {
    std::fs::metadata(path)\n        .ok()\n        .and_then(|metadata| identity(&metadata))
}

/// 名前がたまたま重なったときに試す回数。
const ATTEMPTS: u32 = 16;

/// 自分で作った一時ファイル。落とすと消える。
struct Temp {
    path: PathBuf,
    /// 作成時に記録した識別情報。OSハンドルは保持しない（Media Foundationと競合させない）。
    /// ファイルの番号が当てにならない保存先では None（確かめない）。
    made: Option<FileIdentity>,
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
                    // ファイルの番号を記録するが、識別用ハンドルは残さない。
                    // Media Foundation は同じ一時ファイルを自分で開くため、ハンドル保持は共有違反になる。
                    let made = file
                        .metadata()
                        .ok()
                        .and_then(|metadata| identity(&metadata))
                        .filter(|made| path_identity(&temp) == Some(*made));
                    return Ok((Self { path: temp, made }, file));
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists && tried < ATTEMPTS => tried += 1,
                Err(e) => return Err(e),
            }
        }
    }

    /// 書いた大きさ（調べられなければ 0）。
    fn written(&self) -> u64 {
        match (self.made, std::fs::metadata(&self.path)) {
            (Some(made), Ok(metadata)) if identity(&metadata) == Some(made) => metadata.len(),
            (None, Ok(metadata)) => metadata.len(),
            _ => 0,
        }
    }

    /// `file` が、自分の作ったファイル。確かめられない保存先では None。
    fn is_mine(&self, file: &File) -> Option<bool> {
        let made = self.made?;
        Some(\n            file.metadata()\n                .ok()\n                .and_then(|metadata| identity(&metadata))\n                == Some(made),\n        )
    }

    /// 書いたものをディスクに残す。ほかのファイルに置き換わっていたら断る。
    fn sync(&self) -> io::Result<()> {
        let file = OpenOptions::new().write(true).open(&self.path)?;
        // 開いたファイル自身の識別を確認してから同期する。パスの再解決による取り違えを避ける。
        if self.is_mine(&file).unwrap_or(true) {
            file.sync_all()
        } else {
            Err(io::Error::other(
                "書いている間に、一時ファイルがほかのファイルに置き換えられました",
            ))
        }
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        // 置き換えた後は、もう無い。ほかのファイルに置き換わっていたら、また確かめられなければ残す。
        if self.made.is_some() && path_identity(&self.path) == self.made {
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
    fn a_place_without_reliable_identity_can_still_be_saved_to() {
        let dir = scratch("unknown");
        let (mut temp, mut file) = Temp::beside(&dir.join("a.json"), || 1).unwrap();
        temp.made = None;
        file.write_all(b"new").unwrap();
        drop(file);
        assert_eq!(temp.written(), 3);
        temp.sync().unwrap();
        let path = temp.path.clone();
        drop(temp);
        assert!(
            path.exists(),
            "自分のものと確かめられないファイルは消さない"
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn aac_can_open_the_temp_file_without_a_retained_identity_handle() {
        use std::os::windows::fs::OpenOptionsExt;

        let dir = scratch("aac-share");
        let (temp, file) = Temp::beside(&dir.join("out.m4a"), || 1).unwrap();
        drop(file);
        // Media Foundation opens the path itself. An identity-only handle must not
        // remain open and block a writer that requests exclusive sharing.
        let writer = OpenOptions::new()
            .write(true)
            .share_mode(0)
            .open(&temp.path)
            .expect("一時ファイルを排他的に開ける");
        drop(writer);
        drop(temp);
        assert_eq!(count(&dir), 0);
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
