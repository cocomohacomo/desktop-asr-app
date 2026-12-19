#!/bin/bash
# インストール不要の Windows 版（ZIP）を作る。展開して desktop-asr.exe を起動するだけで使える。
#   tools/package/pack-portable-windows.sh [実行ファイルのフォルダ] [ASR 一式] [出力先]
# 既定: target/x86_64-pc-windows-gnu/release（Linux からのクロス）、apps/desktop/src-tauri/asr
# （tools/package/stage-asr-windows.sh が集めたもの）、target/portable。
# 実行ファイルは先に作る:
#   pnpm --filter desktop build
#   cargo build --release --target x86_64-pc-windows-gnu -p desktop-asr --features tauri/custom-protocol
# Windows の上では同じことを tools/package/pack-portable.ps1 で行う。
set -euo pipefail
ROOT=$(cd "$(dirname "$0")/../.." && pwd)
BIN=${1:-$ROOT/target/x86_64-pc-windows-gnu/release}
ASR=${2:-$ROOT/apps/desktop/src-tauri/asr}
OUT=${3:-$ROOT/target/portable}
VERSION=$(sed -n 's/^  "version": "\(.*\)",/\1/p' "$ROOT/apps/desktop/src-tauri/tauri.conf.json")
NAME="desktop-asr-${VERSION}-windows-x64-portable"

for f in desktop-asr.exe WebView2Loader.dll; do
  [ -f "$BIN/$f" ] || { echo "$BIN/$f がありません（先に Windows 向けに作ってください）" >&2; exit 1; }
done
[ -f "$ASR/sherpa_embed_asr.dll" ] || { echo "$ASR/sherpa_embed_asr.dll がありません（stage-asr-windows.sh で集めてください）" >&2; exit 1; }

# ZIP は配る成果物なので、ここでも必須の同梱物を確かめる（一覧の正本は asr-files.txt, S4-001）。
node "$(dirname "$0")/check-asr-bundle.mjs" "$ASR" || { echo 'ASR の同梱物が足りません。stage-asr-windows.sh を実行し直してください' >&2; exit 1; }

STAGE="$OUT/$NAME"
rm -rf "$STAGE" "$OUT/$NAME.zip"; mkdir -p "$STAGE/data"
cp "$BIN/desktop-asr.exe" "$BIN/WebView2Loader.dll" "$STAGE/"
cp -r "$ASR" "$STAGE/asr"
# アプリと依存のライセンス（W3-3）。ASR 一式のものは asr/licenses。
mkdir -p "$STAGE/licenses"
cp "$ROOT/apps/desktop/src-tauri/licenses/"* "$STAGE/licenses/"
cp "$ROOT/LICENSE" "$STAGE/licenses/desktop-asr.LICENSE.txt"
# data フォルダがあると持ち運び版として動く（設定・バックアップ・ログ・WebView のデータをここに置く）。
cp "$ROOT/tools/package/portable-README.txt" "$STAGE/はじめにお読みください.txt"
printf 'このフォルダにアプリのデータ（設定・バックアップ・ログ）が入ります。消すと初期状態に戻ります。\r\n' > "$STAGE/data/README.txt"
# 改行は Windows の形に。
sed -i 's/\r\?$/\r/' "$STAGE/はじめにお読みください.txt"
(cd "$OUT" && zip -qr -9 "$NAME.zip" "$NAME")
du -sh "$STAGE" "$OUT/$NAME.zip"
