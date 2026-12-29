//! `RenameProject`: 開いている .vdoc のファイル名を変える（中身は書き直さない）。

use std::path::Path;

use contract::{CommandResult, CoreEvent, RejectCode};

use super::Actor;
use crate::core::Outcome;
use crate::lock::{self, Acquired};
use crate::playback::PlaybackAction;

fn failed(message: String) -> Outcome {
    (
        CommandResult::rejected(RejectCode::FileAccess, message),
        Vec::new(),
    )
}

/// 大文字と小文字だけを変えるなど、名前は違っても同じファイルを指す。
fn same_file(a: &Path, b: &Path) -> bool {
    matches!((a.canonicalize(), b.canonicalize()), (Ok(a), Ok(b)) if a == b)
}

impl Actor {
    pub(super) fn rename_project(&mut self, name: &str) -> Outcome {
        let target = crate::rename::vdoc_file_name(name)
            .and_then(|file| Ok((self.core.rename_target(&file)?, file)));
        let (to, file) = match target {
            Ok((Some(to), file)) => (to, file),
            Ok((None, file)) => {
                return (CommandResult::Accepted, self.core.name_unsaved(file));
            }
            Err(rejected) => return (rejected, Vec::new()),
        };
        let Some(from) = self.core.project_state().path().map(Path::to_path_buf) else {
            return (CommandResult::Accepted, Vec::new());
        };
        if to == from {
            return (CommandResult::Accepted, Vec::new());
        }
        if self.core.backup_state().is_running() && !self.core.backup_state().is_automatic() {
            return (
                CommandResult::rejected(
                    RejectCode::Locked,
                    "バックアップを作っています。終わってから変えてください。",
                ),
                Vec::new(),
            );
        }
        let same = same_file(&from, &to);
        if !same && to.symlink_metadata().is_ok() {
            return failed(format!(
                "同じ場所に「{file}」が既にあります。別の名前にしてください。"
            ));
        }
        // 新しい名前の編集ロックを先に取る。同じファイルなら、今のロックがそのまま新しい名前のロックになる。
        let acquired = if same {
            None
        } else {
            match lock::acquire(&to, &self.lock_owner) {
                Acquired::Owned(lock) => Some(lock),
                Acquired::ReadOnly(reason) => {
                    return failed(format!("ファイル名を変えられません: {reason}"));
                }
                Acquired::Unwritable(reason) => {
                    return failed(format!("ファイル名を変えられません（{reason}）。"));
                }
            }
        };
        // 自動バックアップが読んでいる間は、Windows の共有フォルダーで名前を変えられない。
        if let Some(backup) = self.yield_backup_to_save() {
            let _ = backup.join();
        }
        if self.core.audio_source().is_some_and(|s| s.path == from) {
            self.perform(vec![PlaybackAction::Stop]);
        }
        if let Err(e) = std::fs::rename(&from, &to) {
            if let Some(lock) = acquired {
                lock::release(&lock, &self.lock_owner);
            }
            return failed(format!(
                "ファイル名を変えられませんでした（{e}）。ファイルは元の名前のままです。"
            ));
        }
        let _ = vdoc::sync_parent_dir(&to);
        if let Some(lock) = acquired {
            self.release_lock();
            self.held_lock = Some((to.clone(), lock));
        } else if let Some((held, lock)) = &mut self.held_lock {
            held.clone_from(&to);
            *lock = lock::lock_path(&to);
        }
        let mut events: Vec<CoreEvent> = self.core.renamed(&from, to.clone());
        events.extend(self.replace_recent(&from, &to));
        self.journal_tick();
        (CommandResult::Accepted, events)
    }
}
