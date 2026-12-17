#!/usr/bin/env bash
# アプリの版が 3 か所（package.json・tauri.conf.json・src-tauri/Cargo.toml）で揃っているか。
# 引数にタグ（v1.2.3）を渡すと、それとも一致するかを見る（リリース CI）。
set -euo pipefail
cd "$(dirname "$0")/.."
pkg=$(node -p 'require("./apps/desktop/package.json").version')
conf=$(node -p 'require("./apps/desktop/src-tauri/tauri.conf.json").version')
cargo=$(sed -n 's/^version *= *"\(.*\)"/\1/p' apps/desktop/src-tauri/Cargo.toml | head -n1)
echo "package.json=$pkg tauri.conf.json=$conf Cargo.toml=$cargo"
if [[ "$pkg" != "$conf" || "$pkg" != "$cargo" ]]; then
  echo "版が揃っていません" >&2
  exit 1
fi
if [[ $# -gt 0 && "${1#v}" != "$pkg" ]]; then
  echo "タグ $1 とアプリの版 $pkg が違います" >&2
  exit 1
fi
