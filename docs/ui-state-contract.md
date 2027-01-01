# 画面状態の対応表（UI状態契約）

- 文書バージョン: v0.1
- 対応基本仕様: v3.14
- 対応文書: docs/implementation-code-plan.md §4（UI ↔ コア契約）、docs/pen-dev-ui-design-instructions.md v1.0、docs/adr/0002-domain-model.md
- 状態: 初版（レビュー待ち）。pen.dev の STEP 2（APP-01）着手前に共有する。
- §3 の提案は契約 v0.2.0（`crates/contract`）に反映済み。差分: 提案の範囲 `range: { from, to }` は `from` / `to` に平坦化した。`DocumentPatch` は「アンカー直後のSegment群の置き換え」の列とした。`PlaybackStateChanged` は v0.3.0 で追加（`PlaybackView`: mode・segmentId・rate・volume）。`SettingsChanged`・§3.6 の文字時刻は、対応する機能の実装時に追加する。

---

## 1. この文書の役割

pen.dev の各フレーム（APP-01〜17）と、コアがUIへ渡す状態・UIが送る操作を対応づける。

- **デザイン側（ローカル Cursor + pen.dev）**: 本書の「表示する状態」の各値が、どう見えるかを作る。
- **コア側**: 本書の状態を、仕様どおりの条件で作って送る。
- **型の正本**: implementation-code-plan.md §4 の TypeScript 型（将来は Rust の `crates/contract` から ts-rs で生成）。本書は型を再定義せず、画面ごとにどの値を使うかと、§4 への追加提案（§3）を示す。

pen.dev のレイヤー名は `領域 / 部品` 形式（例: `Header / StatusBar`）とし、本書の「レイヤー」列と揃える。

---

## 2. 全画面に共通する表示ルール

これらは型でも表現し、UIで「ないものを作る」余地をなくす。

| # | ルール | 型・値での表現 | 仕様 |
|---|---|---|---|
| R1 | 実測できない進捗率を出さない | `Progress = none / indeterminate / determinate(done,total)`。割合はコアが `determinate` を送ったときだけ表示 | 16.32, 6.3(指示書) |
| R2 | 存在しない信頼度・品質値を出さない | 値は optional。`undefined` のとき欄ごと出さない（「—」や 0% で埋めない） | 16.19, 16.20.3 |
| R3 | 未検証・実験的・モデル依存の機能を標準機能と見せない | `FeatureState = available / experimental / model-dependent / unverified / unavailable(reason)` | 16.19.1 |
| R4 | Partial/Final本文は中央本文だけに出す | `StatusView` は本文テキストの欄を持たない | 16.20.6, 16.20.7 |
| R5 | 永続化を確認していない音声を「保存済み」と見せない | 録音は `capturedUntil` と `persistedUntil` を別々に持つ | 16.26.1, 16.26.6 |
| R6 | 色だけで状態を区別しない | 各状態にラベル・アイコン・線種のいずれかを併用（デザイン側の責務） | 11.2, 16.23.7 |
| R7 | 操作が拒否されたときは理由を出す | コマンドの戻り値 `Rejected { code }`。文言は §6 の対応表 | 16.29.4, ADR-0002 |

---

## 3. §4 の契約への追加・修正提案（契約 v0.2 案）

implementation-code-plan.md §4 の型に対して、仕様 v3.14 とドメイン実装（ADR-0002）から必要になった差分。採用時は契約バージョンを上げ、Mock を同時に更新する。

### 3.1 SegmentView

```ts
interface SegmentView {
  // ……§4.2 の既存項目……
  timePrecision: 'segment' | 'chunk';     // 追加: Chunk範囲を代替採用したSegment（16.31）。精度表示に使う
  autoReplaced?: {                        // 追加: 確定後の自動置き換えが直前に起きた（16.37.2）
    kind: 'normalized' | 'corrected';     //   控えめな視覚的変化の表示用。Undoで戻せる
    at: number;                           //   docRevision。表示を消すタイミングはUI側で決める
  };
  suggestions: SuggestionView[];          // 追加: 適用待ちの提案（16.37.2）。空配列なら何も出さない
}

interface SuggestionView {
  id: string;
  kind: 'normalized' | 'correction' | 'homophone';  // 編集済みSegmentへの正文化/補正、未採用の補正、同音語候補
  range: { from: number; to: number };               // 書記素オフセット
  replacement: string;
}
```

### 3.2 ChunkView

- `isNull` を**削除**する。Null Chunk は永続Chunkではなく、再認識コンテキストの空要素（16.2, 16.19.6, ADR-0002 §1.4）。再認識中の表示は §3.4 の `RecognitionLock.window` で扱う。
- `representativeSpeaker` の `mixed` に話者一覧を持たせる: `{ kind: 'mixed'; ids: Id16[] }`（左ペインで「複数」表示の内訳をツールチップに出すため）。

### 3.3 StatusView

```ts
interface StatusView {
  // ……§4.5 の既存項目……
  recording: {
    state: 'idle' | 'starting' | 'recording' | 'stopping' | 'error';
    device?: string; channels?: number;
    capturedUntil?: SamplePos;            // 追加: 取得済み境界
    persistedUntil?: SamplePos;           // 追加: 永続化を確認した境界（R5）
    persistence: 'ok' | 'failed';         // 追加: 録音状態とは別に持つ（16.26.2）
  };
  engines: {                              // 追加: Live/Offline 2系統（16.37.4）
    live: 'preparing' | 'ready' | 'error';         // preparing 中も録音は開始できる
    offline: 'released' | 'loading' | 'ready' | 'busy';
  };
  limitedByMemory: FeatureKey[];          // 追加: メモリ不足で制限中の機能（16.37.4）
}
```

### 3.4 RecognitionLock（再認識）

```ts
interface RecognitionLock {
  jobId: string;
  state: 'running' | 'cancelling';        // cancelling =「処理を中止しています」（7章）
  lockedSegmentIds: Id16[];
  lockedRange: { start: SamplePos; end: SamplePos };
  window: {                               // 前・対象・後の3区間（16.2）
    before: { kind: 'null' } | { kind: 'audio'; start: SamplePos; end: SamplePos };
    target: { start: SamplePos; end: SamplePos };
    after:  { kind: 'null' } | { kind: 'audio'; start: SamplePos; end: SamplePos };
  };
  progress: Progress;
}
```

契約 v0.8.0: `MergeChunks` は音声認識が使え文書に音声があれば、結合した範囲を再認識する（再認識と同じロック・通知。Undo のラベルは「Chunk結合・再認識」で 1 回で戻る）。使えなければ構造だけを結合する（ADR-0002 I-14）。

契約 v0.5.0: 再認識は `RequestReRecognition { chunkIds }`（隣接するChunk。離れていれば `ChunksNotAdjacent`）と `ReRecognizeRange { from, to }`（波形で選んだ範囲。Chunkはその境界で分かれる）で始める。受理すると `StatusChanged`（`asr.stage` =「再認識中」）、`RecognitionLockChanged`、`DocumentPatch`（`SegmentView.locked`、対象Chunkの `state` = `recognizing`）が届く。ロック中の範囲に触れる編集・Undo・Redo・再生は `Locked` で拒否し、範囲を鳴らしていた再生は止める。録音中・ほかの認識中は `Locked`。途中の Partial・Final は表示しない。置き換えるのは対象の文字だけで、前後は聞かせるだけにする。文字が出なければ変えずに `Notice`（`chunkNotHeard`）を出す（ADR-0002 I-12・I-29）。完了すると、ロックを外した後に置き換えの `DocumentPatch`・`UndoStateChanged`（ラベル「再認識」/「Chunk分割・再認識」）・`FinalCommitted`・`Notice`（`reRecognitionDone`）。取り消し（`CancelJob`、ロックは `cancelling`）・失敗では文書は変わらず `Notice`（`reRecognitionCancelled` / `reRecognitionFailed`）。再認識したSegmentの話者は未割り当て（ADR-0002 I-11〜I-13）。

### 3.5 FeatureStates の対象

`FeatureKey` に少なくとも次を含める: `normalization`（正文化）, `contextCorrection`, `diarization`（話者分離）, `voiceprint`（声紋。封印不可なら `unavailable`）, `englishModel`, `arrayMode`, `hotwordsLive`, `dictionaryLive`。

### 3.6 本文と波形の同期用データ

16.24.1 により、文字時刻がある文字は文字時刻で、ない場合はSegmentの開始・終了で同期する。全文字の時刻を常時UIへ送ると大きいため、次のどちらかを契約に加える（M2で決定）。

- 案A: `SegmentView.charStarts?: (SamplePos | null)[]`（書記素ごと、時刻なしは null）
- 案B: 表示範囲のSegmentだけ問い合わせる `getAlignment(segmentIds)`

UIは時刻なし（null）の文字に前後から補間した時刻を使わない（16.21.2）。

---

## 4. UIだけが持つ状態

コアへ送らない一時状態。Undo対象外（16.29.3）。

| 状態 | 値 | 備考 |
|---|---|---|
| 打っている途中の文字 | 対象Segment、編集中テキスト、キャレット | 発話を離れたとき・保存や構造の操作の前に自動で `CommitSegmentEdit`。Enter は `BreakParagraph`、Esc では消さない（16.22.1） |
| 本文選択 | キャレット / 文字範囲 / Segment選択（単数・複数） | 3種類は別状態。Segment選択中に本文クリックで解除（16.21.5） |
| 波形同期 | `synced` / `independent` | 波形の直接操作で independent。明示操作でのみ synced に戻す（16.23.3, 16.28） |
| 波形表示 | ズーム、表示時間範囲、`merged` / `perChannel` | モノラルでは perChannel を出さない（16.23.2） |
| 波形の範囲選択・仮境界 | 範囲 / 仮Chunk境界（確定前） | 範囲選択と境界調整は同じドラッグで同時に行わない（16.28） |
| 自動追従 | 追従中 / 停止中（最新位置が画面外なら「最新の認識位置へ戻る」を表示） | 16.20.9 |
| 文字送りキュー | 表示待ち文字数 | 標準20文字/秒。溜まったら加速して追いつく（16.20.7）。途中の文字と、認識が確定した本文の両方。確定した本文は DOM を変えず、まだ出していない文字を CSS Custom Highlight で透明にする（`app/textReveal.ts`） |
| ペイン | 幅・折りたたみ・プリセット | `UpdateUiPrefs` で永続化（次回起動で復元） |

---

## 5. フレーム別の対応

各表の「Mock」は implementation-code-plan.md §5 のシナリオ名。

### APP-01 Main Editor / Idle（P0）

| レイヤー | 表示する状態 | 操作（Command） |
|---|---|---|
| `Header / AppHeader` | プロジェクト名、読み取り専用・共有状態、`save.state`、canUndo/canRedo（`UndoStateChanged`） | `Save`, `Undo`, `Redo`, `OpenProject` |
| `Header / StatusBar` | `StatusView` の各項目（§3.3）。優先度: 音声保全の障害 > 保存失敗 > エラー > 録音 > ASR > 保存状態 > その他 | — |
| `Left / EditAssist` | 今の認識（録音・認識の状態、認識済み Chunk の進み、`PartialView` の末尾または直近の確定の 1 行抜粋）、確認（`SegmentView.suggestions`・`autoReplaced`・話者なしの `speakerSpans`・`locked` の件数、`TermSuggested` の候補）、選んだ発話の操作、話者別（`SpeakerView` ごとの発話・長さ）⇔ チャンク別（`ChunkView[]` のツリー: 番号、時間範囲、`state`、`representativeSpeaker`、開くとその Chunk の `SegmentView`） | 「次へ」・発話 → 本文のその発話へ移動（UI内）、`MergeSegments`、`SetLoopSegment`＋`SetPlaybackMode`（試聴）、`EnrollVoiceprint`、`AssignSpeaker`、`AddDictionaryTerm`、話者の管理（`SpeakerManager` のコマンド）、Chunk の `MergeChunks`・`RequestReRecognition` |
| `Editor / Transcript` | `SegmentView[]` を連続本文で表示。Segment境界、`speakerSpans` 境界ごとの話者マーカー、開始時刻（ミリ秒） | §APP-04 |
| `Right / Waveform` | ピークタイル、Chunk境界、Segment補助マーカー、再生ヘッド | §APP-03, §4 |
| `Overlay / SettingsPanel` | §APP-15（上部の「設定」から開く） | §APP-15 |

Mock: `idle`。

### APP-02 Main Editor / Recording（P0）

| レイヤー | 表示する状態 | 操作 |
|---|---|---|
| `Header / StatusBar` | `recording.state`、デバイス、チャンネル、入力レベル（Stream `InputLevel`）、`persistedUntil` と `persistence`、`engines.live`（`preparing` 中は「認識準備中」＋不定進捗） | `StartRecording`, `StopRecording` |
| `Editor / Transcript` | `PartialView`（薄い色・編集不可）を本文末尾に続けて表示。Final は通常色の `SegmentView` | Final済みSegmentは編集可（16.20.8） |
| `Editor / Waveform` | 中央を時間アンカーに最新側へ伸びる波形。未永続化区間は永続化済みと区別 | — |
| `Editor / JumpToLatest` | 最新の認識位置が画面外のときだけ表示 | UI内操作 |

注意: 録音は Live エンジンの準備完了を待たずに開始できる（16.37.4）。「準備中だから録音できない」表示にしない。

Mock: `recording`, `partialStorm`。

### APP-03 Main Editor / Playback（P0）

| レイヤー | 表示する状態 | 操作 |
|---|---|---|
| `Header / Playback` | 3 秒戻る・再生/一時停止・3 秒進む・停止、ループ（なし / 発話 / A-B）と A・B の点、速度 0.5〜5.0（0.1刻み）、音量 0〜100%（5%刻み、0=ミュート）。再生中の発話は本文で印を付けて見える所へ寄せるが、キャレットは動かさない | `SetPlaybackMode`（`stop` / `playing` / `paused`）, `SetLoop`, `SetLoopPoints`, `PlayFromText`, `Seek`, `SetRate`, `SetVolume` |
| `Editor / Transcript` | 再生中Segmentの識別表示 | キャレットが別Segmentへ移動 → `SetLoopSegment`（同一Segment内では送らない） |
| `Editor / Waveform` | 再生ヘッド（Stream `PlaybackPosition`）。独立状態では範囲外を示す控えめな表示 | `Seek` |

契約 v0.48.0: `PlayFromText { at, loopMode }` は、本文の文字の位置の音から鳴らす（Space・Space+Enter）。`loopMode` が `segment` なら終わりまで鳴らした後は発話の先頭からくり返す。文字に時刻が無ければ、同じ発話の手前で時刻のある文字から（無ければ発話の先頭から）、発話の末尾なら発話の先頭から鳴らす。UI は打った文字を文書に入れてから送る。

拒否: `NoValidTime`（時間範囲が無効なSegment。隣のSegmentへ自動で移らない）、`Locked`（再認識対象）。

Mock: `playback`。

契約 v0.8.0（P6, ADR-0004）: 波形の表示用データは `WaveformChanged { waveform: { state, progress, sampleRate, channels, frames, blockFrames, reason } }`（`none` / `preparing` / `ready` / `failed`。購読開始時にも届き、音声が替わると `preparing` から作り直す）。`ready` の後、表示範囲と区間数（画面の縦のピクセル数など、1〜8192）を `RequestWaveform { requestId, from, to, buckets, perChannel }` で問い合わせると、Stream の `WaveformPeaks { requestId, from, to, lanes }` が届く（`lanes` は統合なら 1 本、チャンネル別ならチャンネル数。各区間の `min`・`max` は -1.0〜1.0。音声の外は 0）。古い問い合わせの応答は `requestId` で捨てる。`channels` が 1 ならチャンネル別表示を出さない（16.23.2）。準備中の問い合わせは `FeatureUnavailable`。録音中の波形は後続（`state` = `none`）。

### APP-04 Main Editor / Editing（P0）

| 表示する状態 | 見せ方の要件 |
|---|---|
| キャレット / 文字範囲選択 / Segment選択（単数・複数） | 3種類を見分けられること |
| 未確定編集 | 確定済み本文と区別（背景・下線等）。Enter=確定、Esc=取り消しが分かる |
| 未確定中に別Segmentへ移動しようとした | 移動しない。確定か取り消しを促す短い表示（16.22.1） |
| `editProtected` のSegment | 後着のASR結果で上書きされない。正文化・補正は `suggestions` として控えめに表示（16.37.2） |
| `autoReplaced` のSegment | 未編集Segmentが自動で置き換わったことを控えめに示す（Undoで戻せる） |
| 複数話者の結合Segment | span境界ごとに話者マーカー。同じ話者が続く部分では繰り返さない |
| 話者ラベル・時刻の表示ON/OFF | 2つは独立（初期値は両方ON） |

操作: `CommitSegmentEdit`（Enter）、`SplitSegment`、`MergeSegments`、`AssignSpeaker`（既定はキャレットのspanのみ。Segment全体・複数は明示的な別操作）、提案の適用（`ApplySuggestion` — 契約へ追加提案）。

拒否（§6）: `NoTargetSegment`, `SplitAtEdge`, `SplitTimeUndetermined`, `MergeNotAdjacent`, `GraphemeBoundary`, `StaleRevision`, `Saving`, `Locked`。

Mock: `editing`。

### APP-05 Main Editor / Re-recognition（P0）

| レイヤー | 表示する状態 | 操作 |
|---|---|---|
| `Editor / Waveform` | `RecognitionLock.window` の前・対象・後（Null側は「音声なし」）、仮境界 | 仮境界は UI だけが持つ（Esc で元へ）。キー操作: 波形で Shift+←→ で前後のチャンク境界にフォーカス、境界で Shift+↑↓ で仮境界を動かす（表示倍率の粒度、押し続けで段階的に加速、隣のチャンクの中に収める）。再認識でロック中の区間に接する境界は動かせない。確定（Shift+Enter、Enter も可）: 既存の境界を動かす `MoveChunkBoundary { chunkId, edge, to }`（v0.50.0。通常の編集で、ロックしない）、範囲で分ける `ReRecognizeRange { from, to }`。`RequestReRecognition` |
| `Editor / Transcript` | `lockedSegmentIds` にロック表示。対象外は通常どおり編集・再生可 | — |
| `Header / StatusBar` | `progress`（R1）、`cancelling` は「処理を中止しています」 | `CancelJob` |
| 完了・失敗・取り消し | 失敗・取り消し時は「元の本文・話者・時刻を保持しています」と明示 | — |

注意: メモリ不足の環境では、再認識が「録音停止中のみ」等に制限される（`limitedByMemory`、16.37.4）。

Mock: `reRecognition`。

### APP-06 Main Editor / Saving（P0）

| 状態 | 表示 |
|---|---|
| `save.state = saving` | 対象プロジェクト名、編集不可（入力すると `Saving` で拒否）。録音・ASRは止まったように見せない |
| `saved` | 短い成功通知。ステータスを「保存済み」へ |
| `failed` | エラー内容、既存の .vdoc は保持されていること、再試行・復旧の操作 |

Mock: `saving`。

契約 v0.6.0（ADR-0003）: `Save`（開いている .vdoc へ。まだ保存先が無ければ `SaveLocationRequired` → 保存先を選んで `SaveAs { path }`）。受理後は別スレッドで書き・検証・置き換えを行い、`StatusChanged`（`save.state` = `saving` → `saved` / `dirty` / `failed`、`lastSavedAt`）、`ProjectChanged`、`Notice`（`saved` / `saveConflict` = 開いた後に別の場所で更新されていたので上書きしていない / `saveFailed`、入出力の種類が分かれば `saveFailedFull`・`saveFailedDenied`・`saveFailedBusy`・`saveFailedMissing`）。失敗の理由は `save.failure`（`code`・`message`）にも載り、`state = failed` と同じ更新で届く。画面は理由を通知の一覧から探さず `save.failure` を使う（前回の失敗の理由と取り違えない）。編集の自動記録が書けないと `editJournalFailed`（警告、続く間は 1 回だけ。再試行は周期の 2 倍ずつ、最大 64 倍まで間隔を広げる）、書けるようになると `editJournalRecovered`が届く。保存中に届いた認識結果は文書へ入り、保存後は `dirty`（次の保存の対象）。録音中の `Save` は `Locked`（止めてから保存）。 開いた・保存した .vdoc の音声は手元へ写して読む（ADR-0003 §7.1）。写せなければ `Notice` `audioCacheFailed`（警告: 保存先との接続が切れると音声を読めなくなる）。

### APP-07 Main Editor / Compact（P0）

（v3.0 で左右ペインと波形ビューは廃止。保存していた `desktop-asr.layout`・`desktop-asr.waveformView`・`desktop-asr.leftView` は起動時に消す。以下は v2.x の記録。）UIだけの状態（§4 ペイン）。左右ペインの折りたたみと幅（プリセット・ドラッグ、この PC に保存）、中央が 640 px を割るときの自動折りたたみ（右、次に左。保存しない）と再表示操作。再展開時に左ペインの選択・開け閉め・絞り込み・スクロール位置を復元する。

### APP-08 Home / Projects（P1）

最近のプロジェクト（名前・場所・更新日時・読み取り専用・アクセス不可）。操作: `NewProject`, `OpenProject`, `ImportAudio`, バッチへ移動。読み込みエラーのファイルを勝手に修復・上書きする操作を置かない。

契約 v0.6.0: 開いているプロジェクトは `ProjectChanged { project: { path, name, dirty } }`（購読開始時にも届く）。`NewProject` / `OpenProject { path }` / `CloseProject` / `ImportAudio` / `StartRecording` は、保存していない変更があると `UnsavedChanges` で拒否する。破棄の確認後、`NewProject` / `OpenProject` / `CloseProject` は `discardUnsaved: true` で送り直す（取り込み・録音は先に `NewProject { discardUnsaved: true }`）。開けないファイルは `ProjectUnreadable`（理由つき。ファイルは変えない）。取り込み・録音は新しいプロジェクト（保存先なし）を始める。

契約 v0.7.0（P4-04, ADR-0003 §5〜§7）:
- 保存履歴: `ProjectChanged.project` に `revisions`（古い順、最大 10 件。`id`・`parent`・`createdAt`・`generation`・`changed`（`chunks` / `transcript` / `alignment` / `speakers` / `lineage`））と `baseRevision`（次の保存の親）。`RestoreRevision { revisionId, discardUnsaved? }` で戻すと文書が置き換わって未保存になる（新しい履歴は作らない。保存すると戻した版からの変更として記録）。`Notice` は `revisionRestored`。
- バックアップ: `BackupsChanged { backups: { available, reason, intervalMinutes, running, items } }`（購読開始時にも届く。`items` は開いているプロジェクトの世代、古い順・最大 10 件）。`BackupProject`（保存済みの .vdoc を今すぐ。前回から変わっていなければ作らず `backupUnchanged`）、`SetBackupInterval { minutes }`（10〜60 の 10 分単位、既定 30。範囲外は `InvalidSetting`）、`RestoreBackup { backupId, path?, discardUnsaved? }`（検査してから復元して開く。`path` 省略時は元の場所。置き換える前のファイルは「(復元前)」の別名で残し、`Notice` `backupRestored` に場所を出す）。自動バックアップの結果は失敗（`backupFailed`）と容量不足で古い世代を消したとき（`backupMadeRoom`）だけ知らせる。
- 設定・辞書のバックアップ（契約 v0.14.0, ADR-0005 §9）: `AppDbBackupsChanged { backups: { unavailable, working, items: [{ id, createdAt, dictionaries, terms }] } }`（購読開始時にも届く。新しい順、7 世代まで）。自動で作る（起動時・1 日ごと・終了時）ので、画面は世代の一覧と「今すぐバックアップ」（`BackupAppDb`）・「この時点へ戻す」（`RestoreAppDb { backupId }`）を出す。`unavailable` があれば（暗号化できない環境など）理由を出して操作を無効にする（`FeatureUnavailable`）。戻す前に、戻すと以後の設定・辞書の変更が失われることを確かめる。結果は `Notice`: `appDbBackedUp`（手動のときだけ）・`appDbBackupFailed`・`appDbRestored`（失われた辞書・語があれば `warning` で列挙）・`appDbRecovered`（起動時に壊れた DB を自動で戻した）・`appDbRecoveryFailed`・`appDbRestoreFinished` / `appDbRestoreRolledBack`（前回の復元が途中で止まっていたのを起動時に揃えた）・`appDbRestoreStuck`（揃えられない。DB を開かず `unavailable` に理由）。無い世代は `UnknownItem`、作成中の復元は `Locked`、読めない世代は `FileAccess`。声紋はこのバックアップに含まれない（声紋ストアは別）。
- 残った一時ファイル: 起動時に `LeftoversChanged { leftovers }`（`id`・`path`・`target`・`verified`・`problem`・`updatedAt`）と `Notice` `leftoversFound`。`RecoverLeftover { leftoverId, discardUnsaved? }` は検査に通ったものを「<名前> (復旧).vdoc」にして開く（元の .vdoc は変えない、`leftoverRecovered`）。`DiscardLeftover { leftoverId }` は利用者が確かめた後にだけ送る（自動では消さない）。検査に通らないものは回収できない（`ProjectUnreadable`）。

### APP-09 Import Audio（P1）

実際に取得できたメタデータだけ（形式・長さ・サンプルレート・チャンネル数・サイズ）。デコード可否: `checking / supported / unsupported / environment-dependent`（16.34.3）。複数ファイルはバッチへ誘導。原本は変更しないことを明示。

### APP-10 Batch Queue（P1）

ファイルごとに `state`（待機・処理中・完了・エラー・中断・再指定待ち）、段階名、`Progress`。全体進捗は「完了数／総数」と不定進捗を併用できる（16.32）。100%は出力の最終化・検証が終わってから。リアルタイム処理優先で縮退・待機中の表示。操作: `RetryBatchJob`（エラーのみ）、`PauseBatch`, `ResumeBatch`, 入力ファイルの再指定（同一性不一致時、16.33）。

契約 v0.16.0（ADR-0006）: 状態は `BatchChanged { batch }`（購読開始時にも届く）。`batch` は `unavailable`（あれば理由を出して操作を無効に）・`paused`・`throttle`（`full` / `reduced` = 録音・画面の認識中で縮退 / `waiting` = 画面の認識が遅れているので待機）・`lastOutputDir`（出力先の初期値）・`jobs`（投入順）・`completed` / `total`（全体は「完了数／総数」で出し、処理量の割合のようには見せない）。1 件は `{ id, inputPath, inputName, outputDir, outputPath, state, stage, progress, error, attempts }`。`state` は `queued`・`running`・`publishing`（処理中として見せてよい）・`completed`・`failed`・`interrupted`（次は先頭から処理）・`cancelled`・`needsInput`（再指定待ち）。`stage` は `checking`（入力の確認）・`recognizing`（読み込み・前処理・認識）・`saving`（保存・検証・公開）で、`progress` は `recognizing` のときだけ実測の割合、ほかは不定。完了は公開後だけ。操作: 登録 `EnqueueBatch { paths, outputDir }`（ファイル選択・ドラッグ&ドロップ。出力先は既にあるフォルダ。読めないファイルは飛ばして `batchEnqueued` の `warning` で列挙）、`PauseBatch` / `ResumeBatch`（全体。処理中の Job は中断になり再開で先頭から）、`CancelBatchJob { jobId }` / `CancelBatch`、`RetryBatchJob { jobId }`（エラー・取り消し・中断・再指定待ち。完了は `InvalidSetting`）/ `RetryFailedBatch`、`RelocateBatchInput { jobId, path }`（同じ内容のときだけ。違えば `InvalidSetting` で、新しく登録するよう案内する）、`RemoveBatchJob { jobId }`（終わった Job を一覧から外す。成果物は消さない）。成果物は出力先に `<入力の名前>.vdoc`（あれば `(2)` などの連番。既存のファイルは上書きしない）。`Notice`: `batchEnqueued`・`batchRestored`（起動時に前回の Job を復元・再開した）・`batchJobFailed`・`batchJobNeedsInput`・`batchFinished`。`StatusView.batch` は処理中・待機の数と全体の完了数。

### APP-11 Search & History（P1）

検索結果 → 該当Segmentへ移動。Revision履歴（最大10件、日時・OSユーザー名・概要）、プレビュー、復元確認。復元自体は新しいRevisionを作らない。Undo/Redoとは別物として見せる。

### APP-12 Speaker Library（P1）

声紋の正本は ASR ライブラリの暗号化声紋ストア（16.37.3）。契約 v0.4.0: 状態は `VoiceprintsChanged`（`VoiceprintLibraryView`: `state` = `loading` / `ready` / `unavailable{reason}` / `accessDenied{reason}`、`profiles`、`working`）。操作は `RefreshVoiceprints`・`EnrollVoiceprint`（文書の音声の `from`〜`to`、3〜120 秒）・`RenameVoiceprint`・`SetVoiceprintActive`・`DeleteVoiceprint`。受理後の結果は `VoiceprintsChanged` と `Notice`（`voiceprintEnrolled` / `voiceprintTooShort` / `voiceprintBusy` = 別のプログラムが書き込み中で何も変えていない / `voiceprintAccessDenied` / `voiceprintNotFound` / `voiceprintModelMissing` / `voiceprintFailed`）。操作中（`working`）の次の操作は `VoiceprintBusy`、居ない人は `UnknownVoiceprint` で拒否。表示: 話者一覧、声紋の登録状態、`FeatureStates.voiceprint`（封印不可の環境では機能ごと「利用不可」と理由）。登録は明示操作のみ。候補の音声範囲をプレビューし、長さ・品質の条件を満たさなければ理由を出して登録不可。Undoで声紋ストアの登録は消えない（プロジェクト内の割当だけ戻る）ことを示す。

### APP-13 Dictionary Library（P1）

共通辞書・追加辞書、プロジェクトでの追加辞書の選択。ライブ更新か次回認識から適用かを `FeatureStates.dictionaryLive` で示す。未定義の優先順位を表示しない。学習した用語の通知（「用語に追加しました（取り消す）」）は辞書への自動登録ではない。

契約 v0.66.0: 段落の連結でChunkをつなげない（ADR-0002 I-24 の改訂。v0.62.0 を取り消す）。`JoinParagraph` は段落の印と話者だけを変え、発話のID・Chunk・文字は変えず、再認識もしない。`RequestReRecognition`・`MergeChunks`・`RecutChunk` の結果は、置き換える本文の話者を引き継ぐ（I-13）。形の変更はない。

契約 v0.65.0: 範囲の切り出しと、範囲の文字の消去。`RecutChunk { baseDocRevision, from, to }` は `[from, to)`（0.5 秒以上）をちょうど1つのChunkに切り出し、その音を認識して中の文字を差し替える（ADR-0002 I-28）。発話の無い所も既存のChunkに掛かる所も含められる。`RecognitionLockChanged`・`CancelJob` は再認識と同じ。文字が出なければ何も変えず、`Notice` `chunkNotHeard`（info）を出す。`ClearRange { baseDocRevision, from, to }` は、時刻がその中の文字だけを消す（音声は残す）。消す文字が無ければ拒否する。どちらも元に戻すのは1回。

契約 v0.64.0: 時刻で分ける。`SplitAt { baseDocRevision, at }` は、その時刻にいちばん近い文字の間で、発話とChunkを2つに分ける（ADR-0002 I-27）。結果と元に戻し方は `SplitSegment` と同じ。分けられる文字が無ければ `SplitAtEdge` で断る。

契約 v0.63.0: 文字の無い所の新しいChunkと、録音の開始・終了時刻。`CreateChunk { baseDocRevision, from, to, text? }` は、発話の無い `[from, to)`（0.5 秒以上）に新しいChunkを作る（ADR-0002 I-26）。`text` が無ければその範囲を認識し（`RecognitionLockChanged`・`CancelJob` は再認識と同じ）、出た発話を時刻順の位置に入れる。文字が出なければ何も変えず、`Notice` `chunkNotHeard`（info）を出す。`text` があれば認識せず、その文字の発話を入れる。発話に掛かる範囲・短すぎる範囲は `NoValidTime` で拒否する。先の方だけを作った文書でも `StartRecognition` で残りを始められ、作った所は無音として渡す。`ProjectMetadataView` に `recordedEndAt` を足し、`recordedAt` とともに録音の開始・停止でコアが入れる（入っている時刻は変えない）。

契約 v0.62.0: 段落の連結でChunkもつなげる（ADR-0002 I-24）。`JoinParagraph` は、つなぎ目の両側の発話が別のChunkなら両側の発話とChunkを1つにして裏で再認識する。発話の結合で ID が変わる（つなぎ目の前側の位置に新しい発話が入る）。片側だけを手で直してあれば、もう片側の文字だけを認識し直す（分割も同じ）。手で直した・確認済みの文字を残したときは、文書ごとに1回 `Notice` `editedTextKept`（info）を出す（`BreakParagraph`・`SplitSegment` も同じ）。

契約 v0.61.0: ファイル名の変更。`RenameProject { name }` で、開いている .vdoc の名前を同じ場所のまま変える（拡張子は無くてよい。中身・未保存の変更・保存履歴は変わらない）。結果は `ProjectChanged` と `RecentProjectsChanged`。まだ保存していない文書では、表示と保存するときの名前だけが変わる。同じ名前のファイルがあれば `FileAccess`（置き換えない）、使えない名前は `InvalidSetting`、録音中・認識中・指示したバックアップの作成中と読み取り専用は `Locked`、保存中は `Saving`。

契約 v0.60.0: 認識経過表示。`SetLivePartials { enabled }` で、話している途中の文字を出すかをアプリ共通に決める（`AsrSettingsView.livePartials`、既定は無効。`ExportSettings` にも入る）。無効の間は途中の文字を計算せず、`PartialUpdated` は届かない。録音・認識の途中でもすぐ効き、エンジンは作り直さない。無効にしたとき途中の文字が出ていれば `PartialCleared` を送る。確定した本文の届き方は変わらない。

契約 v0.59.0: `MergeSegments` に `joinChunks?` を追加。真なら、発話を結合してもチャンクの境目が残るときは、チャンクも間の無音ごと 1 つにして裏で再認識する（ADR-0002 I-20）。分割で作った境目は発話の結合だけで元に戻るので、再認識しない。結果も含めて 1 回の Undo で戻る。裏の再認識の結果は、届いてもやり直しを消さない。

契約 v0.58.0: 一括処理の `state` に `unconfirmed` を追加。認識は終わったが、成果物を公開し終えたことを確かめられない（理由は `error`）。`RetryBatchJob`・`RetryFailedBatch` は認識し直さずに公開の続きを行う。`RelocateBatchInput` は受け付けない。`RemoveBatchJob { jobId, discardResult? }` は、`unconfirmed` のときは利用者が確かめて `discardResult: true` を付けたときだけ受け付ける。

契約 v0.57.0: Web会議の録音（マイクと PC の音の両方、ADR-0011）。`SetInputDevice` は一覧の ID のほか、`meeting:default`（既定のマイクと既定の出力の音）、`meeting:<マイクの ID>|<出力の ID>`（空なら既定。出力の ID は `loopback:` を除いたもの）、`mic:default`（既定のマイクだけ）を受け付ける。`null` の意味が「OS の既定のマイク」から「標準」に変わり、PC の音を取れる環境（`loopbackSupported`）では Web会議、取れなければ既定のマイクになる。Web会議では `SetInputChannels` を拒否し、`InputLevel.channels` は [マイク, PC の音]。片方を録れない・戻ったときは `Notice` `recordingInputPartial`（warning）・`recordingInputRestored`（info）を出し、録音は止めない。`loopbackSupported` は Linux でも PulseAudio（PipeWire の互換を含む）が動いていれば true。

契約 v0.56.0: 音声の前後の切り取り（ADR-0003 §7.3）。`TrimAudio { keep }` は残す範囲を決める（`null` か全体なら切り取りをやめる。残す音声は 0.5 秒以上）。録音中・利用者が始めた認識の間は `Locked` で拒否する。保存までは音声・本文・時刻を変えず、`DocumentView.trim`（`TrimView { keep, discarded }`、`discarded` は保存すると消える文字）で示し、Undo / Redo で戻せる。変わったときは `DocumentSnapshot` を送る。再生は残す範囲だけ。`Save`・`SaveAs` で切り取り、短くなった文書を `DocumentSnapshot` で送って Undo 履歴を消す。戻せないので、UI は保存の前に確かめる。`trim` がある間は自動保存せず、`StartRecognition` と `ExportAudio` は `UnsavedChanges` で拒否する（UI は確かめて保存してから続ける）。

契約 v0.55.0: 音声の書き出しの形式。`ExportAudio` に `format`（`wav` / `flac` / `mp3` / `aac`）を足した。原本が同じ形式ならそのまま写す。`aac` は Windows の変換を使うため、ほかの OS では `FeatureUnavailable` で拒否する。

契約 v0.54.0: 時刻のある文字が無い発話の分割（ADR-0002 I-22）。`SplitSegment`・`BreakParagraph`（`speakers` 付きも）・`ExtractChunk` は、使える文字時刻がひとつも無いとき、前後の文字の長さの割合で境界を見積もって発話と Chunk を分け、`Notice` `splitTimeEstimated`（info）を出す。文字の時刻は作らない。`SplitTimeUndetermined` と `paragraphOnly` は、音の長さが足りず見積もれないときだけになる。

契約 v0.53.0: 開く・保存の進み具合。`FileProgressChanged { operation: 'open' | 'save', progress }` を、利用者の `OpenProject`・`Save`・`SaveAs` の間に送る。`progress` は `FileProgressView { name, stage, progress }` で、割合は読み書き・検査したバイト数から数え、戻らず 100 にならない。バックアップの完了待ち・ディスクへの書き出し・画面へ出す準備は測れないので `indeterminate`。終わったら（失敗・拒否も）`null`。割合が変わったときだけ、100 ms 以上の間隔で送る。結果はこれまでどおり `CommandResult`・`StatusView.save`・`Notice` で届く。

契約 v0.52.0: 選択範囲の切り出しと再認識（ADR-0002 I-21）。`ExtractChunk { baseDocRevision, from, to }` は選択を 1 つのチャンクに切り出し、その範囲だけを裏で再認識する（結果は `DocumentPatch` で届き、区切りと合わせて 1 回の Undo で戻る。音声認識が使えなければ区切りだけを変えて `boundaryNotRecognized`）。端の時刻を決められなければ `SplitTimeUndetermined` で何も変えない。選択がすでに 1 つのチャンクなら `ReRecognizeSelection` と同じ。`BreakParagraph` は、発話に時刻のある文字が無く段落の印だけを付けたとき `Notice` `paragraphOnly` を出す。

契約 v0.51.0: キーの割り当てだけのファイル。`ExportKeyBindings { path }` は既定から変えた割り当てを JSON（`format = "desktop-asr-key-bindings"`, `version = 1`）へ書き、`ImportKeyBindings { path }` は今の変更と置き換える（`KeyBindingsChanged` と `Notice`: `keyBindingsExported`・`keyBindingsImported`。違う種類・新しい版・規則に合わない内容は `InvalidSetting` で何も変えない）。`ExportSettings` には入らない。設定のファイルは認識・ホットワード・保存とバックアップの間隔・変更履歴を記録するか・UI の表示の好み（`ExportSettings { path, display? }`、取り込むと `DisplaySettingsImported { display }`）だけにし、辞書は辞書ごとの CSV で出し入れする（以前の版のファイルの辞書は今も取り込む）。録音の入力機器・編集者名・声紋は入れない。

契約 v0.50.0: チャンクの端の移動・結合と再認識・カーソルの時刻（ADR-0002 I-19・I-20）。`MoveChunkBoundary { baseDocRevision, chunkId, edge: start | end, to }` は端を動かし、変わった発話を裏で再認識する（ロックは出さず、結果は `DocumentPatch` で届く。音声認識が使えなければ境界だけを動かし `boundaryNotRecognized`）。`JoinIntoChunk { baseDocRevision, segmentIds }` は選んだ発話とチャンクを 1 つにして再認識する。どちらも結果を含めて 1 回の Undo で戻る。`LocateText { at }` には `TextLocated { at, position }` で応える（時刻の無い文字は手前の時刻のある文字、発話の末尾は次の発話の始まり）。画面は再生位置を追わない。

契約 v0.49.0: 分割とチャンクの連動・選択範囲の再認識（ADR-0002 I-16〜I-18）。`SplitSegment`・`BreakParagraph` は境界に掛かるチャンクも分け、両側を裏で再認識する（ロックは出さず、結果は `DocumentPatch` で届く。失敗は `splitRecognitionFailed`）。時刻の無い文字では近くの時刻で分け、`SplitTimeUndetermined` は使える時刻がひとつも無いときだけ。`JoinParagraph`・`MergeSegments` は一緒に分けたチャンクも戻す（分けた発話が 1 つに戻ると ID は新しくなる）。`ReRecognizeSelection { baseDocRevision, from, to }` は選んだ文字だけを認識し直す。発話ループの対象が編集で無くなっても再生を止めず、鳴っている所の発話を続ける（`playbackTargetRemoved` は廃止）。

知らせの表示: 右下に浮かべ、知らせるだけのものは 5 秒、確認が必要なものは 12 秒で消える（ポインターを置いている間は消えない）。確認が必要なもの（エラー・警告、影響と次の操作の説明があるもの、辞書の追加候補など判断の要るもの）はステータスバーの件数に残り、押すと内容と次の操作を開ける。閉じるか、直ったと届くまで残る。

契約 v0.46.0: 発話の途中から始まる段落（ADR-0002 I-15）。`SegmentView.paragraphStarts` は発話の途中で新しい段落が始まる文字の位置（書記素、1 以上で昇順。無ければ省く）。`BreakParagraph` は、時刻が無く発話を分けられない位置では発話を分けずにこの印を付ける（`speakers` を付けたときは今までどおり `SplitTimeUndetermined` で拒否）。`CommitSegmentEdit` の `ops` に `{ kind: "paragraphs", segmentId, starts }` を足した。発話の途中の段落の始まりを `starts` に差し替える（前の段落の終わりと次の段落の先頭は文字の位置が同じなので、どちらに打ったかを伝えるのにも使う）。この操作だけなら「段落をつなげる」として履歴に残る。`insert`・`replace` の文字に改行があれば行ごとの段落にする（空の行は除く）。`ReplaceInSegments` では `paragraphs` を受け付けない。字幕と CSV の書き出しは段落の印を見ない。

契約 v0.45.0: 改段落。`BreakParagraph { baseDocRevision, at, speakers? }` は `at` で段落を区切る（発話の途中なら分割し、offset 0 なら分割せずにその発話から新しい段落にする）。`speakers { before, after, following }` を付けると、印の代わりに前後の話者を変えて区切る（Shift+Enter）。`JoinParagraph { baseDocRevision, segmentIds, speakerId }` は段落を前の段落へつなげる（印を外し、話者をそろえる。発話は結合しない）。どちらも 1 回の Undo で戻る。`SegmentView.paragraph` は、話者が同じでもその発話から新しい段落にする印で、.vdoc に保存する（無ければ省く）。段落の境目を含む削除では印を外し、段落の先頭の発話が消えたときは次の発話へ移す。

契約 v0.44.0: 差分の軽量化。`DocumentPatch` の `chunks`（変更後の Chunk 全体）を `chunkBlock { at, remove, insert }`（時間順の `at` 番目から `remove` 件を `insert` で置き換える）に替えた。文字起こし中は確定のたびに Chunk が 1 つ増えるため、全体を送ると長い音声で 1 回に数百 KB になっていた。認識の記録のうち画面に見えるものが変わらないもの（話者・計測・本文と同じ正文）では、`DocumentPatch`・`StatusChanged`・`ProjectChanged` を送らない（版も進めない）。

契約 v0.9.0（P7, ADR-0005）: 一覧は `DictionariesChanged { dictionaries: [{ id, name, common, termCount }] }`（共通辞書 `id = "common"` が先。購読開始時にも届く）。操作は `CreateDictionary { name }`・`RenameDictionary { dictionaryId, name }`・`DeleteDictionary { dictionaryId }`（共通辞書は `InvalidSetting`）・`SetDictionaryTerms { dictionaryId, terms }`（全体を置き換える。1 語でも規則に合わなければ何も変えず `InvalidSetting` と理由）・`RequestDictionaryTerms { dictionaryId }`（答えは `DictionaryTerms { dictionaryId, terms }`）。語は `{ term, reading, aliases, boost }`: 用語・別名は 64 文字まで、読みはひらがな・カタカナ、別名は 16 個まで、重みは 0 より大きく 10 以下（無ければ長さから決まる）、同じ辞書に同じ用語は 1 つ。無い辞書は `UnknownItem`。辞書の中身が変わるとエンジンを作り直して反映する（`AsrSettingsChanged.settings.engine`、APP-15）。契約 v0.10.0: プロジェクトで使う追加辞書を `SetProjectDictionaries { dictionaryIds }`（優先する順。共通辞書は常に使うので含めると `InvalidSetting`、重複も `InvalidSetting`、無い辞書は `UnknownItem`）で選ぶ。選択は .vdoc に参照（ID と名前）として保存し、辞書の本体は入れない。エンジンへは共通辞書、選んだ追加辞書の順にまとめて渡し、同じ用語は先のものが勝つ。表示は `AsrSettingsChanged.settings.projectDictionaries`（`{ id, name, available }`）。この PC に無い辞書（別の PC で作ったプロジェクトなど）は `available = false` で使われないが、選び直しても参照は残せる。

### APP-14 Settings（P1）

契約 v0.15.0（声紋ストアのバックアップ, ADR-0005 §10）: `VoiceprintLibraryView.backups` に `[{ id, createdAt, kind: "device" | "passphrase", profiles }]`（新しい順、種類ごとに 7 世代）。端末用（`device`）は自動で作られ（起動時・声紋を変えたとき）、この PC・この利用者でしか戻せない。「今すぐバックアップ」は `BackupVoiceprints {}`、「パスフレーズで保護したバックアップ」は `BackupVoiceprints { passphrase }`（8 文字以上。別の PC へ移すためのもの。パスフレーズは保存されないので、忘れると戻せないことを画面に書く。話者識別のエンジンが準備できていなければ `FeatureUnavailable`）。戻すのは `RestoreVoiceprints { backupId, passphrase? }`（一覧の世代）か `RestoreVoiceprints { path, passphrase }`（別の PC から持ってきた `.seaset` をファイル選択で指定）。戻す前に、今の声紋が置き換わることを確かめる（元は自動で退避される）。結果は `Notice`: `voiceprintBackedUp`・`voiceprintBackupFailed`（自動作成の失敗）・`voiceprintRestored`・`voiceprintAccessDenied`（別の PC の鍵の世代、ストアは元のまま）・`voiceprintFailed`（パスフレーズ違いなど）。無い世代は `UnknownItem`、指定の誤り・パスフレーズ無し・短すぎは `InvalidSetting`、録音・認識の途中は `Locked`。声紋の一般の書き出しは無い（16.19.10）。

アプリ共通とプロジェクト固有を区別。自動保存（初期OFF、10分単位）、プロジェクトBackup（30分・最大10世代）、声紋ストアのBackup、ショートカット（カテゴリ別一覧・検索・競合検知・リセット）、文字送り速度、正文化の既定値（初期ON）。

### APP-15 ASR Settings / Settings Panel（P0）

v2.9（2026-12-16）: 右ペインから、右上の歯車で開く設定パネル（オーバーレイ）へ移った。「基本」「詳細」を見出しで切り替え、節は「認識・話者と辞書・エンジン・表示」。アプリ共通の既定・ホットワード・用語の候補は詳細に置く。説明・反映時期・機能状態は項目名の横の i アイコンで出す。

各設定項目について次の4つを表示する。

| 値 | 表示 |
|---|---|
| 値 | 現在値 |
| スコープ | 共通既定値 / プロジェクト上書き（上書き中は区別、既定へ戻す操作） |
| 反映時期 | 実行中に反映 / 次の認識から（`FeatureStates` の `*Live`） |
| 機能状態 | R3 の `FeatureState` |

基本設定: 認識モード（auto / mix / separate。array は条件付きで控えめに）、主言語、英語認識（初期OFF。有効化でバックグラウンドロード、次の録音・認識から適用）、正文化（初期ON）、話者識別、追加辞書、既知話者の範囲。操作: `UpdateAsrSetting { scope, key, value }`。

契約 v0.10.0: プロジェクトの上書きは `SetProjectAsrSetting { setting: "english" | "normalize", value }`（`value` が `null` ならアプリ共通の値に戻す。英語モデルが無いのに `true` は `FeatureUnavailable`）。プロジェクトの変更として未保存になり、.vdoc（版 1.2 の `project.json` の `asrSettings`）に保存する。Undo の対象ではない。`settings` に `projectEnglish`・`projectNormalize`（上書き。無ければ `null`）と `effectiveEnglish`・`effectiveNormalize`（実際に使う値）が加わる。上書き中の項目は共通既定値と区別して表示し、「既定へ戻す」で `value: null` を送る。プロジェクトを開く・新しくするとエンジンはそのプロジェクトの設定で作り直す。

契約 v0.11.0: 話者識別を `SetAsrSettings { speakers }`（アプリ共通、初期 ON）と `SetProjectAsrSetting { setting: "speakers", value }`（プロジェクトの上書き）で切り替える。`settings` に `speakers`・`projectSpeakers`・`effectiveSpeakers` が加わる。反映はエンジンの作り直し（次の録音・認識から）。既知話者の範囲は `SetProjectKnownSpeakers { profileIds }`（声紋ストアの人の ID。`null` で限定しない。重複は `InvalidSetting`、声紋ストアにいない人は `UnknownVoiceprint`）で決め、.vdoc に参照として保存する（未保存の変更になり、Undo の対象ではない）。表示は `settings.knownSpeakers`（`{ id, name, available }` の並び。限定しなければ `null`）。範囲外の人と識別された発話には話者を付けない（強制的に割り当てない）ので、話者なしとして表示し、手で割り当てられるようにする。この PC の声紋ストアにいない人は `available = false`。

契約 v0.12.0: 本文の修正を確定すると、修正から見つけた用語の候補が `TermSuggested { segmentId, term, wrong }` で届くことがある（`wrong` は修正前の表記。空なら書き足した語）。自動では登録しないので、控えめな提案（例: 「『クバネティス』を辞書に登録」）として出し、ユーザーが選んだら `AddDictionaryTerm { dictionaryId, term, alias }`（`alias` に `wrong` を渡すと、次から誤記を用語に置き換える。同じ用語があれば別名だけ加える。規則違反は `InvalidSetting`、無い辞書は `UnknownItem`）を送る。無視しても何も起きない。候補を出すかは `SetAsrSettings { suggestTerms }`（`settings.suggestTerms`、既定 ON）。

契約 v0.13.0: 設定の書き出しは `ExportSettings { path }`、取り込みは `ImportSettings { path }`（場所は UI のファイル選択で決める。拡張子は `.json`）。書き出すのは ASR 設定・ホットワード・辞書で、声紋とプロジェクトの設定は含まない（画面にもそう書く）。取り込みは消さずに合わせる（設定の値は置き換え、ホットワードと辞書の語は足す。追加辞書は名前で合わせ、無ければ作る）。結果は `Notice`（`settingsExported` / `settingsImported`。英語モデルの無い PC で英語認識を取り込まなかったなどは `warning`）と `AsrSettingsChanged`・`DictionariesChanged`。形式・版・規則が合わなければ何も変えずに `InvalidSetting` と理由、ファイルを読み書きできなければ `FileAccess`。

契約 v0.31.0: 音声の書き出しは `ExportAudio { path }`（場所は UI の保存ダイアログで決める。拡張子は `.wav`）。原本が WAV ならバイト単位でそのまま、それ以外（圧縮音声・録音）は 32 bit float の WAV。受け付けたら別スレッドで書き、結果は `Notice`（`audioExported` / `audioExportFailed`）。書き出し中の次の書き出し・録音中は `Locked`、音声が無ければ `FeatureUnavailable`。書き出しは一時ファイルから置き換えるので、失敗しても既存のファイルを壊さない。文字起こしの書き出し（テキスト・字幕・Word・CSV）は UI が作り、Tauri の `write_export_file`（保存ダイアログで選んだパスにだけ書ける）で保存する。

契約 v0.32.0: 発話境界の時刻移動は `MoveSegmentBoundary { baseDocRevision, segmentId, to }`（W1-3）。`segmentId` の発話と文書順で次の発話の境界を `to` へ動かし、前は `[start, to)`、後は `[to, end)` になる（間の無音は境界に吸収）。本文・文字時刻・話者・ID は変えず、再認識もしない。1 回の Undo で戻る。次の発話が無い・時間が重なる・別のチャンクで始まるなら `SegmentsNotAdjacent`、範囲の外・文字時刻と矛盾する・発話ごとの時刻が無い（`timePrecision: "chunk"`）なら `NoValidTime`、再認識中の範囲に掛かれば `Locked`。UI はタイムラインの発話境界（点線）をドラッグか ↑↓ で動かし、Enter で確定する。チャンク境界と同じ操作で、Shift+←→・Alt+B は両方の境界を時刻順にたどる。

契約 v0.33.0: 再起動復旧の候補の `lifecycle` は `RecoveryLifecycleView`（`"active" | "interrupted" | "completed" | "cancelled"`、TYPE-001）。wire の文字列は前と同じで、未知の値は読み込みで拒否する。契約の整数（`u64`、TypeScript では `number`）は JavaScript の `Number.MAX_SAFE_INTEGER`（2^53−1）以下に限る（TYPE-002）。コアは超える値を送らずに誤りにし（Tauri はそのイベントだけを落として記録し、購読は続ける）、UI から超える値・小数・負の数が来ればコマンドを読み込まない。版の番号・サンプル位置・バイト数・件数はこの上限に届かない。

契約 v0.34.0: 入力デバイス（`InputDeviceView`）に `loopback`（PC の出力音を取る入力。ID は `loopback:` で始まり、`loopback:default` は既定の出力）を、一覧（`InputDevicesView`）に `loopbackSupported`（この OS でループバックを取れるか。Windows・macOS）を足した。ループバックは何も再生していないあいだ音が届かないので、録音は経過時間ぶんを無音で埋めて時間軸を保つ。

契約 v0.35.0: 波形を外した（v3.0 の編集画面に波形の表示が無いため）。`RequestWaveform`・`WaveformChanged`・Stream の `WaveformPeaks` と `WaveformView`・`WaveformState`・`WaveformLane` を削除。コアは音声のピークを作らず、以前の版の波形キャッシュ（アプリ管理領域の `peaks/`）は起動時に消す。

契約 v0.36.0: 校正の印と見出し・メモ、ホームの横断検索。`SegmentView` に `reviewed?`（校正済み、false は省く）・`heading?`・`note?` を追加（.vdoc の発話にも保存し、編集の履歴・元に戻すに入る）。コマンド `SetSegmentsReviewed { baseDocRevision, segmentIds, reviewed }`・`SetSegmentNote { baseDocRevision, segmentId, heading, note }`（見出しは 1 行 120 文字まで、メモは 2000 文字まで。超えると `InvalidSetting`。読み取り専用では拒否）・`SearchProjects { query }`・`ReplaceInSegments { baseDocRevision, ops }`（本文内の「すべて置換」。離れた発話の `replace`・`delete` をまとめて 1 回の Undo にする。各操作は 1 発話の中の範囲で、`insert` と発話をまたぐ範囲は `InvariantViolation`。`CommitSegmentEdit` の「未確定の変更を編集中の発話の外へ広げない」規則は変えない）。イベント `ProjectSearchResults { query, results: ProjectSearchResult[] }`（最近開いたプロジェクトの本文を別スレッドで読み、1 件につき最大 20 か所の抜粋と時刻、総数）。分割では左が印をすべて、右が校正済みだけを引き継ぐ。結合は全部が校正済みのときだけ校正済み、見出しは最初のもの、メモは改行でつなぐ。

契約 v0.37.0: 発話単位の変更履歴。コマンド `GetChangeHistory { segmentId? }`（null で全体）・`SetChangeHistorySettings { editorName?, recordChanges? }`（編集者名は前後の空白を除き、改行や 100 文字超は `InvalidSetting`、空は OS のログイン名に戻す）。イベント `ChangeHistory { segmentId?, records: ChangeRecordView[], total, verified }`（新しい順・最大 1000 件、`verified` はハッシュのつながりの検証結果）。`ChangeRecordView { at, author, label, segments: SegmentChangeView[], omitted }`、`SegmentChangeView { segmentId, before?, after? }`（追加は before なし、削除は after なし）。`AsrSettingsView` に `editorName`・`defaultEditorName`・`recordChanges` を追加。.vdoc 1.6 で任意の項目 `history/changes.json` を追加（無い・壊れた・形が違うときは空として開く。旧版は未知の項目として読み飛ばす）。`edit_inner` を通る操作の成功・元に戻す・やり直しを 1 件ずつ追記し、各記録は前の記録の `hash` を `prev` に持つ SHA-256 の鎖。新しい 5000 件・1 記録 200 発話まで（超えた発話は `omitted` に数える）。認識し直し・ASR の確定・話者名の変更は記録しない。編集のジャーナル（復旧）にも入る。

契約 v0.38.0: 録音の一時停止。コマンド `PauseRecording`・`ResumeRecording`（録音していない・止めている途中は拒否、同じ状態への切り替えは何もしないで受け付ける）。`RecordingState` に `paused` を追加。一時停止中はデバイスを開いたまま入力を読み捨て、録音ファイル・認識・録音時間（`capturedUntil`）を進めない。欠落（`.gaps`）にもしない。再開すると止めた位置の直後に続けて書くので、文書の時間軸は一時停止の間を詰めた一本になる。一時停止中も録音の扱い（取り込み・認識・保存・二重録音は受けない）。止める（`StopRecording`）と録音は終わり、次の録音は新しい文書で始める（UI は内容のある文書なら保存の確認をしてから新しい文書にする）。

契約 v0.39.0: 録音中のデバイスの変更。入力デバイスを失っても（USB ヘッドセットの抜き差し、OS の既定の変更など）録音を終えず、`paused` にして `recording.autoResume` を `waitingForDevice` にする（通知 `recordingDeviceChanged`、続けて失っても通知は 1 回）。コアは設定のデバイスを開き直し、開けなければ OS の既定を開く。開けたら `waitingForSound`（通知 `recordingDeviceRestored`）。新しいデバイスの形式は録音ファイルの形式に揃える。音を検出すると直前 0.3 秒を含めて自動で `recording` に戻り、`autoResume` は無くなる（通知 `recordingAutoResumed`）。`waitingForDevice` の間の `ResumeRecording` は `locked` で拒否する。手で一時停止・再開すると自動の再開はやめる。停止はいつでもできる。

契約 v0.40.0: 辞書ライブラリの拡張。`SetDictionaryCategories`（辞書ごとの登録カテゴリ。語が無くても残る。`terms` を添えると語の分類も同じトランザクションで置き換える＝カテゴリの改名・削除）。`TransferDictionaryTerms`（選んだ語をほかの辞書へ `move` / `copy`。転記先の同じ用語は置き換える。通知 `dictionaryTermsTransferred`）。`ImportDictionaryCsv`（`source` は `path`＝OS のドロップ、または `text`＝ファイルの選択で読んだ本文。UTF-8 か BOM 付き UTF-16。1 行目が見出し「用語・読み・別名・カテゴリ・重み」なら列の名前で読む。`replace` で全部置き換え、そうでなければ同じ用語は置き換えて無い語を足す。1 行でも規則に合わなければ行番号付きで拒否し何も変えない。通知 `dictionaryCsvImported`）。`DictionaryTerms` に `categories`（登録カテゴリ）を追加。登録カテゴリはアプリ管理 DB の設定の表に辞書ごとに置き、辞書を消すと消える（DB の版は上げない）。CSV の書き出しは UI が同じ形（UTF-8 BOM 付き、見出し「用語,読み,表示ゆらぎ,カテゴリ,重み」、表示ゆらぎ＝別名は「、」区切り）で作る。取り込みは別名の列を「別名」「表示ゆらぎ」「表示ゆらぎ1」「表示ゆらぎ2」…と何列でも読み、足し合わせる（同じ表記は 1 つ）。辞書の作成でも CSV を選べ、作った辞書へ `ImportDictionaryCsv` で取り込む。まとめて編集は見出し付きのグリッド（UI だけの変更。保存は `SetDictionaryTerms`）。

契約 v0.41.0: プロジェクトのメタ情報。`SetProjectMetadata { metadata }` で題名・説明・作成者・収録日時・場所・参加者・タグ・ユーザー定義の項目（`custom`＝`key`/`value` の並び）を丸ごと置き換える（前後の空白は除き、空は無し・空の行は捨てる。不正なら `InvalidSetting`。同じ内容なら何も届かない）。プロジェクトの変更として未保存になり .vdoc（版 1.7、`project.json` の `title`・`metadata`）に保存する。Undo の対象ではなく、読み取り専用では `Locked`。`ProjectView` に `metadata`（`ProjectMetadataView`）と `info`（`projectId`・`createdAt`・`createdBy`・最後に保存した `updatedAt`）を追加。UI はホームを「新規プロジェクト」（すぐ録音・音声/動画 1 件の取り込み・複数ファイルのバッチ・空のプロジェクト）と「プロジェクトを開く」（復旧・残った保存・最近開いたプロジェクト）に再編し、「音声を取り込む」画面をホームへ統合した（契約の変更は無し）。

契約 v0.42.0: 音声ファイル全体の文字起こしの停止と再開。`AsrStatus` に `jobId`（全体の文字起こし中だけ入る。`CancelJob` で止める対象。録音中の認識・再認識では入らない）と `resumable`（止めた文字起こしの続きがある）を追加。止めると確定済みの本文は残り、確定していない途中の発話は捨てる（通知 `recognitionStopped`）。`resumable` のとき `StartRecognition` は最後の確定区間の後ろから始め、時刻は音声全体の時間軸のまま続ける。止めたことは .vdoc の復旧情報（直近の認識が `cancelled`）で判断するので、開き直しても続けられる。続きでは話者の識別をやり直すため、声紋で識別した話者以外は、止める前と同じ人でも別の話者として付くことがある（話者の統合で直す）。最後まで認識した文書の `StartRecognition` は今まで通り `Locked`。

契約 v0.43.0: 同時発話の途中結果。`PartialView` に `others`（同時に話しているほかの入力チャンネルの最新の途中結果、チャンネル順。無ければ空）を追加。`text` は番号の一番小さいチャンネルのもの。1 つのチャンネルが確定してもほかの途中結果が残っていれば、`PartialCleared` ではなく残りの `PartialUpdated` が届く。チャンネルを分けた認識の Final は、時間の重なる発話も別々の Segment として開始の順に入る（末尾とは限らない）。話者の付け直しは「話者の自動修正」という 1 回の Undo 単位で届き、利用者が変えた話者と確認済みの発話は変えない。

契約 v0.9.0（P7, ADR-0005）: 状態は `AsrSettingsChanged { settings }`（購読開始時にも届く）。`settings` は `english`・`englishUnavailable`（英語モデルが無いなどの理由。あれば有効にできず `FeatureUnavailable`）・`normalize`・`hotwords`・`rejectedHotwords`（モデルが書けない文字を含むため使われない語）・`engine`・`hotwordsApply`・`storageProblem`（設定を保存できない理由。あれば変更はアプリを閉じると失われる）。`engine` と `hotwordsApply` は `applied` / `waitingForIdle`（録音・認識が終わってから反映）/ `applying`（エンジンの作り直し・モデルの読み込み中）/ `failed { reason }`（前の設定のまま。英語モデルが読めないなら英語なしで動く）。操作は `SetAsrSettings { english?, normalize? }`（変える項目だけ）と `SetHotwords { terms }`（一覧を置き換える。200 語・各 64 文字まで、`:`・改行・タブ・前後の空白・重複は `InvalidSetting`）。英語認識・正文化・辞書はエンジンの作り直しで反映するので「次の録音・認識から」、ホットワードは認識中でも「次の確定から」と表示する。変更は自動で保存する。


### APP-16 Dialogs & Menus（P1）

確認ダイアログは「対象・影響範囲・取り消せるか」を具体的に書く。少なくとも: 話者割当・新規話者・統合、声紋登録候補の確認、Segment分割・結合、Chunk境界確定、再認識（3区間を図示）、Revision復元、保存失敗、読み取り専用、共有ファイル競合・切断、未確定編集の確定／取り消し案内。

### APP-17 Error & Recovery（P1）

4区分で表示: 状態 / 影響 / 保全されているデータ / 次の操作（16.26.4）。復旧データ（録音一時ファイル・ジャーナル）は自動削除しない。音声の有効範囲（最後に永続化を確認した位置）を示す。

契約 v0.18.0: 起動時に `RecoveriesChanged { recoveries }`（残っていた録音。購読開始時にも届く）。1 件は `{ id, path, createdAt, sampleRate, channels, frames（有効な範囲）, discardedBytes（捨てた書きかけ）, problem }`。`problem` があるものは開けない（削除だけ）。操作: `ApplyRecovery { recoveryId, discardUnsaved? }`（新しい未保存のプロジェクトとして開く。`UnsavedChanges` なら確認して送り直す。保存すると録音ファイルは片付く）、`DiscardRecoveryLater { recoveryId }`（今回だけ一覧から外す。次の起動でまた出る）、`DeleteRecovery { recoveryId }`（利用者が確かめてから消す）。保存の一時ファイルは従来どおり `LeftoversChanged`・`RecoverLeftover`・`DiscardLeftover`。

契約 v0.19.0（ADR-0008）: `ProjectView.readOnly`（理由の文。無ければ編集できる）。ある間は編集・上書き保存が `Locked` で拒否されるので、編集の操作を無効にし、理由と「別名で保存すると編集できます」を常に見える場所に出す。開いたときに `Notice { code: "readOnly" }`。自動保存: `SetAutosaveInterval { minutes }`（`null` で無効、10〜120 分・10 分刻み）、現在値は `BackupsView.autosaveMinutes`（設定画面の保存の項目）。

契約 v0.20.0（ADR-0009）: `RecoveriesChanged` に未保存の編集も入る。`RecoveryView.kind`（`recording`・`edits`。無ければ録音）、編集のときは `projectPath`（元の .vdoc）・`title`・`createdAt`（最後に記録した日時）・`frames`（音声の長さ）。操作は録音と同じ `ApplyRecovery`・`DiscardRecoveryLater`・`DeleteRecovery`。戻すと Notice `editsRecovered`（元の .vdoc に重ねたか、新しいプロジェクトにしたかを文で示す）。

契約 v0.47.0: 同じ録音から来た音声と未保存の編集は 1 件にまとめる（`RecoveryView.kind` = `recordingWithEdits`。`frames`・`sampleRate`・`channels`・`createdAt`・`path` は録音のもの）。`ApplyRecovery` で音声と文字がそろった 1 つの未保存の文書として開き、保存が終わるまで両方のファイルを残す。`DiscardRecoveryLater`・`DeleteRecovery` は両方に効く（消すのは利用者が選んだときだけ）。片方しか無い・対応を決められない・時間軸が合わないときは、今までどおり別々に出す。音声を開けなければ `FileAccess` で断り、別々の項目に戻す。

契約 v0.21.0: `RevisionView.note`（復旧したものを保存した版の注記。保存履歴の一覧に出す）。

契約 v0.22.0（APP-08）: `RecentProjectsChanged { projects }`（最近開いたプロジェクト。新しい順・最大 20 件。購読開始時・開く・保存・外す・調べ直しで届く）。
1 件は `{ path, name, folder, openedAt, modifiedAt?, state, reason? }`。`state` は `available`（開いて保存できる）・`readOnly`（開けるが書けない。
ファイル・フォルダが読み取り専用、または他の PC・アプリが編集中。`reason` に誰か）・`unavailable`（見つからない・読めない。`reason`）。
状態は調べた時点のもので、開いてみるまで確かではない。表示は「利用可能」「読み取り専用」「アクセス不可」と `reason`。
操作: 開く・閲覧は `OpenProject { path }`（読み取り専用なら `ProjectView.readOnly` 付きで開く）、`unavailable` は「場所を確認」（`folder` を示す。開けば
`ProjectUnreadable`）。`ForgetRecentProject { path }`（一覧から外す。ファイルは変えない）、`RefreshRecentProjects`（ホームを開いたとき・ドライブを
つないだ後に調べ直す）。一覧はアプリ管理 DB に残る（次の起動でも出る）。

---

## 6. 拒否理由コードと表示

| code | 起きる操作 | 表示の要点 | 根拠 |
|---|---|---|---|
| `Locked` | 再認識対象の編集・再生・重複再認識 | 再認識中のため操作できない。対象外は操作可 | 7章 |
| `Saving` | 保存中の編集 | 保存が終わるまで編集できない | 16.7, 10.1 |
| `StaleRevision` | 編集の確定・Undo | 対象が別の操作で変わった。最新状態で再操作 | 16.29.4 |
| `NoValidTime` | ループ再生 | このSegmentは有効な音声時間がないため再生できない | 16.22 #18 |
| `NoTargetSegment` | 全Segmentを選択して入力 | 入力先のSegmentがない（ADR-0002 I-1） | 16.21.2 |
| `SplitAtEdge` | 先頭・末尾での分割 | 先頭・末尾では分割できない | 16.22 #14 |
| `SplitTimeUndetermined` | 音の長さが足りない発話の分割 | 前後に音を残せないため分割できない | 16.21.7, ADR-0002 I-22 |
| `MergeNotAdjacent` | 離れたSegmentの結合 | 隣接していないSegmentは結合できない | 16.22 #13 |
| `ChunksNotAdjacent` | 離れたChunkの結合 | 隣接していないChunkは結合できない | 6.5 |
| `GraphemeBoundary` | 結合文字だけの挿入等 | 前後の文字と結合してしまうため挿入できない | 16.25, ADR-0002 I-10 |
| `PendingEdit` | 未確定編集中の別Segment移動・編集 | 1 つの範囲の操作に分けて送り直す | 16.22.1 |
| `InvariantViolation` | 上記以外の整合性違反 | 操作は適用されず元の状態のまま | 16.35.3 |
| `MemoryLimited` | メモリ不足で制限中の機能 | この環境では録音停止中のみ利用可能、等 | 16.37.4 |
| `FeatureUnavailable` | 利用不可の機能（例: 封印不可の声紋） | 理由を表示（`FeatureState.unavailable.reason`） | 16.37.3 |
| `UnsavedChanges` | 未保存の変更がある状態での新規・開く・閉じる・取り込み・録音開始 | 保存するか破棄するかを確認。破棄なら `discardUnsaved: true` | 4.5, ADR-0003 V-5 |
| `SaveLocationRequired` | 保存先の無い `Save` | 保存先を選ぶダイアログ → `SaveAs` | 4章 |
| `ProjectUnreadable` | 開けない .vdoc | 理由（壊れている・新しい版・危険な中身など）。ファイルは変えていない。修復・上書きの操作を出さない | 16.9, 16.18.10 |
| `UnknownItem` | 無い Revision・バックアップ・一時ファイルの指定 | 一覧が古い。最新の一覧で選び直す | ADR-0003 §5〜§7 |
| `InvalidSetting` | 範囲外の設定値（バックアップの周期など） | 設定できる範囲を表示 | 16.19.14 |
| `FileAccess` | 指定したファイルを読み書きできない（設定の書き出し・取り込み） | 理由を出し、別の場所を選び直せるようにする | 16.19.8 |

---

## 7. 未決事項・デザイン上の仮置き

| # | 事項 | 扱い |
|---|---|---|
| U1 | `autoReplaced` 表示を消すタイミング | 決定（v0.17.0, ADR-0007 §3）: コアは置き換えた文のまま未編集の間だけ出す。見せる長さは UI が `at` で決める（推奨: 次の利用者の操作まで、または数秒でフェード） |
| U2 | 提案（suggestions）の見せ方と適用操作 | 決定（v0.17.0）: `ApplySuggestion`（1 Undo 単位）・`DismissSuggestion`。同じ `from`/`to` は同じ箇所の候補 |
| U3 | 本文と波形の同期データ（§3.6 案A/B） | 当面は Segment の `start`/`end` で同期する（文字時刻のない文字と同じ扱い）。文字単位は後続で案B |
| U4 | ステータスバーの優先度順（§APP-01） | 本書の案。デザインで検証 |
| U5 | 波形の未永続化区間の見せ方 | デザインで案を作る。仕様は「保存済みと見せない」 |
