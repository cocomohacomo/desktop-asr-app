# R22〜R30 実装進捗（Claude）

- 基準 main: `a949a42`
- ブランチ: `claude/clever-mayer-kpafh6`（PR は作らず、CI 成功後に main へ fast-forward）
- 指示書: `docs/r22-r30-claude-implementation-handoff.md`

## W0 再調査の結論

最新 main（PR #19/#20 とその後の修正込み）で各指摘を確かめた結果:

| ID | 判定 | 根拠 |
|---|---|---|
| R22-A1/A2 | 設計上は解消済み・試験不足 | 情報（.json）がスナップショットの SHA-256 を持ち、組の不一致は採らない。primary を変える前に正常な組を backup へ写すので、2 世代で足りる。世代 ID の追加は不要と判断（ハッシュが世代を一意に結ぶ）。全段の停止試験を追加 |
| R22-A3 | 修正 | `vdoc::save` のディレクトリ同期失敗（Unix）を成功扱いしない |
| R22-B1/B2 | **修正（実害あり）** | 復元の置き換え途中に止まると DB の場所が空になり、次の起動で空の DB が作られ元の DB を見失っていた |
| R22-B3 | 解消済み | `move_db` は置き換え先の全ファイルを先に確かめて衝突を拒否 |
| R22-B4/B5 | 解消済み | 世代 ID の `create_new` 予約、目録の sync・rename・ディレクトリ同期、schema 検査 |
| R22-B6 | 未着手（P1, W8） | 全量 Vec。計測なしに API を変えない方針どおり、計測を先に行う |
| R23-A1 | 解消済み＋試験 | 退避は（録音, 開始位置）の順に統合し、各統合は連続性と重複区間の PCM 一致を確かめる。順序・内容違いの試験を追加 |
| R23-A2/A3/A5 | 解消済み | `read_gaps_within_frames`、.gaps 初回作成時の親ディレクトリ同期、切り詰め失敗の報告（位置指定の書き込みなので次の書き込みは正しい位置から） |
| R23-A4 | 修正 | 統合後、退避を消す前に開き直した録音ファイルと全フレームを再照合 |
| R23-B | 解消済み | 範囲外の欠落情報は読み取りエラーとして「完全な録音として扱わない」通知 |
| R24-1 | 試験追加 | 締め切りと投入の競合でも、受け付けたイベントは欠落・重複・順序逆転なし |
| R25-1 | 問題なし | `call` は結果を同期で待つので、キューに積まれる Call は呼び出しスレッド数まで。待たずに積むのは利用者操作の cancel / new_session だけ |
| R25-2 | 未着手（P1） | Final の配送キューは無界（捨てない設計）。永続 spill は設計が大きく、計測（滞留量）を先に行う |

## W1 故障注入の継ぎ目（R30 の最小）

`crates/app-core/src/fault.rs`。本番では何もしない `fault::point("名前")?` を永続化の各段に置く。試験では
`arm(名前, n)`（I/O 失敗。後始末は走る）か `arm_crash(名前, n)`（panic。後始末を走らせない＝プロセス停止の代わり）、
`record(f)` で通った点を集めて全ての点を回す。スレッドごとに独立。全 FS の trait 化はしない（過剰抽象を避ける）。

## W2 R22-A 編集ジャーナル

- 変更: `edit_journal.rs`（故障点 6、Unix のディレクトリ同期失敗を失敗として返す。組は揃えてから返す）。
- 試験: `every_crash_point_keeps_the_last_good_generation`（全故障点で停止 → 最後の正常世代 2 か新世代 3 の完全な組だけが一覧に 1 件、
  primary 変更前の点は 2、再試行で 4、片付けで 0 件）、初回世代の停止、旧形式（ハッシュなし）、情報の取り違え。

## W3 R22-B DB 復元

- 変更: `db_backup.rs` に `restore-intent.json`（置き換え前に永続化、終わってから消す）と
  `finish_interrupted_restore`（起動時、DB を開く前）。`actor/app_db.rs` で呼び、揃えられなければ DB を開かず
  `unavailable` に理由（空の DB で上書きしない）。Notice: `appDbRestoreFinished` / `appDbRestoreRolledBack` / `appDbRestoreStuck`。
- 試験: 置き換えの全段（各ファイルの移動ごと）で停止 → 次の起動で「元の DB と WAL」か「復元した DB と WAL（元は退避先）」に揃い、
  記録が消え、再実行は何もしない。途中の失敗はロールバックして記録を消す。両方無いときは記録を残して失敗。

## W4/W5 R23

- 変更: `recovery.rs` の `part_is_in_journal`（統合後の再照合）、故障点 `recovery.remove_merged_part`。
- 試験: 2 つの続く退避と内容の違う重複退避。1 つ目の削除前で停止 → 再実行で二重に入らず、PCM が位置どおり、内容の違う退避は残る。

## W6/W7 R24/R25

- 試験: `concurrent_posts_racing_close_are_delivered_exactly_once_in_order`（8 投入スレッド × 20 回、handler の panic 込み）。

## W6 R24-2 占有印（実害あり・修正）

- 問題: 占有印は排他作成してから中身を書いていた。その間に止まると空の印が残り、`recording_is_active` が
  読めない印を「使用中」とするため、その録音は以後ずっと復旧の一覧に出なかった。
- 変更: 一時ファイルに書いて `fsync` してから、既にあれば失敗するハードリンクで印の名前を付ける（作りかけの印が見えない）。
  ハードリンクを作れない置き場は従来の方法。古い版が残した読めない印は 60 秒より古ければ回収する。
- 試験: `marker_creation_interrupted_never_hides_the_recording`（公開前の停止で印が残らない、古い空の印の回収）。

## 第 2 弾（P1/P2）

| ID | 対応 | 内容・根拠 |
|---|---|---|
| R25-1 | 解消済み | コマンドの列は `sync_channel(COMMAND_QUEUE_CAPACITY)` で有界（GPT 側で対応済み）。`call` は同期待ち |
| R25-2 | 計測を追加 | `EventPump::peak_pending`、`FeedStats.events_pending` / `events_pending_peak`。Final は捨てない方針のため有界化（永続 spill）は滞留の実測後に判断 |
| R26-1 | 制約を記録 | 暗号化は ASR ライブラリの `seal_file(path, &[u8])` / `unseal_file → Vec<u8>`（全量 API）。ストリーミングはネイティブ側の API 追加が前提。アプリ側は平文を封印後すぐ解放済み（ピークは DB 1 個分）。対象は設定・辞書 DB で通常は小さい |
| R26-2/3 | 変更なし | 録音は `try_feed_owned`（所有権の移譲でコピーなし）。計測なしの最適化はしない方針 |
| R27-1 | 実装 | 利用者の「開く」は読み込み・音声の検査・手元の写しを別スレッドで行い、応答は読み終えてから。新しい「開く」で古い結果は `StaleRevision`、読み込み中に今のプロジェクトが変わったら `UnsavedChanges`（未保存を捨てる許可は読み込み前の状態に対するもの）。ロックは反映時に取る。復旧・復元からの「開く」は従来どおり同期 |
| R27-2/3 | 変更なし | 録音開始は占有印→デバイス→Recorder の順序が保全上重要（指摘どおり単純に別スレッドにしない） |
| R28-1 | 実装 | ChunkList の結合可否を ID→位置の Map で判定（選択数×Chunk 数の探索をやめる）。一覧・話者 Map は memo 済み |
| R28-2 | 見送り | 仮想化は IME・選択・Undo の実機検証が前提（指摘どおり）。CI では検証できない |
| R29-4 | 実装 | Rust の全 Notice コード（67）に見出しを追加し、`crates/app-core/tests/notice_labels.rs` で網羅を検査（新しいコードに見出しが無いと失敗）。未知コードは内部コードを詳細に表示済み |
| R29-1〜3 | 見送り | 横断のエラー分類（AppError/FailureClass）は契約の変更を伴う設計作業。別途 ADR で決める |
| R30-4 | 実装 | `.github/workflows/stress.yml`（毎日・手動、Windows/Linux）。`DESKTOP_ASR_STRESS` 倍で配送競合を回し、全故障点の試験も実行 |

## 未着手・残リスク

- R25-2 の永続 spill、R26-1 のストリーミング、R28-2 の仮想化、R29-1〜3 は上表の理由で見送り。
- R27-1 の世代・編集の競合は決定的に再現する試験が無い（既存の「開く」の統合試験で回帰のみ確認）。
- 複数プロセスの同時起動（実プロセス）の試験は lock.rs の既存試験（子プロセス）に依る。marker/claim の各段の停止試験は未追加。

## 第 3 弾: CODE-01〜22（`docs/r22-r30-code-only-backlog.md`）

| Task | 結果 | 変更・試験 |
|---|---|---|
| CODE-01 | 修正 | 同一プロセスの編集ジャーナルの書き込み・削除を直列化（定期と終了時の書き込みが並ぶと primary と backup の組が両方食い違い得た）。`concurrent_writers_never_leave_both_pairs_inconsistent` |
| CODE-02 | 試験 | `scanning_is_idempotent_and_never_deletes_unreadable_records`（再走査で同じ結果、壊れた情報は理由付きで残す）。停止・ハッシュ不一致・旧形式は第 1 弾の試験 |
| CODE-03 | 試験 | `concurrent_backups_get_distinct_generations_and_prune_keeps_valid_ones`（4 スレッド×3 回、ID 重複なし・上限内・全世代が開ける・残骸なし。20 回反復で安定） |
| CODE-04 | 修正＋試験 | 退避の途中で失敗し巻き戻しにも失敗して WAL が退避先に残るとき、記録を消していた → 残して次の起動で戻す。ロールバック失敗・壊れた記録・取り残された WAL の試験 |
| CODE-05 | 既存試験で確認 | journal: write/sync/truncate/disk full の失敗と再試行（`sync_failure_keeps_audio…`, `failed_truncate…`, `disk_full…`）、末尾の退避（`unsaved_tail_can_be_persisted_as_an_emergency_part`） |
| CODE-06 | 既存試験で確認 | デバイス喪失・停止で取得済みを保持（`device_loss_keeps_what_was_captured`, `unsaved_tail_is_kept_until_it_can_be_written`）。Recorder の worker panic の注入は未追加 |
| CODE-07 | 第 1 弾で試験 | 複数退避・削除前の停止・内容の違う重複 |
| CODE-08 | 既存試験で確認 | 0 長・逆順・重複・overlap・overflow・範囲外・sidecar 無し（`rejects_malformed_zero_length…`, `rejects_gap_start_at_or_beyond…`, `missing_gap_sidecar…`） |
| CODE-09 | 第 1 弾＋既存 | 公開前の停止（`marker_creation_interrupted…`）、落ちたプロセスの占有印と取り込みの予約の回収（`dead_active_marker_is_reclaimed…`） |
| CODE-10 | 試験 | 実プロセス 4 つで同じ録音の占有印を同時に取りに行き、取れるのは 1 つ。勝者を kill した後は回収して検査できる |
| CODE-11 | 試験 | 締め切り後の投入口は拒否し、close なしの破棄でも投入済みを全て届ける。締め切りと投入の競合は第 1 弾 |
| CODE-12 | 試験 | 読み込みを試験から止める継ぎ目で、古い「開く」の結果を反映しない・読み込み中の変更を上書きしないことを決定的に再現 |
| CODE-13 | 試験 | 読み込みスレッドの panic でアクターも今のプロジェクトも無事 |
| CODE-14 | 修正＋試験 | 重複した ID を渡すと隣接判定を誤っていた → 重複を除く。空・単一・飛び飛び・消えた ID・並べ替え |
| CODE-15 | レビュー | Transcript の memo の依存（文書の版・編集中・下書き・選択・表示設定・話者・読み取り専用）に漏れなし。ハンドラは版と ref で最新を読む |
| CODE-16 | レビュー | 見出しは原因と状態を表す文言。詳細の本文はコアのメッセージ |
| CODE-17 | 既存 | 未知コードは「お知らせ」＋内部コードを詳細に表示（NoticeStack）。全コードの見出しは `notice_labels.rs` で検査 |
| CODE-18 | 修正 | ログの静的レビュー。本文・声紋・秘密値の出力なし。ハンドラの panic の文言（配送中の本文を含み得る）を先頭 120 文字に制限。録音・退避ファイルの場所は復旧に要るため残す |
| CODE-19 | 修正＋試験 | DB バックアップ作成に故障点 2 つ。作成途中で止まると平文の DB 複製（`.creating.db`）が置き場に残り続けていた → 古い予約の残りを次の作成で片付ける |
| CODE-20 | 試験 | 実プロセスの kill（CODE-10）。後始末を走らせない停止は `arm_crash`（panic） |
| CODE-21 | 実装 | stress: 倍率回の反復、失敗時にログ（試験名・故障点・期待状態を含む）を成果物として保存 |
| CODE-22 | 実装 | 通常 CI は全ての故障試験を毎回実行（`cargo test --workspace`）。長時間は stress に分離 |

未実施: CODE-06 の Recorder worker の panic 注入、CODE-17 の画面描画の試験（描画試験の基盤が無い）。

## 第 4 弾: 残りの検証（`docs/claude-remaining-recovery-verification-handoff.md`, PR #26）

- 基準 main: `c7cd7f3`（PR #25 の後）。実装コミット: `a72dad6`
- 故障注入点の台帳: `docs/fault-point-ledger.md`（CODE-19）

| ID | 実装 | 試験 | 判定 |
|---|---|---|---|
| CODE-03 | 子プロセスの試験の道具（`child_process.rs`）: 子を故障注入点で止め、親が「続けさせる」か OS に強制終了させる。`db_backup.extract_locked` / `prune_remove` の注入点を追加 | `db_backup::multiprocess_tests::{backup_vs_backup, backup_vs_restore, backup_vs_prune, restore_vs_restore, restore_vs_prune, prune_vs_prune}`。6 つの組み合わせについて、続けさせる場合と強制終了する場合の両方を試す。子がロックを持つ間、親は待つ。終わった後は DB・全世代・予約・復元の記録がそろう。`prune_waits_for_a_generation_being_extracted` | 完了。安全な失敗として次の 2 つを許す。どちらも何も壊さず理由を返す。(1) 復元の置き換えの途中で子が落ちた後の別プロセスの操作。揃うのは再起動時の揃え直しの後。(2) 先に走った整理が消した世代の抽出（「そのバックアップはありません」） |
| CODE-05 | `audio::part_is_merged`（録音ファイルと退避を読み直して照合する。書き込みはしない）。`UnsavedTail::retry` は、照合できたときだけ退避を消すように変更（以前は統合の成功だけで消していた） | `persistence_failure_matrix_never_loses_or_duplicates_pcm`: 書き込み・途中までの書き込み・fsync・切り詰めの失敗、その連続、2〜3 ブロック目での失敗。12 通り × mono/stereo。`merge_failure_keeps_the_part_and_retry_is_exact`: 5 通り。`retry_removes_the_part_only_after_rereading_the_journal` | 完了。PCM はサンプル単位で全て照合する（ハッシュより強い一致）。rename と directory sync は録音ジャーナルに無い（台帳を参照） |
| CODE-06 | — | `tests/shutdown_lifecycle.rs`: `source_panic_keeps_partial_audio_and_actor_stays_usable`（途中まで書いて panic した音源）、`stop_then_immediate_shutdown_keeps_audio_and_final`（停止スレッドの join の前に終了）、`double_stop_is_harmless`、`shutdown_while_source_read_is_waiting_does_not_hang` | 完了。対象外: 永続化の失敗と停止の同時発生（実デバイスの FS 障害は注入できない。audio の行列試験と `unsaved_tail_*` で代替）、占有印の片付けの途中での終了 |
| CODE-11 | — | 同じファイル: `shutdown_while_recording_finalizes_and_releases_marker`（Drop の経路）、`panicking_subscriber_does_not_block_final_delivery_or_shutdown`。どれも終了が 20 秒以内に終わり、Final は 1 回だけ、全サンプルが順に録音ファイルにあり、占有印が外れることを確かめる。EventPump 単体の close・post・panic は既存の pump 試験 | 完了。対象外: 終了処理の途中の journal・backup・占有印の失敗の注入（台帳を参照） |
| CODE-17 | Rust の試験が、IPC（serde の JSON）の実データ `apps/desktop/src/app/fixtures/noticeIpc.json` を固定する。画面の受け取りを `noticeQueue.ts` に切り出した。**修正**: `"constructor"` のような未知のコードが継承したプロパティを見出しにしていた（`Object.hasOwn` で判定するように変更） | `notice_ipc_fixture_matches_the_core_serialization`（Rust）→ `noticeIpc.test.tsx`（8 件）。全コードの見出し・順序・上限・重複・未知のコード・空や壊れた項目・HTML の無害化・閉じてからの再表示を、`NoticeStack` の描画で確かめる | 完了 |
| CODE-19 | 台帳。注入点は全て一意で、仕掛けは `#[cfg(test)]` だけ | — | 完了 |
| CODE-20 | 子プロセスの道具 | `killed_at_every_restore_and_backup_phase_recovers_on_restart`（8 点）、`killed_writer_process_leaves_a_complete_generation`（編集ジャーナルの全点）、`killed_processes_never_hide_or_duplicate_recordings`（占有印 4 点・退避の統合 3 点） | 完了。録音の途中の kill は無い（理由は台帳） |
| CODE-21 | stress に新しい試験を追加した。フィルタで 1 件も選ばれなければ失敗する | Stress run（下に記録） | 下を参照 |

### CI・Stress の実行結果（対象コミット `a72dad6`）

- CI（push）: https://github.com/cocomohacomo/desktop-asr-app/actions/runs/48560219570 — 成功。rust の ubuntu-latest・windows-latest と frontend の 3 ジョブ。
- Stress（workflow_dispatch、倍率 10）: https://github.com/cocomohacomo/desktop-asr-app/actions/runs/48560230555 — 成功。ubuntu-latest・windows-latest。2026-12-10 13:47〜14:00 UTC。ログに、1 件以上の試験が通った結果の行が ubuntu で 166 行、windows で 160 行ある（フィルタの選び漏れはない）。
- ローカル（Linux）: fmt、clippy（`-D warnings`）、`cargo test --workspace --all-features` は全て成功。no-network 検査、`pnpm typecheck` / `test`（19 ファイル 54 件）/ `build` も成功。


## 第5弾: 終了時の永続化失敗をフェイルクローズ化（2026-12-10）

- 基準 main: `0d367b5`
- 対象ブランチ: `fix/shutdown-failure-recovery-20261210`
- 目的: Stop / Actor Shutdown の終了経路で、一時的な永続化失敗をログだけで終わらせて最後のメモリ上の写しを破棄しない。

| ID | 変更 | 回帰試験 | 判定 |
|---|---|---|---|
| CODE-06 | Shutdown時の録音末尾は、まず録音ジャーナルへの再試行を行い、失敗時は独立した緊急ジャーナルへ退避。両方が失敗した場合は指数バックオフ（最大5秒）で、いずれかが永続化できるまで末尾を保持する | `failed_emergency_persist_keeps_tail_for_a_later_retry`。既存の `stop_then_immediate_shutdown_keeps_audio_and_final` / `source_panic_keeps_partial_audio_and_actor_stays_usable` と組み合わせて回帰を確認 | 修正・テスト追加 |
| CODE-11 | 終了時の未保存編集ジャーナルは、永続化成功までバックオフ付きで再試行。占有印はディスク上の削除成功後だけ所有リストから外し、終了時削除に失敗した場合はバックオフ付きで再試行し、全占有印を除去するまでプロジェクトロックを解放しない | `shutdown_persistence_retries_transient_failures_until_success`、`shutdown_marker_cleanup_retries_a_transient_remove_failure`、`failed_marker_removal_keeps_the_marker_and_ownership_record` | 修正・テスト追加 |

### 終了時の安全性と制約

- 末尾PCMまたは未保存編集に永続化先がない状態では、正常終了を完了させない。ストレージ障害が永続する場合、`CoreHandle::drop` は回復まで待機する。これは応答性よりデータ保全を優先するフェイルクローズ動作である。
- 占有印の削除が失敗した場合、プロジェクトロックを保持したままバックオフ付きで再試行する。所有者識別はプロセス単位なので、アクタースレッド終了だけではdead-ownerにならない。全印の削除が成功するまでロックを解放しない。
- Backup / App DB Backupの作成失敗は、既存プロジェクトや現行DBを削除・置換しないため、元データを維持したままバックアップ失敗として扱う。
- 追加した試験は、末尾退避の一時失敗→再試行と、Shutdownライフサイクルの正常なStop/Final配送を個別に検証する。実OSのディスクフル状態を使った「物理マイクのStopとファイルシステム障害の同時発生」はCIでポータブルに再現できず、実デバイス試験として残す。強制kill時のプロセスメモリ上だけに残るPCMまで保証するものではない。

この節が過去の各段階の進捗記録より後の、終了時失敗処理に関する最新状態を示す。
