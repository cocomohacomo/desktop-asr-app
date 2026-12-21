//! .vdoc の読み書きの失敗。

use std::fmt;

/// 失敗の分類（画面の案内を分けるため）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VdocErrorKind {
    /// ファイルの読み書きそのものの失敗（権限・容量・切断など）。
    Io,
    /// .vdoc ではない（ZIP でない、Manifest が無い、形式名が違う）。
    NotVdoc,
    /// 安全に扱えない（Zip Slip、重複、暗号化、件数・サイズ・圧縮率の上限超過など）。
    Unsafe,
    /// 壊れている（CRC・SHA-256・サイズの不一致、必須エントリの欠落）。
    Corrupt,
    /// 未対応の版（新しい Major）。
    UnsupportedVersion,
    /// JSON の形が仕様と違う。
    Schema,
    /// ID の重複・参照切れ・時間範囲の矛盾。
    Reference,
    /// 保存先が開いた後に外部で変更・削除された（自動で上書きしない, 16.34.14）。
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VdocError {
    pub kind: VdocErrorKind,
    pub message: String,
}

impl VdocError {
    pub fn new(kind: VdocErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    pub(crate) fn io(context: &str, error: &std::io::Error) -> Self {
        Self::new(
            VdocErrorKind::Io,
            format!("{context}: {}", crate::storage_error::describe(error)),
        )
    }
}

impl fmt::Display for VdocError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for VdocError {}

pub type VdocResult<T> = Result<T, VdocError>;

pub(crate) fn fail<T>(kind: VdocErrorKind, message: impl Into<String>) -> VdocResult<T> {
    Err(VdocError::new(kind, message))
}
