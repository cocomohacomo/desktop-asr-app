//! 声紋ストアのバックアップ（AT-016, 基本仕様 16.19.10・16.37.3）。
//!
//! - 置き場はアプリ管理領域の `backups/voiceprints/`。任意の場所への書き出しはしない
//!   （声紋単体の一般 Export は提供しない, 16.19.10）。
//! - 端末用（`device`）: ライブラリが暗号化したストアのファイル（`SEAVPE01`）を、そのまま写す
//!   （封印を解かない）。鍵（Windows は DPAPI、ほかは `<ストア>.key`）は写さない。この PC・この
//!   利用者の鍵でだけ戻せる。声紋の変更のたび・起動時に、前の世代と違えば作る。
//! - パスフレーズ用（`passphrase`）: エンジンの設定パック（声紋だけ）をパスフレーズで封印して
//!   作る（`SEASEC01`）。別の PC でも同じパスフレーズで戻せる。パスフレーズは保存しない。
//! - それぞれ 7 世代まで。目録（`.json`: 作成日時・種類・大きさ・SHA-256・人数）の無い世代は
//!   有効としない。戻す前に SHA-256 を確かめ、今のストアを `before-restore-*.oed` に退避する。

use std::path::{Path, PathBuf};

use contract::{VoiceprintBackupKind, VoiceprintBackupView};
use serde::{Deserialize, Serialize};

use crate::db_backup::{now_ms, sha256_hex};

/// 種類ごとに保つ世代の数。
pub const VOICEPRINT_BACKUP_GENERATIONS: usize = 7;
/// パスフレーズの最小の長さ（文字）。
pub const MIN_PASSPHRASE_CHARS: usize = 8;
/// 暗号化された声紋ストアの見出し（ライブラリの `SEAVPE01`）。
const SEALED_STORE: &[u8] = b"SEAVPE01";
/// 封印したファイルの見出し（ライブラリの `SEASEC01`）。
const SEALED_FILE: &[u8] = b"SEASEC01";
/// 残す「戻す前のストア」の数。
const KEPT_ASIDE: usize = 3;

/// パスフレーズ（表示・ログに出さない）。
#[derive(Clone, PartialEq, Eq)]
pub struct Passphrase(pub String);

impl std::fmt::Debug for Passphrase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Passphrase(..)")
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meta {
    created_at: String,
    created_ms: u64,
    kind: VoiceprintBackupKind,
    size: u64,
    sha256: String,
    profiles: usize,
}

/// 有効な世代。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceprintBackupInfo {
    pub id: String,
    pub created_at: String,
    pub created_ms: u64,
    pub kind: VoiceprintBackupKind,
    pub profiles: usize,
    sha256: String,
}

impl VoiceprintBackupInfo {
    pub fn view(&self) -> VoiceprintBackupView {
        VoiceprintBackupView {
            id: self.id.clone(),
            created_at: self.created_at.clone(),
            kind: self.kind,
            profiles: u32::try_from(self.profiles).unwrap_or(u32::MAX),
        }
    }
}

/// 戻す元。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RestoreSource {
    /// 一覧の世代。
    Backup(String),
    /// 別の PC から持ってきたパスフレーズのバックアップのファイル。
    File(PathBuf),
}

/// 置き場。
#[derive(Debug, Clone)]
pub struct VoiceprintBackups {
    dir: PathBuf,
}

fn extension(kind: VoiceprintBackupKind) -> &'static str {
    match kind {
        VoiceprintBackupKind::Device => "oed",
        VoiceprintBackupKind::Passphrase => "seaset",
    }
}

/// ファイルを一時ファイルから置き換えて書く。
fn write_atomically(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let mut temp = path.as_os_str().to_owned();
    temp.push(".tmp");
    let temp = PathBuf::from(temp);
    std::fs::write(&temp, bytes)?;
    std::fs::rename(&temp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temp);
    })
}

impl VoiceprintBackups {
    pub fn open(dir: &Path) -> Result<Self, String> {
        std::fs::create_dir_all(dir).map_err(|e| {
            format!(
                "声紋のバックアップの置き場を作れません（{}）: {e}",
                dir.display()
            )
        })?;
        Ok(Self {
            dir: dir.to_owned(),
        })
    }

    fn meta_path(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    fn body_path(&self, id: &str, kind: VoiceprintBackupKind) -> PathBuf {
        self.dir.join(format!("{id}.{}", extension(kind)))
    }

    /// 有効な世代（新しい順）。
    pub fn list(&self) -> Vec<VoiceprintBackupInfo> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        let mut found: Vec<VoiceprintBackupInfo> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().to_string_lossy().into_owned();
                let id = name.strip_suffix(".json")?;
                if !id.starts_with("vp-") {
                    return None;
                }
                let meta: Meta = serde_json::from_slice(&std::fs::read(entry.path()).ok()?).ok()?;
                if !self.body_path(id, meta.kind).is_file() {
                    return None;
                }
                Some(VoiceprintBackupInfo {
                    id: id.to_owned(),
                    created_at: meta.created_at,
                    created_ms: meta.created_ms,
                    kind: meta.kind,
                    profiles: meta.profiles,
                    sha256: meta.sha256,
                })
            })
            .collect();
        found.sort_by(|a, b| b.created_ms.cmp(&a.created_ms).then(b.id.cmp(&a.id)));
        found
    }

    fn new_id(&self) -> (String, u64) {
        let created_ms = now_ms();
        let mut id = format!("vp-{created_ms:013}");
        let mut n = 1;
        while self.meta_path(&id).exists() {
            id = format!("vp-{created_ms:013}-{n}");
            n += 1;
        }
        (id, created_ms)
    }

    /// 本体を書いた後に目録を書く（目録が無ければ世代として扱わない）。
    fn commit(
        &self,
        id: &str,
        created_ms: u64,
        kind: VoiceprintBackupKind,
        bytes: &[u8],
        profiles: usize,
    ) -> Result<VoiceprintBackupInfo, String> {
        let meta = Meta {
            created_at: vdoc::now_iso8601(),
            created_ms,
            kind,
            size: bytes.len() as u64,
            sha256: sha256_hex(bytes),
            profiles,
        };
        let json = serde_json::to_vec_pretty(&meta).map_err(|e| e.to_string())?;
        write_atomically(&self.meta_path(id), &json)
            .map_err(|e| format!("バックアップの目録を書けません: {e}"))?;
        self.prune(kind);
        Ok(VoiceprintBackupInfo {
            id: id.to_owned(),
            created_at: meta.created_at,
            created_ms,
            kind,
            profiles,
            sha256: meta.sha256,
        })
    }

    /// 端末用の世代を作る。ストアのファイルが無い、前の世代と同じなら作らない（`None`）。
    /// 暗号化されていないストアは写さない（平文の声紋を置き場に増やさない）。
    pub fn backup_store(
        &self,
        store_file: &Path,
        profiles: usize,
    ) -> Result<Option<VoiceprintBackupInfo>, String> {
        let bytes = match std::fs::read(store_file) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("声紋ストアを読めません: {e}")),
        };
        if !bytes.starts_with(SEALED_STORE) {
            return Err("声紋ストアが暗号化されていないため、バックアップを作りません。".into());
        }
        let sha = sha256_hex(&bytes);
        if self
            .list()
            .iter()
            .find(|b| b.kind == VoiceprintBackupKind::Device)
            .is_some_and(|newest| newest.sha256 == sha)
        {
            return Ok(None);
        }
        let (id, created_ms) = self.new_id();
        let body = self.body_path(&id, VoiceprintBackupKind::Device);
        write_atomically(&body, &bytes).map_err(|e| format!("バックアップを書けません: {e}"))?;
        self.commit(
            &id,
            created_ms,
            VoiceprintBackupKind::Device,
            &bytes,
            profiles,
        )
        .inspect_err(|_| {
            let _ = std::fs::remove_file(&body);
        })
        .map(Some)
    }

    /// パスフレーズ用の世代を作る。`export` が封印したファイルを書く。
    pub fn backup_with_passphrase(
        &self,
        profiles: usize,
        export: impl FnOnce(&Path) -> Result<(), String>,
    ) -> Result<VoiceprintBackupInfo, String> {
        let (id, created_ms) = self.new_id();
        let body = self.body_path(&id, VoiceprintBackupKind::Passphrase);
        let result = export(&body).and_then(|()| {
            let bytes = std::fs::read(&body)
                .map_err(|e| format!("書き出したバックアップを読めません: {e}"))?;
            if !bytes.starts_with(SEALED_FILE) {
                return Err("書き出したバックアップが封印されていません。".into());
            }
            self.commit(
                &id,
                created_ms,
                VoiceprintBackupKind::Passphrase,
                &bytes,
                profiles,
            )
        });
        if result.is_err() {
            let _ = std::fs::remove_file(&body);
        }
        result
    }

    /// 種類ごとに、上限を超えた古い世代を消す（新しい世代ができた後だけ呼ぶ）。
    fn prune(&self, kind: VoiceprintBackupKind) {
        for old in self
            .list()
            .iter()
            .filter(|b| b.kind == kind)
            .skip(VOICEPRINT_BACKUP_GENERATIONS)
        {
            let _ = std::fs::remove_file(self.meta_path(&old.id));
            let _ = std::fs::remove_file(self.body_path(&old.id, kind));
        }
    }

    /// 戻す元のファイルと種類（世代なら目録の SHA-256 を確かめる）。
    pub fn source(
        &self,
        source: &RestoreSource,
    ) -> Result<(PathBuf, VoiceprintBackupKind), String> {
        match source {
            RestoreSource::Backup(id) => {
                let info = self
                    .list()
                    .into_iter()
                    .find(|b| b.id == *id)
                    .ok_or_else(|| "そのバックアップはありません。".to_owned())?;
                let path = self.body_path(id, info.kind);
                let bytes =
                    std::fs::read(&path).map_err(|e| format!("バックアップを読めません: {e}"))?;
                if sha256_hex(&bytes) != info.sha256 {
                    return Err("バックアップが目録と一致しません（壊れています）。".into());
                }
                Ok((path, info.kind))
            }
            RestoreSource::File(path) => {
                let mut head = [0u8; 8];
                let ok = std::fs::File::open(path)
                    .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head))
                    .is_ok();
                if !ok || head != SEALED_FILE {
                    return Err(
                        "パスフレーズで作った声紋のバックアップのファイルではありません。".into(),
                    );
                }
                Ok((path.clone(), VoiceprintBackupKind::Passphrase))
            }
        }
    }

    /// 今のストアを退避する（戻せなかったときに元へ戻すため）。ストアが無ければ `None`。
    pub fn set_aside(&self, store_file: &Path) -> Result<Option<PathBuf>, String> {
        if !store_file.exists() {
            return Ok(None);
        }
        let aside = self
            .dir
            .join(format!("before-restore-{:013}.oed", now_ms()));
        std::fs::copy(store_file, &aside)
            .map_err(|e| format!("今の声紋ストアを退避できません: {e}"))?;
        self.trim_aside();
        Ok(Some(aside))
    }

    fn trim_aside(&self) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        let mut aside: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with("before-restore-"))
            })
            .collect();
        aside.sort();
        let excess = aside.len().saturating_sub(KEPT_ASIDE);
        for old in &aside[..excess] {
            let _ = std::fs::remove_file(old);
        }
    }
}

/// 端末用の世代でストアを置き換える（一時ファイルから）。
pub fn replace_store(store_file: &Path, backup: &Path) -> Result<(), String> {
    let bytes = std::fs::read(backup).map_err(|e| format!("バックアップを読めません: {e}"))?;
    if !bytes.starts_with(SEALED_STORE) {
        return Err("声紋ストアのバックアップではありません。".into());
    }
    write_atomically(store_file, &bytes).map_err(|e| format!("声紋ストアを書けません: {e}"))
}

/// 退避したストアを元へ戻す（ストアが無かったなら消す）。
pub fn put_back(store_file: &Path, aside: Option<&Path>) {
    match aside {
        Some(aside) => {
            if let Ok(bytes) = std::fs::read(aside) {
                let _ = write_atomically(store_file, &bytes);
            }
        }
        None => {
            let _ = std::fs::remove_file(store_file);
        }
    }
}
