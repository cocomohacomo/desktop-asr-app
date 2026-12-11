# 最終統合レビュー（2026-12-11）

## 対象

- Repository: `cocomohacomo/desktop-asr-app`
- 対象 main: `6d69046109420e657437ee74c8d9c1fc896309f0`
- 関連変更: PR #28〜#31のmain統合後
- 今回確定した変更: PR #31「speaker span caret selection boundaries」
- PR #31 merge commit: `6d69046109420e657437ee74c8d9c1fc896309f0`

## CI

PR #31 CI run #48675292843:
- Frontend: success
- rust (windows-latest): success
- rust (ubuntu-latest): success

main push CI run #48704140879:
- Frontend typecheck/test/build: success
- rust (windows-latest) fmt/clippy/workspace tests: success
- rust (ubuntu-latest) fmt/no-network/clippy/workspace tests: success

この確認はGitHub Actions上の結果であり、ローカルcheckout/build/testやWindows実機受入を実施したという意味ではない。

## 重要な統合所見

### 1. テキスト編集基盤

- Rust editing層の`text_edit::delete/replace`は複数Segmentの範囲処理を持つ。
- UIの`Transcript.tsx`はSegmentごとにarticleを描画し、編集中も単一Segmentのtextareaと`editingId/draft`を使う。
- 現UIの`commitEdit`は対象Segment全体のreplaceを送るだけで、連続本文のグローバルselection/caret/IMEを実現していない。
- よってUX-04は未完了。コアの編集APIが一部対応していることをUIの完了と混同してはならない。
- 今後の実装は最小差分TextOpを使い、編集対象外SegmentのID、char alignment、speaker spans、Chunk関連付けを保持すること。文書全文の単純置換は不可。
- 同時にFinal/外部更新が届いた場合のstale revision処理、再認識ロック、read-only、IME composition、Undo/Redo、空Segment化境界を必須テストにする。

### 2. 話者データ整合

- 話者情報は`Core.speakers: Vec<SpeakerEntry>`として文書履歴とは別に保持される。
- `Core::add_speaker`はASR由来の話者登録経路で使用されるが、利用者向けCreate/Rename/Mergeのコマンド群は確認できない。
- 単に話者名を更新するだけでは、文書View更新、プロジェクトdirty、.vdoc保存、Undo履歴の一体性を保証しない。
- Mergeでは全speaker spanのID参照更新、音声のspeaker/voiceprint参照との関係、既存プロファイルとの共有参照を検証する必要がある。
- 共有voiceprintマスターデータをproject Undoで削除・巻き戻さないこと。

### 3. 入力デバイスとASR設定

- `MicSource::open(device_id)`にはデバイスIDを指定する低レベル機能があるが、本番`DefaultMicrophone::open`は既定デバイスを開く。
- デバイス列挙、UI選択、チャンネル選択、選択デバイスの再接続/消失通知が不足している。
- `SetAsrSettings`はenglish/normalize/speakers/suggestTermsを持つが、auto/mix/separateやprimary languageは含まれない。
- UIだけにセレクタを追加せず、Rust契約、EngineFactory/adapterへの伝搬、snapshot、Mock、テストを一体で実装すること。

### 4. 音声取り込み

- `ImportAudio`はファイルパスを受け、Actor側でAudioLoaderを通して読み込む。
- 現在は事前診断、対応形式と実デコード結果の分離、保存先の2段階フローがない。
- 取り込み失敗で原本ファイルや現在のProjectを変更しないこと。保存先決定前にプロジェクトの切替/破棄を起こさないこと。
- 巨大ファイルの読み込みをUIスレッドやActorコマンド応答経路でブロックしない設計が必要。

### 5. 追加機能の状態

- UX-09波形ズーム/チャンネル別表示、UX-10再生速度/音量、UX-01書記素境界の基礎はmainに実装済み。
- UX-11ショートカットは固定マップで、ユーザー変更・競合検出・保存はない。
- UX-12辞書は作成/改名/削除/追加/一括置換を持つが、語句個別の更新/削除、カテゴリ、検索が不足。
- UX-13/14/16はNotice/StatusBar/日本語ラベルの一部があるが、エラー影響・音声保全状態・解除条件・次操作を共通化した完成形ではない。
- UX-15のPartialバッファはフレーム間引き用で、20文字/秒の表示速度制御とは異なる。
- UX-17はライブラリ画面を持つが、設定スコープと入口の重複を最終統合する必要がある。

## リスク判定

| 領域 | 判定 | 理由 |
|---|---|---|
| 音声原本保全 | 既存実装あり、実機未検証 | CIでは実ディスク障害/電源断/デバイス消失を完全再現しない |
| Unicode編集 | 改善済み、連続UI未完了 | #31はcaret境界をテストするが、UIのグローバル選択/編集を追加しない |
| speaker data | 要実装 | speaker entryとdocument historyが別管理 |
| Audio device selection | 未実装 | default input固定 |
| ASR mode/language | 未実装 | contractとengine adapterに不足 |
| Import preflight | 未実装 | 事前診断・保存先フローなし |
| CI | Green | main commit上の全必須ジョブ成功 |
| Hardware acceptance | 未実施 | 実マイク、モデル、installer、障害注入が未検証 |

## マージ判断

PR #31は変更範囲が限定され、3系統のPR CIが全成功したためmainへマージ済み。main push CIも全成功している。

ただし、この統合レビュー時点ではUX-04/05/06/07/08を含むP1タスクが未完成。したがって「全機能実装完了」「リリース可」「実機受入済み」とは判定しない。未実装機能をスタブやモック表示で完成扱いにすることも禁止する。

## 次の実装ゲート

1. UX-04連続本文編集UIと回帰テスト
2. UX-05 speaker CRUD / persistence / undo
3. UX-06入力デバイス設定
4. UX-07 ASR mode/language設定
5. UX-08 import preflight
6. UX-11/12/13/15/17
7. 全統合レビュー、CI、Windows実機受入
