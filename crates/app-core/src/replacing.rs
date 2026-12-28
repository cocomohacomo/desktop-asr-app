//! Same-directory atomic replacement using a uniquely-created temporary file.
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::path::{Path, PathBuf};
use same_file::Handle;
const ATTEMPTS: u32 = 16;
struct Temp {
    path: PathBuf,
    file: File,
    made: Option<Handle>,
}
#[cfg(windows)]
fn observe(_: &File, path: &Path) -> io::Result<Handle> {
    use std::os::windows::fs::OpenOptionsExt;
    let file = OpenOptions::new().access_mode(0x80).open(path)?;
    Handle::from_file(file)
}
#[cfg(not(windows))]
fn observe(file: &File, _: &Path) -> io::Result<Handle> {
    Handle::from_file(file.try_clone()?)
}
impl Temp {
    fn beside(path: &Path, mut tag: impl FnMut() -> u64) -> io::Result<(Self, File)> {
        let dir = path.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        let mut tried = 1;
        loop {
            let temp = dir.join(format!(".vdoc-write-{:016x}.tmp", tag()));
            match OpenOptions::new().write(true).create_new(true).open(&temp) {
                Ok(file) => {
                    let made = observe(&file, &temp).ok()
                        .filter(|made| Handle::from_path(&temp).is_ok_and(|now| now == *made));
                    let writer = match file.try_clone() {
                        Ok(writer) => writer,
                        Err(error) => {
                            if made.as_ref().is_some_and(|made| Handle::from_path(&temp).is_ok_and(|now| now == *made)) {
                                let _ = std::fs::remove_file(&temp);
                            }
                            return Err(error);
                        }
                    };
                    return Ok((Self { path: temp, file, made }, writer));
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists && tried < ATTEMPTS => tried += 1,
                Err(e) => return Err(e),
            }
        }
    }
    fn written(&self) -> u64 { self.file.metadata().map_or(0, |m| m.len()) }
    fn is_mine(&self, file: io::Result<Handle>) -> bool {
        self.made.as_ref().is_some_and(|made| file.is_ok_and(|now| now == *made))
    }
    fn sync(&self) -> io::Result<()> {
        let file = OpenOptions::new().write(true).open(&self.path)?;
        file.sync_all()?;
        if self.is_mine(Handle::from_file(file)) { Ok(()) }
        else { Err(io::Error::other("一時ファイルが別のファイルに置き換えられました")) }
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        if self.is_mine(Handle::from_path(&self.path)) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}
#[derive(Debug)]
pub(crate) enum ReplaceError<E> {
    Create(io::Error),
    Write(E, u64),
    Sync(io::Error, u64),
    Replace(io::Error),
}
pub(crate) fn replace_with<E>(path: &Path, write: impl FnOnce(File, &Path) -> Result<(), E>) -> Result<u64, ReplaceError<E>> {
    let (temp, file) = Temp::beside(path, rand::random).map_err(ReplaceError::Create)?;
    write(file, &temp.path).map_err(|e| ReplaceError::Write(e, temp.written()))?;
    temp.sync().map_err(|e| ReplaceError::Sync(e, temp.written()))?;
    let written = temp.written();
    std::fs::rename(&temp.path, path).map_err(ReplaceError::Replace)?;
    Ok(written)
}
pub(crate) fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    replace_with(path, |mut file, _| file.write_all(bytes)).map(drop).map_err(|e| match e {
        ReplaceError::Create(e) | ReplaceError::Write(e, _) | ReplaceError::Sync(e, _) | ReplaceError::Replace(e) => e,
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
    fn count(dir: &Path) -> usize { std::fs::read_dir(dir).unwrap().count() }
    #[test]
    fn unknown_identity_never_authorizes_deletion() {
        let dir = scratch("unknown");
        let path = dir.join("unknown.tmp");
        let file = OpenOptions::new().write(true).create_new(true).open(&path).unwrap();
        let temp = Temp { path: path.clone(), file, made: None };
        assert!(!temp.is_mine(Handle::from_path(&path)));
        drop(temp);
        assert!(path.exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn it_replaces_and_leaves_no_temporary_file() {
        let dir = scratch("ok");
        let path = dir.join("a.json");
        let bystander = dir.join("a.json.tmp");
        std::fs::write(&path, "old").unwrap();
        std::fs::write(&bystander, "利用者のファイル").unwrap();
        write_atomically(&path, b"new").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"new");
        assert_eq!(std::fs::read_to_string(&bystander).unwrap(), "利用者のファイル");
        assert_eq!(count(&dir), 2);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn a_failure_keeps_the_target_and_removes_only_its_own_file() {
        let dir = scratch("fail");
        let path = dir.join("a.wav");
        std::fs::write(&path, "old").unwrap();
        let failed = replace_with(&path, |mut file, _| { file.write_all(b"part").unwrap(); Err("読めません") });
        assert!(matches!(failed, Err(ReplaceError::Write("読めません", 4))));
        assert_eq!(std::fs::read(&path).unwrap(), b"old");
        assert_eq!(count(&dir), 1);
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn an_existing_file_of_the_same_name_is_never_opened() {
        let dir = scratch("taken");
        let path = dir.join("a.wav");
        let taken = dir.join(format!(".vdoc-write-{:016x}.tmp", 1));
        std::fs::write(&taken, "前に残ったもの").unwrap();
        let mut tags = 1..;
        let (temp, _) = Temp::beside(&path, || tags.next().unwrap()).unwrap();
        assert_ne!(temp.path, taken);
        drop(temp);
        assert_eq!(std::fs::read_to_string(&taken).unwrap(), "前に残ったもの");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
