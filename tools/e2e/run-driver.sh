#!/bin/bash
# 仮想ディスプレイで tauri-driver を起動する（Linux）。ASR は SHERPA_EMBED_ASR_LIB / _ROOT を渡す。
export XDG_DATA_HOME="${E2E_WORK:-/tmp/desktop-asr-e2e}/data"
# ファイルの選択は OS のダイアログでなく入力欄で（WebDriver で操作できるように）。
export DESKTOP_ASR_PATH_PROMPT=1
export WEBKIT_DISABLE_COMPOSITING_MODE=1
exec xvfb-run -a -s "-screen 0 1440x900x24" tauri-driver --port 4444
