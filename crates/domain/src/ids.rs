//! ID（基本仕様6.2）と世代。
//!
//! Chunk ID・Segment ID は固定桁16文字の英数字小文字（a-z, 0-9）。連番・内容ハッシュは使わない。
//! 話者ID・Job IDも同じ形式を採用する（ADR-0002 §1.2）。

use std::fmt;

use rand::Rng;

pub const ID_LENGTH: usize = 16;
pub const ID_ALPHABET: &[u8; 36] = b"abcdefghijklmnopqrstuvwxyz0123456789";

/// 16文字の英数字小文字ID。コピー可能な固定長値。
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id16([u8; ID_LENGTH]);

impl Id16 {
    /// 文字列を検証してIDにする。形式が違えば `None`。
    pub fn parse(value: &str) -> Option<Self> {
        let bytes: [u8; ID_LENGTH] = value.as_bytes().try_into().ok()?;
        bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
            .then_some(Self(bytes))
    }

    pub fn is_valid(value: &str) -> bool {
        Self::parse(value).is_some()
    }

    pub fn as_str(&self) -> &str {
        // 生成時に ASCII のみであることを検証済み。
        std::str::from_utf8(&self.0).expect("Id16 は ASCII のみ")
    }
}

impl fmt::Display for Id16 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl fmt::Debug for Id16 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

macro_rules! typed_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub Id16);

        impl $name {
            /// 文字列を検証してIDにする。形式が違えば `None`。
            pub fn parse(value: &str) -> Option<Self> {
                Id16::parse(value).map(Self)
            }

            pub fn as_str(&self) -> &str {
                self.0.as_str()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                fmt::Display::fmt(&self.0, f)
            }
        }

        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, "{}({})", stringify!($name), self.0)
            }
        }
    };
}

typed_id!(
    /// Chunk ID（音声区間の識別子）。
    ChunkId
);
typed_id!(
    /// Segment ID（本文・発話単位の識別子）。
    SegmentId
);
typed_id!(
    /// アプリ側話者ID。ASRエンジンの識別特徴IDとは独立して管理する（6.3）。
    SpeakerId
);
typed_id!(
    /// 非同期処理（ASR・再認識・バッチ等）のJob ID。
    JobId
);

/// Jobの世代。キャンセル・再開のたびに進め、古い世代のイベントを破棄する判定に使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub struct Generation(pub u64);

impl Generation {
    pub const INITIAL: Self = Self(0);

    #[must_use]
    pub fn next(self) -> Self {
        Self(self.0.checked_add(1).expect("世代が上限に達しました"))
    }
}

/// IDの供給源。テストでは決定的な実装に差し替える。
pub trait IdSource {
    /// 新しいIDを返す。`is_taken` が true を返したIDは使わず再生成する（6.2）。
    fn new_id(&mut self, is_taken: &dyn Fn(Id16) -> bool) -> Id16;
}

/// 暗号論的乱数（OSの乱数で初期化される `ThreadRng`）による16文字IDの生成器。
#[derive(Debug, Default, Clone, Copy)]
pub struct RandomIdSource;

impl RandomIdSource {
    /// 36^16 の空間で衝突が続くことは事実上ないため、これを超えたら異常として扱う。
    const MAX_ATTEMPTS: usize = 64;
}

impl IdSource for RandomIdSource {
    fn new_id(&mut self, is_taken: &dyn Fn(Id16) -> bool) -> Id16 {
        let mut rng = rand::rng();
        for _ in 0..Self::MAX_ATTEMPTS {
            let mut bytes = [0u8; ID_LENGTH];
            for b in &mut bytes {
                *b = ID_ALPHABET[rng.random_range(0..ID_ALPHABET.len())];
            }
            let candidate = Id16(bytes);
            if !is_taken(candidate) {
                return candidate;
            }
        }
        panic!("一意なIDを生成できませんでした。乱数源または重複判定を確認してください。");
    }
}
