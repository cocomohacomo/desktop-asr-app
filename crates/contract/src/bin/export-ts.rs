//! 契約の TypeScript 型を生成する。
//!
//! ```text
//! cargo run -p contract --bin export-ts [出力先]
//! ```
//!
//! 既定の出力先はリポジトリの `packages/contract-ts/src/generated`。生成物は手で編集しない。

use std::path::PathBuf;

fn main() {
    let out_dir = std::env::args_os().nth(1).map_or_else(
        || {
            PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../packages/contract-ts/src/generated")
        },
        PathBuf::from,
    );
    let count = contract::export_typescript(&out_dir).expect("TypeScript の型を出力できません");
    println!("{count} 型を {} へ出力しました", out_dir.display());
}
