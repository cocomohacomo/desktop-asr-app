# アーキテクチャ・多段 Deep コードレビュー（2026-12-22）

## 1. レビュー対象と結論

対象リポジトリ: `cocomohacomo/desktop-asr-app`

レビュー基準:
- 前回レビュー時点: `77770d8a6ee0bcf53becf64df41fb4e976e36833`
- Claude のコード修正: `a600b71d2f101b89226728c186dff5c229bf7c8e`
- Claude の台帳・性能文書更新: `cda746381b7d95f70ada5ac7afbfc32ac178ccce`
- 本レビューは `cda7463` 時点のコード・設計資料を確認した。今回のレビュー文書コミットはこの後に追加する。

レビューは、前回のアーキテクチャ全体レビューを基準に、変更差分、ジャーナル状態機械、保存・Recovery接続、テスト、CI証跡を再確認した。全ファイルの全行を形式的に再監査したという意味ではなく、全体構造と高リスク経路、および今回の修正差分を中心としたレビューである。

### 総合判定

- アーキテクチャの基本構造は維持可能。全面的な作り直しは不要。
- 前回の重大指摘 R-22（プロジェクト間の再試行状態共有）は、記録ファイル単位の状態管理に変更され、設計上の問題は解消方向。
- R-23（書き手スレッド生成失敗）は共通失敗処理に接続された。
- R-25（固定sleep依存）は仮想時刻テストへ移行し、実I/Oテストも固定sleepを除去した。
- ただし今回の差分で新たに、**保存成功後にも古いジャーナル再試行バックオフが残り、同じプロジェクトの次の編集を最大約320秒間ジャーナル化できない可能性**を確認した。データ保護に関わるため P1 とする。
- R-23のスレッド生成失敗そのものを注入するテストは存在せず、共通関数への経路統合をコード上で確認した段階。故障注入による検証は未完了。
- Windows実機の長時間リソース測定、WebView2 UI性能、実デバイス受け入れは引き続き別途必要。

したがって、今回のコード変更は概ね良いが、**P1-A11を解決するまではジャーナルの再試行ライフサイクルが完全に閉じていない**。

## 2. 5段階レビュー

### Stage 1: レイヤー・依存方向・責務

確認した構造:
- `domain`: 文書モデルと不変条件
- `editing`: 編集・Undo/Redo
- `contract`: Rust/UI境界の契約
- `events`: イベント配送
- `audio` / `asr-adapter`: 音声・認識アダプター
- `vdoc` / `store`: ファイル・DB永続化
- `app-core`: アプリケーション状態・Actor統合
- Tauri / React: OS境界・表示

評価:
- ドメインをUI/OSから独立させる方向は妥当。
- Rust側を正本とし、UIはViewModel/契約を介して操作する方針は妥当。
- 単一書込者Actorは文書整合性に有効。
- ASR Adapterでネイティブ実装を隔離する方針も維持すべき。

改善事項:
- Actor本体への責務集中は継続的な保守コスト。単にファイルを分割するのではなく、録音・ASR・保存・Recoveryの状態機械を明示的なコンポーネントへ段階的に分離する。
- 大規模な一括リファクタは避け、既存のイベント順序・終了保証を維持するテストを先に整備する。

### Stage 2: データモデル・永続化・Recovery

確認した強み:
- .vdocの検査、ハッシュ整合性、Atomic Replace、保存後検証、バックアップ、Recoveryを分離している。
- 編集ジャーナルは保存と異なる周期的な耐障害経路を持つ。
- 不完全な記録を完全なRecovery候補と誤認しない検査がある。
- 保存前・保存後・片付け前後のクラッシュ境界をテストしている。

今回の変更:
- `JournalRetries` を `HashMap<PathBuf, JournalRetry>` とし、失敗回数とretry_atをジャーナルファイル単位に分離。
- `journal_write_failed(path, error)` に失敗経路を集約。
- 書き手起動失敗時もこの共通処理を呼ぶ。
- 仮想時刻でファイルごとの独立性と指数バックオフを確認するテストを追加。

評価:
- R-22の根本原因に対する修正として妥当。
- R-23の実装経路統合も妥当。
- ただし成功した通常保存とジャーナル再試行状態の連動が不足している（P1-A11）。

### Stage 3: 並行性・Actor・スレッド・終了処理

確認した強み:
- ASRレーンは本文を持つイベントの常駐上限とジャーナル退避を持つ。
- Partialは集約し、Final等の意味イベントは順序を保つ。
- プロジェクトロックの競合試験、複数プロジェクト独立性試験がある。
- ジャーナル書き手のJoin/timeout/panicを区別し、timeout時はRecovery所有権を保持する設計がある。

残る検証:
- spawn失敗を直接注入する試験が無い。OS資源不足を実CIで再現しにくいとしても、thread spawnをラップした注入可能な関数を使い、spawn失敗時に通知・backoff・再試行状態が正しく更新される単体試験を追加する。
- 終了時の保存・ASR drain・録音末尾永続化・ジャーナル・ロック解放の順序は、正常終了だけでなく、各段階の失敗と期限切れで統合的に保証する。

### Stage 4: Rust/UI境界・契約・再同期

確認した強み:
- Rust側が文書の正本。
- UIはDocumentSnapshot/DocumentPatchを受け取り、revision不一致時にSnapshot再取得する。
- 契約型を境界にしており、UIがドメイン不変条件を複製しない。

改善事項:
- Snapshot再同期要求の重複発行を抑えるin-flight制御を検討する。Snapshot応答前にPatchが複数届いたとき、GetDocumentSnapshotが連続発行される可能性がある。
- 契約バージョン、生成型、仕様書の同期をCIで検証する。
- CoreベンチマークとWebView2描画性能を混同しない。UIスクロール・Partial描画・IME・大量イベント時の測定は別枠にする。

### Stage 5: 性能・メモリ・セキュリティ・運用性

確認した強み:
- 編集ベンチマークにp50/p95/p99/maxがある。
- ASRのキュー/ペイロード上限、RSS、EventPump滞留計測の道具がある。
- Recovery scanの単体・実起動経路テストがある。
- 性能文書の反復回数は、ウォームアップ10回、1万発話1000回、5万/10万発話200回に更新された。

残る実測:
- Windows実機でThread Count、Handle Count、Private Bytes、Working Setの長時間推移を測る。
- WebView2で1万発話以上のスクロールp95/p99、編集描画遅延、Partial描画負荷を測る。
- 実機の長時間録音、ASR同時負荷、外部/低速ストレージを使った測定を行う。
- Linux CIの成功をWindows実機の受け入れPASSと扱わない。

## 3. 前回指摘の再判定

| ID | 前回の指摘 | 今回の判定 | 根拠・残り |
|---|---|---|---|
| A-01 | Actor責務集中 | 継続・P2 | 構造的課題。機能修正より段階的な状態機械分離 |
| A-02 | ジャーナル再試行状態のプロジェクト間共有（R-22） | 解消 | `JournalRetries`をPathBuf単位に分離。仮想時刻テストあり |
| A-03 | spawn失敗が通常失敗処理を通らない（R-23） | 実装解消・検証一部不足 | 共通 `journal_write_failed` に接続。spawn失敗注入テストは未実施 |
| A-04 | ストレージエラー分類の横断統一 | 部分対応・P2 | .vdoc保存は型付き。Backup/Settings/Dictionary等は文字列経路が残る。現在の設計判断では利用者向け分類を必要とする範囲を限定 |
| A-05 | 終了処理状態機械の明確化 | 継続・P2 | 個別処理はあるが全終了経路の順序保証をさらに統合テスト化 |
| A-06 | Snapshot再同期要求の集約 | 継続・P2 | UI側のin-flight制御が未確認 |
| A-07 | 契約ドキュメント同期 | 継続・P2 | バージョン同期をCIで強制する仕組みが必要 |
| A-08 | 性能測定条件の不一致 | 解消 | `performance.md`の測定条件表記を現行反復数へ更新 |
| A-09 | Windowsリソース測定 | 未実施・実機 | WindowsのThread/Handle/Private Bytes/Working Set |
| A-10 | UIスクロール性能測定 | 未測定・実機 | WebView2の1万発話以上のp95/p99 |
| A-11 | 保存成功後に古いジャーナルretry stateが残る | 新規・P1 | 下記詳細 |

## 4. 新規指摘

### A-11 / P1: 正常保存後にジャーナルの再試行バックオフが残る

対象:
- `crates/app-core/src/actor/edit_journal.rs`
- `Actor::journal_after_save`
- `JournalRetries::recovered`
- `Actor::journal_tick`

観察:
1. ジャーナル書き込み失敗時、`journal_write_failed(path, ...)` が `JournalRetries` に失敗回数とretry_atを保存する。
2. retry stateを消すのは、ジャーナル書き込み成功時の `journal_write_recovered(path)` のみ。
3. 通常のプロジェクト保存成功後は `journal_after_save()` が呼ばれる。
4. `journal_after_save()` はRecovery適用済みファイルの削除と `journal_tick()` を行うが、現在のプロジェクトの `JournalRetries` を回復・解除していない。
5. 保存後は文書がcleanなので `journal_tick()` が新規ジャーナルを書かずに戻ることがある。
6. その後、同じプロジェクトに新しい編集を加えても、前回失敗時のretry_atまで書き込みがブロックされる。

影響:
- 保存成功によってデータは一度永続化されているが、その後の新しい編集が最大約320秒（既定tick 5秒×64）ジャーナル化されない可能性がある。
- この間にプロセスが異常終了すると、直近の編集をRecoveryできない期間が延びる。
- 「保存成功」をストレージ回復の証拠として扱うか、ジャーナルだけ別の失敗として扱い続けるかが未定義。

推奨修正:
- 保存成功が確定したプロジェクトのジャーナルretry stateを明示的に解消する。
- 失敗通知を出していた場合は、成功保存後に通知状態も一貫して回復させる。
- 保存が永続化未確認（directory sync未確認等）の状態ではretry stateを消さない。保存の3状態と連携し、durableと確認できた場合だけ解除する。
- 保存成功直後に新しい編集を行った場合、次のJournalTickでバックオフ待ちせずジャーナルを書き始めるテストを追加する。
- 保存が未確認・失敗の場合はretry stateを維持するテストを追加する。

再現テスト案:
1. 仮想時刻または注入可能なI/OでプロジェクトAのジャーナル書き込みを複数回失敗させ、retry_atを未来にする。
2. 同じAを通常保存し、保存がdurableとして確定する。
3. 直後にAへ新しい編集を加える。
4. JournalTickを1回進め、ジャーナル書き込みが即時に開始されることを確認する。
5. 保存が未確認/失敗の場合は再試行状態が解除されないことも確認する。

### A-12 / P2: spawn失敗経路の直接故障注入テスト不足

対象: `Actor::journal_tick` の `thread::Builder::spawn` 失敗分岐。

現状:
- 実装は通常の `journal_write_failed` へ接続されている。
- しかしspawn失敗を直接発生させる試験は無い。台帳もこの制約を明記している。

推奨:
- spawn操作を小さな関数/traitへ隔離し、テスト時に失敗を返す実装へ差し替える。
- 失敗時に `writing` / `writing_path` / `writing_key` が整合すること、Coreが失敗を認識すること、Noticeが一度だけ出ること、backoffが設定されることを検証する。
- 実OSの資源枯渇をCIで作る必要はない。失敗結果の制御可能な注入で十分。

## 5. 優先度付き残課題

### P1: 修正必須
1. A-11: durableな保存成功時に該当プロジェクトのジャーナルretry stateを適切に解消する。
2. A-03/A-12: spawn失敗の共通処理を直接故障注入で検証する（実装自体は統合済み）。
3. 保存のdurable/未確認/失敗の3状態とRecovery保護の境界を崩さないこと。

### P2: 設計改善・品質向上
1. A-01: Actor責務分離を段階的に進める。
2. A-04: 型付きStorageProblemの適用範囲と文字列エラーの方針を文書化し、必要な永続化経路から拡張する。
3. A-05: 終了処理の統合状態機械と障害マトリクスを整備する。
4. A-06: Snapshot再同期要求の重複を抑制する。
5. A-07: contract version / generated type / docsのCI同期検査。
6. A-08: spawn失敗以外の実I/O・性能テストの安定性を維持する。
7. A-12: spawn失敗の注入テスト。

### 実機検証
1. A-09: Windows長時間リソース測定。
2. A-10: WebView2 UI性能測定。
3. P0-07: Windows実機受け入れ手順に従った音声・IME・Recovery・インストーラー・ストレージ障害試験。

## 6. CI・証跡

コード変更コミット:
- `a600b71d2f101b89226728c186dff5c229bf7c8e`
- CI: [run 50863454887](https://github.com/cocomohacomo/desktop-asr-app/actions/runs/50863454887) PASS
- Docs: [run 50863454772](https://github.com/cocomohacomo/desktop-asr-app/actions/runs/50863454772) PASS

その後の台帳更新:
- `cda746381b7d95f70ada5ac7afbfc32ac178ccce`
- Docs: [run 50864540980](https://github.com/cocomohacomo/desktop-asr-app/actions/runs/50864540980) PASS
- Docs: [run 50864535127](https://github.com/cocomohacomo/desktop-asr-app/actions/runs/50864535127) PASS

CIはLinux Rust・Windows Rust・Frontendの自動検査が成功した証跡であり、Windows実機の長時間負荷やWebView2描画性能のPASSを意味しない。

## 7. 最終判定

アーキテクチャの基本方針は維持する。今回のR-22/R-23/R-25の修正は改善として受け入れ可能。ただしA-11はデータ保護に関わる新規P1であり、修正・テスト完了までジャーナルの再試行ライフサイクルは完了扱いにしない。

本書はコードレビュー結果と残課題の記録であり、コード修正を含まない。


---

## 8. 全域コードレビュー追補（ブロック別・2026-12-22）

### 8.1 レビュー範囲と確度

今回の追補では、最新 main（レビュー開始時点の HEAD: `b4d9ace00b2b6d68639f83f7c178f57ade99add8`）を基準に、前回の全コード5段階レビュー台帳、今回の主要実装ファイル、前回指摘の対象経路を再照合した。

確認できた最新ファイル:
- `crates/app-core/src/actor.rs`
- `crates/app-core/src/actor/edit_journal.rs`
- `crates/events/src/pump.rs`
- `crates/audio/src/capture.rs`
- `apps/desktop/src/app/useDocumentSession.ts`
- `apps/desktop/src/app/useStreamVisuals.ts`
- `apps/desktop/src/backend/tauriBackend.ts`
- `apps/desktop/src-tauri/src/lib.rs`

既存の全域レビュー台帳には、Rust workspace、音声、永続化、Recovery、Tauri、React、契約、CI、release、docsを含む734 tree entries時点の分類・指摘がある。今回の追補はその全域台帳を最新HEADへ読み替え、現在確認できたコードの構造上の重複・整理候補を追加したものである。

**監査上の制約:** GitHub接続で全ファイルの完全なtree/blob一覧を再取得して全行を再読したわけではない。したがって「最新HEADの全ファイルを一行残らず再監査済み」とは扱わない。今回直接取得した主要ファイルと過去の全域監査記録で根拠が確認できるものを「確認済み」、コード全体の利用箇所・生成元・実機挙動を追加追跡すべきものを「候補」として分離する。削除対象は未使用参照・生成物・公開API・テスト利用を横断確認するまで確定しない。

### 8.2 ブロックA: Rust workspace / Domain / Editing / Contract

対象:
- `crates/domain`
- `crates/editing`
- `crates/contract`
- `packages/contract-ts`

確認・評価:
- ドメイン、編集操作、IPC契約を別crate/packageに分ける境界は維持する。
- Rustを正本としてTypeScript生成型を追従させる設計は妥当。
- ここは「似た型を見つけたら統合」ではなく、Domain内部型・永続化DTO・IPC DTO・UI ViewModelの責務差を先に分類する必要がある。

リファクタ候補:
1. **契約型とUI表示型の二重定義の棚卸し（P2）**: 同じ概念名でも、wire format、UI用派生値、編集可能状態が異なる型は統合しない。変換関数を境界に集約し、同じ変換ロジックが複数箇所にあれば共通化する。
2. **生成型の手編集混入防止（P2）**: generated配下の生成元・生成コマンド・差分検査をCIで強制する。生成物を手で修正している場合は生成元へ戻す。
3. **重複した値検証の整理（P2）**: sample rate、frame count、ID、revision、整数範囲の検証が各レイヤーに散在する場合、外部入力境界で一度検証し、内部では検証済み型を使う。ただし永続化読込時の再検証は削らない。
4. **不要コード候補の検出**: public API、serde対象、FFI/IPC、テストfixtureから参照されない関数・enum variant・feature flagを静的解析で一覧化する。現時点では削除確定の未使用シンボルを特定していない。

### 8.3 ブロックB: Audio Capture / Playback / Recorder / Journal

対象:
- `crates/audio/src/{capture,playback,recorder,journal}.rs`

既存指摘との照合:
- capture workerの予約・解放、Loopback synthetic silence、frame accounting、WSOLA wrap、journal frame境界は過去の全域監査で重点課題として記録済み。
- capture worker上限は現在 `MAX_ACTIVE_CAPTURE_WORKERS` と `CaptureWorkerReservation` が使われていることを検索結果で確認。旧指摘の命名・RAII予約の一部は進展しており、古い指摘文をそのまま未修正扱いにしない。

リファクタ候補:
1. **worker予約とworker lifecycleの責務統一（P2）**: acquire / spawn / open / close / orphan / dropの各経路が同じReservation所有権を通ることをテストで保証する。カウンタの手動増減が残る場合はRAIIへ寄せる。
2. **時間・frame・persisted境界の単位整理（P1）**: wall-clock、device frame、captured frame、persisted frame、synthetic silenceを単一の数値へ混在させない。型または命名で単位を表現し、換算関数を一箇所へ寄せる。
3. **Playback cursor変換の重複整理（P2）**: seek / loop wrap / speed change / range clampの境界計算を共通化できるか調査。状態遷移の意味が異なる箇所を単なる数式類似だけで統合しない。
4. **JournalとRecorderの責務境界（P1）**: payload append、manifest commit、flush、recovery binding、timeline反映の正本を明記。似たframe countやdurationを別々に更新している箇所は、書き込み順序と復旧テストを根拠に一本化する。
5. **不要コード**: audio callback内の診断・文字列整形・割当てを避ける。計測値のうちproductionで参照されない重複カウンタは、メトリクス利用箇所を確認後に削除候補とする。

### 8.4 ブロックC: ASR Adapter / Native FFI / Engine

対象:
- `crates/asr-adapter`
- Native library loader / FFI / LiveEngine / batch engine
- モデルstaging・feature availability

リファクタ候補:
1. **Live / Batch option構築の重複（P2・調査候補）**: LiveとBatchでEngineOptionsを組み立てる経路があり、共通項目と意図的差分（warmup、partials、thread pool、offline preset）を明示的なOptions builderへ整理できるか確認する。差分を消して挙動を同一化しない。
2. **モデルavailability判定の一元化（P1）**: load時のbundle check、英語モデル、文脈補正モデル、声紋、diarizationの利用可否をfeature registryに集約し、UI・ログ・実行時判定で別々の判定を持たない。
3. **FFI境界検査の重複整理（P1）**: ポインタ/null/長さ/UTF-8/配列上限の検証をFFI入口で共通化する。ただしnativeから戻る値も信頼せず検査する。
4. **文字列エラーの型付け（P2）**: 内部エラーをStringへ早期変換せず、ロード・モデル不足・設定不正・native failure・worker panicを識別可能な型で保持し、UI境界でメッセージ化する。
5. **不要コード**: feature flag、model path env、fallback engineの参照を全利用箇所で追跡し、実際にサポートする構成だけ残す。現時点で削除確定なし。

### 8.5 ブロックD: App Core / Actor / Recording / Recovery / Persistence

対象:
- `crates/app-core/src/actor.rs` と `actor/*.rs`
- `recording.rs`, `recovery.rs`, `store`, `vdoc`, backup / database

確認:
- `actor.rs` は複数のサブモジュール（app_db、audio_export、batch、edit_journal、engine、maintenance、project_io、recent、recording、voiceprints）を持つ。実装ファイルの分割は進んでいるが、Actorが複数worker・サービス・状態機械を統括する中心である点は変わらない。
- `edit_journal.rs` にはshutdown時の永続化再試行、writer join/timeout/panic処理、JournalStateがある。
- P1-A11「通常保存成功後に古いjournal retry stateが残る」については今回、最新mainの該当関数全体の制御フローを再取得しきれていないため、前回指摘を**未解決の要確認**として維持する。解消済みと推測しない。

リファクタ候補:
1. **Actorの巨大な統括責務（P2）**: ファイル分割だけでなく、RecordingCoordinator、SaveCoordinator、RecoveryCoordinator、AsrCoordinatorの状態所有権を段階的に切り出す。Actorはmessage routingと順序保証に集中させる。移行は一度に行わず、状態遷移テストを先に作る。
2. **保存・journal・backupの再試行ポリシー重複（P1/P2）**: retry delay、最大待機、durable判定、通知の抑制が各モジュールで独立実装されていないか棚卸しする。共通化する場合は「shutdownでデータ保持のため無期限再試行」と「通常運用の有限backoff」を別policyとして扱う。
3. **状態フラグの組み合わせ爆発（P2）**: writing / writer handle / writing_path / writing_key / retry stateの整合条件を型で表し、矛盾状態を表現しにくくする。単にstructを細分化するのではなく、状態遷移の入口を限定する。
4. **Storage error policy（P2）**: vdoc、Backup、Settings、Dictionary、DB backupのエラーを、利用者対応が必要な分類と内部診断用分類に分ける。すべてを巨大な共通enumへ統合する必要はない。
5. **Recovery cleanupの重複（P1）**: applied journal、recording journal、temporary file、backup markerの削除条件と順序を一覧化し、同じ「保存成功」を各モジュールで独立判定していないか確認する。
6. **Actorのmessage handler boilerplate（P2）**: 同じResult→Notice/CommandResult変換が反復する場合のみ、小さなヘルパーへ寄せる。エラーコード・ユーザー向け文言・retry方針が異なる処理はまとめない。

### 8.6 ブロックE: EventPump / Mailbox / Worker Concurrency

対象:
- `crates/events/src/pump.rs`
- Actor ASR lane、journal spill、worker registry、shutdown

確認:
- EventPumpは件数・概算payload bytes・shutdown wait・pending age等を保持する。概算bytesはRSSではないと明記されている。
- Shared stateにはposted/accepted/completed系の複数カウンタが存在する。意味が異なる可能性があるため、重複とは断定せず、更新箇所・公開Stats・テストで意味を照合する必要がある。

リファクタ候補:
1. **メトリクスの重複/未使用（P2）**: posted、accepted、completed、completed_count、pending、peak等の各値について、定義・更新点・公開先・利用先を表にする。同じ意味のカウンタが二重管理なら一方を削除。barrier sequence用と統計用で意味が異なるなら命名を変更する。
2. **backpressure policyの分散（P1）**: EventPump、Actor ASR lane、journal spillで容量・待機・shutdown overflowの意味を揃える。全てを一つのqueueに統合するのではなく、各段階のSLOを可視化する。
3. **worker lifecycleの共通化（P2）**: spawn failure、panic、timeout、detached worker、late completionの処理をworker種別ごとの小さな共通管理部品にできるか検討。音声driverのorphanとjournal writerの所有権は意味が違うため同一状態型へ押し込まない。
4. **shutdown順序の一元化（P1）**: producer停止、Final drain、journal flush、保存、marker cleanup、lock releaseを一つの状態遷移/依存グラフとして記録し、個別shutdown関数の重複を減らす。
5. **不要コード**: metricsが読み出されないまま更新コストだけを持つ場合、診断価値と性能影響を比較し削除またはfeature-gateする。

### 8.7 ブロックF: Tauri / OS / Filesystem Boundary

対象:
- `apps/desktop/src-tauri/src/{lib.rs,export_file.rs,launch_files.rs,window_ui.rs}`
- Tauri commands / capabilities / filesystem

確認:
- `lib.rs` はCoreへのcommand/event接続、ASR engine factory、モデル可用性、メモリサンプラーなどの構成を持つ。ファイル冒頭の「シェルは処理を持たない」という責務説明に対し、実際には初期化・環境変数・feature判定・engine factoryが同居している。これは必ずしも誤りではないが、composition rootとIPC adapterを分ける余地がある。
- CoreEventとStreamEventの購読は共通のchannelSubscriptionをUI側で利用する構造。

リファクタ候補:
1. **composition rootとcommand adapter分離（P2）**: engine/model bootstrap、environment lookup、memory sampling、Tauri command registrationを別moduleへ分け、lib.rsはsetup/registrationへ縮小する。
2. **command error mappingの統一（P2）**: String化のタイミングを境界へ寄せ、内部型エラーを保つ。利用者に見せるメッセージと診断ログを分離する。
3. **path authorizationの共通化（P1）**: export grant、launch file、choose path、path exists/write checksの正規化・symlink・TOCTOU方針を一つの境界policyで説明する。各commandで独自にパス判定を再実装しない。
4. **購読登録・解除の非同期race（P1）**: UIのactive/unlisten制御とRust subscription registryの所有権を対でテスト。遅延resolve、unmount、window close、登録失敗を共通fixtureで検証。
5. **不要コード**: Tauri command一覧とfrontend Backend interfaceの対応表を作り、呼び出されないcommandは公開IPCとして残す理由を確認してから削除する。

### 8.8 ブロックG: React UI / Hooks / Backend / Stream Store

対象:
- `apps/desktop/src/app`
- `apps/desktop/src/components`
- `apps/desktop/src/backend`

確認:
- `useDocumentSession.ts` は多数の独立した状態（document、status、partial、playback、project、backup、recovery、settings、voiceprints、dictionaries、notices等）を一つのhookが所有している。これは画面のデータ集約点として機能する一方、状態更新・イベント分岐・command lifecycleの変更影響が広がりやすい。
- `useStreamVisuals.ts` は高頻度StreamEventをstoreへ集約し、rAF単位で購読者へ通知する。全画面再描画を避ける設計は妥当。
- `tauriBackend.ts` のsubscribeとsubscribeStreamは、共通channelSubscriptionを使う。共通化済みなので、さらに同じ購読処理を重ねて抽象化しない。

リファクタ候補:
1. **useDocumentSessionの責務分割（P2）**: document/editor state、project/home state、settings/library state、notice/command stateをfeature hook/reducerへ分ける。React stateの所有権とevent orderingを変えず、テスト可能な単位から移す。
2. **Backend購読の重複記述（P3）**: subscribe / subscribeStreamの差分は型とイベント種別が中心で、共通channelSubscriptionに集約されている。残る差分が小さいなら現状維持。型安全性を落とす汎用Any化や過剰なfactory化はしない。
3. **StreamStoreのフレームごとの割当て（P2・計測候補）**: flushごとの `latest = { ...latest }`、InputLevelごとのchannels.mapが高頻度時に割当てを生む。実測でGC/描画遅延が出る場合に限り、immutable snapshotの再利用、固定長配列、selector通知の変更を検討する。先に最適化しない。
4. **useSyncExternalStore selector安定性（P2）**: selectorが毎render新しい参照を返す場合の再描画・snapshot安定性をテストする。選択値の等価性比較が必要ならAPIで明示する。
5. **subscribe lifecycle共通化（P1）**: window event、file drop、CoreEvent、StreamEventでactive/unlistenパターンが反復する。失敗時の通知や再試行仕様が異なるため、共通化するのはresource lifecycleだけに限定する。
6. **不要コード**: UI-only stateとCore authoritative stateを分け、イベント購読されないstate、読み出されないselector、到達しない画面分岐、重複するderived stateをReact DevTools/静的解析で確認する。今回、削除確定のstateは特定していない。

### 8.9 ブロックH: CSS / UI components / Accessibility

対象:
- `apps/desktop/src/components`
- CSS / tokens / themes / dialogs / editor / timeline

リファクタ候補:
1. **design token重複（P2）**: 同じ色・spacing・z-index・focus ringを複数CSSで直書きしている場合、tokenへ集約する。コンポーネント固有値は無理に共通化しない。
2. **同じdialog/popover lifecycle（P2）**: Escape、focus return、outside click、scroll lock、portalの処理が個別実装ならprimitive化する。
3. **重複スタイル（P3）**: selector単位で重複CSSを検出し、見た目の一致だけでなくDOM構造・状態・responsive条件が同じ場合に統合する。
4. **不要コード**: 未使用CSS class、死んだvariant、到達しないcomponent exportをビルド統計・CSS coverageで確認する。動的class名を使う箇所は単純grepだけで削除しない。

### 8.10 ブロックI: Tests / Fixtures / Benchmarks

対象:
- Rust unit/integration/property tests
- frontend tests
- IPC fixtures
- performance benches / fault injection

リファクタ候補:
1. **同一scenarioのfixture重複（P2）**: 同じCoreEvent/DocumentSnapshot/Recovery manifestを複数fixtureで手書きしている場合、factoryを共有しつつ各テストの差分は明示する。
2. **sleep依存テスト（P1/P2）**: retry、worker、event orderingは仮想時刻・barrier・channelで制御する。時間経過そのものを検証するテストだけ実時間を使う。
3. **テスト専用helperの過剰重複（P3）**: helperを統合する場合はテストの独立性と失敗診断を損なわないこと。
4. **fixture生成スクリプトと手書きfixtureの二重正本（P1）**: 生成物は生成スクリプトを唯一の正本とし、CIでbyte-for-byte比較する。
5. **benchmarkの計測条件重複（P2）**: warmup、iteration、dataset、hardware、OS、commit SHAを共通metadataへ。数値だけの比較を禁止する。

### 8.11 ブロックJ: CI / Release / Packaging / Documentation

対象:
- `.github/workflows`
- `tools/package`
- release scripts / license notices
- `docs` / ADR / acceptance ledger

リファクタ候補:
1. **package validationの二重実装（P1）**: PowerShell/Bashで同じartifact manifest検査を実装している場合、manifest schemaとfixtureを共通化し、各OS wrapperは同じ期待値を検査する。
2. **release artifact検査の分散（P1）**: staging、portable ZIP、installer、release workflowで必須モデル・DLL・license・NOTICEの検査が分かれていないか一覧化。単一validatorをstagingと最終artifact検査の両方で使う。
3. **docs-only CI（P2）**: Markdown lint、相対リンク、ID重複、status/SHA鮮度の検査を独立workflowへ。
4. **仕様・受入・レビュー文書の重複（P1/P2）**: 同じ受入項目が複数文書で独立にPASS/FAIL管理されないよう、単一台帳を正本とし、他文書は参照する。
5. **CI action / dependency metadata（P2）**: workflow action SHA pinning、SBOM、lockfile、third-party notices、release provenanceの検査を自動化。
6. **不要コード/ファイル**: 古いreview文書、過去benchmark artifact、移行済みscript、重複fixtureは履歴価値を評価し、削除よりarchive/status明示を優先する。

### 8.12 重複・不要コード候補の統合一覧

| ID | ブロック | 候補 | 判定 | 優先度 |
|---|---|---|---|---|
| RF-01 | Actor/Core | Actorの状態機械・worker orchestration集中 | 構造的責務分割。削除ではなく段階移譲 | P2 |
| RF-02 | Persistence | Save/Journal/Backup retry policyの重複可能性 | retry semanticsを棚卸し後、policy単位で共通化 | P1 |
| RF-03 | EventPump | posted/accepted/completed系metrics | 更新箇所と意味の照合が必要。重複断定不可 | P2 |
| RF-04 | Tauri | lib.rsのcomposition rootとIPC adapter混在 | bootstrap/configを別moduleへ分離 | P2 |
| RF-05 | UI state | useDocumentSessionの状態・イベント責務集中 | feature hook/reducerへ分割 | P2 |
| RF-06 | Stream UI | frame flush時のobject/array allocation | profilerで確認後に最適化 | P2 |
| RF-07 | Backend | subscribe / subscribeStreamの類似記述 | 共通channelSubscription済み。追加抽象化は原則不要 | P3 |
| RF-08 | ASR | Live / Batch EngineOptions構築 | 意図的差分を保つOptions builder候補 | P2 |
| RF-09 | ASR / Tauri | feature/model availability判定の重複可能性 | feature registryを正本化 | P1 |
| RF-10 | Audio | frame/time/persisted boundaryの複数表現 | 単位と正本を明示し換算を集約 | P1 |
| RF-11 | Tauri / FS | path authorization・normalizationの重複可能性 | security policyと共通validator | P1 |
| RF-12 | Tests | fixture生成元と手書きfixtureの二重管理 | generatorを正本化 | P1 |
| RF-13 | CSS | token / dialog lifecycle / selector重複 | 静的解析・coverage後に統合 | P2/P3 |
| RF-14 | Release | Bash/PowerShell artifact validation重複可能性 | 共通manifest + platform wrapper | P1 |
| RF-15 | Docs | acceptance/review statusの複数正本 | single source of truth化 | P1 |

### 8.13 削除確定リスト

今回の確認範囲では、**安全に削除してよいと根拠をもって断定できる本番コードは特定していない**。

理由:
- 未使用に見えるコードでもTauri command、serde、FFI、生成コード、feature flag、テストfixtureから参照される可能性がある。
- UIの状態やCSS classは動的参照があり、grepのみでは到達不能と断定できない。
- 類似コードの一部は意図的に異なる耐障害性・順序保証を持つ。

次工程では、Rust clippy/dead_code、cargo tree、TypeScript unused checks、CSS coverage、Tauri command registry、生成型参照、全feature buildを組み合わせて削除候補を確定する。

### 8.14 推奨実施順

1. P1-A11を最新コードで再確認し、durable saveとjournal retry stateの遷移テストを完成。
2. RF-10（音声frame/time/persisted境界）、RF-02（retry policy）、RF-09（feature availability）を先に棚卸し。データ保護と実行可否に関わるため。
3. RF-11（filesystem authorization）とRF-14（release artifact validation）をセキュリティ/配布の観点でレビュー。
4. RF-01/RF-05/RF-04の責務分離を、状態遷移テストを先に追加してから小さく実施。
5. RF-03/RF-06/RF-13は計測・coverageで重複/コストが確認できた場合のみ整理。
6. RF-07は既に共通化済みのため、現状維持を基本とする。

### 8.15 最終判定

- アーキテクチャの大枠は維持する。全面的な再設計は不要。
- 主要なリファクタ対象は、Actor/UI state/OS bootstrapの責務集中、保存・journal・backupの耐久性policy、音声時間境界、feature availability、filesystem/release validationの正本重複。
- 削除確定コードは現時点でゼロ。推測で削除しない。
- 本追補はレビュー・リファクタ候補の文書化であり、アプリケーションコードは変更していない。
- P1-A11の最新HEADでの再確認、全ファイルの機械的unused/dependency/CSS coverage解析、Windows実機/WebView2検証は別工程として残す。
