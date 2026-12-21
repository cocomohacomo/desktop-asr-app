//! ストレージの失敗の分類（P1-05）。
//!
//! 入出力の失敗を、利用者が対処を選べる種類に分ける。文言にはファイルの中身（本文）を入れず、
//! OS の説明だけを添える。

use std::io;

/// 失敗の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StorageProblem {
    /// 空き容量・割り当てが足りない。
    Full,
    /// 権限が無い・読み取り専用。
    Denied,
    /// 他のプログラムが使用中・一時的に使えない。
    Busy,
    /// 見つからない（取り外された・消された）。
    Missing,
    /// それ以外。
    Other,
}

impl StorageProblem {
    pub fn of(error: &io::Error) -> Self {
        use io::ErrorKind as K;
        match error.kind() {
            K::StorageFull | K::QuotaExceeded => return Self::Full,
            K::PermissionDenied | K::ReadOnlyFilesystem => return Self::Denied,
            K::ResourceBusy | K::WouldBlock | K::TimedOut => return Self::Busy,
            K::NotFound => return Self::Missing,
            _ => {}
        }
        // 種類に出てこない OS の番号（Windows: 112 空き不足・32/33 共有違反、Unix: 28 ENOSPC）。
        match (cfg!(windows), error.raw_os_error()) {
            (true, Some(112 | 39)) | (false, Some(28)) => Self::Full,
            (true, Some(32 | 33)) => Self::Busy,
            _ => Self::Other,
        }
    }

    /// 同じ操作をそのままやり直してよい一時的な失敗か（分類とは別に決める）。
    pub fn is_transient(error: &io::Error) -> bool {
        matches!(
            error.kind(),
            io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Full => "空き容量が足りません",
            Self::Denied => "書き込みの権限がありません",
            Self::Busy => "他のプログラムが使用中です",
            Self::Missing => "保存先が見つかりません",
            Self::Other => "読み書きに失敗しました",
        }
    }
}

/// 分類した説明（種類の文言と OS の説明）。
pub fn describe(error: &io::Error) -> String {
    format!("{}（{error}）", StorageProblem::of(error).label())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_common_storage_failures() {
        let of = |kind| StorageProblem::of(&io::Error::from(kind));
        assert_eq!(of(io::ErrorKind::StorageFull), StorageProblem::Full);
        assert_eq!(of(io::ErrorKind::PermissionDenied), StorageProblem::Denied);
        assert_eq!(
            of(io::ErrorKind::ReadOnlyFilesystem),
            StorageProblem::Denied
        );
        assert_eq!(of(io::ErrorKind::ResourceBusy), StorageProblem::Busy);
        assert_eq!(of(io::ErrorKind::Interrupted), StorageProblem::Other);
        assert!(StorageProblem::is_transient(&io::Error::from(
            io::ErrorKind::Interrupted
        )));
        let e = crate::VdocError::io("保存", &io::Error::from(io::ErrorKind::PermissionDenied));
        assert_eq!(e.storage, Some(StorageProblem::Denied));
        assert_eq!(of(io::ErrorKind::NotFound), StorageProblem::Missing);
        let os = if cfg!(windows) { 112 } else { 28 };
        assert_eq!(
            StorageProblem::of(&io::Error::from_raw_os_error(os)),
            StorageProblem::Full
        );
        let text = describe(&io::Error::from(io::ErrorKind::PermissionDenied));
        assert!(text.starts_with("書き込みの権限がありません"), "{text}");
    }
}
