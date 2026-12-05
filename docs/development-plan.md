# 並行開発計画（UIデザイン × コア実装）

- 文書バージョン: v0.2
- 対応基本仕様: v3.13 / 実装ロードマップ: v0.2 / UI作成指示書: v1.0
- ステータス: §2のD-1〜D-3は推奨案で確定（docs/adr/0001-tech-stack.md）。M0・M1着手済み（§11）。
- 基本仕様が製品動作の正本。本書は作業分担・順序・統合方法だけを定める。

---

## 1. 前提と方針

| 項目 | 現状 |
|---|---|
| リポジトリ | 仕様書のみ（docs/ 4本）。アプリコードなし |
| UI | ローカルのCursor + pen.devで `design/*.pen` を作成中（UI作成指示書 STEP 0〜9） |
| ASR | sherpa-embed-asr（C ABI + C#ラッパー）。静的確認済み、実機検証は未完了（P0-01未完了） |

並行開発の原則:

1. **UIデザインとコア実装を分離する。** pen.dev側は画面・状態表現、コア側はUIフレームワークに依存しないドメイン・保存・ASR・音声処理を作る。
2. **接点は「UI状態契約」に限定する。** 各画面（APP-xx）が表示する状態と許可する操作を、コア側のPresentation State（UIフレームワーク非依存のViewModel相当）として定義し、デザインと実装の両方がこれを参照する（§5）。
3. **UI実装はAPP-01承認後に始める。** UI作成指示書 §13 に従い、デザイン承認前に本番UIコードを全面生成しない。
4. **ロードマップのフェーズ順序と受入基準（AT-001〜025）を維持する。** 本書は担当と順序を加えるだけで、受入条件は変更しない。

---

## 2. 着手前に確定が必要な事項（2026-12-05 推奨案で確定）

| # | 事項 | 推奨案 | 理由 |
|---|---|---|---|
| D-1 | 言語・ランタイム | **C# / .NET 10 (LTS)** | ASRライブラリがC#ラッパーを公式提供しており、Adapterの背後にそのまま置ける（仕様16.36.2）。サイズ一致検査等の既存の仕組みを使える |
| D-2 | UIフレームワーク | **Avalonia UI**（代替: WPF） | 仕様がWindows/macOS/Linuxのキー割当差に言及しておりクロスプラットフォームが前提に見える。Windows専用でよければWPFも可 |
| D-3 | 初期対象OS | Windows 11 x64 を一次対象、他OSは二次 | 仕様16.19.7がWindows Media Foundationに言及。実機検証の対象を絞る |
| D-4 | 実機検証の担当 | ローカルPC（Cursor側） | クラウドのコンテナには音声デバイスがなく、対象OSの実機でもない |
| D-5 | ブランチ運用 | 下記§6 | デザインとコードの競合を避ける |

D-1〜D-3は推奨案どおり確定し、ADR-0001に記録した。

---

## 3. 作業分担

### 3.1 ローカル（Cursor + pen.dev）

- UI作成指示書 STEP 0〜9（`design/` 配下）
- 実機が必要な検証: 録音・再生デバイス（P0-02）、対象OSでのASR実音声ベンチマーク（P0-01の残り）、OSデコーダー対応確認
- デザイン承認後のUIシェル実装（クラウド側と分担してもよい）

### 3.2 クラウド（本セッション側: Claude Code）

UIとデバイスに依存しない層を、テストファーストで実装する。

- ソリューション骨格、CI（GitHub Actions: build + test）、ADRテンプレート
- P1 ドメインモデル・共通基盤
- P4 .vdoc（ZIP Stored・Manifest・Schema・Atomic Save・Revision・Backup・セキュリティ検査）、P0-03のPoCを含む
- P3 ASR Adapter（Fakeエンジンでの契約テスト）、sherpa-embed-asrバインディングとベンチマーク用最小ホスト（Linuxでビルドできる範囲）
- P2のうちデバイス非依存部分（デコーダー抽象、録音ジャーナル、PCM変換、波形Peakキャッシュ）
- P5 編集ロジック（書記素クラスタ編集、構造編集、Undo）
- Presentation State（§5のUI状態契約）
- P8 バッチ（SQLite永続化・回復）、P7 ライブラリ（話者・辞書）のデータ層

---

## 4. ソリューション構成

プロジェクトは各マイルストーンで必要になった時点で追加する（M1時点では Text / Domain / Application とそのテストのみ）。

```text
src/
  DesktopAsr.Domain/          # ID, SamplePosition, Chunk, Segment, SpeakerSpan, 不変条件, 構造編集, Undo
  DesktopAsr.Text/            # Unicode書記素クラスタ単位の編集バッファ
  DesktopAsr.Asr/             # Adapter抽象, 正規化イベント, Job ID/Generation, Partial集約, Fakeエンジン
  DesktopAsr.Asr.SherpaEmbed/ # sherpa-embed-asr C#ラッパー接続（ネイティブ型はここから外へ出さない）
  DesktopAsr.Audio/           # デコーダー抽象, PCM変換, 録音ジャーナル, 波形Peakキャッシュ
  DesktopAsr.Storage/         # .vdoc: ZIP, Manifest, Schema, Migration, Atomic Save, Revision, Backup
  DesktopAsr.Data/            # SQLite: バッチJob, 話者/声紋, 辞書
  DesktopAsr.Application/     # ユースケース, イベントキュー, UIスレッド配送抽象, Presentation State
  DesktopAsr.App/             # UI（デザイン承認後）
tests/
  <各プロジェクト>.Tests/      # 単体テスト
  DesktopAsr.Acceptance/      # AT-xxx をIDで対応付けた受入テスト（実機不要な範囲）
tools/
  AsrBenchHost/               # P0-01 ベンチマーク用最小ホスト
docs/adr/                     # 技術選定記録
design/                       # pen.dev成果物（ローカル側が所有）
```

依存方向: `App → Application → {Domain, Text, Asr, Audio, Storage, Data}`。Domain/Textは他に依存しない。UIはPresentation State経由でのみコアに触る。

---

## 5. UI状態契約（デザインと実装の接点）

pen.devの各フレームとコアのPresentation Stateを1対1で対応させる。デザイン側は「この状態ならこう見える」、コア側は「この状態をこの条件で出す」を担う。

| 画面 | Presentation State（コア側が提供） | 主な仕様根拠 |
|---|---|---|
| APP-01〜07 共通 | `HeaderState`（プロジェクト名・読取専用・共有状態・保存状態・Undo/Redo可否） | 16.20.6 |
| 同上 | `StatusBarState`（録音・入力デバイス・チャンネル・ASR段階・話者識別・保存・警告。**本文テキストを持たない**） | 16.20.6 |
| 同上 | `ChunkListState`（行: 番号・時間範囲・処理状態・代表話者候補。単一話者を確定扱いしない） | 6.1, 16.17.1 |
| 同上 | `TranscriptState`（連続本文、Segment境界、speaker span、Partial/Final区別、未確定編集、選択種別） | 16.20.7〜16.22 |
| 同上 | `WaveformState`（ズーム、同期/独立、再生ヘッド、範囲選択、Chunk境界、仮境界、チャンネル表示） | 16.23, 16.27, 16.28 |
| 同上 | `PlaybackState`（停止/セグメントループ、対象Segment、速度0.5〜5.0、音量0〜100） | 16.21.6, 16.22.4 |
| APP-05 | `RerecognitionState`（3チャンク構成、ロック範囲、進捗＝実測可能時のみ数値） | 7, 16.2 |
| APP-06 | `SaveState`（保存中/成功/失敗、Snapshot世代） | 10.1, 16.7 |
| APP-15 | `AsrSettingsState`（項目ごとに: 値、スコープ＝共通/プロジェクト上書き、実行中変更可否、機能状態＝標準/実験的/モデル依存/未検証） | 16.20.3 |
| APP-10 | `BatchQueueState`（Job状態、段階、個別/全体進捗、不定進捗フラグ） | 16.32, 16.33 |
| APP-17 | `RecoveryState`（状態・影響・保全データ・次の操作） | 16.26 |

運用:
- 契約は `docs/ui-state-contract.md` に項目単位で記述し、pen.devのレイヤー名（例 `Header / StatusBar`）と対応させる。
- デザイン側で仕様にない表示項目が必要になった場合は「デザイン上の仮置き」として契約に追記し、確定仕様と混ぜない。
- 実測不能な進捗・存在しない信頼度は、契約上も型で表現しない（例: 進捗は `Determinate(ratio) | Indeterminate` の判別共用体にする）。

---

## 6. ブランチ・ディレクトリ運用

| 対象 | 所有 | ブランチ |
|---|---|---|
| `design/**` | ローカル（Cursor） | `design/*` 系ブランチ |
| `src/**`, `tests/**`, `tools/**`, `docs/adr/**` | クラウド | `claude/*` 系ブランチ |
| `docs/basic-specification.md` 等の仕様書 | 双方（変更は仕様変更提案として個別PR） | 個別 |
| `docs/ui-state-contract.md` | 双方（レビュー必須） | 個別PR |

- 同じファイルを両側で同時に編集しない。所有外のディレクトリを変更する場合は先に共有する。
- `main` への統合はPR経由。CIがgreenであることを条件とする。

---

## 7. 実施順序とマイルストーン

ロードマップのフェーズ（P0〜P9）に、並行作業の対応を重ねる。

| MS | クラウド（コア） | ローカル（デザイン/実機） | 完了条件 |
|---|---|---|---|
| M0 基盤 | D-1〜D-3のADR、ソリューション骨格、CI、テスト基盤 | STEP 0〜1（トークン・共通コンポーネント） | CIでbuild+testがgreen |
| M1 ドメイン | P1-01/02: ID・Generation・イベントキュー・SamplePosition・Chunk/Segment/SpeakerSpan・不変条件。P5-01の書記素編集 | STEP 2〜3（APP-01, APP-04） | 単体テスト: AT-007/008/009/024相当 |
| M2 保存 | P0-03 PoC → P4-01〜03: ZIP Stored部分読込、Manifest、Schema、Atomic Save、セキュリティ検査 | STEP 4〜5（波形, ASR設定） | AT-012/013相当、ADR記録 |
| M3 ASR | P3-01: Adapter・Fakeエンジン契約テスト。SherpaEmbedバインディングとAsrBenchHost | P0-01実機ベンチ（AsrBenchHostを対象OSで実行） | AT-004/005/006相当、P0-01完了判定 |
| M4 音声 | P2-01/02の非デバイス部分: デコーダー抽象・録音ジャーナル・波形Peakキャッシュ | P0-02実機（録音/再生デバイス） | AT-001/002/003相当 |
| M5 契約 | Presentation State実装、ui-state-contract.md | STEP 6〜9、APP-01承認 | 契約とフレームの対応表が埋まる |
| M6 UI統合 | UIシェル + APP-01（Idle）→ 状態差分 APP-02〜07 | 実装画面とデザインの差分確認 | §12.1 P0受入基準 |
| M7 以降 | P4-04 Revision/Backup、P5-02構造編集、P7、P8、P9 | 補助画面の実装レビュー、実機障害注入 | AT-001〜025 |

M1・M2はUIにもASR実機にも依存しないため、デザイン作業と完全に並行できる。最初に着手するのはここ。

---

## 8. テスト方針

- 受入テストは AT-ID をテスト名に含め、ロードマップ §8 と追跡可能にする。
- 実機依存のテストは `[Category("RequiresDevice")]` / `[Category("RequiresAsrModel")]` 等で分け、CIでは除外、ローカル実機で実行する。
- 障害注入（強制終了・ディスク満杯・アクセス拒否）はファイルシステム抽象を介して単体レベルで先に再現し、P9で実機確認する。
- ASRはFakeエンジンで「コールバックが任意スレッドから来る」「Finalが最大32件で詰まる」「キャンセル後に遅延イベントが届く」を再現する。

---

## 9. リスク

| リスク | 影響 | 対策 |
|---|---|---|
| sherpa-embed-asrがクラウド(Linux)でビルド・モデルロードできない | M3の実エンジン部分が遅れる | Fakeエンジンで契約を先に固め、実機ベンチはローカルで実施 |
| デザインが仕様と乖離 | 実装の手戻り | UI状態契約を先に共有し、デザイン監査（STEP 9）に契約との照合を加える |
| UIフレームワークで縦型波形・連続本文エディターの性能が出ない | M6が遅れる | M5でカスタム描画の小さなスパイク（縦型波形・書記素対応テキスト描画）を先に行う |
| ネイティブCancel APIがない | キャンセル遅延 | 仕様どおりJob ID/Generationによる破棄を基本とする（実装済み前提にしない） |

---

## 10. 直近のアクション

1. §2 D-1〜D-3の決定（ユーザー判断）
2. ADR-0001記録、ソリューション骨格とCI作成（M0）
3. M1: ドメインモデルと書記素編集の実装・テスト
4. `docs/ui-state-contract.md` の初版作成（ローカルのSTEP 2着手前に共有）

---

## 11. 進捗

| MS | 状態 | 内容 |
|---|---|---|
| M0 | 完了 | ADR-0001、.NET 10ソリューション（DesktopAsr.slnx）、共通ビルド設定、xUnit、GitHub Actions CI（Windows/Ubuntu） |
| M1 | 実装済み・レビュー待ち | P1-01（ID・Job世代・順序付きイベント配送）、P1-02（SamplePosition・Chunk/Segment・speaker span・関連の導出・Null Chunk）、P5-01相当（書記素クラスタ編集・未確定編集・Undo/Redo）、Segment分割・結合、Chunk結合。内部表現と仕様解釈はADR-0002 |

M1で単体テストにより確認した受入テスト相当: AT-005（Final直後の編集保護）、AT-006（古い世代の破棄）、AT-007（分割・結合の整合）、AT-008（時間を導出できない操作を確定しない）、AT-009（Unicode編集）。
