# 全コード5段階 Deep レビュー（PR #109 マージ後・2026-12-19）

## 0. レビュー対象・結論

- Repository: `cocomohacomo/desktop-asr-app`
- 基準ブランチ: `main`
- 基準コミット: `2dcb6770f37a3544c2b4cbae5285eafc2e1c2e12`（PR #109 squash merge）
- 対象規模: Git tree 731 tracked entries（tree API: truncated=false）
- 主なソース規模: Rust 163、TypeScript 235、TSX 55、CSS 45、Markdown 73
- 対象領域: Rust workspace / Tauri shell / React UI / TypeScript contract / CSS / CI / release・package scripts / ADR・仕様・運用文書
- 方法: 5段階レビュー。既存レビュー・CI失敗履歴・実機受け入れ記録を照合し、現行コードの主要な境界・状態遷移を追跡した。

**レビューの限界:** 731件すべての全行を逐語的に人手確認したという意味ではない。バイナリ・生成物・第三者ライセンス・巨大な履歴資料は構成と関連性を棚卸しし、実装判断は主要経路と既存テストを中心に確認した。Windows実機、音声デバイス、電源断、長時間負荷、配布DLL ABIはこのレビューでは再実行していない。実機記録のFAILは未解決として扱い、CI greenを実機合格と読み替えない。

### 総合判定

- **自動検査:** PR #109 の対象SHA `dfd6af711094c05173d5de9c11176110e2a5decb` で Windows Rust / Linux Rust / Frontend の3ジョブ成功。main merge後のSHAに対するCI run #1075 は別途実行中として扱う。
- **製品受け入れ:** 出荷不可。既存のWindows実機記録に録音停止ハング、強制終了後の復旧不整合、ループバック長さ不整合、配布モデル欠落などP0/P1相当のFAILが残る。
- **実装状態:** PR #109でWSOLAのループ巻き戻しと録音worker予約上限を修正した。実機での音響連続性・driver hang回復は未確認。
- **最優先:** 録音停止/復旧のデータ保全、次に配布物と実機受け入れ、次に再生境界・Actor/EventPumpの負荷・UIライフサイクル。

## 1. Stage 1: 関数・アルゴリズム・局所不変条件

### S1-001 録音停止がOS/driver待ちで長時間停止する（P0）
- 対象: `crates/audio/src/capture.rs`、`crates/audio/src/recorder.rs`、`crates/app-core/src/actor.rs`
- 根拠: Windows実機受け入れ記録 AUD-DEVICE-01 では30分超の録音後、停止操作が戻らず強制終了。AUD-DEVICE-05でも停止後に入力状態が「確認中...」で停止した記録がある。
- 影響: 利用者が録音を正常終了できず、保存・後処理・画面状態が完了しない。録音データはジャーナルに残る場合があるが、利用者が安全に終了できる保証がない。
- 方針: stop要求、stream drop、worker join、journal flush、Actor応答を別々のdeadline付き段階に分離する。同期CPAL/driver呼出しをActorのコマンド応答経路から隔離し、停止完了・部分保存・driver応答待ちを明示的な状態として返す。worker終了不能時もUI/Actorを永久待機させない。
- 受入条件: stop操作が定義した上限時間内に応答し、録音済み区間・欠落区間・未確定区間が区別される。停止を連続実行してもworker数・handle数が増え続けない。Windowsの実マイクとWASAPI loopbackで障害注入する。
- 状態: 実機FAIL。コード修正と実機再試験が必要。

### S1-002 強制終了後の復旧データとタイムラインの不整合（P0）
- 対象: `crates/audio/src/recorder.rs`、`crates/app-core/src/recording.rs`、`crates/app-core/src/recovery.rs`、`crates/vdoc/src/recovery.rs`、`crates/vdoc/src/recovery_binding.rs`
- 根拠: AUD-DEVICE-04で強制終了後に復旧案内は表示されたが、編集画面が「音声がありません」となったケース、および本文とタイムライン末尾が一致しないケースが記録されている。
- 影響: 録音データが残っていても復旧後に参照できない、または長さが誤って表示される。音声・本文・時刻の整合性を損なう。
- 方針: journalを唯一の録音済み音声境界として扱い、recovery bindingにセッションID・確定frame count・sample rate・channels・gap区間・終了理由を含める。復旧時は音声ファイル/sidecar/manifestの長さを独立検証し、不一致なら黙って開かず診断可能なrecovery状態にする。
- 受入条件: 強制終了を録音開始直後/数分後/30分後/停止中に注入し、復旧後のaudio duration、segment timestamp、timeline endが一致する。複製データで繰り返し試験する。
- 状態: 実機FAIL。P0として先行修正。

### S1-003 ループバック録音の有効長とUI時間軸が一致しない（P1）
- 対象: `crates/audio/src/capture.rs`、`crates/audio/src/recorder.rs`、`crates/app-core/src/recording.rs`
- 根拠: AUD-DEVICE-05でjournal長約70秒に対して停止後タイムラインが約3分となった記録がある。
- 方針: emitted frames、dropped frames、synthetic silence、wall-clock durationを別カウンターにし、時間軸の正本を定義する。loopbackの無音補完が録音終了後に過剰加算されないよう、停止境界を固定する。
- 受入条件: 連続音/無音/出力デバイス切替/停止遅延を含む試験で、journal framesとdocument durationが許容誤差内で一致する。
- 状態: 実機FAIL。

### S1-004 WSOLAの速度変更・ループ境界巻き戻し（P1・PR #109修正済み、実機未確認）
- 対象: `crates/audio/src/playback.rs` の `rewind_unplayed`、`set_speed`、`set_range`、`render_stretched`
- 根拠: PR #109で、looping時の未再生入力カーソルをloop length moduloで巻き戻す修正と短いloopの速度変更回帰テストを追加した。
- 残る検証点: WSOLA pending inputとsource cursorの対応が、複数wrap・短いloop・速度変更連打・range変更・seekの組合せで正しいか。Rendered.source_startと実際に出力されたサンプルの対応も検証する。
- 方針: 読み込み位置、WSOLA内部の未出力入力、出力済み再生位置の不変条件を明文化し、サンプル列に識別可能なmarkerを埋めたテストで欠落・重複・巻き戻りを検査する。
- 受入条件: 0.5x〜3x、複数loop wrap、速度連打、range変更を組み合わせても、出力source位置が定義した許容誤差内で連続する。Windows実機で音切れ・クリック・位置表示を確認する。
- 状態: コード/CI修正済み。実機要確認。

### S1-005 録音worker上限の意味と寿命管理を明確化（P1）
- 対象: `crates/audio/src/capture.rs`
- 根拠: PR #109でspawn前CAS予約、worker終了時RAII解放、OPEN_TIMEOUT後のJoinHandle保持を追加。CIで同時予約上限テスト成功。
- 残る検証点: `MAX_ORPHANS` という名称に対してカウンターは起動中・稼働中・停止中すべてを数える。現状は同時capture worker全体の上限であり、orphanだけの上限ではない。複数captureを許す将来設計との整合を確認する。
- 方針: `MAX_ACTIVE_CAPTURE_WORKERS` 等に名称を改め、上限の対象を仕様化。orphan registry件数とactive worker件数を別々に観測する。予約取得/解放をRAII型に統一し、spawn失敗時の解放もguardで表現する。
- 受入条件: open成功/失敗/timeout/spawn失敗/close timeout/worker panicを注入してカウンターが漏れず、上限超過時に明確なエラーとなる。
- 状態: CI修正済み。追加の意味整理と障害注入が必要。

### S1-006 数値境界・サイズ計算・音声バッファの防御（P2）
- 対象: `crates/audio`、`crates/domain`、`crates/vdoc`
- 観点: frame count、sample rate、channels、duration→frame変換、usize/u64変換、Vec容量、ZIP展開サイズ。
- 方針: 入力境界でchecked arithmeticを使い、変換不能を明示エラーとする。内部で保証済みの値と外部由来の値を型で分離する。
- 受入条件: 巨大値、ゼロ、上限直前、整数overflow近傍のproperty/fuzz testを追加。
- 状態: 全域の追加監査が必要。現時点で新規の具体的障害を断定しない。

## 2. Stage 2: アーキテクチャ・データフロー・並行性

### S2-001 停止処理とActor応答の責務分離（P0）
- 対象: `crates/app-core/src/actor.rs`、`recording.rs`、`crates/audio/src/recorder.rs`
- 根拠: S1-001の実機停止ハング。
- 方針: Actor mailbox処理中にOS driverの終了待ちを同期実行しない。停止要求をworkerへ送り、Actorは状態遷移と進捗イベントを返す。finalizeは別タスクで実行し、期限・キャンセル・部分成功を扱う。
- 受入条件: driver hang中でもstatus query、window close確認、他文書操作が応答する。shutdown時にflushの成功/失敗が記録される。
- 状態: P0。

### S2-002 Recoveryの整合性境界を単一化（P0）
- 対象: `crates/app-core/src/recovery.rs`、`crates/vdoc/src/recovery_binding.rs`、`crates/audio/src/journal.rs`
- 根拠: S1-002。
- 方針: journal、gap sidecar、document manifest、audio metadataの確定順序をADRに定義。recovery transactionは同じsession identityを検証し、部分的な成功を明示する。
- 受入条件: 各永続化段階でプロセスkill/電源断を注入し、復旧後に欠落・重複・長さ不一致が発生しない。破損時は元データを保持したまま復旧不能理由を提示する。
- 状態: P0。

### S2-003 EventPump / Actor queueの負荷時バックプレッシャー（P1）
- 対象: `crates/events/src/pump.rs`、`crates/app-core/src/actor.rs`
- 観点: bounded queue、spill journal、receipt metadata、shutdown capacity、subscriber slow-consumer。
- 方針: queue depth、oldest age、spill bytes、replay lag、drop/coalesce件数を一貫した統計にする。UI snapshotとlossless command eventを別レーンに保つ。上限超過時の拒否/停止/復旧契約を文書化。
- 受入条件: stalled subscriber、長時間ASR、同時録音/編集、shutdown/restartを組み合わせたstressでメモリ上限とevent orderを保証する。
- 状態: 既存修正あり。長時間stress/計測待ち。

### S2-004 UI/Core契約と初期snapshotの原子性（P1）
- 対象: `apps/desktop/src/backend/tauriBackend.ts`、`apps/desktop/src/app/useDocumentSession.ts`、`apps/desktop/src-tauri/src/lib.rs`
- 観点: subscribe_eventsの非同期登録、初期snapshot、unsubscribeと遅延完了、window teardown。
- 方針: subscribe + initial snapshotの順序をCore APIで原子的に定義する。UIはsubscription ready前の状態をloadingとして扱い、登録失敗を利用者/診断へ伝える。
- 受入条件: subscribe/unsubscribeの完了順を遅延させるテスト、window unmount直後のresolve、初期snapshot直後のevent到着を制御するテストを追加。
- 状態: 構造的レビュー対象。詳細なrace再現テストが必要。

### S2-005 .vdoc 起動ファイル受け渡し（P2・既存是正済み、実機確認待ち）
- 対象: `apps/desktop/src-tauri/src/launch_files.rs`、`apps/desktop/src/backend/tauriBackend.ts`、`apps/desktop/src/app/AppShell.tsx`
- 根拠: LaunchFilesにMAX_PENDING=16・重複排除・最新順を追加。listener登録完了後にhandlerを呼びpendingをdrainする。
- 残る検証点: listener登録失敗時の起動中二重起動、複数パス選択、Windows shell file association、未保存確認と連続openの順序。
- 受入条件: 起動前/起動中/登録中に複数回ダブルクリックし、最新パスの仕様どおりに開く。未保存確認を迂回しない。
- 状態: コード是正済み。Windows実機要確認。

### S2-006 Contract TS/Rust生成物の同期（P2）
- 対象: `crates/contract`、`packages/contract-ts`、`apps/desktop/src-tauri/src/lib.rs`
- 方針: schema version、生成コマンド、互換性方針、integer range、nullable/optional意味を一つの契約表にまとめる。
- 受入条件: Rust側変更時にTS生成物の差分検査が必ず走り、未知event/commandをUIが安全に扱う。
- 状態: CIに契約テストあり。互換性表の整備を推奨。

## 3. Stage 3: UI・UX・アクセシビリティ・ライフサイクル

### S3-001 録音停止/復旧中のUI状態とCore状態を一致させる（P0）
- 対象: `apps/desktop/src/app/AppShell.tsx`、`useDocumentSession.ts`、録音・復旧コンポーネント
- 根拠: AUD-DEVICE-01/04/05の実機FAIL。
- 方針: stopping、finalizing、recoverable、recovery-required、failedをUIに表し、停止要求を送っただけで録音終了と表示しない。タイムラインは確定frame countに追従させる。
- 受入条件: driver停止遅延、強制終了復旧、journal不整合の各状態で、利用者が録音済みデータの所在と次の操作を理解できる。
- 状態: P0。

### S3-002 UI/Coreイベント購読の失敗・遅延表示（P1）
- 対象: `tauriBackend.ts`、`useDocumentSession.ts`、`useStreamVisuals.ts`
- 根拠: backendのsubscribe系はPromiseをfire-and-forgetし、失敗時にactive=falseとする箇所がある。初期化失敗が画面上でどのように見えるかを一貫させる必要がある。
- 方針: subscription lifecycleを共通hook/serviceへ集約し、pending/ready/failed/closedを返す。retryとdiagnostic correlation IDを追加する。
- 受入条件: subscribe失敗をテストで注入し、画面が無期限に古いsnapshotを表示しない。再購読後に二重eventが起きない。

### S3-003 長文書Editorの描画・購読コスト（P1）
- 対象: `apps/desktop/src/app/MainEditor.tsx`、`apps/desktop/src/components`、document projection hooks
- 観点: 全文snapshot購読、全segment map/filter、waveform/timeline同期、memoizationの境界。
- 方針: 1万/5万/10万segmentの代表文書でReact Profiler、IPC payload、heap、input latencyを計測。必要ならvirtualizationとselector単位購読を導入する。
- 受入条件: 想定最大文書で入力・選択・スクロールのp95を定義値以内にする。CPU/RSSのbaselineを保存。
- 状態: 計測待ち。既存ベンチ・過去実測との比較が必要。

### S3-004 IME/ASR Final/Undo競合（P1）
- 対象: `MainEditor.tsx`、`editKeyPolicy.ts`、`useDocumentSession.ts`、editing command
- 方針: composition中のselection anchor、ASR Final insertion、undo transactionを明示的なstate machineにする。IME composition中の外部更新をqueueし、確定/取消後に適用する。
- 受入条件: Windows Microsoft IMEで変換中にFinal複数件、Undo/Redo、話者更新、範囲選択を同時に試し、入力消失・二重適用・selection driftがない。
- 状態: 過去実機で一部PASS、一部再認識後の書換え懸念あり。回帰試験継続。

### S3-005 通知・フォーカス・キーボード・DPIの一貫性（P2）
- 対象: `apps/desktop/src/components`、`apps/desktop/src/app/noticeQueue.ts`、window native integration
- 方針: Notice severity、重複抑止、screen reader live region、focus return、tooltip hover/focus/touch、DPI/複数モニターを共通アクセシビリティ規約にまとめる。
- 受入条件: keyboard-only、screen reader、100/125/150/200% DPI、狭幅、複数monitorの受入記録を残す。
- 状態: UI preview済み項目あり。Windows実機の残りは未確認。

## 4. Stage 4: セキュリティ・性能・テスト・CI・配布

### S4-001 配布物に必要なASRモデル/辞書が揃わない（P0/P1）
- 対象: `tools/package/stage-asr*`、`tools/package/pack-portable*`、`.github/workflows/release.yml`、`apps/desktop/src-tauri/src/lib.rs`
- 根拠: DIST-DEVICE-01の実機記録で、成果物側に `seibunka/models/kana_kanji.tsv` が欠落し、起動時に `seibunka_unavailable` が発生。別の手元ビルドでは存在した。
- 方針: モデルのsource manifest、staging manifest、release artifact manifestを一元化し、必須/任意モデルを機能単位で分類する。ZIP/NSIS/MSIの各成果物を展開してファイル一覧・SHA256・モデルavailabilityを検査する。
- 受入条件: Release workflowが作成した全成果物をWindows clean VMへインストール/展開し、必須モデルが一致し、feature availabilityが期待値になる。manifestとartifactのSHA256を保存。
- 状態: 実機FAIL。出荷前P0/P1。

### S4-002 署名なし配布とWebView2 bootstrap（P1）
- 対象: `docs/distribution.md`、`docs/standalone-release-plan.md`、`.github/workflows/release.yml`
- 根拠: 実機記録では未署名installer、SmartScreenの期待画面が観測されなかったケース、WebView2未導入PCがBLOCKED。
- 方針: 未署名方針を維持する場合は、実際のWindows 10/11のZone.Identifier条件別の案内を明記。WebView2 Evergreen bootstrapper/offline installerの採用可否とネットワーク必須条件を決定する。
- 受入条件: clean VMでWebView2有無、ネットワーク有無、ZIP/NSIS/MSIそれぞれを試し、起動可否と案内を記録。
- 状態: 実機検証不足。

### S4-003 Stress/E2Eが実機リスクを覆えていない（P1）
- 対象: `.github/workflows/stress.yml`、`tools/e2e`、Rust integration tests
- 方針: stop hang、process kill、journal recovery、loopback silence, device unplug, disk-full, stalled subscriberをfault-injection matrixへ追加。実機専用項目はCI skip理由とrelease gateを明記。
- 受入条件: deterministic fault injectionがCIで再現し、実機試験は別の署名付き/ハッシュ付き証跡で管理される。
- 状態: 一部fault testあり。実機FAILを再現する自動試験が不足。

### S4-004 性能・メモリの上限を測定値で管理（P1）
- 対象: `docs/performance.md`、`docs/asr-performance-plan.md`、Actor/EventPump、document projection、undo history
- 方針: 代表PC/文書規模/ASR設定を固定し、RSS、allocation、queue depth、p50/p95/p99、UI input latency、save timeを計測。閾値をCI benchmarkまたはnightly stressに置く。
- 受入条件: 1万segment通常ケースと5万/10万上限ケースで回帰閾値を定義し、commitごとの差分を追跡。
- 状態: 過去測定あり。継続的な計測基盤が必要。

### S4-005 CIのトリガーとレビュー対象の整合（P2）
- 対象: `.github/workflows/ci.yml`
- 根拠: push/pull_requestとも `paths-ignore: ["design/**", "**/*.md"]`。ドキュメントだけの変更ではCIが走らない。
- 影響: 仕様・受け入れ条件・配布手順だけの変更でリンク検査や文書整合チェックが実行されない。
- 方針: docs-only向け軽量job（Markdown link check、表/ID lint、必須見出し、コミットSHA/日付の検査）を別workflowまたはpaths filterで実行する。
- 受入条件: docs-only PRでも文書検査が走り、アプリ本体の重いRust/Frontend jobは不要ならskipできる。
- 状態: 構成から確認。P2。

## 5. Stage 5: ドキュメント・仕様・ADR・運用・製品整合性

### S5-001 レビュー台帳の複数化と基準コミットの陳腐化（P1）
- 対象: `docs/five-stage-deep-review-2026-12-19.md`、`docs/core-multistage-review-2026-12-17.md`、`docs/product-review-ui-core-wiring-2026-12-19.md`、各handoff/verification文書
- 根拠: 既存の5段階レビューは基準SHA `6a82e788...`。mainは複数の修正を含む `2dcb677...` へ進んでいる。既存文書内の「要修正」指摘にはPR #109等で是正済みのものが残る。
- 方針: 本書をPR #109後の現行レビュー台帳とし、旧レビューは履歴として保持。各項目に status / last_verified_sha / evidence / owner / next_actionを追加。修正済みは削除せず「修正済み・再検証済み/未検証」を明記。
- 受入条件: 同一課題の重複IDがなく、main SHAが更新された時点でレビュー基準を更新できる。

### S5-002 実機FAILと出荷判定の一元化（P0）
- 対象: `docs/product-acceptance-2026-12-19.md`、`docs/cursor-remaining-verification-2026-12-19.md`、`docs/cursor-real-device-verification-plan.md`
- 方針: FAIL/BLOCKED/NOT RUNを一つの受け入れ台帳に統合し、P0/P1の未解決FAILが1件でもあれば出荷不可と明記。CI green、UI preview、Windows実機、release artifactを別の証跡列に分ける。
- 受入条件: 各FAILに再現手順、対象SHA、環境、証跡、修正PR、再試験結果がある。古いFAILを最新mainのPASSとして扱う場合は再試験証跡が必須。
- 状態: 複数文書に分散。統合が必要。

### S5-003 仕様・配布手順とRelease成果物の同期（P1）
- 対象: `README.md`、`docs/basic-specification.md`、`docs/distribution.md`、`docs/standalone-release-plan.md`、release workflow
- 方針: 製品名VDoc Studio、開発名desktop-asr-app、実行ファイル名、bundle ID、保存場所、ASRモデル、WebView2、未署名配布の境界を一つの「製品識別/配布契約」へ集約。
- 受入条件: installer/portable ZIP内の実ファイル一覧と文書の記載が一致し、旧バージョンからの上書き/アンインストール時のデータ保持をWindowsで確認。

### S5-004 ドキュメントの鮮度と変更履歴（P2）
- 対象: `docs/` 全域
- 方針: 日付だけでなく基準SHA、対象OS、実行コマンド、実測/推定の区別を必須メタデータ化。古い数値・旧UI名・旧PR状態を自動検出する。
- 受入条件: docs lintが期限切れ基準SHA、存在しないPR番号、誤ったstatus表記を検出する。

## 6. 優先度付きリファクタバックログ

| 優先 | ID | 対象 | 次の実装単位 | 完了条件 |
|---|---|---|---|---|
| P0 | S1-001 / S2-001 / S3-001 | 録音停止とActor | stop/finalize非同期化、deadline、worker状態機械 | Windows実機stop hangを解消、他操作も応答 |
| P0 | S1-002 / S2-002 | 録音復旧/ジャーナル | session identityと確定frame境界の統一 | kill/restart後の音声・本文・timeline一致 |
| P0/P1 | S4-001 | Release packaging | model manifestとartifact audit | NSIS/MSI/ZIP全てのモデル内容一致 |
| P1 | S1-003 | Loopback時間軸 | frame accountingの分離 | journal/document duration一致 |
| P1 | S1-004 | WSOLA playback | marker-based continuity tests | 複数wrap/速度連打/範囲変更で音飛びなし |
| P1 | S2-003 / S4-004 | Actor/EventPump | long-run stress + telemetry | memory/queue/latencyの閾値化 |
| P1 | S2-004 / S3-002 | UI subscription | subscribe lifecycle共通化 | 初期snapshot/event race・失敗表示をテスト |
| P1 | S3-003 / S3-004 | Editor | long-doc benchmark + IME state machine | p95応答とIME/ASR競合の受入 |
| P1 | S4-002 | Windows deployment | WebView2/unsigned install matrix | clean VMで起動・更新・案内確認 |
| P1 | S5-001 / S5-002 | Docs governance | single review/acceptance ledger | 古い指摘と最新判定の混同解消 |
| P2 | S1-005 | Capture worker | 上限名・RAII・統計整理 | open/timeout/panic全経路で漏れなし |
| P2 | S4-005 | CI | docs-only lint job | Markdown変更も品質検査 |
| P2 | S5-003 / S5-004 | Product docs | release contract + freshness lint | docsと成果物の整合 |

## 7. 5段階レビューの完了条件

1. 各P0/P1項目について、修正前に再現テストまたはfault injectionを追加する。
2. 実装後、関数単位・アーキテクチャ・UI wiringの順に再レビューし、関連ファイルを横断して回帰確認する。
3. CIは同一head SHAでWindows Rust、Linux Rust、Frontendすべて成功させる。
4. 実機項目はRelease成果物のSHA256と環境情報を記録してPASS/FAILを更新する。
5. P0/P1 FAILがゼロになるまで出荷可能と判定しない。
6. 本書のstatusとmain SHAを更新し、旧文書には履歴であることを明記する。

## 8. レビューで参照した現行資料

- `docs/product-acceptance-2026-12-19.md`
- `docs/cursor-remaining-verification-2026-12-19.md`
- `docs/cursor-real-device-verification-plan.md`
- `docs/ci-failure-patterns-and-preflight.md`
- `docs/product-review-ui-core-wiring-2026-12-19.md`
- `docs/distribution-refactor-2026-12-19.md`
- `docs/core-multistage-review-2026-12-17.md`
- PR #109: `2dcb6770f37a3544c2b4cbae5285eafc2e1c2e12`
