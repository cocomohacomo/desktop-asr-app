# desktop-asr-app

オンプレミス文字起こしデスクトップアプリ。音声・本文を外部へ送信せず、文字起こし・話者識別・音声と同期した本文編集を行う。

## ドキュメント

| 文書 | 内容 |
|---|---|
| [docs/basic-specification.md](docs/basic-specification.md) | 基本仕様（製品動作の正本） |
| [docs/implementation-roadmap.md](docs/implementation-roadmap.md) | 実装フェーズ・受入基準 |
| [docs/implementation-code-plan.md](docs/implementation-code-plan.md) | コード構成・UIとコアの契約・並行開発の手順と進捗 |
| [docs/ui-state-contract.md](docs/ui-state-contract.md) | 画面（APP-01〜17）ごとの状態と操作の対応表 |
| [docs/asr-performance-plan.md](docs/asr-performance-plan.md) | ASRの性能・体感速度の計画 |
| [docs/pen-dev-ui-design-instructions.md](docs/pen-dev-ui-design-instructions.md) | pen.dev によるUIデザイン作成指示 |
| [docs/asr-integration-assessment.md](docs/asr-integration-assessment.md) | ASRライブラリ統合の技術確認 |
| [docs/adr/](docs/adr/) | 技術選定・内部方式の記録 |

## 技術スタック

Tauri 2 + React + TypeScript（UI）、Rust（コア）。詳細は [ADR-0001](docs/adr/0001-tech-stack.md)。

## 開発

Rust 1.85 以上（edition 2024）。

```bash
cargo test --workspace --all-features
```

| クレート | 内容 |
|---|---|
| `crates/domain` | ID・時間軸・書記素・Chunk/Segment の不変条件、構造編集（分割・結合・話者・Chunk結合） |
| `crates/editing` | 文字編集、差分による Undo/Redo、未確定編集 |
| `crates/events` | Job世代管理、順序付きイベント配送 |

内部表現と仕様解釈は [ADR-0002](docs/adr/0002-domain-model.md)。
