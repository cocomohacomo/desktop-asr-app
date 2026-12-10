# Claude向け：残課題の検証・実装修正・マージ実行指示書

- 作成日: 2026-12-10
- 対象リポジトリ: `cocomohacomo/desktop-asr-app`
- 基準ブランチ: `main`
- 基準コミット: `c7cd7f3507529e3b05c45e03d3c830d36c56867c`
- 目的: PR #25 マージ後に残っているデータ保全・終了処理・通知・故障注入・Stress CIの未達受け入れ条件を、重複実装せずに解消し、検証済みの状態で main に統合する。
- 実施者: Claude（リポジトリをcheckoutし、Linux/Windows相当のビルド・テスト・CIを実行できる環境）

---

## 0. 最重要指示

この作業は通常のリファクタではなく、録音PCM・DB・ユーザー編集・Finalイベントを失わないための信頼性作業である。**テストを通すために保全要件を弱めてはならない。**

1. 作業開始時に必ず最新 `origin/main` を取得し、基準コミットとの差分を確認する。mainが進んでいた場合は最新mainを基準に計画を更新する。
2. 既存実装・既存テスト・PR #25 の変更を先に読み、既に実装済みの機能を重複実装しない。
3. 各項目で、まず失敗再現テストまたは決定的な同期制御を使った回帰テストを追加する。テストのためのsleep依存や確率的な競合再現は避ける。
4. 修正は最小限にし、正常系の速度・メモリ特性を悪化させない。計測根拠のない最適化や大規模API変更はしない。
5. 受領済みPCM、正常DB世代、ユーザー編集、受け付け済みFinalを削除・破棄・成功扱いしてはならない。復旧不能時はデータを保持して明示的に失敗させる。
6. 実際に実行していないテスト、OS、CIを成功と報告しない。未実施は未実施と明記する。
7. 実装・テスト・差分レビュー後、専用ブランチからPRを作成する。必須CIがすべて成功し、レビュー上の重大指摘が解消されるまでマージしない。
8. 最終的にユーザーが main マージを依頼しているため、上記ゲートを満たした後にのみ main へマージする。満たせない条件があればマージせず、阻害要因を報告する。

## 1. 対象範囲と現状認識

今回の実装対象は次の8項目。過去のレビュー時点での判定であり、作業開始時に最新mainで再確認すること。

| ID | 優先度 | 対象 | 前回判定 | 今回の完了条件 |
|---|---|---|---|---|
| CODE-03 | P0 | DB Backup/Restore/Prune | 部分完了 | 複数プロセス間の全操作組合せ、claim所有権、異常終了後回復を検証 |
| CODE-05 | P0 | PCM journal/emergency永続化 | 部分完了 | 永続化境界の失敗・連続失敗でPCM保持と再試行可能性を検証 |
| CODE-06 | P0 | Recorder停止・panic・Actor終了 | 部分完了 | Recorder lifecycleとActor Shutdownの競合を統合試験 |
| CODE-11 | P0 | Actor Shutdown/Event配送 | 部分完了 | 状態機械全体の終了順序、Final配送、join、二重終了を統合試験 |
| CODE-17 | P1 | Notice Rust→IPC→UI | 部分完了 | 既知・未知Noticeの到達、表示、順序・重複・安全性を検証 |
| CODE-19 | P1 | 永続化fault injection網羅 | 部分完了 | fault point一覧と実際の永続化境界を照合し、欠落点を追加 |
| CODE-20 | P1 | 子プロセス異常終了・再起動 | 部分完了 | Drop/cleanupが走らない強制終了条件を子プロセスで検証 |
| CODE-21 | P1 | Stress Workflow | 実行未確認 | workflow設定・実行条件・artifactを確認し、実際のrun成功を記録 |

CODE-01/02/04/07/08/09/10/12/13/14/15/16/18/22等、前回レビューで完了または対応済みと判定した項目は、今回の対象項目に含めない。ただし今回の変更で回帰する可能性がある場合は関連テストを実行する。

### 今回も対象外とする項目

次は今回の実装に混ぜない。リリース後の実測・実利用ファクトケース、または別ADRが必要なため別バックログで管理する。

- Final配送キューの永続spill・容量・満杯時ポリシー（R25-2）
- ASRライブラリのストリーミング暗号化API変更（R26-1）
- 実測に基づかないコピー・バッファ・キャッシュ最適化、RSS/alloc/latency計測
- Transcript仮想化（IME、selection、caret、Undo/Redo等の実機検証が必要）
- AppError/FailureClass等の横断エラー契約（別ADRが必要）
- 利用実績に基づく容量・性能チューニング

---

## 2. CODE-03：Backup / Restore / Prune の複数プロセス競合

### 2.1 先行調査

- `crates/app-core/src/db_backup.rs` のoperation lock、owner claim、manifest、generation予約、staging/rollbackを読み、PR #25で追加された排他制御を把握する。
- Backup、Restore、Pruneそれぞれのロック取得から解放までの全経路を図示する。
- claimをstaleと判定する条件、owner識別、PID再利用、プロセス終了後の回収規則を確認する。
- ロック取得失敗・I/O失敗・panic・プロセス強制終了時にclaimや保護中世代がどう残るかを整理する。

### 2.2 必須テスト

別プロセスを起動するintegration testまたは専用test helperを用い、少なくとも次を決定的に実行する。

1. Backup 対 Backup
2. Backup 対 Restore
3. Backup 対 Prune
4. Restore 対 Restore
5. Restore 対 Prune
6. Prune 対 Prune

各組合せで、片方がロック保持中に他方を開始させる。barrier/pipe/file handshake等で順序を制御し、sleepによる偶然の競合に依存しない。

追加で次を確認する。

- generation予約中の世代がPrune対象にならない。
- Backup/Restoreが参照中の世代をPruneが削除しない。
- manifestとDB実体の世代が混ざらない。
- 他プロセス所有のclaimを回収しない。
- ownerが異常終了したclaimは、所有者不存在を安全に確認できる場合だけ回収される。
- claim回収中に別プロセスが同じ操作を開始しても二重所有にならない。
- ロック解放前後の境界で操作が取りこぼされない。
- すべての操作後にmanifest、DB、WAL/SHM、backup世代が整合する。

### 2.3 受け入れ条件

- 競合時は一方が明示的に待機または安全に失敗し、破壊的な並列実行をしない。
- 保護中・予約中の世代は削除されない。
- Restore後は旧DB一式または検証済み新DB一式のどちらかに揃う。
- 異常終了後の再実行で安全に回復し、正常世代を失わない。
- LinuxとWindowsでファイルロック・rename・directory syncの差を確認する。

---

## 3. CODE-05：PCM journal / emergency 永続化の失敗マトリクス

### 3.1 先行調査

- `crates/audio/src/recorder.rs`、`crates/app-core/src/recovery.rs`、PCM journal/emergency関連コードを読み、PCMの所有権移動と永続化境界を列挙する。
- write、flush/sync、truncate、rename、remove、directory sync、再オープン、再照合の各段階を特定する。
- 既存の `fault::point` と `arm` / `arm_crash` / `record` の意味を確認し、既存fault pointと重複しないようにする。

### 3.2 必須テスト

- PCM write失敗
- file sync失敗
- truncate失敗
- rename失敗
- remove失敗
- directory sync失敗（対象OSでサポートされる場合）
- 連続する2箇所以上の失敗
- 失敗後の再試行
- 部分write後の失敗
- emergency partの生成・統合・再照合・削除の各境界での失敗

各テストで、受領済みPCMの全フレームについて次を確認する。

- PCMがjournal/emergency/明示的な再試行可能バッファのいずれかに存在する。
- 永続化に失敗したPCMを成功扱いしない。
- 途中まで書いたファイルを完全なデータとして採用しない。
- 再試行で欠落・重複・順序逆転が生じない。
- 元partは統合内容の再照合が終わる前に削除されない。
- 連続失敗時に所有権が曖昧にならず、安全停止またはBackpressureが働く。
- 再起動後にも正常なPCMを復旧できる。

### 3.3 受け入れ条件

PCMの完全性をhashとframe rangeの両方で照合する。失敗時に「ログだけ出して継続」「メモリ上にだけ保持して成功応答」「元データを先に削除」は不可。エラー経路を含む全ケースでPCMの所在を説明できること。

---

## 4. CODE-06：Recorder lifecycleとActor Shutdownの統合試験

### 4.1 先行調査

- `crates/audio/src/recorder.rs` のsource worker、read loop、stop、panic処理、partial PCM保存を確認する。
- `crates/app-core/src/actor.rs` の録音開始・停止worker、shutdown、join、marker解放、project lock解放を確認する。
- PR #25で追加された `source_worker_panic_persists_partial_read_and_emits_stopped` を確認する。これを削除・弱体化しない。

### 4.2 必須統合テスト

決定的なtest source/deviceとbarrierを使い、以下を再現する。

1. Sourceがpartial PCMを返した直後にpanic。
2. PCM受領中にRecorder Stop。
3. StopとActor Shutdownが同時に要求される。
4. Stopを複数回要求する。
5. Stop workerのjoin前にActor Shutdownが始まる。
6. Source readがブロック中にShutdown。
7. PCM永続化失敗とStopが同時に発生する。
8. Stop通知とFinal/Stopped通知の配送が競合する。
9. marker cleanup中にShutdownが発生する。
10. worker panic後に別の録音または復旧操作へ進む。

### 4.3 受け入れ条件

- 受領済みPCMは永続化済み、または再試行可能な退避先に残る。
- 未永続化PCMがある場合にStop成功・完全保存を通知しない。
- worker panicでActor全体が予期せず停止しない。
- worker handleをjoinし、join結果を無視して未処理状態を隠さない。
- markerは安全な終了順序でのみ解放される。
- project lock解放後に旧workerが対象projectへ書き込まない。
- 二重Stop/Shutdownで二重解放・二重統合・二重通知が起きない。

---

## 5. CODE-11：Actor Shutdown状態機械の統合試験

### 5.1 期待する終了順序

現行設計と照合したうえで、少なくとも次の依存関係を維持する。

1. 新規操作・新規producerの受付を停止する。
2. 進行中のproducer/Recorderに停止を要求する。
3. 受け付け済みイベントを確定し、EventPumpのdrain barrierを通す。
4. workerをjoinし、panic/失敗を把握する。
5. 最終journal/backup等の永続化を完了する。
6. active marker等の所有資源を安全に解放する。
7. project lock等を最後に解放する。

実際のコードでこの順序が成立しない場合、単にテストを合わせるのではなく、データ保全の不変条件に基づき実装を修正する。

### 5.2 必須統合テスト

- Shutdownを2回要求する。
- Shutdown中にpostする。
- postとcloseの同時実行。
- feedとShutdownの同時実行。
- Finalがqueueに残っている状態でShutdown。
- handler panic後にFinalが続く状態でShutdown。
- on_panic callback自体がpanicする状態。
- worker panic/join失敗。
- worker joinが遅延する状態。
- marker cleanup失敗。
- journal/backup finalization失敗。
- project lock release前後の新規open/record要求。
- CoreHandle Drop経由の終了と明示Shutdownの両方。

### 5.3 受け入れ条件

- 受け付け済みFinalは配送完了または永続化されたことを確認できる。未完了を成功扱いしない。
- close後のpostは拒否される。
- close前に受け付けたイベントはdrain/join後に欠落・重複なく完了する。
- workerを残したままproject lockを解放しない。
- deadlock、永久待機、二重解放がない。
- エラーを握り潰さず、終了結果から原因を追跡できる。

注: Finalの永続spill・無界queueの容量設計は今回の対象外。既存の「Finalを捨てない」契約を弱めず、今回のShutdown完了境界を検証すること。

---

## 6. CODE-17：Notice Rust→IPC→UIの統合検証

### 6.1 先行調査

- Rust側Notice定義・labels、IPC command/event、Frontend受信処理、UI表示コンポーネントを追跡する。
- `crates/app-core/tests/notice_labels.rs` 等の既存67コード網羅テストを維持する。
- 現在のUIテスト構成とIPC mock/fixtureを確認し、既存方式に合わせる。

### 6.2 必須テスト

- 既知NoticeがRustからIPCを経由し、正しい見出し・説明・ユーザー対処として表示される。
- 複数Noticeの順序が保持される。
- 同一Noticeの二重配送ポリシーが明確で、意図しない重複表示がない。
- 未知Notice code/versionでもUIがクラッシュせず、安全なfallbackを表示する。
- 空文字・欠落optional field・不正なpayloadを安全に扱う。
- Notice本文にPCM、文字起こし本文、声紋、秘密値などを含めない。
- Rust側の新規Notice追加時にlabel網羅テストが失敗すること。
- UI側のレンダリング・dismiss・再表示の回帰テストを追加する。

### 6.3 受け入れ条件

Rust unit testだけで完了としない。IPC境界を通すintegration test、またはIPC契約を忠実に再現するUI testを用意し、最低1件はRustからUIまでのE2E相当経路を検証する。

---

## 7. CODE-19：永続化fault point網羅性

### 7.1 fault point台帳を作成

対象コードを走査し、次の列を持つ台帳を作成する。

| 項目 | 内容 |
|---|---|
| Subsystem | journal / DB backup / restore / PCM / emergency / marker / claim / shutdown |
| Operation | create / write / sync / rename / truncate / remove / reopen / verify / publish |
| Source location | ファイル・関数・境界 |
| Fault point name | 既存または追加する一意名 |
| Test mode | I/O error / crash simulation / child process kill |
| Expected invariant | 旧正常データ維持、PCM hash維持、claim ownership維持等 |
| Test | 対応するテスト名 |

### 7.2 必須条件

- 実際の永続化境界とfault point台帳が一致する。
- 重要境界の未注入箇所を追加する。
- fault point名は一意で安定し、テスト結果から障害位置を追跡できる。
- I/O失敗とcrash相当を区別する。panic catchだけを実プロセス強制終了の代替とみなさない。
- 本番ビルドでfault injectionが意図せず有効にならない。
- fault point追加による通常経路の性能・制御フローへの影響を最小化する。

---

## 8. CODE-20：子プロセス強制終了・再起動試験

### 8.1 目的

panic/catch_unwindではDropやプロセス終了時のOS挙動を正しく再現できない。重要な永続化・claim・marker・restore境界について、子プロセスを実際に終了させ、親プロセスから再起動後の状態を検証する。

### 8.2 必須試験候補

- DB restore-intentの各phase。
- Backup世代予約後、manifest公開前後。
- Prune claim取得後、削除前後。
- PCM journal write/sync/rename境界。
- emergency part統合後、元part削除前。
- active marker publish/remove境界。
- takeover claim取得・回収境界。
- Recorder partial PCM永続化境界。
- Actor shutdown中のfinalization境界。

すべてを一度に追加するのではなく、データ消失リスクの高い境界から優先する。ただし各CODE-03/05/06/11の受け入れに必要なケースは必須。

### 8.3 実装上の注意

- 子プロセスに明示的なtest modeとcrash pointを渡す。
- handshakeで対象phase到達を親へ通知する。
- 親が子をkillし、終了コード/終了理由を確認する。
- 親が同じデータディレクトリを再オープンし、recoveryを実行する。
- OS差を考慮し、WindowsではTerminateProcess相当、Unixではsignal等、実際のプロセス終了を使う。
- test temp directoryを使い、他テストやユーザーデータに触れない。
- 強制終了試験が環境制約で実行できない場合、代替テストを同等と称さず未完了として報告する。

### 8.4 受け入れ条件

再起動後に、旧正常状態または検証済み新状態のどちらかに揃う。両方を確定できない場合は元データを残し、DBやPCMを空・正常として扱わない。

---

## 9. CODE-21：Stress Workflowのレビューと実行

### 9.1 設定レビュー

- `.github/workflows` のstress/nightly workflowを確認する。
- workflow_dispatch / schedule / push等のtrigger、OS matrix、timeout、retry、倍率、test filterを確認する。
- 通常CIとstress CIの責務が分離されていること。
- 失敗時にseed、fault point、phase、期待値、実際の状態、OS、commit SHAを追跡できること。
- artifactに診断情報を残す。ただしPCM・文字起こし本文・秘密値等は保存しない。
- workflowが無効化されていないこと、必要な権限が最小であることを確認する。

### 9.2 実行

- まず対象ブランチのworkflow_dispatch等で実際に実行する。
- すべてのjob/stepの結果とartifactを確認する。
- test filterが意図したstress testを実際に選択していることをログで確認する。
- 成功したrun URL、run ID、commit SHA、OS matrix、実行日時を進捗ドキュメントに記録する。
- 失敗した場合はログから根本原因を特定し、修正後に同じ条件で再実行する。

### 9.3 受け入れ条件

設定ファイルが存在するだけでは完了ではない。少なくとも1回、今回の対象commitに対するStress Workflowの実行成功を確認する。環境・権限等で実行できない場合は未完了として明記し、通常CI成功で代替しない。

---

## 10. 実装順序と依存関係

1. 最新main・既存テスト・PR #25差分の再確認。
2. CODE-19のfault point台帳を先行作成し、CODE-03/05/06/11/20の必要境界を確定。
3. CODE-03（DB操作のmultiprocess競合）。
4. CODE-05（PCM永続化失敗マトリクス）。
5. CODE-06（Recorder lifecycle統合）。
6. CODE-11（Actor Shutdown統合）。
7. CODE-20（上記P0の重要境界を子プロセスで強制終了）。
8. CODE-17（Notice IPC/UI統合）。
9. CODE-21（Stress Workflow実行・修正）。
10. 全差分レビュー、全必須CI、PR作成、mainマージ。

依存関係により順番を変える場合は、理由を進捗ドキュメントに記録する。

## 11. 必須検証コマンド・CI

実際のリポジトリにあるworkflowとpackage scriptsを確認し、存在しないコマンドを推測で実行しない。少なくとも次のカテゴリを実行する。

- Rust formatting check
- Rust Clippy（workspace、CIと同じfeature/target条件）
- Rust workspace tests（通常セット）
- 対象crateの関連テストとmultiprocess integration tests
- no-network制約テスト（workflowで定義されている場合）
- Frontend typecheck
- Frontend unit/integration tests
- Frontend production build
- Linux CI
- Windows CI
- Stress Workflow（CODE-21）

CI失敗時はログを取得し、根本原因を修正してから差分レビューと再実行を行う。flaky testをretryだけで成功扱いしない。再現性のない失敗は原因と再現条件を報告する。

## 12. 差分コードレビューの必須観点

PR作成前に変更ファイルだけでなく呼び出し元・依存先も含めてレビューする。

- PCM/DB/編集データの所有権と削除順序
- atomicity、durability、directory sync、renameのOS差
- lock order、deadlock、lock poisoning、reentrancy
- process identity、PID再利用、stale claim判定
- worker spawn/join、panic、二重shutdown
- Final/Noticeの順序・欠落・重複
- integer overflow、範囲外・空データ・部分データ
- error propagationとcleanup failureの扱い
- public API/IPC schemaの互換性
- testの決定性、並列実行安全性、temp directory分離
- unused/dead code、過剰なclone/copy/alloc、通常経路の性能劣化
- ログにPCM・文字起こし本文・声紋・秘密値・不要な絶対パスが含まれないこと

重大な懸念をテストの追加だけで覆い隠さない。実装上の不変条件が崩れている場合は根本修正する。

## 13. ドキュメント更新

実装完了後、少なくとも以下を更新する。

- `docs/r22-r30-progress.md`: CODE-03/05/06/11/17/19/20/21の実装内容、テスト名、実行結果、未実施項目を反映。古い基準mainや古い「未着手」記述を残さない。
- `docs/r22-r30-code-only-backlog.md`: 完了根拠を追記するか、完了状態を明確にする。対象外項目を今回の完了に混ぜない。
- 本指示書: 実施結果とPR/CIリンクを追記するか、別の完了報告書から参照する。

成功したテスト名・workflow URL・run ID・commit SHAを具体的に記録する。「確認済み」「問題なし」だけの記述は禁止。

## 14. PR・マージ条件

PR本文に以下を含める。

- 対応CODE ID
- 変更概要と設計上の不変条件
- 追加テスト名と検証対象
- 実行したコマンド、OS、結果
- Stress Workflow URL/run ID
- 未実施・環境制約・残存リスク
- データ保全観点のレビュー結果

次のすべてを満たすまでマージ禁止。

- P0 CODE-03/05/06/11の受け入れ条件をすべて満たす。
- CODE-17/19/20/21を実行結果で確認できる。実行不能なものは明確に未完了とし、勝手に完了扱いしない。
- 必須Linux/Windows/Frontend CIが成功。
- Stress Workflowが対象commitで成功。
- 差分コードレビューで重大・高リスク指摘がゼロ。
- 進捗ドキュメントが実態と一致。
- PRのbaseが最新mainである。

マージ後はmainのHEAD、マージコミット、main push CIを再確認し、報告する。

---

## 15. 最終報告テンプレート

| ID | 実装 | テスト | CI/実行証跡 | 判定 |
|---|---|---|---|---|
| CODE-03 |  |  |  |  |
| CODE-05 |  |  |  |  |
| CODE-06 |  |  |  |  |
| CODE-11 |  |  |  |  |
| CODE-17 |  |  |  |  |
| CODE-19 |  |  |  |  |
| CODE-20 |  |  |  |  |
| CODE-21 |  |  |  |  |

最終報告には必ず次を含める。

- PR番号・URL・merge commit SHA
- マージ後main HEAD
- Linux/Windows/Frontend CIのrun URLと結果
- Stress Workflowのrun URLと結果
- 実行したテスト件数・対象crate
- 未実施テストと理由
- 残存リスク（なければ「なし」と断言できる根拠）
- PCM/DB/編集データの保全確認結果

**「コードを変更した」「CIが一部成功した」だけでは完了ではない。受け入れ条件を証拠付きで満たし、mainマージ後のCIまで確認して完了とする。**
