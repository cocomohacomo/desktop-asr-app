# P0-2 残作業台帳

更新日: 2026-12-21（統合残作業台帳を追記）  
基準 main SHA: `e3b60d3200937c1b4d7cd9d583dab209a8869b7b`  
直近マージ: [PR #145](https://github.com/cocomohacomo/desktop-asr-app/pull/145)

この文書は、編集ジャーナルの永続化・終了・異常終了・再起動復旧に関する P0-2 の残作業を追跡する。CIで確認済みの範囲、未実装の統合、実機でしか確認できない項目を分離し、テスト済みと推測を混同しない。

## 1. 現在地

### マージ済み・CI確認済み

| PR | 内容 | 状態 |
|---|---|---|
| #135 | ジャーナルメタデータ書き込み・sync前の障害注入 | main |
| #136 | ジャーナルwriter待機結果とdeadline処理。timeout後もwriter所有状態を保持 | main |
| #137 | writer完了までプロジェクトロックを保持 | main |
| #139 | 新しいCoreHandleでの再起動後Recovery候補検出 | main |
| #140 | 遅延writerのpublish中もプロジェクトロックを保持するテスト | main |
| #141 | OS子プロセスを強制終了し、新プロセスでstale lockを回収してジャーナルを継続するテスト | main |

PR #141 は Linux Rust、Windows Rust、Frontend の3ジョブがすべて成功した後、2026-12-20に squash merge した。merge commit は `268f82643aa64a1ad0529232d0626b4e03d37a92`。

CI証跡: [PR #141 workflow run #50626401099](https://github.com/cocomohacomo/desktop-asr-app/actions/runs/50626401099)

PR #141 のテストは各永続化fault pointで、writerプロセスが実ロックを保持した状態からkillされるケースを扱う。新しいOSプロセスがstale lockを回収し、最後の完全なgenerationを読み、次generationを書き込んでロックを解放することを確認する。

### 重要な境界

- CIのOS子プロセス試験は、実機での電源断・OSクラッシュ・ストレージ障害を保証しない。
- CoreHandleの同一プロセス内再生成テストと、journal単体のOSプロセスkillテストは存在する。
- 両者を実際のActor/CoreHandle shutdown経路から再起動Recoveryまで通すend-to-end統合テストを追加した（P0-2-01）。
- 既存のJ3/J4/J5設計・実装計画は `apr-02-j3-j4-restart-recovery-implementation-plan.md` を参照する。ここではその全体計画と重複させず、今回のP0-2終了・復旧経路の残件を管理する。

## 2. P0 残作業

### P0-2-01: CoreHandle shutdownからOSプロセス再起動までの統合テスト

状態: 実装済み（Linux で確認。Windows は CI で確認する）

根拠テスト: `actor::restart_recovery_tests::shutdown_kill_restart_recovers_the_durable_edit_journal`

- 子プロセスで CoreHandle を起動し、SaveAs でプロジェクトロックを取り、編集（gen-1）を定期ジャーナルに書かせる。
- 2回目の定期書き込みを fault point `edit_journal.backup_snapshot` で止め（記録の直列を持ったまま）、その後にも編集（gen-3）してから `CoreHandle::shutdown` を呼ぶ。終了の期限は試験だけ縮める（比は本番と同じ）。
- kill 経路: shutdown が期限で戻った後もロックが残り、primary は gen-1 のまま。OS が子を強制終了した後も stale lock が残り、新しいプロセスが候補を検出して pid・project_id・vdoc_path・base revision・snapshot の中身とハッシュの組を照合し、OpenProject でロックを取り戻し（読み取り専用にならない）、ApplyRecovery → Save → 記録の片付け → 開き直して内容一致 → 終了でロック解放まで通す。
- release 経路: 期限の後に止めた書き手を続けさせると、終了処理が期限切れの書き手より後の変更（gen-3）を書き、それからロックを外す。再起動後は gen-3 が戻る。
- 待ち合わせは到達の印・イベント・ファイル状態で行い、固定時間の sleep に依存しない。

この試験で見つけて直した不具合:
- 期限切れの書き手が残ると `journal_on_exit` が早期 return し、その後の編集が記録されず、ロックもプロセス終了まで外れなかった。
- 編集ジャーナルの復旧が文書と話者しか戻さず、記録したメタ情報・題名・変更履歴を落としていた。復旧後も未保存にならず、閉じる確認や次の記録の対象から外れていた。

実装・検証内容:
- CoreHandle/Actorの通常shutdownを起点にする。
- edit journal writerを意図的にブロックし、共有shutdown deadlineを超過させる。
- writer未完了の間、プロジェクトロックとjournal ownershipが維持されることを確認する。
- 子プロセスを外部からkillし、Dropや正常shutdownが走らない経路を通す。
- 新しいOSプロセスから同じapp-data/projectを開き、stale lock回収とRecovery候補検出を行う。
- Recovery候補のowner/session/generation/journal identity、cursor、generation、snapshot bytesが期待値と一致することを確認する。

完了条件:
- Linux/Windowsで同じ契約を検証する。
- lockがwriter未完了中に解放されない。
- プロセスkill後にのみstale lockが回収される。
- 新プロセスのRecovery結果が最後の完全な永続化状態と一致する。
- テストがsleep依存や時間競合に依存せず、同期barrier/channelで決定的に制御される。

### P0-2-02: shutdown deadlineとcleanupの競合・境界条件

状態: 実装済み（Linux で確認。Windows は CI で確認する）

実装・確認内容:
- 世代の順序保証: 記録の書き込みはプロセス内で作った順の番号（ticket）を持ち、公開済み・片付け済みの番号より古い書き込みは何も変えない。期限切れで手放した古い書き手が、終了時に書いた新しい世代を古い世代へ戻したり、片付けた記録を生き返らせたりしない（`edit_journal::crash_tests::late_older_writer_cannot_replace_a_newer_generation`、`late_writer_cannot_resurrect_a_removed_journal`）。
- 終了時は期限切れの書き手が残っていても最新の世代を書く（書き手の完了を直列で待つ）。最新を書き終えるか要らない記録を片付け終えた時点で書き手はもう記録を変えられないため、待ちを解消してロックを外す。書く必要が無いまま書き手だけが残るときはロックを保持する（`actor::restart_recovery_tests` の release 経路）。
- writer panic を期限切れと区別し、書けなかったものとして扱う（終了時に書き直す）（`actor::edit_journal::shutdown_persistence_tests::panicked_writer_is_a_failed_write_not_a_pending_one`）。
- detach 後も writing/path/key 状態を保持する（`timed_out_writer_is_detached_without_clearing_recovery_ownership`）。
- 終了時のロック保持の判定を `ShutdownLockHold` に一本化した。編集ジャーナルの書き手・保存スレッド・録音の停止のいずれかが期限までに終わらない、または録音の占有印が残る間は、プロジェクトロックを外さない（`actor::shutdown_cleanup_tests::any_unfinished_shutdown_work_keeps_the_project_lock`）。以前は録音の停止や保存が期限切れでもロックを外しており、別の実行が開いた後で .vdoc や録音ファイルが変わりうるか、動いている録音の占有印を見て復旧を見送る余地があった。
- 保存の書き込みが期限までに終わらないときは、保存中の変更も終了時に記録する。以前は保存中を理由に記録を省き、保存が永続化されないまま終わると変更が失われた（`actor::restart_recovery_tests` の save-hang 経路: fault point `project.save_write` で保存を止め、終了 → kill → 再起動で戻して保存するまで通す）。
- cleanup_active_markers は全ての占有印を外し終えるまで再試行し、ロックの解放はその後に限る（同じ終了スレッドで順に実行。一時的な削除失敗は `shutdown_marker_cleanup_retries_a_transient_remove_failure`）。
- 録音末尾の永続化（primary か緊急退避が成功するまで再試行）と終了時の記録は同じ終了スレッドで順に実行し、末尾を反映した後に記録を書く。定期の書き手とは対象ファイルが別で、記録同士はプロセス内で直列。
- 記録の snapshot/meta の書き込み・sync・rename の各 fault point では、直前の正常な世代が残る（既存の `every_crash_point_keeps_the_last_good_generation`、`killed_writer_process_leaves_a_complete_generation`）。ディレクトリ同期を確かめられないときは失敗として扱い、書けたことにしない。

完了条件:
- timeoutを「永続化完了」と誤認しない。
- writerまたはmarker cleanupが未完了の間、ロック所有権が維持される。
- 再起動後に完全な世代のみが採用され、不完全世代は fail-closed となる。

### P0-2-03: CoreHandle Recovery候補からユーザー操作までの統合

状態: コマンド経路・UI接続は実装済み。確認ダイアログと再実行保護をPR #143で追加中。異常系網羅は継続

確認済み（`crates/app-core/tests/asr_restart_recovery.rs`）:
- 境界保存（Active→Interrupted）・replay・最終スナップショットの検証後にのみ完了を通知し、journal と owner sidecar を残す（`actor_recovers_active_journal_only_after_boundary_and_final_snapshots_are_verified`）。
- 未保存の変更があれば拒否（`actor_rejects_recovery_when_project_has_uncommitted_changes`）。
- 対応の無い正規化イベントで止まり、cursor を進めない（`actor_stops_on_unmatched_normalization_and_retains_the_source_journal`）。
- 候補を調べた後の journal の破損・切り詰め（TOCTOU）と owner sidecar の不一致で完了せず、cursor を進めず、journal と sidecar を残す（`actor_fails_closed_when_the_journal_changes_after_the_candidate_scan`、`actor_fails_closed_when_the_owner_sidecar_no_longer_matches`）。

追加対応（PR #143、CI実行中）:\n- `AsrJobsBar` の直接実行を確認ダイアログ経由に変更。ユーザーが明示確認するまで `RecoverAsrJournal` を送らない。\n- `actor_recovery_retry_after_durable_completion_is_idempotently_rejected` を追加。完了後の同一要求が拒否され、durable cursorが進まず、source journal/owner sidecarが保持されることを検証。\n\n残り: duplicate sequence・cursor gap/ahead・epoch mismatch のコマンド経路試験を拡張し、失敗ケースのmatrixを確定する。

実装・検証内容:
- 起動時のread-only Recovery candidate scan。
- 候補選択後の再open/revalidationとTOCTOU防止。
- ActiveからInterruptedへのdurable boundary save。
- append-only replayとcursor連続性検査。
- 最終snapshot save/reopen verification。
- 失敗時にjournal/owner sidecarを削除せず、再試行可能な状態を維持する。

完了条件:
- candidate scan、boundary save、replay、final saveがActor/CoreHandleの実際のcommand経路で連結される。
- duplicate、cursor gap/ahead、epoch mismatch、journal changed/corrupt、owner mismatchをfail-closedで処理する。
- durable saveの確認前にRecovery完了を通知しない。
- UI triggerはCursor UI workstreamと契約を合わせ、UI未統合を完了扱いにしない。

### P0-2-04: 異常終了後のファイル・メタデータ整合性

状態: 部分確認済み。PR #143で完了後再要求の冪等性をCI確認済み。journal/snapshot/sidecar/temp/marker/lockの横断kill matrixは未完了

検証対象:
- journal generationとsnapshot generation/cursorの整合性。
- owner sidecarとproject lockの残存・回収。
- atomic replace前後、file sync、directory sync、reopen verificationの各障害点。
- temp file、backup、markerの残存状態。
- stale lockのowner process identity再利用・PID再利用・別projectの誤回収防止。
- recoveryを繰り返しても重複適用・データ消失・source journal削除が発生しないこと。

完了条件:
- 各障害点の前後で許容されるディスク状態を明文化し、テストで照合する。
- cleanupはdurableな最終状態確認後に限る。
- recovery再実行が冪等である。

## 3. P1 残作業

### P1-01: 複数project・複数writerの競合

- 別projectのlock/journal操作が互いに干渉しない。
- 同一projectへの二重writerは一方のみが所有し、他方は安全に待機または拒否される。
- stale lock回収が別project・別プロセスの有効lockを奪わない。
- 長時間writerとshutdown/recoveryの競合をstress testする。

### P1-02: リソース・性能・長時間安定性

- 大量journal event、長時間録音、長い編集履歴でのメモリ上限。
- journal scan/recoveryの時間計測と上限。
- 同期書き込み、fsync、atomic replaceのレイテンシ。
- repeated recovery、writer timeout、cleanup retryによるthread/handle/file descriptorのリーク。
- 大容量ファイル・低速ストレージ・空き容量不足時の挙動。

### P1-03: エラー分類・運用診断

- lock busy、stale lock、permission denied、disk full、corrupt journal、changed journal、writer panicを型付きエラーとして区別する。
- Recovery候補が出ない/未解決になる理由をユーザーに安全に説明できる診断情報へ接続する。
- 機密情報や本文をログへ出さない。
- retry可能/不可の分類をUI/Actor契約に反映する。

## 4. 実機検証（CIの代替ではない）

状態: 未完了

Windows実機を中心に、以下をRelease成果物で実施する。各結果は試験したcommit SHA、成果物SHA-256、OS/ファイルシステム、手順、ログとセットで記録する。

- 録音中・編集writer中のアプリ強制終了と再起動。
- shutdown中にwriterが遅延する条件での終了・再起動。
- OS再起動、サインアウト、プロセスkill後のRecovery候補表示。
- Recovery適用、キャンセル、再起動後の再試行。
- ディスク空き容量不足・書き込み権限喪失・外付け/ネットワーク相当の低速ストレージ。
- 長時間録音・大量編集後の復旧と本文/音声/カーソルの整合性。
- 連続した異常終了・再起動での重複・欠落・ロック残留の確認。

実機試験の判定は `docs/acceptance-ledger.md` に試験SHAと証跡を記録する。CI greenを実機PASSに読み替えない。

## 5. 次の実装順序

1. ~~**P0-2-01** CoreHandle shutdownからOS process kill/restart Recoveryまでの統合テスト。~~ 実装済み。
2. ~~**P0-2-02** shared deadline、writer timeout、marker cleanup、project lockの境界条件を追加。~~ 実装済み。
3. **P0-2-03** Actor/CoreHandleのRecovery command orchestrationを実装し、boundary save/replay/final saveを統合。
4. **P0-2-03追加検証** duplicate sequence・cursor gap/ahead・epoch mismatchをRecovery command経路でfail-closed確認する。\n5. **P0-2-04** journal/snapshot/sidecar/temp/markerの横断kill matrixとatomic replace/file sync/directory sync/reopen fault matrixを完成。
5. P0全項目をLinux/Windows CIで通過させる。
6. P1の競合・性能・診断を実装。
7. Release成果物で実機検証し、acceptance ledgerを更新する。

各ステップは、実装前に対象APIと既存テストを読み、変更範囲を限定する。CI投入前に少なくとも以下を実施する。

- 変更差分全体のレビュー（設計/所有権/並行性/エラー処理）。
- `cargo fmt --all --check`
- `cargo clippy --workspace --all-targets --all-features --locked`
- `cargo test --workspace --all-features --locked`
- `bash tools/check-no-network.sh`（Unix）
- `pnpm typecheck`、`pnpm test`、`pnpm build`（UI/Frontend変更時）
- Linux・Windows・FrontendのGitHub Actions全ジョブを、対象head SHAで確認する。

## 6. 既知のCI失敗パターン

PR #141の初回CIでは、Linux/Windows双方の `cargo fmt --all --check` がRustテスト内の折り返し差分で失敗した。原因はコードロジックではなくrustfmt未適用。修正コミット `d4668ed0ab05f95fd331cbcb1b4f204b804203c6` で整形し、同SHAのLinux Rust、Windows Rust、Frontendがすべて成功した。

再発防止:
- Rustテスト追加後も必ず `cargo fmt --all` を実行する。
- format diffをレビューしてからCIへ投入する。
- CI失敗時は最初に失敗stepとログを確認し、後続stepが未実行なら未検証と明記する。
- 過去SHAの成功を現在SHAの成功として扱わない。

## 7. 完了判定

P0-2は次のすべてを満たすまで完了扱いにしない。

- P0-2-01〜04が実装され、Linux/WindowsでCI green。
- CoreHandle shutdown/restart recoveryの統合テストが存在する。
- durable boundary/final save前に成功通知しない。
- writer/cleanup未完了中にproject lockを解放しない。
- recoveryの再実行で重複・欠落・source journal喪失がない。
- Release成果物で実機検証を実施し、acceptance ledgerに証跡を残す。

本台帳は実装の進捗に合わせて更新し、完了した項目は根拠となるPR/commit/test名を付けて状態を変更する。


## 8. 2026-12-21 更新（PR #143 merge・次ステップ）

- PR #143 は squash merge 済み。merge commit: `2dc33c208ee292bbf3bd3c96b4b1a86728e40126`。
- CI run [50679713997](https://github.com/cocomohacomo/desktop-asr-app/actions/runs/50679713997): Frontend、Linux Rust、Windows Rust が全て成功。Docs run [50679714008](https://github.com/cocomohacomo/desktop-asr-app/actions/runs/50679714008) も成功。
- save workerがdurable write完了前にprojectをclean扱いにし、shutdown側のdirty project探索から外れる競合を修正。
- durable cursorがjournal末尾以上の場合、Recovery commandを `StaleRevision` で拒否し、完了済みjournalの再適用を防止。
- 次ステップとして `actor_rejects_duplicate_sequence_after_candidate_scan` を追加。候補scan後に同一sequence recordを追加し、command拒否・cursor不変・source journal/owner sidecar保持を検証する。
- 現在の実装ブランチ: `gpt/p0-2-recovery-validation-matrix-2026-12-21`。この追加テストはCI未確認。
- 続けてcursor gap/ahead、content epoch mismatchのcommand経路テストを追加し、その後P0-2-04横断kill matrixへ進む。
- 実機受入は別途未完了。CI greenを実機PASSに読み替えない。


## 9. 2026-12-21 更新（PR #144 merge・P0-2-03次スライス）

- PR #144 squash merge 済み。merge commit: `533ac840b97e02074157b55e872f0e8aa3a6e73d`。
- merge対象head `cd83c7797483e59efab9445f9718bbb2ee338265` のCIは Frontend、Rust Linux、Rust Windows、Docs が全て成功。
- Recovery command経路で候補scan後にjournal recordを複製するテストをmainへ統合。duplicate sequenceは拒否され、durable cursor不変、journal/owner sidecar保持を検証。
- 次ブランチ: `gpt/p0-2-recovery-cursor-epoch-matrix-2026-12-21`。
- 実装開始: binding作成後にsemantic content epochが変化したケースをRecovery commandで拒否し、cursor不変・journal/owner sidecar保持を確認する回帰テストを追加。コミット `c5c42d7a2838664a90d3cbd2c54c00748231ec00`。CI未実行/未確認。
- 追加実装: journal末尾を超えるdurable cursorを持つプロジェクトをRecovery commandで拒否し、cursor値を変更せずjournal/owner sidecarを保持する回帰テストを追加。コミット `8f0185e7b141938c41406e439682d58ca4e3bb45`。CI未実行/未確認。
- 追加実装: 先頭レコードを欠落させ sequence 2 から始まるjournalを構成し、Recovery commandが拒否されdurable cursor不変・journal/owner sidecar保持となる回帰テストを追加。コミット `6db48ebf2d2333f504927d6ef36e828d1fb8a7dc`。CI未実行/未確認。
- P0-2-03残り: cursor gap/aheadのcommand経路試験、epoch mismatch試験のCI確認。既存のduplicate/TOCTOU/owner mismatch/dirty rejection/retry testsとの組み合わせをレビューする。
- 次のP0-2-04: journal/snapshot/owner sidecar/temp/backup/marker/project lockの横断kill/fault matrix。atomic replace、file sync、directory sync、reopen verification、residue cleanupを障害点ごとに検証する。
- P1: multi-project/multi-writer contention、長時間・大容量journalのメモリ/性能、resource leak、typed error/diagnostics。
- Windows Release実機受入は未実施。CI成功とは別ゲートとしてacceptance ledgerへ証跡を残す。

- CI failure root cause/fix: cursor-ahead fixture called `advance_applied_event_cursor(2)` from an absent cursor, violating the API's contiguous advancement invariant before the Recovery command ran. Updated fixture to advance 1 then 2, preserving the intended ahead-of-journal state. Commit `b649a4868b80847882faa7a30cb7ae145d297a87`; awaiting CI.

## 10. 2026-12-21 更新（PR #145 merge・P0-2-04着手）

- PR #145 squash merge 済み。merge commit: `637357ba4f7b03e3753096be98cf139667da3ab4`。対象head `aea70deb1b43ab7431117ac775d1a9a710ac5236` のCIはRust Linux、Rust Windows、Frontend、Docsが全て成功。
- P0-2-03のcommand経路異常系として、cursor gap、cursor ahead、content epoch mismatchを追加。各ケースでRecovery拒否、durable cursor不変、journal/owner sidecar保持を検証。
- P0-2-04の次スライスを開始。編集journalのI/O fault matrixに、失敗後の同一ディレクトリ内 `.tmp` 残留がないことを追加検証する（`assert_no_staged_temps`）。既存の旧世代保持・再試行・cleanup確認と同じ各fault pointで実行する。
- 実装コミット: `89ea3edd5ad16b6f048455aff2ab9a6531317085`。CI未実行。
- 既知レビューリスク: backup snapshotとbackup metadataは別々にatomic replaceされる。途中失敗時にbackup pairが不一致となり得るが、primaryは変更前の完全な組として残る。現状テストはRecovery scanがprimaryを選ぶことを確認するが、backup pairの独立した保持保証は未確立。次にbackup pair publishを世代単位で検証し、必要ならmanifest/commit marker方式を設計する。
- P0-2-04残り: owner sidecar・project lock・marker・temp/backupを含む横断kill matrix、atomic replace/file sync/directory sync/reopen fault matrix、kill後のtemp residue cleanup方針。
- 実機Windows Release受入は未実施。CI成功とは別ゲート。


### PR #146 CI failure follow-up

- CI failed on both Rust Linux and Rust Windows at Clippy, not in runtime tests.
- Root cause: the new temp-residue assertion compared a filename suffix with case-sensitive `str::ends_with(".tmp")`. Clippy lint `case_sensitive_file_extension_comparisons` is denied by workspace CI (`RUSTFLAGS=-D warnings`).
- Fix: inspect the path extension and use `OsStr::eq_ignore_ascii_case("tmp")`, following Clippy's platform-safe recommendation. This also matches Windows filesystem extension semantics.
- Fix commit: `552aa9167cc2984a31bca109102c78cba9e1de4b`. Re-run Linux/Windows Rust, Frontend, and Docs against this exact head.
- Prevention: after adding filesystem-path assertions, prefer `Path::extension()` with case-insensitive comparison over string suffix checks. Run the full Clippy command before CI.


### PR #146 Windows restart-recovery failure follow-up

- Second CI run exposed a separate Windows integration failure in `actor::restart_recovery_tests::shutdown_kill_restart_recovers_the_durable_edit_journal` (167 passed, 1 failed). The failing assertion was startup RecoveryView.project_path: expected the original `.vdoc`, observed `None`, in the save-hang/forced-restart path.
- The journal snapshot itself was readable, but the recovery metadata lacked the original project binding. This would downgrade a recoverable existing-project edit journal to an unbound draft, so the assertion is retained; it is not weakened.
- Root-cause hardening: at shutdown, if the Core-derived journal metadata has no `vdoc_path`, populate it from the actor's still-owned project lock path. The held lock is the authoritative project identity while an in-flight save has not yet completed. Existing non-empty Core path remains preferred.
- Fix commit: `b2e477810d7c42f37b1cac8c00a54bcbdbb4ec7f`. CI pending.
- Follow-up review: confirm that the lock path is retained for all Save/SaveAs shutdown states and add an explicit test for metadata fallback if the integration test does not cover the state deterministically.


## 11. 2026-12-21 更新（PR #146 merge・P0-2-04 atomic replace crash matrix）

- PR #146 squash merge 済み。merge commit: `cfc19b733d47c06578136c0908b3d4cc8036bfa0`。PR head `8844210d96b90aa7018e50ea9fc09937c94d4643` のRust Linux、Rust Windows、Frontend、Docsはすべて成功。
- Windows save-hang/restartで欠落していたRecovery metadataの `vdoc_path` は、Core metadataが空の場合にActorが保持するproject lock pathから補完する。修正コミット `b2e477810d7c42f37b1cac8c00a54bcbdbb4ec7f`。この修正を含むPR headの全CI成功を確認。
- 次スライス: `copy_atomic` のatomic rename直後、親ディレクトリsync前に `edit_journal.backup_snapshot_atomic_replace` と `edit_journal.backup_meta_atomic_replace` の個別fault pointを追加。既存の `every_crash_point_keeps_the_last_good_generation` と `killed_writer_process_leaves_a_complete_generation` が自動的にこの境界を走査し、旧primary世代の保持・再試行・stale lock回収を検証する。
- 実装コミット: `a3540784f901ea84d40911d5267f12c19fc52bca`。primaryが未変更であることの明示assert追加コミット: `613bf7e8528254d1f209d072b2bcc576dc5e5b47`。snapshot/metaの置換境界を個別に識別する修正コミット: `af4ea5c28d85c23da245d8b72b377b3dfc5589ef`。CI未確認。
- 対象ブランチ: `gpt/p0-2-04-atomic-replace-crash-matrix-2026-12-21`。
- 次のレビュー観点: backup snapshot/metaの置換境界が別fault pointとしてそれぞれkill試験されること、kill後にprimaryが完全な組としてscanされること、temp residueとbackup pairの許容状態が明文化されていること。
- P0-2-04残り: file sync/directory sync/reopen faultの独立した境界、backup pairの世代単位publish保証、temp/backup/marker/owner sidecar/project lockの横断kill matrixと安全な残骸cleanup方針。
- Windows Release実機受入は未実施。CI成功とは別ゲート。


## 12. 2026-12-21 更新（PR #147 merge・P0-2-04 sync fault matrix）

- PR #147 squash merge 済み。merge commit: `7f80ee401c3ad37ddae50e9637e2f7839e9c5e41`。head `3c303f09926e4456235efbb94de536164dea7b8e` でDocs、Frontend、Rust Linux、Rust Windowsがすべて成功。
- backup snapshot/metadataのatomic replace直後（親directory sync前）の障害点を分離し、primaryの最後の完全世代が維持されることをテスト。
- 次スライスではfile sync完了後とdirectory sync完了後の障害点を個別追加。対象: backup snapshot、backup metadata、primary metadata。既存 `every_crash_point_keeps_the_last_good_generation` とOS子プロセスkill matrixが `fault::record` から自動収集する。
- 実装コミット: `d89b8650de71a3044a9e179e53a531c5a0a6ad99`。追加レビューでWindowsのopen handle中にtemp削除を試みる順序を検出し、backupとprimary metadataの両方でfile sync後にhandleを閉じてからfault pointへ進むよう修正（`767d4b149bf2cae238d869f45364b8d898019e02`、`d1ce7fef3eb63e96b21b65e2362c75d3d9207444`）。primary metadata file-sync直後はbackup世代2を必須とし、directory-sync完了後は新世代を許容する期待値を整理（`1866149da00fc8e2a9f486847829d1dcef3c971d`、`f045e33de9b8a24f0663eb5724cd3f7b2fdf65b1`）。CI未確認。
- 対象ブランチ: `gpt/p0-2-04-sync-reopen-fault-matrix-2026-12-21`。
- 残り: reopen verificationの独立障害点、owner sidecar/marker/project lockとの横断kill matrix、許容残骸の検査。Windows実機Release受入は別ゲート。


## 13. 2026-12-21 更新（PR #148 merge・reopen verification）

- PR #148 squash merge 済み。merge commit: `9362c65401833c89f9605bc41f480202568fba4b`。Docs、Frontend、Rust Linux、Rust WindowsのCIがすべて成功。
- P0-2-04の次スライスとして、primary metadataのdirectory sync後に `inspect(path)` でsnapshotを再openし、metadata/schema/version・snapshot SHA-256・VDoc読込を再検証する処理を追加。書き込んだseq/project_idとの一致も確認する。
- reopen verification完了直後のfault point `edit_journal.primary_reopen_verification` を追加。既存crash matrixで障害後も完全公開済みgeneration 3が読めること、再試行・cleanupが可能なことを検証する。
- 対象ブランチ: `gpt/p0-2-04-reopen-verification-fault-matrix-2026-12-21`。この変更は実装開始時点であり、fmt/clippy/test/CIは未実行。未検証のため完了扱いにしない。
- 次の残件: owner sidecar・marker・project lockを含む横断kill matrix、backup pairの世代整合性とcleanup、recovery再実行のプロセスkill試験。Windows Release実機受入は別ゲート。


### PR #149 CI failure root-cause follow-up

- Rust Linux / Windows の両方が `cargo fmt --all --check` で失敗。テスト追加行の `assert_eq!` がrustfmt形式に整形されていなかった。FrontendとDocsは成功。
- 根本原因レビューで追加の順序バグも検出: primary directory sync後のreopen verificationをwrite transaction closure内に置いたため、検証エラー時に `published.raise(ticket)` が実行されない。既にgeneration Nが公開済みなのに、期限切れの古いwriterがticket floorを通過して上書きできる危険があった。
- 修正: primary metadataのatomic replaceが成功した直後、後続のdirectory sync/readbackより前にticket floorを進める。replace後のどの段階が失敗しても、既に可視化した新世代を古いwriterが上書きできない。
- 回帰テスト `post_publication_failure_keeps_the_published_ticket_floor` を追加。metadata replace直後・directory sync直後・reopen verification直後の各fault後に、新世代が復旧でき、事前生成済みの古いwriterがprimary/backupを変更できないことを確認する。
- rustfmt形式へ整形し、同じformat failureを防止。修正commit後にLinux/Windows Rust、Frontend、Docsを同一headで再検証する。

- 追加レビューで、floor更新がdirectory sync後ではreplace後faultに対して遅いことを確認。更新位置をatomic metadata replace直後へ前倒しし、post-replaceの全fault windowを回帰テストに含めた。


## 14. 2026-12-21 更新（PR #149 merge・claim process-kill matrix）

- PR #149 squash merge 済み。merge commit: `bc2997e7e21fc36f997dce8f91635797fb33e785`。対象head `e0c22af0b5489da6359bf53828756c6c6063f9ba` のRust Linux、Rust Windows、Frontend、Docsはすべて成功。
- PR #149ではjournal metadataのatomic replace直後にticket floorを進め、directory sync/reopen検証のいずれが失敗しても古いwriterが新世代を上書きできないよう修正。post-publicationの3障害点を回帰テスト化。
- 次ステップをP0-2-04のclaim process-kill matrixとし、`lock.claim_staged` / `lock.claim_before_publish` / `lock.claim_published` の各境界で子プロセスをOS強制終了するテストを追加。
- 再起動プロセスでOS guardを取得し、pending residueの除去、公開済みclaimのdead-owner検証と回収、新ownerによる再取得・解放、stable guard inodeの維持まで確認する。
- 対象ブランチ: `gpt/p0-2-04-claim-process-kill-matrix-2026-12-21`。CIはPR作成後に実行。実機Windows Release受入は別ゲート。
- 次の残件: recovery markerのpublish/reclaim/remove kill matrix、edit journal backup pairの世代整合性、journal/owner sidecar/marker/project lockを跨ぐcombined kill scenario、temp/backup residue cleanupの方針と試験。


## 15. 2026-12-21 更新（PR #150 merge・Recovery marker reclaim kill matrix）

- PR #150 squash merge 済み。merge commit: `8a6c4bd8971fe9ad0611cfc9cc5be00eff8663b2`。修正後head `d5bd77af6aa55b8fe04e4b39dd9dd53f49a364d6` のRust Linux、Rust Windows、Frontend、Docsはすべて成功。
- claim publishのOS process kill matrixを追加。staged / pre-publish / post-publishの各境界でkillし、新プロセスによるpending回収・dead-owner claim reclaim・stable guard保持を確認。
- 次スライスとしてRecovery marker reclaim中のOS killを追加。`recovery.marker_reclaim` でtakeover claim取得後・marker unlink前に子プロセスをkillし、marker本体が変わらないこと、再起動側がdead claimantを回収してmarkerを安全に置換できること、pending cleanupとstable guard保持を確認する。
- この追加は実装中。CI未確認。実機Windows Release受入は別ゲート。
- 次の残件: backup snapshot/metaの世代単位整合性、journal/owner sidecar/marker/project lockを跨ぐcombined kill scenario、temp/backup/marker residue cleanup方針と試験。Recovery再実行のプロセスkill matrixも継続。


## 16. 2026-12-21 更新（PR #151 merge・backup pair kill contract）

- PR #151 squash merge 済み。merge commit: `e3b60d3200937c1b4d7cd9d583dab209a8869b7b`。Rust Linux、Rust Windows、Frontend、Docsはすべて成功。
- Recovery marker reclaim中のOS killを追加。takeover claim取得後・marker unlink前のkillで元markerを保持し、再起動プロセスがdead claimantを回収してmarkerを置換できることを確認。
- 次スライスとして、編集journal writerのOS kill matrixを強化。各kill境界でprimaryとbackupを独立にinspectし、少なくとも片方にsnapshot/metaが同じ世代の完全なpairとして残ることを明示的に検証する。片側だけが置換されたbackupは不完全pairとして採用しない。
- 実装ブランチ: `gpt/p0-2-04-backup-pair-kill-contract-2026-12-21`。CI投入後にLinux/Windowsを確認する。
- 残課題:
  1. journal/owner sidecar/active marker/project lockを同一シナリオで跨ぐcombined OS-kill matrix。
  2. backup snapshot/metaの2ファイルpairを世代単位でpublishする方式の検討。現状は2ファイルの途中状態を許容し、primaryまたはbackupの少なくとも一方の完全pairを保持する設計契約をテストする。
  3. killで残るtemp/backup/marker/sidecar residueの分類、所有者確認、durable状態確認後の安全なcleanup。
  4. Recovery適用・保存・source journal cleanupの各段でOS killし、再起動後の再実行が冪等であること。
  5. Windows Release実機で録音/保存/writer強制終了、OS再起動、disk full/permission/slow storageを検証し、`docs/acceptance-ledger.md` に証跡を記録する。
- P0-2は上記の横断試験と実機受入が終わるまで完了扱いにしない。

## 17. 2026-12-21 更新（PR #152 merge・combined kill matrix）

- PR #152 squash merge 済み。merge commit: `46bfa3f099f39c0efadaadcdd49a75007bb0b4eb`。対象head `a446b6b2b731f0ef6296b36fe4f4ae4f30ed89cc` のRust Linux、Rust Windows、Frontend CIはすべて成功。
- edit journal writerの全永続化kill境界でprimary/backupを独立inspectし、少なくとも片方に完全なsnapshot/meta pairが残ることを検証。
- 次スライスとして、journal writer・active recording marker・project lockを同一子プロセスで保持した状態からOS killし、marker bytesの不変、stale lock/markerの再起動回収、journal generationの再試行、lock/marker cleanupを一連で検証するテストを追加。
- 実装ブランチ: `gpt/p0-2-04-combined-kill-matrix-2026-12-21`。CI投入前レビュー中。
- 残課題:
  1. combined matrixへRecovery apply/save/source journal cleanupのkill境界を追加し、再実行の冪等性とsource保持を確認。
  2. temp/backup/marker/sidecar residueを分類し、owner・durability確認後だけcleanupする方針とテスト。
  3. backup snapshot/meta pairを世代単位でpublishする方式の設計判断。現状保証はprimaryまたはbackupの少なくとも片方に完全pairがあること。
  4. multi-project/multi-writer contention、長時間journalのメモリ/性能、resource leak、typed error/diagnostics（P1）。
  5. Windows Release実機受入。録音/保存/writer強制終了、OS再起動、Recovery apply/cancel/retry、disk full/permission/slow storage、長時間録音と音声・本文・cursor整合性を `docs/acceptance-ledger.md` に証跡付きで記録する。
- P0-2は上記のRecovery cleanup kill matrixとWindows Release実機受入が完了するまで完了扱いにしない。


## 18. 2026-12-21 更新（P0-2-04 Recovery apply/save cleanup）

- PR #153は2026-12-21にsquash merge済み（merge commit: `58282a9b1564d7218dfd0bf03fe6bbd28748dd44`）。修正後CIはRust Linux/Windows、Frontend、Docsすべて成功。
- 次スライスとして、edit Recovery適用後も保存成功まではsource journalのsnapshot/metaを削除しない回帰テスト applying_edit_recovery_preserves_source_until_save_cleanup を追加。apply後にsource pairを再scanし、完全な世代として再利用可能であることを確認する。
- 実装ブランチ: `gpt/p0-2-04-recovery-apply-kill-matrix-2026-12-21`。ロック取得APIの戻り値誤認を修正し、コミット `146f68ac3ba670563a9222bba44cd191060317dd` でRust Linux/Windows、Frontend、DocsのCIすべて成功。
- 次に追加する項目: apply直後のOS kill/restartで同じsourceを再適用できること、save durable completion前後のkill境界、save成功後のsource journal/backup/meta cleanupの冪等性と部分cleanup retry。
- P0-2残り: recovery apply/save/source cleanupのOS-kill matrix、temp/backup/marker/sidecar residueのowner・durability検証付きcleanup、backup pair publish設計判断、Windows Release実機受入。
- CI成功と実機受入を混同せず、実機証跡が揃うまでP0-2は完了扱いにしない。


## 19. 2026-12-21 更新（PR #153 merge・#154 CI確認）

- PR #153 squash merge済み。merge commit `58282a9b1564d7218dfd0bf03fe6bbd28748dd44`。
- PR #153 修正head `e53b2f08831927e5ed7950b04b0071a6fb77af14` の CI: Rust Windows/Linux、Frontend、Docs 全成功。
- PR #154 修正head `146f68ac3ba670563a9222bba44cd191060317dd` の CI: Rust Windows/Linux、Frontend、Docs 全成功。
- PR #154はPR #153 squash mergeにより元ブランチがdivergedとなったため、main上の新しいブランチへRecovery applyテストと台帳を移植し、重複したcombined kill matrixを含めない差分に再構成する。
- Recovery apply回帰テストはsource snapshot/metaを保存成功まで保持することを確認する。apply直後OS kill/restart、save durable completion境界、cleanup冪等性・部分cleanup retryは未実装。
- CI成功は実機受入を意味しない。Windows Release実機受入が完了するまでP0-2は未完了。



## 20. 2026-12-21 更新（統合残作業・次実装ゲート）

更新基準: PR #155 の head `e4060d531d601276d13e3406d31ef766a587772a` を基点とする。PR #155 はPR #153 merge後のmainから作り直した差分であり、CIはこのheadに対して実行中。文書更新コミット後は更新後headのCIを改めて確認すること。

### 現在のマージ・検証状態

- PR #153: squash merge済み。merge commit `58282a9b1564d7218dfd0bf03fe6bbd28748dd44`。
- PR #154: 元ブランチはPR #153のsquash merge後にdiverged。元PRを直接mergeしない。内容はPR #155へ移植している。
- PR #155: `test(recovery): preserve source journal through apply`。main向けの再構成PR。source journalをsave成功まで保持する回帰テストと本台帳更新を含む。更新前headのCIではFrontend成功、Docs成功、Rust Linux/Windows実行中。更新後headのCI結果を別途確認する。PR #155がmergeされるまではsource-journal preservation testをmain統合済みと扱わない。
- PR #154はPR #155の統合確認後にobsoleteとしてcloseする。#154の成功CIを#155のCI成功として扱わない。

### P0 残作業（次の実装順）

| ID | 優先度 | 残作業 | 完了条件 |
|---|---|---|---|
| P0-01 | P0 | Recovery apply直後のOS process kill/restart | source journalが完全なまま残り、新プロセスで同じsourceを再scan・再applyできる。二重適用やcursorの誤進行がない |
| P0-02 | P0 | save durable completion前後のkill境界 | durable completion前はsourceを保持し、完了後のみcleanupへ進む。再起動後のproject本文・metadata・cursorが整合 |
| P0-03 | P0 | save成功後のsource journal cleanup冪等性 | snapshot/meta/backup/owner sidecarの各削除境界でkillしても、再起動後のcleanup再実行が安全 |
| P0-04 | P0 | partial cleanup retry | 一部ファイル削除失敗・権限/一時I/Oエラー後も、残存物を誤採用せず安全に再試行できる |
| P0-05 | P0 | temp/backup/marker/sidecar residue分類とcleanup | residueを状態別に分類し、owner identityとdurable final stateを検証した場合のみ削除。未知/不整合状態はfail-closed |
| P0-06 | P0 | backup snapshot/meta pair publish方式の設計判断 | 現行保証（primaryまたはbackupの少なくとも一方に完全pairが残る）を明記。pair自体の世代atomic publishが必要ならmanifest/commit-marker等を設計・実装・kill検証 |
| P0-07 | P0 | Windows Release実機受入 | 実機で異常終了・再起動・Recovery apply/cancel/retry・disk full・permission denied・低速/外部ストレージ・長時間録音を実施し、証跡を `docs/acceptance-ledger.md` に記録 |

P0-01〜P0-04は一つのRecovery apply/save/cleanup kill matrixとして実装する。各ケースで、kill point、期待されるディスク状態、再起動時の選択結果、cleanup可否、再試行結果を明示する。単なる関数単体試験でなく、Actor/CoreHandleの実際のcommand/save経路から子プロセスを終了させる。

P0-05はcleanup実装前に状態遷移表を作る。active owner、dead owner、未完了claim、published marker、valid/invalid generation、staged temp、orphan backupを区別し、プロセス生存確認だけで削除を決めない。削除対象の所有権・世代・durable completionを再検証する。

P0-06は設計判断を先に記録する。現在のテストが保証するのはprimary/backupの少なくとも一方に完全なsnapshot/meta pairが残ること。backup snapshotとmetadataの2ファイルを個別replaceする現状を「backup pair自体もatomic」と説明してはならない。

P0-07はCIとは独立した受入ゲートとする。記録項目はtested commit SHA、Release artifact SHA-256、Windows version/build、filesystem/storage種別、再現手順、期待値、実測結果、ログ/証跡、判定。未実施項目はPASSにしない。

### P1 残作業

1. **複数project・複数writer競合**: project間の独立性、同一project二重writer拒否/待機、stale lockの誤回収防止、shutdown/recoveryとのstress。
2. **大容量・長時間性能**: journal event数、長時間録音、長い編集履歴に対するメモリ上限、scan/recovery時間、fsync/replace latency。
3. **リソースリーク**: detach、timeout、cleanup retry、Recovery loop後のthread/handle/file descriptor増加を測定。
4. **ストレージ異常**: disk full、permission denied、低速/切断ストレージの再試行可能性とデータ保全。
5. **型付きエラーと診断**: lock busy/stale、permission、disk full、corrupt/changed journal、writer panicを区別し、機密本文を含めずUI/ログへ安全に接続。

### 次の実装ゲートとレビュー/CI手順

1. PR #155の更新後headでDocs、Frontend、Rust Linux、Rust Windowsを確認し、全必須ジョブ成功後にmainへ統合する。古いheadの結果を流用しない。
2. PR #155統合後、#154をobsoleteとしてcloseし、main SHAとPR状態を台帳へ記録する。
3. P0-01〜P0-04を一括実装し、kill matrixの期待状態表とテスト名を台帳へ追記する。
4. P0-05/P0-06のcleanup state tableとbackup publish設計判断をレビューし、合意した契約に沿って実装する。
5. 各PRで差分レビューを複数観点（永続化順序、所有権/lock、並行性、Windows filesystem semantics、エラー/cleanup、テスト決定性）から実施する。
6. CI前に `cargo fmt --all --check`、`cargo clippy --workspace --all-targets --all-features --locked`、`cargo test --workspace --all-features --locked`、`bash tools/check-no-network.sh` を確認する。Frontend変更時は `pnpm typecheck`、`pnpm test`、`pnpm build` も実行する。
7. Linux/Windows/Frontend/DocsのCIを同一head SHAで確認し、失敗時は最初の失敗stepとログから根本原因を修正して再投入する。
8. P0-07実機受入の証跡が揃うまでP0-2全体を完了扱いにしない。

### 完了判定上の禁止事項

- CI greenを電源断・OSクラッシュ・実ストレージ障害の実機PASSに読み替えない。
- PR #154のCI結果をPR #155のCI結果として扱わない。
- source journalをapply直後に削除しない。saveのdurable completionと再open/整合性確認より前のcleanupは禁止。
- backup pairの独立atomicityを、現行の「少なくとも一方の完全pair保持」契約から推定しない。
- 未実施の実機試験、未完了のcleanup retry、未確認のCIを完了と記載しない。

## 補遺: 2026-12-21 統合残作業台帳（5df8733）への対応状況（編集ジャーナル経路）

- P0-01: 戻した直後・保存前に強制終了しても元の記録は完全なまま残り、次のプロセスが同じ記録を再検出・再適用・保存・片付けまで行う（`actor::restart_recovery_tests::shutdown_kill_restart_recovers_the_durable_edit_journal` の apply-kill 段）。
- P0-03/P0-04: 片付けの削除順を backup の情報 → backup → primary の情報 → primary に変えた。どの途中で止まっても古い世代を採らず、再実行で残りが消える（`edit_journal::crash_tests::partial_cleanup_never_resurrects_an_older_generation`）。
- 残り: ASR journal 経路の apply/save/cleanup kill matrix（PR #155 の統合後）、P0-02 の保存の永続化前後の kill 境界、P0-05 の residue 状態遷移表、P0-06 の設計判断、P0-07 実機受入。

### 補遺 2（PR #155 統合後）

- PR #155 を main に統合した（GitHub 上も merged）。PR #154 の close は未実施。
- P0-02（編集ジャーナル）: 戻した内容の保存が永続化される前（fault point `project.save_write`）に強制終了しても、元の .vdoc は変わらず、記録も残り、次のプロセスが同じ記録から戻して保存・片付けまで行う（`shutdown_kill_restart_recovers_the_durable_edit_journal` の save-kill 段）。保存の永続化の後・片付けの前の強制終了では記録が残り、次の起動で候補に出る。元の .vdoc の基準 Revision が変わっているため新しい未保存のプロジェクトとして開く（元を上書きしない安全側。重複の候補が出ることは許容）。
- P0-06 の設計判断（編集ジャーナル）: 保証は「primary か backup の少なくとも一方に、中身とハッシュが一致する完全な組が残る」まで。backup の組（スナップショットと情報の 2 ファイル）は個別に置き換えるため、backup の組そのものは原子的ではない。scan はハッシュの一致しない組を採らないので、壊れた backup は候補にならない。組の世代を 1 回の置き換えで公開する方式（manifest や commit marker）は、現在の保証で足りない事例が見つかるまで導入しない。

### 補遺 3（ASR journal の kill matrix・残存物の状態表）

- ASR journal 経路の P0-01〜P0-04: `RecoverAsrJournal` の境界保存（`actor.recovery.boundary_save`）・保存の書き込み（`project.save_write`）・最終保存（`actor.recovery.final_save`）の各点で子プロセスを強制終了しても、source journal は1バイトも変わらず owner sidecar も残り、durable cursor は journal を越えない。新しいプロセスが古いロックを取り戻し、同じ journal から復旧を完了し（Interrupted、cursor = terminal）、もう一度復旧しても cursor・本文は変わらない（二重適用しない）。終了でロックを外す（`actor::asr_recovery_kill_tests::killed_asr_recovery_restarts_from_the_retained_journal`）。ASR journal は設計上、復旧の後も片付けない（cleanup の kill 境界は無い）。

P0-05 残存物の状態表（現在の扱い）:

| 残存物 | 採用するか | 片付け |
|---|---|---|
| 編集ジャーナルの primary 組（中身とハッシュが一致） | 候補にする | 保存の後、または利用者の削除で。片付けは backup → primary の情報 → primary の順 |
| primary 不一致・backup 組が一致 | backup を候補にする | 同上 |
| どちらの組も不一致・情報なし | 問題付きで示し、復旧しない（fail-closed） | 利用者の削除でのみ |
| 動いている同じ PC の実行の記録 | 候補にしない | しない |
| 一時ファイル `.<名前>.<pid>.<連番>.tmp` | 採らない（拡張子で除外） | 起動時の scan で、書いたプロセスがこの PC に無いと確かめられたものだけ消す。一時ファイルは記録として採らないため安全。生きている・分からないものは残す（`startup_scan_sweeps_only_temps_of_dead_writers`） |
| 古い所有者のプロジェクトロック | — | 所有者のプロセスが無いことを確かめてから取り戻す |
| 録音の占有印 | 動いている実行の印なら復旧を見送る | 終了時に録音の停止が終わった場合のみ外す |
| ASR journal・owner sidecar | binding と所有者が一致するときだけ復旧に使う | 自動では消さない |

- 未実施: P0-07 Windows 実機受入（CI では代替できない。`docs/acceptance-ledger.md` に試験 SHA・成果物 SHA-256・手順・結果を記録する）。P1（複数 project 競合・性能・リソースリーク・ストレージ異常・型付きエラー）は未着手。

### 補遺 4（GPT 精査 2026-12-21 への対応）

- EventPump の完了通知の順序: `completed` を、pending 件数・payload bytes・queued_at の更新を全て終えた後に公開するよう変えた（`crates/events/src/pump.rs`）。`drain()` は `completed` で戻るため、戻った後の統計が一時的に食い違う実装上の問題だった（Windows CI の `metrics_cover_accepted_handler_in_flight_and_payload_release`・`slow_actor_consumer_exposes_backlog_in_both_layers_without_losing_finals` の間欠失敗の原因）。
- P0-02 保存の永続化後・片付け前の強制終了: fault point `edit_journal.after_save_cleanup`（`journal_after_save` の先頭）で止めて強制終了する段を追加した。保存した内容は残り、記録も完全な組で残る。次のプロセスは候補を再検出し、元に重ねるのは記録が保存と同じ内容のときだけ（基準が変われば新しいプロジェクトとして戻す）であることを確かめ、片付けを再実行して保存済みの .vdoc を変えずに終える。古いロックは所有者が無いので取り戻せる（`shutdown_kill_restart_recovers_the_durable_edit_journal` の after-save 段）。補遺 2 の「保存の永続化の後・片付けの前」の記述は、この試験で裏付けた。
- P0-04 片付けの実際の失敗: fault point `edit_journal.remove` で各削除を I/O エラーにしても、失敗を返し、古い世代を採らず、再実行で残りが消える（`failed_cleanup_reports_and_retries_without_resurrecting_older_generations`）。Windows の使用中ファイル・PermissionDenied の実際の発生は P0-07 の実機受入で確かめる。
- ASR Recovery の実データ相当: kill matrix の fixture を、音声の時間軸（16 kHz WAV）を持つプロジェクトと、本文・時刻・話者を持つ確定イベントに変えた。復旧後に本文が 1 回だけ入り、再度の復旧で本文・時刻・話者・話者一覧が変わらないことを比べる（`killed_asr_recovery_restarts_from_the_retained_journal`）。
- 未着手（GPT 精査の P1・統合管理）: 複数 project 競合 stress、リソースリーク、ストレージ異常の自動回復、型付きエラー、長文書性能 SLO、TermGrid の keyboard/ARIA、PR #130 の再適用、PR #138・#95 の整理、旧 Deep Review・受け入れ台帳の SHA 同期。

### 補遺 5（P1 着手）

- P1-03 リソースリーク: 起動・編集・終了を 20 回繰り返すと、周期の合図のスレッド（`backup-timer`）が 1 回ごとに残っていた（`sleep` で次の合図まで、最大 1 分気づかない）。合図のスレッドを条件変数で待たせ、アクターの終わりで直ちに止めるようにした（`TimerStop`。編集ジャーナルの合図も同じ）。子プロセスで `/proc/self/task` を数え、増え続けないことを確かめる（`actor::restart_recovery_tests::repeated_start_edit_shutdown_does_not_leak_threads`、Linux のみ）。
- P1-01 複数 project・複数 writer: 同じアプリ管理領域を使う 2 つの実行が別々のプロジェクトを編集しても記録は混ざらず、相手が開いているプロジェクトは読み取り専用で開く（`two_instances_keep_projects_and_journals_independent`）。
- 未着手: P1-01 の長時間 stress、P1-02 性能 SLO、P1-04 ストレージ異常の自動回復、P1-05 型付きエラー。

### 補遺 6（P1-04・P1-05）

- P1-05 型付きエラー: 入出力の失敗を「空き不足・権限なし・使用中・見つからない・その他」に分ける `storage_error::StorageProblem` を追加した（Windows の 112/39・32/33、Unix の ENOSPC も分類）。編集ジャーナルの入出力の失敗は、本文を含めず種類の文言と OS の説明で伝える（`storage_error::tests::classifies_common_storage_failures`）。UI への種類別の表示と、他の永続化経路への適用は未着手。
- P1-04 ストレージ異常からの回復: 記録の書き込みが失敗したら、同じ変更を次の合図で新しい番号で書き直し、成功後は重ねて書かない（`failed_journal_write_is_retried_on_the_next_tick`）。片付けの失敗は補遺 4、終了時の書き込みは永続化できるまで再試行（既存）。実際の空き不足・切断は P0-07 の実機受入で確かめる。
- 未着手: P1-01 の長時間 stress、P1-02 性能 SLO（PR #130 の再適用を含む）。

## 補遺 7: P1 残りの完了（2026-12-21）

| 項目 | 状態 | 内容 |
|---|---|---|
| ストレージ異常の分類の適用範囲 | 完了 | 分類を `vdoc::storage_error` に移し、.vdoc の読み書き（保存・読込・バックアップ）の I/O 失敗も「空き不足・権限・使用中・見つからない・その他」の文言付きで伝える。既存の UI 表示はこの文言をそのまま出す。 |
| P1-01 長時間の負荷試験 | 完了 | `repeated_start_edit_shutdown_does_not_leak_threads` を `VDOC_STRESS_CYCLES` で周期数を増やせるようにし、スレッド数に加えて RSS が周期数に比例して増えないことを確かめる。200 周期で起動時検査のスレッドが溜まる問題を見つけ、終了時に検査を打ち切るよう修正した。 |
| P1-02 性能の計測（PR #130） | 取り込み済み | asr-bench の RSS・キュー滞留の採取を main に取り込んだ。目標値の確定は固定環境での実測後。 |
| R3-002 TermGrid ARIA | 完了済み | PR #133 で対応済みを確認。 |
| PR #138 | 置き換え済み | 同じ保証を `any_unfinished_shutdown_work_keeps_the_project_lock` と `late_writer_cannot_resurrect_a_removed_journal` が現行の API で確かめる。PR は旧 API のため閉じてよい。 |
| PR #95 | 文書のみ | 2026-12-17 時点のレビュー記録。指摘は後続の台帳で追跡済み。 |
| P0-07 Windows 実機受け入れ | 未了 | 実機が必要。 |

## 補遺 8: GPT レビュー（af6610e 時点）への対応（2026-12-21）

| 指摘 | 対応 |
|---|---|
| P1-05 / R-01 型付きエラー・重複 | 分類は `vdoc::storage_error` の 1 か所だけ（app-core は再公開）。`VdocError.storage` に種類を持たせ、保存失敗の Notice を `saveFailedFull`・`saveFailedDenied`・`saveFailedBusy`・`saveFailedMissing` に分け、UI は種類ごとの案内と次の操作を出す |
| R-02 Interrupted | `Busy` から外し `Other` に。再試行の判断は `StorageProblem::is_transient` で分類と別に行う |
| P1-04 / R-03 実 I/O 失敗の統合試験 | `actor_rewrites_the_journal_after_a_real_write_failure`: 置き場をファイルに置き換えて Actor の書き手を実際に失敗させ、戻した後の周期で同じ変更が書かれる |
| P1-01 同一プロジェクトの競合 stress | `contended_project_has_one_writer_across_concurrent_shutdowns`: 毎周期 1 つだけが書き手、もう片方は読み取り専用、同時終了後に占有印が残らない（`VDOC_STRESS_CYCLES=100` で通過） |
| P1-02 性能 SLO | `performance.md`「性能の目標値」に暫定値を定義。Windows 対象機の実測で確定する |
| R5-001 台帳同期 | `acceptance-ledger.md` の baseline を `dade463`（CI）・`c429178`（Docs）へ更新。Deep Review の R2-002・R3-002/003・R5-001 の状態を更新 |
| Windows のリーク検証 | 未了。`/proc` を使う試験は Linux のみ。Windows は P0-07 の L-03（タスク マネージャー）で確かめる |

## 現在の状態（正本、2026-12-22、`8729086` 時点）

この節が P0-2・P1 の**現在の状態の正本**。上の各節と補遺は経緯の記録で、そこに残る「未実装」「残り」は、この表に載っていなければ解消済み。

| ID | 状態 | 実装 SHA | 確かめるテスト・道具 | CI run | 未解決・実機との境界 |
|---|---|---|---|---|---|
| P0-01〜04 編集・ASR の kill matrix | 完了 | `bd3dd05` 以前 | `shutdown_kill_restart_recovers_the_durable_edit_journal`、`asr_recovery_kill_tests` | #50829427604 | 本物の強制終了は P0-07 K-01〜04・R-01〜03 |
| P0-05 残存物の扱い | 完了（fail-closed） | 補遺 4 | 補遺 4 の表 | 同上 | なし |
| P1-01 同一プロジェクトの同時取得 | 完了 | `4ea620c` | `contended_project_has_exactly_one_writer_when_opened_concurrently`（同時 OpenProject、書き手ちょうど 1、読み取り専用の保存は拒否・バイト列不変、引き継ぎ） | 同上 | なし |
| P1-01 複数プロジェクトの並行 | 完了 | `4ea620c` | `parallel_projects_stay_independent_across_concurrent_saves_and_shutdowns`、`two_instances_keep_projects_and_journals_independent` | 同上 | 異なるプロジェクトの古い占有印の回収は `shutdown_kill_restart…` の kill 段で確認 |
| P1-01 長時間の繰り返し | 完了（Linux） | `7ada54d` | `repeated_start_edit_shutdown_does_not_leak_threads`（`VDOC_STRESS_CYCLES`） | 同上 | Windows のスレッド・ハンドル・private bytes は P0-07 L-03 |
| P1-02 性能 | 目標値（暫定）と Linux 実測あり | `4ea620c` | `edit_bench`（p50/p95/p99、1 万・5 万・10 万）、`startup_scan_of_200_journals…`（CI で常時） | 同上 | UI の 1 画面スクロール、長時間録音の RSS 増加率、EventPump 滞留は未測定。確定は Windows 対象機 |
| P1-04 実 I/O 失敗からの再試行 | 完了 | `4ea620c` | `actor_rewrites_the_journal_after_a_real_write_failure`（失敗 2 回以上を事実で待つ。sleep なし） | 同上 | 容量不足・権限・切断の本物は P0-07 S-01〜07 |
| P1-05 型付きストレージエラー | 保存経路は完了 | `c429178`・`4ea620c` | `classifies_common_storage_failures`、`retries_only_transient_failures_a_bounded_number_of_times`、`failure_before_replace_is_a_typed_save_failure…`、`io_failures_carry_their_storage_kind…` | 同上 | 下の「設計判断」 |
| R-10 保存失敗の理由の取り違え | 完了 | `4ea620c` | `editorState.test.ts`「保存失敗の理由は今回の保存を始めた後の通知だけ」 | 同上 | なし |
| R-11 保存の 3 状態 | 完了 | `4ea620c` | 置き換え前: `failure_before_replace…`、置き換え後の未確認・確認済み: `rename_success_with_unconfirmed_directory_sync…`、vdoc の `failure_after_replace…` | 同上 | なし |
| R-14 保存失敗の理由 | 完了（状態に載せる） | `224b9dc` | `SaveStatus.failure`。`failure_before_replace…`（状態に理由が載り、次の保存で消える）、`editorState.test.ts`「保存中を経ずに失敗が続いても…」 | 同上 | なし |
| R-15 復旧と別プロジェクトの交差 | 完了 | `224b9dc` | `recovering_one_project_leaves_a_live_other_project_and_its_journal_intact`（A の強制終了 → 別プロセス B が未保存の記録を保持中に A を別プロセスで復旧 → B の記録・占有印は無傷 → B の保存・終了で全部片付く） | 同上 | A/B 両方の記録の同時失敗は下の R-17 の再試行で扱う |
| R-16 別プロセスのロック競合 | 完了 | `224b9dc` | `two_processes_racing_for_the_same_lock_get_exactly_one_writer`（取得の直前で揃える。`VDOC_STRESS_CYCLES=20` で通過） | 同上 | なし |
| R-17 記録の書き込み失敗の扱い | 完了（記録経路） | `224b9dc` | `actor_rewrites_the_journal_after_a_real_write_failure`（通知 `editJournalFailed`・`editJournalRecovered`、1 秒で失敗 10 回以下） | 同上 | 失敗直後にすぐ書き直していたため、容量不足が続くと失敗が休みなく繰り返されていた（コードを読んで判明）。周期の 2 倍ずつ最大 64 倍まで間隔を広げ、ログも間引く。バックアップ・設定・辞書は文字列のまま（下の設計判断） |
| R-18 ベンチの統計 | 完了（1 プロセス） | `224b9dc` | `edit_bench`（ウォームアップ 10 回、1 万発話 1000 回・それ以上 200 回） | — | 複数プロセスの集約は Windows 対象機で |
| R-21 実起動経路の復旧検査 | 完了 | `224b9dc` | `startup_path_delivers_hundreds_of_recovery_candidates_within_the_slo`（200・500 件、起動直後の終了） | 同上 | release の数値は Windows 対象機で |
| R-22 再試行の状態のプロジェクト間共有 | 完了 | `a600b71` | `retries_back_off_per_journal_file_on_a_virtual_clock`（記録ファイルごとに独立。A が上限まで待たされても B は最初から書け、B の失敗は 1 回目の間隔から。A の回復は B に影響しない） | #50863454887 | なし |
| R-23 書き手の起動失敗 | 完了 | `a600b71` | 起動失敗も I/O 失敗と同じ `journal_write_failed` に流す（通知・間隔の拡大・回復の通知が同じ） | 同上 | 起動失敗そのものを起こす試験は無い（OS の資源不足を CI で作れない）。経路は共通の関数で、その関数は上と下の試験で確かめる |
| R-25 再試行の試験の固定待ち | 完了 | `a600b71` | 仮想の時刻の単体試験（上）＋ `actor_rewrites_the_journal_after_a_real_write_failure` は 4 回の失敗を事実で待ち、間隔が周期の 1・2・4 倍以上かを下限だけで判定（固定の sleep なし） | 同上 | なし |
| R-24 性能の文書の測定条件 | 完了 | `a600b71` | `performance.md` の表の見出しを実際の回数（ウォームアップ 10・1000／200 回）に合わせた。値は 224b9dc の実行結果 | — | 複数プロセスの集約（R-18 の残り）は Windows 対象機で |
| D-01 保存後に残る古い再試行の待ち | 完了 | `8729086` | `durable_save_clears_the_stale_journal_backoff` | #50870134578 | 未確認の保存では待ちを残す（記録だけが頼り） |
| E-01 書き手の起動失敗の直接試験 | 完了 | `8729086` | `writer_spawn_failure_is_notified_once_backed_off_and_recovers` | 同上 | なし |
| G-01 取り直しの多重要求 | 完了 | `8729086` | `resyncGate.test.ts` | 同上 | なし |
| R-19 Windows のリソース | 未実施 | — | P0-07 L-03 | — | 実機（タスク マネージャーのスレッド・ハンドル・private bytes） |
| R-20 UI の 1 画面スクロール | 未測定 | — | — | — | WebView2 での計測の道具が無い。Windows 対象機で P0-07 と合わせて測る |
| P0-07 Windows 実機受け入れ | 未実施 | — | `p0-07-windows-acceptance-procedure.md` | — | 実機が必要 |

設計判断（P1-05 の範囲）:
- 一時的な失敗（割り込み・使用中）だけを、保存と記録の置き換え（rename）で最大 3 回（合計 210 ms）やり直す。空き不足・権限・見つからないはやり直さず、すぐ種類付きで伝える。
- 編集の記録（バックグラウンド）は種類によらず次の周期で書き直す（毎周期の費用が小さく、利用者の操作を待たせないため）。失敗の文言は同じ分類で作るが、型は呼び出し側に渡していない（呼び出し側は記録して再試行するだけで、種類で分岐する処理が無い）。バックアップ・設定・辞書の書き込みも同様に文字列のまま。種類で案内を変える必要が出たときに `VdocError.storage` と同じ形で広げる。
- 開いた結果が読み取り専用のときは、反映前の「編集できる」状態の ProjectChanged を出さない（画面が一瞬編集可能に見えない）。
