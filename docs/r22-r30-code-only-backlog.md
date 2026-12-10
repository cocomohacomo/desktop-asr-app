# R22〜R30 コード上で実施可能な残課題

- 作成日: 2026-12-10
- 基準 main: `26dc4731a09dfd3899bfae0333aa7e189c9dabea`
- 対象: `cocomohacomo/desktop-asr-app`
- 関連資料: `docs/r22-r30-progress.md`、`docs/r22-r30-claude-implementation-handoff.md`
- 方針: リリース前にコード変更・自動テストで完了可能な項目を対象とする。

## 1. 対象範囲と除外方針

リリース後に実利用のファクトケースを収集し、次回以降のバージョンアップで対応する項目は、本タスクリストから除外する。計測値の取得、性能ベンチマーク、利用状況の観測を前提とする最適化は今回実施しない。

### 明示的な除外

| ID | 除外項目 | 理由・再開条件 |
|---|---|---|
| R25-2 | Final配送キューの永続spill・上限設計 | Finalを失わない設計が必要。リリース後の滞留実績・負荷ケースを収集して再評価 |
| R26-1 | DB backup/restoreのストリーミング暗号化 | ASRライブラリの全量API変更が前提。実データ規模・ピークメモリのファクトケースを収集後に判断 |
| R26-2/3 | コピー・バッファ・キャッシュの性能最適化 | 現状の所有権移譲等を維持。実測根拠のない最適化をしない |
| R26全般 | peak RSS、alloc数、copy bytes、p50/p95/p99等の計測 | リリース後の計測・ファクトケース収集タスクとして管理 |
| R28-2 | Transcriptの仮想化・表示件数制限 | IME、選択、caret、Undo/Redo等の実機検証が必要。リリース後の実利用ケースを踏まえて再評価 |
| R28性能計測 | 1万/10万Segmentのrender・DOM・応答時間計測 | 今回のコード修正タスクから除外。必要性はリリース後の実績で判断 |
| R29-1〜3 | AppError/FailureClass等の横断エラー分類契約 | IPC/UI契約を含む設計変更。別途ADRが必要なため今回の実装対象外 |
| R25/R26/R28 | 利用実績に基づく容量・性能チューニング | リリース後のファクトケース収集後に起票 |

除外は恒久却下を意味しない。リリース後の実測・障害報告・ユーザー操作ケースを根拠に、別バージョンのバックログとして再評価する。

## 2. リリース前に実施するコードタスク

優先度はデータ消失リスク、復旧不能リスク、並行処理の危険度で設定する。

### P0: データ保全・復旧の決定的検証

| Task | 対象 | 作業内容 | 受入条件 |
|---|---|---|---|
| CODE-01 | R22-A | 同一journal pathに対する複数writer競合を検証。排他・世代選択・cleanupが相互に干渉しないことを確認し、必要な排他制御を実装 | 同時save/recovery/removeで旧正常世代を失わず、不完全な世代を採用しない。重複・誤削除がない |
| CODE-02 | R22-A | recoveryの二重実行、途中停止、checksum/generation/sequence不整合、permission denied等の異常系を追加 | 何度再実行しても結果が冪等。最後の正常世代が維持され、不完全データを正常扱いしない |
| CODE-03 | R22-B | backup/restore/pruneの並行実行とclaim/manifestの所有権競合を検証 | 世代予約・保護中の世代を他処理が削除しない。復元元・復元先の世代が混在しない |
| CODE-04 | R22-B | restore-intent各phaseのcrash/restart試験を補完。rollback自体の失敗、staging残存、manifest破損、sidecar欠落・不一致を含める | 再起動後は旧DB一式または検証済み新DB一式のどちらかに揃う。どちらも確定できない場合はDBを開かず、元データを削除しない |
| CODE-05 | R23-A | PCM journal/emergencyのwrite・sync・truncate・rename・remove失敗と連続失敗を検証。失敗時のPCM所有権と再試行可能状態を明確化 | PCMがメモリ上だけに残る、または消失する経路がない。容量・永続化不能時は明示的なBackpressureまたは安全停止 |
| CODE-06 | R23-A | stop/shutdown中のPCM受領、二重stop、worker panic、actor終了との競合を決定的に再現 | 受領済みPCMが永続化または再試行可能な退避先に存在する。終了応答が未処理PCMを成功扱いしない |
| CODE-07 | R23-A | emergency partの複数件統合、重複・順序異常、統合途中crash、削除失敗を検証 | 統合前後のPCM hash/位置が一致。再実行で二重挿入しない。統合確定前に元partを削除しない |
| CODE-08 | R23-B | gap/timeline異常入力の分類試験を追加。0長、逆順、重複、overlap、範囲外、overflow、欠落sidecarを対象とする | 不正gapを完全録音として扱わない。PCM原本を削除・短縮しない。通知と復旧状態が一貫する |
| CODE-09 | R24 | active marker/claimの生成・公開・解放・回収の各phaseに故障注入を追加 | 停止後に孤立marker/claimが録音を永久に隠さない。他プロセス所有のmarker/claimを誤回収しない |
| CODE-10 | R24 | 実プロセスを使った2〜Nプロセス同時起動・異常終了・再起動試験を追加 | 同一録音・同一projectの排他条件を維持。owner不明を安易にstale扱いせず、二重所有を許さない |
| CODE-11 | R24 | shutdown状態機械を確認。producer停止、受付停止、Final確定/queue drain、worker join、resource releaseの順序とtimeoutをテスト | 二重shutdown、post/close、feed/shutdown、worker panic/join遅延でdeadlock・Final欠落・二重解放が起きない |

### P1: 非同期処理・UI・通知の正しさ

| Task | 対象 | 作業内容 | 受入条件 |
|---|---|---|---|
| CODE-12 | R27-1 | open_projectのrequest ID/generation競合を決定的に再現するテストを追加。連続open、読み込み中のproject切替、読み込み中の編集、古いworker結果到着順逆転を対象とする | staleな結果がCoreへ反映されない。未保存編集を誤って破棄しない。最新requestのみが適用される |
| CODE-13 | R27-1 | open workerのcancel、panic、shutdown/join、失敗通知とresource cleanupを検証 | worker終了後に古い結果が適用されない。失敗時に現在のproject状態が保全される |
| CODE-14 | R28-1 | ChunkListのID→位置Map導入後の選択・結合可否判定の境界テストを追加 | 空選択、単一選択、非連続選択、重複ID、削除済みID、並べ替え後でも判定が正しい |
| CODE-15 | R28 | Transcript/ChunkListのmemoizationと更新依存関係をコードレビューし、不要な全件再計算や古い表示を生む依存漏れを修正 | 対象Chunk/Segment更新が表示に反映され、無関係な更新による状態破壊がない。既存の編集・選択・検索・Undo/Redoテストが通る |
| CODE-16 | R29-4 | Notice 67件の見出し・説明・ユーザー対処の意味レビュー。コード名をそのまま表示するだけの曖昧な文言を修正 | 各Noticeが原因と次の行動を誤解なく伝える。未知コードは安全なfallbackを表示 |
| CODE-17 | R29-4 | NoticeのRust→IPC→UI経路で欠落・重複・順序逆転・未知コードを検証 | 既知コードは正しい表示に到達し、未知コードでも画面がクラッシュしない。機密データを表示しない |
| CODE-18 | R29 | ログ・診断出力を静的レビューし、PCM、文字起こし本文、声紋、個人情報、秘密値、不要な絶対パスの出力を除去 | エラー詳細を保ちつつ機密情報を出力しない。rollback/cleanup失敗を握り潰さない |

### P1: 故障注入・CIのコード整備

| Task | 対象 | 作業内容 | 受入条件 |
|---|---|---|---|
| CODE-19 | R30 | fault point一覧と実際の永続化境界を照合し、未注入の重要phaseを追加 | create/write/sync/rename/truncate/remove/recovery等の重要境界に再現可能なfault pointがある |
| CODE-20 | R30 | fault testの再起動相当試験を補完。panic catchだけでプロセス終了を模擬できない箇所は子プロセス試験にする | プロセス終了時にdrop/cleanupが実行されない条件も検証できる |
| CODE-21 | R30-4 | stress workflowの実行条件・倍率・OS matrix・失敗artifactをレビュー | 通常CIとnightlyの責務が明確。失敗時にseed、CrashPoint、phase、期待状態、実際の状態が追跡できる |
| CODE-22 | R30 | R22〜R24の重要故障テストを共通fixtureから実行し、通常CI用の短時間セットとnightly用の長時間セットを分離 | 通常CIで必須保全テストが毎回実行され、長時間stressの失敗も再現可能 |

## 3. 今回の対象から除く作業

以下はコード変更を伴う場合があっても、現段階ではファクトケースまたは外部契約の決定を先に必要とするため、今回の実装計画には含めない。

1. Finalイベントの永続spill方式・容量・満杯時ポリシーの設計。
2. ASRライブラリのseal/unsealストリーミングAPI変更と、それに伴うDB backup/restore再設計。
3. Transcript仮想化。IME、selection、caret、Undo/Redo、検索ジャンプ、keyboard操作を実機で検証できる段階で再評価。
4. AppError/FailureClass等の横断エラー契約。ADRでretryable/permanent/recovery-required/data-preservedの意味とIPC境界を決めてから実施。
5. peak RSS、alloc数、copy bytes、キュー滞留、render latency等の計測と、その結果に基づく最適化。
6. 大規模データを根拠とする容量・キャッシュ・バッファのチューニング。

## 4. 実装順序

1. CODE-03〜04: DB backup/restoreの並行処理・復旧の完全性
2. CODE-05〜08: PCM・emergency・gapの保全
3. CODE-09〜11: marker/claim・複数プロセス・shutdown
4. CODE-01〜02: 編集journalの競合・復旧
5. CODE-12〜13: open_project workerの世代・編集競合
6. CODE-14〜15: ChunkList/Transcriptの機能回帰
7. CODE-16〜18: Noticeと診断ログ
8. CODE-19〜22: fault injectionと統合CI

実装順は依存関係や新たなデータ損失リスクが判明した場合に見直す。P0の保全経路が未検証のままP1の性能・表示変更を先行しない。

## 5. 各タスク共通の実施ゲート

各CODE項目について、実装前後に以下を満たすこと。

- 対象コードの呼出し元、状態遷移、永続化境界を確認する。
- 先に失敗再現テストまたはfault injectionを追加する。
- 旧正常データ、PCM、Final、ユーザー編集を失わない不変条件を明記する。
- I/O失敗、panic、プロセス強制終了、再起動後の状態を確認する。
- Linux/Windowsのfilesystem・rename・directory sync・locking差を確認する。
- 差分全体を行単位でレビューし、unused/dead code、公開API、整数overflow、lock order、error pathを確認する。
- fmt、Clippy、Rust tests、no-network、Frontend typecheck/test/buildを実行する。
- CI失敗はログから根本原因を特定して修正し、差分レビュー後に再実行する。
- 未実行の試験は未実施と明記し、成功扱いしない。
- 実機依存項目は自動CIで検証済みと偽らず、別の受入試験として明記する。

## 6. 完了判定

- P0 CODE-01〜11の保全・復旧条件が自動テストで確認されている。
- P1 CODE-12〜22の対象機能に回帰がなく、対応するテストがある。
- fault injectionで最後の正常データが維持される。
- 必須CIが最新mainを基準にすべて成功している。
- リリース後計測・ファクトケース収集項目は別バックログとして保持し、今回の完了条件に混ぜない。

この文書は実装バックログであり、記載項目の実装・検証完了を意味しない。
