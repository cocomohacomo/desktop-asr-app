# VDoc Studio（開発名 desktop-asr-app）

オンプレミス文字起こしデスクトップアプリ。製品名は VDoc Studio、リポジトリ・クレート・実行ファイルの名前は開発名のまま。音声・本文を外部へ送信せず、文字起こし・話者識別・音声と同期した本文編集を行う。

## ドキュメント

| 文書 | 内容 |
|---|---|
| [docs/basic-specification.md](docs/basic-specification.md) | 基本仕様（製品動作の正本） |
| [docs/implementation-roadmap.md](docs/implementation-roadmap.md) | 実装フェーズ・受入基準 |
| [docs/implementation-code-plan.md](docs/implementation-code-plan.md) | コード構成・UIとコアの契約・並行開発の手順と進捗 |
| [docs/product-level-refactor-execution-plan.md](docs/product-level-refactor-execution-plan.md) | 製品レベルの音声保全・メモリ・速度・健全性リファクタ実行指示書 |
| [docs/ui-state-contract.md](docs/ui-state-contract.md) | 画面（APP-01〜17）ごとの状態と操作の対応表 |
| [docs/asr-performance-plan.md](docs/asr-performance-plan.md) | ASRの性能・体感速度の計画 |
| [docs/pen-dev-ui-design-instructions.md](docs/pen-dev-ui-design-instructions.md) | pen.dev によるUIデザイン作成指示 |
| [docs/cursor-ui-work-instructions.md](docs/cursor-ui-work-instructions.md) | Cursor 向け UI 作業指示書（画面ごとのコマンドとイベント） |
| [design/README.md](design/README.md) | pen.dev デザイン成果物 |
| [design/component-handoff.md](design/component-handoff.md) | コンポーネント・トークン引き継ぎ |
| [docs/asr-integration-assessment.md](docs/asr-integration-assessment.md) | ASRライブラリ統合の技術確認 |
| [docs/adr/](docs/adr/) | 技術選定・内部方式の記録 |

## 技術スタック

Tauri 2 + React + TypeScript（UI）、Rust（コア）。詳細は [ADR-0001](docs/adr/0001-tech-stack.md)。

## 開発

Rust 1.85 以上（edition 2024）、Node.js 22 以上、pnpm 10。Linux では Tauri 用に WebKitGTK 4.1 の開発パッケージが必要（.github/workflows/ci.yml 参照）。

```bash
pnpm install
```

```bash
pnpm dev
```

`apps/desktop` は pen.dev の APP-01 レイアウトを React に変換した画面。`pnpm dev` はブラウザで Mock Backend を使って画面を開く（`?scenario=idle` でシナリオを選ぶ）。Tauri アプリとして起動するときは次を使う。

```bash
pnpm tauri dev
```

テスト:

```bash
cargo test --workspace --all-features
```

```bash
pnpm typecheck && pnpm test
```

契約（`crates/contract`）を変えたら TypeScript の型を生成し直す（`cargo test` が生成物の古さを検出する）。

```bash
pnpm contract:generate
```

| 場所 | 内容 |
|---|---|
| `crates/domain` | ID・時間軸・書記素・Chunk/Segment の不変条件、構造編集（分割・結合・話者・Chunk結合） |
| `crates/editing` | 文字編集、差分による Undo/Redo、未確定編集 |
| `crates/events` | Job世代管理、順序付きイベント配送 |
| `crates/contract` | UI ↔ コア契約の型（正本）。ts-rs で TypeScript を生成 |
| `crates/app-core` | コマンド処理、画面向けの射影と差分、コアアクター、認識結果の文書への反映（音声取り込み・認識 Job・取り消し） |
| `packages/contract-ts` | 生成された契約の型と、差分の適用処理 |
| `apps/desktop` | Tauri アプリ（`src/` は React UI、`src-tauri/` は Tauri シェル） |
| `crates/audio` | 録音ジャーナル（ブロックごとの CRC、永続化境界、強制終了後の復旧）、16 kHz mono へのリサンプル（rubato）、マイク取得と再生出力（cpal、`device` 機能）、音声ファイル／ジャーナルの任意位置読み出し（symphonia）、速度・ループ範囲つきの再生器 |
| `crates/store` | アプリ管理 DB（SQLite）: ASR 設定・共通辞書と追加辞書（ADR-0005） |
| `crates/vdoc` | .vdoc プロジェクトファイル: Manifest・JSON 形式（版 1.2）・安全な読み込み・原子的保存・保存履歴・バックアップ・残った一時ファイルの回収（ADR-0003） |
| `crates/asr-adapter` | ASRライブラリ（sherpa-embed-asr）の Adapter。実行時読み込み、エンジン専用スレッドでの供給、イベント配送、取り消し、声紋ストア（エンジン無し） |
| `tools/poc/asr-host` | ASR接続の確認（`asr-host`、[assessment §8](docs/asr-integration-assessment.md)）と設定比較の計測（`asr-bench`、[performance-plan §12](docs/asr-performance-plan.md)） |

### 音声認識を有効にして起動する

ASR ライブラリ（sherpa-embed-asr）とモデルは環境変数で指定する。指定が無い・読めない場合は見本文書で起動し、音声認識は「使えません」の状態になる。

| 環境変数 | 内容 |
|---|---|
| `SHERPA_EMBED_ASR_LIB` | ライブラリのパス（`libsherpa_embed_asr.so` / `sherpa_embed_asr.dll`）。ONNX Runtime 1.24 以降が要る（1.28.2 で確認）。無ければ同梱の `asr/` を使う（docs/distribution.md） |
| `SHERPA_EMBED_ASR_ROOT` | モデル一式のルート（起動時に `asr_bundle_check` で不足を確認する） |
| `DESKTOP_ASR_RECORDING_DIR` | 録音ジャーナルの置き場所（省略時は一時ディレクトリの `desktop-asr-recordings`） |
| `DESKTOP_ASR_VOICEPRINT_STORE` | 声紋ストアのファイル（省略時はライブラリの利用者フォルダの `voiceprints.oed`。相対パスはその下）。認識エンジンも同じファイルを使う |

取り込む音声はサンプルレート・チャンネル数を問わない（認識には 16 kHz mono へ変換して渡し、文書の時間軸は元の音声のサンプル位置）。録音は既定のマイクから行い、16 kHz（チャンネルは分けたまま）で残す。ASR が使えなくてもジャーナルへの保全はできる。再生は本文のキャレットが属する Segment の範囲をループする（`SetLoopSegment`・`SetPlaybackMode`、状態は `PlaybackStateChanged`、位置は Stream の `PlaybackPosition`）。速度 0.5〜5.0 倍（現状は音程も変わる）、録音中は再生しない。声紋の正本は ASR ライブラリの暗号化声紋ストアで、文書の音声の範囲（3 秒以上）から登録し、改名・識別に使うかの切り替え・削除ができる（`EnrollVoiceprint` ほか、状態は `VoiceprintsChanged`）。別のプログラムが同じストアを書き込み中で待っても書けないときは、何も変えずに知らせる。暗号化できない環境では声紋を使わない。認識済みの隣接するChunk、または波形で選んだ範囲を再認識できる（前・対象・後の 3 区間だけを認識し、終わったら一括で置き換えて 1 回の Undo で戻せる。実行中はその範囲を編集・再生できない）。プロジェクトは .vdoc（ZIP。原本音声を無圧縮で格納し、その位置から直接再生・認識する）に保存する。保存は同じフォルダの一時ファイルへ書いて読み直して検証してから置き換え、開いた後に別の場所で更新されたファイルは上書きしない。開くときはパス・大きさ・圧縮率・チェックサム・参照の整合性を検査し、安全でなければ何も変えずに拒否する（ADR-0003）。保存のたびに文書を版として .vdoc 内に記録し（最大 10 件）、過去の版へ戻せる。保存済みの .vdoc はアプリのデータフォルダへ周期的（既定 30 分）と終了時にバックアップし（最大 10 世代、音声は世代の間で 1 つを共有、作るたびに検査）、検査してから復元できる。強制終了で残った保存の一時ファイルは起動時に検査して、別名での回収か削除を選べる。データフォルダは `DESKTOP_ASR_DATA_DIR` で変えられる。波形は音声を少しずつ読んで表示用のピーク（チャンネル別の最小・最大）を裏で作り、データフォルダにキャッシュする（原本全体をメモリに読み込まない）。ASR 設定（英語認識・正文化・ホットワード）と用語辞書はデータフォルダの `app.db` に保存し（英語認識・正文化の上書きと使う追加辞書の選択はプロジェクトごとに .vdoc へ）、エンジンは設定どおりに作る（英語認識・正文化・辞書を変えると録音・認識の後に作り直し、ホットワードは認識中でも反映）。英語モデル（`models/sherpa-onnx-zipformer-en-2023-06-26` の int8）は製品に同梱し、英語認識は既定でオフ（設定でオンにしたときだけ読み込む。場所は `SHERPA_EMBED_ASR_EN_MODEL` で変えられる）。Linux でのビルドには `libasound2-dev` が要る。

実ライブラリでの通し試験（取り込み → 認識、録音 → 認識）と実マイクの確認:

```bash
ASR_LIB=... ASR_ROOT=... ASR_AUDIO=<wav> cargo test -p app-core --test live_asr -- --ignored --test-threads 1
```

```bash
ASR_LIB=... ASR_ROOT=... ASR_AUDIO=<wav> cargo test -p asr-adapter --test voiceprint -- --ignored --test-threads 1
```

```bash
cargo test -p audio --features device --test device -- --ignored --nocapture --test-threads 1
```

内部表現と仕様解釈は [ADR-0002](docs/adr/0002-domain-model.md)。
