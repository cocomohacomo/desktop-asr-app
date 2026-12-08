# Cursor 向け作業指示: Windows 実機テスト（2026-12-08）

目的: Windows の配布物（NSIS・.msi）を実機で作り、入れて、主な使い方が通ることを確かめる。
背景と決めたことは `docs/distribution.md` の「Windows」。Linux からのクロスでインストーラは作れたが、Windows の上では未確認。

## 守ること

- 直してよいのは UI（`apps/desktop/src/**`, `design/**`）だけ。Rust（`crates/**`, `apps/desktop/src-tauri/**`）、`tools/**`、
  `docs/**`（この指示書の「結果」節を除く）に問題があれば、直さずに「結果」節へ書く（再現手順・エラー全文・画面）。
- sherpa-embed-asr のリポジトリは変えない（配布フォルダを作るだけ）。
- 結果は、この指示書の末尾の「結果」節に書いて main へ。

## 1. 準備

- Windows 10/11 x64。Rust（MSVC）、Node.js 22 と pnpm、Visual Studio 2022 の C++ ワークロード（sherpa-embed-asr のビルドに使う）
- `D:\DX\desktop-asr-app`（このリポジトリの main）、`D:\DX\sherpa-embed-asr`
- sherpa-onnx v1.13.8 の **MT** 版（ONNX Runtime 1.28.2。C++ ランタイムを内蔵し、VC++ 再頒布可能パッケージが要らない）を展開する:
  `https://github.com/k2-fsa/sherpa-onnx/releases/download/v1.13.8/sherpa-onnx-v1.13.8-win-x64-shared-MT-Release-no-tts.tar.bz2`
  → 例 `D:\DX\deps\sherpa-onnx-v1.13.8-win-x64-shared-MT-Release-no-tts`

## 2. 作る

```powershell
cd D:\DX\sherpa-embed-asr
.\scripts\windows\fetch_models.ps1
.\scripts\windows\pack_distro.ps1 -Flavor lib -SherpaOnnxRoot D:\DX\deps\sherpa-onnx-v1.13.8-win-x64-shared-MT-Release-no-tts
# → dist\sherpa-embed-asr\（bin\ と models\）
```

```powershell
cd D:\DX\desktop-asr-app
pnpm install
.\tools\package\stage-asr.ps1 -Dist D:\DX\sherpa-embed-asr\dist\sherpa-embed-asr
# 最後に asr_bundle_check.exe が通ること。→ apps\desktop\src-tauri\asr\
pnpm --filter desktop tauri build --config src-tauri/tauri.asr.conf.json
# → target\release\bundle\nsis\*.exe と target\release\bundle\msi\*.msi
```

記録: 各段の所要時間、`asr\` とインストーラ 2 つの大きさ、警告。`-Flavor lib` で足りないものがあれば既定（bench）で作り直してよい（その旨を記録）。

## 3. 実機テスト（NSIS を主に、.msi は 1 と 6 だけ）

開発用の環境変数（`SHERPA_EMBED_ASR_LIB` / `_ROOT`）を消した状態で行う。音声は日本語の会話 1〜3 分の wav（任意で mp3・m4a も）。

| # | 内容 | 期待 |
|---|---|---|
| 1 | インストール（管理者権限なし）→ スタートメニューから起動 | 起動する。ASR の警告なし（設定の ASR の状態が使える） |
| 2 | 音声から作成 → 文字起こし完了 | 本文と話者が出る。認識中のキャンセルもできる |
| 3 | 本文の編集・話者の変更 → 名前を付けて保存 → 閉じる → 開き直す | 編集が残る。音声の再生が本文と合う |
| 4 | 録音（マイクの許可）→ 停止 → 保存 | 録音の本文が出る |
| 5 | 起動中にもう一度起動 | 2 つ目は開かず、今のウィンドウが前に出る |
| 6 | アンインストール | アプリが消える。`%LOCALAPPDATA%\app.desktop-asr.desktop` が残るか消えるか（記録だけ） |
| 7 | 日本語・空白を含むパス（例 `D:\テスト 用\会議.wav`、保存先も） | 2・3 が通る |
| 8 | 異常終了（タスクマネージャーで終了）→ 起動 | 未保存の編集・録音が復旧の一覧に出る |
| 9 | 2 時間程度の音声（あれば） | 認識が終わる。所要時間とタスクマネージャーのメモリを記録 |

各項目で: 結果（OK/NG）、NG なら手順・エラー全文・スクリーンショット。気づいた UI の崩れ（Windows のフォント・高 DPI・ダークモード）は UI として直してよい。

## 4. 任意: WebDriver のスモーク

`tools/e2e/smoke.mjs` は Linux 用に書いてある（`run-driver.sh` は xvfb）。Windows では `cargo install tauri-driver --locked` と
Edge の版に合う `msedgedriver.exe` を PATH に置き、`tauri-driver --port 4444` を起動してから:

```powershell
$env:E2E_WORK = "D:\DX\e2e"; $env:E2E_APP = "$env:LOCALAPPDATA\Desktop ASR\desktop-asr.exe"; $env:E2E_WAV = "D:\DX\e2e\speech.wav"
node tools\e2e\smoke.mjs
```

動かなければ理由を記録するだけでよい（スクリプトは直さない）。

## 5. 結果

（ここに書く: 環境（Windows の版・CPU・メモリ）、作った物の大きさと時間、表 3 の結果、問題の一覧）
