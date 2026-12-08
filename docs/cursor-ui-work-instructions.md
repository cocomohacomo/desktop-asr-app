# Cursor 向け UI 作業指示書（契約 v0.20.0）

- 対象: `apps/desktop/src`（React）。pen.dev のデザイン（`design/desktop-asr.pen`）を画面ごとに React にし、コアの契約へつなぐ。
- 正本: 基本仕様 `docs/basic-specification.md`、画面と契約の対応 `docs/ui-state-contract.md`、型 `packages/contract-ts`（Rust の `crates/contract` から生成）。
- 日付: 2026-12-07
- **2026-12-08 から UI（`apps/desktop/src/**`）もコア側（Claude）が直す。** 編集画面（APP-01）とホーム（APP-08）はデザインに合わせ直した（比較の画像は `docs/ui-compare/`、撮り方は `tools/design/compare.cjs`）。Cursor は `design/**` の更新と Windows 実機の確認を受け持つ。下の担当表は 2026-12-07 時点のもの。

## 1. 担当の分け方（守ること）

| 場所 | 担当 | 備考 |
|---|---|---|
| `design/**` | Cursor | |
| `apps/desktop/src/**` | Cursor | ただし下の 2 ファイルを除く |
| `apps/desktop/src/backend/Backend.ts`・`tauriBackend.ts` | コア側 | 変えたいときは依頼する |
| `packages/contract-ts/src/generated/**` | 生成物 | 手で書き換えない（`pnpm contract:generate`） |
| `crates/**`・`apps/desktop/src-tauri/**`・`docs/adr/**` | コア側 | |

- 契約に無い操作は UI で作らない（UI 側で結果のデータを組み立てない）。足りなければ「必要なコマンド・イベント」を書いて依頼する。
- コアのブランチ（`claude/clever-mayer-kpafh6`）は main を取り込み済み。UI の作業は main から分けたブランチで行い、main へマージする。コア側がその後 main を取り込む。

## 2. すぐ直すこと

1. `apps/desktop/src/styles/tokens.css` の `--layout-center-minWidth` を `--layout-center-min-width` にする（`MainEditor.module.css` が参照している名前）。今は 3 列の指定ごと無効になり、チャンク一覧が全幅になって本文・波形・設定が見えない。
2. `package.json` の `tauri`・`contract:generate` のスクリプトを消さない（main へのマージで一度消えていた。コアのブランチで戻してある）。
3. 起動画面は `MainEditor`（`main.tsx`）。`DevShell.tsx` は使っていないので消してよい。

## 3. 共通のつなぎ方

- 購読: `backend.subscribe` で `CoreEvent` を受ける。購読を始めると、文書・状態の一式（`DocumentSnapshot`・`UndoStateChanged`・`StatusChanged`・`PlaybackStateChanged`・`VoiceprintsChanged`・`ProjectChanged`・`BackupsChanged`・`LeftoversChanged`・`RecoveriesChanged`・`WaveformChanged`・`AsrSettingsChanged`・`DictionariesChanged`・`AppDbBackupsChanged`・`BatchChanged`）が届く。各画面は届いた値をそのまま表示する。
- 文書: `DocumentPatch` を `applyPatch` で当てる。当てられなければ `GetDocumentSnapshot` を送る（`useDocumentSession` が実装済み）。
- 文書を変えるコマンドには、手元の `docRevision` を `baseDocRevision` に入れる。`StaleRevision` で拒否されたら、最新の文書で操作をやり直せるようにする（入力中の文字は捨てない）。
- コマンドの結果は「受理/拒否」だけ。状態の変化はイベントで届く。拒否の `code` は ui-state-contract §6 の表のとおりに出す。
- 高頻度の値（再生位置・入力レベル・録音の先頭）は `subscribe_stream` の `StreamEvent`（`PlaybackPosition`・`InputLevel`・`RecordingHead`）。React の state へ毎回入れず、ref と `requestAnimationFrame` で描く。
- 契約の版: `backend.contractVersion()` と `CONTRACT_VERSION` が違えば、ヘッダーに出す（実装済み）。

## 4. 画面ごとのコマンドとイベント

契約 v0.18.0 で、画面の操作に必要なコマンドはそろった。

| 画面 | 表示に使うイベント | 操作（コマンド） |
|---|---|---|
| APP-01 メイン（待機） | `DocumentSnapshot`/`DocumentPatch`、`StatusChanged`、`UndoStateChanged`、`ProjectChanged` | `Save`、`Undo`、`Redo`、`OpenProject` |
| APP-02 録音 | `StatusChanged`（`recording`）、`PartialUpdated`/`PartialCleared`、`FinalCommitted`、Stream `InputLevel`・`RecordingHead` | `StartRecording`、`StopRecording` |
| APP-03 再生 | `PlaybackStateChanged`、`WaveformChanged`、Stream `PlaybackPosition` | `SetPlaybackMode`、`SetLoopSegment`、`Seek`、`SetRate`、`SetVolume`、`RequestWaveform` |
| APP-04 編集 | `DocumentPatch`（`editProtected`・`autoReplaced`・`suggestions`）、`TermSuggested` | `CommitSegmentEdit`、`SplitSegment`、`MergeSegments`、`MergeChunks`、`AssignSpeaker`、`ApplySuggestion`、`DismissSuggestion`、`AddDictionaryTerm` |
| APP-05 再認識 | `RecognitionLockChanged`、`SegmentView.locked`、`StatusChanged`（`asr`） | `RequestReRecognition`、`ReRecognizeRange`（範囲で分ける）、`MoveChunkBoundary`（既存の境界を動かす）、`CancelJob`。仮境界は UI だけが持ち、Enter で確定・Esc で元へ |
| APP-06 保存 | `StatusChanged`（`save`）、`ProjectChanged`、`Notice`（`saved`/`saveFailed`/`saveConflict`） | `Save`、`SaveAs`（`SaveLocationRequired` ならファイル選択を出す） |
| APP-07 狭い幅 | APP-01〜06 と同じ | 同じ |
| APP-08 ホーム・プロジェクト | `ProjectChanged`、`BackupsChanged`、`LeftoversChanged`、`AppDbBackupsChanged` | `NewProject`、`OpenProject`、`CloseProject`、`ImportAudio`、`RestoreRevision`、`BackupProject`、`RestoreBackup`、`SetBackupInterval`、`RecoverLeftover`、`DiscardLeftover`、`BackupAppDb`、`RestoreAppDb`（`UnsavedChanges` なら確認して `discardUnsaved: true` で送り直す） |
| APP-09 音声の取り込み | `ProjectChanged`、`StatusChanged` | `ImportAudio` |
| APP-10 バッチ | `BatchChanged`、`StatusView.batch`、`Notice`（`batch*`） | `EnqueueBatch`、`PauseBatch`、`ResumeBatch`、`CancelBatchJob`、`CancelBatch`、`RetryBatchJob`、`RetryFailedBatch`、`RelocateBatchInput`、`RemoveBatchJob` |
| APP-11 検索・履歴 | `ProjectChanged`（Revision の一覧） | `RestoreRevision`。全文検索は UI 内（文書の射影から） |
| APP-12 話者ライブラリ | `VoiceprintsChanged`、`FeatureStates` | `RefreshVoiceprints`、`EnrollVoiceprint`、`RenameVoiceprint`、`SetVoiceprintActive`、`DeleteVoiceprint` |
| APP-13 辞書 | `DictionariesChanged`、`DictionaryTerms` | `CreateDictionary`、`RenameDictionary`、`DeleteDictionary`、`SetDictionaryTerms`、`AddDictionaryTerm`、`RequestDictionaryTerms`、`SetProjectDictionaries` |
| APP-14 設定 | `VoiceprintsChanged`（バックアップ）、`AppDbBackupsChanged` | `BackupVoiceprints`（パスフレーズは 8 文字以上）、`RestoreVoiceprints`、`ExportSettings`、`ImportSettings` |
| APP-15 ASR 設定（右ペイン） | `AsrSettingsChanged`（値・スコープ・反映時期・`apply`）、`FeatureStates` | `SetAsrSettings`、`SetProjectAsrSetting`、`SetProjectKnownSpeakers`、`SetHotwords` |
| APP-16 ダイアログ・メニュー | 各画面と同じ | 各画面と同じ |
| APP-17 エラー・復旧 | `RecoveriesChanged`（残った録音）、`LeftoversChanged`（残った保存の一時ファイル）、`Notice` | `ApplyRecovery`、`DiscardRecoveryLater`、`DeleteRecovery`、`RecoverLeftover`、`DiscardLeftover` |

## 5. 決まったこと（契約 v0.17.0）と、デザインで決めること

| # | 内容 |
|---|---|
| U1 | `autoReplaced` は、コアが「置き換えた文のまま、利用者が編集していない間」だけ送る。いつまで見せるかは UI が決める。推奨は、次の利用者の操作まで出すか、数秒でフェードすること。色だけで示さない |
| U2 | `suggestions` は本文の範囲（`from`〜`to`、書記素）と置き換え文。同じ `from`/`to` は同じ箇所の候補（同音語・補正の選択肢）として並べる。適用は `ApplySuggestion`（利用者の編集として 1 Undo 単位）、取り下げは `DismissSuggestion`（同じ箇所の候補もまとめて消える）。`UnknownItem` で拒否されたら、本文が変わって使えなくなった提案として静かに消す |
| U3 | 本文と波形の同期は、当面 Segment の `start`/`end` で行う。文字単位の時刻は後で追加する |
| U4 | ステータスバーの優先度順。ui-state-contract §APP-01 の案で作り、実データで確かめる |
| U5 | 波形の、まだ永続化していない区間。保存済みに見せない見た目をデザインで決める（録音中は `RecordingHead` より後ろ） |

## 6. UI 側で確かめる受入テスト

| ID | 合格条件 | 確かめ方 |
|---|---|---|
| AT-022 | 波形を直接スクロールしたら、利用者が明示的に戻すまで本文との同期に戻らない | 波形のスクロール中も再生位置が進むことを Mock で再現し、同期が自動では戻らないことを Vitest で確かめる |
| AT-005（UI 部分） | Final の直後に編集していても、後から届いたイベントで編集中の文字を上書きしない | 未確定の入力を持ったまま `DocumentPatch` を当てる Vitest |
| AT-004（UI 部分） | Partial が大量に来ても UI が詰まらない | Mock で Partial を高頻度に流し、描画を間引いていることを確かめる |
| リリース判定 7 | 主要な操作がキーボードだけでできる。フォーカスが見える | 画面ごとに Tab 順と、ショートカットの一覧 |

## 7. 進める順番（推奨）

1. §2 を直す。
2. APP-04（編集）: `CommitSegmentEdit`・Undo/Redo・提案（U1・U2）。Mock Backend に「提案のある文書」「自動置き換え直後」のシナリオを足す。
3. APP-02・APP-03（録音・再生・波形）。Stream のイベントで描く。
4. APP-06・APP-08・APP-17（保存・プロジェクト・復旧）。
5. APP-15・APP-12・APP-13・APP-14（設定・話者・辞書）。
6. APP-10（バッチ）、APP-05（再認識）、APP-11、APP-16、APP-07。

## 8. 1 画面ごとの完了条件

- `pnpm typecheck && pnpm test && pnpm build` が通る。
- Mock Backend のシナリオ（`?scenario=…`）で、その画面の主な状態（空・通常・処理中・失敗・拒否）を出せる。
- pen.dev の該当フレームとのスクリーンショットの比較を PR に付ける（1440×900 と最小幅）。
- 契約に無い操作を勝手に作っていない。足りないものは PR の説明に「必要な契約」として書く。

## 9. 第 2 弾（2026-12-07、main `b9ab1cb` 時点の確認から）

現状: APP-01〜17 の画面はそろい、型検査・テスト・ビルドは通る。契約は v0.18.0（main に取り込み済み）。
下のコマンド・イベントがまだ UI から使われていない。上から順に進める。

### 9.1 まだつながっていない操作

| 優先 | 画面 | 足すもの | 要点 |
|---|---|---|---|
| 1 | APP-17 | `RecoveriesChanged`、`ApplyRecovery`、`DiscardRecoveryLater`、`DeleteRecovery` | 起動時に残っていた録音の一覧。`LeftoverBanner` と同じ場所に出す。音声の有効な長さ（`frames / sampleRate`）と、捨てた書きかけ（`discardedBytes > 0` なら「最後の数秒が失われた可能性」）を出す。`problem` があるものは削除だけ。`UnsavedChanges` は `unsavedFlow` で確認して `discardUnsaved: true` で送り直す。削除は確認ダイアログを出す |
| 2 | APP-04 | `SplitSegment`、`MergeSegments`、`MergeChunks`、`AssignSpeaker` | 分割はキャレット位置（`at`）。結合は選んだ隣り合う Segment／Chunk。拒否（`SplitAtEdge`・`SplitTimeUndetermined`・`MergeNotAdjacent`・`ChunksNotAdjacent`）は ui-state-contract §6 の文言で出す。話者は Segment 全体か文字範囲（`AssignSpeakerTarget`） |
| 3 | APP-05 | `MoveChunkBoundary`、`ReRecognizeRange` | 波形で Chunk の境界ハンドルをドラッグ／キーで動かす間は UI だけの仮境界（16.23.6: 境界ハンドルと範囲選択を同じドラッグで同時にしない）。Enter で `MoveChunkBoundary { chunkId（境界の左の Chunk）, to }`、Esc で元へ。波形の範囲選択から Enter で `ReRecognizeRange { from, to }`。`NoValidTime`（1 秒未満）・`ChunksNotAdjacent` は境界のそばに出す |
| 4 | APP-03 | `Seek`、`SetLoopSegment` | 波形のクリックは `Seek`（再生の開始・停止はしない, 16.23.5）。Segment ループ中は、キャレットの Segment を `SetLoopSegment` で送る |
| 5 | APP-09・APP-01 | `StartRecognition` | 取り込んだ後に「文字起こしを開始」。エンジンが準備中・使えない（`FeatureUnavailable`）ときはボタンを無効にして理由を出す |
| 6 | APP-15 | `SetProjectKnownSpeakers` | プロジェクトで認識する登録話者（声紋）を選ぶ。`UnknownVoiceprint` は一覧を読み直す |
| 7 | APP-13 | `SetDictionaryTerms` | 語の一覧をまとめて置き換える（貼り付け・並べ替え）。1 語ずつは `AddDictionaryTerm` |

### 9.2 まだ受けていないイベント

| イベント | 使い方 |
|---|---|
| `RecoveriesChanged` | 9.1 の 1 |
| `TermSuggested` | 本文を直したときの「辞書に追加しますか」。控えめな提案として出し、承諾で `AddDictionaryTerm`。無視しても何も起きない |
| `FinalCommitted` | 録音・認識中、利用者が本文をスクロールしていなければ新しい Segment まで追う（スクロール中は追わない。波形と同じ考え方） |

### 9.3 仕上げ

- キーボード: 今キーを扱うのは 2 ファイルだけ。基本仕様 16.24（Shift+矢印のフォーカススコープ）とリリース判定 7 に合わせ、本文・波形・Chunk 一覧・右ペインそれぞれで主な操作をキーボードだけでできるようにする。ショートカットの一覧をヘルプ（APP-16）に出す。
- Mock Backend: シナリオが少ない。少なくとも `recoveries`（残った録音 2 件、うち 1 件は壊れている）、`suggestions`（提案と自動置き換え）、`reRecognition`（ロック中）、`batch`（各状態の Job）、`saveFailed` を足す。画面ごとの状態をブラウザで確かめられるようにする。
- `DevShell.tsx` は使っていないので消す。
- 実機の確認: `pnpm tauri dev` で、取り込み → 文字起こし → 編集 → 保存 → 開き直し、の流れを 1 回通し、気づいた点を PR に書く（コア側の不具合なら依頼する）。

### 9.4 完了条件

§8 と同じ。加えて、9.1・9.2 のコマンド・イベントが UI から使われていること（`apps/desktop/src` の mock 以外で参照がある）。

## 10. 検証結果（追記 2026-12-07・§9.3 仕上げ後）

### 10.1 コマンド実行結果

| コマンド | 結果 |
|---|---|
| `pnpm --filter desktop typecheck` | 成功 |
| `pnpm --filter desktop test` | 成功（14 files / 31 tests） |
| `pnpm --filter desktop build` | 成功 |
| `pnpm --filter desktop tauri -- --version` | CLI 2.13.0 確認。この環境に `cargo`/`rustc` が無く `tauri dev` 通しは未実行（コア側 Rust 環境で確認が必要） |

### 10.2 この追記までの実装メモ

| 項目 | 状態 | 備考 |
|---|---|---|
| §2 tokens / scripts | 完了 | `--layout-center-min-width`、desktop `tauri` スクリプト復元 |
| APP-04 Split/Merge/Assign | 接続済み | Transcript ツールバー + Mock `editOps` |
| APP-04 MergeChunks | 接続済み | ChunkList「結合」+ キー `M` |
| キーボード（16.22.5 / 16.34.1） | 接続済み | Space 再生、Ctrl+1/2/3 ペイン、Shift+←→ Chunk、波形 Shift+↑↓、`:focus-visible` |
| ショートカット一覧（APP-16） | 接続済み | MainEditor ショートカットパネルを拡充 |
| AT-004 / AT-005 / AT-022 | 完了 | Vitest |
| Mock `suggestions` | 追加 | `?scenario=suggestions`（editing と同内容） |
| §9.1 Recoveries | 接続済み | `RecoveryBanner` + Mock `recoveryOps` / `?scenario=recoveries` |
| §9.1 Seek / SetLoopSegment | 接続済み | 波形クリック Seek、Segment 選択でループ対象更新 |
| §9.1 MoveChunkBoundary / ReRecognizeRange | 接続済み | 境界ドラッグ・Shift 範囲選択、Enter/Esc |
| §9.1 StartRecognition | 接続済み | AppHeader「文字起こし開始」/ Ctrl+Shift+R |
| §9.1 SetProjectKnownSpeakers | 接続済み | AsrSettingsPane |
| §9.1 SetDictionaryTerms | 接続済み | LibrariesScreen 一括置換 |
| §9.2 TermSuggested / FinalCommitted | 接続済み | Notice から辞書追加、本文追従 |
| DevShell.tsx | 削除済み | main.tsx は AppShell |

## 11. 第 3 弾（契約 v0.19.0・v0.20.0 の追加分）

§9 の後に進める。詳細は ui-state-contract の APP-17 の節、ADR-0008・ADR-0009。

| 優先 | 画面 | 足すもの | 要点 |
|---|---|---|---|
| 1 | 全体・APP-04 | `ProjectView.readOnly` | ある間は編集の操作（本文・分割・結合・話者・再認識・Undo/Redo・上書き保存）を無効にし、理由と「別名で保存すると編集できます」を常に見える場所に出す。押しても `Locked` で拒否される。開いたときの Notice `readOnly` は警告として出す |
| 2 | APP-17 | `RecoveryView.kind`・`projectPath`・`title` | 一覧で録音（`recording`／無し）と未保存の編集（`edits`）を分けて示す。編集は「元の .vdoc・題名・最後に記録した日時」。戻すのは `ApplyRecovery`（`UnsavedChanges` なら確認して送り直す）。Notice `editsRecovered` の文をそのまま出す |
| 3 | APP-16（設定・保存） | `SetAutosaveInterval { minutes }`・`BackupsView.autosaveMinutes` | 自動保存: 無効／10〜120 分（10 分刻み）。既定は無効。保存先の無い新規は自動保存しない旨を添える |

Mock Backend: `readOnly`（ほかの PC が編集中の .vdoc）と `recoveries` に編集 1 件を足す。

## 12. 検証結果（追記 2026-12-07・§11 実装後）

### 12.1 コマンド実行結果

| コマンド | 結果 |
|---|---|
| `pnpm --filter desktop typecheck` | 成功 |
| `pnpm --filter desktop test` | 成功（14 files / 33 tests） |
| `pnpm --filter desktop build` | 成功 |

### 12.2 実装メモ

| 項目 | 状態 | 備考 |
|---|---|---|
| §11.1 `readOnly` | 接続済み | `ReadOnlyBanner`・編集操作無効・Mock `?scenario=readOnly`・`Locked` |
| §11.2 Recovery `kind`/`edits` | 接続済み | `RecoveryBanner` 分岐・`editsRecovered` Notice・recoveries に編集 1 件 |
| §11.3 `SetAutosaveInterval` | 接続済み | HomeScreen 自動保存セレクト・`BackupsView.autosaveMinutes` |
| 契約型 | 取り込み | core ブランチから v0.19/v0.20 生成物 |

## 13. 実機確認で見つかった UI の点（2026-12-07、`tools/e2e/smoke.mjs`）

取り込み → 文字起こし → 編集 → 保存 → 開き直しは実機（Linux・WebKitGTK）で通った。コア側の不具合（Segment 全文の置換が `NoTargetSegment`）は修正済み。UI 側で直すもの:

| 優先 | 内容 |
|---|---|
| 1 | 編集画面に復旧のバナーが出ると、ページ全体がスクロールしてヘッダーが画面外に出る。バナーは本文の領域の中でスクロールさせるか、件数だけ出して一覧はホームへ |
| 2 | Segment の編集を始める操作がダブルクリックだけ。キーボードで始められるようにする（例: Segment にフォーカスして Enter／F2。リリース判定 7） |
| 3 | Notice の見出しに内部コード（`asrInitWarnings`・`saved` 等）がそのまま出る。利用者向けの見出しにする（コードは詳細にだけ） |
| 4 | 拒否の表示が `NoTargetSegment: …` とコード付き。文だけにする |
| 5 | 起動直後がホームでなく空の編集画面。基本仕様のとおりホームから始める（残ったデータがあれば先に復旧を確認） |
| 6 | 録音・編集の復旧の一覧で、編集（`kind: edits`）が「有効長 …・Hz」と録音の表示になっている（§11 の 2 で対応） |
| 7 | 保存履歴（APP-11 等）で `RevisionView.note`（契約 v0.21.0）があれば版の横に出す（復旧したものを保存した版） |

## 14. 検証結果（追記 2026-12-08・§13 実機 UI 指摘対応）

### 14.1 コマンド実行結果

| コマンド | 結果 |
|---|---|
| `pnpm --filter desktop typecheck` | 成功 |
| `pnpm --filter desktop test` | 成功（15 files / 35 tests） |
| `pnpm --filter desktop build` | 成功 |

### 14.2 実装メモ

| 項目 | 状態 | 備考 |
|---|---|---|
| §13.1 復旧バナー | 接続済み | 編集画面は `RecoverySummary`（件数＋ホームへ）。一覧はホーム |
| §13.2 Segment 編集開始 | 接続済み | Enter / F2（フォーカス時） |
| §13.3 Notice 見出し | 接続済み | `noticeLabels`（コードは title 詳細） |
| §13.4 拒否表示 | 接続済み | StatusBar は message のみ |
| §13.5 起動画面 | 接続済み | `AppShell` 既定 `home` |
| §13.6 Recovery edits 表示 | 済 | §11.2 |
| §13.7 Revision note | 接続済み | Home / SearchHistory |

## 15. コードレビュー・配布ビルドで見つかった UI の点（2026-12-07、`docs/code-review-2026-12-07.md`）

| 優先 | 内容 |
|---|---|
| 1 | 編集画面に復旧の案内（「ホームで確認」）が出ると、まだページ全体がスクロールしてヘッダーが画面外に出る。案内は固定の高さのバーにし、本文の領域だけがスクロールするようにする |
| 2 | `useDocumentSession` の `DocumentPatch` 処理で、`setDocument` の更新関数の中から `GetDocumentSnapshot` を呼んでいる。更新関数は副作用なしにし、適用できなかったことを外で判定して呼ぶ |
| 3 | Notice の見出しと本文が同じ文なら本文を出さない |
| 4 | 英語モデルが無いときの表示を「未導入（任意）」程度にし、パスは詳細にだけ出す |

## 16. 検証結果（追記 2026-12-08・§15 コードレビュー UI 指摘対応）

### 16.1 コマンド実行結果

| コマンド | 結果 |
|---|---|
| `pnpm --filter desktop typecheck` | 成功 |
| `pnpm --filter desktop test` | 成功（15 files / 37 tests） |
| `pnpm --filter desktop build` | 成功 |

### 16.2 実装メモ

| 項目 | 状態 | 備考 |
|---|---|---|
| §15.1 復旧案内バー | 接続済み | 固定高 36px・shell/workspace overflow hidden |
| §15.2 DocumentPatch | 接続済み | `documentRef` で外判定 → `GetDocumentSnapshot` |
| §15.3 Notice 重複本文 | 接続済み | `shouldShowNoticeMessage` |
| §15.4 英語モデル表示 | 接続済み | 「未導入（任意）」、パスは title |

## 17. デザイン（pen.dev）へ合わせ直す（2026-12-08、`docs/app-structure-review-2026-12-08.md` §3）

今の UI は機能はそろっているが、画面の構成が `design/desktop-asr.pen` から大きく離れている（`docs/ui-compare/` の比較）。
機能（契約の Command・イベントの使い方）は変えずに、**見た目と配置をデザインのフレームに合わせる**。

### 進め方

1. 画面ごとに、pen.dev で該当のフレームを開き、`node tools/design/compare.cjs "<フレーム名>" "?scenario=<名前>" ui-compare/out/<APP>`
   でデザインとアプリを同じ 1440×900 で撮って比べる（Mock を `pnpm --filter desktop exec vite --port 5199` で起動しておく）。
   `penrender.py` は近似（アイコンは枠だけ）なので、細部は pen.dev の画面を正とする。
2. トークン（色・余白・角丸・文字の大きさ）は `ui-library.pen` の変数と CSS 変数を突き合わせる（例: 本文 17px・行間 1.7、
   ヘッダー 44px、ステータスバー 32px、左 259px・右 288px）。
3. 順番: APP-01（編集・待機）→ APP-04（編集中）→ APP-02/03/05/06（録音・再生・再認識・保存）→ APP-08（ホーム）→ APP-09〜14 → APP-15〜17 → APP-07（1024×768）。
4. 画面ごとに比較の画像（`*-design.png` / `*-app.png`）を `docs/ui-compare/` に置き、違いが残るなら理由を下の表に書く。

### APP-01 で必ず直すこと

| 部分 | 直すこと |
|---|---|
| ヘッダー | 1 行（アプリ名・プロジェクト名、右に「開く」「保存」とアイコンのボタン）。録音・文字起こし・やり直しなどはアイコンのボタンかメニューへ。「保存済み」の行・ペインの開閉の行・再生のスライダーの行は無くす（ペインの開閉は各ペインの見出しのアイコン、再生は本文の見出しの右） |
| ステータスバー | ヘッダーの下に 1 行（録音・マイク・認識・保存の状態）。`StatusView` の値を日本語で |
| 左: チャンク | 検索欄・絞り込み、「チャンク 01」・`00:00 – 00:12`、選択中の強調、下に「音声全体」と長さ。行ごとのチェックボックスは複数選択のときだけ |
| 中央: 本文 | 話者の札と `00:01:01.200`（時刻の精度は設定どおり）、本文 17px・行間 1.7。分割・結合・話者の割り当ては選択したときのツールバーか右クリックのメニュー（`Editing / 05 Context menus`）。下の帯（カーソルの時刻・再生状態・「話者」「時刻」の切替） |
| 波形 | 縦の波形・時刻の目盛り・チャンクの区切り・再生位置・表示範囲（`02 Waveform detail`） |
| 右: 認識設定 | フォーム（APP-15）。`available`・`modelDependent`・`experimental`・`unavailable` などの**内部の値を画面に出さない**（日本語の説明にする: 使える／モデル次第／試験中／使えない＋理由） |

### APP-08 ホーム

左のナビ（ホーム・音声を取り込む・バッチ処理・検索・履歴・話者ライブラリ・辞書ライブラリ・設定）と、3 枚のカード（新規・開く・
音声から作成）。保存履歴・バックアップ・DB のカードは設定（APP-14）へ移す。「最近開いたプロジェクト」の表は契約 v0.22.0 の
`RecentProjectsChanged`（`docs/ui-state-contract.md` の v0.22.0）で作る。ホームを開いたら `RefreshRecentProjects`、絞り込みは UI で、
行の操作は状態ごとに「開く」（available）・「閲覧する」（readOnly）・「場所を確認」（unavailable）、一覧から外すは `ForgetRecentProject`。

### 守ること

- 契約の型・コマンドの使い方は変えない。デザインにあって契約に無い値は、下の表に書く（Claude が足す）。
- 1 画面ずつ main へ。各回 `pnpm typecheck`・`test`・`build` を通す。

### 結果・契約に足りない値

| 画面 | 状態 | 残った違い・足りない値 |
|---|---|---|
| | | |
