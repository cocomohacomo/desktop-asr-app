# R22〜R30 実装・検証計画

- 文書版: 1.0
- 作成日: 2026-12-10
- 基準 main: `ac1d50e9822c3a05bdfcb682d39a1b29356eb144`
- 対象: `cocomohacomo/desktop-asr-app`
- 仕様正本: `docs/basic-specification.md`
- 詳細レビュー正本: `docs/p0-p2-r22-r30-detailed-code-review.md`
- 状態: 実装実行計画。ここに記す未実装項目を完了扱いにせず、各受入条件とCIを通過したものだけ完了とする。

## 1. 目的と絶対原則

R22〜R30の残存課題を、データ保全を最優先として実装する。既存仕様と既にmainへ入った修正を壊さず、性能改善を理由に音声・Finalイベント・ユーザー編集を破棄しない。

1. アプリが取得したPCMを、保存・復旧のいずれかで追跡可能にする。ASR/UIの失敗を録音保全に波及させない。
2. 永続化済み・未永続化・ASR供給済み・UI反映済みの境界を混同しない。
3. Final/確定イベントは欠落・順序逆転・重複確定を許容しない。Partialのみ明示的な集約を許す。
4. restore/backup/recording recoveryは冪等であり、異常終了後に自動で安全な状態へ収束する。
5. すべてのキュー・キャッシュ・バッファに上限と満杯時の意味を定義する。満杯を無言のdropで処理しない。
6. 変更は小さな作業単位に分割し、各単位でテスト・差分レビュー・CIを行う。
7. 実機マイク試験は本計画の対象外。ただしプロセス強制終了、I/O故障、競合、負荷のソフトウェア故障注入は必須とする。

## 2. 基準と既存修正の扱い

### 2.1 既にmainへ取り込まれた機能

- DB backupのsidecar事前衝突検査、世代claim、metadata同期、schema検証。
- recovery時のrecovered frame数に対するgap境界検査。
- ChunkListのspeaker map/visible chunk memo化。
- 録音journal書込み失敗時にtruncate修復失敗も報告し、未保存PCMを保持する処理と回帰テスト。
- `.gaps` 初回作成の排他的作成、ファイル同期、Unix親ディレクトリ同期。
- ASR live command queueの容量64化、録音向けtry-feedの非ブロッキングBacklog応答。

これらを再実装しない。新規実装は最新mainのAPI/状態機械を再確認してから行う。

### 2.2 CIで再発防止する過去の失敗

直近CIで実際に発生した失敗と予防策:

| 過去の失敗 | 原因・修正 | 今後の予防 |
|---|---|---|
| Rust fmt | 複数回の差分更新で整形漏れ | 変更後にfmt check。最終差分を再取得して確認 |
| Clippy unused/dead code | 新規関数の公開export漏れ | 公開API追加時にlib re-exportと利用箇所を同時確認 |
| Clippy needless_continue/map_unwrap_or/assert_is_empty | lint指摘に対する慣用表現不足 | Linux/Windows双方のClippyを必須化 |
| Windows Clippy unnecessary_wraps | 非Unix stubが常にOkを返すResult型 | cfg別実装のlintをWindows CIで検証。必要なlint抑制は理由をコメント |
| CI初回失敗後の修正 | 修正コミットを追加して再CI | 失敗ログを読まずに再実行・マージしない |
| PR #18 stale base/競合 | PR #19で先に入った変更と重複 | 作業ブランチは最新mainから開始。マージ前にbehind/aheadとchanged files確認 |

CI投入前ゲート:
- `cargo fmt --all --check`
- Linux/Windows `cargo clippy --workspace --all-targets --all-features --locked`
- `cargo test --workspace --all-features --locked`
- `tools/check-no-network.sh` 相当のno-network検査
- Frontend typecheck/test/build
- 変更範囲に応じた故障注入・回帰テスト
- 生成差分・lockfile・公開API・cfg別コードの確認

## 3. R22〜R30 実装要求

### R22-A: 編集ジャーナルの原子性・世代保護 (P0)

**要求**
- ジャーナル追記をrecord/transaction単位で原子的に扱う。途中書込みを正常レコードとして採用しない。
- commit marker/checksum/sequence等により、最後の正常世代を識別できるようにする。
- recoveryは完全性を検証し、破損末尾だけを安全に切り離す。破損を理由に直前の正常世代を失わない。
- 再実行可能で、同一入力を複数回復旧しても結果が変わらない。
- ユーザー編集の確定順序を保持し、ASR後着結果で上書きしない。

**必須テスト**
- record header/body/commit markerの各バイト境界で切断。
- checksum不一致、sequence飛び、重複sequence、巨大/不正長、整数overflow。
- recovery中に再クラッシュ、二重recovery、ディスクfull/permission denied。
- 最後の正常世代が必ず読めること。

### R22-B: DBバックアップ・復元のクラッシュ原子性 (P0)

**要求**
- backup世代をDB snapshotとmetadataの同一generation IDで結ぶ。
- staging → data sync → metadata sync → seal/renameの順序を固定し、seal前の世代を有効バックアップとして公開しない。
- restore manifestにsource generation、target、phase、checksum、schema versionを記録。
- restoreは旧DBを保護したままstagingへ展開・検証し、原子的切替後に完了markerを記録する。
- restore中断時はmanifestから自動rollbackまたは安全なresumeを行う。DB/WAL/SHM/journal sidecarを混在させない。
- backup/restoreのI/Oはstreaming化し、DB全体をVecへ読み込まない。

**必須テスト**
- backup/restoreの全phaseでprocess kill相当のfault injection。
- DB/WAL/SHM/journalの各sidecar競合、checksum不一致、schema不一致。
- restore失敗後に旧DBが利用可能、または明示的に復旧不能として保護されること。
- 世代claimの孤児回復、並行backup/restore、prune競合。
- 大容量DBでピークメモリがDBサイズ比例で増えないことを計測。

### R23-A: 録音ジャーナル・緊急退避統合 (P0)

**要求**
- PCMの受領位置、journal永続化位置、退避位置、ASR供給位置を別々に追跡する。
- 未保存PCMをメモリだけに保持し続けない。bounded stagingと永続退避を用意し、失敗時は録音を安全に停止またはBackpressureする。
- journal write/sync/truncate failure時に、未保存PCMを破棄せず再試行・退避へ遷移させる。
- stop/shutdown/actor crashの各経路でflushと完了判定を共通化する。
- gapは明示的なframe範囲で保存し、音声本体と同一timelineに結び付ける。

**必須テスト**
- write/sync/truncate/rename/parent syncの各故障。
- 連続失敗時のメモリ上限、再試行、退避、復旧。
- 停止要求と書込み中断の競合、停止処理中の二重呼出し。
- PCM hashとrecovered outputの一致。

### R23-B: gaps・無音埋込・復旧timeline完全性 (P0)

**要求**
- gap rangeはchecked arithmeticで検証し、0長・重複・逆順・overlap・範囲外を明確に扱う。
- recovered frame数と音声チャンクのtimelineが一致する。
- 無音埋込はgap metadataから決定的に再構成し、二重埋込を防ぐ。
- gap metadataが壊れても原本音声を保持し、推測で音声を切り詰めない。

**必須テスト**
- frame境界、overflow、隣接gap、重複gap、範囲外、空ファイル。
- recoveryを複数回実行してtimeline/PCM hashが不変。
- metadata破損時に音声本体が残ること。

### R24: EventPump・Lock・Worker Shutdown安全性 (P0)

**要求**
- marker/claim/lockにowner identity、generation、作成時刻、回復条件を定義する。
- 正常終了・panic・強制終了後にstale markerを安全に回復する。
- 同一プロセス内・複数プロセスの取得/解放競合を防ぐ。claim解除は所有者一致を確認する。
- shutdownは受付停止→producer停止→queue drain/finalize→worker join→resource releaseの順で一度だけ実行する。
- worker停止・event pump停止の順序を明示し、deadlock/送信後の孤立を防ぐ。

**必須テスト**
- 2〜Nプロセス同時起動、lock acquire/release、owner crash。
- shutdownとfeed/command/final event送信を同時実行。
- panic、worker join失敗、二重shutdown、stale claim回復。
- bounded timeoutでdeadlockがないこと。

### R25: ASR入力・FinalイベントのBackpressure (P1)

**要求**
- ASR PCM queueは容量・サンプル数・時間の上限を定義し、満杯時に非ブロッキングの明確な結果を返す。
- Partialは最新値集約可能。Final/話者/確定イベントは永続またはlossless経路で配送する。
- Final queue満杯時にdropしない。producer backpressure、spill-to-disk、またはconsumer再開可能なsequence journalを採用する。
- cancel/stop時に予約カウンタ・queue bytes・sequenceが必ず整合する。
- command queue容量64は暫定既定値として計測し、最大音声遅延・メモリとの関係を測定する。

**必須テスト**
- producer速度 > consumer速度の長時間試験。
- queue満杯時のPartial集約とFinal完全性。
- cancel/stopとtry_feedの競合、reservation leak。
- sequence欠落・重複・順序逆転がないこと。

### R26: メモリ・バッファ・コピー効率 (P1)

**要求**
- 音声PCM、DB backup、ASR input、waveform cache、transcript viewの所有権とコピー回数を計測する。
- 全キュー/キャッシュに上限、eviction、pressure responseを定義する。
- DB/音声ファイルは可能な範囲でstreamingし、全量Vec化を避ける。
- cache evictionは再生成可能データだけに適用し、唯一の原本・未保存PCM・未配送Finalは対象外。
- 最適化前後のpeak RSS、allocation/copy量、処理時間を同じfixtureで比較する。

**必須テスト**
- 長時間録音・大規模DB・大規模transcriptを合成した負荷試験。
- queue/cache上限到達と回復。
- 原本/未保存/Finalがeviction対象にならないこと。
- baselineに対するpeak RSSとlatencyの比較レポート。

### R27: Actorと同期I/Oの責務分離 (P1)

**要求**
- Actorのcommand/event loop内に長時間同期I/Oを残さない。
- project open、backup、restore、large file read、cache buildをworkerへ移す。
- request ID/generation tokenで古い非同期結果を破棄し、現在のprojectへ適用しない。
- worker cancelとshutdownの所有権・join順序を定義する。
- 永続化の順序保証はworker化後も維持し、並列化でcommit順序を変えない。

**必須テスト**
- 大容量open中もstatus/stop/command応答が規定時間内。
- project切替中に古いworker結果が返る競合。
- cancel、panic、worker失敗、shutdown。
- 連続open時のworker/メモリリークなし。

### R28: UI大規模文書・ChunkList・Transcript (P1)

**要求**
- 高頻度再生位置/波形stateを本文・設定stateから分離する。
- 可視範囲中心の描画、memoization、安定keyでDOM/React workを抑える。
- IME composition、selection range、undo/redo、segment/chunk境界の編集整合性を維持する。
- virtualize導入時もキーボード上下移動・範囲選択・検索・アクセシビリティを壊さない。
- rendering optimizationによって編集中テキストを破棄・再初期化しない。

**必須テスト**
- 1万/10万segment相当の合成fixture。
- IME中のPartial/Final更新、selection維持、undo/redo。
- キーボード操作、範囲選択、スクロール、仮想化境界。
- render count、interaction latency、memoryの比較。

### R29: エラー分類・診断・ログ (P2)

**要求**
- error classをValidation/IO/Corruption/Concurrency/Backpressure/Cancelled/Unavailable等に整理する。
- UI Notice、IPC error、structured logで同じfailure code/correlation IDを使用する。
- 利用者向け文言と診断詳細を分離し、秘密情報・音声本文・個人情報をログへ出さない。
- retryable/permanent/recovery-requiredを明示し、誤った自動再試行を防ぐ。
- 障害を成功扱いするfallbackや`let _ =`による重要エラー握り潰しを排除する。

**必須テスト**
- error mapping全variant、未知コード、serialization roundtrip。
- UI noticeとログのcorrelation ID一致。
- secret/audio payloadがログに含まれないこと。
- retry policyがfailure classに一致すること。

### R30: 統合故障注入・耐久テスト基盤 (P0 release gate)

**要求**
- filesystem/storage/clock/process boundaryをtraitまたはtest seamで注入可能にする。
- CrashPointを名前付き・決定的に指定できるようにする。
- write/sync/rename/truncate/lock/queue/worker lifecycleの失敗を再現できる。
- seed付きstress testで競合を再現し、失敗時にseed/trace/phaseを出力する。
- 各R22〜R29の故障シナリオを共通fixtureから実行できる。
- 通常CIで短時間の必須セット、nightlyで長時間・高負荷セットを分離する。実機依存はCI必須セットへ混入させない。

**必須テスト**
- CrashPoint全箇所でkill/restart/recovery。
- I/O fault matrix、queue saturation、multi-process race。
- deterministic replay、recovery idempotency、audio hash integrity。
- 失敗seed/ログ/fixtureをartifactとして保存。

## 4. 実装順序と作業単位

各単位は独立PRまたは明確なcommit groupとし、mainを基準に順次積む。依存関係があるため、後続を先行マージしない。

| 順序 | 作業 | 主な依存 | 完了ゲート |
|---:|---|---|---|
| 0 | 現状再調査・baseline・fault seams設計 | なし | 現在のAPI/状態遷移/計測値を記録 |
| 1 | R30基盤の最小fault seam | 0 | deterministic I/O fault test |
| 2 | R22-A edit journal atomicity | 1 | crash matrix + last-good generation |
| 3 | R22-B backup/restore manifest | 1 | interrupted restore recovery + streaming |
| 4 | R23-A recording durability | 1,2 | PCM hash preservation |
| 5 | R23-B timeline/gap verifier | 4 | idempotent timeline |
| 6 | R24 locks/shutdown | 1 | multiprocess and shutdown race |
| 7 | R25 input/final queues | 6 | bounded memory + lossless Final |
| 8 | R26 memory/copy reduction | 2-7 | before/after metrics |
| 9 | R27 Actor workerization | 6 | responsive actor + generation guard |
| 10 | R28 large document UI | 9 | large fixture + edit integrity |
| 11 | R29 error taxonomy/diagnostics | 1-10 | mapping/log privacy tests |
| 12 | R30 integrated durability suite | 2-11 | full crash/fault/stress matrix |

## 5. 実装・レビュー・CI運用手順

各作業単位で以下を必須とする。

1. 最新mainと対象コード、過去のPR/CI失敗ログを確認する。
2. 既存仕様と詳細レビュー文書を参照し、変更対象・不変条件・rollback方法を記録する。
3. 実装前に回帰テストまたは故障注入テストを追加する。
4. 実装後、差分全体を行単位でレビューする。特にerror path、drop/clone/unwrap、integer arithmetic、lock order、cfg(unix/windows)、shutdown順序を確認する。
5. ローカル実行可能な環境ではCIと同じコマンドを実行する。実行できない場合はその事実を明記し、CI結果で補完する。
6. CI投入前にfmt/Clippy/test/frontend/no-networkの対象コマンドと過去エラーの再発有無を確認する。
7. CI失敗時はログを読み、根本原因を修正し、差分レビュー後に再投入する。
8. 全必須ジョブ成功、head SHA固定、mergeable、base最新、変更ファイル/生成物確認後にのみmainへマージする。
9. マージ後main SHAとpush CIを確認する。失敗時は修正PRを作成する。

## 6. 共通リリース受入条件

- PCM取得済み区間のhashが保存・復旧後に一致する。
- recoveryが冪等で、最後の正常世代を保護する。
- backup/restore interruptionで旧DBまたは完全検証済み新DBのいずれかを利用可能にする。
- Final/確定イベントが欠落・重複・順序逆転しない。
- 全キュー/キャッシュに上限があり、満杯時にデータ保全方針が明確。
- lock/worker shutdownにdeadlock・stale ownershipがない。
- 大規模データでメモリと応答性が計測され、基準値と比較できる。
- error logに音声本文・秘密情報を含めない。
- Linux/Windows CI、Frontend CIがすべて成功。
- 実機試験以外のソフトウェア故障注入・耐久試験が完了。

## 7. 現在の進捗

- [x] R22〜R30の詳細コードレビュー文書をmainへ反映済み。
- [x] PR #19/#20で取り込まれた録音/backup/ASR関連の部分改善を反映済み。
- [ ] 本書をmain起点の独立ドキュメントcommitとして確定。
- [ ] R22〜R30残存実装。
- [ ] 差分レビューと過去CIエラー再発防止。
- [ ] 全CI成功。
- [ ] mainマージとmain CI確認。

完了状態はチェックボックスを根拠付きで更新する。計画書の存在を実装完了の根拠にしてはならない。
