# コア多段コードレビュー結果と残課題（2026-12-17）

## 目的・レビュー範囲

PR #98 マージ後の main を基準に、主要なRustコア実装を正常系・異常系・性能/メモリ・並行処理・型安全性の観点で再確認した。今回の確認は重点対象のレビューであり、全Rustファイルの全関数を網羅した監査や実機検証ではない。未確認の項目は合格扱いにしない。

確認した主要箇所:
- `crates/domain/src/transcript/document.rs`
- `crates/app-core/src/core.rs`
- `crates/editing/src/undo.rs`
- `crates/editing/src/session.rs`
- `crates/events/src/pump.rs`
- `crates/asr-adapter/src/live.rs`
- `crates/contract` のRecovery/TS契約関連

## レビュー所見

### 1. 文書revisionとindexのメモリ複製（P1）

`TranscriptDocument` は `Clone` をderiveし、Segment/Lineage本体はArc共有する一方、次のindexは通常の所有コンテナである。
- SegmentId -> position の HashMap
- ChunkId -> position の HashMap
- lineage IDのHashSet

Coreは直近64 revisionを保持し、revision追加時に文書をcloneする。このため文書本体のArc共有が効いても、index群はrevisionごとに複製される。大規模文書でメモリ増加要因になり得る。

**次のコード改善:** 不変indexをArcで共有し、Document clone時のindex複製を避ける。編集後の新しいDocument構築時だけindexを再構築する。HashMapのArc化が公開APIや編集時の可変性を壊さないこと、Cloneと変更後の独立性をテストする。

**必要な計測:** 10k/100k/500k SegmentおよびChunk数の異なる文書で、初期構築、clone 64回、編集後再構築、RSS/割当量を比較する。測定値なしに改善率を主張しない。

### 2. Undo/Redoの保持量に上限がない（P1）

`UndoHistory` はundo/redoをVecで保持し、総バイト予算やエントリ数上限を持たない。変更差分やextra payloadの大きさは一様ではないため、件数だけの制限では不十分。

**次の設計:** entryごとの保持量推定、総予算、古いundoの破棄、redoクリア時の解放、単一巨大entryの扱いを定義する。推定量と実RSSは区別する。Undo/Redoの意味論を維持する。

### 3. EventPumpの無界キュー（P1）

`EventPump` は `std::sync::mpsc::channel` を使用し、pending件数・推定payload bytes・滞留時間を計測する。ただし推定payload bytesは実メモリ量ではなく、無界キュー自体は残る。

**安全条件:** Finalイベントを黙ってdropしない。bounded channelへの単純置換は不可。producer backpressure、永続化スプール、イベント分類（coalescibleなPartialとlosslessなFinal等）、shutdown/drain時の順序を含めて設計する。障害注入でFinal欠落ゼロを検証する。

### 4. EditSession scope再計算（P1）

`EditSession::scope()` は変更時に `DocumentChange::compute(base, working)` を再実行する。`can_move_caret_to()` からも呼ばれ、編集状態によっては操作ごとに差分計算が繰り返される。

**改善方針:** working更新時にscopeを計算・更新するか、revision付きキャッシュを導入する。キャレット移動と編集の既存ロック境界を維持し、変更の追加/取消/commit後のscopeをテストする。

### 5. ASR worker起動時のpanic（P2）

`crates/asr-adapter/src/live.rs` のworker thread spawnで `expect` を使用している。OSスレッド作成失敗がpanicとして伝播する。

**改善方針:** 起動APIをResult化し、spawn失敗を既存AsrErrorへ変換する。worker/pump等の部分初期化時のdrop・join・sender closeを検証する。呼び出し元のAPI変更範囲を調査してから実施する。

### 6. Recovery lifecycleのString型（P2）

Recovery viewのlifecycleはコメントで許容値を列挙したStringである。typoや未知値を型で排除できない。

**改善方針:** serde/TS生成と既存UI契約を調査し、enumへ移行する。wire formatは互換性を維持し、未知値の扱いを明示する。

### 7. u64とTypeScript numberの精度契約（P2）

一部u64値はTS側でnumberとして公開される。JavaScriptの安全整数上限を超える値は正確に表現できない。

**改善方針:** revision/generation等の到達可能範囲を確認し、安全整数以内の制約または文字列wire形式を採用する。変更時はUI契約とテストを更新する。

### 8. 保存・ABI・音声データ経路（P2）

- .vdoc外部更新検知がsize/mtime依存なら、同一size・mtime粒度の競合を見逃す可能性がある。fingerprint/lockの必要性を検討する。
- Windowsの.gaps親ディレクトリ同期はOS依存の実機検証が必要。
- AsrConfigのABIサイズ検証はヘッダー/ABI versionと組み合わせて検討する。
- PCM投入時のコピー、NativeSamples mono変換時の一時メモリはプロファイル後に最適化する。

## 優先度付き残課題

| ID | 優先度 | 課題 | 次の処置 |
|---|---|---|---|
| MEM-001 | P1 | 64 revisionでindexが複製される | 不変indexのArc共有、計測 |
| MEM-002 | P1 | Finalを含むEventPump無界キュー | lossless backpressure/spool設計 |
| MEM-003 | P1 | Undo/Redo総メモリ予算なし | byte budgetとeviction設計 |
| PERF-003 | P1 | EditSession scopeの再計算 | キャッシュ/増分更新 |
| PERF-002 | P1 | Segment検索は文書順線形走査 | 実プロファイル後に判断 |
| ROBUST-003 | P2 | ASR worker spawn panic | Result化 |
| TYPE-001 | P2 | Recovery lifecycle String | enum化 |
| TYPE-002 | P2 | u64/TS number精度 | wire契約を明確化 |
| ROBUST-001 | P2 | .vdoc外部更新検知 | fingerprint/lock検討 |
| ROBUST-004 | P2 | Windows directory durability | 実機・障害注入 |
| ABI-001 | P2 | ABI size/version検査 | ABI contract検証 |
| PERF-004 | P2 | PCMコピー | 計測後に所有権API改善 |
| PERF-005 | P2 | mono変換一時メモリ | 計測後にブロック処理 |

## 実機検証専用（コードのみで完了判定しない）

1. 10k/100k/500k SegmentでのRSS、clone 64回、編集後再構築。
2. 大量Undo/RedoのピークRSSと履歴破棄後の解放。
3. UI handlerを遅延させたFinalイベント滞留・欠落ゼロ。
4. 長時間録音、ディスク満杯、強制終了、復旧。
5. Windowsでのrename/flush/directory sync。
6. 実配布ASR DLLでのABI、thread lifecycle、NativeSamples解放。
7. 複数プロセスによる.vdoc同時更新。

## 実装順序

1. PR #99 WAV header overflow修正をCI・レビュー完了後に統合。
2. MEM-001: TranscriptDocumentの不変indexをArc共有し、cloneコストを削減。
3. MEM-003: Undo/Redo byte budget。
4. PERF-003: EditSession scopeキャッシュ。
5. MEM-002: lossless EventPump backpressure/spool設計・実装。
6. ROBUST-003、TYPE-001/002、ABI-001。
7. 保存競合・Windows durability・PCM経路。
8. 実機検証と全体再レビュー。

## 制約

- UIファイルは変更しない。Cursor側UI作業と競合する場合はUI側を優先。
- 実機依存項目はCursor向け検証リストに残し、コード上の成功と混同しない。
- CI未実行/未完了の変更を成功扱いしない。
- 性能改善値はベンチマーク実測前に記載しない。


---

## 実装進捗の更新（2026-12-17、PR #101/#102 統合後）

この節は元レビューを消さずに、統合済み項目と未完了作業を分離する。PRのマージはコード統合を意味し、実機性能計測・実運用検証の完了を意味しない。

### 完了済み（コード統合済み）

| ID | 状態 | 統合内容 | 残る確認 |
|---|---|---|---|
| MEM-001 | 実装済み、計測待ち | PR #101。TranscriptDocumentの不変index群をArc共有し、revision clone時のindex複製を抑制。Arcポインタ共有テスト追加。 | 10k/100k/500k規模でRSS・割当量・clone/編集コストを計測。実測前に改善率を主張しない。 |
| MEM-003 | 実装済み、実測待ち | PR #102。Undo/Redo合計256件・概算64 MiB上限、古い履歴の決定的eviction、Redo破棄、clear時のVec容量解放。 | extra内部のheap、allocator overheadは推定対象外。大きなextraを使う実経路の保持量、単一巨大entry、Undo/Redoの意味論と実RSSを検証する。 |

PR #102 はCI（Ubuntu Rust、Windows Rust、Frontend）全ジョブ成功後、2026-12-17にsquash merge済み。merge commit: `7cb906b40e7590759e16161e8dd8e6fde54dda13`。PR #101 のmerge commit: `89d05404c3a12c76a927e736ad7d99538e583573`。

### 未完了課題の実装バックログ

#### P1: 次に着手する項目

**PERF-003: EditSession scope再計算**
- 対象: `crates/editing/src/session.rs`、`crates/editing/src/change.rs` と関連テスト。
- 問題: scope参照のたびにbase/working間のDocumentChangeを再計算している可能性がある。特にcaret可否判定など読み取り経路での重複計算を確認する。
- 実装方針: まず全mutating methodとscope呼び出し元を列挙。workingの変更revisionに紐づくキャッシュ、または安全な更新時再計算を選ぶ。キャッシュの無効化漏れを避け、単純な全メソッド手動invalidateを採用する場合は全更新経路を網羅する。
- 必須テスト: 初期状態、各編集操作、操作の取消/置換、複数操作連続、commit/rollback後、caret移動のみ、scope再取得、キャッシュヒット/無効化。キャッシュ結果と常時compute結果の同値性を検証。
- 性能検証: scope呼び出し回数、DocumentChange::compute回数、10k/100k相当の編集セッションを測定。改善値は実測のみ記載。
- 完了条件: Rust/Windows/Frontend CI、Clippy、fmt、no-network guard成功。UIファイル変更なし。

**MEM-002: EventPumpの無界キュー**
- 対象: `crates/events/src/pump.rs` とproducer/consumer/shutdown接続箇所。
- 問題: 現在のmpsc無界channelはproducerがconsumerより速い場合にpending queueが増え続ける。pending件数/推定bytes/滞留時間の計測だけでは上限にならない。
- 安全要件: Final/確定イベントを黙ってdropしない。単純なbounded channel置換でproducerをデッドロックさせない。Partial等の集約可能イベントとlosslessイベントを分類し、順序・終了処理・キャンセルを明示する。
- 実装前に比較する案: producer backpressure、専用dispatcher、lossless disk spool、Partialのみcoalesce。スレッド所有関係とUI handlerの遅延時挙動を確認してから選択。
- 必須テスト: consumer遅延、consumer停止、queue上限到達、producer複数、shutdown中の送信、panic/切断、Final連続、順序保証、Final欠落ゼロ。bounded化する場合はdeadlock/livelockテスト。
- 完了条件: queue memory boundまたは明示的なspool上限/容量枯渇動作を定義し、Final losslessを自動テストで保証。

**PERF-002: Segment検索の線形走査**
- 対象: Segmentの時間/位置検索呼び出し元とdocument index。
- 方針: 先に代表的な検索パターン・文書サイズ・呼び出し頻度をprofile/benchmark。検索順序、重複timestamp、境界値、更新時index整合性を整理し、必要な場合のみtemporal index等を導入。
- 必須テスト: 空文書、同時刻、境界値、逆順/不正時刻、編集後index再構築、既存検索との同値性。
- 禁止: 計測なしに追加indexを導入してメモリ増加を正当化しない。

#### P2: 堅牢性・型契約・ABI

**ROBUST-003: ASR worker thread spawnのpanic除去**
- 対象: `crates/asr-adapter/src/live.rs` と起動APIの呼び出し元。
- spawn失敗をpanicではなく既存または適切なAsrError/Resultで返す。部分初期化時にworker、pump、channel、resourceが漏れず停止することを確認。
- spawn失敗を注入可能にするテスト seamを検討。正常起動、worker終了、shutdown、二重shutdownも検証。

**TYPE-001: Recovery lifecycleのString契約**
- 対象: `crates/contract`、serde、TS生成、UIとのwire契約。
- 許容値をenum化し、JSON wire valueを明示。未知値のdeserialize方針（拒否/Unknown保持/forward compatibility）を決める。
- UIファイルは変更しない。UI契約変更が必要なら型定義・Cursor向け指示書に分離して競合を避ける。

**TYPE-002: Rust u64とTypeScript numberの精度**
- 対象: contract DTO、serde境界、生成TS型。
- すべての公開u64フィールドを棚卸しし、最大値・増加率・寿命から安全整数上限超過の現実性を評価。安全整数制約、文字列wire形式等をフィールド単位で決定。
- JSON round-trip、境界値（2^53-1、2^53、u64::MAX）、TS側変換テストを追加。暗黙のnumber変換を残さない。

**ABI-001: AsrConfig ABI size/version検査**
- 対象: ASR FFIヘッダー、Rust/C境界、DLLロード/初期化。
- struct sizeだけでなくABI version、alignment、field layout、呼び出し規約、所有権/解放関数を一体で確認。古いDLL/新しいDLL/不一致時に安全なエラーを返す。
- C側static_assertとRust側size/alignment testsを追加。実配布DLLとの互換性は実機検証に残す。

**ROBUST-001: .vdoc外部更新・同時編集検知**
- 対象: 保存・ロード・競合検知経路。
- size/mtimeだけで検知している箇所を特定し、同一size・mtime粒度の更新を見逃す条件をテスト。content fingerprint、file identity、lock等を比較し、コストとネットワークFS挙動を考慮して選択。
- 複数プロセス更新、atomic replace、ファイル削除/再作成、時計粒度差、保存中の外部更新を検証。

**ROBUST-004: Windows .gaps directory durability**
- 対象: Windowsのrename/flush/parent directory durability。
- OS APIの保証範囲を確認し、未保証のdirectory syncを保証済みと表現しない。失敗時のエラー/復旧挙動を定義。
- Windows実機でプロセス強制終了・OS再起動相当・rename直後の障害注入を行う。コードレビューだけで完了扱いにしない。

#### P2: 音声データ経路の性能

**PERF-004: PCM feedのコピー**
- 対象: `samples.to_vec()` とその所有権境界。
- コピー回数・サイズ・スレッド間受け渡しをprofile。借用sliceの寿命を跨ぐ必要があるかを確認し、所有権移譲/再利用buffer/チャンク化を比較。
- 音声欠落、順序、buffer reuse後のデータ破壊、backpressureをテスト。計測で有意差がなければ複雑化しない。

**PERF-005: NativeSamples mono変換の一時メモリ**
- 対象: NativeSamplesのmono変換/チャンネル処理。
- 一時Vecのピーク量と変換レイテンシをprofile。ブロック処理または書き込み先再利用を検討。
- channel数、sample rate、空入力、端数block、長時間streamで出力同値性と解放を検証。

### 実機・外部環境でのみ完了判定できる項目

以下はコード実装やCI成功だけでは完了にしない。検証記録（OS/CPU/メモリ/DLL版/データ規模/手順/結果）を残す。

1. MEM-001: 10k/100k/500k Segment、異なるChunk数でのRSS/割当量、clone 64回、編集後index再構築。
2. MEM-003: 大規模差分・大きなextraを含むUndo/Redoの実RSS、eviction後の解放、長時間編集。
3. MEM-002: UI consumer遅延・停止時のqueue上限、Final欠落ゼロ、shutdown/drain。
4. PERF-002/003: 実データ規模での検索/編集操作レイテンシと計算回数。
5. 長時間録音、ディスク満杯、権限喪失、強制終了、復旧。
6. Windowsでのrename/flush/directory durability。
7. 実配布ASR DLLでのABI互換性、thread lifecycle、NativeSamples解放。
8. 複数プロセスによる.vdoc同時更新・競合回復。
9. 対象端末でのCPU/RAM上限、長時間稼働、録音中のUI応答性。

### Claude向け作業ルール・実装プロトコル

- 最初にこの文書と最新main、関連実装、既存テスト、CI workflowを読み、課題IDの状態を更新してから着手する。
- 1課題につき「現状確認 → 再現テスト → 実装案 → 影響範囲レビュー → 実装 → 多段レビュー → fmt/Clippy/tests → CI」の順で進める。
- 修正前に関連する全mutating/call-siteを検索し、キャッシュ無効化、所有権、スレッド終了、wire互換性などの横断影響を確認する。
- CI失敗時はログの最初の根本エラーを特定し、症状だけの回避や無関係な変更を避ける。失敗パターンと再発防止テストを課題ドキュメントに追記する。
- CIはUbuntu Rust、Windows Rust、Frontendをすべて確認する。未完了・skipped・cancelledは成功扱いにしない。
- UI実装はCursor側が担当中。UIファイルを変更しない。競合時はUI側変更を保持し、必要な契約変更は独立した仕様/指示書にする。
- 実機検証項目は実装完了と分離し、上記の検証記録が揃うまで未完了とする。
- 性能改善はbenchmark/profileの前後値を保存し、測定条件を揃える。数値を推測しない。
- 各PRは目的を絞り、課題ID、変更範囲、設計判断、テスト、CI結果、既知制約、実機検証項目を記載する。
- マージ後にこの文書の状態・次の着手順を更新する。完了項目を削除せず、完了コミットと残検証を記録する。

### 推奨着手順（最新）

1. PERF-003: EditSession scope cache（次の実装対象）。
2. MEM-002: EventPump lossless backpressure/spool設計と実装。
3. PERF-002: 計測を先行し、必要性を判断。
4. ROBUST-003: worker spawnのResult化。
5. TYPE-001/TYPE-002: contractとTS wire互換性をセットで対応。
6. ABI-001: ABI version/layout検証。
7. ROBUST-001/ROBUST-004: 保存競合・Windows durability。
8. PERF-004/PERF-005: profile後に音声経路を最適化。
9. 実機検証、全体多段コードレビュー、残課題の再棚卸し。

---

## 実装進捗の更新（2026-12-17、Claude 引き継ぎ後）

| ID | 状態 | 内容 | 残る確認 |
|---|---|---|---|
| PERF-003 | 実装済み、計測待ち | `EditSession` が scope をフィールドに持ち、`working` を変える唯一の経路 `apply` でだけ計算し直す（最初の変更は今回の差分をそのまま使う）。`scope()` は参照を返し、`can_move_caret_to`・`move_caret` は差分を計算しない。書き込み 1 回あたりの差分計算は従来と同じ 2 回（初回は 1 回）、読み取りは 0 回。保持値が毎回 `DocumentChange::compute(base, working)` の結果と一致することを各操作（挿入・削除・置換・拒否・空操作・Segment をまたぐ置換・確定）の後で検査するテストを追加。 | 10k/100k 規模の編集セッションでの応答時間（数値は実測のみ） |

| ROBUST-003 | 実装済み | `LiveEngine::spawn` が `Result` を返す。OS がエンジンのスレッドを作れないときは `AsrError::Create` を返し、作りかけの配送スレッド（`EventPump`）は Drop で止めて片付ける。呼び出し元（Tauri の `EngineFactory`・試験・PoC）は `Result` を受け、アプリでは「エンジンを作れない」として既存の失敗の経路に乗る。失敗を注入する試験（常に走る単体試験と、実ライブラリで配送スレッドとハンドラが解放されることを確かめる `--ignored` の試験）を追加。 | Windows 実機でのスレッド枯渇時の表示 |

| MEM-002 | 実装済み、実機計測待ち | 設計は下記。`EventPump` に上限（`EventPumpLimits`、既定 4096 件・32 MiB）を付け、超えたら投入側を空きが出るまで待たせる（捨てない背圧）。配送スレッド自身からの投入は待たせない（自己デッドロック回避）。1 件だけなら上限より大きくても受け付ける。締め切りは待っている投入側を起こして `false` を返す。待った回数・時間を `EventPumpStats` / `FeedStats` に出す。試験: 上限での待機と順序・欠落なし、満杯時のハンドラ内投入、待機中の締め切り、バイト上限を超える単一イベント、小さい上限での多 producer（各 producer 内の順序・重複なし・peak が上限以下）、ハンドラ panic の隔離。 | UI ハンドラを遅延させたときの滞留と `skipped_samples` を実機で確認 |

**MEM-002 の設計（比較と選択）**
- 経路: エンジン（コールバック）→ `EventPump` → ハンドラ（ジャーナルへ追記して Actor mailbox へ送る）→ Actor。Final はハンドラでジャーナルへ書かれてから mailbox に入る。
- 比較した案: (a) 投入側を待たせる、(b) 専用 dispatcher、(c) ディスクへのスプール、(d) Partial だけ合流。(d) は既に実装済み（Partial は最新値スロット、配送列に 1 件まで）なので、残る無界は Final 等の非合流イベント。
- 選択: (a)。投入側はエンジンスレッド（とネイティブのコールバックスレッド）で、待たせると供給コマンド列（64 件）が詰まり、録音側の `try_feed` は `Backlog` を返して音声を `skipped_samples` に数える。認識結果は捨てず、取りこぼした音声は数として見える。(c) はハンドラが既にジャーナル（ディスク）へ書いているため二重になり、(b) は今の単一配送スレッドと同じ。
- デッドロックの確認: ハンドラは Actor を待たない（mailbox は無界の送信）。ハンドラが取るのはジャーナルの Mutex だけで、Actor はこれを短時間しか持たず、持ったままエンジン呼び出しや配送の drain をしない。`finish` / `drain_events` はエンジンスレッドの処理後に配送の完了を待つが、配送側は進めるので詰まらない。ハンドラ内からの投入は上限を無視する。
- 範囲外: Actor mailbox はコマンドと共用で、Actor 自身が `drain_events` で配送を待つため、ここに上限を付けて配送側を待たせるとデッドロックする。滞留は既存の `AsrMailboxMetrics` で測る（Final はジャーナルに書かれているので、Actor が遅れても失われない）。

| TYPE-001 | 実装済み | `AsrRecoveryCandidateView.lifecycle` を `RecoveryLifecycleView`（active/interrupted/completed/cancelled）に。wire の文字列は従来どおり。契約は同じ版の Core と UI のあいだだけで使うので、未知の値は拒否（値を足すときは契約の版を上げる）。往復と未知値拒否の試験。契約 0.33.0。 | — |
| TYPE-002 | 実装済み | 契約の `u64` 全 25 欄と `SamplePos` を棚卸しし、すべて `number` のまま上限 2^53−1 を serialize / deserialize の両方で強制（`contract::wire::js_safe`）。値の種類（版・サンプル位置・バイト数・件数・世代）はどれも現実に届かないので文字列 wire にはしない。超えたら黙って丸めず誤り。Tauri は JSON にできないイベントだけを落として記録し、購読は切らない（以前は `Channel::send` の失敗で購読が外れていた）。2^53−1 / 2^53 / u64::MAX / 小数 / 負数の試験。 | — |
| ABI-001 | 実装済み、配布 DLL での確認待ち | 読み込み時に版を照合（同じ major で、ヘッダー 0.20.0 以降。読めない版は拒否）。`AsrConfig` もネイティブが写しより小さければ拒否（写しの末尾の設定を黙って読まれないように）。`AsrEvent` / `AsrConfig` の大きさ・整列・主な欄の位置を、ヘッダーを C コンパイラで測った値と照合する試験（64 ビット）。ローカルで作った 0.20.0 の実ライブラリで読み込みを確認。C 側の `static_assert` は sherpa-embed-asr 側の作業として残す。 | Windows の配布 DLL で読み込み、古い DLL での拒否表示 |
| ROBUST-001 | 実装済み | `.vdoc` の `FileStamp` に、末尾 64 KiB の SHA-256（ZIP の中央ディレクトリ = 全エントリの CRC32・大きさ・位置）と、Unix ではファイルの実体（device, inode）を足した。大きさ・日時が同じままの書き換え、日時を保つ複製での置き換え、削除して作り直しを保存前に `Conflict` にする。ファイル全体は読まない（音声が大きい）。同じアプリ同士は既存の編集ロック（`.vdoc.lock`）で防ぐ。 | Windows（実体 ID なし）とネットワークドライブ・同期フォルダでの挙動 |
| PERF-002（編集の応答）・PERF-004・PERF-005 | 計測済み、変更なし | `app-core` の例 `edit_bench` で測定（`docs/performance.md`）。1 万発話で 1 回 10〜20 ms、10 万発話で約 0.2 秒。8 割は操作ごとの全体の射影と差分（`Core::publish`）。想定の長さでは問題ないので変えない。PERF-004 の写しは認識の CPU 時間の 0.1% 未満。PERF-005 の `to_mono` は製品から呼ばれない。 | 対象機での `edit_bench` と実データでの体感（PERF-DEVICE-04） |

作業プランの全体は `docs/standalone-release-plan.md`。
