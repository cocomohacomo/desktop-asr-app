# 配布（P9, リリース判定 6）

製品名は **VDoc Studio**（2026-12-19 から）。開発名（リポジトリ・クレート・実行ファイル `desktop-asr.exe`・識別子
`app.desktop-asr.desktop`）は変えない。識別子を変えるとデータの置き場（`%LOCALAPPDATA%\app.desktop-asr.desktop`）と
通知の AUMID が変わり、既存の設定・辞書・声紋が引き継がれないため。

- インストーラーは `VDoc Studio_<版>_x64-setup.exe` などの名前になり、既定のインストール先も `VDoc Studio` になる。
  旧名「Desktop ASR」で入れた版は別のアプリとして残るので、先にアンインストールしてから入れる（データは識別子が同じなので引き継がれる）。
- 配るのは NSIS のインストーラーと持ち運び版（ZIP）。MSI は配らない（2026-12-23 に決定。実機で試していないため）。
- `.vdoc` をインストーラーで関連付ける。ダブルクリックで開き、起動中なら今のウィンドウで開く（未保存なら確認する）。
  持ち運び版（ZIP）は関連付けない（PC に何も書かない方針）。必要なら利用者が「プログラムから開く」で選ぶ。

## 動作の目安（配布ページに載せる）

| 項目 | 目安 |
|---|---|
| OS | Windows 10（64 ビット）。Windows 11 は未確認（実機で試していない）。画面の表示に WebView2（Windows 11 と更新済みの Windows 10 には入っている。インストーラーは無ければ入れる） |
| CPU・メモリ | Core i5 クラス・メモリ 8 GB 以上（目標機 i5-10310U・7.8 GB で受け入れ試験） |
| 文字起こしの速さ | 1 時間の音声がおよそ 7〜8 分（i5-10310U、話者の識別込み、ライブラリの計測 RTF 約 0.11〜0.13）。4 コアの新しい PC ではもっと速い |
| 録音しながら | 話してから数秒で本文に出る（確定の遅れ p90 約 2.2 秒） |
| 想定の長さ | 1 本あたり数時間（約 1 万発話）。10 万発話では編集 1 回に約 0.4 秒かかる（`product-acceptance-2026-12-19.md`） |
| ディスク | アプリ約 620 MB（音声認識のモデル・英語モデル込み）。.vdoc は元の音声を含むので 1 時間で数百 MB |
| 通信 | なし（音声・本文を外部へ送らない。自動更新もしない） |

## ASR の同梱

アプリは環境変数（`SHERPA_EMBED_ASR_LIB`・`SHERPA_EMBED_ASR_ROOT`）が無ければ、次の順に同梱の `asr/` を探す
（`apps/desktop/src-tauri/src/lib.rs` の `asr_location`）。

1. 実行ファイルの隣の `asr/`（持ち運び用）
2. インストール先のリソースの `asr/`（Linux の .deb なら `/usr/lib/VDoc Studio/asr/`）

`asr/` の中身は `tools/package/stage-asr.sh <sherpa-embed-asr のルート>` で集める（Linux）。

- `libsherpa_embed_asr.so` と、それが使う ONNX Runtime・sherpa-onnx の共有ライブラリ（runpath を `$ORIGIN` に直す。`patchelf` が要る）
- 必須のモデル（ライブラリの `asr_bundle_check` が求めるもの）と、あれば正文化・話者の分割モデル・話者埋め込み・英語モデル・設定
- 最後に `asr_bundle_check` で揃っていることを確かめる

### 英語モデル（2026-12-19 から製品に同梱、既定はオフ）

- `models/sherpa-onnx-zipformer-en-2023-06-26/` の int8 の encoder・decoder・joiner と `tokens.txt`・`README.md`（約 68 MB）。fp32 は入れない（ライブラリは `.int8.` を優先して読む）。一覧は `tools/package/asr-files.txt`。
- リリースでは `release.yml` の「Fetch English model」が k2-fsa の配布（`asr-source.env` の `EN_MODEL_URL`）を取り、`EN_MODEL_SHA256` と照合して必要なファイルだけを配布フォルダへ置く。`stage-asr.ps1 -RequireEnglish` は足りなければ止める。
- ライセンスは Apache-2.0（モデルカード `license: apache-2.0`、LibriSpeech で学習した icefall の Zipformer）。`asr/licenses/` に `sherpa-onnx-zipformer-en-2023-06-26.NOTICE.txt` と `Apache-2.0.txt` を入れる（stage の 3 スクリプトが行う）。
- 英語認識は設定（「認識」の英語モデル、プロジェクトごとに上書き可）でオンにしたときだけ読み込む。オンにすると 2 秒以上で日本語モデルの自信が低い確定だけを英語モデルでもデコードし、英語に決まった確定には日本語の句読点・正文化・補正・辞書をかけない（空白の整理・文頭の大文字・文末のピリオドだけ）。日本語の確定は変わらない（ライブラリの `docs/MULTILINGUAL.md`：日本語の CER は同じ、RTF は 0.036 → 0.047 など）。空きメモリが少ないときはアプリが自動で止める。

```bash
tools/package/stage-asr.sh /path/to/sherpa-embed-asr
pnpm --filter desktop tauri build --config src-tauri/tauri.asr.conf.json --bundles deb
```

## 確認したこと（2026-12-07, Linux）

- ONNX Runtime 1.28.2（sherpa-onnx v1.13.8 同梱）。1.23 では話者埋め込み（trunk）が無効になる（ライブラリは 1.24 以降が要る）。
- 同梱した ASR 一式は 274 MB、.deb は 213 MB。
- .deb を入れ、環境変数なしで起動して ASR の警告なし。取り込み → 文字起こし → 編集 → 保存 → 開き直しが通る（`tools/e2e/smoke.mjs`）。
- Tauri の Rust 側（2.13.0）と npm 側（`@tauri-apps/api` 2.13）の版をそろえた（違うと `tauri build` が止まる）。

## Windows

### 作り方

ASR 一式は sherpa-embed-asr の Windows 配布フォルダ（`bin\` と `models\`）から集める。DLL・モデル・設定・ライセンスを
`apps/desktop/src-tauri/asr/` の同じ階層に置く（アプリはこのフォルダの DLL を先に探す, `asr-adapter` の `open_library`）。

- Windows の上で: sherpa-embed-asr の `scripts\windows\pack_distro.ps1` → `tools\package\stage-asr.ps1 -Dist <dist\sherpa-embed-asr>`
  （最後に `asr_bundle_check.exe` で確かめる）→ `pnpm --filter desktop tauri build --bundles nsis --config src-tauri/tauri.asr.conf.json`
- Linux からのクロス（NSIS だけ）: sherpa-embed-asr の `SHERPA_ONNX_WIN_VERSION=1.13.8 scripts/pack_distro_windows_cross.sh --out <dir>`
  → `tools/package/stage-asr-windows.sh <dir>` → `pnpm tauri build --target x86_64-pc-windows-gnu --bundles nsis --config src-tauri/tauri.asr.conf.json`
  （`mingw-w64`・`mingw-w64-tools`・`nsis`・`rsync`・`zip` と Rust の `x86_64-pc-windows-gnu` が要る）

### インストール不要版（ZIP）

展開して `desktop-asr.exe` を起動するだけの版。中身は `desktop-asr.exe`・`WebView2Loader.dll`（GNU で作ったとき）・`asr\`・空の `data\`・`はじめにお読みください.txt`（`tools/package/portable-README.txt`）。

- 作り方（Linux からのクロス）: `pnpm --filter desktop build` → `cargo build --release --target x86_64-pc-windows-gnu -p desktop-asr --features tauri/custom-protocol`
  → `tools/package/pack-portable-windows.sh`（ASR 一式は上の `stage-asr-windows.sh` で集めたもの）→ `target/portable/desktop-asr-<版>-windows-x64-portable.zip`
- Windows の上で: `cargo build --release ...` と `stage-asr.ps1` のあと `tools\package\pack-portable.ps1`
- **持ち運び版の動き**: 実行ファイルの隣に `data` フォルダがあると、アプリのデータ（設定・アプリ管理 DB・バックアップ・ログ・波形のキャッシュ・復旧の記録）、
  WebView のデータ（`data\webview`）、声紋ストア（`data\voiceprints.oed`）をそこに置き、PC 側（`%LOCALAPPDATA%`）に残さない。
  `DESKTOP_ASR_DATA_DIR`・`DESKTOP_ASR_VOICEPRINT_STORE` があればそちらが先。`data` が無ければ通常（インストール版と同じ置き場）。
- ASR は実行ファイルの隣の `asr\` から読む（インストール版と同じ仕組み）。
- WebView2 は同梱しない（Windows 11・更新済みの Windows 10 には入っている。無ければ利用者が入れる）。
- 声紋の暗号化は Windows の利用者ごと。別の PC・利用者へ持って行くと声紋は開けない（登録し直す）。
- 単一起動はインストール版と共通（同じ PC でインストール版と同時には起動できない）。
- 2026-12-08: ZIP は 187 MB（展開後 256 MB）。Linux で `data` を置いた実行ファイルの e2e（取り込み〜開き直し）が通り、データがすべて `data` に入ることを確認。Windows の上では未確認。

### 決めたこと

- sherpa-onnx は `win-x64-shared-MT-Release-no-tts`（C++ ランタイムを静的に持つ）。同梱の DLL が使うのは Windows の標準の DLL だけで、
  VC++ 再頒布可能パッケージは要らない。v1.13.8 から配布物の名前に `MT`/`MD` が付いた（クロスのスクリプトの既定の名前では 404）。
- Windows では ASR の DLL を `LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR` で開き、依存（ONNX Runtime）をそのフォルダから先に探す。
  実行ファイルの隣でない `asr\` からも読め、System32 の古い `onnxruntime.dll`（WinML 用）を拾わない。
- NSIS はユーザー単位のインストール（管理者権限が要らない）、日本語・英語。WebView2 は同梱しない（通常版のみ、
  2026-12-18 に決定）。Windows 11・更新済みの Windows 10・Microsoft 365 Apps のある PC には入っている。無い PC では
  インストール時にブートストラッパーが取りに行く（通信が要る。アプリ自身は外部へ送らない）。完全オフラインの PC には
  WebView2 Runtime のオフラインインストーラ（Microsoft 配布）を先に入れてもらう。入っているかは
  `HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}` の `pv` で分かる。
- 単一起動（`tauri-plugin-single-instance`）は Windows では名前付きのミューテックス。

### 確認したこと（2026-12-08, Linux からのクロス）

- アプリ本体（`x86_64-pc-windows-gnu`）と ASR の DLL を作れる。依存は Windows の標準の DLL と同梱の DLL だけ（objdump で確認）。
- 集めた ASR 一式は 238 MB、NSIS のインストーラは 177 MB（`desktop-asr.exe`・`WebView2Loader.dll`・`asr\` の DLL とモデルを含むことを 7z で確認）。この時点では英語モデルを含まない（2026-12-19 から同梱。約 68 MB 増える）。署名はしていない。
- この環境の wine は起動しないため、Windows の上での動作は未確認。

### 実機で確かめること

1. インストーラを入れ、環境変数なしで起動して ASR の警告が出ない（ASR 設定の画面で状態を見る）
2. 音声の取り込み → 文字起こし → 編集 → 保存 → 開き直し、録音（マイクの許可）
3. 2 つ目の起動で今のウィンドウが前へ出る
4. 日本語・空白を含むユーザー名・保存先のパス
5. アンインストールでアプリのデータ（`%LOCALAPPDATA%`）を残すか消すかの確認が出る（既定はオフ、文言が上のとおり）
6. 古い版を入れたまま新しい版のインストーラーを入れても、設定・辞書・話者・最近のプロジェクトが残る（AT-025）
7. 署名したとき: `Get-AuthenticodeSignature` で実行ファイル・インストーラーが Valid

### リリース CI の初回実行（2026-12-18）

手動実行（workflow_dispatch、run 50156085589、約 17 分）で成果物を作れた。署名なし。

| 成果物 | 大きさ |
|---|---|
| `Desktop ASR_0.1.0_x64-setup.exe`（NSIS、通常版。run 50164621406） | 176 MiB |
| 同（WebView2 のオフラインインストーラ同梱、試しに作ったもの） | 461 MiB |
| `desktop-asr-0.1.0-windows-x64-portable.zip` | 184 MiB |
| 同梱の `asr\`（展開後） | 227 MB |

- `asr_bundle_check` は `sherpa-embed-asr 0.20.0 bundle: OK`。話者分離のモデル（CAM++ 分割・pyannote の区切り）を含む。
- 同梱版のインストーラは見込みより大きかったため、WebView2 を同梱しない通常版だけを作ることにした（`downloadBootstrapper`）。

### 署名・更新・アンインストール（W3-5・W3-6, 2026-12-17）

- **署名**: リリース CI（`.github/workflows/release.yml`）は、シークレット `WINDOWS_CERT_PFX`（.pfx を base64 にしたもの）と
  `WINDOWS_CERT_PASSWORD` があれば実行ファイルとインストーラーに署名する（SHA-256、タイムスタンプは DigiCert）。
  無ければ署名なしで作る。**証明書は用意しない**（2026-12-18 に決定）。署名なしで配り、`SHA256SUMS.txt` で確かめてもらう。
- **署名なしで配るとき**: 初回の起動・インストールで SmartScreen の「Windows によって PC が保護されました」が出る。
  「詳細情報」→「実行」で進める。配布元の案内に、配布ファイルの SHA-256（リリースのページに載せる）で
  改ざんが無いことを確かめる手順を添える。ZIP 版は `portable-README.txt` に同じ案内がある。
- **更新の配り方**: 自動更新はしない（外部へ送らない）。インストール版は新しいインストーラーを上から入れる
  （古い版のアンインストーラーが動く。データの削除は既定でオフ）。ZIP 版は新しい ZIP を展開し、古い版の `data` フォルダを
  新しい版の隣へ移す。
- **アンインストール時のデータ**: アプリのデータは `%LOCALAPPDATA%\app.desktop-asr.desktop`（設定の DB・辞書・話者・
  録音中/未保存の録音・復旧用の記録・ログ・バックアップ）。Tauri の NSIS のアンインストーラーは「アプリのデータも削除する」
  チェックボックスを出し、**既定はオフ（残す）**。`/UPDATE` 付き（更新）では選んでも消さない。文言は
  `src-tauri/nsis/*.nsh`（`customLanguageFiles`）で「設定・辞書・話者の一覧・未保存の録音も削除する（.vdoc と声紋は残る）」にした
  （GPT-REV-007: 声紋が消えると誤解されないよう「話者の一覧」と「声紋は残る」を明示）。
  プロジェクト（.vdoc）は音声を中に持ち、利用者が選んだ場所にあるので、どちらでも消えない。
  声紋ストア（ASR ライブラリの利用者フォルダ `%LOCALAPPDATA%\sherpa-embed-asr`）はアンインストールで消えない
  （この PC のこの利用者でしか開けないよう暗号化済み）。声紋も消すときは、アプリの話者ライブラリで登録を削除してから
  アンインストールするか、アンインストール後にそのフォルダを手で削除する。ZIP 版は `data\voiceprints.oed` で、`data` ごと消える。
- 確かめたこと: Linux からのクロスで NSIS を作り、文言の差し替えでビルドが通る（Tauri の生成スクリプトで、チェックボックスの
  既定・`/UPDATE` で消さないこと・消す対象が上のフォルダであることを読んだ）。Windows の上での動作は実機で（下の 5・6）。

## 外部送信がないこと

`tools/check-no-network.sh` で検査する（リリースの前に実行）。

- アプリ本体が HTTP クライアント・テレメトリ・自動更新のクレートに依存していない
- ウェブビューの権限は `core:default` だけ（http・shell 等のプラグインなし）
- CSP の接続先は IPC だけ
- UI のコード（試験・Mock 以外）がネットワーク API を使っていない

.vdoc には既定で変更履歴（編集者名＝既定は OS のログイン名・日時・変更前後の本文）が入る。ファイルを人に渡すと名前も渡るので、気になる場合は設定「保存とバックアップ」の「変更履歴」で名前を変えるか記録を切る（いままでの記録はファイルに残る）。

## 残り

- Windows の実機での確認（上の「実機で確かめること」）
- モデルを別配布にするか（インストーラの大きさ）
