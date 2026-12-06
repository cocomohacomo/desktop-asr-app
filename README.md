# desktop-asr-app

オンプレミス文字起こしデスクトップアプリ。音声・本文を外部へ送信せず、文字起こし・話者識別・音声と同期した本文編集を行う。

## ドキュメント

| 文書 | 内容 |
|---|---|
| [docs/basic-specification.md](docs/basic-specification.md) | 基本仕様（製品動作の正本） |
| [docs/pen-dev-ui-design-instructions.md](docs/pen-dev-ui-design-instructions.md) | pen.dev UI デザイン作成指示 |
| [design/README.md](design/README.md) | pen.dev デザイン成果物 |
| [design/component-handoff.md](design/component-handoff.md) | コンポーネント・トークン引き継ぎ |

## UI（React）

`apps/desktop` は pen.dev の APP-01 レイアウトを React に変換した画面。
`pnpm dev` はブラウザで Mock Backend（`?scenario=idle`）を使う。

```bash
pnpm install
pnpm dev
```

型検査・テスト・ビルド:

```bash
pnpm typecheck && pnpm test && pnpm build
```

| 場所 | 内容 |
|---|---|
| `design/` | pen.dev デザイン（`.pen`） |
| `packages/contract-ts` | UI ↔ コア契約の生成型 |
| `apps/desktop/src` | React UI（トークン・APP-01） |

コア（Rust / Tauri）は別ブランチで実装中。ブラウザ Mock だけで UI を確認できる。
