# 実装コード計画（UI並行開発対応）

- 文書バージョン: v0.3
- 対応基本仕様: v3.14
- 対応実装ロードマップ: v0.3
- 対応UI作成指示書: pen-dev-ui-design-instructions.md v1.0
- 状態: 採用（2026-12-05）。技術スタック（§2）は docs/adr/0001-tech-stack.md で確定。画面ごとの状態の対応は docs/ui-state-contract.md。
- 基本仕様が製品動作の正本。本書はコード構成・作業分割・UIとコアの契約・並行開発手順を定める。

---

## 1. 目的と前提

ローカルのCursor + pen.devでUIデザインとUIコードを並行して作り、同時にコア（音声・ASR・.vdoc・DB）を実装する。両者が互いを待たずに進めるため、次を最初に固定する。

1. **UIとコアの契約（Contract）**: コマンド・イベント・ViewModelの型。
2. **Mock Backend**: コアが未完成でも、pen.devのフレーム（APP-01〜17）と同じ状態をUIで再現できる模擬実装。
3. **ディレクトリ所有権**: UI担当とコア担当が同じファイルを編集しない構成。

UIは「コアが作った状態を表示し、ユーザー操作をコマンドとして送る」だけとする。Chunk/Segment/時間/話者の正本、Undo、保存、ASRイベントの世代検査はすべてコア側に置く。UI側で仕様上の不変条件を再実装しない。

---

## 2. 技術スタック（ADR-0001で確定）

| 層 | 採用案 | 理由 |
|---|---|---|
| デスクトップシェル | **Tauri 2** | Windows/macOS/Linux対応。WebView利用でElectronよりメモリが小さい（§16.18.11のメモリ効率要件） |
| UI | **React + TypeScript + Vite** | pen.devのDesign→Codeの出力先と一致し、デザインからの移植コストが最小。Cursorでの並行開発に適する |
| UIスタイル | CSS変数（pen.dev Variablesから生成）+ CSS Modules | トークン名（`bg.canvas` 等）をそのままCSS変数へ対応付ける |
| UI状態 | Zustand（購読型ストア） | コアからのイベントを差分適用しやすい。描画単位を細かく分けられる |
| 本文エディター | **CodeMirror 6** を基盤に独自拡張 | 長文の仮想化、Decoration/Widget（話者マーカー・時刻・Segment境界・Partial）、読み取り専用範囲、IME対応 |
| 波形 | Canvas 2D（縦型）＋ コア生成のピークタイル | 音声全体をUIへ渡さない。描画を本文と独立させる |
| コア | **Rust**（Cargo workspace） | C ABIのsherpa-embed-asrをGCなしで直接FFI。コールバック内コピー・スレッド制御を厳密に書ける |
| ASR接続 | bindgenで `asr_c_api.h` からFFI生成。同一プロセス内API | §16.34.8の第一候補。C#ラッパーは使用しない。性能設計は `docs/asr-performance-plan.md` |
| 音声I/O | cpal（録音・再生）、symphonia（デコード）、rubato（16 kHzリサンプル） | P0-02で実測し、不足する形式はOSデコーダーAdapterを追加 |
| .vdoc | zip crate（Stored/Deflate）、serde_json、jsonschema | P0-03でStoredエントリの部分読み込みとAtomic Replaceを実測 |
| DB | rusqlite（SQLite, WAL基本候補） | 設定・辞書・話者参照・バッチJob（声紋本体はライブラリの暗号化声紋ストアが正本、基本仕様16.37.3） |
| 鍵管理 | ライブラリの封印機能（DPAPI / device key）を利用 | 声紋ストアの暗号化はライブラリに任せる。封印できない環境では声紋機能を無効にし、平文へ退避しない |
| 型共有 | ts-rs（Rust構造体 → TypeScript型生成） | 契約の二重定義を防ぐ |
| テスト | cargo test + proptest / Vitest / Playwright / Storybook | 不変条件はproptest、UIはモックシナリオで画面単位検証 |

却下案（ADRに記録する）:
- .NET + Avalonia/WPF: C#ラッパーを直接使えるが、pen.devの出力（Web系コード）を流用できず、UIを二度作ることになる。C#ラッパーのPushPcm配列コピー・GC負荷も測定課題として残る。
- Electron: 実装容易だがメモリ使用量が大きく、§16.18.11の優先順位に反する。

ADR-0001承認前でも、§4の契約とMock BackendはTypeScriptだけで成立するため、UI作業は先行できる。

---

## 3. リポジトリ構成と所有権

```text
desktop-asr-app/
  design/                       # pen.dev成果物（UI担当）
    desktop-asr.pen
    ui-library.pen
    README.md
  apps/desktop/
    src/                        # React UI（UI担当）
      app/                      # 画面ルーティング・画面単位（APP-xx）
      components/               # 共通コンポーネント（ui-library.pen と1対1）
      features/
        editor/                 # 本文エディター（CodeMirror拡張）
        waveform/               # 縦型波形
        chunk-list/             # 左ペイン
        asr-settings/           # 右ペイン
        header/                 # AppHeader + StatusBar
        playback/               # 再生コントロール
        batch/ library/ settings/ search-history/ recovery/
      backend/                  # ★契約境界（共同所有・変更は要レビュー）
        Backend.ts              # インターフェース
        tauriBackend.ts         # 本番実装（Tauri invoke / Channel）
        mock/                   # Mock Backend とシナリオ（UI担当）
      stores/                   # Zustandストア（イベント → UI状態）
      styles/tokens.css         # pen.dev Variablesから生成
    src-tauri/                  # Tauriシェル（コア担当・薄く保つ）
  crates/                       # Rustコア（コア担当）
    domain/                     # ID, SamplePos, Chunk, Segment, SpeakerSpan, 不変条件, 構造編集
    events/                     # JobId, Generation, Sequence, コアアクター, イベントバス
    contract/                   # UIへ公開する型（ts-rsでTS生成）
    audio/                      # 録音ジャーナル, デコーダー, 再生, 読み込み優先制御, ピークキャッシュ
    asr-adapter/                # FFI, コールバックコピー, 正規化イベント, MockAsrEngine
    vdoc/                       # Manifest, Schema, Migration, 安全読込, Atomic Save, Revision
    store/                      # SQLite: 設定, 辞書, 話者参照, バッチJob（声紋はasr-adapter経由でライブラリのストア）
    editing/                    # 本文編集適用, Alignment追従, Undo/Redo
    batch/                      # Jobキュー, リソースガバナー, 成果物公開・回復
    recovery/                   # リカバリジャーナル, 起動時復旧
    app-core/                   # ファサード: Command処理, ViewModel射影
  packages/contract-ts/         # ts-rs生成物（手編集禁止。CIで差分検査）
  tools/poc/                    # P0 PoC（asr-host, audio-io, zip-stored, atomic-replace）
  docs/adr/                     # ADR-0001〜
  .cursor/rules/                # Cursor Agent用ルール（§8）
```

所有権ルール:
- UI担当（ローカルCursor）は `design/`、`apps/desktop/src/`（`backend/Backend.ts` を除く）を編集する。
- コア担当は `crates/`、`apps/desktop/src-tauri/`、`tools/poc/` を編集する。
- `crates/contract/`、`packages/contract-ts/`、`apps/desktop/src/backend/Backend.ts` は共同所有。変更はPR単位で両者が確認し、契約バージョンを上げる。

---

## 4. UI ↔ コア契約（最重要）

### 4.1 構成

> 契約の正本は `crates/contract`（v0.2.0。docs/ui-state-contract.md §3 の提案を反映）。TypeScript の型は `packages/contract-ts/src/generated` に生成する。本節の型は設計時の案で、名前・形が正本と異なる箇所は正本に従う。

```ts
// apps/desktop/src/backend/Backend.ts
export interface Backend {
  /** ユーザー操作。結果は同期的な受理/拒否のみ。状態変化はイベントで届く。 */
  invoke(cmd: Command): Promise<CommandResult>;
  /** 文書・状態イベント（順序保証あり）。 */
  subscribe(handler: (ev: CoreEvent) => void): Unsubscribe;
  /** 高頻度ストリーム（再生位置・入力レベル）。間引き可能。 */
  subscribeStream(handler: (ev: StreamEvent) => void): Unsubscribe;
  /** 波形ピークタイル（バイナリ）。 */
  getWaveformTile(req: WaveformTileRequest): Promise<WaveformTile>;
}
```

- `invoke` は「受理/拒否（理由コード付き）」のみを返す。結果データをUIが組み立てない。
- `CoreEvent` は `docRevision`（単調増加）を持ち、UIは欠番を検出したら `GetDocumentSnapshot` で再同期する。
- Tauri実装ではイベントに `tauri::ipc::Channel`、波形タイルに生バイト（ArrayBuffer）を使い、JSON化を避ける。

### 4.2 ViewModel（コア → UI）

UIへ渡すのは表示用の射影であり、.vdocの内部構造そのものではない。

```ts
type SamplePos = number;               // 整数Sample Position（正本）。秒はUIで表示用に導出
                                       // 2^53未満であることをコア側で検査（48kHzで約5,900年分）
type Id16 = string;                    // [a-z0-9]{16}

interface DocumentView {
  docRevision: number;
  audio: { sampleRate: number; channels: number; totalSamples: SamplePos } | null;
  chunks: ChunkView[];                 // 時間順
  segments: SegmentView[];             // 本文順
  speakers: SpeakerView[];
  locks: RecognitionLock[];            // 再認識中の対象（編集・再生禁止）
}

interface SegmentView {
  id: Id16;
  text: string;                        // 確定本文（改行なし）
  start: SamplePos; end: SamplePos;    // 確定Segmentは必ず有効
  chunkIds: Id16[];                    // 1件以上（M:N）
  speakerSpans: { from: number; to: number; speakerId: Id16 | null }[]; // 書記素オフセット
  language: string | null;
  editProtected: boolean;              // ユーザー編集済み → 後着ASRで上書きされない
  locked: boolean;                     // 再認識対象
}

interface ChunkView {
  id: Id16; start: SamplePos; end: SamplePos;
  isNull: boolean;                     // Null Chunk（音声なし）
  state: 'unrecognized' | 'recognizing' | 'recognized' | 'error';
  representativeSpeaker: { kind: 'single'; id: Id16 } | { kind: 'mixed' } | { kind: 'unknown' };
}
```

Partialは確定データと分離する（§16.20.7）。

```ts
interface PartialView {               // 本文末尾等の挿入先に仮表示。編集不可
  jobId: string; generation: number; anchorAfterSegmentId: Id16 | null;
  text: string;                        // 最新Partialのみ（古いものはコアで集約済み）
}
```

### 4.3 イベント（コア → UI）

| イベント | 内容 | 備考 |
|---|---|---|
| `DocumentSnapshot` | `DocumentView` 全体 | オープン時・再同期時 |
| `DocumentPatch` | Segment/Chunk/Speakerの追加・更新・削除 | 1 Undo単位 = 1 Patch。部分状態を送らない |
| `PartialUpdated` / `PartialCleared` | `PartialView` | 世代検査済みのもののみ送る |
| `FinalCommitted` | 新規Segment ID群 | Patchと同一トランザクション |
| `StatusChanged` | `StatusView`（§4.5） | ステータスバー用。本文を含めない |
| `RecognitionLockChanged` | ロック対象 | 再認識開始・完了・取消 |
| `PlaybackStateChanged` | 停止/ループ中Segment、速度、音量 | |
| `UndoStateChanged` | canUndo/canRedo、ラベル | |
| `SettingsChanged` | ASR設定（既定値/プロジェクト上書きの区別） | |
| `FeatureStates` | 機能ごとの成熟度 | `available / experimental / model-dependent / unverified / unavailable` |
| `Notice` | 警告・エラー・復旧提示 | |
| Stream: `PlaybackPosition` | SamplePos | 高頻度・間引き可 |
| Stream: `InputLevel` | チャンネル別レベル | 高頻度・間引き可 |
| Stream: `RecordingHead` | 永続化済み境界 / 取得済み境界 | 未永続化区間を保存済みと表示しないため両方送る |

### 4.4 コマンド（UI → コア）

| 分類 | コマンド |
|---|---|
| プロジェクト | `NewProject`, `OpenProject`, `Save`, `CloseProject`, `ImportAudio`, `RestoreRevision` |
| 録音・認識 | `StartRecording`, `StopRecording`, `StartRecognition`, `CancelJob`, `RequestReRecognition(chunkIds)` |
| 本文編集 | `CommitSegmentEdit { baseDocRevision, ops: TextOp[] }`（Enter時に1回送る。書記素オフセット基準） |
| 構造編集 | `SplitSegment`, `MergeSegments`, `MoveChunkBoundary`, `ReRecognizeRange`, `MergeChunks`（Chunk の仮境界は UI が持つ） |
| 話者 | `AssignSpeaker`, `RenameSpeaker`, `MergeSpeakers`, `RegisterVoiceprint` |
| 再生 | `SetPlaybackMode('stop' | 'segmentLoop')`, `SetLoopSegment(segmentId)`, `Seek(samplePos)`, `SetRate`, `SetVolume` |
| Undo | `Undo`, `Redo` |
| 設定 | `UpdateAsrSetting { scope: 'app' | 'project', key, value }`, `UpdateUiPrefs`（ペイン幅等） |
| バッチ | `EnqueueBatch`, `PauseBatch`, `ResumeBatch`, `CancelBatchJob`, `RetryBatchJob` |
| 復旧 | `ApplyRecovery`, `DiscardRecoveryLater`, `DeleteRecovery`（自動削除しない） |

拒否理由コード例: `Locked`（再認識対象）, `StaleRevision`, `NoValidTime`（再生不可Segment）, `Saving`（保存中は編集不可）, `InvariantViolation`（構造編集の全体ロールバック）。

### 4.5 StatusView（ステータスバー）

```ts
interface StatusView {
  recording: { state: 'idle'|'starting'|'recording'|'stopping'|'error'; device?: string; channels?: number };
  asr: { state: 'idle'|'loadingModel'|'running'|'cancelling'|'error'; stage?: string; progress: Progress };
  speaker: { state: 'off'|'running'|'error' };
  save: { state: 'saved'|'dirty'|'saving'|'failed'; lastSavedAt?: string };
  batch: { running: number; queued: number; progress: Progress };
  issues: { level: 'warning'|'error'; code: string; message: string }[];
}
type Progress = { kind: 'none' } | { kind: 'indeterminate' } | { kind: 'determinate'; done: number; total: number };
```

実測できない進捗は `indeterminate` を返す（UIで割合を捏造しない）。

### 4.6 UI側だけが持つ状態

コアへ送らない一時状態（Undo対象外、§16.29.3）:
- 未確定編集バッファ（Enter前）。Esc破棄・Enterで `CommitSegmentEdit`。
- スクロール位置、波形ズーム、本文同期/独立モード、自動追従停止状態。
- 文字送り表示キュー（標準20文字/秒）。データ確定とは独立し、遅延時は縮退。
- ペイン幅・折りたたみは `UpdateUiPrefs` で永続化（復元のため）するが、Undo対象外。

---

## 5. Mock Backend とシナリオ

`apps/desktop/src/backend/mock/` に `MockBackend implements Backend` を置き、pen.devフレームと同名のシナリオを用意する。

| シナリオ | 対応フレーム | 内容 |
|---|---|---|
| `idle` | APP-01 | 30分音声、Chunk 40件、Segment 300件、話者3名、複数speaker spanを含む結合Segment |
| `recording` | APP-02 | 入力レベル・RecordingHeadを流し、Partialを不規則な間隔・一括到着で送る。Final後のPatch |
| `playback` | APP-03 | Segmentループ、再生位置ストリーム |
| `editing` | APP-04 | 編集保護済みSegment、後着Finalの拒否 |
| `reRecognition` | APP-05 | ロック中Chunk、キャンセル中ステータス |
| `saving` | APP-06 | 保存中（編集拒否）→ 成功 / 失敗 |
| `largeDoc` | 性能 | 10時間・Segment 2万件（エディター仮想化の確認） |
| `partialStorm` | AT-004 | Partial大量発生（UI滞留の確認） |
| `batch`, `recovery`, `sharedConflict` | APP-10, 17 | |

- 起動: `pnpm dev`（ブラウザ）で `?scenario=recording` 等を指定。Tauri不要。
- Storybookでも同じMockを使い、コンポーネント単位で状態を切り替える。
- 拒否コード（`Locked` 等）もMockで返し、UIのエラー表現を先に作れるようにする。
- Mockはコアの不変条件を実装しない（表示確認用）。正しさの検証はコアのテストで行う。

---

## 6. コア実装計画（ロードマップP0〜P9との対応）

### 6.1 スレッド・アクター構成

```
[cpal入力スレッド] → 録音ジャーナル書込(永続化境界管理) ─┐
                 └→ リサンプル → ASR供給スレッド → PushPcm   │（録音永続化はASR待ちに依存しない）
[ASRコールバック(複数スレッド)] → 即時コピー → mpsc ──────────┤
[デコーダー/再生スレッド] ← 読み込み優先スケジューラー          │
                                                              ▼
                                   [コアアクター（単一書込者）]
                                   Generation検査 / Partial集約 / Final確定
                                   編集適用 / Undo / Snapshot固定 / ジャーナル
                                                              ▼
                                   ViewModel射影 → Tauri Channel → UI
```

- ドメイン状態を変更するのはコアアクターのみ（§16.19.2）。
- 保存はアクターが不変Snapshotを作り、別スレッドで書き出し・検証・原子的公開。保存中に届いたASRイベントは次世代へ適用（AT-011）。

### 6.2 クレート別の実装順

| 順 | クレート | ロードマップ | 主な受入テスト |
|---|---|---|---|
| 1 | `tools/poc/*` | P0-01〜04 | 実測値をADRへ |
| 2 | `domain`, `events`, `contract` | P1-01, P1-02 | 世代遅れ破棄、確定Segmentは有効時間とChunk関連を持つ（proptest） |
| 3 | `app-core`（骨格）+ `src-tauri` + `tauriBackend.ts` | — | MockからTauri実装へ切替でUIが同じ動作 |
| 4 | `audio`（取込・録音ジャーナル・再生） | P2 | AT-001〜003 |
| 5 | `asr-adapter`（MockAsrEngine → 実FFI） | P3 | AT-004〜006, AT-010 |
| 6 | `vdoc`, `recovery` | P4 | AT-011〜015, AT-017〜018 |
| 7 | `editing`（本文・構造・Undo） | P5 | AT-005, 007〜009 |
| 8 | `audio` ピークキャッシュ | P6 | AT-022〜023 |
| 9 | `store`（辞書・話者参照）、`asr-adapter`（声紋ストア連携・Backup） | P7 | AT-016 |
| 10 | `batch` | P8 | AT-019〜021 |

`MockAsrEngine` は録音済みのイベント列（Partial/Final/Speaker、遅延・一括到着・キャンセル後の遅延到着を含む）を再生する。実ライブラリのビルド前でもP3のロジックとAT-004〜006を試験できる。

### 6.3 本文編集のデータ表現

- Segmentテキストは書記素クラスタ列として扱い、UIとの位置のやり取りは書記素オフセットで統一（UIは `Intl.Segmenter`、Rustは `unicode-segmentation`）。
- Alignmentは文字ごとに `Option<(SamplePos, SamplePos)>` を持つ別配列とし、挿入文字はNone、削除文字は該当要素のみ削除（§16.21.2, §16.34.6）。比例配分しない。
- `CommitSegmentEdit` は複数Segmentにまたがる削除を含み得る。コアで1トランザクション・1 Undo単位として適用し、空Segmentを削除する。

---

## 7. UI実装計画

### 7.1 進め方（UI作成指示書 §13 と整合）

1. **デザイン期間（pen.dev）**: APP-01 Idle → 状態差分（APP-02〜07, 15）→ 補助画面。この間コード側は §5 のMockとトークン基盤のみ作る。
2. **トークン確定後**: pen.dev Variables → `styles/tokens.css`。命名は `--bg-canvas` 等、トークン名の `.` を `-` に置換。デザインとコードの同期は手動（自動双方向同期ではない）で、差分を確認してから反映。
3. **共通コンポーネント**: ui-library.pen のコンポーネント名と同名でStorybookへ登録（AppHeader, StatusBar, PaneResizer, …）。
4. **APP-01実装**: Mock `idle` で表示 → `editing` → `recording` → `reRecognition` → `saving`。
5. **補助画面**: APP-08〜17。

### 7.2 機能別の実装要点

| 機能 | 要点 |
|---|---|
| レイアウト | 3ペイン（18/62/20%）、各ペイン独立折りたたみ・幅調整・プリセット、キーボード操作可能なPaneResizer |
| 本文エディター | CodeMirror 6。Segment境界・話者マーカー・時刻はDecoration（選択・コピー対象外）。Partialは読み取り専用Widget。Enter確定/Esc破棄のキーマップ。未確定中は別Segment移動を抑止。貼付は改行除去 |
| 文字送り | Partial/Finalの新規文字を20文字/秒で表示するアニメーション層。データは即時反映済みで、表示だけ遅れる。滞留時は一括表示へ縮退 |
| 縦型波形 | Canvas。ピークタイルのLOD選択、再生ヘッド、範囲選択、Chunk境界（実線+ハンドル）/Segmentマーカー（点線等、色以外で区別）。直接操作で独立モード→「本文に同期」ボタン |
| 左ペイン | 仮想化リスト。代表話者は single/mixed/unknown を区別表示 |
| 右ペイン | 設定スキーマ駆動のフォーム。既定値/上書きの表示、FeatureStatesによる実験的・未検証バッジ |
| ステータスバー | `StatusView` の優先度順表示。本文を表示しない。進捗は `Progress` の種類どおり |
| ショートカット | 単一のキーマップ定義（OSでCtrl/Cmd切替）。設定画面の一覧もここから生成 |

---

## 8. Cursor（ローカル）での並行作業ルール

`.cursor/rules/` に次を置き、UI作業中のAgentがコアや仕様を変更しないようにする。

- `ui.mdc`（`apps/desktop/src/**`, `design/**` に適用）
  - 基本仕様v3.14とUI作成指示書を正本とする。
  - ドメイン不変条件・Undo・世代検査をUIで実装しない。必要なデータはContractへ追加提案する。
  - `packages/contract-ts/` は生成物のため編集しない。
  - 新しい状態はMockシナリオとStorybookストーリーを必ず追加する。
- `contract.mdc`（`crates/contract/**`, `backend/Backend.ts`）
  - 変更時は契約バージョンを上げ、Mockと `tauriBackend.ts` を同時に更新する。

ブランチ運用:
- UI: `ui/<画面ID>-<内容>`（例: `ui/app-01-editor-layout`）
- コア: `core/<クレート>-<内容>`
- 契約: `contract/<内容>`（両者レビュー必須）
- `main` へはCI（cargo test / clippy / vitest / 型生成差分なし / Playwrightシナリオ）通過後にマージ。

---

## 9. マイルストーンと同期点

| M | 内容 | UI側 | コア側 | 完了条件 |
|---|---|---|---|---|
| M0 | 骨格 | Vite+React雛形、Backend.ts、Mock `idle`、Storybook | Cargo workspace、Tauriシェル、ADR-0001 | `pnpm dev` と `pnpm tauri dev` が起動 |
| M1 | 契約v0.1 | APP-01デザイン確定 | P0-01〜03 PoC、`domain`/`events`/`contract` | ts-rs生成型でMockがビルドできる |
| M2 | 静的表示 | APP-01実装（Mock） | .vdoc読込（最小）→ `DocumentSnapshot` | 実.vdocサンプルをAPP-01で表示 |
| M3 | 録音・認識 | APP-02/05、文字送り | 録音ジャーナル、asr-adapter（Mock→実FFI） | 実マイク→Partial/Final表示、AT-002/004/006 |
| M4 | 編集・保存 | APP-04/06、エディター確定操作 | editing、Atomic Save、Undo、recovery | AT-005/007〜009/011/012 |
| M5 | 再生・波形 | APP-03、波形操作 | 再生、ピークキャッシュ | AT-022/023 |
| M6 | 設定・ライブラリ | APP-12〜15 | store（辞書・話者参照）、声紋ストア連携、英語モデルのロード切替 | AT-016 |
| M7 | バッチ・復旧 | APP-10/17 | batch、起動時復旧 | AT-019〜021 |
| M8 | 堅牢化 | アクセシビリティ・キーボード完結 | 障害注入・性能測定 | リリース判定（ロードマップ§9） |

同期点は各Mの開始時に契約差分を確認する1回のみとし、それ以外はMockを介して独立に進める。

---

## 10. 最初に着手する作業

1. ADR-0001（技術スタック）を承認する。
2. M0: リポジトリ骨格、`Backend.ts`、契約v0（本書§4をTS型として記述）、Mock `idle` シナリオ。
3. 並行して、ローカルCursorでpen.dev APP-01 Idleのデザイン（UI作成指示書STEP 0〜）。
4. コア側でP0-01（ASR最小ホスト・実測）に着手。

## 11. 未確定事項（実装・検証で確定）

- 未確定編集バッファ（Enter前）をリカバリジャーナルの対象に含めるか。現案はUIローカル保持で、ジャーナル（§16.26.3）は確定済み・未保存の編集を対象とする。製品動作に関わるため、含める場合は基本仕様へ反映する。
- CodeMirror 6でspeaker span境界・書記素単位の操作要件をすべて満たせるかを、M2前に小さな検証で確認する。満たせない場合は独自エディターへ切り替える。
- WebView上の再生位置表示と実音声出力の遅延差（P0-02で測定）。
- 波形ピークタイルの粒度・LOD階層（§16.34.10、実測で確定）。

---

## 12. 進捗

| 日付 | 内容 |
|---|---|
| 2026-12-05 | 技術スタックを確定（ADR-0001）。旧案（C#/.NET + Avalonia）で実装したドメイン層は Rust へ移植予定（ADR-0002 の仕様解釈は引き継ぐ） |
| 2026-12-05 | 画面状態の対応表 v0.1（docs/ui-state-contract.md）。§4 の契約への追加・修正提案を含む |
| 2026-12-05 | 旧案のドメイン層を Rust へ移植（crates/domain, crates/editing, crates/events）。C# のコードを削除し、CI を cargo fmt / clippy / test（Windows・Ubuntu）へ切り替え |
| 2026-12-05 | 契約 v0.2.0（crates/contract → packages/contract-ts）、コアの骨格（crates/app-core: コマンド処理・差分・コアアクター）、Tauri アプリの土台（apps/desktop: Backend インターフェース、Tauri 実装、Mock の idle シナリオ、骨格確認用の仮画面）。CI に frontend（型検査・Vitest・ビルド）を追加 |
| 2026-12-05 | P0-01 ASR接続の試作（tools/poc/asr-host）。Rust から C ABI を実行時読み込みで呼び、ABI照合・スレッド・イベント種別・再入拒否・parallel_workers 1/3・停止手順・機能の配線を Linux コンテナで確認（docs/asr-integration-assessment.md v0.3 §8）。対象 Windows 機での計測は残る |
| 2026-12-05 | ASR Adapter（crates/asr-adapter）: エンジン専用スレッド、PCM のまとめ供給、Partial の最新値配送、世代による即時取り消し。asr-bench で設定を総当たりし、`asr_pool_threads=1` で CPU を半分以下にする採用値を決定（docs/asr-performance-plan.md v0.3 §12） |
| 2026-12-05 | ONNX Runtime 1.28.2（sherpa-onnx v1.13.8）でライブラリを再ビルドし再計測。話者埋め込みの高速経路が有効になることを確認。配布物に ORT 1.24 以降と CAM++ 分割モデルを含める方針（§12.5） |
| 2026-12-05 | Adapter をコアと Tauri につないだ。コアアクターが音声の取り込み・認識 Job・取り消しを受け持ち、Final を Chunk（パディング込み）＋ Segment（発話区間、決められなければ Chunk 精度）として文書へ確定、`raw_text` の文字時刻を表示本文へ対応づける。Partial は世代検査して送る。Tauri は `SHERPA_EMBED_ASR_LIB` / `SHERPA_EMBED_ASR_ROOT` からライブエンジンを裏で起動する。実ライブラリでの通し試験（app-core `live_asr`）で確認 |
| 2026-12-05 | P2 `audio` クレート: 録音ジャーナル（追記専用、ブロックごとの CRC、`fsync` による永続化境界、書き込み失敗時は音声をメモリに保持して再試行、復旧で壊れた末尾を切り詰め）、rubato の FFT リサンプラによる 16 kHz mono 変換（遅延を除去して時間軸をそろえる）、cpal のマイク取得（コールバックはリングバッファへ入れるだけ）、録音スレッド（ジャーナルと ASR 供給を分離）。コアに StartRecording / StopRecording を接続し、取得済み・永続化済み境界と永続化の失敗を状態に出す。録音中の Final は録音のサンプル位置で文書へ確定。取り込みは任意のサンプルレートに対応 |
| 2026-12-05 | P2-03 再生: 音声ファイル（symphonia）と録音ジャーナルの任意位置読み出し、速度変更・ループ範囲つきの再生器（専用スレッド、cpal 出力はリングバッファ経由で溜まり分を確実に捨ててから切り替え）。コアは本文キャレットの Segment をループし、編集で範囲が変われば位置を保って差し替え、Segment が消えたら止める。契約 v0.3.0（`PlaybackStateChanged`）。取り込み音声の認識はファイルから逐次読み・リサンプルして供給し、全体をメモリに読み込まない（AT-001）。速度変更で音程も変わる点、録音中の再生は未対応 |
| 2026-12-05 | ASR ライブラリ更新（7e77aa4: セッション音声の再確保修正、デコード結果を複製せず渡す、声紋ストアのプロセス間ロック）を再確認（ABI 不変、試作ホスト・実ライブラリ試験とも成功）。Adapter の `decode_file` を複製なしに変更。声紋ストア（APP-12, 16.37.3）を Adapter（`VoiceprintStore`）・コア（専用スレッドで 1 つずつ実行、BUSY・開けないストア・暗号化不可の扱い）・契約 v0.4.0（`VoiceprintsChanged` と登録・改名・切り替え・削除のコマンド）・Tauri（エンジンと同じストアを開く）へ組み込んだ |
| 2026-12-05 | ASR ライブラリ 82f6c2f を再確認（ABI 不変）。P3-02 再認識: 前・対象・後の 3 区間の決定（短い区間の拡張、端をまたぐSegmentの包含、音声の端は Null）と結果による一括置換を domain に、ロック（編集・Undo・再生の拒否、表示）・Partial/Final の保留・取り消し/失敗時の保持・1 つの Undo 単位をコアに実装。範囲の音声だけを認識器へ渡す（ファイルは範囲読み出し）。契約 v0.5.0（`ReRecognizeRange`）。再認識はライブ用エンジンが空いているときだけ使い、話者は未割り当て（ADR-0002 I-11〜I-13） |
| 2026-12-05 | P0-03・P4-01〜P4-03 `.vdoc`（crates/vdoc, ADR-0003）: Manifest（エントリごとの大きさ・SHA-256）と版 1.0 の JSON、原本音声の無圧縮格納とコンテナ内の位置からの直接デコード（`audio::AudioSource`）、安全な読み込み（パス・重複・暗号化・圧縮方式・圧縮率・件数・大きさ・CRC・チェックサム・JSON の深さ・参照整合性、上限は `Limits` に集約）、知らない項目・エントリの保持、同じフォルダの一時ファイル → 読み直し検証 → `rename` による原子的保存と外部更新の検出。コアに新規・開く・保存・別名保存・閉じる（保存は不変の写しを別スレッドで書く、保存中の編集は `Saving`、保存中の Final は次の保存へ、未保存の破棄は `UnsavedChanges`）。契約 v0.6.0 |
| 2026-12-05 | P4-04 保存履歴・バックアップ・回収（ADR-0003 §5〜§7, .vdoc 版 1.1）: 保存のたびに文書の JSON 一式を Revision として記録（同じ中身のファイルは共有、各 Revision は単独で復元可能、最大 10 件で戻した基点と親を残す枝刈り、親の切れた参照は残さない）、Revision へ戻すと次の保存の親になる。アプリ管理領域へのプロジェクトバックアップ（.vdoc の完全な複製、作成後に大きさ・SHA-256・.vdoc の全検査、検証後に古い世代を削除、容量不足時のみ最古の検証済み世代を先に削除、30 分周期と終了時、変わっていなければ作らない）と、検査してからの復元（置き換え前のファイルを別名で保全）。保存の目印による起動時の一時ファイル検出・検査・別名での回収・利用者の操作による削除。契約 v0.7.0。暗号化 DB（声紋ストア）のバックアップは未実装 |
| 2026-12-05 | P5 の仕上げと P6 のコア側（ADR-0002 I-14, ADR-0004）: `MergeChunks` を結合と再認識の 1 つの Undo 単位に（音声認識が使えないときは構造だけ）。波形の表示用ピーク（`audio::PeakIndex`: チャンネル別の最小・最大を 16 bit で持つ 4 倍ずつの段、要素数の上限で長時間・多チャンネルでもメモリを抑える、統合はチャンネル間で最も外側）を音声が替わるたびに別スレッドで作り、アプリ管理領域へ識別情報つきでキャッシュ。表示範囲の問い合わせ `RequestWaveform` と Stream `WaveformPeaks`。契約 v0.8.0。本文編集のカーソル・選択・未確定バッファは UI 側（Cursor）の担当 |
| 2026-12-05 | P7 の ASR 設定と辞書（ADR-0005）: アプリ管理 DB（`crates/store`, SQLite・WAL。壊れた・新しい版の DB は作り直さず、メモリ上で動かして保存できないことを知らせる）に、英語認識（既定は無効）・正文化（既定は有効）・ホットワードと、共通辞書・追加辞書を保存。エンジンはコアが設定を読んでから作り（`EngineFactory`）、英語認識・正文化・辞書が変わると録音・認識の後に作り直す（古いエンジンは別スレッドで解放、新しい設定で準備に失敗したら前に動いた設定へ戻す）。ホットワードは実行中のエンジンへそのまま反映し、モデルが書けない語を知らせる。英語モデルは `asr_languages` で読み込み、無効にすると作り直しで解放。契約 v0.9.0。実ライブラリで辞書・ホットワード・他言語モデルの読み込み・作り直し後の認識を確認（英語モデルは手元に無く、同じ形の日本語モデルで代用）。プロジェクトの上書き・追加辞書の選択は後続 |
| 2026-12-05 | P7 のプロジェクト設定（ADR-0005 §5, .vdoc 版 1.2）: 英語認識・正文化のプロジェクトでの上書き（`SetProjectAsrSetting`、`null` で共通の値へ）と追加辞書の選択（`SetProjectDictionaries`、参照だけを .vdoc に保存、この PC に無い辞書は使わないが参照は残す）。エンジンは実際に使う値と、共通辞書＋選んだ追加辞書の順にまとめた辞書で作り、プロジェクトを開く・新しくすると作り直す。契約 v0.10.0 |
| 2026-12-05 | P7 の話者識別と既知話者（ADR-0005 §6）: 話者識別の ON/OFF（アプリ共通とプロジェクトの上書き、エンジンの作り直しで反映。声紋ストアがあれば声紋照合つき）と、プロジェクトの既知話者の範囲（`SetProjectKnownSpeakers`、.vdoc に参照を保存、範囲外の人と識別された発話には話者を付けない）。認識モード・主言語は理由を ADR-0005 §10 に記録して実装しない。契約 v0.11.0 |
| 2026-12-05 | P7 の修正からの用語の候補（ADR-0005 §7, 16.19.6）: 本文の修正を確定すると、変わった所を漢字・カタカナ・英数字の語まで広げて `TermSuggested` で提案（ひらがな・記号の直しや既知の語は除く）。登録はユーザーの `AddDictionaryTerm`（誤記は別名に）だけで、自動では学習しない。候補を出すかは `suggestTerms` 設定。契約 v0.12.0 |
| 2026-12-05 | P7 の設定のインポート／エクスポート（ADR-0005 §8, 16.19.8）: ASR 設定・ホットワード・辞書を JSON で書き出し、取り込みは全体を確かめてから 1 つのトランザクションで消さずに合わせる（辞書は名前で合わせて語を足す）。声紋・プロジェクトの設定は含めない。拒否コード `FileAccess` を追加。契約 v0.13.0 |
| 2026-12-05 | P7 のアプリ管理 DB のバックアップ（ADR-0005 §9, 16.18.10・16.19.14）: `VACUUM INTO` の複製を検査し、ASR ライブラリの封印（DPAPI など）で暗号化して 7 世代まで保つ。起動時・1 日ごと・終了時・手動で作り、復元は今の DB を退避して失われる辞書・語を知らせる。起動時に DB が壊れていれば新しい世代から自動で戻す。暗号化できない環境では作らない。契約 v0.14.0 |
| 2026-12-05 | AT-016 声紋ストアのバックアップ（ADR-0005 §10）: 暗号化済みのストアを復号せずに写す端末用の世代（鍵は写さない、起動時・変更後・手動、変わらなければ作らない）と、エンジンの設定パックをパスフレーズで封印する別 PC 移行用の世代を、種類ごとに 7 世代まで保つ。復元は今のストアを退避してから置き換え、開けなければ元へ戻す。パスフレーズ用はエンジンに取り込ませ、この PC の鍵で暗号化し直す。一般の書き出しは作らない。実ライブラリで別の鍵への移行を確認。契約 v0.15.0 |
| 2026-12-05 | P8 バッチ文字起こし（ADR-0006）: `batch` クレート（Job の SQLite 永続化 `batch.db`・入力の同一性・一時成果物の検証とハードリンクでの上書きしない公開・起動時の照合による冪等な回復）と、app-core の実行（Job ごとのエンジンと画面とは別のコアで文書を組み立て、.vdoc に保存して公開。1 件ずつ。録音・画面の認識中は実時間の速さに縮退し、画面のエンジンが遅れたら待機）。一時停止・取り消し・再試行・入力の再指定・一覧から外す。終了時は中断と記録し、次の起動で先頭から自動で再実行。障害注入の試験で AT-019・AT-020、優先制御の試験で AT-021。契約 v0.16.0 |
| 2026-12-07 | 確定後の自動置き換えと提案（ADR-0007, 16.37.2）: ライブラリの正文（`NORMALIZED`）・文脈補正（`CORRECTION`）を、確定と同じ `t0_unix`/`t1_unix` で Segment に結びつける。未編集で機械の文のままなら変わった範囲だけ置き換え（1 Undo 単位、時刻と話者は保つ、編集済みにしない、`autoReplaced`）、それ以外・採用されていない補正・同音語は `suggestions`（本文の変化に追従して位置を求め直す）。`ApplySuggestion`（利用者の編集）・`DismissSuggestion`。ロック中の Segment には何もしない。契約 v0.17.0（U1・U2 を決定、U3 は当面 Segment 単位）。受入: AT-004（Partial の大量発生でも配送は最新だけ・Final は全件順序どおり, `asr-adapter` の配送の試験）、AT-024（確定の壁時計が戻っても文書の時間は音声の位置）。AT-018 の試験で、開いた .vdoc の音声を共有先から読んでいるため共有先が消えると別の場所へも保存できないことが分かった（下の行で対応）。再認識した Segment への正文・補正は後続 |
| 2026-12-07 | AT-018 共有先の切断（ADR-0003 §7.1, 16.18.7）: .vdoc を開いたとき・保存した後（保存スレッド）に、音声をアプリ管理領域の `cache/audio/<SHA-256>.<拡張子>` へ SHA-256 を検証して写し、そこから読む。共有先が切れても手元の別の場所へ保存できる。写せなければ .vdoc から直接読み `audioCacheFailed` で知らせる。14 日使っていない写しは消す |
| 2026-12-07 | 契約の空き（契約 v0.18.0）: 既存の Chunk 境界を動かす `MoveChunkBoundary`（動かす前の境界を無いものとして前・2 つの Chunk を再認識, `domain::recognition::plan_recognition_moving`、1 秒未満・隣が無い・動いていないものは拒否、1 Undo 単位）。Chunk の仮境界は UI が持つ（`PreviewChunkBoundary` は設けない）。残った録音の復旧（ADR-0003 §7.2）: 録音の置き場の既定をアプリ管理領域へ、保存の成功後に録音ファイルを片付け、起動時に残ったものを検査して `RecoveriesChanged`、`ApplyRecovery`・`DiscardRecoveryLater`・`DeleteRecovery` |
| 2026-12-07 | 自動保存と共有 .vdoc の編集ロック（契約 v0.19.0, ADR-0008）: `SetAutosaveInterval`（10〜120 分、既定は無効、設定 `save.autosaveMinutes`）、`BackupsView.autosaveMinutes`。`.vdoc.lock`（PC・ユーザー・PID・実行 ID）を新規作成で取り、ほかの PC・確かめられないものは読み取り専用（`ProjectView.readOnly`、編集・上書き保存は `Locked`、別名保存で編集できる）。同じ PC の終わったプロセスのものは取り直す |
| 2026-12-07 | 未保存の編集のリカバリジャーナル（契約 v0.20.0, ADR-0009）: 未保存の変更があれば 5 秒ごとに文書の写し（音声なしの .vdoc と情報の .json）をアプリ管理領域 `recovery/` へ。保存・切り替え・閉じたら消す。起動時に `RecoveriesChanged`（`kind: edits`）、`ApplyRecovery` は元の .vdoc が基準 Revision のままなら重ね、違えば新しいプロジェクトとして開く |
| 2026-12-07 | 実機スモーク（`tools/e2e`, tauri-driver）と障害注入（P9, `tests/fault_injection.rs`）: Segment 全文の置換が `NoTargetSegment` になる不具合を修正（ADR-0002 I-1 見直し）。認識の供給中にエンジンが panic すると Job が終わらず認識中のまま止まる不具合を修正（`catch_unwind` で失敗として終える）。書けない保存先が「読み取り専用」の `Locked` になっていたのを `FileAccess` に（`lock::Acquired::Unwritable`）。モデルの読み込み失敗・エンジンのエラーで確定済みの本文を失わず保存できることを確認。保存のディスク満杯は未試験（容量制限した FS が要る） |
| 2026-12-07 | 長時間音声の性能（`docs/performance.md`: 60 分を RTF 0.034、コア RSS 最大 1.22 GB、保存 1.1 秒、音声の SHA-256 一致）。復旧の履歴（16.26.4, 契約 v0.21.0）: 復旧したものを保存した Revision に注記（`Revision.note`・`RevisionView.note`、録音・編集の復旧元と順序番号・基準 Revision）。AT-025: アプリ DB の版を上げるときは移行前のバックアップ（`app.db.pre-v<n>.bak`, `VACUUM INTO`）を作ってから 1 トランザクションで移行し、失敗しても元の版のまま・バックアップは消さない。新しい版の DB は開かず変えない |
| 2026-12-07 | 配布の準備（`docs/distribution.md`）: ONNX Runtime 1.28.2 へ更新（1.23 では話者埋め込みが無効だった）。環境変数が無ければ同梱の `asr/` を使う、`tools/package/stage-asr.sh`・`tauri.asr.conf.json` で .deb に同梱（213 MB）、入れた .deb で実機スモークが通る。Tauri の Rust 側を 2.13 に上げて npm 側とそろえた。外部送信の検査 `tools/check-no-network.sh` |
| 2026-12-08 | Windows 配布（NSIS をクロスで作成, `docs/distribution.md`）。同梱は使うモデルだけ（`tools/package/asr-files.txt`）、診断のログ（`logs/desktop-asr.log`）。最近開いたプロジェクト（APP-08, 契約 v0.22.0）: `RecentProjectsChanged`・`ForgetRecentProject`・`RefreshRecentProjects`、アプリ管理 DB の設定に最大 20 件、状態（利用可能・読み取り専用（他の PC が編集中を含む）・アクセス不可）を一覧を出すたびに調べる |
| 2026-12-08 | UI をデザインに合わせ直す（コア側が担当）: ファイル選択はネイティブのダイアログ（`choose_paths`、e2e は `DESKTOP_ASR_PATH_PROMPT` で入力欄）。編集画面（APP-01）は 1 行のヘッダー・状態バー、文字起こしの左に話者・時刻の欄、見出しに録音・文字起こし・ループ再生・速度・音量、チャンク一覧（検索・状態の絞り込み）、波形（時刻目盛り・左右対称・表示範囲、1 秒 18px で縦スクロール）、認識設定（基本／詳細、表示は日本語）。ホーム（APP-08）は左のナビ・3 つの入口・最近開いたプロジェクトの表（開く・閲覧する・場所を確認・一覧から外す）。保存履歴とバックアップはホームの折りたたみへ |
| 2026-12-08 | インストール不要版（ZIP, `tools/package/pack-portable-windows.sh`・`pack-portable.ps1`）。実行ファイルの隣に `data` があればデータ・WebView のデータ・声紋ストアをそこへ置く（主のウィンドウはコードで作り `data_directory` を渡す） |
| 2026-12-09 | 共有 .vdoc ロックの根本改修（ADR-0008）: stale 判定後の unlink 競合を廃止し、projectId ごとの OS advisory lock を永続ファイルで保持。ロックファイルは文書ディレクトリの 1 階層上の `.vdoc-locks/` に置き、文書フォルダ移動・共有先切断を妨げない。ロック照会は `project.json` の ID のみ軽量読込し、音声データ全体を走査しない。同一実行はハンドル共有、旧版の隣接ロックは安全側で読み取り専用にする。 |
| 2026-12-08 | ASR ライブラリを `0b1f308` へ更新（`docs/asr-library-features.md`）: `AsrEvent.lost_head_sec`（256 バイト、欠けたら知らせ `asrLostHead`）、Windows の ASR 一式・インストーラ・ZIP を作り直し。リファクタ: `actor.rs` を `project_io`・`recording`・`voiceprints` に分割（1408 → 約 860 行）、UI の `onCommand` を `Promise<CommandResult>` に揃え拒否の判定の重複を削除、`ProjectCare`・`PlaybackControls` を分離 |

単体テストで確認済みの受入テスト相当: AT-011（保存の境界の後に届いた Final は次の保存へ）, AT-012（保存の途中で失敗・強制終了しても既存の .vdoc を変えず、残った一時ファイルを検査して別名で回収できる）, AT-014（Revision の復元・枝刈りで参照切れなし）, AT-015（検査してからバックアップを復元し、復元後に開ける）, AT-013（不正な ZIP を安全に拒否し原本を変えない）, AT-017（外部で更新された .vdoc を上書きしない）, AT-004（Partial の大量発生で配送を間引き Final を欠かさない）, AT-010（再認識中は対象だけロックし範囲外の編集・再生は続けられる）, AT-023（Segment ループ中に移ると新しい Segment の先頭から）, AT-018（共有先が切れても手元の音声の写しから別の場所へ保存できる）, AT-024（システム時計が変わっても音声の位置は変わらない）, AT-001（取り込み音声を全体読み込みせずに認識へ供給）, AT-002（強制終了後に最終永続化境界まで復旧、書きかけ・破損ブロックの破棄）, AT-003（書き込み失敗時に取得済み音声を保持し再試行、失敗通知）, AT-005（編集中のFinal保持）, AT-006（世代管理）, AT-007（異なる話者の結合）, AT-008（分割時刻を決められない場合）, AT-009（書記素単位の編集）, AT-016（声紋ストアのバックアップ: 封印状態の維持・鍵を写さない・同じ PC での復元・別の鍵の拒否・パスフレーズのバックアップからの別の鍵への復元。最後は実ライブラリでも確認）, AT-019（公開の各段階での強制終了から、重複・上書きなしに Job と成果物を照合して回復）, AT-020（完了した Job は再起動後も再処理・上書きしない。成果物が無ければ完了扱いにしない）, AT-021（録音・画面の認識中はバッチを実時間の速さに縮退し、画面のエンジンが遅れたら待機、終われば元の速さへ）。
