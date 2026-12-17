//! 共通の値型。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 原本音声上の整数サンプル位置（時間の正本）。秒はUIで表示用に導出する。
///
/// TypeScript では `number`。コアは 2^53 未満であることを保証する（48kHz で約5,900年分）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
pub struct SamplePos(
    #[ts(type = "number")]
    #[serde(with = "crate::wire::js_safe")]
    pub u64,
);

impl SamplePos {
    /// JavaScript の `number` で誤差なく表せる最大値。
    pub const MAX_SAFE: u64 = crate::wire::MAX_SAFE_INTEGER;
}

/// 16文字の英小文字・数字のID（Chunk・Segment・話者・Job）。
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, TS)]
pub struct Id16(pub String);

impl From<&str> for Id16 {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

/// 進捗（R1: 実測できない進捗率を出さない）。割合はコアが `determinate` を送ったときだけ表示する。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Progress {
    None,
    Indeterminate,
    Determinate {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        done: u64,
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        total: u64,
    },
}
