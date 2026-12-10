# P0〜P2 リファクタ対象 R22〜R30 詳細コードレビュー

- レビュー日: 2026-12-10
- 対象リポジトリ: `cocomohacomo/desktop-asr-app`
- 基準ブランチ: `main`
- 基準コミット: `c8e1382127564f2be41932a7a62464b795ae8902`
- レビュー方式: 現行ソース・既存テスト・既存設計資料の静的コードレビュー
- コード変更: なし
- テスト/CI: このレビュー作業では未実行。既存テストの存在と実装内容を確認したもので、実行成功を意味しない。

---

## 1. 総合判定

R22〜R30のP0・P1・P2対象を現行mainで再確認した。前回PR #16でR22編集ジャーナルの置換、R23退避PCM重複照合、R24 EventPump panic callback隔離は実装済みである。ただし、これらは各領域の全リスクを解消したものではない。

### 優先度別の判定

| ID | 優先度 | 現行判定 | 主な根拠・残存課題 |
|---|---|---|---|
| R22-A 編集ジャーナル | P0 | 一部解消 | 旧ファイルを先に削除しない置換へ改善。ただしsnapshot/metadataの2ファイルcommit、backup pairのクラッシュ整合性、vdoc durability結果の扱いが残る |
| R22-B アプリDBバックアップ/復元 | P0 | 要追加修正 | 復元は複数ファイルrenameとrollback。プロセス停止時の中間状態、rollback失敗、manifest durability、schema検証、並行作成の保証が不足 |
| R23-A 録音ジャーナル/退避統合 | P0 | 一部解消 | CRC・連続位置・重複PCM照合・冪等再統合は実装。退避ファイル群の競合/順序、復旧中断、削除失敗、検証証跡を追加 |
| R23-B .gaps整合性 | P0 | 未解消 | .gapsは構文・順序・overflowを検証するが、ジャーナル総フレーム範囲との相互検証がない |
| R24 EventPump panic | P0 | 解消（限定範囲） | handlerとon_panicのpanicは隔離。unbounded queueとworker停止/close競合は別課題 |
| R24 Lock/Shutdown競合 | P0 | 一部解消 | active marker/claim/JoinHandle管理あり。複数プロセス・marker回収・Shutdown・join滞留の故障注入が不足 |
| R25 ASR/Event backpressure | P1 | 未解消 | PCM sample予約は上限付き。一方Callコマンド列とFinal EventPump列は無界 |
| R26 メモリ/コピー | P1 | 一部解消 | 録音pending上限、ジャーナルcursor化、波形cache上限あり。DB全量Vec、ASRバッファ/複製、ピークRSS計測が残る |
| R27 Actor/I/O | P1 | 一部解消 | 保存・復旧等はWorker化。open_projectや一部デバイスopen等がActor同期処理 |
| R28 UI大規模文書 | P1 | 一部解消 | Transcriptのmemo化あり。ChunkListの全件map/filter、Transcript DOM全件保持、大規模操作試験が残る |
| R29 Error/Logging | P2 | 未統一 | DomainErrorはドメイン不変条件中心。I/O/ASR/デバイス/復旧とログ・通知の共通分類は未整備 |
| R30 故障注入基盤 | P0ゲート | 部分実装 | audio::Storage等の局所Fakeはあるが、DB/FS/Sealer/Actor/ASR/Event/UI横断の決定的基盤はない |

**最優先はR22-B、R23-B、R24競合試験。** R25の無界Final配送も長時間運用でメモリ上限を破る可能性があり、P1のまま後回しにせず、R30の統合試験計画へ同時に組み込む。

### 全領域共通の絶対条件

1. 取得済み音声・ユーザー編集・最後の正常DB世代を、失敗時に上書き/削除しない。
2. 「保存済み」「復旧済み」は、書込み・sync・再読込検証・commitが完了した状態に限る。
3. 途中失敗を成功扱いしない。rollback失敗は元データの所在と復旧手順を診断情報に残す。
4. Finalは欠落・重複・順序逆転を許さない。Partialのみ集約可能。
5. 有界化でデータをdropする場合、音声・Finalは対象外。拒否・永続退避・再送のいずれかを保証する。
6. 性能改善は同一データ・同一環境のベンチマークで証明する。測定なしの仮想化・リング化・全面置換は禁止。

---

## 2. R22-A: 編集ジャーナルの原子性と最後の正常世代保護

対象: `crates/app-core/src/edit_journal.rs`

### 現行実装で改善済みの点

- 一時ファイルは `create_new`、PID、Atomic sequenceを使い、既存ファイルと衝突しない名前で作る。
- `copy_atomic` は同一ディレクトリにstageし、ファイルをsyncしてからrenameする。旧targetを先に削除しない。
- `replace_file` は `std::fs::rename` を使い、置換前にstageファイルを完成させる。
- snapshotにSHA-256を記録し、`inspect` でsnapshotとmetadataの組を照合する。
- primaryが不正な場合にbackup snapshot/metadataを検査し、backupを復旧候補として返す。
- `hash_file` は固定64KiBバッファで処理し、snapshot全体を追加Vecへ読み込まない。

### 残存リスクとレビュー指摘

**R22-A1: snapshotとmetadataの2ファイルcommitは原子的ではない。P0**

`write` は概ね次の順序で処理する。

1. 現primaryが正常ならbackup snapshotを置換。
2. backup metadataを置換。
3. primary snapshotを `vdoc::save` で置換。
4. 新snapshotのhashを算出。
5. primary metadataを一時ファイルから置換。

各ファイル単体はstage/renameされるが、2ファイルを同時にcommitする仕組みではない。手順3と5の間でクラッシュするとprimaryのsnapshotとmetadataが不一致になる。backup pairを先に完成させているため復旧可能性は高いが、backup snapshot置換後・backup metadata置換前のクラッシュではbackup pairも不一致となり得る。

**推奨修正**
- 世代IDをsnapshotとmetadataの双方に持たせる。
- 新世代を独立した世代ディレクトリ、または世代固有ファイル名で完成させ、両ファイルのhash検証後に小さなcurrent pointer/commit markerを原子的に切り替える。
- 旧世代は新世代のcommit確認後にのみ削除する。
- 移行期間は既存のprimary/backup形式を読み取り可能にし、旧形式を自動破棄しない。

**R22-A2: backup作成途中の失敗と既存backup保護のテストが不足。P0**

backup snapshotとbackup metadataは別々に `copy_atomic` される。2回目が失敗した場合、primaryはまだ変更されないが、backup snapshotだけ新しくmetadataが古い可能性がある。現状のscanはpairを検証するため不一致backupを採用しないが、最後の正常backup世代を保持する保証はテストで確認されていない。

**推奨修正**
- backupを世代単位で作成し、完成前は既存backupを触らない。
- backup snapshotのcopy成功、metadata copy失敗、各sync失敗、rename失敗、プロセス停止を個別注入する。
- すべての失敗点で「primary旧正常」「backup旧正常または新正常のどちらかが必ず残る」を検証する。

**R22-A3: vdoc::saveのdurability結果を編集ジャーナル側で捨てている。P1**

`vdoc::save` はrename後のdirectory sync結果を `SaveOutcome.durability` に返す設計だが、編集ジャーナルの `write` は戻り値を `map_err` でエラー変換するだけでdurability状態を評価していない。OS/FSによってはrename後の永続化未確認を呼び出し側へ伝えられない。

**推奨修正**
- `SaveOutcome.durability` がUnconfirmedの場合、編集ジャーナルを完全な成功と扱わない。
- 旧正常backupを保持したまま、復旧一覧に「内容検証済み・ディレクトリエントリ永続化未確認」の診断状態を残す。
- 非Unixでディレクトリsyncを確認できない場合も、仕様上の保証レベルを明示する。

**R22-A4: temp/backup掃除の失敗が静かに無視される。P2**
- `remove` は最初のエラーを返すが、呼び出し側が失敗をどう表示・記録するかを確認する必要がある。
- 一時ファイル残存は次回起動で安全に識別できるよう、名前・世代・所有者・期限を含める。
- 回収時に稼働中プロセスのファイルを削除しないこと。

### 必須テスト

| ID | 故障注入 | 合格条件 |
|---|---|---|
| EJ-01 | backup snapshot copy途中でwrite失敗 | primary/旧backupが読める |
| EJ-02 | backup metadata copy失敗 | primary/旧backupが読める |
| EJ-03 | primary snapshot rename直後に強制終了 | primaryまたはbackupの完全なpairから復旧できる |
| EJ-04 | primary metadata rename前/後に強制終了 | 不一致pairを正常扱いせず、旧正常世代を復旧できる |
| EJ-05 | file sync/directory sync失敗 | 成功扱いせず、永続化状態が明示される |
| EJ-06 | 同一projectの複数writer競合 | 古いseqが新しいseqを上書きしない |
| EJ-07 | legacy metadata（hashなし） | 既存形式を壊さず読み込み可能 |

---

## 3. R22-B: アプリ管理DBのバックアップ・復元

対象: `crates/app-core/src/db_backup.rs`

### 現行実装で確認できた点

- `store::backup_file` でSQLite複製を作り、`store::verify_file` で検査。
- Sealerで暗号化し、読み戻したデータのsizeとSHA-256を比較してからmetadataを作る。
- metadataがない世代は `list` に表示されない。
- 旧世代のpruneは新世代作成成功後に実行。
- DB本体だけでなくWAL/SHM/journal sidecarを扱い、sidecarから先に移動する。
- `move_db` はrename失敗時に完了済み移動を逆順rollbackする。
- `replace` は現DBを退避してから復元DBを移し、置換失敗時に元DBを戻そうとする。
- 既存テストはsidecar移動失敗後のrollbackを1ケース確認している。

### 残存リスクとレビュー指摘

**R22-B1: DB置換は複数renameであり、プロセス停止に対するトランザクションではない。P0**

`replace` は現DB一式をasideへ移動した後、restored一式をDBパスへ移動する。両者の間でプロセス/OSが停止すると、正規DBパスが存在しない状態になり得る。通常のResultベースrollbackはプロセスが動き続ける場合にしか機能しない。

**推奨修正**
- DB本体とsidecarを一体として扱う復元状態manifestを導入する。
- `restore-intent`、`old-db-preserved`、`new-db-staged`、`new-db-committed` の状態を永続化し、起動時に状態機械で回復する。
- 可能なら同一ボリューム上の世代ディレクトリを完成させてからディレクトリ単位で切り替える。SQLiteが開いているDBの移動は禁止し、接続close/checkpoint/lock条件を明示する。
- 旧DBは新DBの再open・整合性検査が完了するまで保持する。

**R22-B2: rollback自体の失敗で旧DBがasideに残る。P0**

rollback失敗を文字列に追加して返すが、状態回復のための永続的なmarkerや次回起動時の自動回復処理は `db_backup.rs` 内に見当たらない。ユーザーがメッセージを見落とすとDBが通常パスにない状態を残す可能性がある。

**推奨修正**
- rollback失敗時は aside path、残存sidecar、復元途中ファイルを構造化診断として保持する。
- 起動時のDB初期化前に未完了restore markerを検出し、旧DBを復元するか新DBを確定する。
- いずれの世代も安全に確定できない場合、空DBを新規作成して上書きせず、復旧待ち状態で起動を止める。

**R22-B3: restore先の既存sidecarを上書きし得る。P0**

`move_db` はfrom側のsidecarをto側へrenameする。to側に同名sidecarが存在する場合の退避・衝突方針がない。プラットフォームのrename置換動作に依存し、復元先の既存sidecarが意図せず消える危険がある。

**推奨修正**
- 置換前にto側DBと全sidecarを同一aside世代へ退避する。
- source/targetのsidecar集合を列挙し、存在パターンをmanifest化する。
- rename先が存在する場合は上書きせず明示的な衝突エラーにする。

**R22-B4: DBバックアップの世代作成が並行実行に対して排他されていない。P1**
- IDはミリ秒時刻と連番で選ぶが、exists確認とファイル作成は原子的ではない。
- 同時createが同じIDを選ぶ競合、同じ `<id>.json.tmp` の競合、pruneとcreateの競合があり得る。
- `prune` は削除エラーを無視し、作りかけのsealedファイルを掃除する。

**推奨修正**
- backup directory単位のOS lock、またはcreate_newで取得する世代claimを導入する。
- ID予約ファイルをcreate_newで確定してから作成を始める。
- pruneは実行中世代・復元中世代を除外し、削除失敗を診断する。

**R22-B5: metadataのdurability/schema検証が不十分。P1**
- metadata JSONは `std::fs::write` 後にrenameしており、temp file syncと親directory syncがない。
- `Meta.schema` を保持しているが、`list`/ `extract` で現在のschemaとの互換性を明示的に検査していない。
- `list` はsealedファイルの存在とJSON parseで一覧に出す。暗号化内容・SHA-256の実検証はextract時まで遅延する。

**推奨修正**
- metadataをcreate_new→write_all→sync_all→rename→parent syncの順でcommit。
- schema/versionを検査し、未対応versionは「破損」と区別して復元不可理由を出す。
- UIに出す有効世代と実際にextract検証済みの世代を区別する。

**R22-B6: 全DBをVecに読み込むため、バックアップ/復元時のピークメモリがDBサイズに比例する。P1**
- create_fromは平文DB全体を `std::fs::read` してSealerへ渡す。
- unsealで別Vecを作る。dropにより2つの全量バッファの同時保持は減らしているが、各処理単独でもDBサイズ分のRAMが必要。
- extractもunseal全量Vecを作り、さらにファイルへwriteする。

**推奨修正**
- SealerにRead/Writeまたはstreaming seal/unseal APIを設ける。
- DPAPI等の暗号化フォーマット互換性、認証タグ、途中失敗時のtemp破棄を先に設計する。
- 変更前後のピークRSSをDBサイズ別に比較する。測定なしにAPIを全面変更しない。

### 必須テスト

- renameの各段階でプロセス停止を注入し、再起動後に旧DBか新DBのどちらかが必ず完全に開ける。
- WAL/SHM/journalの全存在パターン、to側衝突、aside側衝突、部分移動を試験。
- rollback失敗、aside復元失敗、temp cleanup失敗を試験。
- 2つのbackup createとprune/restoreの同時実行を試験。
- metadata write/sync/rename失敗、schema新旧、sealed改ざん、鍵違いを試験。
- 1GiB以上を含むDBサイズ別ピークRSS/時間を計測。

---

## 4. R23-A: 録音ジャーナルと緊急退避統合

対象: `crates/audio/src/journal.rs`, `crates/audio/src/recorder.rs`, `crates/app-core/src/recovery.rs`

### 現行実装で改善済みの点

- journal header/blockにCRC、frame count、first_frameを保持。
- block長・channel数に上限があり、破損/不完全末尾を復旧prefixまで切り詰める。
- `merge_part` はmainの永続化を先に行い、formatとstart位置を検証する。
- 既存範囲の重複PCMをブロック単位で読み、`f32::to_bits` で一致確認する。
- 重複が一致しない場合は統合を拒否する。
- 既存mainの開始時点のpersisted boundaryを固定し、今回追加したsuffixを既存範囲と誤認しない。
- 統合が失敗した場合はpartを残し、再実行可能な設計。
- Recorderのpendingメモリに時間上限・byte上限があり、退避先へ切り替える。

### 残存リスクとレビュー指摘

**R23-A1: 複数の緊急退避partの順序と重複/欠落を全体として検証する層が不足。P0**

各partはファイル名に開始frameを含み、個別mergeは重複照合する。しかし、起動時の全part集合を一つのtimelineとして検証し、連続性・重複・欠落・part間の矛盾をまとめて診断する統合manifestはない。

**推奨修正**
- recovery前にmainと全partの `(start, end, format, hash)` を列挙したplanを作る。
- start順に並べ、各区間をmainの既存区間と照合して、連続・同一重複・不一致重複・gapを分類する。
- すべてのplan検証が終わるまでpartを削除しない。
- 不一致partは単独復旧候補として保持し、mainへ強制連結しない。

**R23-A2: .gapsは構文検査のみで、音声範囲との整合性が検証されない。P0**

`read_gaps` は行形式、正数、順序、重複、overflowを検査するが、各gapの `at + frames` がjournalの復旧済み総frames以下であるかを確認しない。従って、壊れた/古い.gapsが音声範囲外の欠落を示しても読み取り自体は成功する。

**推奨修正**
- `read_gaps` の後にRecovered.framesと突き合わせる検証関数を追加。
- 各gapは `at < recovered.frames` かつ `at + frames <= recovered.frames` を満たすこと。
- silence埋め込みとの一致も検査する場合は、gap範囲のPCMがゼロであることをブロック単位で検証する。
- gap metadata不整合は音声本体の破損と混同せず、音声本体を保持したまま「欠落情報の整合性不明」として通知する。

**R23-A3: .gaps初回作成時に親directory syncがない。P1**
- append_gapはappend/write後に `sync_data` するが、初回作成時のdirectory entry durabilityを確認しない。
- 電源断等でsidecar自体が失われると、journal内の無音区間は残っていても欠落情報がないように見える。

**推奨修正**
- 初回作成時のfile syncに加え、可能なOSでは親directory sync。
- sidecarの存在/欠落を録音完了情報に記録するか、journal manifestにgap metadata hashをcommitする。
- directory sync不可のOSでは保証レベルを明示する。

**R23-A4: merge中断・part削除・marker削除の故障注入が不足。P1**
- merge成功後にpart削除が失敗した場合、次回mergeはPCM照合で冪等にできる設計。
- active markerの削除失敗は無視され、次回起動ではstale回収が必要になる。
- part削除後・marker削除前の強制終了、partの途中破損、複数part同時処理の検証が必要。

**推奨修正**
- 各merge後にmainを再openし、frames/hashを検証してからpart削除。
- part削除・marker削除の失敗をRecovery診断へ残す。
- 退避元とmainの両方を保持した状態で再起動するfault injectionを追加。

**R23-A5: JournalWriterのtruncate失敗が元のwrite/sync失敗に隠れる。P1**
- persist失敗時に書きかけをtruncateするが、truncateのResultを無視している。
- truncateに失敗すると、次回追記が不完全blockの後ろへ続く可能性がある。recoverで末尾修復できる場合もあるが、失敗状態を明示する必要がある。

**推奨修正**
- write/sync失敗とtruncate失敗を複合エラーとして保持する。
- truncate成功を確認できない場合は同じwriterで追記再試行しない。journalをread/repairしてから再開するか、緊急退避へ切り替える。
- truncate失敗の後続操作禁止をテストする。

### 必須テスト

- 同一partの2回merge、再起動後merge、複数partを順不同で発見した場合。
- partのstartがmain終端より後/前、format不一致、同じstartで内容違い。
- mainの重複範囲に同一PCM/異なるPCM/ブロック境界跨ぎがある。
- merge途中のwrite/sync/truncate失敗、part削除失敗、marker削除失敗、強制終了。
- partが破損末尾を持つ場合、valid prefixとdamaged tailを区別し、原本partを消さない。
- 全復旧前後でSample Position、frames、PCM hash、gap範囲が一致する。

---

## 5. R23-B: .gaps・無音埋め込み・復旧timelineの完全性

対象: `crates/audio/src/recorder.rs`, `crates/app-core/src/recovery.rs`

### 現状

- 入力overrunを無音で埋め、元音声のSample Positionを維持する。
- gapは `.gaps` に開始frameとframe数を追記し、都度sync_dataする。
- read_gapsは不正行、zero length、重複/逆順、overflowを拒否する。
- recovery側は録音ジャーナルを復旧するが、journalのRecovered.framesとgap全件を結び付けた検証を行っていない。

### 実装すべき検証器

入力:
- Recovered { format, frames, discarded_bytes }
- Vec<(gap_start, gap_frames)>
- 必要に応じてjournal block reader

検証:
1. gap_start + gap_framesのoverflowなし。
2. gap_start < recovered.frames。
3. gap_end <= recovered.frames。
4. gapは互いに重ならず、順序が単調。
5. gap区間は復旧済みPCMに存在する。
6. gap区間のPCMが無音であることを必要な厳格モードで確認。
7. gap sidecarがない場合は「gapなし」と断定できるか、作成/同期状態を確認する。

出力:
- `VerifiedComplete`: gapなし、整合性検証済み。
- `VerifiedWithGaps`: gap範囲が音声と整合。
- `GapMetadataMissingOrUncertain`: sidecar不在/耐久性不明。
- `GapMetadataInvalid`: 音声本体は保持、gap情報不整合。
- `JournalDamaged`: journal本体の破損。

**受入条件:** gap情報が不明・不正な場合に「完全な録音」と表示しない。音声原本を削除・切り詰めて整合を取ろうとしない。

---

## 6. R24: EventPump・Lock・Worker Shutdown安全性

対象: `crates/events/src/pump.rs`, `crates/app-core/src/lock.rs`, `crates/app-core/src/recovery.rs`, `crates/app-core/src/actor.rs`

### 解消済み

- EventPumpはevent handlerをcatch_unwindする。
- on_panic callbackもcatch_unwindされ、callback自身のpanicで配送workerが即終了しない。
- callback panic後の後続event配送とpending=0を確認するunit testが追加済み。
- active markerはcreate_newで作り、Owner情報をsyncする。
- stale markerはOwnerのprocess deadを確認し、claimを取得してから内容再確認・削除する。
- recovery scan後の破壊的recover前にもactive markerを取り直す。
- Actorは録音停止workerのJoinHandleを保持し、終了時にjoinする。

### 残存リスク

**R24-1: EventPumpのcloseとpost競合を網羅するテストが不足。P0**
- postはsender Mutexを保持してsendする。closeは同じMutexを取得してsenderをtakeするため、投入締切の順序は保護される。
- ただし多数producer、close同時実行、handler遅延、panic連続、poster clone残存の組合せを検証する必要がある。
- closeはworker.joinを待つため、handlerが永久停止した場合にcloseも永久待ちになる。

**推奨修正**
- close開始時のaccepting=false、pending drain完了、worker exitを明示する状態機械にする。
- handlerが正常終了しないケースの停止方針（無期限待ち/timeout後もthreadをdetachするか）を仕様化。Final欠落禁止とshutdown完了性のトレードオフを明記する。
- 通常closeでtimeout後にFinalを破棄する実装は禁止。

**R24-2: marker回収の複数プロセス競合テストが不足。P0**
- marker stale回収にclaimがあるが、claim取得中に元Ownerが復帰した場合、marker内容が変わった場合、claim残存、marker削除直後の新規Recorder起動を試験する必要がある。
- claim release結果を無視する経路があるため、stale claim残存時の再試行挙動を明確にする。

**R24-3: Actor Shutdownのjoin滞留と停止順序。P0**
- Shutdownは録音停止worker、Player、backup worker等を待つ経路を持つ。
- Join対象workerがnative ASR/IO/handlerで停止しない場合、終了が無期限になる可能性がある。
- recording stop workerがASR finalizeを別threadへspawnしており、ASR finalize worker自体のJoinHandleをActorが直接保持していない。JobFinished messageに依存するため、Shutdown時のfinalize中断/継続/回収規則を確認する必要がある。

**推奨修正**
- Workerごとに所有者、キャンセル方法、join責務、完了通知、timeout、異常終了後の永続化状態を一覧化。
- 録音Recorder worker停止・Stopped回収・未保存tail永続化をASR finalizeと分離する現在の方針を維持。
- ASR finalizeは録音原本保全をブロックしない。ただしFinal未確定状態をUI/保存に明示する。
- Shutdown時のpending message drainと、録音Stoppedイベントの取りこぼしを故障注入する。

**R24-4: EventPumpのpendingカウンタは監視値であり、queue上限ではない。P1**
無界queue問題はR25で扱う。R24修正をもってEventPumpのメモリ安全性が完了したとは判断しない。

### 必須競合テスト

- 2〜4プロセス同時start、同じjournal path、stale marker/claim回収中の新規起動。
- marker書込途中、sync直後、remove直前/直後の強制終了。
- post/close同時実行、handler panic、on_panic panic、遅延handler、poster clone残存。
- Recorder Stop/SourceFailed/UnsavedLimit/Actor Shutdownの競合。
- Join中にworker panic、worker停止遅延、Message送信失敗。
- すべての試験で音声ジャーナルのvalid prefixと未保存tailが失われないこと。

---

## 7. R25: ASR入力とFinalイベントのバックプレッシャー

対象: `crates/asr-adapter/src/live.rs`, `crates/events/src/pump.rs`, `crates/app-core/src/actor/recording.rs`

### 現状

- PCMはFeedPolicy.max_queued_samplesをAtomic reservationで制限する。既定60秒。
- 録音向けtry_feed_ownedは上限超過時に待たずに拒否し、Recorder側でlost rangeを記録しcatchupする。
- PartialはGateの最新値slotへ集約。
- Final等はEventPumpへ全件postする。
- LiveEngineのCommandは `mpsc::channel`、EventPumpも `mpsc::channel` の無界queue。
- CommandにはPCMだけでなくCallがあり、CallはPCM予約カウンタに含まれない。

### P1指摘

**R25-1: Call commandが無界に滞留し得る。**
- set_hotwords、flush/finalize、cancel/new_session等がCallとして投入される。
- PCMはsample数で上限管理されるが、Call件数・最大待ち時間は別管理されていない。
- 連続した設定更新/制御要求でEngine workerのqueueが膨らむ可能性がある。

**推奨修正**
- Call種別ごとにcoalesce可否を定義する。設定更新は最新値に集約できるものと、順序維持が必要なものを分ける。
- Call queueに件数上限を設ける。満杯時は明示的なBackpressureエラーを返す。
- Cancel/Shutdownは通常Call queueと別の優先制御経路にする。ただし実行中engine callを安全に中断できる保証がない場合は優先化を装わない。

**R25-2: Final配送EventPumpが無界。P1、長時間運用ではP0相当の監視対象。**
- Final/話者/正文化等を欠落させない設計は正しい。
- しかしconsumer handlerが遅い/停止するとqueueが増え続ける。
- pending()は計測値であり、上限・流量制御ではない。

**推奨修正**
- Finalを捨てない有界化を実現するため、callback側でブロックせずに書ける永続spill queue、またはproducer/consumerの所有権分離を検討する。
- FFI callback内で同期I/Oやblocking waitをしない原則を維持する。
- spill queueにはsequence、stream generation、event kind、payload length、checksumを付け、順序/重複を検証する。
- spill失敗時は認識状態を「Final配送不能」として明示し、Finalが届いた扱いにしない。
- queue depth、oldest event age、Final latency、spill bytesを計測する。

**R25-3: FeedStatsにqueuedとengine_pendingがあるが、総メモリ/待ち時間予算に統合されていない。**
- queued_samplesはengine push前のPCM。
- engine_pending_secはnative engine側の未処理秒数。
- Event queue、Call queue、worker.bufferの容量は別々。
- 60秒PCM上限だけで全体メモリ上限を主張できない。

### 受入条件

- PCM queue、Call queue、Final event queue/spill、Partial slotそれぞれに上限/保持規則がある。
- Finalの欠落0、重複0、順序逆転0。
- 1時間/8時間/24時間負荷でRSSが無制限に増加しない。
- FFI callbackの最大処理時間が測定され、disk I/O/lock waitがない。
- ASR停止・低速・再開・Final flood・handler遅延で録音保全が影響を受けない。

---

## 8. R26: メモリ・バッファ・コピー効率

対象: `crates/app-core/src/db_backup.rs`, `crates/audio/src/journal.rs`, `crates/asr-adapter/src/live.rs`, `crates/vdoc/src/write.rs`

### 改善済み

- JournalWriter.persistはブロックごとにVec先頭をdrainせず、cursorで処理してから一度だけprefixを消費する。
- journal mergeはExistingPcmCursorでmain全体をメモリへ展開しない。
- edit journal hash_fileは64KiB固定バッファ。
- Recorderはmax_unsaved_bytes既定512MiBとmax_unsaved時間を持つ。
- 波形cacheは別領域で件数/容量上限を設けている（実測・並行prune試験は別途必要）。

### 残存課題

**R26-1: DB backup/extractの全量Vec。P1**
R22-B6のとおり。SealerのストリーミングAPIが最優先。

**R26-2: LiveEngineの入力コピー/内部buffer保持量。P1**
- `feed(&[f32])` はto_vecでコピーする。
- 録音側がfeed_liveへPCMを渡すときの所有権移譲・clone箇所を計測する。
- Worker.bufferの容量保持、push後の先頭drain/再確保、cancel後の古いbuffer解放を調べる。
- 変更はalloc数、copy bytes、p95 push latency、peak RSSの比較後に行う。

**R26-3: vdocの文書/履歴データ保持。P1**
- 原本音声の書込はstreaming経路を持つ。
- ProjectSnapshotはdocument/history/speakers等を保持するため、大規模履歴・巨大transcriptで複数コピーが発生しないか測定する。
- JSON/Historyを全量保持する現行設計を変える前に、snapshot固定の不変条件とsave中編集を維持する。

**R26-4: メモリ上限の定義が領域別で総合されていない。P2**
- PCM pending、ASR queue、native pending、Final queue、UI DOM、waveform cache、DB bufferを合算したピークメモリ予算がない。
- OS/メモリ容量別に目標を決め、各サブシステムの最大同時保持量を文書化する。

### 計測必須

- DB 100MiB/1GiB/4GiB、音声1h/8h/24h、Segment 2万/10万件。
- Peak RSS、allocation count、copy bytes、GC相当の解放遅延、操作p50/p95/p99。
- ベンチマークで差がない変更は採用しない。

---

## 9. R27: Actorと同期I/Oの責務分離

対象: `crates/app-core/src/actor/project_io.rs`, `actor/recording.rs`, `actor/maintenance.rs`, `actor.rs`

### 改善済み

- 保存、録音停止、編集ジャーナル、波形、録音復旧、バックアップ等にWorker経路がある。
- Worker完了はMessageでActorへ戻し、ActorがCore状態を更新する。
- 録音停止workerのJoinHandleを回収する仕組みがある。

### 残存課題

**R27-1: open_projectはActorスレッドで同期I/Oを行う。P1**
- `vdoc::open`、音声entryのopen/検証、AudioTrack::open_source、AudioCache.ensureをcommand処理中に実行。
- 大きな.vdoc、遅いネットワーク/外部ドライブ、破損ファイルでActorが停止し、他コマンド/イベント反映が遅れる。

**推奨修正**
- Actor側でProjectSwitch intentとGenerationを確定し、Workerへopen/verifyを移す。
- 完了MessageにJob ID、Generation、path/file stampを持たせる。
- 完了時にGeneration/対象pathが一致する場合だけCoreへ反映。
- 失敗時は旧プロジェクト状態を維持し、ロック取得を確定前に行わない。

**R27-2: start_recording内のデバイスopen/設定ファイル操作。P1**
- Microphone::open、recording directory作成、journal path選択、ASR new_session等がActor処理内にある。
- デバイス初期化が遅い/ハングする場合にActor応答を止める。
- ただし録音開始の順序とactive marker先行作成は保全上重要なので、単純に別threadへ移さない。

**推奨修正**
- Start intent→marker取得→device open→Recorder起動→Core beginの状態機械を定義。
- marker取得前にjournal作成しない。start失敗時はmarkerをOwner照合付きで解放。
- Worker完了前のCancel/Shutdown時の扱いをテストする。

**R27-3: Workerの世代管理・キャンセル・join規則が領域ごとに異なる。P1**
- waveform、save、backup、recording stop、ASR finalize等で管理方法が異なる。
- 共通化し過ぎると各処理の保全要件を壊すため、共通Lifecycle契約だけを定義する。

**推奨修正**
- WorkerSpec: owner, job_id, generation, cancellation, completion message, join owner, durable output, panic handlingを記録。
- 遅延完了/重複完了/古いGenerationの結果を無視するテスト。
- Actor応答時間p50/p95/p99とI/O時間を計測。

---

## 10. R28: UI大規模文書・ChunkList・Transcript

対象: `apps/desktop/src/components/ChunkList.tsx`, `Transcript.tsx`, 関連Store/CSS

### 改善済み

- Transcriptは話者Mapやsegment element treeをuseMemo化し、無関係なmetadata更新での再構築を減らしている。
- 親から渡るcallbackはref経由で最新を呼ぶ設計。
- Partialや再生位置など高頻度値はStore/stream経路を分離する方針が既存計画にある。
- content-visibility等の描画負荷軽減は既存計画/実装状況を個別確認し、DOM virtualizationと混同しない。

### 残存課題

**R28-1: ChunkListはrenderごとに全Chunkをmap/filterする。P1**
- `chunks.map(...).filter(...)` が毎render実行。
- query/filter変更だけでなくselection/focus/error等のstate更新でも全Chunkを走査。
- speaker names Mapもrenderごとに生成。
- `areAdjacent` はselected IDsごとにfindIndexを行い、選択件数×Chunk数の検索になる。

**推奨修正**
- visible list、speaker Map、chunkId→index MapをuseMemo化。
- 選択状態の整合性はdocument revision変更時に整理。
- キーボードfocusIndexはfilter後のvisible indexと元indexを混同しないよう明確化。
- 10万Chunkを想定する前に、現実的な最大Chunk数を仕様から定義し計測する。

**R28-2: Transcriptは全SegmentのReact element/DOMを保持する。P1**
- useMemoは再構築回数を減らすが、全SegmentをDOMから消すものではない。
- content-visibilityはpaint/layout負荷の一部を抑えるが、DOM・React tree・アクセシビリティtree・検索対象のコストは残る。
- 仮想化はIME composition、選択範囲、キャレット、検索ジャンプ、Undo、フォーカス、スクロール位置に影響する。

**推奨修正**
- 2万/5万/10万SegmentでDOM node数、render時間、入力応答、スクロールp95を測定。
- 先にSegment memoと差分更新を完成。
- 仮想化prototypeは編集行と選択範囲の前後をpinし、IME中は対象行をunmountしない設計を検証してから採用。

**R28-3: UI大規模回帰テストが不足。P1**
- Vitestの単体テストだけでなく、実ブラウザ/デスクトップでIME・長文・複数選択・キーボード移動・検索・Undo/Redo・再生追従を確認する。
- Partial flood中の編集応答とFinal反映の整合性を測る。

### 合格条件

- 2万Segment/数百Chunkを実用的に編集可能。
- 再生位置更新で本文全体が再renderされない。
- IME/selection/caret/Undo/Redo/検索ジャンプ/キーボード操作に回帰なし。
- 操作p95を測定し、基準値を記録する。16msは初期目標であり、測定環境を併記する。

---

## 11. R29: エラー分類・診断・ログ

対象: `crates/domain/src/error.rs`, 各crateのerror型、`apps/desktop/src/app/noticeLabels.ts`

### 現状

- DomainError/ErrorKindはSegment/Chunk/Revision等のドメイン不変条件を扱う。
- これはI/O、デバイス、ASR、バックアップ、復旧、キャンセル等を横断するエラー体系ではない。
- noticeLabelsは一部notice codeを見出しへ変換し、未知codeは「お知らせ」にfallback。
- app-core/asr-adapter等にeprintln!が残り、ユーザー通知と診断ログの責務が分散。

### 指摘と推奨

**R29-1: DomainErrorへ全エラーを集約しない。P2**
- DomainErrorはドメイン不変条件専用として維持。
- 上位にAppError/FailureClassを置き、crate固有sourceを保持する。
- 分類例: InvalidInput, Conflict, TemporaryIo, PermanentIo, CorruptData, DeviceUnavailable, AsrUnavailable, Backpressure, Cancelled, InternalInvariant。

**R29-2: retry/recovery policyがエラー型から分からない。P2**
- retryable、user_action_required、data_preserved、recovery_available、severityを機械可読にする。
- 表示文言をエラー文字列から直接作らず、code+contextでUIへ渡す。

**R29-3: ログ相関IDと機微情報非記録。P2**
- JobId、Generation、ProjectIdの非秘密識別子、Sample Position、worker名を付ける。
- PCM、全文文字起こし、声紋、秘密鍵、認証情報、ユーザーの絶対パスを不用意に出さない。
- panic payloadは長さ/内容を制限し、秘密情報を含む可能性を考慮する。

**R29-4: unknown noticeが重要な失敗を埋没させる。P2**
- notice codeの一覧をcontract側で管理し、UI label coverage testを追加。
- 未知codeは「お知らせ」だけでなく、codeを診断詳細に残す。
- error severityとnotice severityの対応表を作る。

### 必須テスト

- 全notice codeに表示タイトルが存在する。
- unknown codeでも詳細識別子が失われない。
- retryable/terminal/data-preserved/recovery-availableの分類テスト。
- PCM/本文/声紋/秘密値がログに出ないことのテスト。

---

## 12. R30: 統合故障注入・耐久テスト基盤

### 現状評価

- audio journalにはStorage traitがあり、write/sync/truncate失敗を局所注入できる。
- RecorderにはFake Source/Storageを用いた録音障害テストがある。
- EventPumpにはhandler panicとpanic callback panicのテストがある。
- db_backupのmove_dbは実ファイル操作を直接呼び、rollbackの単一ケースのみ。
- Filesystem、Sealer、Clock、Process lifecycle、ASR engine、Event sinkを横断する共通Fake基盤は未整備。

### 実装方針

**R30-1: 全FSを抽象化しない。**
最初から全crateのstd::fsをtrait化すると、変更範囲と抽象化コストが膨らむ。R22-BのDB移動、R22-Aの編集ジャーナル、R23のpart統合のように、故障注入が必要な境界からFileOps/Storageを導入する。

**R30-2: Fakeの責務**
- FakeFileOps: create_new, write partial, sync, rename, remove, read_dir, metadataを故障注入。
- FakeSealer: seal/unseal failure, truncation, bit flip, delayed response。
- FakeClock: backup interval, stale owner, lease/timeoutを決定的に進める。
- FakeProcessOwner: alive/dead/unknown/PID reuse/host mismatch。
- FakeAsr: slow push, failed push, Call backlog, Final flood, stale generation。
- FakeEventSink: slow handler, panic, callback panic, close race。
- FakeRecorder: delayed stop, duplicate Stopped, missing event, panic, source disconnect。
- CrashPoint: 各commit段階でプロセス停止相当の中断を起こし、再起動後の状態を検証。

**R30-3: property-based test**
- Chunk/Segment編集の不変条件。
- Journal block境界・CRC・gap・overlap・merge idempotency。
- backup generation ordering/prune/restore state machine。
- 任意のfailure point後に再実行しても旧正常データまたは新正常データが残ること。

**R30-4: CI分割**
- Linux Rust: unit/property/fault injection。
- Windows Rust: rename/locking/DPAPI/path-specific behavior。
- Frontend: Vitest/typecheck/build。
- 長時間耐久/メモリ計測は専用nightlyまたは手動workflowに分ける。
- 実機マイク・実ASRモデル・実デバイス試験はCI greenと別の受入記録にする。

---

## 13. 推奨実行順序

| 順 | ID | 優先度 | 実装/検証の成果 |
|---:|---|---|---|
| 1 | R22-B1〜B3 | P0 | DB復元のcrash-consistent transaction/manifest、旧DBとsidecar保全 |
| 2 | R23-B | P0 | .gapsとRecovered.frames/PCMの整合性検証 |
| 3 | R24-2/3 | P0 | marker/claim/Shutdown/Joinの競合試験と回復状態機械 |
| 4 | R22-A1/A2 | P0 | 編集snapshot/metadata世代commitとbackup pair故障注入 |
| 5 | R23-A1/A4/A5 | P0/P1 | 複数part統合plan、truncate失敗、削除/再起動試験 |
| 6 | R25-1/2 | P1 | Call queueとFinal delivery queueの有限メモリ化 |
| 7 | R30 | P0ゲート | 上記各領域のFileOps/CrashPoint/Fake統合 |
| 8 | R26 | P1 | DB streaming、ASR buffer、peak RSS計測 |
| 9 | R27 | P1 | open_project等の同期I/O移管とgeneration管理 |
| 10 | R28 | P1 | ChunkList memo化、大規模UI試験、仮想化可否判断 |
| 11 | R29 | P2 | 共通FailureClass、診断ログ、notice coverage |

R30は7番目に一括着手するのではなく、1番目から各作業と並行してFake/CrashPointを追加し、7番目で統合する。

---

## 14. 変更PRの受入チェックリスト

### データ保全
- [ ] 旧正常DB/backup/edit journal/audio partを新世代commit前に削除しない。
- [ ] 全rename/sync/rollback/cleanup失敗点で原本の所在が分かる。
- [ ] 強制終了後の再起動で状態機械が回復できる。
- [ ] 音声Sample Positionの欠落/重複が0。
- [ ] gap情報不明時に完全録音と表示しない。

### 並行性・バックプレッシャー
- [ ] worker/queueにowner、上限、終了規則がある。
- [ ] Finalの欠落/重複/順序逆転が0。
- [ ] stale generationの結果を新状態へ反映しない。
- [ ] shutdown時のpending処理とjoin責務が明確。

### 性能・メモリ
- [ ] Peak RSS、copy bytes、latencyの比較結果がある。
- [ ] 長時間負荷でRSSが無制限増加しない。
- [ ] UI大規模データでIME/selection/Undo/検索が壊れない。

### 品質ゲート
- [ ] 修正前の再現テストと修正後の回帰テストがある。
- [ ] Linux Rust、Windows Rust、Frontend CIが成功。
- [ ] 差分全体をCI投入前にレビュー。
- [ ] 実機依存の検証をCI成功と混同しない。

---

## 15. レビューの限界・次工程

この文書はmain `c8e1382` のソースと既存設計資料に対する静的レビューである。ここに記載した残存リスクはコードパスから導いた検証要求であり、実行時に必ず発生することを意味しない。反対に、既存テストが存在することも、テストが現在のmainで成功することを意味しない。

次工程では、P0の各項目に対して先に再現可能な故障注入テストを追加し、そのテストを通す最小修正を行う。DB復元・録音gap・marker/Shutdownの保全経路を固めるまでは、メモリ削減や大規模なActor/UI再設計を優先しない。
