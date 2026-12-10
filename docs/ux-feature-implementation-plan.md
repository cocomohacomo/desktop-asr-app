# 機能・UX Deepレビュー実装計画

- 基準仕様: docs/basic-specification.md v3.14
- 基準UI契約: docs/ui-state-contract.md
- 基準コミット: 05f2237400d100408bfeb5b9a296de9cc72d78b4
- 方針: P0のデータ整合性を先に修正し、その後に編集UX、音声/ASR、ライブラリ、エラーUXを実装する。
- 完了の定義: コード実装、回帰テスト、Windows/Linux CI、該当する実機受入を別々に記録する。CI成功だけで実機受入済みとはしない。

## 1. 実装トラッカー

| ID | 領域 | 要求 | 優先度 | 変更候補 | 受入条件 |
|---|---|---|---|---|---|
| UX-01 | 編集基盤 | DOM UTF-16位置とUnicode書記素位置の変換を一元化 | P0 | textOffsets.ts, Transcript.tsx | 結合濁点・絵文字ZWJ等で編集/分割/提案位置が一致 |
| UX-02 | 声紋 | 登録対象区間選択・試聴・明示確認 | P0 | Transcript.tsx, LibrariesScreen.tsx, voiceprint command | 固定先頭3秒登録を廃止。選択音声のみ対象、確認後に登録 |
| UX-03 | 話者 | 複数speaker spanを表示・編集 | P1 | Transcript.tsx, speaker commands/domain | 全speaker spanの境界とラベルを表示。割当・Undoで整合 |
| UX-04 | 編集UX | Segmentを跨ぐ連続本文編集 | P1 | Transcript/editor state/contract | カーソル・範囲選択・IME・Undoが文書全体で一貫 |
| UX-05 | 話者管理 | 新規話者、改名、統合、未割当、一括割当 | P1 | contract, app-core, mock, LibrariesScreen, Transcript | キーボードだけで完結し参照/話者spanを壊さない |
| UX-06 | 音声入力 | 入力デバイス・チャンネル選択と診断 | P1 | contract, audio, app-core, settings UI | 対応チャンネル・デバイス状態を実機で確認して設定 |
| UX-07 | ASR | auto/mix/separateと主言語設定 | P1 | contract, settings, engine adapter, AsrSettingsPane | 設定スナップショットがLive/Offline双方へ意図どおり反映 |
| UX-08 | 取り込み | 形式/デコード事前検査と保存先選択の2段階フロー | P1 | audio import commands, AppShell, import UI | 非対応/破損/OS依存形式の判定を表示し、原本を変更しない |
| UX-09 | 波形 | 録音時間アンカー、ズーム、チャンネル別表示 | P1 | Waveform, contract, app-core waveform | 録音/再生追従を分離。ポインター位置基準ズーム、1ch制約 |
| UX-10 | 再生 | 0.5〜5.0倍0.1刻み、音量5%刻み | P1 | PlaybackControls | UI選択肢と契約許容範囲を一致 |
| UX-11 | キーボード | 変更、検索、カテゴリ、競合検知、初期化 | P1 | keyboardShortcuts, settings contract/UI | OS標準優先、編集欄で文字入力を妨げない |
| UX-12 | 辞書 | カテゴリ・用語編集/削除・検索 | P1 | contract, app-core DB, LibrariesScreen | 単語単位のCRUD、カテゴリ別検索・選択 |
| UX-13 | エラー | 状態/影響/保全/次の操作を共通表示 | P1 | Notice contract, StatusBar, NoticeStack, dialogs | エラー種類ごとにデータ保全境界と次操作を説明 |
| UX-14 | エンジン状態 | Live/Offline/メモリ制限の詳細表示 | P1 | StatusBar, AsrSettingsPane | 制限機能と解除条件がユーザーに分かる |
| UX-15 | 文字送り | 20文字/秒とユーザー設定 | P2 | partial display queue, settings | Partial/Final確定と独立、過負荷で演出だけ縮退 |
| UX-16 | 用語 | 内部英語状態・エラーの日本語ラベル統一 | P2 | LibrariesScreen, noticeLabels, feature labels | UIに内部enum名や生の状態名を露出しない |
| UX-17 | 設定情報設計 | アプリ/プロジェクト/ライブラリ設定の整理 | P2 | LibrariesScreen, ProjectCare, WorkspaceShell | 設定スコープを明示し、同じ設定の入口を重複させない |

## 2. 変更時の必須不変条件

1. 音声原本・録音ジャーナルはUI改修や認識失敗によって破棄/上書きしない。
2. 音声位置の正本は整数Sample Position。秒・ピクセル・文字数から推測しない。
3. 編集位置はUnicode書記素境界。DOM UTF-16オフセットとコア書記素オフセットを混在させない。
4. Segment本文、speaker span、時間情報、Chunk関連付けは一つの意味的更新として確定する。
5. Partial描画・文字送りはFinal確定、保存、録音、入力応答を遅延させない。
6. 声紋はユーザーの明示選択・確認後だけ登録し、暗号化ストアの既存方針を維持する。
7. 新規Command/EventはRust契約、TypeScript生成物、Mock、実装、テストを同じPRで同期する。
8. 実機依存の機能は未検証/モデル依存/利用不可を明示し、動作するかのように見せない。

## 3. CI投入前レビューゲート

- 仕様節とCommand/Event/Domain/UIの対応を確認する。
- 成功経路だけでなく拒否・取消・保存失敗・古いrevision・読み取り専用・音声なしを確認する。
- RUSTFLAGS=-D warnings を前提にRustのfmt/clippyを静的レビューする。
- TypeScript strict/noUnused/型生成の整合を確認する。
- テストの一時ファイル・共有状態・並列実行競合を確認する。
- UI操作テストはMock専用挙動を本番機能と混同していないか確認する。
- PR CI失敗時はログを取り、根本原因を修正して再投入する。単純な再実行で隠さない。

## 4. 今回の段階状態

- 基準main確認: 05f2237
- UX-01: 実装済み（Intl.Segmenterによる書記素変換、DOM UTF-16境界検査、編集/分割/提案範囲の統一、境界テスト追加。Windows/Linux/Frontend CI run #362 成功）
- UX-02: 部分実装（固定先頭3秒登録を撤去。選択Segmentの試聴・確認・登録導線を追加。暗号化ストア実機登録は未検証）
- UX-03: 部分実装（複数speaker spanの本文ラベル投影と単体テストを追加。span単位の変更操作・話者CRUDは未実装）
- UX-10: 実装済み（0.5〜5.0倍0.1刻み、音量5%刻み）
- UX-14: 部分実装（Offline状態とメモリ制限対象名をStatusBarへ追加）
- UX-16: 部分実装（声紋ライブラリの内部状態表示を日本語化）
- UX-09: 部分実装（録音中はcapturedUntil基準で追従、Ctrl/Command+ホイールとボタンによる0.5〜4.0倍ズーム、ポインター位置アンカー、複数チャンネル波形切替を実装。ピーク取得世代競合対策・単体テスト追加。UI/CI検証待ち（このブランチの追加差分は未CI）。ズーム設定永続化は未実装）
- UX-04〜08、UX-11〜13、UX-15、UX-17: 未完了
- 実装者がローカル/実機環境で実行していない試験は未実施として報告する。
