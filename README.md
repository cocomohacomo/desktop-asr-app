# desktop-asr-app

オンプレミス文字起こしデスクトップアプリ。音声・本文を外部へ送信せず、文字起こし・話者識別・音声と同期した本文編集を行う。

## ドキュメント

| 文書 | 内容 |
|---|---|
| [docs/basic-specification.md](docs/basic-specification.md) | 基本仕様（製品動作の正本） |
| [docs/implementation-roadmap.md](docs/implementation-roadmap.md) | 実装フェーズ・受入基準 |
| [docs/development-plan.md](docs/development-plan.md) | UIデザインとコア実装の並行開発計画・進捗 |
| [docs/pen-dev-ui-design-instructions.md](docs/pen-dev-ui-design-instructions.md) | pen.dev によるUIデザイン作成指示 |
| [docs/asr-integration-assessment.md](docs/asr-integration-assessment.md) | ASRライブラリ統合の技術確認 |
| [docs/adr/](docs/adr/) | 技術選定・内部方式の記録 |

## 構成

```text
src/
  DesktopAsr.Text/         Unicode書記素クラスタ単位の文字列操作
  DesktopAsr.Domain/       時間軸・ID・Chunk/Segment・本文編集・Undo
  DesktopAsr.Application/  Job世代管理・UIスレッドへのイベント配送
tests/                     各プロジェクトの単体テスト（xUnit）
design/                    pen.dev のデザイン成果物（ローカルで作成）
```

## ビルドとテスト

.NET 10 SDK が必要。

```bash
dotnet build
```

```bash
dotnet test
```
