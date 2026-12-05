# ADR-0001 技術スタック

- 状態: 採用
- 日付: 2026-12-05
- 関連: docs/development-plan.md §2（D-1〜D-3）

## 背景

製品コードの言語・UIフレームワーク・初期対象OSが未定だった。ASRライブラリ sherpa-embed-asr は C ABI と公式 C# ラッパーを提供している（docs/asr-integration-assessment.md）。基本仕様は Windows/macOS/Linux のキー割当差に言及し、デコーダーでは Windows Media Foundation に言及している。

## 決定

| 項目 | 採用 |
|---|---|
| 言語・ランタイム | C# / .NET 10 (LTS) |
| UIフレームワーク | Avalonia UI（UI実装着手時に導入。M0〜M5のコア層はUIフレームワークに依存しない） |
| 初期対象OS | Windows 11 x64 を一次対象。Linux/macOS は二次対象 |
| テスト | xUnit。CI は GitHub Actions（windows-latest / ubuntu-latest） |
| ビルド設定 | Directory.Build.props（Nullable有効・警告をエラー扱い・コード分析 latest-recommended）、Directory.Packages.props（パッケージ版の一元管理） |

## 理由

- ASRの公式C#ラッパーをAdapterの背後でそのまま利用でき、ネイティブとマネージドの構造体サイズ一致検査等の既存機構を使える。
- Avaloniaは.NETでクロスプラットフォームのデスクトップUIを構築でき、縦型波形・連続本文エディターのカスタム描画にも対応できる。
- 実機検証（P0-01/P0-02）は対象を一次OSに絞って行う。

## 却下案

- WPF: Windows専用。クロスプラットフォームの要求が確定した場合に移行コストが大きい。
- Electron / Tauri: ASRのC#ラッパーを直接使えず、低遅延経路にIPCが入る（基本仕様16.12, 16.34.8）。

## 影響・制約

- コア層（Text / Domain / Application）はUIフレームワーク・OS APIに依存させない。UIへの配送は `IUiDispatcher` を介す。
- 実機が必要なテストは `Category=RequiresDevice` / `Category=RequiresAsrModel` で分け、CIでは除外する。
- Avaloniaの性能（縦型波形・書記素対応テキスト描画）はM5でスパイクを行い、問題があれば本ADRを見直す。
