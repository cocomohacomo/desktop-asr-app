# ASR 機能の UI 対応状況（2026-12-17）

契約（`packages/contract-ts/src/generated` の `Command` / `CoreEvent`）のうち、UI が送らない・受けないものを洗い出し、使えるものはすべて UI に出した。

## 今回 UI に出したもの

| 機能 | 契約 | UI |
|---|---|---|
| 中断された認識の復旧 | `RefreshAsrRecoveryCandidates`・`RecoverAsrJournal`・`AsrRecoveryCandidatesChanged` | プロジェクトを開くと候補を確かめ、中断（`interrupted`）があれば編集画面の上に帯を出す。「復旧する」で反映 |
| 最初の文字起こしの停止と再開 | `CancelJob`（`AsrStatus.jobId`）・`StartRecognition`（`AsrStatus.resumable`） | 文字起こし中は「文字起こし」ボタンが停止ボタンになる。止めるまでの本文は残り、もう一度押すと続きから始まる（開き直した後も可） |
| 再認識の取り消し | `CancelJob`（`RecognitionLock.jobId`） | 再認識中は編集画面の上に帯（範囲・文脈の有無・発話数・進み具合）と「取り消す」。コマンドメニューにも「再認識を取り消す」 |
| 区間ごとの再認識 | `RequestReRecognition`（`chunkIds`） | コマンドメニュー「区間ごと再認識（前後の区間を文脈に）」。選んだ発話の属する区間を前後の区間を文脈にして作り直す |

## 使わないもの

| 契約 | 理由 |
|---|---|
| `RequestWaveform` | v3.0 で波形ビューを縦タイムライン（帯と目盛り）に置き換えたため。波形の表示を戻すときに使う |

## 既に UI にあるもの（抜粋）

認識の開始・停止・一時停止、範囲の再認識（`ReRecognizeRange`）、境界の移動（`MoveChunkBoundary`）、チャンク結合の再認識、提案の適用・却下、話者識別・声紋、ホットワード・辞書・用語の候補、認識モード・主言語・英語モデル・正文化、入力デバイスと入力レベル、バッチ（一時停止・取り消し・ジョブ単位の取り消し）、バックアップ・自動保存、設定の書き出し・取り込み、アプリ管理 DB のバックアップと復元。
