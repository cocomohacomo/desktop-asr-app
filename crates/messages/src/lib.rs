//! 本体（Rust）が作って画面に出る文言。文は `locales/ja/core.json` だけに書き、コードからは
//! `tr!("区分.名前")` で引く。`{名前}` の所には `tr!("区分.名前", 名前 = 値)` の値が入る。
//! 画面（TypeScript）の文言は `locales/ja/ui.json`。開発者だけが見るログと `expect` の文は対象外。

use std::collections::HashMap;
use std::fmt::{Display, Write as _};
use std::sync::LazyLock;

type Table = HashMap<String, HashMap<String, String>>;

static MESSAGES: LazyLock<Table> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../../../locales/ja/core.json"))
        .expect("locales/ja/core.json の形が正しい")
});

/// 文言を引く。無い名前なら名前をそのまま返す（`tests/keys.rs` が無い名前を見つける）。
pub fn text(key: &'static str) -> &'static str {
    key.split_once('.')
        .and_then(|(area, name)| MESSAGES.get(area)?.get(name))
        .map_or(key, String::as_str)
}

/// `{名前}` を値に置き換える。渡していない名前はそのまま残す。
pub fn fill(key: &'static str, params: &[(&str, &dyn Display)]) -> String {
    let mut rest = text(key);
    let mut out = String::with_capacity(rest.len() + 16);
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        rest = &rest[open..];
        let Some(close) = rest.find('}') else { break };
        match params.iter().find(|(name, _)| *name == &rest[1..close]) {
            Some((_, value)) => {
                let _ = write!(out, "{value}");
            }
            None => out.push_str(&rest[..=close]),
        }
        rest = &rest[close + 1..];
    }
    out.push_str(rest);
    out
}

/// 文言を引く。値が無ければ `&'static str`、あれば `String`。
#[macro_export]
macro_rules! tr {
    ($key:literal) => {
        $crate::text($key)
    };
    ($key:literal, $($name:ident = $value:expr),+ $(,)?) => {
        $crate::fill($key, &[$((stringify!($name), &$value as &dyn ::std::fmt::Display)),+])
    };
}
