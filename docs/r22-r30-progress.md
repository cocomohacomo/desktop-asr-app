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
