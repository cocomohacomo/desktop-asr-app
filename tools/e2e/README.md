# 実機スモーク（Linux・WebDriver）

Tauri アプリを仮想ディスプレイで起動し、WebDriver で「取り込み → 文字起こし → 編集 → 保存 → 開き直し」を通す。

準備（1 回）: `apt-get install webkit2gtk-driver xvfb`、`cargo install tauri-driver --locked`

```bash
pnpm --filter desktop build
cargo build -p desktop-asr --features tauri/custom-protocol
SHERPA_EMBED_ASR_LIB=... SHERPA_EMBED_ASR_ROOT=... tools/e2e/run-driver.sh &
E2E_WAV=/path/to/speech.wav node tools/e2e/smoke.mjs
```

- 書き出し（テキスト・字幕・Word）: `E2E_WAV=... node tools/e2e/export.mjs`（ファイルの中身まで確かめる）
- ASR ライブラリはアプリと同じ版が要る（`AsrEvent` の大きさなどが違うと認識できない。警告がログに出る）
- 依存なしの WebDriver クライアント（`wd.mjs`）。画面は `$E2E_WORK/*.png` に残る。
- アプリのデータは `$E2E_WORK/data`（`XDG_DATA_HOME`）。WebDriver の終了はプロセスを止めるので、未保存の編集の記録（ADR-0009）が残る。

## 長時間音声の性能（`perf.mjs`）

リリースビルド（`cargo build --release -p desktop-asr --features tauri/custom-protocol`）で、取り込み・認識・保存の時間、
プロセスごとのメモリ（RSS）と CPU 時間を測る。結果は `docs/performance.md`。
