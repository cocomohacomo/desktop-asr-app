# 配布（P9, リリース判定 6）

## ASR の同梱

アプリは環境変数（`SHERPA_EMBED_ASR_LIB`・`SHERPA_EMBED_ASR_ROOT`）が無ければ、次の順に同梱の `asr/` を探す
（`apps/desktop/src-tauri/src/lib.rs` の `asr_location`）。

1. 実行ファイルの隣の `asr/`（持ち運び用）
2. インストール先のリソースの `asr/`（Linux の .deb なら `/usr/lib/Desktop ASR/asr/`）

`asr/` の中身は `tools/package/stage-asr.sh <sherpa-embed-asr のルート>` で集める（Linux）。

- `libsherpa_embed_asr.so` と、それが使う ONNX Runtime・sherpa-onnx の共有ライブラリ（runpath を `$ORIGIN` に直す。`patchelf` が要る）
- 必須のモデル（ライブラリの `asr_bundle_check` が求めるもの）と、あれば正文化・話者の分割モデル・話者埋め込み・英語モデル・設定
- 最後に `asr_bundle_check` で揃っていることを確かめる

```bash
tools/package/stage-asr.sh /path/to/sherpa-embed-asr
pnpm --filter desktop tauri build --config src-tauri/tauri.asr.conf.json --bundles deb
```

## 確認したこと（2026-12-07, Linux）

- ONNX Runtime 1.28.2（sherpa-onnx v1.13.8 同梱）。1.23 では話者埋め込み（trunk）が無効になる（ライブラリは 1.24 以降が要る）。
- 同梱した ASR 一式は 274 MB、.deb は 213 MB。
- .deb を入れ、環境変数なしで起動して ASR の警告なし。取り込み → 文字起こし → 編集 → 保存 → 開き直しが通る（`tools/e2e/smoke.mjs`）。
- Tauri の Rust 側（2.13.0）と npm 側（`@tauri-apps/api` 2.13）の版をそろえた（違うと `tauri build` が止まる）。

## 外部送信がないこと

`tools/check-no-network.sh` で検査する（リリースの前に実行）。

- アプリ本体が HTTP クライアント・テレメトリ・自動更新のクレートに依存していない
- ウェブビューの権限は `core:default` だけ（http・shell 等のプラグインなし）
- CSP の接続先は IPC だけ
- UI のコード（試験・Mock 以外）がネットワーク API を使っていない

## 残り

- Windows（.msi / NSIS）: `stage-asr` の PowerShell 版（DLL を同じフォルダに置くだけで読める）と、実機での確認
- モデルを別配布にするか（インストーラの大きさ）、署名、更新の配り方
