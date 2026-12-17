#!/bin/bash
# 外部送信が無いことの検査（基本仕様 16.19 等「ローカル処理し外部送信しない・テレメトリなし」、リリース判定 6）。
# 1. アプリ本体が HTTP クライアント・テレメトリのクレートに依存していない
# 2. ウェブビューの権限がアプリ独自のコマンドだけ（http・shell・opener 等のプラグインなし）
# 3. CSP の接続先が IPC だけ
# 4. UI のコード（試験・Mock 以外）がネットワーク API を使っていない
set -uo pipefail
cd "$(dirname "$0")/.."
fail=0
bad() { echo "NG: $*"; fail=1; }

if ! deps=$(cargo tree -p desktop-asr -e normal --prefix none 2>/dev/null | awk '{print $1}' | sort -u); then
  bad "依存グラフを取得できない（cargo tree -p desktop-asr）"
  deps=""
fi
for c in reqwest ureq hyper isahc curl attohttpc surf sentry opentelemetry tauri-plugin-http tauri-plugin-updater; do
  grep -qx "$c" <<<"$deps" && bad "依存に $c がある"
done

perms=$(grep -ho '"[a-z-]*:[a-z-]*"' apps/desktop/src-tauri/capabilities/*.json | tr -d '"' | sort -u)
[ "$perms" = "core:default" ] || bad "ウェブビューの権限: $perms"

csp=$(grep -o '"csp": *"[^"]*"' apps/desktop/src-tauri/tauri.conf.json)
connect=$(grep -o "connect-src [^;\"]*" <<<"$csp")
[ "$connect" = "connect-src ipc: http://ipc.localhost" ] || bad "CSP の接続先: $connect"

hits=$(grep -rnE "\bfetch\(|XMLHttpRequest|new WebSocket|EventSource|sendBeacon|https?://" apps/desktop/src \
  --include=*.ts --include=*.tsx | grep -vE "/mock/|\.test\.|localhost|w3\.org|schemas\.openxmlformats\.org" || true)
[ -z "$hits" ] || bad "UI のネットワーク API:\n$hits"

[ $fail = 0 ] && echo "OK: 外部送信の経路は見つからない"
exit $fail
