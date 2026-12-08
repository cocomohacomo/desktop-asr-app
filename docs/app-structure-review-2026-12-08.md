# アプリ構成の検証（2026-12-08）

Windows 実機で「LLM のモデルが同梱された」「文字起こしが動かない」「UI が pen.dev のデザインから大きく離れている」と
報告があったため、配布物・ASR の使い方・UI を検証した。

## 1. 同梱物: LLM は使わない

アプリが ASR ライブラリから使うものは次だけ（`apps/desktop/src-tauri/src/lib.rs`, `asr-adapter`）。LLM の経路は無い
（`llm_context` は ASR の文脈イベントで、LLM のモデルは読まない）。

| 用途 | ファイル |
|---|---|
| 日本語認識 | `models/sherpa-onnx-zipformer-ja-reazonspeech-2024-08-01/`（encoder int8・decoder・joiner int8・tokens） |
| 発話区間 | `models/silero_vad.int8.onnx` |
| 話者分離 | `models/sherpa-onnx-pyannote-segmentation-3-0/model.onnx` |
| 話者埋め込み | `models/campplus_split/`（無ければ `3dspeaker_…onnx`） |
| 正文化・句読点 | `models/seibunka/`、`configs/*.bin`・`configs/*.tsv` |
| 英語認識（任意） | `models/sherpa-onnx-zipformer-en-2023-06-26/` |

原因: Windows の `stage-asr.ps1`・`stage-asr-windows.sh` が配布フォルダの `models\` を丸ごと写していた。実機では
bench 版の配布フォルダ（LLM・評価用を含む）を使ったため、LLM が入り `asr\` が 392.8 MB になった。

直したこと: 同梱するものを `tools/package/asr-files.txt` の一覧だけにした（Linux・Windows の 3 つのスクリプトで共通）。
クロスの配布フォルダから集めて 238 MB、Linux は 274 → 247 MB（`asr_bundle_check` OK）。

## 2. 文字起こしが動かない

実機の画面・エラーの記録が無く、原因は確定できていない。考えられる原因（上ほど可能性が高い）:

1. **bench 版の古い配布フォルダ**: sherpa-onnx が 1.13.8 MT でない（MD 版は VC++ ランタイムが要る、古い ONNX Runtime）、
   またはライブラリの版がアプリの写し（`asr_c_api.h` 0.20.0）と合わない → ASR を読み込めない。
2. **Media Foundation が無い Windows**（N エディション等）: `sherpa_embed_asr.dll` は `MFPlat.DLL`・`MFReadWrite.dll` を
   静的に参照するため、無い PC では DLL を読めない（LTSC の Enterprise には入っている）。ライブラリ側で遅延読み込みにするのが望ましい。
3. WebView2 が無く画面が開かない（この場合は起動もしない）。

確認したこと: ライブラリは Windows の日本語のパスを短い名前・ワイド文字で開く（sherpa-embed-asr `path_util`・`install_root`）。
エンジンの設定文字列は `:`・`\` を含むパスを受け付ける。依存 DLL はライブラリと同じフォルダから先に読む（前回直した）。

直したこと: **診断のログ**を追加した。配布ビルドの Windows には標準エラーが無く、ASR を使えない理由がどこにも残らなかった。

- 場所: `%LOCALAPPDATA%\app.desktop-asr.desktop\logs\desktop-asr.log`（Linux は `~/.local/share/app.desktop-asr.desktop/logs/`）
- 中身: 起動、ASR のライブラリの版とモデルの場所（または使えない理由と探した場所）、警告・エラーの通知、状態の問題、
  断られた操作（種類と理由だけ）、panic。本文・音声・辞書の中身は書かない。1 MB で 1 世代回す。PC の外へは送らない。

次: 実機でこのログを取り、原因を確定する（Cursor 向けの指示は `docs/cursor-windows-test-instructions.md` §7）。

## 3. UI がデザインから離れている

`design/desktop-asr.pen` のフレームを HTML へ近似して描き（`tools/design/penrender.py`）、Mock のアプリと同じ 1440×900 で比べた
（`docs/ui-compare/`、`tools/design/compare.cjs` で撮り直せる）。主な画面は構成から違う。

### APP-01 編集画面（`design-APP-01.png`、直す前。直した後は `app-APP-01.png`）

| 部分 | デザイン | 今のアプリ |
|---|---|---|
| ヘッダー | アプリ名・プロジェクト名、右に「開く」「保存」とアイコンのボタン（44px の 1 行） | 文字のボタンが 8 個並ぶ。下に「保存済み」の行、ペインの開閉の行、再生・速度・音量のスライダーの行が続き、計 4 行 |
| ステータスバー | 1 行（録音・マイク・認識・保存の状態） | 無い（状態がボタンの行に散らばる） |
| 左: チャンク | 検索欄・絞り込み、「チャンク 01」と `00:00 – 00:12`、選択中の強調、下に「音声全体 02:12.000」 | `0.0–45.0s`・`不明 · recognized`（内部の英語の値）と行ごとのチェックボックス |
| 中央: 本文 | 見出しの右に「ループ再生」・速度・音量。話者の札＋`00:01:01.200`、本文 17px・行間 1.7、下に時刻・再生状態・「話者」「時刻」の切替 | 見出しの右に「分割」「結合」「話者A…」のボタン。話者は小さな文字、時刻は `00:00`、行ごとのチェックボックス、下の帯が無い |
| 波形 | 縦の波形、時刻の目盛り、チャンクの区切り（C06…）、再生位置の線、下に表示範囲 | ほぼ空（数本の線） |
| 右: 認識設定 | フォーム（認識モード・主言語・英語モデルの切替・話者識別の切替・追加辞書・既知話者候補）、詳細設定は折りたたみ、下に「設定変更は自動保存」 | 機能ごとのカード。`available`・`modelDependent`・`experimental`・`unavailable:` など内部の値がそのまま出る |

### APP-08 ホーム（`design-APP-08.png`、直す前。直した後は `app-APP-08.png`）

| デザイン | 今のアプリ |
|---|---|
| 左にナビ（ホーム・音声を取り込む・バッチ処理・検索・履歴・話者ライブラリ・辞書ライブラリ・設定）、中央に 3 枚のカード（新規・開く・音声から作成）と「最近開いたプロジェクト」の表 | 「desktop-asr」の大見出しとボタンの並び、現在のプロジェクト・保存履歴・バックアップ・DB のカード（設定の画面にあるべきもの） |

### コア側の不足（UI だけでは作れない）

- **最近開いたプロジェクト**（APP-08 の表: 名前・場所・更新日時・利用可能／読み取り専用／アクセス不可）: 契約に無い。
  アプリ DB に開いた履歴を持ち、`RecentProjectsView` として出す（コアの作業）。
- その他の表示（チャンクの名前・時刻の書式・マイクの名前）は今の契約の値から作れるか、UI の作業で確かめる。

UI の直し方の指示は `docs/cursor-ui-work-instructions.md` §17。

### 直した結果（2026-12-08）

上の表の「今のアプリ」の項目は、どれもデザインの形に直した（UI はコア側が担当）。最近開いたプロジェクトは契約 v0.22.0 で足した。
デザインにあってまだ無いもの: 認識モード・主言語の選択（契約に設定が無い）、波形のチャンクの名前は区切りの位置に出す。
