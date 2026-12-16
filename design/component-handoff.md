# 共通コンポーネントとデザイントークン

デザインから実装へ引き継ぐ基準。操作の仕様は基本仕様 **v3.14**、
画面状態はリモートの [`ui-state-contract.md`](../docs/ui-state-contract.md)、
型の正本は `crates/contract` → `packages/contract-ts`（契約
**v0.2〜v0.16** 相当の生成型。リモート Claude ブランチ参照）。部品の外観・変数は `ui-library.pen` の `Library` を
正本とし、`desktop-asr.pen` の `90 Local Components` は画面用の
ローカル参照とする。両ファイルのトークン50件は名前・型・値・テーマが
一致する。コア実装（`crates/`・契約生成・`apps/desktop` の Backend）
はデザイン作業では変更しない。

## トークン

- **色**：`bg.*`、`text.*`、`border.*`、`state.*`、`focus.ring`。
  `mode: light / dark` で切り替える。同じ色値でも、選択・再生・
  キーボードフォーカスのように役割が異なる変数は分けて使う。
  録音・エラー・ロックなどは、色に加えて文言または形でも区別する。
- **文字**：UI・本文・メタ情報・小見出しは `Noto Sans JP`、
  タイムスタンプ等の等幅表示は `Noto Sans Mono`。基準サイズは
  UI 13、本文 17、メタ 12、小見出し 14、等幅 12 px。
  本文の行高は1.7倍。画面タイトル等の個別サイズとは区別する。
- **余白・角丸**：`space.1`～`space.8` は順に
  4 / 8 / 12 / 16 / 20 / 24 / 32 / 40 px。
  `radius.sm` / `md` / `lg` は 2 / 4 / 8 px。
- **画面寸法**：`layout.header.height` 44 px はタイトル行のみ。
  `layout.status.height` 32 px を合わせた固定領域は 76 px。
  `layout.left.width` 259（チャンク・発話）、`layout.right.width` 288
  （波形）は1440 px幅の標準。左右とも「狭い・標準・広い」
  （左 220 / 259 / 340、右 240 / 288 / 400）と境界のドラッグで変えられ、
  この PC に保存する。`layout.waveform.width` は廃止（v2.9 で波形は
  右ペインへ移った）。
  `layout.center.minWidth` 640 px は中央ワークスペースの下限で、割るときは
  右、次に左を自動で畳む（保存しない）。
  実際の折りたたみ閾値や DPI での表示は実装後に検証する。

## 採用する部品名と状態

> **v3.0 改訂（2026-12-16, 実装 main）**: 編集画面はテキストエディタ風に簡素化した（`docs/editor-simplification-plan.md`）。
> 左右のペインと波形ビューを廃止し、`PaneResizer`・`ChunkLiveSummary`・`EditAssistPane`・`Waveform`・`ChunkList` などは削除した。
> 代わりの部品: `Timeline`（縦タイムライン、話者色の帯・凡例・拡大・チャンク境界のつまみ）、`LeaderLines`（帯から本文への引出線）、
> 段落表示の `Transcript`（段落頭の `名前 : `、`SpeakerNameEditor` で名前欄の話者変更）、`CaretMenu`（キャレット位置のメニュー）と
> その中身の `SpeakerMenu`（Alt+S）・`QuickActions`（Alt+Enter, `SegmentActions` を含む）、`FindBar`（Ctrl+F）。
> 以下の「ヘッダー・ペイン」「本文・波形」の記述のうち、ペインと波形に関するものは v2.x の記録として残す。

以下は pen.dev の部品名。括弧内は代表的な使い分け。

- **ヘッダー・ペイン**：`AppHeader`、`StatusBar`、`PaneHeader`、
  `PaneResizer`。`StatusBar` の見本は `idle` / `recording` /
  `recognizing` / `saving` / `error`。加えて契約どおり
  `engines.live` の `preparing`（認識準備中・不定進捗）、
  `persistence` 失敗、`limitedByMemory` をラベルで区別する。
  優先度は音声保全障害 > 保存失敗 > エラー > 録音 > ASR > 保存 >
  その他。録音・認識・保存を単一の排他状態に統合しない。
  `PaneResizer` は `default` / `hover` / `focused`
  （実装: `components/PaneResizer.tsx`。←/→ 16 px、Home・ダブルクリックで標準幅）。
  `SettingsPanel`（歯車のオーバーレイ、基本・詳細の切替）、
  `InfoTip`（i アイコンで説明の吹き出し。注意は warn 色）、
  `ChunkLiveSummary`（左ペイン上部の今の認識）を v2.9 で追加。
- **操作・入力**：`Button`（指示書の `LabeledButton`）、
  `IconButton`、`SplitButton`、`Toggle`、`SegmentedControl`、
  `Dropdown`、`SearchField`。`Button` と `IconButton` は `default` /
  `hover` / `focused` / `pressed` / `disabled`。選択色を使う主操作は
  画面側のスタイル指定で、`pressed` とは区別する。`Toggle` の
  ON／OFF の値はフォーカスと独立する。`Dropdown` は選択肢からの
  入力を示し、編集可能な `Combobox` の仕様確定までは意味しない。
- **案内・復旧**：`Tooltip`、`KeyboardShortcutHint`、`ContextMenu`、
  `ModalDialog`、`ConfirmDialog`、`Toast`、`InlineNotice`、
  `Progress`、`EmptyState`、`ErrorState`。`Progress` の
  `determinate` / `indeterminate` が指示書の `ProgressBar` /
  `IndeterminateProgress` に対応する。算出できない進捗には割合を
  出さない。確認・復旧の具体的な文言と操作順は APP-16／17 を参照。
- **本文・波形**：`SpeakerMarker`、`SpeakerLabel`、`TimestampLabel`、
  `SegmentBoundary`、`ChunkBoundary`、`PlaybackHead`、
  `WaveformRange`、`WaveformBoundaryHandle`、`PartialText`、
  `FinalText`、`UnsavedEditIndicator`。`SegmentBoundary` は
  `default` / `selected` / `locked`、`ChunkBoundary` は
  `committed` / `pending`。`PartialText` は表示専用の途中結果で、
  `FinalText` は通常色の確定結果。どちらも本文だけに表示する。
  未確定のユーザー編集は途中結果とは別で、Enter で確定、Esc で破棄。
  v3.14／契約追従の見せ方（デザイン見本名、`09 Contract gaps`）:
  - `AutoReplacedHint` … `autoReplaced.kind` = normalized|corrected
  - `SuggestionChip` … `SuggestionView` の from/to（平坦）＋適用
  - `UnpersistedWaveRange` … capturedUntil より後ろで persisted 未満
  - `FeatureStateBadge` … available / experimental / unavailable 等
  - `PlaybackHeader` … `PlaybackView`（stop|segmentLoop, rate, volume）
  - `VoiceprintStoreBanner` … loading|ready|unavailable|accessDenied|working
  - 拒否コード追加 … ChunksNotAdjacent, VoiceprintBusy, UnknownVoiceprint

- `WorkspaceCards`（v2.11）… ワークスペース各画面（ホーム・取り込み・バッチ・
  話者ライブラリ・辞書ライブラリ・設定）は共通のカードとパネルで組む。
  上段にカード 3 枚（題・説明・操作）、下段にパネル（一覧・表）。
  角丸 `--radius-md`、余白はカード 24/20px・パネル 20px、題は 17px/700。
  幅 1100px 以下でカードは縦 1 列に並べ、表はパネル内で横スクロールする。

## 原本と画面側の使い分け

- ライブラリの再利用ルートは32件。画面側には同名の23件と、
  `STEP 8 / Dialog surface`（APP-16／17 の外枠のみ）がある。
  この外枠をダイアログの別仕様とはせず、構造は `ModalDialog` /
  `ConfirmDialog`、画面固有の内容は APP-16／17 を基準にする。
- `SplitButton`、`Tooltip`、`ModalDialog`、`ConfirmDialog`、`Toast`、
  `InlineNotice`、`Progress`、`EmptyState`、`ErrorState` の原本は
  `ui-library.pen` にある。画面の進捗・通知・復旧には直接配置した
  見本もあり、原本がすべての画面にリンクされているわけではない。
- 録音・保存中・保存結果の比較・ダークテーマの計5見本では、
  `FinalText` の色上書きではなく `PartialText` を参照する。
  確定後の見本は `FinalText` のままとする。
- 実環境での日本語フォント代替、キーボードフォーカス／読み上げ、
  各操作の挙動は実装後に検証する。ファイル間の自動同期は未設定。
