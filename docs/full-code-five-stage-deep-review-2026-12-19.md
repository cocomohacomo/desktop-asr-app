# 全コード5段階 Deep Review・統合リファクタ台帳（2026-12-19）

## 0. レビュー基準・範囲・結論

- Repository: `cocomohacomo/desktop-asr-app`
- Base: `main`
- Base commit: `6f50e887e420146b700d2c488ea57e7a1b39d493`（PR #110 マージ後）
- Tree inventory: 734 entries（658 blobs / 76 trees）
- 主な拡張子: Rust 163、TypeScript 235、TSX 55、CSS 45、Markdown 74、JSON 22
- 対象: Rust workspace、音声I/O・録音・再生、Actor/EventPump/ASR、永続化・復旧、Tauri境界、React UI、TS契約、CSS、CI/release/package、仕様・ADR・運用文書。
- 既存レビュー: PR #95、PR #109、PR #110、2026-12-19までの製品受け入れ・実機記録を照合。
- 現行コードで重点確認したファイル: `crates/audio/src/{capture,playback,recorder,journal}.rs`、`crates/app-core/src/{actor.rs,actor/recording.rs,recording.rs,recovery.rs}`、`crates/events/src/pump.rs`、`crates/vdoc/src/{recovery.rs,recovery_binding.rs}`、`apps/desktop/src/app/{AppShell.tsx,MainEditor.tsx,useDocumentSession.ts,useStreamVisuals.ts}`、`apps/desktop/src/backend/tauriBackend.ts`、`apps/desktop/src-tauri/src/lib.rs`、CI/release/package scripts、主要仕様・UI契約・配布文書。

**監査範囲に関する重要な注記:** Git tree全658ファイルを列挙・分類し、機能境界とリスク領域を横断してレビューした。一方、658ファイル全ての全行を逐語的に読了した、全関数を形式検証した、または全UI画面を実機操作したとは主張しない。生成型・第三者ライセンス・画像/アイコン等のバイナリは構成・生成元・利用境界を棚卸しし、実装判断は主要経路、状態遷移、既存テスト、過去の障害記録を重点確認した。今後の実装PRでは各項目の対象ファイルを全行レビューし、修正差分を独立レビューすること。Windows実機、実音声デバイス、電源断、長時間連続負荷、クリーンVMでの全配布形式は本レビュー中に再実行していない。

### 総合判定

- 自動CIの直近確認: PR #109のコードを含むmain親コミット `2dcb677` のCI run #1075は3ジョブ成功（Linux Rust / Windows Rust / Frontend）。PR #110は文書のみで、docsを除外するpaths-ignoreにより独立CIは起動していない。
- main基準SHAはPR #110マージ後の `6f50e887...`。#1075成功をこの新しいSHAの完全CI成功と読み替えない。
- 製品判定: 出荷可能とは判定しない。既存の実機記録に録音停止ハング、復旧データとUI時間軸の不整合、Loopback時間長不一致、配布モデル欠落が残る。実機PASS証跡が無い項目は未検証として扱う。
- PR #109のcapture worker予約とWSOLA rewind修正はコード/CI修正済み。ただしdriver hang耐性と実際の音響連続性は実機確認が必要。

### 優先度定義

- **P0**: 音声/本文の喪失、復旧不能、終了不能、配布物の必須機能欠落につながる。
- **P1**: 長時間利用・高負荷・UI同期・操作継続性・配布信頼性に重大な影響。
- **P2**: 保守性、拡張性、診断性、文書/CI品質の改善。
- **VERIFY**: コードから不具合を断定できず、実機・負荷計測・追加テストが必要。

---

## Stage 1: 関数・アルゴリズム・局所不変条件

### S1-001 録音停止・driver close・worker joinのdeadline保証（P0）
- 対象: `crates/audio/src/capture.rs`、`crates/audio/src/recorder.rs`、`crates/app-core/src/actor/recording.rs`、`crates/app-core/src/actor.rs`
- 確認事実: capture workerのopen/closeには10秒/3秒の待機上限とorphan registryがある。録音停止は別スレッドへ移された。一方、`CoreHandle::shutdown` はActor workerを無期限joinし、ActorのShutdown経路はrecording stop workerをjoinする。stop workerは`recorder.stop()`と`recognizer.finish()`を実行するため、依存先が戻らない場合の終了上限がコード上で一貫していない。
- 影響: アプリ終了時にActor shutdownが完了しない可能性。停止操作の応答と最終永続化完了の状態が分離されていないと、利用者が待機/強制終了を選ぶしかない。
- リファクタ: capture close、Recorder stop/join、ASR finish、Actor shutdownを別々のdeadline付きフェーズにする。各workerにcancel signalと終了状態を持たせ、timeout時は未完了handleを管理レジストリへ保持し、UIには保存済み境界と復旧可能性を返す。shutdown時のjoinを無期限にしない。
- 受入: driver/recognizerの永久待ちをfault injectionし、Stop・Close・Shutdownが規定時間内に応答。journalの永続境界を保持し、未完了worker数と状態を診断可能にする。
- 根拠: `actor.rs` の`CoreHandle::shutdown`と`Message::Shutdown`、`actor/recording.rs` の`finish_recording`。

### S1-002 Capture worker上限の命名と予約解放（P1）
- 対象: `crates/audio/src/capture.rs`
- 確認事実: `MAX_ORPHANS` は2だが、`ACTIVE_CAPTURE_WORKERS` は起動中・稼働中・停止中の全workerを計数する。意味上はorphan数の上限ではなくactive worker総数の上限。spawn失敗時は手動fetch_sub、worker終了時はRAII guardで減算する。
- リファクタ: `MAX_ACTIVE_CAPTURE_WORKERS` へ改名し、予約を専用Reservation型に集約。spawn失敗・panic・open error・timeout・close timeoutの全経路で同じDrop解放を使う。orphan数とactive数は別メトリクスにする。
- 受入: 競合openと各故障点を注入し、カウンターの過不足/上限超過がない。

### S1-003 Loopback synthetic silenceとframe accounting（P1）
- 対象: `capture.rs`、`recorder.rs`、`app-core/src/recording.rs`
- 確認事実: loopbackはwall-clock経過とemitted framesから無音補完する。実機記録AUD-DEVICE-05ではjournal約70秒に対しtimeline約3分の不一致がある。
- リファクタ: captured / persisted / device frames / dropped frames / synthetic silence frames / wall-clock elapsedを独立計数。停止要求を受けた時点で補完の終端を固定し、停止後の遅延イベントで音声長が伸びないようにする。
- 受入: 無音・連続音・デバイス切替・一時停止・停止遅延を含め、journal framesとdocument timeline endが定義誤差内で一致。

### S1-004 WSOLA loop wrap・speed/range変更の連続性（P1 / VERIFY）
- 対象: `crates/audio/src/playback.rs`
- 確認事実: PR #109でloop rewind cursorのmodulo処理と回帰テストを追加。CI成功。
- 残課題: 複数wrap、極短loop、連続speed変更、seek、range変更の組合せでpending inputとsource cursorの整合を確認する必要がある。
- リファクタ: marker付きPCMを使い、欠落/重複/逆行を検出するproperty testを追加。Rendered source rangeと実出力サンプルの対応を仕様化。
- 受入: 速度0.5〜5.0x、複数wrap、連続操作で位置単調性と音響連続性を検証。Windows実機のクリック/音切れも確認。

### S1-005 Journal/recovery frame境界の単一正本（P0）
- 対象: `audio/journal.rs`、`audio/recorder.rs`、`app-core/recording.rs`、`app-core/recovery.rs`、`vdoc/recovery_binding.rs`
- 確認事実: recovery bindingはsession/job/generation/revision/content epoch等を保持する。実機AUD-DEVICE-04では復旧通知後に音声が見えない、またはtimeline末尾が合わないケースが記録されている。
- リファクタ: 録音session identityと確定frame countをjournal manifestの唯一の正本にする。audio payload、gap sidecar、document snapshot、recovery bindingのcommit順序を明文化。復旧時はすべての長さ/ID/checksumを照合し、不一致は黙って補正せず隔離・診断する。
- 受入: 録音開始直後/長時間/停止中/各flush境界でkillを注入し、音声・本文・Chunk/Segment・timelineの整合性を検証。

### S1-006 入力値・サイズ・算術境界の統一検査（P2）
- 対象: `domain`、`audio`、`vdoc`、契約境界
- リファクタ: 外部値のsample rate/channels/frame count/duration/ZIP entry size/JSON depthを境界で検証し、checked arithmeticを統一。usize/u64変換不能を黙って0へ置換しない。
- 受入: 0、最大値、overflow直前、破損ZIP、巨大配列のproperty/fuzz test。

---

## Stage 2: アーキテクチャ・データフロー・並行性

### S2-001 Actor shutdownの依存worker待機グラフ（P0）
- 対象: `crates/app-core/src/actor.rs`、`actor/recording.rs`、ASR adapter、voiceprint、save workers
- 確認事実: Actorはrecording_stops、feed_workers、save_workers等を管理。Shutdownで停止/終了待ちが連鎖する。
- リファクタ: worker種別ごとの所有権・キャンセル・deadline・終了結果を明文化したShutdownCoordinatorを導入。依存順序（新規入力停止→producer停止→Final drain→journal flush→保存/marker cleanup→Actor exit）を状態機械として表す。
- 受入: 任意workerのhang/panic/send failureを注入し、終了処理がboundedであり、未完了データをrecovery候補として残す。

### S2-002 EventPumpとActor ASR laneのbackpressure end-to-end（P1）
- 対象: `crates/events/src/pump.rs`、`crates/app-core/src/actor.rs`、ASR adapter
- 確認事実: EventPumpは件数/概算bytes上限、shutdown時の待機上限、pending統計を持つ。Actor側もASR wakeを1件に集約し、resident/spilledを管理する設計。
- リファクタ: 上流pump・Actor lane・journal spillを一つの容量/遅延SLOで可視化。概算bytesとRSSを混同しない。spill replay中のdisk full/corruption/shutdown semanticsを契約化。
- 受入: 低速subscriber、Final storm、disk full、journal read failure、shutdown同時発生でFinal順序/件数/メモリ上限を検証。

### S2-003 UI subscription lifecycleと初期snapshot競合（P1）
- 対象: `tauriBackend.ts`、`useDocumentSession.ts`、`useStreamVisuals.ts`、Tauri commands
- 確認事実: Tauri backendはlistenの非同期登録とactive flag/unlistenを個別に実装。useStreamStoreはeffect内で購読を開始し、dispose時にRAFをcancelする。
- リファクタ: subscribe状態をpending/ready/failed/closedで表現し、初期snapshotと購読開始の順序をCore APIで保証。遅延resolve後のunmount、登録失敗、再購読、二重イベントを共通hookで処理。
- 受入: subscribe登録を遅延/失敗させ、snapshot直後のevent、StrictMode mount/unmount、window closeを制御したテスト。

### S2-004 Tauri command境界とファイルアクセス権限（P1 / VERIFY）
- 対象: `apps/desktop/src-tauri/src/lib.rs`、capabilities、export_file、launch_files
- リファクタ: commandごとにパス入力の由来・許可範囲・正規化・symlink扱い・TOCTOU対策を表にする。export grantは選択済みパスと書込み対象の同一性を検証。ログに本文/音声/声紋/秘密パスを出さない。
- 受入: 任意パス、親ディレクトリ遡及、symlink、相対パス、二重エンコード、並行書換えをテスト。

### S2-005 Contract Rust/TS generated code drift（P2）
- 対象: `crates/contract`、`packages/contract-ts/src/generated`、mock backend
- リファクタ: contract versionと生成元/生成コマンドを明記し、CIで生成差分ゼロを検査。optional/null/unknown enum/整数範囲の互換性方針を定義。
- 受入: Rust契約変更だけでTS生成漏れを検知し、MockとTauri backendの振る舞いが一致。

### S2-006 App DB / vdoc / journalのtransaction境界（P1）
- 対象: `store`、`vdoc`、`app-core/backup.rs`、`db_backup.rs`
- リファクタ: プロジェクト文書とアプリ管理DB、録音journal、編集journalの独立した耐久性と復旧順序をADRへ記載。複数ファイル更新を単一transactionに見せない。
- 受入: DB backup/restore、vdoc atomic replace、journal recoveryを横断するkill matrix。

---

## Stage 3: UI・UX・アクセシビリティ・ライフサイクル

### S3-001 録音停止/復旧状態のUI state machine（P0）
- 対象: `AppShell.tsx`、`MainEditor.tsx`、`useDocumentSession.ts`、StatusBar/RecoverySummary
- リファクタ: recording idle/starting/recording/stopping/finalizing/recoverable/recovery-required/failedをCore契約とUIで一致させる。Stop要求受理を録音終了と表示しない。capturedUntilとpersistedUntilを常に別表示。
- 受入: driver timeout、partial persistence、crash recoveryで誤った「保存済み」「停止済み」表示がない。

### S3-002 IME compositionとASR Final/Undoの排他・順序（P1）
- 対象: `MainEditor.tsx`、`editKeyPolicy.ts`、`useDocumentSession.ts`、editing commands
- 確認事実: MainEditorはcompositionstart時の再生停止等を扱うが、IME composition全体と外部ASR更新の順序保証は別途必要。
- リファクタ: composition session ID、document revision、selection anchorを保持し、composition中に到着した外部patchをqueue/mergeする。Undo transactionの境界を明確化。
- 受入: Windows Microsoft IMEで変換中にFinal複数件、Undo/Redo、話者更新、選択移動を組み合わせ、入力消失・二重適用・caret driftがない。

### S3-003 長文書Editorの仮想化とselector境界（P1）
- 対象: `MainEditor.tsx`、Timeline、Transcript components、projection hooks
- リファクタ: 1万/5万/10万Segmentでrender count、React commit、IPC payload、heap、input latencyを測定。必要箇所のみwindowing/virtualization、selector購読、memo boundaryを導入。全件再計算を無条件に増やさない。
- 受入: p50/p95 input latency、scroll frame、heap baselineをOS/PC条件付きで固定。

### S3-004 UI状態の重複と画面責務分割（P2）
- 対象: `AppShell.tsx`、`MainEditor.tsx`、components、hooks
- リファクタ: navigation/dialog/file picker/save/close flowとeditor interactionをfeature hookへ分離。Core authoritative stateとUI-only ephemeral stateを型で区別。巨大コンポーネントの分割は状態所有権を変えず段階実施。
- 受入: feature単位テストを追加し、UI refactorでcommand/event sequenceが変わらない。

### S3-005 アクセシビリティ・キーボード・DPI（P2 / VERIFY）
- 対象: `apps/desktop/src/components`、CSS、native window
- リファクタ: focus return、aria-live、keyboard-only、screen reader、tooltip focus/touch、色以外の状態表現、125/150/200% DPIを共通チェックリストにする。
- 受入: 実機/自動検査で主要画面のtab順、focus trap、拡大表示、コントラストを記録。

---

## Stage 4: セキュリティ・性能・テスト・CI・配布

### S4-001 ASR必須モデルのrelease artifact完全性（P0/P1）
- 対象: `tools/package/stage-asr.ps1`、`stage-asr.sh`、`pack-portable*.ps1/sh`、`release.yml`、Tauri resource lookup
- 確認事実: PowerShell stagingはRepo指定時にkana_kanji.tsvとNOTICEを必須化する。一方、Repo省略時はseibunkaモデルを必須化しない。portable packは既存ASR directoryをコピーし、DLL存在を検査するが、ZIP内の全機能manifest検査を独立には行わない。過去のDIST-DEVICE-01では配布物からかな漢字表が欠落。
- リファクタ: 必須/任意モデルを機能別manifestに一元化し、stagingとreleaseで同じvalidatorを実行。各ZIP/MSI/NSISを展開し、ファイル名・サイズ・SHA256・モデルavailabilityを照合。Repo未指定時に機能縮退を許すなら明示的にfail/feature-disabledのどちらかを選ぶ。
- 受入: Release生成物の全形式をclean Windows VMで展開/インストールし、ASR機能と正文化状態を確認。manifestとartifact SHAを保存。

### S4-002 CI docs-only経路の欠落（P2）
- 対象: `.github/workflows/ci.yml`
- 確認事実: workflowのpaths-ignoreでMarkdown/docs変更は通常CI対象外。PR #110も文書のみで独立CIが起動していない。
- リファクタ: docs-only lint workflowを追加（相対リンク、必須見出し、ID重複、SHA/PR参照の鮮度、受入台帳status）。コードCIは必要な変更のみ起動。
- 受入: docs-only PRでlintが必ず走る。

### S4-003 実機FAILをCI fault injectionへ移植（P1）
- 対象: `stress.yml`、`audio`、`app-core`、E2E
- リファクタ: AUD-DEVICE-01/04/05を再現するdriver stall、kill-at-flush、loopback silence、device unplug、disk full、slow subscriberシナリオを自動化。実機固有部分は別release gateで証跡を管理。
- 受入: 各障害に再現可能なtest ID、期待状態、ログ、artifact SHAがある。

### S4-004 性能・メモリの定量SLO（P1）
- 対象: Actor/EventPump、ASR、Editor、Timeline、save/recovery
- リファクタ: p50/p95/p99 latency、RSS、allocation、pending bytes、save time、recovery timeを固定環境で測定。queueの概算bytesと実RSSを別メトリクスにする。
- 受入: 代表的な1万Segmentと上限規模の5万/10万Segmentで回帰閾値を定義し、nightly/CIで比較。

### S4-005 Supply-chain・依存更新・配布再現性（P2）
- 対象: Cargo/pnpm lock、GitHub Actions、ASR DLL/ONNX runtime
- リファクタ: Action SHA pinning方針、依存脆弱性監査、SBOM、third-party notices、release provenance、署名/未署名方針を文書化。
- 受入: 同じtagから再現可能なartifact metadataと依存一覧を出力。

### S4-006 Tauri/WebView2/未署名インストール行列（P1 / VERIFY）
- 対象: `release.yml`、`distribution.md`、installer/portable
- リファクタ: WebView2あり/なし、ネットワークあり/なし、SmartScreen/Zone.Identifier、旧版上書き、アンインストール、portableをテスト行列化。
- 受入: clean VMの各条件で起動・データ保持・ユーザー案内が期待どおり。

---

## Stage 5: ドキュメント・仕様・ADR・運用・製品整合性

### S5-001 受け入れ台帳の記述と実機FAILの同期（P0）
- 対象: `product-acceptance-2026-12-19.md`、`cursor-remaining-verification-2026-12-19.md`、実機verification plan
- 確認事実: product acceptance文書は「致命・高を是正、再試験待ち」と記載する一方、別の記録にはAUD-DEVICE-01/04/05等のFAILが残る。文書ごとに集計と判定が分散し、最新mainのPASSと過去実機FAILの関係が読みにくい。
- リファクタ: 単一台帳を正本化し、各項目に test ID / severity / status（PASS/FAIL/BLOCKED/NOT RUN）/ environment / tested SHA / artifact SHA / evidence / fix PR / retest SHAを持たせる。
- 受入: P0/P1 FAILが0件で、すべてのPASSに対象SHAと証跡があるまで出荷判定をPASSにしない。

### S5-002 レビュー文書の基準SHAと修正状態の鮮度（P1）
- 対象: PR #95、PR #109、PR #110、各core/UI/product review文書
- 確認事実: 過去のレビューは古い基準SHAを持ち、現行mainには複数の修正が入っている。PR #95はbase SHAが古いDraftのままOpen。
- リファクタ: 旧レビューは履歴として残し、現行の統合台帳に superseded / fixed-unverified / fixed-verified / open を付ける。古いDraft PRは差分の再base/reviewを行うまで統合候補にしない。
- 受入: 同一指摘の重複IDをなくし、現行main SHAで全statusを追跡。

### S5-003 仕様・UI契約・実装の乖離（P1）
- 対象: `basic-specification.md`、`ui-state-contract.md`、`implementation-code-plan.md`、Rust contract、TS generated
- 確認事実: UI状態契約自身に「初版/レビュー待ち」「契約へ追加提案」「対応機能実装時に追加」等の履歴記述が残る。基本仕様、UI契約、実装済み型、Mockのどれが正本かを変更単位で追跡しづらい。
- リファクタ: 仕様要求ID→Contract型/Command/Event→UI screen→test IDのtraceability matrixを生成・維持。採用済み提案と未採用提案を分離し、古い提案を現行仕様のように読ませない。
- 受入: 主要な録音・復旧・保存・編集・再認識・配布要件にtraceabilityがある。

### S5-004 製品識別・配布・運用文書の単一契約（P2）
- 対象: README、distribution、release plan、Tauri config、package scripts
- リファクタ: 製品名VDoc Studio、開発名desktop-asr-app、実行ファイル、bundle ID、データパス、ASR配置、WebView2、署名方針を一つのrelease contractで管理。
- 受入: README/配布ページ/installer/portable manifestが一致。

### S5-005 docs freshnessと変更管理（P2）
- 対象: docs全域、CI
- リファクタ: 文書front matterにowner、status、baseline SHA、last verified、OS scopeを持たせる。リンク切れ、古いPR番号、重複ID、基準SHAの陳腐化をlint。
- 受入: docs-only CIで検知し、履歴資料はarchiveラベルで除外可能。

---

## 6. 統合リファクタバックログ（実装順）

| 順 | 優先 | ID | 実装単位 | 完了条件 |
|---:|---|---|---|---|
| 1 | P0 | S1-001/S2-001/S3-001 | Stop/Shutdown coordinator、deadline、部分成功状態 | driver hang時もStop/Exit bounded、journal保全 |
| 2 | P0 | S1-005/S2-006 | journal/recovery commit境界統一 | crash matrixで音声/本文/timeline一致 |
| 3 | P0/P1 | S4-001 | model manifest + artifact validator | 全配布形式の内容/availability一致 |
| 4 | P0 | S5-001 | 単一実機受け入れ台帳 | P0/P1 FAILゼロ、証跡付き |
| 5 | P1 | S1-003 | Loopback frame accounting | journalとtimelineの長さ一致 |
| 6 | P1 | S2-002/S4-003/S4-004 | EventPump/Actor負荷・故障注入 | memory/latency/orderのSLO達成 |
| 7 | P1 | S2-003/S3-002 | UI subscription lifecycle + IME state machine | race/IME/ASR回帰ゼロ |
| 8 | P1 | S3-003 | 長文書Editor計測と仮想化 | p95応答・heap基準達成 |
| 9 | P1 | S1-004/S4-006 | WSOLA実機検証とWindows配布行列 | 音響/installer/WebView2合格 |
| 10 | P2 | S1-002/S2-005 | worker予約整理・契約生成CI | RAII一貫、生成差分ゼロ |
| 11 | P2 | S3-004/S3-005 | UI責務分割・アクセシビリティ | 回帰/キーボード/DPI確認 |
| 12 | P2 | S4-002/S4-005/S5-002..005 | docs CI・SBOM・文書traceability | docs/release情報の鮮度保証 |

## 7. 実装PRの必須手順

1. 対象IDに対応する再現テスト/fault injectionを先に追加する。実機限定なら再現手順と環境情報を台帳に固定。
2. 変更前に関連関数・呼び出し元/先・スレッド所有権・UIイベント購読・契約・仕様を横断して読む。
3. 実装後、Stage 1（関数）→Stage 2（アーキテクチャ）→Stage 3（UI wiring）→Stage 4（テスト/CI/配布）→Stage 5（文書）の順に再レビュー。
4. 同じhead SHAでLinux Rust、Windows Rust、Frontendを確認。docs-onlyはdocs lintを必須化。
5. 変更差分だけでなく、関連する既存テストと障害パターンを再実行。CI失敗時は原因を直してから再投入。
6. PR本文に修正ID、根本原因、テスト名、残る実機確認を記録。P0/P1の実機FAILはPASS証跡なしに閉じない。
7. マージ後にmain SHAとCI結果を台帳へ反映。

## 8. このレビューで確認した根拠ファイル

- `crates/audio/src/capture.rs`、`playback.rs`、`recorder.rs`、`journal.rs`
- `crates/app-core/src/actor.rs`、`actor/recording.rs`、`recording.rs`、`recovery.rs`
- `crates/events/src/pump.rs`
- `crates/vdoc/src/recovery.rs`、`recovery_binding.rs`
- `apps/desktop/src/app/AppShell.tsx`、`MainEditor.tsx`、`useDocumentSession.ts`、`useStreamVisuals.ts`
- `apps/desktop/src/backend/tauriBackend.ts`
- `apps/desktop/src-tauri/src/lib.rs`、capabilities、Tauri configuration
- `.github/workflows/ci.yml`、`release.yml`、`stress.yml`
- `tools/package/stage-asr.ps1`、`stage-asr.sh`、`pack-portable.ps1`、`pack-portable-windows.sh`
- `README.md`、`docs/basic-specification.md`、`docs/ui-state-contract.md`、`docs/implementation-roadmap.md`、`docs/distribution.md`、`docs/product-acceptance-2026-12-19.md`

## 9. 未実施・別途必要な検証

- Windows実機での録音停止/再開/デバイス切断/Loopback無音/長時間録音。
- 録音中・停止中・flush中・保存中の強制終了と電源断相当の復旧。
- 生成したNSIS/MSI/portable ZIPをclean VMで検証し、ASRモデルmanifestを照合。
- 長文書/長時間ASRのRSS・CPU・p95入力遅延を測定。
- スクリーンリーダー、キーボードのみ、DPI/複数モニターの実機確認。

**結論:** これはmain `6f50e887...` を基準にした全tree棚卸しと、主要実装経路を中心とした5段階統合レビューである。P0/P1の未解決・未検証項目が残る。最初の実装対象はS1-001/S2-001の停止・終了処理と、S1-005の復旧境界であり、配布manifest検査を並行する。

---

## 10. 実装進捗（2026-12-19）

| Review ID | 状態 | 対応 |
|---|---|---|
| S1-001 / S2-001 | **一部修正・未検証** | PR #112で `CoreHandle::shutdown` 呼び出し側の待機を30秒に制限。Actor内部のworker join、Recorder/Recognizerのキャンセル・deadline状態機械は未完了。 |
| S1-002 | **修正・CI待ち** | PR #112で `MAX_ORPHANS` を実態に合う `MAX_ACTIVE_CAPTURE_WORKERS` に改名。 |
| S4-001 | **一部修正・CI待ち** | PR #112でWindows Portable ZIPの最終生成時に日本語モデル、正文化辞書、NOTICE、話者モデルを検証。MSI/NSISを含む全形式の展開検証とclean VM起動は未実施。 |
| S1-005 / S2-006 | **未着手** | journal manifestを唯一の正本にするcommit/recovery境界とcrash matrixが必要。 |
| S1-003 / S2-002 / S2-003 / S3-002 / S3-003 | **未着手** | Loopback frame accounting、ASR backpressure stress、UI購読初期化競合、IME順序、長文書性能を次の実装単位とする。 |
| S5-001 | **未着手** | 実機受け入れの単一台帳を作り、過去FAILを再試験証跡と紐付ける。 |

PR #112 head: `4c312b93807deb6b6a1b8bb0f4f6cc907734d359`。CI run #1078は起動済みだが、この記録時点では実行中でありPASSとは扱わない。実機driver hang、強制終了、clean VM配布検証は未実施。

---

## 11. 全項目の対応状況（2026-12-19・第 2 回）

§10 の後に、全 ID を一つずつ処理した。「修正」はコードと自動テストの変更、「VERIFY」は実機または別環境での確認が要るもの。実機の判定は `acceptance-ledger.md` だけで行う。

| ID | 状態 | 対応 |
|---|---|---|
| S1-001 / S2-001 | 修正・実機待ち | Actor の終了処理に全体 20 秒の期限（`join_workers_by`）。音声の読み込み・録音の停止・保存の順に期限まで待ち、過ぎたものは手放す。録音の停止が間に合わなければ占有印を残して次の起動で復旧できるようにする。状態欄は停止が 8 秒を超えたら「書き込み済み・終了しても復旧できる」と表示。PR #112 の呼び出し側 30 秒の上限と二重になる |
| S1-002 | 修正 | 取り込みワーカーの枠を RAII の予約（`CaptureWorkerReservation`）に。スレッドの起動失敗・panic でも枠が戻る。テストあり |
| S1-003 | 修正・実機待ち | ループバックの無音の埋めは壁時計の期待値から余裕を引いた分まで、2 倍の余裕を超えたときだけ。停止後は埋めない。デバイスのフレームと埋めたフレームを数え、閉じるときに記録 |
| S1-004 | 修正 | 速度・範囲・シーク後の最初のグレインがフェードインしていた（約 15 ms の欠け）のを直した。値＝フレーム番号の読み手で、操作を混ぜても位置が連続することを試験（修正を外すと失敗することを確認） |
| S1-005 | 修正 | 復旧を開く直前にジャーナルを読み直し、検査時と長さが違えば開かない。ADR-0010 |
| S1-006 | 修正 | ジャーナルの結合で読み飛ばす量の掛け算と範囲を検査し、範囲外は形式エラー |
| S2-002 | VERIFY | EventPump と ASR レーンの上限は既存のテストで守っている。実機での長時間の負荷試験は受け入れ台帳の PERF 項目で行う |
| S2-003 | 修正 | チャンネルの購読を一つの状態機械（`channelSubscription`）に。古い世代の通知を捨て、遅れて届いた登録は閉じ、3 回まで再試行。失敗は Notice `subscriptionFailed` |
| S2-004 | 修正 | 書き出しの許可と `path_exists`・`directory_writable` は絶対パスだけ。書き出しはフォルダを拒み、一時ファイルは新規作成で作る |
| S2-005 | 対応済み | 契約の Rust/TS の一致は既存の契約テストで検査している（変更なし） |
| S2-006 | 修正（文書） | 書き込み先ごとの確定点と復旧の順序を ADR-0010 にまとめた。二相の確定は理由を書いて見送り |
| S3-001 | 修正 | S1-001 の状態欄の表示。テストあり |
| S3-002 | 修正 | IME の変換を始めた時点の範囲と版で書く。間に ASR の Final が入ってもコアが版の差を詰める |
| S3-003 | VERIFY | 1 万発話の編集は中央値 36 ms（実機）。10 万発話（405 ms）は既知の制約として台帳に記録。仮想化は想定の文書量を超える要件が出たら行う |
| S3-004 | 見送り | 画面の分割は挙動が変わらない整理で、仕上げの段階では危険の方が大きい。次の大きな変更の前に行う |
| S3-005 | VERIFY | スクリーンリーダー・キーボードのみ・DPI は実機の項目（台帳 UI-DEVICE） |
| S4-001 | 修正・Release 待ち | 同梱物の一覧を `asr-files.txt` 一つに（`!` 必須・`=` 照合だけ）。`check-asr-bundle.mjs` でステージ・ZIP・MSI・NSIS を検査し、Release で manifest を記録・比較。PR #112 の手書きの一覧を置き換えた |
| S4-002 | 修正 | 文書だけの変更でも `docs.yml` が相対リンクと検査の道具を試す。CI の構文検査はスクリプトごとに回す（`bash -n a b` は最初の 1 つしか見ていなかった） |
| S4-003 | VERIFY | 実機 FAIL の原因はそれぞれ単体テストにした（7b754e8・本回）。デバイスの故障の注入は実機の試験表で行う |
| S4-004 | VERIFY | 性能の目安は台帳に記録（1 万発話 36 ms）。数値の SLO は実機の測定が揃ってから決める |
| S4-005 | 対応済み | 依存は `--locked`、モデルは SHA-256 で固定、第三者表記は CI で照合。署名は未署名の配布として既知の制約 |
| S4-006 | VERIFY | クリーンな VM での起動は台帳 DIST-DEVICE で行う |
| S5-001 | 修正 | `acceptance-ledger.md` を正本とした。Windows 実機の FAIL を是正コミットと再試験の手順に結び付けた |
| S5-002 | 修正 | この節で基準（本回のコミット）と各 ID の状態を更新した。§10 の「未着手」はこの節で置き換える |
| S5-003 | 対応済み | 契約の変更はない。状態欄の表示と Notice `subscriptionFailed` は UI の内部の表示 |
| S5-004 | 対応済み | 製品名 VDoc Studio・開発名・識別子の扱いは `distribution.md` のとおり。同梱物の契約は `asr-files.txt` |
| S5-005 | 修正 | `check-docs.mjs` を CI に入れ、リンク切れを検出する |

残る作業は実機だけ: Release を main で作り、`claude-cli-windows-retest-2026-12-19.md` の手順で是正済みの FAIL を再試験し、台帳を更新する。
