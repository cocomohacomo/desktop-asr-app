#!/bin/bash
# 配布用に ASR ライブラリ一式とモデルを apps/desktop/src-tauri/asr/ へ集める（Linux）。
#   tools/package/stage-asr.sh <sherpa-embed-asr のルート> [ライブラリ] [出力先]
# 集めたものは `pnpm --filter desktop tauri build --config src-tauri/tauri.asr.conf.json` で同梱される。
# アプリは環境変数が無ければ、同梱の asr/ を使う（apps/desktop/src-tauri/src/lib.rs）。
set -euo pipefail
ROOT=$(realpath "${1:?sherpa-embed-asr のルートを指定してください}")
LIB=$(realpath "${2:-$ROOT/build/libsherpa_embed_asr.so}")
OUT=${3:-$(dirname "$0")/../../apps/desktop/src-tauri/asr}
CHECK=$(dirname "$LIB")/asr_bundle_check

# 出力先は作り直す。入力やこのリポジトリを含むフォルダーを指定していたら、消す前に止める。
for input in "$ROOT" "$LIB" "$(realpath "$(dirname "$0")/../..")"; do
  case "$input/" in "$(realpath -m "$OUT")"/*) echo "出力先 $OUT は $input を含むため使えません" >&2; exit 1 ;; esac
done
rm -rf "$OUT"; mkdir -p "$OUT"; OUT=$(realpath "$OUT")

# ライブラリと、それが使う ONNX Runtime・sherpa-onnx（runpath を $ORIGIN にして隣から読む）。
cp -L "$LIB" "$OUT/libsherpa_embed_asr.so"
ldd "$LIB" | awk '/onnx/ {print $3}' | while read -r dep; do cp -L "$dep" "$OUT/"; done
if command -v patchelf >/dev/null; then
  for so in "$OUT"/*.so; do patchelf --set-rpath '$ORIGIN' "$so"; done
else
  echo "警告: patchelf が無いため runpath を直していません。" >&2
fi

# アプリが使うモデルだけ（一覧は tools/package/asr-files.txt。Windows のスクリプトと共通。a|b は先にあるほう）。
while read -r line; do
  [ -z "$line" ] || [ "${line#\#}" != "$line" ] && continue
  [ "${line#=}" != "$line" ] && continue  # 確認だけの行（写さない）
  line=${line#!}
  for entry in ${line//|/ }; do
    if [ -d "$ROOT/$entry" ]; then mkdir -p "$OUT/$entry"; cp -rL "$ROOT/$entry/." "$OUT/$entry/"; break
    elif [ -f "$ROOT/$entry" ]; then mkdir -p "$OUT/$(dirname "$entry")"; cp -L "$ROOT/$entry" "$OUT/$entry"; break; fi
  done
done < "$(dirname "$0")/asr-files.txt"
mkdir -p "$OUT/configs"
for f in "$ROOT"/configs/*.bin "$ROOT"/configs/*.tsv; do [ -f "$f" ] && cp -L "$f" "$OUT/configs/"; done
[ -d "$ROOT/licenses" ] && cp -rL "$ROOT/licenses" "$OUT/"

# 英語モデルを同梱したなら、そのライセンス表記（NOTICE と Apache-2.0 の本文）も。
if [ -f "$OUT/models/sherpa-onnx-zipformer-en-2023-06-26/encoder-epoch-99-avg-1.int8.onnx" ]; then
  mkdir -p "$OUT/licenses"
  cp "$(dirname "$0")/asr-notices/sherpa-onnx-zipformer-en-2023-06-26.NOTICE.txt" "$OUT/licenses/"
  [ -f "$OUT/licenses/Apache-2.0.txt" ] || cp "$(dirname "$0")/license-texts/Apache-2.0.txt" "$OUT/licenses/"
fi
"$CHECK" "$OUT"
du -sh "$OUT"
