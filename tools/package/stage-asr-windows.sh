#!/bin/bash
# Windows 配布用に ASR 一式を apps/desktop/src-tauri/asr/ へ集める（Linux からのクロス）。
#   tools/package/stage-asr-windows.sh <sherpa-embed-asr の Windows 配布フォルダ> [出力先]
# 配布フォルダは sherpa-embed-asr の scripts/pack_distro_windows_cross.sh（Linux）か
# scripts/windows/pack_distro.ps1（Windows）が作る、bin\ と models\ を持つフォルダ。
# Windows の上では同じことを tools/package/stage-asr.ps1 で行う。
set -euo pipefail
DIST=$(realpath "${1:?sherpa-embed-asr の Windows 配布フォルダを指定してください}")
OUT=${2:-$(dirname "$0")/../../apps/desktop/src-tauri/asr}
[ -f "$DIST/bin/sherpa_embed_asr.dll" ] || { echo "$DIST/bin/sherpa_embed_asr.dll がありません" >&2; exit 1; }

rm -rf "$OUT"; mkdir -p "$OUT"; OUT=$(realpath "$OUT")
# ライブラリと依存する DLL を同じフォルダへ（アプリはこのフォルダの DLL を先に探す）。
for dll in "$DIST"/bin/*.dll; do cp "$dll" "$OUT/"; done
for dir in models configs licenses; do
  [ -d "$DIST/$dir" ] && cp -r "$DIST/$dir" "$OUT/"
done
[ -f "$DIST/LICENSE" ] && cp "$DIST/LICENSE" "$OUT/licenses/sherpa-embed-asr.LICENSE.txt"
# 試験・計測用の設定は要らない。
ls "$OUT"
du -sh "$OUT"
