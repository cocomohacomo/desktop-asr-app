# R22〜R30 Claude実装引継ぎ・作業指示書

- 作成日: 2026-12-10
- 対象: `cocomohacomo/desktop-asr-app`
- 基準main: `6333c5b70e53ae3925b968c3667e6a1092a5b7fb`
- 上位計画: `docs/r22-r30-implementation-execution-plan.md`（PR #21）
- 詳細レビュー: `docs/p0-p2-r22-r30-detailed-code-review.md`
- 状態: 実装前の引継ぎ。コード変更・テスト成功を意味しない。

## 1. Claudeへの最重要指示

最新mainをcheckoutし、上記計画書・詳細レビュー・基本仕様書・本書を読んでW0から実装すること。最優先はデータ保全。取得済みPCM、未保存PCM、ユーザー編集、Finalイベント、最後の正常DB/backupを失わないこと。

絶対条件:
1. 新世代の書込・sync・検証・commit前に旧正常データを削除しない。
2. I/O/復旧失敗、Final未配送、gap破損を成功扱いしない。
3. Partialのみ明示的な最新値集約を許す。Final・話者確定・ユーザー確定情報は欠落/重複/逆順を許さない。
4. PCMをメモリだけに置かない。永続化または再試行可能な退避先へ移し、上限超過時はBackpressureか安全停止。
5. PR #19/#20で入った機能を再実装せず、最新コードで確認して退行を避ける。
6. 巨大な一括変更を避け、独立レビュー可能な作業単位・PRに分ける。
7. 未実行テストを成功と報告しない。未実施は明記。
8. 必須CI全成功、最新base、conflictなし、mergeable確認前にmainへマージしない。
9. 基準SHAよりmainが進んでいれば最新mainを優先し、巻き戻さない。
10. 仕様矛盾やデータ損失リスク発見時は危険な実装を止め、根拠・影響・推奨案を報告。

## 2. 開始時の再調査

- [ ] git statusを確認。既存作業を破棄しない。
- [ ] git fetch後、最新main SHAを記録。
- [ ] PR #21計画書、詳細レビュー、基本仕様書、本書を読む。
- [ ] PR #19/#20の変更と既実装範囲を確認。
- [ ] 最新mainのCI状態、workflow、Rust workspace、Frontend scriptsを確認。
- [ ] 対象コードの呼出し元、状態遷移、永続化境界を追跡。
- [ ] 再現テストとbaseline測定値を記録。
- [ ] 各作業の不変条件、故障点、rollback/recovery方法を実装前に文書化。

重点ファイル（最新mainでパス再確認）:
- `crates/app-core/src/edit_journal.rs`
- `crates/app-core/src/db_backup.rs`
- `crates/events/src/pump.rs`
- `crates/app-core/src/actor.rs` と `actor/`
- `crates/audio/src/journal.rs`
- `crates/app-core/src/recovery.rs`
- `crates/asr-adapter/src/live.rs`
- `apps/desktop/src/components/ChunkList.tsx`
- `apps/desktop/src/components/Transcript.tsx`

## 3. 基準mainの重点観察事項

以下は基準mainでの観察であり、最新mainで再確認する。これだけで欠陥確定とはしない。

### R22-A 編集ジャーナル
`edit_journal.rs` はsnapshotとJSON metadataを別ファイルで更新し、一時ファイル、sync、rename、SHA-256、backup、fallbackを持つ。ファイル単位renameだけではペア全体のcommit原子性は証明できない。

必ず確認:
- backup snapshot/metadata作成途中のクラッシュ
- snapshot更新後、metadata更新前のクラッシュ
- 世代不一致、checksum不一致
- `vdoc::save` のsync/rename/親dir永続化契約
- fallback時の世代混同
- scan/remove/recoveryの二重表示・誤削除
- 同一pathへの複数writer競合

generation IDとcommit/seal等で世代を一意に結び付ける。旧形式の互換性も維持・検証する。

### R22-B DB backup/restore
DBとWAL/SHM/journal sidecarの整合性、既存claim/metadata/schema検証、複数rename、rollback自体の失敗、強制終了後のstaging/manifest/claim、backup/restore/prune競合、sealer/archiveの全量Vec化を確認する。旧DBを先に消さず、新DB検証と切替確定まで旧DB/sidecarを回復可能に保護する。

### R23 録音/gap
PR #19/#20でPCM保持、truncate修復失敗の報告、.gaps初回作成の排他性/sync、recovery時のframe範囲検査等が入っている。これらを壊さない。PCM受領・journal永続化・emergency永続化・ASR供給位置を分離。統合中クラッシュで元partまたは統合済みデータを残す。gap破損時に原本PCMを削除/短縮しない。recovery再実行で二重挿入せず、PCM hashを照合する。

### R24/R25 EventPump・ASR・Shutdown
pending件数はqueue上限ではない。bounded化でFinalをdropしない。Shutdownはproducer停止→受付停止→Final確定/queue drain→worker join→resource releaseの依存関係を定義。panic、二重shutdown、post/close競合、join失敗を試験する。

## 4. 作業パッケージと順序

PR #21の順序を基本とする。R30は最小fault seamから開始し、各作業で拡張して最後に統合する。

### W0 Baseline / Fault seam設計
依存図・状態遷移・テスト一覧・再現失敗・baseline測定値・CrashPoint一覧・再起動後期待状態を記録。全FS一律trait化など過剰抽象化を避け、注入境界の理由を説明する。

### W1 R30 最小Fault injection
create_new、partial write、write、file sync、parent sync、rename、truncate、remove、read/metadata失敗と、指定phase中断を再現可能にする。seed/CrashPoint名/phase/期待状態を失敗時に出力。本番経路とtest経路の差を最小にする。

### W2 R22-A 編集journal世代commit
snapshot/metadataをgeneration IDで結び、commit前後を識別。不完全世代・metadata不一致・checksum不一致を採用せず、最後の正常世代を保持。recovery冪等、primary/backup重複表示防止、旧形式互換を実装。

故障テスト: snapshot/metadataの書込前・途中・完了後、sync/rename/parent sync、seal前後、recovery中断・二重実行、checksum/generation/sequence異常、permission denied、disk full相当。

合格: 全crash pointで最後の正常世代が復旧可能。不完全世代を正常扱いしない。元.vdocを誤上書きしない。旧形式互換をテストで証明。

### W3 R22-B DB backup/restore
generation ID付きmanifest/seal、staging→data sync→metadata sync→seal/rename、restore manifest（source generation/target/phase/checksum/schema version）、旧DB保護下のstaging展開・検証、切替後の完了marker、起動時のrollbackまたは安全resume、sidecar世代混在防止、streaming化を実装。

故障テスト: manifest/staging/展開/検証/旧DB退避/新DB切替/完了marker/cleanup各phase中断、sidecar競合、checksum/schema不一致、rollback失敗後の再起動、並行backup/restore/prune、大容量peak RSS。

合格: interruption後に旧DBまたは完全検証済み新DBが利用可能。両方利用不可なら上書き/削除せず復旧待ち状態。世代消失競合なし。メモリがDB全量に比例しないことを測定。

### W4 R23-A 録音journal/emergency PCM
PCM各位置を個別追跡。bounded staging、退避・再試行、失敗時のPCM所有権、stop/shutdown/actor crash共通状態機械、emergency統合のplan/commit/cleanup分離と冪等化を実装。削除失敗時はデータ保持優先。

故障テスト: write/sync/truncate/rename/parent sync/remove、連続失敗時の上限/Backpressure/安全停止、stop中PCM、二重stop、worker panic、複数part・重複・順序異常・統合中断、PCM hash一致。

### W5 R23-B gap/timeline
checked arithmeticでframe range検証。0長/逆順/重複/overlap/範囲外/overflowを分類。recovered frame数・gap metadata・timelineを相互検証。gap不明時は原本保持し完全録音と誤表示しない。silence reconstructionを決定的・冪等にする。

### W6 R24 Lock/EventPump/Shutdown
owner identity/generation/PID/host/process start/stale判定を整理。unknown ownerを安易にstale扱いしない。marker/claim解放は所有者一致必須。受付停止、queue drain、Final確定、worker join、timeoutを定義。

故障テスト: 2〜Nプロセス同時起動、stale marker/claim、PID再利用相当、marker/claim各phaseクラッシュ、post/close・feed/shutdown・Final送信/shutdown競合、worker panic/join遅延/二重shutdown、timeout付きdeadlock検査。

### W7 R25 bounded queue / lossless Final
PCM queue、Call queue、Partial slot、Final queue/spillごとに上限・満杯時動作を定義。Partialは同一stream/generation内のみ集約。Finalはsequence付きで欠落/重複/逆順防止。FFI callback内で同期disk I/O/blocking waitをしない。capacity 64は測定してから変更。

### W8 R26 Memory/Copy
最適化前に測定。対象はDB backup/restore、PCM journal/emergency、ASR feed/buffer、waveform cache、vdoc snapshot/history、transcript/ChunkList DOM。fixture例: DB 100MiB/1GiB/4GiB、音声1h/8h/24h、Segment 2万/10万。peak RSS、alloc数、copy bytes、queue/cache保持量、p50/p95/p99を記録。原本/未保存PCM/未配送Finalをevictionしない。測定差のない複雑化を採用しない。

### W9 R27 Actor workerization
open_project等の同期I/O応答baselineを取得。request ID/generation guardで古い結果をCoreへ適用しない。project切替中も旧データ保全。cancel/panic/shutdown/join責務を明確化。worker化で永続化順序を変えない。

### W10 R28 大規模UI
ChunkList/Transcript再render・DOM数・応答を測定。memoization/差分更新を先行。IME、selection、caret、Undo/Redo、検索ジャンプ、keyboard移動を検証するまでvirtualizationを本採用しない。1万/10万Segmentでrender count、interaction latency、memory比較。

### W11 R29 Error taxonomy / Diagnostics
DomainErrorはドメイン不変条件用に維持。上位AppError/FailureClassでretryable/permanent/recovery-required/data-preservedを機械可読化。Notice/IPC/logでcodeとcorrelation IDを統一。PCM、文字起こし本文、声紋、秘密値、個人情報、不要な絶対パスをログへ出さない。rollback/cleanup失敗を握り潰さない。

### W12 R30 統合耐久テスト
W2〜W11のfault seam/CrashPointを共通fixtureから実行。deterministic replay、seed付きstress、multi-process race。通常CI短時間セットとnightly/手動長時間セットを分離。artifactにseed/CrashPoint/phase/状態を保存。実機依存を通常CI成功条件と混同しない。

## 5. CI投入前レビューゲート

Rust:
- [ ] `cargo fmt --all --check`
- [ ] Linux Clippy: `cargo clippy --workspace --all-targets --all-features --locked`
- [ ] Windows Clippy相当のCI成功
- [ ] `cargo test --workspace --all-features --locked`
- [ ] `tools/check-no-network.sh` またはCI同等検査
- [ ] 公開APIのlib re-export確認
- [ ] cfg(unix)/cfg(not(unix))/Windowsの型・lint確認
- [ ] unwrap/expect、let _ =、drop/clone、整数演算、lock order、error path確認

Frontend:
- [ ] package scripts確認の上typecheck/test/build
- [ ] IME/selection/Undo/Redo/keyboard回帰
- [ ] 大規模fixtureのrender/latency測定

差分:
- [ ] 最新mainとの差分全ファイル確認
- [ ] 生成物/lockfile/意図しない変更なし
- [ ] 旧正常データを新commit前に削除しない
- [ ] エラー時のデータ所在と復旧方法が明確
- [ ] 外部不変条件を検証するテストがある
- [ ] Windows/Linuxのrename、directory sync、lock差を確認
- [ ] 抽象化が過剰でない

過去CIエラー再発防止:
- Rustfmt差分漏れ
- unused/dead code（公開export漏れ）
- Clippy needless_continue / map_unwrap_or / assert_is_empty
- Windows非Unix stubの unnecessary_wraps
- stale base / merge conflict

lint抑制は理由・対象cfg・代替不能性をコメントで説明し、lint回避だけの不自然な変更をしない。

## 6. PR・マージ運用

作業単位ごとに最新mainからbranch作成。PRに目的、対象/非対象、不変条件、変更ファイル、テスト、残リスクを記載。CI失敗時はjob logを読み根本原因を修正し、差分レビュー後に再CI。head SHA、最新base、conflictなし、mergeable、全必須job成功を確認してからマージ。マージ後はmain SHAとmain push CIを確認。P0保全経路確定前にP1/P2を先行マージしない。

## 7. Claude作業報告フォーマット

各作業単位で報告:
1. 基準main SHA / branch / PR番号
2. 対象IDと変更範囲
3. 変更ファイル一覧と理由
4. データ保全上の不変条件
5. 故障注入・回帰テスト
6. 実行コマンドと実測結果（未実施は明記）
7. Linux/Windows/Frontend CI結果
8. CI失敗原因・修正・再実行結果
9. 差分レビュー指摘と対応
10. 未解決リスク・次作業依存
11. mainマージSHAとmain push CI（マージ後のみ）

「実装済み」「検証済み」「CI成功」「mainマージ済み」は根拠がある項目だけに使用する。

## 8. Claudeへ渡す実行プロンプト

> リポジトリ `cocomohacomo/desktop-asr-app` の最新mainをcheckoutし、`docs/r22-r30-implementation-execution-plan.md`、`docs/p0-p2-r22-r30-detailed-code-review.md`、`docs/r22-r30-claude-implementation-handoff.md` を熟読してください。
>
> 本書W0から順にR22〜R30を実装してください。最初に現状コード・過去CI失敗・既存テストを確認し、baselineと故障注入設計を文書化。その後W1の最小fault seamを実装し、R22-A、R22-B、R23-A、R23-B、R24、R25、R26、R27、R28、R29、R30統合の順に小さなPRへ分割してください。
>
> PCM、ユーザー編集、Finalイベント、旧正常DB/backupを失わないことを最優先。各作業で故障注入テストを先に追加し、実装後は全差分を行単位でレビュー。CI投入前にfmt、Linux/Windows Clippy、Rust test、no-network、Frontend typecheck/test/buildを確認し、過去CIエラーを再発させないでください。
>
> CI失敗時はログから根本原因を特定し、修正・差分レビュー・再CI。全必須CI成功、最新base、conflictなし、mergeable確認前にmainへマージしない。マージ後はmain SHAとmain push CIも確認してください。
>
> 未実行テストや未確認挙動を成功と報告しない。仕様矛盾やデータ損失リスク発見時は危険な変更を止め、根拠・推奨案・影響範囲を報告。各作業単位の進捗を本書の報告フォーマットで記録してください。

## 9. 現在の状態

- [x] PR #21計画書を参照
- [x] 基準main SHAを記録
- [x] Claude向け作業単位・故障注入・受入条件を整理
- [x] 過去CIエラー再発防止ゲートを明記
- [ ] Claude側W0再調査・baseline取得
- [ ] R22〜R30コード実装
- [ ] コードレビュー・CI
- [ ] mainマージ

本書はClaude側への実装指示であり、コード実装やテスト完了の証明ではない。
