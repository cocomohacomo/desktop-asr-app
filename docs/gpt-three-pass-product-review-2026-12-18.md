# GPT 独立プロダクトレベルコードレビュー 3巡 (2026-12-18)

## レビュー対象と基準

- Repository: `cocomohacomo/desktop-asr-app`
- 対象ブランチ: `main`
- 対象 HEAD: `05fc862bdd29f91de436d84dd9dc0e05e0e70874` (2026-12-17, Claude Stage 9 記録)
- 前回レビューの是正コミット:
  - `2e717c21d48bb78c7a0cf06c97502f812710a030`: EventPump shutdown / fallible spawn / Actor ASR lane
  - `e935b63e58951a34fe81430f31a238d55687ef34`: ZIP central-directory fingerprint / chunk summary / undo heap accounting
  - `f173b348253e919830ba127b92c99a92a3807806`: FFI metadata validation / chunk diff / Windows gap directory sync
  - `cdf46aa2d1df7f85b6ac56b407d6f185b67262f7`: edit benchmark / signing and distribution documentation
  - `05fc862bdd29f91de436d84dd9dc0e05e0e70874`: Stage 9 completion record
- 通常 CI: HEAD に紐づく run `50092691875`, `50092688034` は success。
- 対象: Rust core / ASR・イベント配送 / 永続化 / FFI / 編集・射影 / 録音 / Windows 配布・CI / 既存の製品仕様・性能文書。
- UI ソースは対象外。UI配線については契約・Tauri command/event の接続状況と既存文書から確認できる範囲に限定。
- レビュー方式: 3巡の静的ソースレビュー。実機、長時間負荷、障害注入、Windows電源断、配布DLLを用いたABI実測は実施していない。

## 総評

前回指摘の多くはコード上で具体的な是正が確認できる。特にZIP中央ディレクトリ指紋、Chunk要約、Undoのheap推定、FFIメタデータ検証、Windows gap parent syncの「未確認」表現は前進している。通常CIも成功している。

ただし、Actor ASR lane は「本文payloadの上限」と「キュー全体のメモリ上限」が一致していない。溢れたFinalを本文なしのreceiptに置き換える設計はデータ欠落を避ける一方、receipt自体をイベント件数分キューに保持するため、長時間のActor遅延時にキュー構造が無制限に増える。またActorは一回のwakeでレーンを全件処理するため、バックログが大きいと通常コマンドを長時間処理できない。これは今回の最重要残課題。

リリースステージ9の文書化と通常CI成功は確認できたが、Windows実機受入・実際の配布DLL・リリースworkflow初回実行・署名証明書・オフライン環境でのWebView2は別ゲートとして残る。

## 3巡レビューの記録

### 第1巡: 前回指摘の是正確認・回帰レビュー

確認した項目:
- MEM-002A Actor mailbox上限とjournal replay
- ROBUST-002 EventPump / LiveEngine shutdown順序
- ROBUST-003A EventPump thread spawn Result化
- ROBUST-001A ZIP central-directory fingerprint
- PERF-002A Chunk projection
- MEM-003A Undo nested heap accounting
- ROBUST-004A Windows gap parent sync
- FFI-001 native pointer/count / audio metadata validation
- CHANGE-001 chunk diff membership

結果:
- EventPump constructorが`io::Result`を返す実装、LiveEngineの停止順序変更、ZIP EOCD/ZIP64から中央ディレクトリ範囲を求める処理、Chunk summary、Undo heap estimator、HashSet差分、Windows Unconfirmed表現を確認。
- Actor laneはpayloadをspillできるが、receipt queue自体のhard capは確認できない。詳細は GPT-REV-001。
- Windowsのgap directory syncはFlushFileBuffersを試み、失敗をUnconfirmedとして扱う。保証済みとは評価しない。

### 第2巡: アーキテクチャ・並行性・データ保全レビュー

確認した項目:
- Producer / EventPump / Actor / durable journal の責務と順序
- shutdown中のproducer挙動、wake通知、journal receipt lifecycle
- Actorの他コマンドとの公平性
- 保存・復旧・外部更新検知の境界
- FFIの信頼境界

結果:
- Actor laneのreceipt metadataが無制限に蓄積し得ること、全件drainによるactor starvationを検出。
- EventPump begin_shutdownは上限待ちを解除し、shutdownフラグ中はpostが通常のcapacity待ちを行わない。停止完了までのイベント流入が大きいケースの上限・最大滞留量が別途定義されていない。
- Journal read/replayは現在のActiveJournalとreceiptのjob/generation/journal_idを照合する。Job終了・キャンセル境界とspill backlogを組み合わせた競合試験の追加が必要。
- receiptの順序をwakeメッセージで保つ意図はコードにあるが、長時間バックログとshutdown、journal close/recoveryの組合せで保証をテストする必要がある。

### 第3巡: 性能・配線・意図しない動作・配布運用レビュー

確認した項目:
- Chunk summary / DocumentChange / projectionの計算量
- 編集応答ベンチマークと実測条件
- FFI / ABI境界
- UI契約・Tauriイベント配線の検証範囲
- Windows配布、署名、更新、アンインストール、オフライン起動

結果:
- 10万発話の編集操作はCore内だけで中央値約170〜227ms、最大約214〜259ms。UI差分適用・描画を含まないため、対象機での体感応答は未確定。
- 10万発話時のCore publishは射影再構築・差分作成が支配的。現行文書は想定範囲として許容判断しているが、製品上限・応答SLO・遅延時のUXが定義されていない。
- アンインストールの「話者も削除」文言と、別領域に保存される暗号化voiceprint storeが削除されない仕様の差がある。
- WebView2がないPCでのインストールはネットワークを必要とする構成が残り、完全オフライン導入のゴールと一致しない。
- 配布workflowは通常CIと別。ASR_REPO_TOKENが必要で、実リリースworkflowの実行結果は今回確認できていない。

## 新規・継続指摘

### P1: リリース前に解決すべき

#### GPT-REV-001: Actor ASR laneのreceipt metadataが無制限に増える

- ファイル: `crates/app-core/src/actor.rs`
- 関連: `AsrLane`, `send_asr`, `QueuedAsr::spill`, `apply_asr_lane`
- 根拠:
  - `AsrLaneLimits` はresident件数とresident payload bytesを制限する。
  - laneがfullの場合、journal receiptを持つsemantic eventは`QueuedAsr::spill`でdelivery本文をNoneにする。
  - spill後も各イベントの`QueuedAsr`は`VecDeque`に1件ずつ残り、receipt、ID、Arc、メトリクス管理情報を保持する。
  - したがって制限されるのは主に本文payloadであり、receipt/queue node/HashMap entryの合計数・メモリではない。
- 影響:
  - Actorが停止・遅延している間にFinalが継続すると、payload bytesは抑えられてもreceipt metadataはイベント数に比例して増加する。
  - 「Actor mailbox全体のhard memory bound」を満たしていない。イベント量が長時間にわたり大きい場合、メモリ枯渇リスクが残る。
- 推奨:
  1. receiptをイベントごとにVecDequeへ積む方式から、journal sequence cursor / contiguous range / bounded page cursorへ変更する。
  2. 連続sequenceだけで表せない場合も、固定上限のrange descriptorとjournal側indexで表現する。
  3. resident payload、queue metadata、journal backlog bytes/recordsを別々に計測する。
  4. journal read失敗・disk full・sequence gap・重複receiptの扱いを明示する。
- 必須テスト:
  - Actorを意図的に停止した状態で数百万Final相当を投入し、RSSとqueue metadata件数が一定上限を超えない。
  - spill後の順序・重複なし・欠落なし・再起動replay。
  - journal full / read error / Actor shutdown中のspill。
- 受入条件: payloadだけでなくreceipt metadataもhard bound。Finalはdurable journalから順序通りに反映される。

#### GPT-REV-002: Actor wake処理がレーン全件を同期drainし、通常コマンドを飢餓させる

- ファイル: `crates/app-core/src/actor.rs`
- 関連: `Actor::apply_asr_lane`, `Message::AsrWake`
- 根拠: `apply_asr_lane`は`while let Some(queued) = take_next()`でレーンが空になるまで処理し、各イベントの適用・broadcastを同一Actor turn内で行う。
- 影響:
  - 大量spill backlogがあると、編集、保存、キャンセル、終了、UI commandの処理開始が全イベント反映まで遅れる。
  - 1件ごとのjournal read/replayが発生する場合、ディスクI/OがActorの単一書込者スレッドを占有する。
  - メモリを抑えるためにspillした結果、応答性・終了応答が悪化する可能性がある。
- 推奨:
  1. 1回のwakeで処理する最大件数または最大時間を設定する。
  2. 残件があればActor queueの末尾へ継続wakeを再投入し、他の制御メッセージに処理機会を与える。
  3. 順序保証を維持し、同一generationのFinal適用順・JobFinishedとの順序を明文化する。
  4. replayを連続readまたはbatch readにし、journal lock保持時間を測定する。
- 必須テスト: 10k/100k spill backlog中のExecute/Cancel/Save/Shutdown p95・p99、Final順序、JobFinished境界。
- 受入条件: バックログ量に比例してActorが一度に占有されず、制御コマンドの最大待ち時間が定義済みSLO内。

### P2: 製品品質・性能・運用上の残課題

#### GPT-REV-003: EventPump begin_shutdown中はcapacity上限を超えて受理し得る

- ファイル: `crates/events/src/pump.rs`, `crates/asr-adapter/src/live.rs`
- 根拠: `begin_shutdown`は`shutting_down=true`としてspace待ちを解除する。`EventPoster::post`のcapacity待ちは`!shutting_down`条件を含むため、shutdown中は上限に達していても投入を継続できる。LiveEngineはproducer workerをjoinしてからpumpをcloseする。
- 影響: producer停止までの間にnative側のFinal callbackが集中すると、通常時の4096件/32MiB上限を超えて一時的に滞留する可能性がある。
- 推奨: shutdown時専用の上限・最大spill/overflow policyを定義する。Finalを捨てない要件とhard memory boundの両立にはjournal-backed cursorが必要。shutdown producerの最大時間・最大イベント数も測定する。
- 必須テスト: queue full + shutdown開始 + native callback burst、遅いhandler、worker join timeout、受理済みFinalの完了。

#### GPT-REV-004: payload byte計測値は実メモリ上限ではない

- ファイル: `crates/app-core/src/actor.rs`, `crates/events/src/pump.rs`
- 根拠: deliveryのpayload bytesは主にString/Vecのlengthと固定要素サイズから計算される。allocator capacity、VecDeque node、Box、HashMap entry、Arc/control block、各イベント構造体の追加heap等は含まれない。
- 影響: 8MiB / 32MiBは概算payload予算であり、プロセスRSSや全滞留メモリのhard capとして扱うと過小評価になる。
- 推奨: メトリクス名・UI表示・ドキュメントでestimated payloadとresident memory budgetを明確に分離。capacityベースの保守的推定または実測RSSとの相関を記録する。
- 必須テスト: 大量の短いイベント、少数の巨大char_times、String capacityがlengthより大きいイベントで推定誤差を計測。

#### GPT-REV-005: 10万発話時の編集応答がCore内だけで約0.2秒

- ファイル: `crates/app-core/src/projection.rs`, `crates/domain/src/transcript/document.rs`, `crates/editing/src/change.rs`, `docs/performance.md`
- 根拠: `docs/performance.md`のLinux 4 vCPU測定では10万発話の編集確定中央値227ms、Undo 170ms、Redo 175ms、分割217ms、結合209ms。UI差分適用・描画を含まない。Callgrindではpublishが78%、射影再構築27%、差分作成26%等。
- 影響: 大規模文書でユーザーが待つ時間はCore測定値より長くなる。現状の「数時間〜十数時間なら問題ない」という判断は、10万発話の上限や低スペックWindows機の測定を裏付けていない。
- 推奨:
  1. 製品の想定最大発話数と編集応答SLOを定義する。
  2. Windows最低要件機で1k/10k/50k/100k発話のp50/p95/p99を計測する。
  3. Core projectionの差分再利用、変更対象Segmentだけの射影更新、patch生成の局所化を検討する。
  4. UI側のpatch適用・React render・waveform同期を含むE2E計測を追加する。
- 受入条件: 対象機・代表データでSLOを満たすか、上限超過時の警告/分割/遅延表示を製品仕様化。

#### GPT-REV-006: DocumentChange適用の複数blockで繰り返し線形検索・spliceが発生

- ファイル: `crates/editing/src/change.rs`
- 根拠: `DocumentChange::apply`は各blockごとに`segments.iter().position`でanchorを検索し、各blockごとにVec spliceを行う。
- 影響: 断片化した多数blockを含む変更では、block数×segment数の検索とVec移動が重なり、理論上の最悪計算量が大きくなる。
- 推奨: anchor位置を一度に解決するID→index map、または文書順の一方向mergeで適用する。現実のblock数分布をbenchmarkしてから最適化。
- 必須テスト: 1/10/100/1000 blocks、前方・中央・後方、挿入/削除混在で性能と差分同値性を確認。

#### GPT-REV-007: アンインストーラーの「話者削除」表示とvoiceprint storeの残存が一致しない

- ファイル: `docs/distribution.md`, `docs/cursor-real-device-verification-plan.md`, `apps/desktop/src-tauri/nsis/*.nsh` (実際の対象ファイルはリポジトリ上で確認)
- 根拠: アンインストール時の選択肢は「設定・辞書・話者・未保存の録音も削除する」と説明する一方、配布文書ではvoiceprint storeはアプリデータフォルダ外の利用者領域にあり、アンインストールでも残ると明記される。
- 影響: 利用者は話者関連データが全て削除されると理解する可能性がある。プライバシー・データ削除期待との不一致。
- 推奨: チェックボックス文言を「アプリデータ（設定・辞書・未保存録音等）を削除する。暗号化voiceprint storeは別途削除が必要」のように正確化するか、明示的なvoiceprint削除手順/選択肢を追加。
- 必須テスト: Windows実機で削除選択、残存ファイル一覧、再インストール後のvoiceprint認識状態を確認。

#### GPT-REV-008: 完全オフライン導入のゴールとWebView2 bootstrapperが不一致

- ファイル: `docs/standalone-release-plan.md`, `docs/distribution.md`, `apps/desktop/src-tauri/tauri.conf.json` または実際のTauri設定
- 根拠: スタンドアロンゴールはネットワークなしで導入・利用できることを掲げる一方、WebView2がないPCではbootstrapper downloadが必要で、オフライン導入にはofflineInstaller等が必要と文書に残る。
- 影響: ネットワーク遮断PCでは初回インストールが完了しない可能性。
- 推奨: 対応OS要件としてWebView2 Runtime事前導入を明記するか、offline installer同梱を採用し、ゴールと配布仕様を一致させる。
- 必須テスト: WebView2なし・ネットワーク遮断のWindows VMでインストールから初回起動まで。

#### GPT-REV-009: Release workflowの実行・成果物検証が通常CIから独立している

- ファイル: `.github/workflows/release.yml`, `docs/standalone-release-plan.md`
- 根拠: HEADの通常CIは成功だが、配布workflowは別であり、ASR_REPO_TOKEN等のsecretを必要とする。今回確認できたHEADのworkflow runsは通常CI 2件のみ。
- 影響: NSIS/MSI/portable ZIPの生成、ASR DLL/モデルのstage、版・ライセンス・SHA256SUMS、署名分岐が実際のrunner上で成立するか未確定。
- 推奨: secretを用意した手動release workflowを実行し、全artifactを取得して展開・asr_bundle_check・DLL load・hash検証を行う。署名あり/なしの両経路を別々に検証。
- 受入条件: 成果物の実ファイル一覧、hash、ASR版、署名状態、インストール/起動結果をリリース検証記録に保存。

#### GPT-REV-010: Windows directory durabilityは未確認状態であり、実機受入必須

- ファイル: `crates/audio/src/recorder.rs`
- 根拠: Windowsでは親directoryを開いてsync_all/FlushFileBuffersを試し、失敗時はUnconfirmedとしてログに記録する。これは成功を偽らない改善だが、実機電源断後のdirectory entry耐久性は未検証。
- 影響: PCMと.gaps sidecarの永続化境界が電源断で一致しない可能性は残る。
- 推奨: Windows/NTFS実機で新規.gaps作成直後の強制終了・電源断相当試験、既存sidecar追記、ファイルシステム別挙動を確認。Unconfirmedをユーザー向け診断・録音健全性表示へ接続するか判断。
- 受入条件: 成功/未確認/失敗の状態がUIまたは診断ログで区別され、復旧時に不確かなgap情報を正常扱いしない。

#### GPT-REV-011: 配布DLL ABI検証は実ライブラリ境界での受入が残る

- ファイル: `crates/asr-adapter/src/library.rs`, `crates/asr-adapter/include/` (実際のヘッダー配置を確認)
- 根拠: コード上のABI version/size/field layout検査は追加されたが、配布workflowで生成された実DLLとの照合とWindows実機ロードは未確認として文書に残る。
- 影響: CI上のmock/header整合が通っても、配布物の実DLL・ONNX Runtime・依存DLLの組合せで起動時に失敗する可能性。
- 推奨: release artifactから実DLLを抽出し、ABI probe・実ロード・最低1件の音声認識をWindows runner/実機で行う。
- 受入条件: 実配布DLLのABI version、struct size/alignment/offset、依存DLL解決、認識E2Eの結果を保存。

## 前回指摘の状態

| 前回ID | 現状評価 | コメント |
|---|---|---|
| MEM-002A Actor mailbox | **未完了** | payloadはspillするがreceipt metadata queueが無制限 (REV-001) |
| ROBUST-002 shutdown deadlock | 改善確認、追加負荷検証 | begin_shutdown/worker join/close順。shutdown中の上限解除はREV-003 |
| ROBUST-003A EventPump spawn panic | コード修正確認 | spawn Result化。failure injectionの通常テスト結果をCIで確認 |
| ROBUST-001A .vdoc fingerprint | コード修正確認 | EOCD/ZIP64から中央ディレクトリ範囲を検証。大規模/ZIP64/同時更新の境界テストを継続 |
| PERF-002A chunk projection | 改善確認 | chunk_summariesを射影で使用。大規模実機測定は未完了 |
| MEM-003A Undo heap accounting | 改善確認 | heap estimator追加。RSSとの誤差検証は別途必要 |
| MEM-001A document vector sharing | 実装保留/計測判断 | primary Vecは依然Cloneで複製。計測結果を根拠に実装保留 |
| FFI-001 | 改善確認 | 実DLLからのmalformed payload注入は未検証 |
| CHANGE-001 | 改善確認 | HashSetでmembership改善。DocumentChange applyの多block性能はREV-006 |
| ROBUST-004A Windows gap sync | 部分改善 | false successは解消。実機durabilityはREV-010 |

## 実装・検証の推奨順序

1. **REV-001** receipt queueをbounded metadata/cursorへ再設計。MEM-002全体のhard boundを成立させる。
2. **REV-002** Actor laneのbounded batch drainと公平性。
3. **REV-003/004** shutdown中の最大滞留とpayload推定の意味を明確化。
4. **REV-005/006** 大規模編集応答SLO・実機benchmark・多block適用性能。
5. **REV-007/008** 削除文言とオフライン導入要件を製品仕様に一致させる。
6. **REV-009/011** 実Release workflow・実配布DLL・成果物検証。
7. **REV-010** Windows実機 durability / crash acceptance。

## CI・検証状況と制約

- HEAD: `05fc862bdd29f91de436d84dd9dc0e05e0e70874`
- 通常CI run `50092691875`: success
- 通常CI run `50092688034`: success
- 今回はソース閲覧による静的レビュー。コード変更・ビルド・テスト再実行はしていない。
- Windows実機、release workflow、実配布ASR DLL、電源断、RSS/allocator実測、UI実描画性能は未検証。
- この文書は新規レビュー記録であり、指摘の修正完了を意味しない。

## 変更範囲

- ドキュメントのみ。
- 製品コード・UI・設定・workflowは変更しない。
- `main` へマージしない。

## 是正の記録（Claude, 2026-12-18）

| 指摘 | 状態 | コミット | 内容・残り |
|---|---|---|---|
| REV-001 | 実装済み | d220279 | レーンが満杯のときに届いたジャーナル済み Final は、連続した受領番号を 1 つの範囲（`SpilledRun`）にまとめて持つ。1 万件届いても管理項目は数件。範囲は取り出すときに 1 件ずつ復元する。`AsrMailboxStats.lane_entries`・`spilled_waiting` で観測できる |
| REV-002 | 実装済み | d220279 | 1 回の wake で適用するのは 256 件・20 ms まで。残りがあれば `AsrWake` を送り直し、ほかのコマンドが間に入れる。順序が要るメッセージ（ジョブ完了・録音・Attach・Shutdown など）の前では残りをすべて適用する |
| REV-003 | 実装済み | d220279 | 終了処理中も容量の上限を守り、消費側を `shutdown_wait`（既定 1 秒、終了処理全体で共有）まで待つ。使い切った後だけ上限を超えて受け取り、`EventPumpStats.shutdown_overflow` に数える |
| REV-004 | 実装済み | d220279 | payload の見積もりに確保量（capacity）と包みの大きさを含めた。実メモリの上限ではなく見積もりであることを `AsrLaneLimits` に書いた。実測（RSS）は PERF-DEVICE-01 |
| REV-005 | 実装済み | d220279 | 射影の差分・変更の計算で先頭と末尾の同じ部分を除く。10 万発話の編集が 227 → 120 ms（`performance.md`）。変わった発話だけ射影し直す段は必要になってから |
| REV-006 | 実装済み | d220279 | 複数ブロックの適用を前からの一度の走査にした（順序が合わないときだけ従来の探索） |
| REV-007 | 文言を是正 | d220279 | 「設定・辞書・話者の一覧・未保存の録音も削除する（.vdoc と声紋は残る）」。声紋の場所（`%LOCALAPPDATA%\sherpa-embed-asr`）と消し方を `distribution.md` に書いた |
| REV-008 | 方針を決定 | d220279, 8c0aa51 | 通常版のみ（WebView2 は同梱せず `downloadBootstrapper`）と利用者が決定（2026-12-18）。WebView2 の無い完全オフラインの PC には Runtime を別に入れてもらう（`distribution.md`） |
| REV-009 | 初回実行に合格 | c5863d1 ほか | 2026-12-18 の手動実行（run 50156085589）で ASR のビルド・`asr_bundle_check`（0.20.0 OK）・第三者ライセンス・NSIS・ZIP・SHA256SUMS まで通った。途中で直したこと: `fetch_models.ps1` の後に作業フォルダを戻す、話者分離のモデルと CAM++ 分割を作る、Windows で pnpm を起動・CRLF をそろえる。実機での起動は DIST-DEVICE-01 |
| REV-010 | 未（実機） | — | `cursor-real-device-verification-plan.md` の AUD-DEVICE-03/04 |
| REV-011 | 未（配布物） | — | 配布 DLL での版照合は DIST-DEVICE-01 とリリース CI の初回実行で確かめる |

あわせて行った ASR の速度・RTF の点検は `asr-performance-plan.md` §12.7（一括処理のエンジン使い回し・オフライン構成・EcoQoS の解除。構成はすでにライブラリの上限に近い）。
