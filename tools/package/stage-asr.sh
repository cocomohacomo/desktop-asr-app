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

rm -rf "$OUT"; mkdir -p "$OUT"; OUT=$(realpath "$OUT")

# ライブラリと、それが使う ONNX Runtime・sherpa-onnx（runpath を $ORIGIN にして隣から読む）。
cp -L "$LIB" "$OUT/libsherpa_embed_asr.so"
ldd "$LIB" | awk '/onnx/ {print $3}' | while read -r dep; do cp -L "$dep" "$OUT/"; done
if command -v patchelf >/dev/null; then
  for so in "$OUT"/*.so; do patchelf --set-rpath '$ORIGIN' "$so"; done
else
  echo "警告: patchelf が無いため runpath を直していません。" >&2
fi

# 必須のモデル（空のフォルダで検査して一覧を得る。a|b はあるほう）。
EMPTY=$(mktemp -d)
{ "$CHECK" "$EMPTY" || true; } | sed -n '/^missing/,$p' | tail -n +2 | while read -r entry; do
  for alt in ${entry//|/ }; do
    if [ -e "$ROOT/$alt" ]; then mkdir -p "$OUT/$(dirname "$alt")"; cp -L "$ROOT/$alt" "$OUT/$alt"; break; fi
  done
done
rmdir "$EMPTY"
# 任意（あれば）: 正文化・話者の分割モデル・英語モデル・設定。
for opt in models/seibunka models/campplus_split models/3dspeaker_speech_campplus_sv_zh-cn_16k-common.onnx \
  models/sherpa-onnx-zipformer-en-2023-06-26 configs; do
  if [ -d "$ROOT/$opt" ]; then mkdir -p "$OUT/$opt"; cp -rL "$ROOT/$opt/." "$OUT/$opt/"
  elif [ -f "$ROOT/$opt" ]; then mkdir -p "$OUT/$(dirname "$opt")"; cp -L "$ROOT/$opt" "$OUT/$opt"; fi
done

"$CHECK" "$OUT"
du -sh "$OUT"
