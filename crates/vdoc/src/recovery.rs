//! 強制終了などで残った保存の一時ファイル（`.vdoc-save-*.tmp`）の回収（16.26.4・16.26.5, AT-012）。
//!
//! - 一時ファイルは、書き終えて検証する前に止まったもの（壊れている・途中まで）か、検証は済んだが
//!   置き換える前に止まったもののどちらか。保存先の .vdoc は置き換え（rename）が原子的なので、
//!   どちらの場合も前の中身か新しい中身のどちらかで壊れていない。
//! - 一時ファイルは読み込みと同じ検査をしてから提示する。回収は一時ファイルを保存先と同じフォルダの
//!   別名（`<名前> (復旧).vdoc`）にするだけで、元の .vdoc を上書きしない。
//! - 自動では消さない。消すのは利用者が確かめて選んだときだけ（[`discard_leftover`]）。

use messages::tr;
use std::fs;
use std::path::{Path, PathBuf};

use crate::TEMP_PREFIX;
use crate::backup::unused_name;
use crate::error::{VdocError, VdocErrorKind, VdocResult, fail};
use crate::read::{OpenedProject, open};

fn is_leftover_name(name: &str) -> bool {
    name.strip_prefix(TEMP_PREFIX)
        .and_then(|rest| rest.strip_suffix(".tmp"))
        .is_some_and(|tag| !tag.is_empty() && tag.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// フォルダ `dir` に残った保存の一時ファイル（名前順）。
pub fn find_leftovers(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter(|e| e.file_name().to_str().is_some_and(is_leftover_name))
        .map(|e| e.path())
        .collect();
    found.sort();
    found
}

fn check_leftover(temp: &Path) -> VdocResult<()> {
    let ok = temp
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(is_leftover_name);
    if ok {
        Ok(())
    } else {
        fail(VdocErrorKind::Unsafe, tr!("vdocRecovery.checkLeftover"))
    }
}

/// 一時ファイルを検査する（読み込みと同じ検査。ファイルは変えない）。
pub fn inspect_leftover(temp: &Path) -> VdocResult<OpenedProject> {
    check_leftover(temp)?;
    open(temp)
}

/// 検査に通った一時ファイルを `<target の名前> (復旧).vdoc` にして、その場所を返す。
/// `target` は変えない。
pub fn recover_leftover(temp: &Path, target: &Path) -> VdocResult<PathBuf> {
    inspect_leftover(temp)?;
    let dir = temp
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let stem = target
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("project");
    let recovered = unused_name(dir, stem, tr!("vdocRecovery.recoverLeftover"));
    fs::rename(temp, &recovered)
        .map_err(|e| VdocError::io(tr!("vdocRecovery.recoverLeftover2"), &e))?;
    Ok(recovered)
}

/// 利用者が選んだ一時ファイルを消す。
pub fn discard_leftover(temp: &Path) -> VdocResult<()> {
    check_leftover(temp)?;
    fs::remove_file(temp).map_err(|e| VdocError::io(tr!("vdocRecovery.discardLeftover"), &e))
}
