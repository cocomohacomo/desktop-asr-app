# 実機スモーク（Linux・WebDriver）

Tauri アプリを仮想ディスプレイで起動し、WebDriver で「取り込み → 文字起こし → 編集 → 保存 → 開き直し」を通す。

準備（1 回）: `apt-get install webkit2gtk-driver xvfb`、`cargo install tauri-driver --locked`

```bash
pnpm --filter desktop build
cargo build -p desktop-asr --features tauri/custom-protocol
SHERPA_EMBED_ASR_LIB=... SHERPA_EMBED_ASR_ROOT=... tools/e2e/run-driver.sh &
E2E_WAV=/path/to/speech.wav node tools/e2e/smoke.mjs
```

- 依存なしの WebDriver クライアント（`wd.mjs`）。画面は `$E2E_WORK/*.png` に残る。
- アプリのデータは `$E2E_WORK/data`（`XDG_DATA_HOME`）。WebDriver の終了はプロセスを止めるので、未保存の編集の記録（ADR-0009）が残る。
