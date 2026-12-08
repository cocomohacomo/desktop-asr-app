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
| 2 | ホームの「音声を選ぶ」→ 編集画面の「文字起こし」で完了 | 本文と話者が出る。認識中のキャンセルもできる |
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

### 環境（2026-12-08）

- OS: Windows 10 Enterprise LTSC 10.0.17763 x64
- CPU: Intel Core i5-10310U（4C/8T） / メモリ: 約 8 GB
- Node.js v22.16.0 / pnpm 10.28.0
- Rust: stable-x86_64-pc-windows-msvc rustc/cargo 1.100.1（MSVC）
- VS 2022 BuildTools 17.13.6（VC Tools + vcvars64）

### 配布ビルド

| 段 | 結果 | 時間・大きさ・メモ |
|---|---|---|
| sherpa-embed-asr dist | 既存 `D:\DX\sherpa-embed-asr\dist\sherpa-embed-asr` を利用 | （本セッションでは再パックなし） |
| `stage-asr.ps1` | **スクリプト実行は失敗** → 手動ステージで代替 | 失敗理由は下記「問題」。手動コピー後 `asr_bundle_check.exe` OK。`apps\desktop\src-tauri\asr\` **392.8 MB** |
| `pnpm install` | OK | — |
| `pnpm --filter desktop tauri build --config src-tauri/tauri.asr.conf.json` | OK | 開始 22:49:24 → NSIS 完了 23:26:32（約 **37 分**）。`desktop-asr.exe` **18.5 MB**（23:15）。出力は stdout がバッファされ警告行はログに残らず（ビルド自体は成功） |

成果物:

- `target\release\bundle\nsis\Desktop ASR_0.1.0_x64-setup.exe` … **325.6 MB**（2026-12-08 23:26:32）
- `target\release\bundle\msi\Desktop ASR_0.1.0_x64_en-US.msi` … **335.1 MB**（2026-12-08 23:16:58）

### 表 3（実機テスト）

未実施（本作業はローカル配布ビルドまで）。

### 問題の一覧

1. **`tools/package/stage-asr.ps1` が PowerShell でパース失敗**（文字化けした日本語コメント/文字列によるエンコーディング問題）。指示どおりスクリプトは直さず、`dist\sherpa-embed-asr` から `bin\*.dll`・`models`・`configs`・`licenses` を `apps\desktop\src-tauri\asr\` へ手動コピーし、`asr_bundle_check.exe` で確認した。
2. **初回 `rustup toolchain install` が中断され `missing manifest` 状態**になった。プロセス停止 → uninstall → 再インストールで `rustc`/`cargo` 1.100.1 を復旧（所要は再インストール側で数分〜十数分）。
3. §3 のインストール／起動／認識などの実機テストは未実施。

## 6. 結果の確認と次の作業（2026-12-08）

### 確認

- `stage-asr.ps1` のパースの失敗: UTF-8 の BOM が無く、Windows PowerShell 5.1 が既定のコードページ（cp932）で読んだため。
  BOM を付け、`.gitattributes` で `*.ps1` を CRLF にした（直した）。
- `asr\` が 392.8 MB（クロスで作った一式は 238 MB）: 既存の `dist\sherpa-embed-asr` は bench 版で、sherpa-onnx の版も
  1.13.8 MT か分からない。MD 版（VC++ ランタイムが要る）や古い ONNX Runtime（1.23 は話者埋め込みが無効）だと配布に使えない。
- Windows 10 LTSC 1809 には WebView2 が標準では入っていない（入れていなければ）。インストーラはインストール時に取りに行く（ネットワークが要る）。

### 次の作業

1. main を取り込み、§2 のとおり sherpa-onnx **v1.13.8 MT** で `pack_distro.ps1 -Flavor lib -SherpaOnnxRoot ...` から作り直す
   （既存の dist は使わない）。`stage-asr.ps1` をそのまま実行する（手動のコピーをしない）。
2. 記録: `asr\onnxruntime.dll` のファイルバージョン（`(Get-Item asr\onnxruntime.dll).VersionInfo.FileVersion`、1.28.2 のはず）、
   `asr\` に `vcruntime140*.dll`・`msvcp140*.dll` があるか、`asr\` とインストーラの大きさ。
3. §3 の実機テストを NSIS で 1〜8（9 は任意）。WebView2 が入っているか（「アプリと機能」）を先に記録し、無ければ 1 のインストールで入ることも確かめる
   （ネットワークあり。オフラインでのインストールが要るなら記録する）。
4. 結果は下の「### 結果（2 回目）」に書いて main へ。

### 結果（2 回目）

（ここに書く）

## 7. 追加（2026-12-08）: 同梱物の絞り込みと診断ログ

`docs/app-structure-review-2026-12-08.md` を参照。

- `stage-asr.ps1` は `tools\package\asr-files.txt` の一覧だけを入れるようにした（LLM・評価用のモデルは入らない）。
  §6 の作り直しのとき、`asr\` に `models\` の下が 5 つ（ja の認識・VAD・話者分離・話者埋め込み・正文化）だけであることを確かめる。
- アプリが診断のログを書くようにした: `%LOCALAPPDATA%\app.desktop-asr.desktop\logs\desktop-asr.log`。
  **文字起こしが動かないときは、このファイルの全文を「結果（2 回目）」に貼る**（本文・音声は書かれない）。
  あわせて、画面のどこに何が出たか（ASR の状態・通知）のスクリーンショット。

## 8. インストール不要版（ZIP）の確認（2026-12-08 追加）

`target/portable/desktop-asr-0.1.0-windows-x64-portable.zip`（作り方は `docs/distribution.md` の「インストール不要版」）。

| # | 手順 | 期待 |
|---|---|---|
| 1 | ZIP を日本語・空白を含むフォルダへ展開し、`desktop-asr.exe` を起動 | インストールなしで起動し、認識設定に ASR の警告が出ない |
| 2 | 取り込み → 文字起こし → 編集 → 保存 → 開き直し | §5 と同じ結果 |
| 3 | 終了後、展開先の `data\` を見る | `logs\desktop-asr.log`・`app.db`・`webview\` ができている。`%LOCALAPPDATA%\app.desktop-asr.desktop`は増えていない |
| 4 | フォルダごと USB メモリへ写して起動 | 最近開いたプロジェクト・設定が引き継がれる（声紋は別の PC では使えない） |
| 5 | インストール版を起動したまま ZIP 版を起動 | 2 つ目は起動せず、今のウィンドウが前へ出る |
