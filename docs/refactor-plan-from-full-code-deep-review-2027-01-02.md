# Deepレビュー起点リファクタ計画（2027-01-02）

## 1. 目的と位置付け

本書は、レビュー計画書 `docs/full-code-deep-review-plan-2027-01-02.md`（初回計画コミット記録: `332653d2`、レビュー基点: `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232`）およびBatch 1〜102に記録された指摘・再確認事項から、実装作業の順序、依存関係、受入条件を整理したリファクタ計画である。

ユーザー指定の `32653d2` は計画書本文の初回コミット記録 `332653d2` と表記が一致しないため、本書では既存の正本計画書とそのレビュー基点を根拠にした。コード上の修正済み/未修正状態はこの計画作成時点では未確認であり、着手時に必ず最新HEADで再確認する。

**このコミットで変更するのは本計画書のみ。ソースコード、テストコード、設定、lockfile、CI、mainブランチは変更しない。** レビューで未実行とされたテスト・CI・実機検証を実施済みとは扱わない。

## 2. 実施原則・ゲート

1. **現状確認ゲート:** 実装着手前に最新main/対象ブランチとの差分を取得し、各findingの対象シンボル・呼出元・呼出先・既存テストを再確認する。すでに修正済みならコードを再変更せず、証拠とテストを確認して状態を更新する。
2. **最小変更:** 1つの根本原因/責務単位で小さなコミットに分ける。無関係な整形・命名変更・大規模置換を混ぜない。
3. **テスト先行:** バグ報告ごとに失敗する回帰テストまたはfault-injection testを先に追加し、修正後に通ることを確認する。
4. **データ保全優先:** transcript、draft、journal、VDoc、batch成果物、辞書、voiceprint等の永続データに触れる変更は、旧形式互換・クラッシュ途中・rollbackを検証する。
5. **並行性:** async/worker/actor/UI state変更はdeferred promise、barrier、generation、fault injectionで競合窓を決定的に検証する。sleepだけのテストを避ける。
6. **性能:** メモリ/速度改善は代表入力でbaselineを採取し、正しさを保った上でpeak RSS/割当/処理時間を比較する。計測なしに性能改善完了としない。
7. **実機分離:** Windows/Linux、音声デバイス、ASR native ABI、Media Foundation/Win32、installer、電源断・disk-full等は、机上テストと実機確認を別々に記録する。
8. **段階ゲート:** P1/P2のデータ整合性・競合を先行し、その後P3堅牢性、UI/アクセシビリティ、文書整合、性能改善の順で進める。P0が新たに判明した場合は全作業を止めて最優先で扱う。
9. **完了条件:** 対象findingの回帰テスト、関連suite、型/静的解析、関連CIが成功し、必要な実機検証が記録され、レビューで未証明の範囲が残っていないこと。未実施項目は明示して未完了とする。

## 3. 優先度別ロードマップ

### Wave 0: 現状照合・再現テスト基盤（全Waveの前提）

- 全RES IDを最新HEADのファイル/シンボルへ照合し、修正済み・未修正・再現待ち・仕様確認待ち・誤検知を分類する。
- finding ledgerをID、優先度、根本原因、依存、テスト、実機要否、commit、検証結果で管理する。
- 947 baseline blobsのレビューcoverageは未完了判定であるため、未証跡ファイルの対象台帳作成をコード修正とは別タスクとして継続する。
- 既存のCI失敗や未実施workflowを調べ、計画書コミットでworkflowがqueuedとなった場合は終了状態まで追跡する。
- 各Waveの前後でformat/typecheck/unit testを必要範囲で実施する。レビュー時に実行されていないtest/CIを過去のPASSとして扱わない。

受入条件: 全findingに現状状態と担当Waveが割り当てられ、同一根本原因の重複が整理される。

### Wave 1: P1・データ損失防止（最優先）

**RES-P1-001: 予約録音開始時のdraft commit失敗を無視する**
- `reservation.ts::startReserved` が `commitDrafts()` のfalse/rejectを無視して後続のNewProject/StartRecordingへ進まないよう、成功条件を明示する。
- commit失敗・timeout・rejectでは録音開始/文書切替を中止し、draftを保持してユーザーに再試行可能な状態を示す。
- テスト: commit true/false/reject、停止処理途中の失敗、既存文書/draft保持、予約開始成功の各経路。

受入条件: draft commitが確認できない限り新規文書/録音へ遷移せず、入力内容が失われない。

### Wave 2: P2・永続化、バッチ公開、編集整合性、非同期競合

**予約・ジョブ・バッチ**
- RES-P2-001: 予約開始中のcancel/replaceを処理本体へ伝播するcancel token/generationを導入し、キャンセル済み処理がStartRecordingへ到達しないことを保証。
- RES-P2-029: CancelBatchとCancelBatchJobの意味を統一。workerのpublish/save段階とのbarrierを設け、cancel確定後に成果物が公開/完了へ遷移しないこと、recovery metadataを失わないことを保証。
- RES-P2-034: stage-asr出力path collision時の既存ファイル破壊を防止。所有権stamp/identityを確認し、他者ファイルを削除しない。
- RES-P2-037: publish後、DB complete前に公開pathnameが置換される競合を閉じる。公開時のfile identity/size/hashを保持し、settle直前に再検証。置換検知時はstaging/recoveryを保持してcompleted扱いしない。

**ASR・FFI・入力上限**
- RES-P2-003: native `read_string_rc` の返却長にAPI契約由来の上限を設け、checked conversion/bounded allocationでOOMを防ぐ。native最大長を確認して上限値を決定。
- RES-P2-019: nativeから返る文字列長の検証とallocation capを共通化し、異常長を明示的なエラーへ変換。
- RES-P2-020: Batch input hash確認とdecoder openのTOCTOUを閉じ、同一file handleまたは再検証で検査対象とdecode対象の同一性を保証。

**編集・Undo・Unicode・文書整合性**
- RES-P2-002: UndoHistoryのamend/extra変更後にもbudgetを再評価。可変参照による予算迂回を防ぎ、厳密上限/概算上限の契約を明文化。
- RES-P2-009: multi-segment edit時のUndo historyとdocument mutationを一つのtransactionとして整合させる。
- RES-P2-021/023: selection offset計算をgrapheme boundaryに統一し、segment edgeを跨ぐUTF-16固定offsetを排除。
- RES-P2-022: SegmentText.sendDraftが同期完了を確認せず成功扱いしない。RES-P3-108と一体でready/timeout/retry契約を整理。
- RES-P2-024: Timelineのtime-order binary search前提を外し、document orderとtime orderを明示的に分離。非単調時刻Segmentでvisible range/segment lookup/follow/band layoutが正しく動くこと。
- RES-P2-012/013/014/015: VDocの実codec/container判定、FLAC STREAMINFO境界、edit recovery metadata identity、journal sidecar read上限をそれぞれ独立した契約/テストで補強。
- RES-P2-005〜011: ASR engine recovery、read-only backup restore、symlink validation、voiceprint rollback、Undo multi-segment、Unheard DP complexity、user-created speaker deletionをデータ保全順に修正。各々、失敗注入と復旧後のデータ比較を必須とする。

**UI・アクセシビリティ・非同期状態**
- RES-P2-030: modal focus trapと背景操作禁止を実装し、Tab/Shift+Tab/Escapeのfocus isolationを検証。
- RES-P2-031: FilePicker listboxへroving tabindex/aria-activedescendant等のキーボード操作を追加し、Arrow/Home/End/Enter/Spaceをサポート。
- RES-P2-032: PopoverButtonのTab close時にfocus移動先を明示し、focused portal panelがunmountしてfocusを失わないようにする。
- RES-P2-033: acceptMediaの非同期placeFor完了にselection generationを付け、古い結果が新しい選択を上書きしないようにする。

Wave 2の受入条件:
- cancel/publish/saveの全順序をbarrier/fault injectionで検証。
- 永続化対象はcrash/reopen/recovery後のbyte/hash/metadataを比較。
- Unicodeは結合文字、ZWJ emoji、variation selector、surrogate boundaryを含むproperty testを実施。
- modal/popover/listboxはkeyboard-onlyとscreen reader semanticsを確認。

### Wave 3: P3・堅牢性、resource lifecycle、入力境界

**メモリ・数値・ファイルI/O**
- RES-P3-002: alarm listener登録失敗時のrejection処理、限定再試行、失敗通知/安全な予約無効化。
- RES-P3-005/012: u16 channel indexの表示加算をchecked/wider integer化。
- RES-P3-006: UTF-16 odd trailing byteを拒否し、silent truncationを防止。
- RES-P3-007/009: Duration/sample rate、SampleRange×文字indexの算術をchecked/u128化しpanic/wraparoundを防ぐ。
- RES-P3-015/075/082/107: metadata→read TOCTOUをbounded read helperへ統一。上限+1 readまたは開いたfile handleの一貫した検査を用いる。
- RES-P3-019: file/path parserの境界と上限を明確化。
- RES-P3-034/035: replacement後のparent directory sync、CharTime alignmentのsegment/audio frame containmentを検証。
- RES-P3-036: published ticket floorのprune/上限方針を設ける。
- RES-P3-064: ASR config init return codeのnative contractを確認し、失敗が意味を持つなら伝播。
- RES-P3-086: delayed()の日付をcalendar-validity（閏年/月日）で検証。
- RES-P3-087: updater executable replacementをatomic化し、copy failure時のrestoreを保証。
- RES-P3-088: perf.mjsの失敗をnon-zero exitへ伝播。

**非同期・worker・event/UI**
- RES-P3-004: Audio Export workerのshutdown ownershipを明確化し、join/cancel/finish policyと完了通知/一時ファイルcleanupをテスト。
- RES-P3-013: device reopen中のcancelがopen callへどう伝播するか、OS API timeoutとthread lifetimeを確認。
- RES-P3-067: waitForStatus timeout時にwaiterを解除し、timerもclearするcancelable wait APIへ変更。
- RES-P3-068/069: POSIX root breadcrumb、comma/semicolonを含むfilename path parsingを修正。
- RES-P3-070: delayed boundary commit完了が後続selection/gripを解放しないgeneration/revision guardを設ける。
- RES-P3-071: recording source reopen worker spawn失敗時にWaitingForDeviceへ固定されないretry/error stateを設ける。
- RES-P3-072: backend切替時にPartialDisplayBuffer scheduled stateをresetまたはgeneration分離し、RAF停止を防止。
- RES-P3-073: EventPump handler内からdrainした場合の自己待ちdeadlockを防ぐ契約/guardを追加。
- RES-P3-074: ShortcutSettings saveのstale full-replacementを避け、revision/patch mergeを使用。
- RES-P3-076/078/079: modal/popover/caret menu/notice badge close時のfocus restorationを統一。
- RES-P3-077: FilePickerDialogのdirectory navigationにrequest generationを付け、古いresponseを破棄。
- RES-P3-080: SaveAs拒否前にreview title/pathをclearしない。成功確定後に状態をcommit。
- RES-P3-081: CreateDictionaryの固定1秒pollingをevent/readiness waitへ置換し、初期terms/CSVの取りこぼしを防止。
- RES-P3-083: AboutPanel readNotice responseをselection generationで順序制御。
- RES-P3-084: commitIntervalのstep/range validationとcommand rejection伝播。
- RES-P3-092: OfflineEngineStateの実状態遷移とUI表示の契約を一致させる。
- RES-P3-103: stress workflow_dispatch scale入力をnumeric/min/max validationし、過大入力を早期拒否。
- RES-P3-104: PlayingHighlightのDOM置換後もdata-playingを同期。
- RES-P3-105/106: dictionary name lengthのUnicode scalar/grapheme契約と、UTF-16 malformed surrogate拒否をCore/UIで統一。
- RES-P3-108: projection timeoutをready成功と同じ扱いにしない。commit受理・document projection反映・retry可否を別状態にし、同一revisionの重複送信を防止。
- RES-P3-109: hung_page watcher解除とclose request再確認をatomic/generation handoffで実装しlost wakeupを防ぐ。
- RES-P3-110/111: Mock batch retry queueを起動可能状態へ遷移させ、Chunk ID生成prefixをCoreと統一。
- RES-P3-112: SetTimer失敗を検出し、timer無しでもSplash threadが確実にwake/terminateするfallbackを設ける。

**既存P3-065/066、P3-067〜112の再確認事項**
- P3-065/066: grapheme-aware offsetを共通化し、既存P2-021/023と同一修正単位で扱う。
- P3-067/072/008: Batch102で再確認。新規扱いせず、Wave 2/3で回帰テストを追加。
- P3-075/082/107: TOCTOUは共通bounded-read utilityへ寄せるが、各呼出元の上限・エラー表示・file identityを個別検証する。
- P3-089〜101: ADR/architecture/roadmap/implementation contractの古い記述を現行実装へ同期。historical snapshotと現在仕様を区別し、古い文言を実装要件として誤適用しない。
- P3-096/097/098/099/100/101/102: 実装決定や後続ADRで上書きされた記述を明示し、仕様正本と実装の関係を再整理。
- P3-110/111はMock限定。production Coreの欠陥として扱わず、Mock fidelity testで完結させる。

Wave 3の受入条件: boundary/property tests、worker shutdown tests、race reproduction tests、UI keyboard/focus testsが追加され、各テストが対象不具合を実際に検出できること。

### Wave 4: ドキュメント・仕様・保守性整合

- RES-P3-085: engineDetails dictionaryLive remedyの誤リンクを修正。
- RES-P3-089: ADR-0005のsettings import/export・recognition settings説明を実装へ同期。
- RES-P3-090: ADR-0001/implementation-baselineのCodeMirror 6記述を現行Segment DOM editorへ同期、または将来計画として明示。
- RES-P3-091: ADR-0003の未実装一覧、ADR-0008 autosave/shared lock、version 1.7/1.8記述を整合。
- RES-P3-093: P5-01 roadmapのEnter/Esc仕様を現行basic spec/ui-state-contractと統一。
- RES-P3-094: ASR performance plan §5.1と§12.7、EngineCacheのidle release条件を統一。
- RES-P3-096: start barrier durability契約とDirectorySyncUnavailable許容決定を統一し、電源断時の保証範囲を明示。
- RES-P3-097: ASR integration assessmentのNORMALIZED/CORRECTION correlation未解決記述を現行stream/channel/t0/t1 correlationへ更新。
- RES-P3-098/099/100: architecture reviewのFixed表示と未実施test/release verificationを分離。実装済み、workflow確認済み、実artifact検証済みを別ステータスにする。
- RES-P3-101/102: UI/pen alignmentとUX-14の古いunsupported/historical observationを後続実装記録と区別。
- 計画書・設計書に「固定済み」「実機検証済み」と書く場合、該当commit/test run/artifactを必ず紐付ける。

受入条件: ADR、仕様、roadmap、実装、test evidenceの相互参照が一致し、historical snapshotを現行要件と誤読しない。

### Wave 5: 性能・長時間安定性・重複/不要コードの整理

以下はレビューでリスク/改善候補として挙がったが、計測/実機確認なしに大規模変更しない。
- Undo history、Unheard recovery DP、document summary、Timeline/large transcript、audio queue/cache、ASR model lifecycle、partial event/UI renderの負荷を代表データで計測。
- 不要clone/allocate、繰り返し全件走査、無制限cache/queue、長寿命ticket floor、listener/timer/waiter retentionを実測。
- 共通bounded-read、grapheme offset、focus management、generation guard、cancelable wait等は、複数箇所の契約を統一できる場合に限定して抽象化する。
- 死んだコード/重複コード/unused dependenciesは参照・feature・build scriptを調べてから削除し、機能変更と同じcommitに混ぜない。
- 性能改善前後のCPU時間、peak RSS、allocation count、queue depth、UI frame latencyを比較し、悪化があれば戻す。

受入条件: 測定値、代表入力、実行環境、正しさ比較、前後差分が記録される。

## 4. テスト・検証マトリクス

| 領域 | 必須テスト |
|---|---|
| Reservation/draft | commit拒否/reject/timeout、cancel/replace競合、StartRecording未発火、draft保持 |
| Batch publish/cancel | publish後pathname置換、no-clobber、cancel barrier、worker save/publish各段階のfault injection、recovery metadata保持 |
| VDoc/journal/backup | truncate/CRC/hash mismatch、symlink、read-only、disk full、crash/reopen、identity mismatch |
| ASR/FFI | 異常返却長、native init failure、callback shutdown、model load/unload、巨大/破損入力 |
| Editing/Undo/Unicode | multi-segment transaction、budget超過、grapheme/ZWJ/combining mark、projection delay、重複revision |
| Timeline | 非単調/逆順Segment、同時刻、空文書、境界値、follow/selection/band layout |
| UI async/focus | stale response、backend switch、unmount、Tab/Shift+Tab/Escape、keyboard-only listbox、focus restore |
| Worker/device | cancel中open、spawn failure、shutdown join、device disconnect/reconnect、timer creation failure |
| File/path | bounded read TOCTOU、root path、区切り文字入りfilename、Unicode/malformed encoding |
| Docs/CI/release | ADR drift check、workflow failure exit code、stress input validation、実際のinstaller artifact検証 |

### 必須の自動検証
- Rust: fmt、clippy、該当crate test、workspace test。
- Frontend: typecheck、unit tests、build、必要なPlaywright/E2E。
- Cross-language: Rust↔TypeScript contract generation diff、serde golden roundtrip、patch parity/property tests。
- CI: 対象workflowの成功、失敗時non-zero、artifactを取得して検証。
- 実機: Windows/Linux別の音声I/O、Media Foundation/Win32、ASR native ABI、installer/upgrade、長時間録音、device change。机上テストだけではPASSにしない。

## 5. 実装順序とコミット分割案

1. `refactor/01-reservation-data-safety`: RES-P1-001、RES-P2-001。
2. `refactor/02-batch-publish-integrity`: RES-P2-029/034/037。
3. `refactor/03-persistence-recovery`: RES-P2-005〜008、012〜015、020、RES-P3-034/075/082/107。
4. `refactor/04-editing-unicode-undo`: RES-P2-002/009/021〜023、RES-P3-065/066/105/108。
5. `refactor/05-asr-ffi-resource-limits`: RES-P2-003/019、RES-P3-010/011/013/064。
6. `refactor/06-timeline-ui-a11y`: RES-P2-024、030〜033、RES-P3-070/072/076〜079/083/104。
7. `refactor/07-worker-event-lifecycle`: RES-P3-004/067/071/073/074/081/087/109/112。
8. `refactor/08-boundary-and-mock-hardening`: 残るP3数値/encoding/path/Mock findings。
9. `docs/09-spec-sync`: RES-P3-085/089〜102および関連ADR/roadmap/plan。
10. `perf/10-measure-and-optimize`: 計測で有意差を確認したものだけ。

各コミットは関連する回帰テストと一緒に作成する。複数Waveにまたがる共通helperの導入は、先に個別テストで契約を固定してから行う。

## 6. 既知の未解決・再現/契約確認待ち

次の項目はレビュー時点で再現・native contract・実機確認が未完了であり、修正を断定する前に現行HEADで再確認する。
- RES-P2-003: native returned lengthの正式な最大値/API契約。
- RES-P3-010: ASR config init return codeが失敗を表すか。
- RES-P3-013: OS/device openのtimeout/cancel保証。
- RES-P3-034/035: durabilityとalignmentの実機/fixture確認。
- RES-P3-036: published ticket floorの必要保持期間と上限。
- RES-P3-064: config init error contract。
- RES-P3-070/071: UI state race/spawn failureの決定的再現。
- RES-P3-087: updater rollbackのOS別挙動。
- RES-P3-103: workflow input validationと最大許容規模。
- RES-P3-104〜112: reproduction/fault injectionが未実施のもの。
- Windows COM/MF/Win32、ASR native callback、電源断、disk full、device disconnect、installer実artifact。

この一覧は例示であり、着手時には正本レビュー計画書の全RES IDと照合して漏れを補う。

## 7. レビューcoverageに関する別タスク

レビュー計画書の最終判定は、baseline 947 blobs全件のPass1/2/3証跡台帳が未完成であるため「全コードレビュー完了未証明」。このリファクタ計画はcoverage不足を解消したものではない。

別タスクとして以下を実施する。
1. Batch 1〜102の主対象見出し/パス列挙を抽出する。
2. 関連参照パスと主対象パスを区別し、baseline pathへ正規化する。
3. pathごとにbaseline blob SHA、Pass1/2/3、finding ID、除外理由を記録する。
4. baseline 947 blobsと突合し、未証跡pathを明示して追加レビューする。
5. バイナリ/生成物等の除外は対象範囲・理由・検証方法を記録し、暗黙除外しない。

## 8. 初期状態

- 本計画書作成時点でソースコード修正: なし。
- テスト/CI/実機検証: この計画作成のためには実施していない。
- mainへのマージ: なし。
- findingの修正済み判定: 未確認。各Wave着手時に最新HEADで照合する。
- 全947 blobsのレビューcoverage: 未証明。
