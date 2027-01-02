//! 入力ファイルの同一性（16.33）。
//!
//! 登録時にパス・大きさ・更新日時・OS のファイル識別・内容の指紋（先頭・中央・末尾の 1 MiB と
//! 大きさの SHA-256）を記録する。再開・再試行の前に全部を比べ、1 つでも違えば同じファイルとは
//! みなさない（誤認を避ける側に倒す）。同名であることだけを根拠にしない。

use messages::tr;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::time::UNIX_EPOCH;

use sha2::{Digest, Sha256};

use crate::{BatchError, BatchResult, hex};

/// 指紋に読む 1 か所の長さ。
const SAMPLE: u64 = 1 << 20;

/// 記録した入力の同一性。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputIdentity {
    pub path: String,
    pub size: u64,
    /// 最終更新日時（UNIX ミリ秒）。
    pub modified_ms: i64,
    /// OS のファイル識別（Unix はデバイスと inode、Windows は作成日時）。取れなければ `None`。
    pub file_id: Option<String>,
    /// 内容の指紋。
    pub fingerprint: String,
}

/// 同一性の確認の結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdentityCheck {
    Same,
    /// 無い・読めない（移動・削除・アクセス不能）。
    Missing(String),
    /// 別のファイル・変更されたファイル（何が違うか）。
    Changed(String),
}

impl InputIdentity {
    /// 今のファイルの同一性を記録する。
    pub fn capture(path: &Path) -> BatchResult<Self> {
        let meta =
            std::fs::metadata(path).map_err(|e| BatchError(tr!("batchIdentity.capture", e = e)))?;
        if !meta.is_file() {
            return Err(BatchError(tr!("batchIdentity.capture2").into()));
        }
        let fingerprint = fingerprint(path, meta.len())
            .map_err(|e| BatchError(tr!("batchIdentity.capture3", e = e)))?;
        Ok(Self {
            path: path.to_string_lossy().into_owned(),
            size: meta.len(),
            modified_ms: modified_ms(&meta),
            file_id: file_id(&meta),
            fingerprint,
        })
    }

    /// 記録した場所のファイルが、記録したときと同じか。
    pub fn check(&self) -> IdentityCheck {
        self.check_at(Path::new(&self.path))
    }

    /// `path` のファイルが記録したファイルと同じか（再指定ではファイル識別を比べない）。
    pub fn check_at(&self, path: &Path) -> IdentityCheck {
        let now = match Self::capture(path) {
            Ok(now) => now,
            Err(BatchError(message)) => return IdentityCheck::Missing(message),
        };
        let relocated = now.path != self.path;
        let mut changed = Vec::new();
        if now.size != self.size {
            changed.push(tr!("batchIdentity.checkAt"));
        }
        if !relocated && now.modified_ms != self.modified_ms {
            changed.push(tr!("batchIdentity.checkAt2"));
        }
        if !relocated && now.file_id.is_some() && now.file_id != self.file_id {
            changed.push(tr!("batchIdentity.checkAt3"));
        }
        if now.fingerprint != self.fingerprint {
            changed.push(tr!("batchIdentity.checkAt4"));
        }
        if changed.is_empty() {
            IdentityCheck::Same
        } else {
            IdentityCheck::Changed(tr!("batchIdentity.checkAt5", join = changed.join("・")))
        }
    }
}

fn modified_ms(meta: &std::fs::Metadata) -> i64 {
    meta.modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .and_then(|d| i64::try_from(d.as_millis()).ok())
        .unwrap_or(0)
}

#[cfg(unix)]
#[allow(clippy::unnecessary_wraps)] // Windows 版と形をそろえる
fn file_id(meta: &std::fs::Metadata) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    Some(format!("{}:{}", meta.dev(), meta.ino()))
}

#[cfg(not(unix))]
fn file_id(meta: &std::fs::Metadata) -> Option<String> {
    // 「変わった」と断る理由を増やすためだけの値で、これが同じでも、大きさ・日時・内容を必ず比べる。
    // ファイルの番号は共有フォルダーで変わることがあり、断りすぎるので、作成日時で代える
    // （コピー・置き換えで変わる）。取れなければ比べない。
    meta.created()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| format!("created:{}", d.as_nanos()))
}

/// 自分が書いたファイルの印: OS のファイルの番号・大きさ・更新日時。名前の変更とハードリンクでは変わらず、
/// ほかのファイルに置き換わると変わる（番号は消した後に使い回されるので、大きさ・日時も合わせる）。
/// ふつうのファイルでない（リンクなど）・番号が取れないときは `None`（自分のものと確かめられない）。
pub(crate) fn stamp(path: &Path) -> Option<String> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let (number, modified) = file_number(path, &meta)?;
    Some(format!("{number}:{}:{modified}", meta.len()))
}

#[cfg(unix)]
#[allow(clippy::unnecessary_wraps)] // Windows 版と形をそろえる
fn file_number(_: &Path, meta: &std::fs::Metadata) -> Option<(String, String)> {
    use std::os::unix::fs::MetadataExt;
    Some((
        format!("{}:{}", meta.dev(), meta.ino()),
        format!("{}.{}", meta.mtime(), meta.mtime_nsec()),
    ))
}

#[cfg(windows)]
fn file_number(path: &Path, meta: &std::fs::Metadata) -> Option<(String, String)> {
    use std::os::windows::fs::MetadataExt;
    let info = File::open(path)
        .and_then(|file| winapi_util::file::information(&file))
        .ok()?;
    Some((
        format!("{}:{}", info.volume_serial_number(), info.file_index()),
        meta.last_write_time().to_string(),
    ))
}

/// 大きさと、先頭・中央・末尾の 1 MiB の SHA-256（大きなファイルでもすぐ終わる）。
fn fingerprint(path: &Path, size: u64) -> std::io::Result<String> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    hasher.update(size.to_le_bytes());
    let mut starts = vec![0];
    if size > SAMPLE {
        starts.push(size / 2 - SAMPLE / 2);
        starts.push(size - SAMPLE);
    }
    let mut buffer = Vec::new();
    for start in starts {
        buffer.clear();
        file.seek(SeekFrom::Start(start))?;
        (&mut file).take(SAMPLE).read_to_end(&mut buffer)?;
        hasher.update(&buffer);
    }
    Ok(hex(&hasher.finalize()))
}
