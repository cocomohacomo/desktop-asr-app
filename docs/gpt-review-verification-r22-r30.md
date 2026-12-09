# GPT指摘事項 R22〜R30 検証結果・修正項目

- 文書バージョン: v1.0
- 検証日: 2026-12-10
- 対象リポジトリ: `cocomohacomo/desktop-asr-app`
- 検証基準: `main` / `187edaabeadc6c1a4ecf0a77a1b61a76b39af055`
- 検証範囲: 実機試験を除くコード、既存テスト、既存設計資料の静的レビュー
- 状態: 検証結果と必要修正の整理。実装変更・テスト実行は本作業では行っていない。

---

## 1. 結論

R22〜R30の全9領域を現行mainと照合した。既存実装で解決済みの部分が多く、全面的な作り直しは不要。一方、以下は修正または追加検証が必要。

### 優先度別の結論

| 優先度 | 対象 | 結論 |
|---|---|---|
| P0 | R22 編集ジャーナルのバックアップ置換 | 既存バックアップを削除してからrenameする経路があり、置換失敗時・クラッシュ時の最後の正常バックアップ保全を強化する必要 |
| P0 | R23 録音復旧とgap整合性 | CRC・連続フレーム検証は実装済み。退避ジャーナルの重複区間の内容照合と.gapsの音声範囲照合が不足 |
| P0 | R24 EventPump異常終了 | on_panicハンドラ自身がpanicした場合、配送Workerが終了し、後続イベントが未配送になる可能性 |
| P1 | R22 DBバックアップ障害耐性 | 通常作成・検査はある。復元時の複数ファイル移動・ロールバック失敗点の故障注入が不足 |
| P1 | R25 ASR/イベントのバックプレッシャー | PCM供給量はサンプル数で制限されるが、Final配送キューとCallコマンドの滞留上限は別途必要 |
| P1 | R26 メモリ効率 | DBバックアップ全量バッファ、ASRバッファの先頭削除による移動、文書JSONの保持を測定・改善 |
| P1 | R27 Actor/I/O | Worker分離は進んでいるが、プロジェクト読込などActorスレッド上の同期I/Oを選別して移管 |
| P1 | R28 UI大規模文書 | 高頻度ストリーム分離とTranscriptのメモ化は実装済み。ChunkListの全件処理、仮想化・大規模回帰試験が残る |
| P2 | R29 エラー・ログ | エラー表示と直接ログ出力が分散。分類・相関情報・機微情報の非記録方針を統一する必要 |
| P0ゲート | R30 自動故障注入基盤 | 録音系の障害注入は存在。DB/編集ジャーナル/Actor/ASR/UIを横断する統合基盤は未整備 |

R30は最後にまとめて作るのではなく、R22以降の各作業に必要なFake・故障注入を追加し、最後に統合する。

## 2. 既に実装済みで再実装しない項目

| 領域 | 現行実装で確認した内容 | 今後の扱い |
|---|---|---|
| .vdoc保存 | 一時ファイルをcreate_newで作成、sync、再読込検証、内容比較、保存先再確認、rename。Unixでは親ディレクトリsync | 基本機構は維持。OS別耐久性と故障注入を追加 |
| 録音ジャーナル | ヘッダー/ブロックCRC、フレーム連続性、ブロック長上限、破損末尾検出 | 破損・重複・境界の追加検証 |
| 録音gap | .gapsの行形式、正数、順序、オーバーフローを検証。追記後sync_data | ジャーナル全体との相互整合性検証 |
| 緊急退避 | 通常ジャーナルからの退避、チャンク単位書込、再統合、再実行時の重複回避 | 重複範囲の内容一致確認を追加 |
| ロック | Owner識別、PID再利用対策、OSファイルロック付きclaim、stale claim回収 | 複数プロセス・異常終了競合テストを追加 |
| Event購読 | unsubscribe要求の完了応答あり | 配送中解除・Shutdown競合テストを追加 |
| 再生制御 | 最大5件の有界Mailbox、同種操作のcoalesce、Drop時close/join | 競合・順序テストを追加 |
| ASR Partial | 最新値スロットで集約 | Finalとの順序・負荷境界を追加検証 |
| ASR PCM | FeedPolicy既定60秒、Atomic予約でPCMキュー投入量を制限 | CallコマンドとFinal配送キューは別枠で上限設計 |
| 波形キャッシュ | 64ファイル・合計256MiB上限 | 並行生成・prune競合・破損キャッシュ検証 |
| 録音故障注入 | write/sync/truncate失敗、CRC破損、torn tail、gap、緊急退避のテストと文書 | 既存テストを維持し対象を拡張 |

## 3. R22：永続化・原子的保存の完全性

### 3.1 現状評価

**.vdoc保存: 基本設計は良好。**
- `crates/vdoc/src/write.rs` は同一ディレクトリに一時ファイルを排他的作成。
- ファイルsync後に再読込し、Manifest・History・文書内容を比較。
- 保存直前に外部変更を再確認してからrename。
- Unixのディレクトリsync失敗は保存後のdurability warningとして返す。
- Windows等の非UnixではディレクトリsyncをUnsupportedとして扱い、永続化確認不能を明示する設計。

この経路を全面改修する必要はない。write/sync/検証/renameの故障注入が必要。

**編集ジャーナル: P0修正対象。**
- `crates/app-core/src/edit_journal.rs` の `copy_atomic` は、既存targetをremove_fileしてからrenameする。
- Windowsの `replace_file` も既存targetを削除してからrenameする。
- スナップショットとJSONメタデータは別々に置換されるため、2ファイル間のクラッシュ窓がある。
- バックアップは本体→メタデータの順で複製される。途中失敗時のバックアップ世代整合性を厳密に検証する必要がある。
- `sync_parent` は失敗を無視し、呼び出し側に永続化未確認を返さない。

### 3.2 必要修正

1. 既存バックアップを削除してからrenameする方式を廃止し、OS別の原子的置換方式または世代ディレクトリ＋commit marker方式へ変更する。
2. スナップショットとメタデータを同一世代として確定する仕組みを設ける。世代ID・ハッシュ・commit marker等でペアの整合性を判定する。
3. 新世代の本体・メタデータが両方検証されるまで旧正常世代を保持する。
4. 一時ファイルはcreate_newと一意な名前を使い、残存tempの回収規則を定義する。
5. 親ディレクトリsync失敗を成功扱いせず、永続化未確認として通知・記録する。
6. 旧形式のsnapshot_sha256未設定ジャーナルとの後方互換テストを追加する。
7. write、file sync、rename、directory sync、metadata commitの各地点で強制終了相当の故障注入を行う。

### 3.3 DBバックアップ

対象: `crates/app-core/src/db_backup.rs`

現状:
- VACUUM INTO相当のDB複製、SQLite検証、暗号化、読み戻し、SHA-256照合、目録作成後に古い世代を削除する。
- DBとWAL等の移動失敗時にロールバックする処理がある。
- move_dbのsidecar移動失敗テストは存在する。

必要修正:
1. `replace` の各rename失敗、部分移動、ロールバック失敗を注入する。
2. DB本体・WAL・SHM・journalの組合せごとに復元前後の整合性を検証する。
3. 復元先への書込中断、復元完了後の再起動、退避DBからの再復元を検証する。
4. 目録のschema/versionと実DBの互換性判定を明示する。
5. 目録の書込・sync・rename失敗時に不完全世代を有効扱いしないことを検証する。
6. 最新の正常世代がprune対象から外れることを、世代数境界と同時実行を含めて検証する。

## 4. R23：録音ジャーナル・復旧の形式検証

### 4.1 現状評価

対象:
- `crates/audio/src/journal.rs`
- `crates/audio/src/recorder.rs`
- `crates/app-core/src/recovery.rs`
- `crates/app-core/src/actor/recording.rs`

実装済み:
- ヘッダーCRC、ブロックCRC、ブロック長上限、チャンネル上限。
- JournalReaderはfirst_frameが現在のフレーム境界と一致することを確認。
- 不完全末尾・破損ブロック以降を復旧対象から外す。
- merge_partは形式・開始位置・重複フレーム数を考慮し、再実行可能。
- .gapsは行形式、重複/逆順、0フレーム、整数オーバーフローを検証。
- 録音故障注入の既存テストと `docs/recording-fault-injection.md` が存在。

### 4.2 必要修正

1. **退避ジャーナルの重複範囲を内容照合する。** 現状はmainに既に存在する重複フレームを位置・フレーム数でskipする。重複区間のPCMが同一かを比較し、不一致なら統合を拒否して原本を保持する。
2. .gapsの各区間が復旧済みジャーナルの総フレーム範囲内にあるか検証する。
3. .gapsと無音埋め込み区間、通常ジャーナル、緊急退避ジャーナルのSample Positionが一致することを検証する。
4. 同一開始位置の複数退避ファイル、部分統合、統合後削除失敗、再起動後再統合をテストする。
5. 退避元のCRC不一致・末尾破損・開始位置逆転・形式不一致時に、元データを削除しないことをテストする。
6. 不明な破損を正常EOFと区別し、破損位置と復旧可能prefixを利用者向け診断情報に残す。

## 5. R24：並行処理・ロック・Shutdown安全性

### 5.1 現状評価

実装済み:
- `crates/app-core/src/lock.rs`: Owner識別、OS管理ロック付きclaim、stale claimの再確認・回収。
- `crates/app-core/src/recovery.rs`: active markerとtakeover claimで録音中ファイルの破壊的復旧を防止。
- `crates/app-core/src/actor.rs`: 録音停止WorkerのJoinHandle管理、終了時join、終了後にキュー済みRecordingイベントを回収。
- `crates/audio/src/player.rs`: 有界Mailbox、同種操作の集約、close/join。
- `crates/events/src/pump.rs`: 購読先解除とは別に、順序付きイベント配送とclose/joinを提供。
- `crates/app-core/src/actor.rs`: unsubscribeはActor側で解除後に応答する。

### 5.2 確認された修正対象

**EventPumpのpanic経路（P0）**
- `crates/events/src/pump.rs` はイベントhandlerをcatch_unwindする。
- ただしpanic payloadを受け取る `on_panic` 自体はcatch_unwindの外で実行される。
- on_panicがpanicすると配送Workerが終了し、残りのFinal等が未配送のまま残る可能性がある。

必要修正:
1. on_panic自体もpanic隔離する。
2. Workerが異常終了した場合のpending件数・終了状態を確定させ、診断可能にする。
3. panic callbackがpanicするテスト、複数イベント後の継続配送テストを追加する。

### 5.3 必要な競合テスト

1. 複数プロセス同時lock取得、stale lock回収中の新規起動。
2. claim作成中・pending書込中・hard_link直後の異常終了と再起動。
3. active marker作成・削除中のプロセス異常終了。
4. Recorder停止完了とActor Shutdown、Stoppedイベント送信の競合。
5. Player Dropと複数スレッドからのsend競合。
6. EventPump post/close同時実行、handler panic、on_panic panic、遅延handler。
7. unsubscribeとイベント配送・Actor Shutdownの競合。
8. Worker panic時にJoin・終了通知・所有資源解放が成立するか。

Loom等は対象箇所を小さな同期プリミティブに切り出せる場合のみ導入する。全体を無理にLoom化しない。

## 6. R25：ASR供給・イベント配送バックプレッシャー

### 6.1 現状評価

対象:
- `crates/asr-adapter/src/live.rs`
- `crates/events/src/pump.rs`
- `crates/app-core/src/actor/recording.rs`

実装済み:
- PCM供給はAtomicカウンタで予約し、既定最大60秒を超えない。
- 録音からの供給は待たずに拒否し、失敗区間を再認識用に保持する。
- Partialは最新値スロットへ集約。
- Final等は順序付き配送として扱い、既存テストでPartial大量発生時のFinal配送を検証。
- ASRストリーム世代を用いて古いイベントを拒否する。

### 6.2 必要修正

1. PCMサンプル上限とは別に、EngineへのCallコマンドの最大滞留数を定義する。現在のmpsc channelは無界であり、Call要求はPCM予約カウンタに含まれない。
2. EventPumpのFinalイベントキューはmpsc::channelで無界。pendingは計測値であって上限ではない。Finalを捨てず、かつメモリを無制限に増やさない配送設計を決める。
3. FFI callbackをブロックさせない制約を維持しつつ、Finalを安全に退避・再配送する方式を設計する。
4. Partial flood、Final flood、遅延handler、handler停止、ASR低速・停止・再開を長時間試験する。
5. Finalの順序、欠落ゼロ、重複ゼロ、旧世代破棄を連続負荷下で検証する。
6. queued_samplesとengine_pending_secを別々に記録し、両方を含むメモリ上限・遅延上限を定義する。

## 7. R26：メモリ所有権・バッファ効率

### 7.1 現状評価

- DBバックアップはDB全体をVecへ読み込み、Sealerへ渡し、読み戻し時も全体Vecを作る。R20で重複バッファの同時保持は減ったが、全量バッファ方式は残る。
- `crates/vdoc/src/write.rs` の原本音声コピーはストリーミング経路がある。一方、文書JSONの履歴blobはHashMapに保持するため、大規模文書でピークメモリを計測する必要がある。
- `crates/asr-adapter/src/live.rs` はpush済みPCMを `Vec::drain(..start)` で先頭削除する。大きな未処理バッファがある場合、残りデータの移動コストを計測する。
- 波形キャッシュは64件・256MiB上限が実装済み。

### 7.2 必要修正

1. SealerにRead/WriteストリーミングAPIを追加できるか設計する。暗号化フォーマット互換性、DPAPI実装、途中失敗時のtemp破棄を先に定義する。
2. DBバックアップ・復元のピークRSSをDBサイズ別に計測し、現状値を基準化する。
3. ASR bufferの先頭drainを、カーソル管理・Deque・リング等と比較ベンチマークする。改善が測定できない場合は変更しない。
4. vdoc履歴blobの保持量、ZIP writerへのコピー、音声読込バッファを計測する。
5. キャッシュ・一時バッファの保持上限と解放条件を文書化する。
6. 大規模入力でメモリ上限を検証し、音声データの保全保証を弱める変更は禁止する。

## 8. R27：Actor・I/O Worker責務分離

### 8.1 現状評価

Actorは `actor/recording.rs`、`maintenance.rs`、`project_io.rs`、`waveform.rs` 等へ分割され、保存・バックアップ・録音停止・波形生成・復旧スキャンの多くは別スレッドで実行されている。

一方、`crates/app-core/src/actor/project_io.rs` の `open_project` はActor処理内で `vdoc::open` と音声ソースのopen/cache処理を行う。大きな.vdoc・遅いストレージではActor応答を止める可能性がある。再生開始時の `audio::open_source` もActor側で実行される。

### 8.2 必要修正

1. Actorスレッド上の同期ファイルI/Oを全件棚卸しし、処理時間と頻度を計測する。
2. プロジェクトopen・音声open・キャッシュ確保等の長時間処理を必要に応じてWorkerへ移す。
3. Job ID/Generation/対象Project IDを結果に付け、古い完了結果が新しいプロジェクト状態を上書きしないようにする。
4. Workerごとにcancel、shutdown、panic、join、結果破棄の規則を統一する。
5. Actor応答時間p50/p95/p99を計測し、移管前後を比較する。
6. 既存の録音・保存・ASR順序を変えず、小さい単位で分離する。

## 9. R28：UI大規模文書の性能・状態管理

### 9.1 現状評価

対象:
- `apps/desktop/src/app/MainEditor.tsx`
- `apps/desktop/src/components/Transcript.tsx`
- `apps/desktop/src/components/ChunkList.tsx`
- 関連Store

実装済み:
- MainEditorは再生位置等の高頻度値をStreamStoreへ分離。
- TranscriptはSegment要素配列をuseMemo化し、Partial等の無関係な更新で高価なSegmentツリーを作り直さない構成。
- UIテスト基盤としてVitestが存在。

残課題:
- ChunkListはrenderごとにChunk全件のmap/filter、話者Map作成を行う。大規模Chunk数で無駄な処理が発生し得る。
- Transcriptの仮想スクロールは未導入。現状のDOM保持はIME・選択・検索・ジャンプの意味を保つ利点があるため、性能計測なしに仮想化しない。
- 対象コンポーネント固有の大規模データ・IME・選択・Undo回帰を追加する必要がある。

### 9.2 必要修正

1. Segment数・Chunk数別にrender回数、処理時間、入力応答、メモリを測定する。
2. ChunkListの派生データを適切にmemo化し、不要なmap/filterを抑える。
3. TranscriptのPartial・再生位置・確定Segment更新で再描画範囲を計測する。
4. 2万〜10万Segment相当で検索・選択・キーボード移動・Undo・IME・スクロール位置を回帰試験する。
5. 仮想スクロールは小規模prototypeで、IME・キャレット・選択範囲・検索ジャンプ・アクセシビリティを満たせると確認してから採用する。

## 10. R29：エラー・診断・ログ体系

### 10.1 現状評価

- `apps/desktop/src/app/noticeLabels.ts` は一部の通知コードを利用者向けタイトルに変換し、未知コードは汎用表示にする。
- app-core、audio、asr-adapter等に `eprintln!` が残り、直接ログ出力が分散している。
- `crates/domain/src/error.rs` は存在し、`ErrorKind` / `DomainError` とUI拒否コードへの対応を定義している。ただし対象はドメイン操作の不変条件違反が中心であり、I/O・デバイス・ASR・復旧・リトライ可否までを横断する共通エラー体系ではない。

### 10.2 必要修正

1. 既存の `domain::ErrorKind/DomainError` を維持しつつ、各crateのエラー型を棚卸しする。DomainErrorへI/Oやデバイス障害を無理に集約せず、共通分類とcrate固有原因の境界を決める。
2. 一時的I/O、永続的I/O、破損、競合、デバイス障害、ASR供給失敗、キャンセル、内部不変条件違反を分類する。
3. リトライ可否・ユーザー操作・復旧方法・重大度を分類ごとに定義する。
4. Job ID、Generation、Sample Position範囲を診断ログへ付与する。
5. `eprintln!` を一括置換せず、ログレベル・出力先・ユーザー通知要否を判断して段階的に統一する。
6. 音声PCM、本文全文、声紋、パスフレーズ、秘密情報をログへ出さないテストを追加する。
7. noticeLabelsと内部エラー分類の対応表を作り、重要な失敗が汎用「お知らせ」に埋没しないようにする。

## 11. R30：統合故障注入・自動耐久テスト基盤

### 11.1 現状評価

- 録音系には `docs/recording-fault-injection.md` があり、write/sync/truncate失敗、CRC破損、torn tail、gap、緊急退避の試験が記載されている。
- DB移動にはsidecar移動失敗時のrollbackテストがある。
- app-core/domainのCargo.tomlでproptest依存は確認できず、Loom利用も確認できなかった。
- `fault_injection.rs` に相当する全領域統合テストファイルは確認できなかった。

### 11.2 必要修正

1. Fake Storage: write/partial write/sync/truncate/rename/remove失敗。
2. Fake Clock: 時間・期限・バックアップ周期・stale判定の決定的制御。
3. Fake Sealer: seal/unseal失敗、破損、途中書込、読み戻し不一致。
4. Fake Recorder: stop遅延、Stopped重複、panic、イベント順序逆転。
5. Fake ASR: 低速、停止、push失敗、Call滞留、Final大量配送、旧世代イベント。
6. Fake EventSink: 遅延、panic、on_panic panic、unsubscribe競合。
7. ファイルシステム障害点を操作できるStorage/Filesystem抽象を、必要な領域から導入する。
8. Chunk/Segment編集の不変条件テストとproperty-based testを追加する。
9. 保存→異常終了→復旧→再保存を繰り返す冪等性・データ同一性テストを追加する。
10. Linux/Windows/Frontend CIで実行するテストと、実機専用試験を明確に分離する。

## 12. 実行順序・依存関係

| 順序 | 作業 | 優先度 | 主な成果 |
|---:|---|---|---|
| 1 | R22 編集ジャーナル原子性 | P0 | 旧正常世代を壊さない置換と故障注入 |
| 2 | R23 録音復旧整合性 | P0 | Sample Position・PCM重複・gapの相互検証 |
| 3 | R24 EventPump panic安全性・競合 | P0 | Final配送Workerの異常終了防止 |
| 4 | R22 DB復元障害耐性 | P1 | 複数ファイル移動とrollbackの故障注入 |
| 5 | R25 ASR/Eventバックプレッシャー | P1 | Call/Finalキューの上限・欠落ゼロ |
| 6 | R26 メモリ計測・削減 | P1 | DBストリーミング設計、buffer移動削減 |
| 7 | R27 Actor/I/O分離 | P1 | 同期I/Oの選別移管とJob世代管理 |
| 8 | R28 UI大規模性能 | P1 | ChunkList/Transcriptの計測・回帰 |
| 9 | R29 エラー・ログ統一 | P2 | 分類、相関情報、機微情報非記録 |
| 並行 | R30 故障注入基盤 | P0ゲート | 各RでFakeを整備し統合 |

## 13. 全作業共通の受入条件

- 音声原本・取得済みデータ・ユーザー編集を失わない。
- 失敗を成功扱いしない。永続化境界・取得境界を混同しない。
- Finalイベントの欠落・重複がない。Partialのみ集約可能。
- 旧世代・旧Job・旧Generationの結果が新状態を上書きしない。
- 各変更に修正前の再現テストと修正後の回帰テストがある。
- Linux Rust、Windows Rust、FrontendのCIが成功する。
- メモリ・速度の改善は同じ入力条件のベンチマークで確認する。
- PR差分全体のコードレビューを実施する。
- 実機依存の検証項目をソフトウェアCIの合格と混同しない。

## 14. 今回の検証範囲と未実施事項

本書はGitHub上の現行mainソース、既存テスト、設計資料を対象とした静的コードレビューである。今回、コード変更、テスト実行、CI再実行、実機試験は行っていない。したがって、ここに記した修正候補は実装前に最新mainとの差分と再現テストで再確認すること。

特にR22の編集ジャーナル置換、R24のEventPump panic経路、R25のFinal配送キューは、実装着手時に最初に回帰テストを追加する。
