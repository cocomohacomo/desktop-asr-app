# ASRライブラリ統合 技術確認メモ

- 文書バージョン: v0.4
- 対象基本仕様: v3.14（§1〜§6 は v3.13 時点の確認。v3.14 での ASR 関連の決定は基本仕様 §16.37、ライブラリの現行機能は `asr-library-features.md`）
- 対象ライブラリ: cocomohacomo/sherpa-embed-asr main
- 確認方法: 公開C APIヘッダー、C#ラッパー、ライブラリ統合文書の静的確認（§1〜§6）。Rust から C ABI を呼ぶ試作ホストでの実行確認（§8）
- 状態: 静的確認済み。配線の実行確認は Linux コンテナで実施済み。対象 Windows 機での計測は未実施。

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
- C ABIの配線（ABI照合、イベント種別、コールバックのスレッド、再入拒否、char_timesのコピー、parallel_workers 1/3、停止手順、各機能の呼び出し）: Linux コンテナで確認（§8）。
- Jobキャンセルのネイティブ動作: 確認。ネイティブに即時中断はなく、destroy / reset はキュー済みFinalを出し切ってから戻る。戻った後のコールバックはない。アプリ側の世代無効化で破棄する方針（§5）は変えない。
- 対象 Windows 機でのビルド・モデルロード・長時間の実音声計測: 未完了。
- P0-01全体: 配線は完了。性能値（RTF・Final遅延・push のブロック時間・RSS）は Linux コンテナの参考値で、製品判断には対象機での再計測が要る。

次の具体作業は、対象 Windows 機で tools/poc/asr-host を同じ引数で実行し（§8.1）、実会議音声（長時間・複数話者）で Final 遅延・push ブロック・RSS を計測すること。

## 8. 試作ホストでの実行確認（2026-12-05）

### 8.1 環境と手順

- 試作: tools/poc/asr-host（Rust）。libloading でライブラリを実行時に読み込み、ヘッダー 0.20.0 を写した #[repr(C)] 構造体を asr_event_struct_size / asr_config_struct_size と照合してから使う。ビルド・CIにネイティブライブラリは要らない。
- コールバックはイベントをアプリ所有の値へ写して events::EventPump（単一の配送スレッド）へ投入するだけで戻る。製品の Adapter と同じ形。
- 実行環境: Linux x86_64 クラウドコンテナ、4 CPU。**対象の Windows ノートPCではない**。数値は配線確認の参考値。
- ライブラリ: sherpa-embed-asr 0.20.0（d3a2f1c4）を Linux でビルド。sherpa-onnx v1.12.23 の共有ライブラリ（ONNX Runtime 1.23.2 同梱）を使用。kissfft の取得が失敗したため、同じ版を手元に置いて FETCHCONTENT_SOURCE_DIR_KISSFFT で渡した。 再確認は sherpa-onnx v1.13.8（ONNX Runtime 1.28.2）でも行った（§8.3）。
- モデル: ReazonSpeech zipformer、silero VAD、CAM++ 話者埋め込み、pyannote セグメンテーション、整文化辞書（ライブラリの既定構成）。asr_bundle_check は欠けなし。
- 音声: testdata/fixtures/mic_clip_5s.wav（5 秒・実マイク）を 1.5 秒の無音を挟んで 6 回つないだ 39 秒。話者分離は ja_meeting_synth_16k.wav（29 秒・3 話者の合成）。
- 実行:

```bash
asr-host --lib <libsherpa_embed_asr.so|dll> --root <モデル配置ルート> --audio mic_clip_5s.wav --repeat 6 --gap-sec 1.5 --diar-audio ja_meeting_synth_16k.wav --out report.json
```

- 結果の全体: docs/poc/asr-p0-01-linux.json。
- 設定: emit_partials=1;llm_context=1;correction_suggest=1 に parallel_workers=1 または 3。100 ms ごとに push。「fast」は待たずに供給、「realtime」は実時間に合わせて供給。

### 8.2 ABI・設定

| 項目 | 結果 |
|---|---|
| asr_version | 0.20.0（ヘッダーと一致） |
| AsrEvent / AsrConfig の大きさ | 248 / 96 バイト。Rust の写しと一致（64ビット） |
| asr_config_init_sized の戻り値 | ライブラリ側の構造体の大きさ（成功時 0 ではない）。正の値を成功とみなす |
| asr_options_dump | 有効。既定の parallel_workers は 3（ヘッダーのコメントの「既定1」ではなく CONFIG.md の値）。llm_context は既定 false、correction_suggest・seibunka は既定 true |
| asr_diarization_available / asr_seal_available | 1 / 1 |
| asr_audio_decode_file | WAV を 16 kHz mono で取得。asr_buffer_free で解放 |

### 8.3 イベント・スレッド

| 項目 | parallel_workers=1 | parallel_workers=3 |
|---|---|---|
| FINAL・METRICS・LLM_CONTEXT(llm_context) のスレッド | push の呼び出し元 | 別スレッド（Finalization Worker） |
| PARTIAL のスレッド | push の呼び出し元 | push の呼び出し元 |
| NORMALIZED・CORRECTION・LLM_CONTEXT(llm_update) | 別スレッド（Text Worker） | 別スレッド（Text Worker） |
| FINAL の順序 | t0 昇順 | t0 昇順 |
| PARTIAL（fast 供給） | 7 件 | 1 件（Worker 待ちの Final がある間は省略される仕様どおり） |
| PARTIAL（realtime 供給） | 51 件 | 53 件 |

- 件数（39 秒・6 発話）: FINAL 6、METRICS 6、NORMALIZED 8、CORRECTION 5、LLM_CONTEXT 約 20。FINAL と NORMALIZED は 1 対 1 ではない（同じ発話の NORMALIZED が後から再度届くことがある。訂正の適用後と見られる）。NORMALIZED・CORRECTION の t0/t1 は 0 で、時刻で FINAL と対応付けられない。対応付けは LLM_CONTEXT の id か、到着順で行う必要がある（Adapter の設計課題）。
- char_times: FINAL では raw_text の文字数と一致し、単調増加。text（句読点・数字の正規化後）とは文字数が合わないため、文字時刻は raw_text 基準で受け取り、表示文字への対応はアプリ側で行う。
- コールバック内のコピーは最大 0.04 ms。コピーして配送スレッドへ渡す方式で問題ない。
- コールバック内で asr_engine_flush を呼ぶと -1、last_error_code は -4（BUSY）。再入拒否は仕様どおり。
- 話者分離（enable_diarization=1）: SPEAKER・TURN（opened/closed）・RELABEL が届き、FINAL に spk_id が付く。asr_engine_speakers_json・asr_engine_rename_speaker は動作。asr_engine_voiceprint_available は diarization_backend=native で 1、host で 0。
- 合成 3 話者音声では 6 区間のうち 1 区間しか発話と判定されなかった（ライブラリ付属 CLI でも同じ）。合成音声の性質によるもので配線の問題ではないが、話者分離の精度確認には実会議音声が要る。
- 当初の環境では「trunk_embed_missing: OrtGetApiBase failed」が init_warnings に出た（同梱の ONNX Runtime 1.23.2 がライブラリの要求する API 24 より古い）。sherpa-onnx v1.13.8（ONNX Runtime 1.28.2）でビルドし直し、CAM++ の分割モデルを `scripts/split_campplus_trunk.py` で作ると警告は消え、話者埋め込みの高速経路（trunk）が有効になった。配線の挙動は同じ（docs/poc/asr-p0-01-linux-ort128.json）。製品配布ではライブラリに合う ONNX Runtime（1.24 以降）と分割モデルを同梱する。ONNX Runtime は共有ライブラリにシンボル版（VERS_1.23.2 等）が付くため、ライブラリをビルドした版と同じものを同梱する（後から差し替えられない）。

### 8.4 供給・確定・性能（参考値）

| 項目 | pw=1 fast | pw=3 fast | pw=1 realtime | pw=3 realtime |
|---|---|---|---|---|
| push 1 回（100 ms）p50 / p95 / 最大 | 0.8 / 2.0 / 976 ms | 0.9 / 4.9 / 54 ms | 1.7 / 139 / 1098 ms | 1.6 / 104 / 187 ms |
| 供給完了時の未処理音声（pending_sec） | 0 秒 | 約 28 秒 | 0 秒 | 0 秒 |
| flush / drain | 111 ms / 0 ms | 2.4 秒 / 0 ms | 0.4 ms / 0 ms | 0.4 ms / 0 ms |
| 発話終端から FINAL 到着まで p50 / 最大 | — | — | 1.41 / 1.54 秒 | 1.07 / 1.21 秒 |
| エンジン RTF | 0.13 | 0.23 | 0.14 | 0.15 |
| エンジン作成 | 約 1.5〜1.9 秒（モデル読み込み込み） | 同左 | 同左 | 同左 |
| destroy（確定後） | 50〜95 ms | 同左 | 同左 | 同左 |

- parallel_workers=1 では、Final 処理が push 内で走るため push が最大約 1 秒止まる。録音の取り込みスレッドから直接 push してはならない（設計どおり、録音保存と ASR 入力を分け、ASR 入力は専用スレッドとキューを介す）。
- parallel_workers=3 では push の最大は realtime で約 0.19 秒。Final 遅延も短い。製品既定の 3 を採用候補とする。
- 実時間供給での Final 遅延は約 1.1〜1.5 秒（VAD の発話終端判定を含む）。
- flush は parallel_workers=3 ではキュー済み Final を待ってから戻る（fast で 2.4 秒）。drain はその後すぐ戻る。

### 8.5 停止（キャンセル）

| 手順 | 止めた時点の未処理音声 | 所要時間 | 止めている間に届いたイベント | 戻った後のコールバック |
|---|---|---|---|---|
| pw=3 で destroy | 約 14 秒 | 約 1.0〜1.2 秒 | 11 件（FINAL 3 件を含む） | 0 |
| pw=1 で destroy | 0 秒 | 約 0.1 秒 | 0 件 | 0 |
| pw=3 で reset | 約 14 秒 | 約 0.8〜1.1 秒 | FINAL 3 件を含む | — |

- destroy はキュー済みの Final を破棄せず、処理し切ってコールバックしてから戻る。即時中断はできない。停止時間は未処理音声量に比例する（RTF 相当）。
- destroy から戻った後にコールバックは来ない（300 ms 待って 0 件）。コールバックの user_data は destroy から戻るまで生かせば足りる。
- reset もキュー済み Final を出してから戻る。reset 後に供給を再開でき、時刻は通算で続く（t0 が 0 に戻らない）。新しい会議として時刻を 0 から始めるには asr_engine_reset_diarization を使う。
- 結論: 「エンジン側でキャンセル不能な場合も処理後に結果を破棄する」（基本仕様）どおり、Job 世代を先に無効化してから destroy / reset を呼び、止めている間に届くイベントは世代で捨てる。UI は停止中表示を最大で「未処理音声 × RTF」程度出す必要がある。停止を速くしたい場合は、Worker のキュー長（pending_sec）を見て供給を絞る。

### 8.6 機能の配線

| API | 結果 |
|---|---|
| asr_engine_set_hotwords / hotwords_json | 2 語を登録（戻り値 2）。一覧に反映、rejected なし |
| asr_engine_edit_final（learn=1） | 戻り値 1、追加語「今月十日」。export に反映。**編集した区間の文字時刻（chars）は空になる** |
| asr_engine_export json / txt | セッションの Final 一覧（文字時刻・話者・正規化後テキスト）を取得できる |
| asr_engine_speakers_json / rename_speaker | 話者分離ありで一覧取得・改名（戻り値 1）。話者分離なしでは一覧が空、改名は -1 |
| asr_engine_stats_json | 有効。text_latency・correction・pool_wait 等を取得できる |
| asr_engine_voiceprint_available | diarization_backend=native で 1 |

### 8.7 Adapter 設計への反映

1. ライブラリ読み込み時に版と構造体の大きさを照合し、不一致なら ASR を使えない状態にする（UI の「ASR利用不可」表示へ）。
2. parallel_workers=3 を既定とし、asr_options_dump の実効値を診断情報に残す。
3. ASR への供給は専用スレッドで行い、録音スレッドを push で止めない。pending_sec を監視してバックプレッシャーの指標にする。
4. FINAL の文字時刻は raw_text 基準。表示用 text への写像はアプリ側で行い、写せない文字は時刻なしとする（推測で時刻を付けない）。
5. NORMALIZED・CORRECTION は時刻を持たないため、直前の FINAL / LLM_CONTEXT の id で対応付ける方式を Adapter で決める（要追加調査）。
6. 停止は「世代無効化 → destroy/reset」の順。destroy から戻った時点でコールバックの終了が保証される。
7. ユーザーの編集をライブラリへ返す（edit_final）と文字時刻が失われるため、文字時刻の正本はアプリ側の文書とする。

実装: 1〜3・6 は crates/asr-adapter（`Library`・`LiveEngine`）に入れた。スレッド数などの採用値は docs/asr-performance-plan.md §12。

### 8.8 ライブラリ更新（7e77aa4）の再確認と声紋ストア

d3a2f1c → 7e77aa4 の差分は 3 コミット。C ABI ヘッダーは変わらず（0.20.0、構造体の大きさも同じ）。

| 変更 | 本アプリへの影響 |
|---|---|
| セッション音声の再確保の修正（push ごとに全体を複製していた → 倍々で伸ばす）、一時ファイル名を書き手ごとに分離 | 長時間の録音で push が遅くならない。対応不要 |
| `asr_audio_decode_file` がデコードしたバッファをそのまま渡す（複製なし）、VAD・Partial の窓を複製しない | Adapter の `decode_file` も複製をやめ、ライブラリのバッファを `NativeSamples` として持ち、破棄で `asr_buffer_free` する |
| 声紋ストアの書き込みを `<store>.lock` の OS ロックで直列化（他が 10 秒以上持てば `ASR_ERR_BUSY` で何も書かない） | 声紋ストアを本アプリ・ベンチアプリ・エンジンで同時に使っても変更が消えない。声紋管理（APP-12）を組み込んだ |

再確認（Linux コンテナ、sherpa-onnx v1.13.8 / ORT 1.28.2）:

- ライブラリの単体テスト（`sherpa_embed_asr_unit_tests`）: すべて成功。
- 試作ホスト（§8.1 と同じ手順）: ABI 照合一致、destroy 後のコールバック 0、コールバック内の再入は `ASR_ERR_BUSY`、取り消し・停止は従来どおり。エンジンの RTF は fast 0.152→0.142、話者分離 host 0.205→0.184 / native 0.217→0.187（参考値）。結果: docs/poc/asr-p0-01-linux-7e77aa4.json。
- Adapter・コアの実ライブラリ試験（`asr-adapter` live、`app-core` live_asr）: 成功。

声紋ストア（エンジン無しの `asr_voiceprint_db_*`）の配線: `asr_adapter::VoiceprintStore`。実ライブラリ試験（`asr-adapter --test voiceprint`）で次を確認した。

| 確認 | 結果 |
|---|---|
| 登録・改名・識別に使わない・詳細・削除、居ない人は `ASR_ERR_NOT_FOUND` | 期待どおり。別のハンドルにも同じ一覧が見える |
| 2 つのハンドルが交互に、3 スレッドが同時に登録 | すべて残る（上書きで消えない） |
| 別のプログラム（`flock`）が `<store>.lock` を持ち続ける | 約 10 秒待って `ASR_ERR_BUSY`、名前は変わらない。外れれば書ける |
| エンジン（`diarization_backend=native` と同じ `voiceprint_store`）が `asr_engine_voiceprint_reload` で読み直す | 管理側で登録した人が `asr_engine_voiceprint_profiles` に出る |

### 8.9 ライブラリ更新（82f6c2f）の再確認

差分は内部だけ（セッション文字起こしの文字を UTF-8 文字列から符号位置に変えてメモリを約 4 割に、話者の再分類で埋め込みの履歴を複製しない、ベンチアプリの履歴に上限）。C ABI・export の JSON・セッションファイルの形式は変わらない。単体テスト、試作ホスト（ABI 一致、destroy 後のコールバック 0、再入 BUSY、取り消し）、Adapter・コア・声紋ストアの実ライブラリ試験はすべて成功。export の文字時刻（`chars`）も従来どおり。結果: docs/poc/asr-p0-01-linux-82f6c2f.json。

## 9. v0.4更新履歴
- ライブラリ更新（7e77aa4）の再確認と、声紋ストア API の配線・実行確認を §8.8 に追加。82f6c2f の再確認を §8.9 に追加。

## 9.1 v0.3更新履歴
- 試作ホスト（tools/poc/asr-host）による実行確認の結果を §8 に追加し、§7 の判定を更新。
- 実行環境は Linux コンテナで、対象 Windows 機での計測は残ることを明記。

## 10. v0.2更新履歴
- 対象基本仕様をv3.13へ更新。
- Segmentは時間不明状態で生成・確定・保存せず、有効な時間範囲とChunk関連付けを必須とする基本仕様の最新規則との整合を確認。
- 本メモは静的確認の記録であり、実機ビルド・実音声ベンチマーク・ネイティブキャンセル挙動が未検証である点を維持。
