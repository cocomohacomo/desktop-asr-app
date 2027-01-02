# 永続化の故障注入点の台帳（CODE-19）

- 初期基準 main: `c7cd7f3`（PR #25 の後）。CODE-03〜21の実装は `a72dad6` 以降、終了時保全の追加は `fix/shutdown-failure-recovery-20261210`（基準 main `0d367b5`）
- 故障注入の継ぎ目: `crates/app-core/src/fault.rs`。本番では `point()` は常に `Ok` を返し、
  試験用の仕掛け（`arm` / `arm_crash` / `fail_from` / `record` と子プロセスの一時停止）は全て
  `#[cfg(test)]` でだけコンパイルされる。本番のビルドで有効になる経路は無い。
- 試験の方式:
  - **I/O**: `arm` で、その点を I/O エラーにする。後始末とロールバックは走る。
  - **crash**: `arm_crash` で、その点で panic させる。その先の処理は走らないが、値の Drop は走る。OS による強制終了（Drop も走らず、OS がロックを外す）は再現しない。それは別プロセスを止める試験（`child_process.rs`）で確かめる。
  - **kill**: 子プロセスをその点で止め、親が OS に強制終了させる（`child_process.rs`。Unix は SIGKILL、Windows は TerminateProcess）。OS がロックを外し、Drop も後始末も走らない状態から再起動する。
- 点の名前は `部品.段`。全て一意で、失敗した試験の出力に名前が出る。

## 一覧

| Subsystem | Operation | 場所 | 故障注入点 | 方式 | 守ること | 試験 |
|---|---|---|---|---|---|---|
| journal（編集） | publish（backup の組） | `edit_journal::write` | `edit_journal.backup_snapshot` / `backup_meta` | I/O, kill | primary の組は変わらず、一覧は旧世代の完全な組 | `every_crash_point_keeps_the_last_good_generation`, `killed_writer_process_leaves_a_complete_generation` |
| journal（編集） | write / rename / sync | 同上 | `edit_journal.primary_snapshot` / `primary_snapshot_written` / `primary_meta` / `primary_meta_written` | I/O, kill | 旧世代か新世代の完全な組だけ。再試行で新世代になる | 同上、`crash_on_the_first_generation_is_not_taken_as_good` |
| DB backup | create（暗号化して読み戻す） | `DbBackups::create_from` | `db_backup.create_sealed` | I/O, crash, kill | 作りかけの世代は一覧に出ない。平文の複製は、所有者が死んだと確かめた後の作成で消える | `interrupted_backup_creation_is_invisible_and_swept_later`, `killed_at_every_restore_and_backup_phase_recovers_on_restart`, `backup_vs_*` |
| DB backup | publish（目録） | 同上 | `db_backup.create_meta` | I/O, crash, kill | 同上 | 同上 |
| DB backup | prune（remove） | `DbBackups::prune` | `db_backup.prune_remove` | kill | 予約中の世代と抽出中の世代は消さない。消えうるのは上限を超えた分だけ | `prune_vs_prune`, `backup_vs_prune`, `prune_waits_for_a_generation_being_extracted`, `killed_at_every_*` |
| DB restore | read / verify（抽出） | `DbBackups::extract` | `db_backup.extract_locked` | kill | 抽出は操作のロックを持ったまま行う。その間、別プロセスの整理は待つ | `prune_waits_for_a_generation_being_extracted`, `killed_at_every_*` |
| DB restore | rename（DB 一式） | `move_db` | `db_backup.move_part` | I/O, crash, kill | 旧 DB か復元した DB の一式に揃う（空の DB で上書きしない） | `restore_interrupted_at_any_step_is_settled_on_next_start`, `killed_at_every_*` |
| DB restore | rename の後 | `DbBackups::replace` | `db_backup.replace_aside_done` / `replace_done` | I/O, crash, kill | 復元の記録が残り、起動時の揃え直しで完了するか戻す | 同上, `restore_vs_restore`, `backup_vs_restore` |
| DB restore | directory sync | 同上 / `finish_interrupted_restore` | `db_backup.replace_parent_sync` / `recovery_parent_sync` | I/O, kill | 同期を確かめるまで記録を消さない | `replace_parent_sync_failure_*`, `recovery_parent_sync_failure_*`, `killed_at_every_*` |
| claim | create / publish | `lock::create_claim_atomically` | `lock.claim_staged` / `claim_before_publish` / `claim_published` | I/O, crash, kill | 公開前に止まれば予約は見えない。公開後は所有者の記録が残り、再起動でpending/claimを安全に回収 | `claim_fault_before_publish_*`, `claim_fault_after_publish_*`, `killed_claim_publication_is_recovered_after_restart` |
| claim | reclaim / remove | `lock::reclaim_stale_claim` / `release_claim` | `lock.claim_reclaim` / `claim_release` | I/O | 回収・解放に失敗したら、元の所有者の記録を残す | `stale_claim_reclaim_failure_*`, `failed_claim_release_*`; kill は `claim_guard_is_released_after_abrupt_process_exit` と DB backup の kill 試験（死んだ所有者の予約の回収） |
| marker | create / publish | `recovery::publish_marker` | `recovery.marker_staged` / `marker_before_publish` / `marker_published` / `marker_fallback_published` | I/O, crash, kill | 作りかけの印は見えない。落ちたプロセスの印は使用中とみなさず回収する | 既存の marker 試験, `killed_processes_never_hide_or_duplicate_recordings` |
| marker | reclaim / remove | `recovery::reclaim_stale_active_marker` / `remove_active_marker_owned` | `recovery.marker_reclaim` / `marker_remove` | I/O, kill | reclaim中にkillしても元markerを保持し、再起動でdead claimantを回収してからmarkerを置換・削除。remove直前killでも再検査可能 | `killed_processes_never_hide_or_duplicate_recordings` のmarker reclaim追加ケース |
| emergency | merge → verify → remove | `recovery::merge_emergency_parts` | `recovery.remove_merged_part` | crash, kill | 退避を消すのは、開き直した録音ファイルとの照合の後だけ。再起動後の統合で欠落・重複・順序の逆転が起きない | `emergency_parts_merge_in_order_survive_crash_*`, `killed_processes_never_hide_or_duplicate_recordings` |
| PCM（録音ジャーナル） | write / partial write / sync / truncate | `audio::JournalWriter::persist`（`Storage` 経由） | 記憶域の差し替え（`Scripted`。故障の種類と回数を指定） | I/O（組み合わせ・連続） | 永続化済み＋保持中＝受け取った全部。ディスクから読めるのは受け取った音声の先頭部分だけ。再試行で全部書ける | `persistence_failure_matrix_never_loses_or_duplicates_pcm` |
| PCM（退避の統合） | write / sync（統合先） | `audio::merge_part` | 同上 | I/O | 失敗しても退避は残り、途中まで入った統合は照合して飛ばす。二重に統合しない | `merge_failure_keeps_the_part_and_retry_is_exact` |
| PCM（退避の削除） | verify → remove | `UnsavedTail::retry` | — | — | 退避を消すのは、録音ファイルを読み直して照合できた後だけ（`part_is_merged`） | `retry_removes_the_part_only_after_rereading_the_journal`, `spilled_part_and_last_audio_are_merged_into_the_journal` |

## 注入点を置かない境界と理由

- **録音ジャーナルの各 I/O**: `fault::point` ではなく `audio::Storage` を差し替えて故障を起こす。`audio` crate は `app-core` に依存しないうえ、書き込み・同期・切り詰めの 1 回ごとに故障を指定できるので、こちらのほうが細かい。
- **PCM の rename / directory sync**: 録音ジャーナルは追記と切り詰めだけで書き、rename しない。`.gaps` の親ディレクトリの同期失敗は `gap_sidecar_failure_keeps_silence_and_following_audio_in_timeline` で扱う。
- **録音の途中の強制終了**: 実音源のスレッドを子プロセスの中で止める仕組みが無いため、kill の試験は無い。代わりに、強制終了の後にディスクに残る状態（ブロックの途中までの書き込み・切り詰めの失敗）を `persistence_failure_matrix_never_loses_or_duplicates_pcm` の `durable()` で読み、受け取った音声の先頭部分だけが採られることを確かめている。
- **アクターの終了処理**（`journal_on_exit` / `backup_on_exit` / 占有印の解放 → ロックの解放）: Actorの終了処理そのものにOS I/O故障点は置いていない。今回、`journal_on_exit` は永続化成功まで再試行し、PCM末尾も主ジャーナルまたは緊急ジャーナルへの永続化成功まで保持して再試行する。占有印は削除成功後にだけ所有リストから外し、終了時はプロジェクトロックを保持したまま削除成功まで再試行する。試験は `shutdown_persistence_retries_transient_failures_until_success`、`failed_emergency_persist_keeps_tail_for_a_later_retry`、`shutdown_marker_cleanup_retries_a_transient_remove_failure`、`failed_marker_removal_keeps_the_marker_and_ownership_record` と `shutdown_lifecycle.rs`。Actor全体のStopと実OSディスクフルを同時に発生させる統合試験は未実施で、実デバイス検証として残す。
