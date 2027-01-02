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

# 出力先は作り直す。入力やこのリポジトリを含むフォルダーを指定していたら、消す前に止める。
for input in "$DIST" "$(realpath "$(dirname "$0")/../..")"; do
  case "$input/" in "$(realpath -m "$OUT")"/*) echo "出力先 $OUT は $input を含むため使えません" >&2; exit 1 ;; esac
done
rm -rf "$OUT"; mkdir -p "$OUT"; OUT=$(realpath "$OUT")
# ライブラリと依存する DLL を同じフォルダへ（アプリはこのフォルダの DLL を先に探す）。
for dll in "$DIST"/bin/*.dll; do cp "$dll" "$OUT/"; done
# アプリが使うモデルだけ（配布フォルダの bench 版にある LLM・評価用のモデルなどは入れない）。
# 一覧は tools/package/asr-files.txt（3 つのスクリプトで共通）。
while read -r line; do
  [ -z "$line" ] || [ "${line#\#}" != "$line" ] && continue
  [ "${line#=}" != "$line" ] && continue  # 確認だけの行（写さない）
  line=${line#!}
  for entry in ${line//|/ }; do
    if [ -d "$DIST/$entry" ]; then mkdir -p "$OUT/$entry"; cp -r "$DIST/$entry/." "$OUT/$entry/"; break
    elif [ -f "$DIST/$entry" ]; then mkdir -p "$OUT/$(dirname "$entry")"; cp "$DIST/$entry" "$OUT/$entry"; break; fi
  done
done < "$(dirname "$0")/asr-files.txt"
mkdir -p "$OUT/configs"
for f in "$DIST"/configs/*.bin "$DIST"/configs/*.tsv; do [ -f "$f" ] && cp "$f" "$OUT/configs/"; done
[ -d "$DIST/licenses" ] && cp -r "$DIST/licenses" "$OUT/"
[ -f "$DIST/LICENSE" ] && mkdir -p "$OUT/licenses" && cp "$DIST/LICENSE" "$OUT/licenses/sherpa-embed-asr.LICENSE.txt"
# 英語モデルを同梱したなら、そのライセンス表記（NOTICE と Apache-2.0 の本文）も。
if [ -f "$OUT/models/sherpa-onnx-zipformer-en-2023-06-26/encoder-epoch-99-avg-1.int8.onnx" ]; then
  mkdir -p "$OUT/licenses"
  cp "$(dirname "$0")/asr-notices/sherpa-onnx-zipformer-en-2023-06-26.NOTICE.txt" "$OUT/licenses/"
  [ -f "$OUT/licenses/Apache-2.0.txt" ] || cp "$(dirname "$0")/license-texts/Apache-2.0.txt" "$OUT/licenses/"
fi
ls "$OUT"
du -sh "$OUT"
