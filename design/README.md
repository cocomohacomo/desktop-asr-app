# pen.dev デザイン成果物

- 対応指示書: `docs/pen-dev-ui-design-instructions.md` v1.0
- 正本仕様: `docs/basic-specification.md` v3.13
- 実装ロードマップ: `docs/implementation-roadmap.md` v0.2
- ASR確認: `docs/asr-integration-assessment.md` v0.2

## ファイル構成

```text
design/
  desktop-asr.pen    # 全画面・状態・フロー（メイン）
  ui-library.pen     # デザイントークン・共通コンポーネント
  assets/            # ローカル画像・素材
  README.md          # 本ファイル
```

`.pen` は pen.dev（IDE拡張またはデスクトップアプリ）経由で作成・編集する。
JSONを手編集しない。Cloud Agentから編集する場合は MCP 接続名 `pencil` が必須。

## 開き方・更新ルール

1. Cursor に pen.dev 拡張を入れるか、pen.dev デスクトップを起動する。
2. 対象の `.pen` を開く（作業対象は原則 `design/desktop-asr.pen`）。
3. pen.dev の Settings → MCP で Cursor 連携を有効化し、クライアントを再読込する。
4. Cursor 側の MCP 一覧に `pencil` が出ることを確認してから編集する。
5. 編集前に `get_app_state()` 等でアクティブ文書のフルパスを確認する。
6. 実装コード変更とデザイン変更は依頼を分離する。
7. 変更後は Git で追跡可能な状態でコミットする。

## STEP 0 実施記録（2026-12-04）

### 仕様確認結果

| 文書 | バージョン | 結果 |
|---|---|---|
| basic-specification.md | v3.13 | 確認済み。UI正本は 16.20〜16.23、16.34.1、16.36 |
| implementation-roadmap.md | v0.2 | 確認済み。UI関連は主に P5〜P7 |
| asr-integration-assessment.md | v0.2 | 確認済み。静的確認済み・実機未実施 |
| pen-dev-ui-design-instructions.md | v1.0 | 作業指示として確認済み |

製品動作の優先順位は基本仕様 v3.13。デザイン都合で仕様を変更しない。

### pen.dev / MCP 接続確認

| 項目 | 結果 |
|---|---|
| 利用可能 MCP namespace | cursor, Figma, Github, Notion, Datadog, Huggingface-skills 等 |
| `pencil` MCP | **未検出・未接続** |
| pen.dev CLI / 拡張 | 本 Cloud Agent 環境に未インストール |
| アクティブ `.pen` パス | なし（ファイル未作成） |
| design/*.pen | **未作成**（手書きJSONは禁止のため保留） |

**ブロッカー:** pen.dev MCP（`pencil`）は、ローカルで動作中の pen.dev（IDE拡張またはデスクトップ）へ Unix socket / named pipe で接続する。本 Cloud Agent VM にはそのホストが存在しないため、キャンバス編集は指示書 2.2 に従い停止する。

### 解除手順（ローカル Cursor 側）

1. pen.dev 拡張またはデスクトップアプリをインストール
2. リポジトリで `design/desktop-asr.pen` / `design/ui-library.pen` を新規作成して開く
3. Settings → MCP で Cursor を有効化 → Cursor を再読込
4. MCP 一覧に `pencil` が出ることを確認
5. エージェントに STEP 0 再開（または STEP 1）を依頼

接続確認後に初めて `.pen` を作成・編集する。接続済みと偽らない。

## 提案するキャンバス構成（未生成）

全画面一括生成はしない。接続後は次の順でページ／フレームを配置する。

### `design/ui-library.pen`

| 領域 | 内容 | STEP |
|---|---|---|
| Tokens / Color | bg.*, text.*, border.*, state.* | 1 |
| Tokens / Spacing & Radius | space.1〜8, radius.* | 1 |
| Tokens / Typography | type.ui/body/meta/heading/mono | 1 |
| Tokens / Layout | header/left/center/right/waveform | 1 |
| Theme / Light & Dark | 同一トークン構造 | 1 |
| Components | AppHeader, StatusBar, Pane*, Button系, Dialog, Toast, Speaker/Timestamp/Boundary, Waveform部品, Partial/Final Text 等 | 1 |

### `design/desktop-asr.pen`

基準フレーム: **1440 × 900 px**。追加検証: 1920×1080、1280×800、約1024px幅。スマホ画面は作らない。

| 順序 | ID | フレーム | 優先度 | STEP |
|---|---|---|---|---|
| 1 | APP-01 | Main Editor / Idle | P0 | 2 |
| 2 | APP-04 | Main Editor / Editing | P0 | 3 |
| 3 | （波形差分） | Waveform sync / independent / selection / boundary | P0 | 4 |
| 4 | APP-15 | ASR Settings / Right Pane | P0 | 5 |
| 5 | APP-02 | Main Editor / Recording | P0 | 6 |
| 6 | APP-03 | Main Editor / Playback | P0 | 6 |
| 7 | APP-05 | Main Editor / Re-recognition | P0 | 6 |
| 8 | APP-06 | Main Editor / Saving | P0 | 6 |
| 9 | APP-07 | Main Editor / Compact | P0 | 6 / 9 |
| 10 | APP-08 | Home / Projects | P1 | 7 |
| 11 | APP-09 | Import Audio | P1 | 7 |
| 12 | APP-10 | Batch Queue | P1 | 7 |
| 13 | APP-11 | Search & History | P1 | 7 |
| 14 | APP-12 | Speaker Library | P1 | 7 |
| 15 | APP-13 | Dictionary Library | P1 | 7 |
| 16 | APP-14 | Settings | P1 | 7 |
| 17 | APP-16 | Dialogs & Menus | P1 | 8 |
| 18 | APP-17 | Error & Recovery | P1 | 8 |
| 19 | FLOW-01〜06 | 主要ユーザーフロー注釈 | P1 | 7〜8 |

**最優先:** APP-01 Main Editor / Idle が確定するまで補助画面の細部へ進まない。

### キャンバス配置方針

- ページ分割案:
  - `00 Overview` … フレーム索引・作業順
  - `01 Design System` … ui-library 参照メモ（または library ファイル本体）
  - `02 Main Editor` … APP-01〜07
  - `03 ASR Settings` … APP-15
  - `04 Secondary Screens` … APP-08〜14
  - `05 Dialogs & Errors` … APP-16〜17
  - `06 Flows` … FLOW-01〜06
- 採用案・比較案・廃案を混ぜない。試作物は別エリアか削除。
- レイヤー名は日本語または意味の明確な英語で統一（例: `Header / StatusBar`）。

## 次のアクション

1. ローカルで `pencil` MCP を接続する（上記解除手順）
2. STEP 0 残り: `desktop-asr.pen` / `ui-library.pen` を pen.dev で作成し、Overview にフレーム索引だけ置く
3. STEP 1: デザイントークンと共通コンポーネント
4. STEP 2: APP-01 Main Editor / Idle
