//! ストレージの失敗の分類（P1-05）。
//!
//! 入出力の失敗を、利用者が対処を選べる種類に分ける。文言にはファイルの中身（本文）を入れず、
//! OS の説明だけを添える。

use messages::tr;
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

    /// 同じ操作をすぐやり直せば通りうる一時的な失敗か（分類とは別に決める）。
    /// 割り込み・ブロック・使用中（Windows の共有違反は検疫ソフト等で一瞬起きる）だけ。
    /// 空き不足・権限・見つからないはやり直しても変わらないので含めない。
    pub fn is_transient(error: &io::Error) -> bool {
        matches!(
            error.kind(),
            io::ErrorKind::Interrupted | io::ErrorKind::WouldBlock
        ) || Self::of(error) == Self::Busy
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Full => tr!("vdocStorageError.str"),
            Self::Denied => tr!("vdocStorageError.str2"),
            Self::Busy => tr!("vdocStorageError.str3"),
            Self::Missing => tr!("vdocStorageError.str4"),
            Self::Other => tr!("vdocStorageError.str5"),
        }
    }
}

/// 一時的な失敗だけを、間隔を広げながら最大 `RETRY_DELAYS_MS.len()` 回やり直す。
/// 最後の失敗はそのまま返す（呼び出し側が分類して利用者へ伝え、復旧の記録を保つ）。
pub fn retry_transient<T>(mut op: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    let mut delays = RETRY_DELAYS_MS.iter();
    loop {
        match op() {
            Err(error) if StorageProblem::is_transient(&error) => match delays.next() {
                Some(ms) => std::thread::sleep(std::time::Duration::from_millis(*ms)),
                None => return Err(error),
            },
            other => return other,
        }
    }
}

/// やり直しの間隔（合計 210 ms）。
pub const RETRY_DELAYS_MS: [u64; 3] = [10, 40, 160];

/// 1 つのファイルを 4 GB までしか置けない保存先（FAT32 の USB メモリなど）で書けなくなったときの案内。
///
/// Windows はこのときも「空き容量が足りません」(112) を返すので、書けた大きさで見分ける。
/// `written` は失敗したファイルに書けていた大きさ。
pub fn single_file_limit(written: u64) -> Option<&'static str> {
    const LIMIT: u64 = 1 << 32;
    // 書き込みはまとめて行うので、限界の少し手前で止まる。
    (LIMIT - (2 << 20)..LIMIT)
        .contains(&written)
        .then_some(tr!("vdocStorageError.limit"))
}

/// 分類した説明（種類の文言と OS の説明）。
pub fn describe(error: &io::Error) -> String {
    format!("{}（{error}）", StorageProblem::of(error).label())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retries_only_transient_failures_a_bounded_number_of_times() {
        let mut calls = 0;
        let result = retry_transient(|| {
            calls += 1;
            if calls < 3 {
                Err(io::Error::from(io::ErrorKind::Interrupted))
            } else {
                Ok(calls)
            }
        });
        assert_eq!(result.unwrap(), 3);
        let mut calls = 0;
        let full = retry_transient::<()>(|| {
            calls += 1;
            Err(io::Error::from(io::ErrorKind::StorageFull))
        });
        assert_eq!(
            (calls, StorageProblem::of(&full.unwrap_err())),
            (1, StorageProblem::Full)
        );
        let mut calls = 0;
        let busy = retry_transient::<()>(|| {
            calls += 1;
            Err(io::Error::from(io::ErrorKind::ResourceBusy))
        });
        assert!(busy.is_err());
        assert_eq!(calls, RETRY_DELAYS_MS.len() + 1);
    }

    #[test]
    fn only_a_file_cut_just_below_4gb_is_the_single_file_limit() {
        for (written, limited) in [
            (0, false),
            ((1 << 32) - (3 << 20), false),
            ((1 << 32) - (1 << 20), true),
            ((1 << 32) - 1, true),
            (1 << 32, false),
        ] {
            assert_eq!(single_file_limit(written).is_some(), limited, "{written}");
        }
    }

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
