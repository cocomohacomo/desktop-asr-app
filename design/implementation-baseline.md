# 実装技術スタック・既存構成の確認

対象：`pen-dev-ui-design-instructions.md` 第13節の工程4。
製品動作の正本は基本仕様 **v3.14**。技術スタックの正本は
リモートで採用済みの `docs/adr/0001-tech-stack.md`（ブランチ
`claude/clever-mayer-kpafh6`）。本書はデザイン側の参照メモであり、
コア実装のファイルは変更しない。

## リポジトリの現状（デザイン作業時点）

ローカル `main` の追跡対象は主に `docs/` と README。手元の
`design/` に pen.dev 成果物がある。リモート Claude ブランチでは
Rust ドメイン層（`crates/`）と UI↔コア契約文書が進んでいる。
デザイン担当の編集範囲は `design/`（および将来の
`apps/desktop/src/` のうち Backend 実装以外）に限定する。

## 仕様で決まっていること

- **音声認識**：`sherpa-embed-asr` を同一プロセスの C ABI（bindgen）
  で呼ぶ。C# ラッパーは使わない（ADR-0001）。Live／Offline の
  2系統（16.37.4）。Partial は集約、Final は順序を保つ。
  録音の永続化は ASR の待ちと分離（`capturedUntil`／
  `persistedUntil`）。
- **永続化**：`.vdoc` がプロジェクトの正本。アプリ共通の辞書・
  設定は SQLite。声紋の正本は ASR ライブラリの暗号化声紋ストア
  （16.37.3）。アプリ DB／.vdoc に声紋本体を置かない。
- **UI**：本文・波形・ASR ペインはデザインを参照。画面状態の対応は
  `docs/ui-state-contract.md`。型の正本は
  `docs/implementation-code-plan.md` §4。

## 採用済みスタック（ADR-0001）

| 層 | 採用 |
|---|---|
| シェル | Tauri 2 |
| UI | React + TypeScript + Vite。本文は CodeMirror 6 拡張 |
| コア | Rust（Cargo workspace） |
| ASR | `asr_c_api.h` → bindgen。C# ラッパー不使用 |
| 型共有 | ts-rs（Rust → TypeScript） |
| 一次 OS | Windows 11 x64。他 OS は二次 |

旧メモの C#／.NET／WPF 第一候補は廃案。pen.dev 出力を流用するため
Web 系 UI を採用した。デザイン作業はこの決定に合わせる。

## 実装の境界と着手順

- **デザインの編集範囲**：`design/` のみ。Claude 本体の `crates/`、
  `docs/adr/`、契約 TypeScript 生成元には触れない。契約への追加は
  `ui-state-contract.md` の提案欄に沿い、デザイン見本で示す。
- **デザインの次工程**：変換対象は画面単位。初回候補は APP-01。
  Mock シナリオ名は契約の `idle`／`recording` 等に合わせる。
- **画面状態の差分**：v3.14 および契約 v0.2〜v0.16（保存・波形
  ピーク・辞書・バッチ等）は pen.dev の `09 Contract gaps` と
  README で扱う。Mock シナリオ追加や `apps/desktop` の実装は、
  Claude 本体と衝突しないタイミングで UI 担当が別作業とする。

参照：
[`基本仕様`](../docs/basic-specification.md)（ローカルが古い場合は
リモート v3.14 を優先）、
[`UI状態契約`](../docs/ui-state-contract.md)（リモート）、
[`実装コード計画`](../docs/implementation-code-plan.md)（リモート）、
[`実装ロードマップ`](../docs/implementation-roadmap.md)、
[`ASR 技術確認`](../docs/asr-integration-assessment.md)、
[`共通部品の引き継ぎ`](component-handoff.md)。
