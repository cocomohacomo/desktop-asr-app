# ASRライブラリ統合 技術確認メモ

- 文書バージョン: v0.2
- 対象基本仕様: v3.13
- 対象ライブラリ: cocomohacomo/sherpa-embed-asr main
- 確認方法: 公開C APIヘッダー、C#ラッパー、ライブラリ統合文書の静的確認
- 状態: 静的確認済み。実機ビルド・実音声ベンチマークは未実施。

## 1. 確認した公開インターフェース

- 製品向け公開面はC ABIで、ヘッダーは include/sherpa_embed_asr/asr_c_api.h。
- C#ラッパー SherpaEmbedAsr が提供され、PushPcm、PushPcmInterleaved、Flush、Reset、Drain、イベント購読を利用できる。
- C ABIは後方互換方針で拡張され、関数を削除・引数変更せず、構造体フィールドは末尾追加とされる。
- C#ラッパーはネイティブとマネージドのAsrConfig / AsrEventサイズ一致を検査する。実行時ライブラリとラッパーの版を一致させる必要がある。
- 参照:
  - https://github.com/cocomohacomo/sherpa-embed-asr/blob/main/docs/LIBRARY.md
  - https://github.com/cocomohacomo/sherpa-embed-asr/blob/main/include/sherpa_embed_asr/asr_c_api.h
  - https://github.com/cocomohacomo/sherpa-embed-asr/blob/main/csharp/SherpaEmbedAsr/AsrEngine.cs

## 2. 音声入力契約

- PushPcmは16 kHz mono Float32 PCMを受け付ける。設定サンプルレートと一致させるか、ホスト側でリサンプルする。
- サンプル値は[-1, 1]。NaN/Infは0へ、範囲外はクリップされるため、入力異常をstats_jsonのinput_repaired等で監視する。
- PushPcmInterleaved / PushPcmChannelsにより複数チャンネルを入力できる。チャンネル数・モードの制約はヘッダーおよびMULTICHANNEL_PLAN.mdに従う。
- C#ラッパーのPushPcm系メソッドはReadOnlySpan<float>を配列へコピーしてからネイティブへ渡す。コピーコストを含めて測定する。
- 参照:
  - https://github.com/cocomohacomo/sherpa-embed-asr/blob/main/include/sherpa_embed_asr/asr_c_api.h
  - https://github.com/cocomohacomo/sherpa-embed-asr/blob/main/docs/MULTICHANNEL_PLAN.md

## 3. イベント配送・スレッド契約

- イベント型にはPARTIAL、FINAL、SPEAKER、METRICS、ERROR、TURN等がある。
- コールバックはイベントを発生させたスレッドで実行される。PushPcm呼び出し元、Finalization Worker、Text Workerのいずれからも呼ばれ得る。
- コールバック内ではPushPcm、Flush、Drain、Reset等の再入禁止APIがあり、呼び出すと失敗する。コールバック内で重い処理・同期UI更新・再入API呼び出しをしない。
- char_timesはコールバック中のみ有効と明記されている。イベント内ポインタ・文字列を非同期キューへ渡す前に、必要な値をアプリ所有メモリへコピーする。
- アプリは受信スレッドに依存せず、正規化イベントを内部キューへコピーし、アプリ側の単一状態更新経路へ配送する。
- 参照:
  - https://github.com/cocomohacomo/sherpa-embed-asr/blob/main/include/sherpa_embed_asr/asr_c_api.h

## 4. Final処理・バックプレッシャー

parallel_workersの仕様:
- 値1ではFinal処理はPushPcm呼び出し内で実行され、イベントは呼び出し元スレッドで発生する。
- 注（2026-12-05追記）: ヘッダーのコメントは「既定1」のままだが、ライブラリの docs/CONFIG.md（config_schema.json）では製品既定値は3（Phase 24でRTF改善のため変更）。実効値は asr_options_dump で確認する。性能最適化の方針は docs/asr-performance-plan.md を参照。
- 1以外ではFinalization WorkerがFinal等を入力順に生成する。PushPcmはVAD/Partial処理後に戻り、FinalはWorkerスレッドから届く。
- Worker待ちのFinalがある間はPartialがスキップされる。
- 待機できる発話は最大32件で、それを超えるとPushPcmがブロックする。仕様上、キュー超過でFinalを破棄しない。
- Worker障害は次のPushPcm / Flush / Drainでエラーとして返る。

実装上の含意:
- アプリ側はFinalを独自キューで無制限に蓄積しない。イベント処理時間とキュー滞留を計測する。
- 音声供給側にバックプレッシャーを伝播させる設計とし、録音永続化をASRのPushPcm完了待ちに依存させない。
- parallel_workers=1と非同期Worker方式を同じ実音声・実機条件で比較し、低遅延・RTF・メモリ・Final遅延・入力ブロック時間から選定する。
- Finalを破棄しない要件は維持する。Partialの省略はライブラリ仕様として許容する。
- 参照:
  - https://github.com/cocomohacomo/sherpa-embed-asr/blob/main/include/sherpa_embed_asr/asr_c_api.h

## 5. キャンセルに関する確認

- 現行公開C APIヘッダーに、Job単位の明示的Cancel関数は見当たらない。
- ResetはASR/VADバッファのリセットであり、説明上はキュー済みFinalを待つ。
- Drainはキュー済みFinalの出力完了を待つ。
- Flushはバッファ中の発話をFinalとして確定させる。
- DestroyはEngine全体の破棄だが、処理中Workerに対する即時中断・待機・イベント配送停止の詳細保証は、公開ヘッダーだけでは判断できない。
- よってアプリ側のJobキャンセルは、まず入力供給停止、Job ID/Generation無効化、到着済み・遅延イベントの破棄を行う。ネイティブ演算自体の即時停止は保証せず、Destroy等の扱いは実機試験とライブラリ実装確認が必要。
- 基本仕様v3.13の「エンジン側でキャンセル不能な場合も処理後に結果を破棄する」と整合する。即時キャンセルをネイティブAPIの機能として前提にしない。
- 参照:
  - https://github.com/cocomohacomo/sherpa-embed-asr/blob/main/include/sherpa_embed_asr/asr_c_api.h
  - https://github.com/cocomohacomo/sherpa-embed-asr/blob/main/csharp/SherpaEmbedAsr/AsrEngine.cs

## 6. 現時点の採用候補と未確定事項

採用候補:
1. C#ラッパーまたはC ABIをAdapterの背後に置き、UI・ドメイン層へネイティブ型を漏らさない。
2. コールバックでは必要データを即時コピーし、短時間で戻る。
3. Job ID/Generationで遅延イベントを無効化する。
4. 録音音声の永続化経路とASR入力経路を分離する。
5. Finalの順序・完全性を保ち、Partialのみ表示側で集約する。

実機検証が必要:
- parallel_workers=1 / Worker方式の比較。
- PushPcm呼び出し時間、入力ブロック、Final遅延、Partial頻度、RTF、RSS。
- コールバック内コピーとイベント配送の負荷。
- Workerキュー32発話に近づいた際のバックプレッシャー挙動。
- Flush / Drain / Reset / Destroy中のイベント順序と安全な終了手順。
- DestroyがWorker停止をどのように待つか、停止時間、遅延イベントの有無。
- C#ラッパーの配列コピーコストとGC負荷。
- 実際の製品対象OS・モデル・チャンネル数での長時間安定性。

## 7. P0-01の判定

- 公開APIとスレッド・イベント・バックプレッシャーの静的確認: 完了。
- Jobキャンセルのネイティブ動作確認: 未完了。
- 実機ビルド・モデルロード・実音声ベンチマーク: 未完了。
- P0-01全体: 未完了。上記未完了項目を試験してから完了判定する。

次の具体作業は、対象OS上でC#ラッパーの最小ホストをビルドし、既知の音声サンプルを連続投入してPartial/Finalの件数・順序・遅延・PushPcmブロック時間を計測すること。


## 8. v0.2更新履歴
- 対象基本仕様をv3.13へ更新。
- Segmentは時間不明状態で生成・確定・保存せず、有効な時間範囲とChunk関連付けを必須とする基本仕様の最新規則との整合を確認。
- 本メモは静的確認の記録であり、実機ビルド・実音声ベンチマーク・ネイティブキャンセル挙動が未検証である点を維持。
