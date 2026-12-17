//! 契約の整数を JavaScript の `number` で誤差なく渡す（TYPE-002）。
//!
//! 契約の `u64` はすべて TypeScript では `number`。2^53 以上は丸められて別の値になるので、
//! 黙って丸めずに、送るとき（serialize）も受けるとき（deserialize）も誤りにする。
//! 実際の値（版の番号・サンプル位置・バイト数・件数）は 2^53 に届かない
//! （48 kHz のサンプル位置で約 5,900 年、版は 1 秒に 1,000 回進めても 28 万年）。
//! 届いたら契約の不具合として表に出す（文字列で送る形に変えるのは契約の版を上げてから）。

use serde::de::Error as _;
use serde::ser::Error as _;
use serde::{Deserialize, Deserializer, Serializer};

/// JavaScript の `number` で誤差なく表せる最大の整数（`Number.MAX_SAFE_INTEGER`）。
pub const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

fn too_large(value: u64) -> String {
    format!("{value} は JavaScript の number で正確に表せません（上限 {MAX_SAFE_INTEGER}）")
}

/// `#[serde(with = "crate::wire::js_safe")]` 用。
pub mod js_safe {
    use super::*;

    pub fn serialize<S: Serializer>(value: &u64, serializer: S) -> Result<S::Ok, S::Error> {
        if *value > MAX_SAFE_INTEGER {
            return Err(S::Error::custom(too_large(*value)));
        }
        serializer.serialize_u64(*value)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<u64, D::Error> {
        let value = u64::deserialize(deserializer)?;
        if value > MAX_SAFE_INTEGER {
            return Err(D::Error::custom(too_large(value)));
        }
        Ok(value)
    }
}

/// `Option<u64>` 用（`null` は `None`）。
pub mod js_safe_opt {
    use super::*;

    #[allow(clippy::ref_option)]
    pub fn serialize<S: Serializer>(value: &Option<u64>, serializer: S) -> Result<S::Ok, S::Error> {
        match value {
            Some(value) => js_safe::serialize(value, serializer),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<u64>, D::Error> {
        match Option::<u64>::deserialize(deserializer)? {
            Some(value) if value > MAX_SAFE_INTEGER => Err(D::Error::custom(too_large(value))),
            other => Ok(other),
        }
    }
}
