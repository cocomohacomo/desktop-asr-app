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


---

## 12. 現行 main 再監査（2026-12-20・第3回）

### 12.1 監査基準と対象範囲

- 基準ブランチ: `main`
- 基準 commit: `d471eabad463718bb02efbc9235934c17b2ce912`
- 前回第2回のレビュー更新 commit `219bbc65a3da1636d9b9862861269ea062a0ccc5` から30 commit進行、compare上91ファイルに変更。
- 現行 Git tree: 756 entries / 680 blobs。拡張子別: Rust 164、TypeScript 244、TSX 58、CSS 47、Markdown 77、JSON 22、YAML/YML 6、PowerShell 2、Shell 6、MJS 8、その他。
- 対象境界: Rust workspace全crate、Tauri command/capability、React/TypeScript/CSS、Rust↔TS契約、録音・再生・ASR・journal/recovery・DB/backup、辞書CSV/グリッド、CI/Stress/Release、配布manifest、仕様・ADR・運用・受け入れ台帳。
- 今回重点再読: `actor.rs`、`actor/{recording,batch,edit_journal}.rs`、`audio/{capture,recorder,journal,playback}.rs`、`events/pump.rs`、`dictionary_csv.rs`、`export_file.rs`、`channelSubscription.ts`、`useDocumentSession.ts`、`dictionaryCsv.ts`、`dictionaryGrid.ts`、`DictionaryBulkGrid.tsx`、`check-asr-bundle.mjs`、CI/Docs/Release workflow、acceptance ledger、ADR-0010。
- 680 blobsを全て列挙・分類し、変更差分91ファイルを棚卸しした。ただし680ファイルの全行を逐語的に読んだとは主張しない。未変更の低リスク画面・スタイル・生成物・第三者資産は全行再読の対象外。以下はコード根拠を確認できた指摘と、追加計測/実機が必要なリスクを分けて記録する。

### 12.2 現行CI・受け入れ状況

- 現行main SHA `d471eab` のCI run #1103（run ID `50578390132`）はLinux Rust・Windows Rust・Frontendの3 jobすべて成功。現行SHAのCIはPASS。
- main branchのDocs workflow直近成功は親SHA `cbd0a4609e920bc386a2c3845b6ca8c2513203e4` のrun（ID `50552306568`）。PR #115のレビュー文書SHA `4d40546ac0642ad2fe8b9d1ef5d4cb83f1784fd0` に対するDocs run（ID `50578724032`）も成功。現行main SHAそのもののDocs runではないため、区別して記録する。
- PR #112はmainへマージ済み。30秒の呼び出し側待機、Actor内部20秒のworker待機、capture worker名の修正、portable ZIP検査は取り込まれた。ただし下記R1-001に示す期限外の同期joinが残るため、終了処理全体のbounded保証は未完了。
- `docs/acceptance-ledger.md` の実機PASSは主にRelease SHA `bf83387` と成果物SHAに紐付く履歴証跡である。現行main SHA `d471eab` の実機PASSではない。台帳自身も「古いSHAのPASSを新しいmainのPASSと読み替えない」と定義している。現行SHAでの再試験が無い項目は未検証として扱う。

### Stage 1: 関数・アルゴリズム・局所不変条件

#### R1-001 終了deadlineより前に無期限joinが残る（P0・未解決）

- 根拠: `crates/app-core/src/actor.rs` のShutdown経路は `wait_for_edit_journal()` と `batch_on_exit()` を呼んだ後に `SHUTDOWN_JOIN_BUDGET` のdeadlineを作る。前者 `crates/app-core/src/actor/edit_journal.rs::wait_for_edit_journal` は `writer.join()`、後者 `crates/app-core/src/actor/batch.rs::batch_on_exit` はbatch workerの `handle.join()` を直接実行する。
- 根本原因: 期限管理がfeed/recording/save workerに局所導入され、終了経路の全joinを統一的に包んでいない。deadline開始前の同期joinが残るため、20秒/30秒の上限は全体保証ではない。
- 影響: 編集journal writerまたはbatch workerがI/O/外部処理で戻らない場合、Actorはdeadline設定前に停止し、Tauri側の30秒待機もActor終了を保証しない。ユーザー操作上はアプリ終了が再びハングし得る。
- リファクタ: ShutdownCoordinatorに単一deadlineを渡し、編集journal・batch・feed・recording stop・saveの全workerを同じ管理表に登録する。期限前に必要なdurable checkpointを行い、期限後はhandleをdetachしてmarker/recovery候補を残す。終了経路に通常の `join()` を直接書けない設計にする。
- 受入: edit journal write、batch operation、recognizer、driver、saveの各workerを個別に永久待ちさせるfault injectionを行い、Stop/Exit応答が規定時間以内で、回復可能な印と最後の確定境界が残ること。timeout経路で本文/録音データを成功扱いしない。

#### R1-002 録音停止worker起動失敗時にRecognizer::finishを同期実行（P1）

- 根拠: `crates/app-core/src/actor/recording.rs::finish_recording`。thread spawn成功時は別workerでrecorder.stopとrecognizer.finishを実行するが、spawn失敗分岐ではfallbackとして `recognizer.finish()` をActor thread上で直接呼ぶ。
- 影響: OS thread作成失敗という低頻度経路で、通常は非同期化したnative recognizerの終了待ちがActor threadに戻り、終了deadlineの設計を迂回する。finishがdriver/engine内部で停止した場合、Actor mailboxも停止する。
- リファクタ: spawn失敗時は同期finishへフォールバックせず、キャンセル要求・journal marker保持・失敗Notice/診断状態へ遷移する。可能なら既存worker poolまたは専用終了executorへ委譲する。
- 受入: thread spawn failureを注入し、Actor threadがfinish完了を待たないこと、Final delivery barrierを完了扱いしないこと、復旧候補が残ることを検証。

#### R1-003 Mock CSV parserとCore CSV validatorの意味差（P2）

- 根拠: `crates/app-core/src/dictionary_csv.rs::parse` は `store::check_term` を実行し、16 MiB上限、Termの意味検証を持つ。一方 `apps/desktop/src/app/dictionaryCsv.ts::parseCsvTerms` はMock用の写しだが、同じTerm検証とファイルサイズ境界を実装していない。
- 影響: Mock backendでは受理される語が実Coreでは拒否される可能性があり、Frontend単体試験が実バックエンドの入力契約を過大評価する。エラー行番号・制約の差もUI挙動の差になる。
- リファクタ: Rust parserを契約正本とし、共通fixture corpus（valid/invalid/境界/UTF-16/引用符/重複/boost/alias）をTS MockとRust testで共有する。Mockが完全再現できない制約は明示し、Core validationの結果をUIに表示する。
- 受入: 同一fixtureでRustとMockの受理/拒否・正規化結果が一致。16 MiB境界、term/reading/alias/category/boostの不正値を網羅。

#### R1-004 辞書グリッドの事前検査がCoreの全検証を再現しない（P2）

- 根拠: `apps/desktop/src/app/dictionaryGrid.ts::rowProblems` は空欄・重複・用語と同じaliasを検査するが、Coreの `store::check_term` が検査する読み・語長・文字種・alias等の全条件は検査しない。
- 影響: UI上は問題なしに見える行が保存時にCoreで拒否される可能性がある。致命的なデータ損失ではないが、大量貼り付け時に修正箇所の特定が遅れる。
- リファクタ: 契約にvalidation issue code/row indexを含め、CoreとUIが同じvalidator結果を表示する。クライアント事前検査は利便性用、最終判定はCoreという責務を明示する。
- 受入: 不正な読み・重複alias・上限超過・空用語などの一括貼り付けで行単位エラーが一致。

### Stage 2: アーキテクチャ・データフロー・並行性

#### R2-001 Shutdown worker所有権が複数機能に分散（P0・R1-001と統合対応）

- 根拠: actor本体の `feed_workers` / `recording_stops` / `save_workers`、編集journal writer、batch running handleが別々に所有される。終了期限とjoin方法も別実装。
- 影響: 新しいworkerを追加した際に期限管理への登録漏れが起こりやすく、今回の期限外joinが再発しやすい。
- リファクタ: WorkerKind、deadline、cancel signal、durable boundary、completion outcomeを持つ共通WorkerRegistry/ShutdownCoordinatorへ段階統合。worker開始APIで必ずregistryへ登録し、終了時にRAIIで完了を通知する。
- 受入: Worker種別一覧とShutdown順序のテストがあり、未登録workerを追加できない構造的ガードを用意。

#### R2-002 ASR EventPump→Actor laneの容量指標は概算値と実RSSを区別（P1・継続VERIFY）

- 根拠: `actor.rs` の `AsrPipelineStats` はEventPumpとActor mailboxのpending件数/概算payload bytesを合算する際、handoff中の最大1件重複とallocator RSSではないことを明記している。Actor laneはresident/spilledを分け、Finalのspill/replay順序を管理する。
- 評価: 設計上の計測意味は前進したが、概算byte上限はプロセスRSSの上限を保証しない。journal spill、disk full、slow subscriber、shutdown同時発生の長時間実測が必要。
- リファクタ: resident payload・allocator RSS・journal disk bytes・oldest pending age・replay lagを別メトリクスとして記録し、容量/遅延SLOを設定する。
- 受入: Final stormと低速subscriberを長時間実行し、順序・欠落ゼロ、RSS上限、disk full時の回復動作を計測。

#### R2-003 channelSubscriptionの世代管理は導入済み、timer/失敗回復の境界テストを拡張（P2）

- 根拠: `apps/desktop/src/backend/channelSubscription.ts` はpending/ready/failed/closed、generation、遅延登録後のclose、再試行を実装し、対応testを追加している。
- 残課題: retry timer自体の取消しは保持していない。closed guardにより後続attemptは行わないが、unmount後もtimer callbackが起動する。現状は短い不要callbackでありP2。
- リファクタ: timer handleを保持してdispose時にclearし、open rejectとclose競合、close失敗、onState例外、連続mount/unmountをテストする。
- 受入: dispose後にtimer/open/handlerが実行されず、旧generationの通知が一切UIへ届かない。

#### R2-004 Tauri export grantのパス安全性は改善済み、symlink/TOCTOUは未検証（P1・VERIFY）

- 根拠: `apps/desktop/src-tauri/src/export_file.rs` は絶対パスかつ完全一致の一回限りgrant、相対パス拒否、一時ファイルcreate_new、ファイルsync後のrenameを実装。
- 残課題: 親ディレクトリ差し替え、保存先symlink、並行rename、Windowsで既存ファイルを置換する際の原子性を網羅する試験は今回確認できていない。
- リファクタ: OS別にsymlink/TOCTOU/既存ファイル置換のテストを追加し、親dir handle相当の安全策またはパス再検証を検討。
- 受入: Windows/Linuxで既存ファイル・リンク・並行変更を試し、許可対象以外のファイルを変更せず、失敗時に元データが残る。

### Stage 3: UI・UX・アクセシビリティ・ライフサイクル

#### R3-001 辞書TermGridの保存例外でsaving状態が残留し得る（P2・堅牢性）

- 根拠: `apps/desktop/src/components/DictionaryBulkGrid.tsx` のsaveは `await onSave(next)` 後にsaving=falseへ戻す。onSaveがrejectすると後続処理へ進まず、saving=trueのままボタンが無効になる。
- 影響: backend invokeの予期しないreject時に、利用者が画面を閉じたり再試行できない状態になる可能性。
- リファクタ: try/catch/finallyでsavingを必ず解除し、エラーをproblemへ表示。保存成功時だけ閉じる。
- 受入: onSave resolve success/rejection/throwを試験し、どの経路でもsavingが解除され、入力内容が保持される。

#### R3-002 TermGridの仮想化・キーボード・アクセシビリティ（P2・VERIFY）

- 根拠: `DictionaryBulkGrid.tsx` は150行超でvisibleRangeによる仮想化、Enter/上下移動、複数セルpasteを実装。
- 残課題: 仮想化時のTab/矢印移動、スクリーンリーダーでの行列情報、貼り付け後のfocus保持、150行境界の実機検証は未確認。
- リファクタ: role=grid/row/columnheader/gridcellの意味を再点検し、キーボード操作の仕様とaria-rowindex/aria-colindexを整合。必要ならnative tableではなくARIA gridとして一貫実装する。
- 受入: keyboard-only、NVDA、150/151/1000行、Excel複数行貼り付けでfocus/読み上げ/選択位置が破綻しない。

#### R3-003 MainEditorの長文書性能・責務密度（P1・継続VERIFY）

- 根拠: `MainEditor.tsx` は約64.7KB、既存実測は1万発話中央値36ms、10万発話405ms（受け入れ台帳上の既知制約）。
- 評価: 想定文書量が1万発話前後であれば直ちに仮想化する根拠は弱い。一方、10万発話では操作遅延が明確であり、用途/上限を仕様化する必要がある。
- リファクタ: 1万発話のp95入力/scroll/render latencyを固定環境で測定し、10万発話はサポート上限または段階読み込み対象として仕様化。巨大コンポーネント分割は状態所有権を保つ小単位で行う。
- 受入: 代表端末でp50/p95、heap、render countを記録し、サポート上限を受け入れ台帳に明記。

#### R3-004 録音/IME/ミニウィンドウの実機再確認（P1・VERIFY）

- 根拠: acceptance ledgerはRelease SHA `bf83387` の試験で複数項目をPASSとしている一方、ミニウィンドウを開いたままのIME、録音中のUSB入力切替/自動再開、改名後の上書きインストールなどを次回確認事項として残す。
- リファクタ: 変更後のmain SHAで実機テストを再実施し、PASSにはtested SHAとartifact SHA256を記録。過去PASSを流用しない。
- 受入: AUD-DEVICE-02/03、UI-DEVICE-01〜04、ED-DEVICE-03/04等のP1項目を実機で再試験し、BLOCKED/NOT RUNを残す場合は理由と出荷判断を明記。

### Stage 4: セキュリティ・性能・テスト・CI・配布

#### R4-001 ASR bundle validatorがsymlink/special fileをmanifest対象外にする（P1）

- 根拠: `tools/package/check-asr-bundle.mjs` の `files()` はDirentの `isDirectory()` と `isFile()` のみを列挙するためsymbolic link等をmanifestへ含めない。一方 `missingEntries()` は `existsSync(join(dir, entry))` で存在確認し、symlink先が存在すれば必須ファイルを満たした扱いになり得る。
- 影響: ステージ内の必須モデルが外部参照symlinkでも存在判定を通過し、manifest比較対象から抜ける可能性。Windows配布物でsymlinkの扱いが異なると、ステージ検査と実際のZIP/MSI/NSIS内容の同一性を保証できない。
- リファクタ: lstatで全entryを検査し、symlink/socket/device等を明示的に拒否する。必須entryもrealpathがASR root配下であることを確認。manifest生成と必須チェックで同じwalk結果を使う。
- 受入: 必須モデルを外部ファイルへのsymlinkにしたfixture、dangling symlink、directory symlink、通常ファイル、余分なファイルを試験し、リンクを含む成果物はfailする。

#### R4-002 docs checkerの実装範囲がコメント/期待より狭い（P2）

- 根拠: `tools/check-docs.mjs` はMarkdown相対リンクのファイル存在を検査するが、anchor先の見出し存在は確認しない。コメントにはreview台帳の状態表記検査も記載されているが、実コードにその検査は無い。
- 影響: 存在するMarkdownファイル内の壊れたanchor、誤ったstatus、重複Review ID、古い基準SHA/PR参照をdocs CIが検知しない。
- リファクタ: markdown parserを使ったanchor解決、review ID重複、status enum、baseline SHA、リンク先heading検査を実装。コメントと実際の検査内容を一致させる。
- 受入: 壊れたanchor、status typo、重複ID、古いSHAをfixtureで検出し、履歴archiveは明示的に除外。

#### R4-003 CI依存ActionのSHA pinning方針が未完了（P2）

- 根拠: `.github/workflows/ci.yml` と `docs.yml` は `actions/checkout@v4`、`pnpm/action-setup@v4`、`actions/setup-node@v4`、Rust toolchain/cache actionをタグ参照している。
- リファクタ: actionlintとDependabot/Renovateを導入し、重要Actionをfull commit SHAでpin、更新PRで検証する。
- 受入: workflow内の第三者Actionが承認済みSHA pinning方針に従う。

#### R4-004 CI/Stressの成功を実機受け入れと混同しない（P1・継続VERIFY）

- 根拠: 現行SHAのCI #1103はLinux Rust・Windows Rust・Frontendの3 jobが最終的に成功。acceptance ledgerのRelease実機証跡は旧SHA `bf83387`であり、現行SHAの実機PASSではない。
- リファクタ: CI run SHA、release artifact SHA256、device environment、manual test evidenceを一つの台帳で結ぶ。現行SHAで未実施の実機項目をNOT RUN/BLOCKEDに保つ。
- 受入: 出荷判定は現行Release artifactに紐付く全P0/P1実機証跡が揃うまでPASSにしない。

### Stage 5: ドキュメント・仕様・ADR・運用・製品整合性

#### R5-001 acceptance ledgerの現行baselineとCI証跡が不明瞭（P1）

- 根拠: `docs/acceptance-ledger.md` は「現在の判定（2026-12-19）」と記載し、実機PASSのtested SHAは主に`bf83387`。自動検査のCI/Docs行は「mainの最新」とだけ記載し、commit SHA/run IDを明示していない。現在mainは`d471eab`へ進んでいる。
- 影響: どのmain SHAでCIが通ったか、どのRelease artifactを実機試験したかを読み違えやすい。台帳自身の「古いSHAのPASSを新しいmainのPASSと読み替えない」という規則との可読性が不整合。
- リファクタ: 台帳上部にcurrent main SHA、last CI run ID/SHA/conclusion、last Docs run ID/SHA/conclusion、last release artifact SHA256、last device retest SHAを分離して記録。履歴PASSはそのまま保持し、現行mainの未実施を別列にする。
- 受入: 全PASSにtested SHA/evidenceがあり、current baselineのCI/Docs/Release/device statusが一画面で判別可能。

#### R5-002 ADR-0010の終了保証記述が実装実態より強い（P1）

- 根拠: `docs/adr/0010-durability-boundaries.md` §2はActor全体20秒で音声読み込み→録音停止→保存を待つと説明するが、実装にはdeadline開始前のedit-journal/batch joinと、録音停止worker spawn失敗時の同期finish fallbackが残る。
- 影響: 運用/設計文書を信じて終了上限を保証済みと判断する危険。
- リファクタ: R1-001/R1-002の修正が入るまでは「20秒は特定worker待ちの上限で、終了経路全体の保証ではない」と明記。実装完了後にfault injection結果と合わせてADRを更新。
- 受入: ADRの全ての待機対象がコードと一致し、各worker hang時の実測終了時間を示す。

#### R5-003 旧レビュー節の状態が新しいコード変更を反映しきれていない（P2）

- 根拠: 本文§10/§11は当時の進捗履歴として残る。第3回監査時点ではその後30 commitによりS1-001、S1-003、S1-004、S1-005、S2-003、S2-004、S4-001、S4-002等が進展したが、古い節だけ読むと未着手/未検証と誤読し得る。
- リファクタ: 本節を最新statusの正本として扱い、§10/§11は履歴として明示。次回更新時もbaseline SHAとstatusを追記し、過去記録を書き換えない。
- 受入: すべてのIDが最新節でopen/fixed-unverified/fixed-verified/deferredのいずれかに分類される。

### 12.3 統合バックログ（優先順）

| 順 | 優先 | ID | 対応単位 | 完了条件 |
|---:|---|---|---|---|
| 1 | P0 | R1-001 / R2-001 / R5-002 | 全worker共通ShutdownCoordinator。deadline前のedit-journal/batch joinを解消 | 全worker永久待ちfault injectionでStop/Exit bounded、marker/recovery保持 |
| 2 | P1 | R1-002 | spawn失敗時の同期Recognizer::finish fallbackを廃止 | Actor threadがnative finishを待たず、未完了を復旧可能として表す |
| 3 | P1 | R4-001 | ASR manifestでsymlink/special file拒否 | ステージ/ZIP/MSI/NSISでmanifest同一性 |
| 4 | P1 | R5-001 / R4-004 / R3-004 | acceptance ledgerに現行SHA/run/artifact/device evidenceを追加 | current mainとRelease artifactの証跡を混同しない |
| 5 | P1 | R2-002 / R3-003 | ASR backpressureと長文書性能SLO | RSS/p95/lagの固定環境測定 |
| 6 | P1 | R2-004 | Export path symlink/TOCTOU/Windows replace test | 許可外変更なし、失敗時に元ファイル保持 |
| 7 | P2 | R1-003 / R1-004 | Rust/TS CSV validation fixture共有 | MockとCoreの受理/拒否結果一致 |
| 8 | P2 | R3-001 / R3-002 | TermGrid save exception handling・ARIA/keyboard test | reject時のsaving解除、NVDA/keyboard pass |
| 9 | P2 | R4-002 / R4-003 | docs checker拡張・Action SHA pinning | anchor/status/ID検査とactionlint通過 |
| 10 | P2 | R5-003 | レビュー文書のstatus freshness | 最新節が各IDの状態を一意に示す |

### 12.4 監査上の制約と次の検証

- 現行main SHA `d471eab` のCI #1103は3 job成功。レビュー文書PR #115のDocs runも成功。
- Windows実機のUSB入力切替/自動再開、ミニウィンドウとIME、DPI/スクリーンリーダー、clean VMインストール、旧版上書き、長時間録音、電源断は今回実行していない。
- 10万発話の性能値は過去実機記録であり、現行SHAの再測定ではない。
- ASR symlink検査はコード構造から導いたリスク。実際のrelease stagingにsymlinkが存在した証拠はない。修正とfixture testで閉じる。
- R1-001/R1-002はコード根拠があるため実装P0/P1。実機試験が必要な項目はコード指摘と分離し、PASSを推定しない。

**第3回結論:** 30 commitの進展により、前回の主要課題は相当数が実装された。特にjournal/recovery境界、loopback accounting、subscription state machine、ASR artifact manifest、docs-only workflowは前進している。一方、Shutdown全体のbounded保証は未完成（R1-001）、ASR manifestのsymlink検査は追加堅牢化が必要（R4-001）、受け入れ台帳の現行SHA追跡も更新が必要（R5-001）。現行main SHAの自動CIは全3 job成功だが、実機受け入れは現行SHAでは未完了。出荷可とは判定しない。


### 12.5 検証結果の追記（2026-12-20）

- main CI #1103 / run `50578390132` / SHA `d471eabad463718bb02efbc9235934c17b2ce912`: **SUCCESS**（Linux Rust、Windows Rust、Frontend）。
- PR #115 Docs workflow / run `50578724032` / SHA `4d40546ac0642ad2fe8b9d1ef5d4cb83f1784fd0`: **SUCCESS**（`tools/check-docs.mjs`、ASR bundle validator tests）。
- これらの自動検査成功は、Windows実機・長時間録音・電源断・クリーンVM・IME/アクセシビリティの実機受け入れPASSを意味しない。


### 12.6 根本修正の実装状況（PR #116）

監査指摘に対する実装を `gpt/root-cause-shutdown-and-hardening-2026-12-20` で追加した。CIは最新head SHAで再実行中。以下はコード差分の確認結果であり、CI成功・実機PASSとは別に扱う。

| 指摘 | 実装状況 | 修正内容 | 残る確認 |
|---|---|---|---|
| R1-001 / R2-001 | **実装済み・CI検証待ち** | 20秒の単一deadlineをbatch/edit-journal/level-test/feed/recording/saveの待機前に開始。deadline超過workerはdetach。batchはRunning状態を残しstartup recoveryへ。journal未完了時はjournal状態とproject lockを保持 | 永久待ちfault injection、OS別device driver hang、disk stallの実機確認 |
| R1-002 | **実装済み・CI検証待ち** | recording-stop spawn失敗時のActor thread上のRecorder Drop/Recognizer::finish同期fallbackを撤去。Recorder stop-and-detach APIを追加し、active marker保持・Job失敗扱い | thread spawn failure fault injection、録音journalの回復確認 |
| R4-001 | **実装済み・Docs CI成功** | ASR root/entryのlstat、symlink・special file・root外path拒否。symlink/file・directory・traversal fixture追加 | 実Release staging/ZIP/MSI/NSISを用いた最終manifest照合 |
| R3-001 | **修正済み・Frontend CI成功（PR #121）** | save lifecycleを独立helper化し、success/Core rejection/Promise rejection/non-Error throwの4経路でsaving解除とclose条件を検証 | React DOMを含む画面統合テストは今後の補強対象 |
| R4-002 | **部分修正** | Markdown link targetのheading anchor存在確認、root外リンク拒否。実装していないreview status enum検査の誤ったコメントは削除 | review ID重複・status enum・baseline SHA検査は未実装 |
| R5-002 | **文書更新済み** | ADR-0010に単一deadline、timeout時のbatch/journal/recording recovery semanticsを追記 | fault injection結果に合わせて実測値を追記 |
| R1-003 / R1-004 | **実装済み・CI検証待ち** | Core `store::check_term` の読み・文字数・制御文字・alias数・boost制約をMock parserと辞書グリッドにも適用。18件の共通CSV fixtureをRust/TS双方で実行し、CSV 16 MiB上限もMock側へ追加 | PR #120のRust/Frontend CI。実機・大量ファイル境界の追加確認は別途 |
| R2-002 | **計測機能実装・CI検証待ち（PR #130）** | asr-benchにLinux RSS/VmHWM、入力キュー/engine pending、EventPump滞留bytes/年齢、skipped/failed/blockedの採取とJSON出力を追加 | CI後、Windows/Linux実機で60分以上の長時間測定。RSSはLinuxのみ、VmHWMはプロセス全体値 |
| R2-003 | **修正済み・CI成功（PR #117）** | dispose時にretry timerをclearし、解除後の再登録を回帰テストで防止 | 実機相当のmount/unmount連続試験は継続 |
| R2-004 | **実装済み・CI検証待ち（PR #128）** | grant時のcanonical parentを保持し、消費時とrename直前に再検証。target symlink/special file拒否、create_new一意temp、Unix symlink/TOCTOU fixture追加 | Windows symlink/replace試験、OS固有の競合検証 |
| R3-002 / R3-003 / R3-004 | **未解決・VERIFY** | TermGrid keyboard/ARIA、長文書性能SLO、IME/USB/mini-window実機試験 | NVDA・実機・性能計測 |
| R4-003 | **修正済み・CI成功（PR #119）** | CI/Docs/Release/Stressの全Actionを40桁commit SHAへ固定し、Dependabot weekly更新を追加 | 定期更新PRの継続監視 |
| R4-004 | **未解決・VERIFY** | 現行Release artifactをWindows clean VMでmanifest照合し、インストール/更新/起動の証跡を保存 | Release artifactの実機検証 |
| R5-001 | **部分更新済み（PR #118）** | acceptance ledgerへmain SHAとCI/Docs run IDを記録。ただし記録対象はPR #116直後のSHA `ff76e268` | PR #120/#121後のcurrent main SHAとpost-merge run IDへ再更新 |
| R5-003 | **継続運用** | 本節を最新状態の正本とし、§10〜§12.5は履歴として保持 | 次回監査時に再評価 |

#### Shutdownの修正後の不変条件

1. Actor shutdownの単一deadlineは、停止処理中のworker joinより前に開始し、各workerは残り時間のみ使用する。
2. deadline超過のbatchを完了・中断済みと偽装しない。DB上のRunningをstartup recoveryへ渡す。
3. edit-journal writerが完了したと確認できない場合、journal状態を消さずproject lockも解除しない。late writerと次のプロセスの競合を避ける。
4. recording-stop thread spawn failure時にActor threadでRecorder/Recognizerの同期joinを行わない。録音active markerを残し、Final delivery barrier未完了のJobを成功扱いしない。
5. CoreHandleの呼び出し側待機は従来どおり最大30秒。OSプロセス終了・電源断時の物理I/O完了までは保証しない。

**更新時点:** 2026-12-20。PR #116 headはCI実行中。P0/R1-001のコード経路は修正したが、全依存を永久待ちさせるfault injectionが完了するまで「実証済み」とはしない。
