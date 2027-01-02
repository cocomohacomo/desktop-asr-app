# 全コード多角的 Deep レビュー計画（2027-01-02）

## 目的

現行 `main` を起点に、アプリケーションの全追跡コードを対象として、単一ファイルや直近差分に偏らない多角的・多段階レビューを行う。潜在バグ、データ消失、破損、ハング、クラッシュ、メモリ増大、性能劣化、セキュリティ境界の欠陥、保守性・拡張性の問題を根本原因まで洗い出し、証拠と再現条件を伴うレビュー結果にまとめる。

本書はレビュー実施計画と結果の正本とする。レビュー結果は末尾の「3回実施結果」に追記する。コード修正はレビュー結果の確定後、別工程で行う。

## 対象スナップショット

- リポジトリ: `cocomohacomo/desktop-asr-app`
- 基点ブランチ: `main`
- 基点 HEAD: `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232`
- 基点確認日: 2027-01-02
- レビュー作業ブランチ: `review/full-code-deep-review-2027-01-02`
- レビュー範囲: 基点 HEAD に含まれる全追跡ファイル。直近コミット差分だけに限定しない。
- 作業原則: レビュー基準点を保つため、最初の棚卸しと一次レビューが終わる前に対象コードを変更しない。修正が必要な場合は、指摘の根拠・再現条件・期待動作を先に記録してから着手する。

## 対象範囲とレビュー観点

| 領域 | 対象 | 主な観点 |
|---|---|---|
| Rust workspace / crates | 全 crate、公開 API、内部モジュール、feature、build script | 型・所有権・寿命、境界条件、エラー伝播、panic、整数演算、不要な clone/allocate、依存方向、責務分割 |
| 音声 I/O・録音・再生 | デバイス選択、capture/output、PCM queue、mixer、resampler、playback、device change | サンプル数・チャンネル・rate整合、欠落/重複、遅延、バッファ上限、リアルタイム制約、デバイス切替、停止・復旧 |
| ASR / 話者認識 | engine lifecycle、model load/unload、推論、speaker embedding/voiceprint、認識結果統合 | モデル互換性、同時実行数、キャンセル、GPU/CPU/メモリ負荷、入力長、例外処理、話者ID整合、再登録・移行 |
| ドメイン・文書 | transcript/segment/paragraph、split/merge、編集、検索、selection、metadata | 不変条件、順序・ID一意性、文字境界、undo/redo、巨大文書計算量、参照共有、データ変換の可逆性 |
| 永続化・復旧 | VDoc、journal、autosave、backup、cache、migration、file I/O | atomicity、durability、クラッシュ時復旧、部分書込、破損検知、hash整合性、競合、ロック範囲、path安全性 |
| Rust ↔ Tauri 境界 | command、event、state、plugin、IPC DTO | 入力検証、権限、同期/非同期境界、スレッド安全性、イベント順序、過剰なpayload、重複要求、終了時cleanup |
| React / TypeScript UI | pages、components、hooks、stores、editors、player、panels、menus | state同期、stale closure、effect cleanup、メモリリーク、再レンダー、仮想化、キーボード操作、フォーカス、入力中データ保全 |
| UI・業務フロー | 新UI、SideMenu/MainEditor/QuickMenu/PlayerBar、話者/辞書、予約録音、再認識 | 操作状態遷移、保存タイミング、競合、キャンセル、リトライ、アクセシビリティ、既存操作との回帰 |
| 設定・ローカライズ | config、locale、key mapping、user preferences | 欠落キー、型/既定値、旧設定互換、秘密情報、言語切替、文言と実動作の一致 |
| テスト・CI・配布 | unit/integration/e2e、fixtures、scripts、GitHub Actions、installer、Windows/ Linux packaging | テストの実効性、flaky、OS差、署名/依存関係、再現性、release artifact、エラー時cleanup |
| ドキュメント・設計 | README、docs、design、運用/検証記録 | 実装との乖離、古い手順、未記載の制約、仕様の矛盾、追跡可能性 |
| 依存関係・供給網 | Cargo/pnpm manifests・lockfiles、native/runtime dependencies | 未使用/重複依存、脆弱性情報、ライセンス、バージョン固定、ビルド再現性 |

次のトップレベル領域を入口として、実際の Git tree を再帰的に棚卸しする: `.github/`、`apps/`、`crates/`、`design/`、`docs/`、`locales/`、`packages/`、`tests/`、`tools/`、ルートの manifest・lockfile・設定・スクリプト。サブディレクトリは名前だけで除外せず、全件を分類する。巨大な学習済みモデル・画像等のバイナリは全バイトのコードレビュー対象とはしないが、形式、サイズ、出所、ライセンス、ロード経路、検証方法、更新・配布方法は確認する。

## 実施フェーズ

### Phase 0: ベースライン固定・完全棚卸し

1. ブランチ HEAD と main の基点 SHA を記録する。
2. Git tree を再帰取得し、全追跡ファイルを一覧化する。
3. ファイルを「実行コード」「テスト」「設定/ビルド」「依存/lock」「ドキュメント」「資産/モデル」「生成物」に分類する。
4. サイズ・行数・言語・責務・主要依存関係を集計し、レビュー漏れ防止のチェックリストを作る。
5. モジュール/プロセス/スレッド/データフロー図を作成する。少なくとも録音 → PCM → ASR → event → transcript → journal/VDoc と、再生、話者認識、再認識・編集、予約録音のフローを追跡する。
6. 現行 CI の結果・対象 SHA・未実施の実機検証を基準情報として記録する。

**完了条件:** 全ファイルが分類済みで、未確認ファイルと除外理由が明示され、主要データフローと境界が説明できる。

### Phase 1: アーキテクチャ・契約レビュー

1. crate/package の依存グラフ、責務、循環依存、抽象化境界を確認する。
2. 公開 API、DTO、永続化 schema、イベント名/ payload、設定 schema の契約を抽出する。
3. ID、時刻、サンプルレート、チャンネル、単位、パス、エラー型等の意味と変換を追跡する。
4. 同一ロジックの重複、死んだコード、未使用 feature、過度な汎用化、隠れた暗黙契約を洗い出す。
5. 旧データ・旧設定・旧モデルとの互換性と migration の責任箇所を特定する。

### Phase 2: 正常系・境界値・データ整合性レビュー

1. 全主要関数について precondition/postcondition と不変条件を明確化する。
2. 空入力、最小/最大値、巨大入力、欠損値、不正形式、重複要求、順序逆転を確認する。
3. split/merge、再認識、話者変更、編集、検索、Undo/Redo、保存/復元の組合せでデータ消失・重複・順序崩れがないか追跡する。
4. UTF-8、Unicode grapheme、改行、タイムスタンプ、浮動小数点、サンプル数/byte数の境界を確認する。
5. partial failure 時に一部だけ反映された状態が残らないか、処理の原子性を確認する。

### Phase 3: 並行性・ライフサイクル・障害系レビュー

1. thread/task/actor/channel/lock の所有者と終了条件を一覧化する。
2. deadlock、lock inversion、長時間 lock、busy loop、starvation、backpressure 不足、無制限 queue を確認する。
3. start/stop/pause/resume/cancel/retry/close の競合と二重実行を検査する。
4. window close、app shutdown、device disconnect、model load failure、disk full、permission denied、IPC disconnect の経路を追跡する。
5. task cancel 後にメモリ・ファイル・listener・timer・device handle・model resource が残らないか確認する。
6. イベント遅延・重複・欠落と、consumer 側が遅い場合の挙動を検証する。

### Phase 4: メモリ安全性・実行速度・長時間安定性レビュー

1. allocate/clone/copy/collect/string conversion とバッファの再利用・上限を hot path ごとに調査する。
2. O(N²) 以上の探索、繰り返し全件走査、不要な hash/serialization、同期I/O、UI再レンダーを確認する。
3. 数時間録音、長時間再生、大量 segment、大容量 VDoc、複数モデルロード、遅い保存先での peak RSS と増加傾向を調べる。
4. PCM queue、event queue、cache、journal、React state、image/model cache の quota と backpressure を確認する。
5. パフォーマンス改善候補は、推測だけで優先度を上げない。実データ形状、呼出頻度、時間計測、割当計測を採取し、改善前後の正しさも比較する。
6. 無制限な保持を避ける一方、再利用バッファが過大容量を恒久保持しない上限/縮小条件も確認する。

### Phase 5: セキュリティ・堅牢性レビュー

1. Tauri command/IPC 入力、ファイルパス、ファイル形式、外部プロセス、環境変数の信頼境界を確認する。
2. path traversal、意図しないファイル上書き、権限逸脱、秘密情報/音声データ/ログの漏洩を検査する。
3. unsafe Rust、FFI、ネイティブ依存、モデル/アーカイブのロード、デシリアライズ境界を重点確認する。
4. panic/unwrap/expect、例外握りつぶし、retry storm、ログ不足/過剰ログ、エラー文言と実際の状態不一致を確認する。
5. ローカル完結要件に反する不要なネットワーク送信・テレメトリ・外部依存がないかを確認する。

### Phase 6: UI・操作性・状態同期レビュー

1. コンポーネント、hook、store、command/event の間で同じ状態を重複保持していないか調べる。
2. effect cleanup、subscription解除、timer停止、component unmount 後の非同期更新を検査する。
3. 編集中・選択中・再認識中・録音中・保存中・ダイアログ表示中の状態遷移を確認する。
4. keyboard shortcut、IME入力、focus/selection、スクロール追従、長文レイアウト、レスポンシブ時の操作を検査する。
5. エラー・空状態・ロード中・キャンセル後・再起動後の UI 表示と実データが一致するか確認する。
6. 画面上の新機能ごとに、既存操作の回帰と状態遷移の網羅性を検証する。

### Phase 7: テスト品質・ビルド・配布レビュー

1. 既存テストを機能/境界/障害シナリオにマッピングし、テストされていない重要な不変条件を抽出する。
2. テストが実際に失敗を検出できるかを確認する。弱い assertion、固定sleep、順序依存、共有状態、環境依存を点検する。
3. Rust fmt/clippy/test、frontend typecheck/test/build、PowerShell/package syntax、OS別 CI を確認する。
4. Windows/Linux の差異、ファイルシステム、デバイス、パス、改行、権限、installer/upgrade/uninstall を検査する。
5. lockfile と実際の依存、license notice、native binary、モデル配布物、更新手順の整合性を確認する。
6. 実機でなければ検証できない項目は、机上レビューで PASS としない。再現手順と必要環境を分けて記録する。

### Phase 8: 独立再レビュー・反証・優先度確定

1. 一次レビューで得た各指摘を、該当コードだけでなく呼出元・呼出先・テスト・仕様まで逆方向に追って再確認する。
2. 「本当にバグか」「実利用で到達可能か」「既存制約で防がれていないか」「計測値が優先度を裏付けるか」を反証する。
3. P0/P1/P2 は別の観点から最低2回再検証し、誤検知・重複・影響範囲の誤りを除外する。
4. 指摘ごとにコード上の証拠、影響、発生条件、再現手順、原因、最小修正案、回帰テストをそろえる。
5. 既存レビュー文書の指摘を current HEAD で再確認し、既に修正済み・優先度変更・誤認・未解決を明示する。

**完了条件:** 全対象ファイルのレビュー状態が記録され、重大指摘に反証工程が入り、未確認事項と実機依存事項が明示されている。

## 横断シナリオ

最低限、次のシナリオを複数レイヤー横断で追跡する。

- 録音開始 → device change/disconnect → pause/resume → stop → 保存 → 再起動後復元
- 長時間/大容量音声の VDoc 開く・保存・切り取り・破損検出・バックアップ復元
- ASR 実行中の stop/cancel/window close/model failure と、partial/final event の順序
- 話者モデル更新後の旧 voiceprint、再登録、話者統合/変更、話者なし/未知話者
- 再認識・編集・split/merge・undo/redo・保存・クラッシュ復旧の連続操作
- 予約録音の作成/変更/キャンセル、予定時刻の app state、sleep/resume、再起動
- 辞書編集・設定変更を録音/認識/再生と並行して行うケース
- 巨大 transcript、長文段落、検索、選択、スクロール追従、サイドバー開閉での性能/状態保持
- disk full、read-only、permission denied、壊れた cache/journal、低メモリ、連続キャンセル
- 複数ウィンドウ/複数要求/同時保存が許される箇所での競合と整合性

## 指摘の優先度と記録形式

| 優先度 | 判定基準 |
|---|---|
| P0 | データ消失/破損、重大なセキュリティ問題、アプリ全体の起動不能など、即時に対処が必要 |
| P1 | 高頻度または重大な機能不全、再現性の高いクラッシュ/ハング、復旧困難な不具合 |
| P2 | 条件付きの不具合、重要な堅牢性・性能・保守性の問題 |
| P3 | 低リスクの改善、軽微な非効率、設計/可読性改善 |

各指摘は次の形式に統一する。

- ID / 優先度 / 状態
- ファイル・関数・行番号またはシンボル
- 根拠となるコード経路と関連テスト
- 影響範囲・ユーザー影響
- 発生条件・再現手順・入力条件
- 根本原因と、なぜ既存ガード/テストで防げないか
- 推奨する最小修正方針
- 必須回帰テストと測定方法
- 確度（confirmed / probable / needs reproduction）
- 実機・OS・デバイス依存の有無

指摘は同一根本原因でまとめるが、異なる修正責務・テスト責務がある場合は無理に統合しない。性能指摘では、入力規模・頻度・計測値を示せないものを重大扱いしない。

## 既存レビューからの引き継ぎ

`docs/memory-speed-deep-review-2026-12-29.md` を履歴資料として参照する。ただし、古いレビューの優先度・結論をそのまま引き継がず、必ずこのブランチのコードと測定記録で再判定する。

特に同文書の後段には、playback の割当は描画用別スレッド上で callback のリアルタイム経路ではないこと、paragraph boundary の実測上の影響は限定的であること、resampler の drain は通常処理で詰め直しが発生しないこと、audio cache の二重ハッシュ照合を安全条件付きで省略する変更と Windows 実機結果が記録されている。初期指摘と最終判定を混同しない。採用済み変更が現 HEAD に存在するか、整合性を維持しているかを確認し、同じ指摘を根拠なく再掲しない。

## 成果物

1. 本計画書の末尾にある「3回実施結果」をレビュー結果の正本とする。
2. 必要に応じて領域ごとの詳細補足資料を追加する。重複した指摘一覧を複数文書に散らさない。
3. 指摘修正はレビュー結果の確定後に別工程で実施し、修正ごとに回帰テストと再レビューを行う。

## 実行順・ゲート

1. Phase 0 完了。レビュー対象とファイル一覧を固定。
2. Phase 1〜3 実施。設計契約、正しさ、並行性・復旧の P0/P1 を先に判定。
3. Phase 4〜6 実施。メモリ/速度、セキュリティ、UI の全範囲を確認。
4. Phase 7 実施。テスト不足と CI/配布リスクを照合。
5. Phase 8 実施。重大指摘の反証・重複排除・優先度確定。
6. 結果文書を作成し、未検証事項を残したまま PASS と断定しない。
7. P0/P1 を先行修正し、P2/P3 は影響・費用・測定根拠に基づき順序付けする。修正は別コミット群で行い、修正前後の結果を比較する。
8. すべてのコード変更後に関連 CI と全体 CI を再実行し、Windows 実機が必要な項目は実施記録が得られるまで未完了として扱う。

## 初回コミットの記録（332653d2）

- 追加: 本レビュー計画書のみ
- コード変更: なし
- テスト実行: なし（計画書追加のみ）
- main へのマージ: なし


## 3回実施結果（2027-01-02）

### 実施概要・基準点

- レビュー対象の固定点: `main` / `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232`
- 作業ブランチ: `review/full-code-deep-review-2027-01-02`
- 実施回数: 3回。観点を分けて一次確認し、3回目で上位指摘を呼出元・呼出先・テスト・UI操作経路から再照合した。
- Git tree: 1,041 entries、追跡ファイル 947 件。主な領域別ファイル数は `apps/` 442、`crates/` 231、`packages/` 118、`docs/` 97、`tools/` 34、`locales/` 2、`design/` 6、`.github/` 6、`tests/` 1、ルート 10。
- 言語別棚卸しでは Rust 225 件、TypeScript/JavaScript 473 件を確認。バイナリ資産はコードとして読まず、形式・供給元・読込/配布経路・検証方法をレビュー対象とした。
- 重要経路として、録音/再生、ASRイベント・journal、文書保存/復旧、VDoc入出力、バッチ成果物、Tauri境界、予約録音、文字起こしUI、配布ワークフローを重点的に追跡した。

**レビュー範囲に関する制約:** Git tree の追跡ファイル全件を棚卸ししたが、947ファイルの全行を一行ずつ精読した、またはすべての関数を実行検証したとは扱わない。既存の多段階監査資料も併用し、リスクの高い実行経路・境界・変更の大きいUIを深く追跡した結果である。未確認領域と実機依存事項は下記に分離する。従って本結果は3回の多角レビュー結果であり、全行網羅の証明ではない。

### 3回のレビュー記録

#### 1回目: アーキテクチャ、契約、境界値、データ整合性

確認した主な範囲:
- Rust workspace / crate構成、Tauri command・event・DTO境界。
- VDocの読み込み・検証・保存・復旧、audio cache、バックアップ。
- Batch staging / publish / recover、成果物の所有権・同一性確認。
- project open worker、世代管理、文書編集revision、split/merge・保存状態。
- 予約録音の開始処理と未確定テキストの反映契約。

確認結果:
- VDoc読込はZIPエントリ数・名称・重複・圧縮方式・サイズ/圧縮率、Manifest、展開後CRC/サイズ/hash、JSONの深さ/長さ、参照整合性という段階的な検証を行う。書込は同一フォルダの一時ファイル、fsync、読み直し検証、原子的置換、永続化不確実状態の区別を持つ。
- Batch stagingは記録済み所有者・ファイルstampを照合してから削除し、publish/recoverは出力とstagingのhash/sizeを使い、未確定成果物を不用意に消さない。既存監査のバッチ所有権指摘は現行コードで反映済みと判断した。
- Project Openは最大4 worker、世代による古い要求の無効化、編集revision照合を行う。停止できない共有フォルダ読込が残っても無制限にworkerを増やさない。
- 予約録音の未確定テキスト確定結果は呼出元によって扱いが異なることを発見。1回目では欠陥候補として記録し、3回目に再確認した（RES-P1-001）。

#### 2回目: 並行性、ライフサイクル、障害復旧、メモリ/速度

確認した主な範囲:
- 録音journalの追記・fsync・部分書込失敗・復旧・part merge。
- ASR journal、ASR mailbox/lane、イベントpump、job世代とキャンセル。
- Audio device output / playback worker、callback ring buffer、resampler、audio cache。
- Actor shutdown、project open worker終了、予約録音の非同期処理とキャンセル経路。
- UIのsubscription・ResizeObserver・timer・非同期cleanupと、長時間文書の派生表示。

確認結果:
- 録音journalはブロック長/チャンネル/byte数の上限、CRC、永続化境界、失敗時の切詰めと未保存サンプル保持を持つ。part mergeは重複範囲のPCMをbit単位で照合し、破損tailを正常EOFとして扱わない。
- ASR入力待ち行列は時間/byte上限を持ち、PartialのcoalesceとFinalのjournal退避を分ける。Actor側の処理件数/時間制限で他の操作が永久に飢餓状態になることを避ける。Event pumpも件数と概算byte budgetを管理し、shutdown時の扱いが明示されている。
- Playbackの出力callbackはring bufferから取り出す経路で、描画・音源読込は別worker。callbackが通常の描画用Vec確保やmutex取得を行う経路は確認しなかった。
- Audio cacheはプロセス内mutexとプロセス間lock、create-newの一時ファイル、hash照合、2 GiB quota、pruneを備える。保存時の追加hash省略は「今読んだ同一cache source」の条件に限定され、open時の完全hash照合を省いていない。
- 旧メモリ・速度レビューの初期P1/P2を現行HEADで再判定。playback割当、paragraph境界検索、VDocの多チャンネルmix、resampler finish、channel drainは、既存の最終検証・実測に照らしてP0/P1/P2へ再掲しない。現時点でコード変更を正当化する性能上のP1/P2は確認できなかった。
- 予約開始処理中にUIからキャンセル/変更しても、進行中の非同期開始処理自体を停止しない経路を追加確認した（RES-P2-001）。

#### 3回目: セキュリティ、UI状態、テスト/CI/配布、反証

確認した主な範囲:
- Tauri capabilities、CSP、command登録・イベント購読、外部通信検査。
- native ASR FFIのABI、ポインタ/文字列/デコード長の検証、動的ライブラリ読込。
- export file grant、temp file、symlink/path変更対策、外部プロセス呼出箇所。
- MainEditor / useDrafts / AppShell / reservation hook・dialog / RecorderWidget / Transcript / SideMenu / QuickMenu / Timeline / Dictionary UI。
- CI、stress workflow、release workflow、モデル・ライセンス・配布物manifest検証。
- RES-P1-001とRES-P2-001を、3回目に独立して呼出経路・テスト・ボタン操作まで再追跡。

確認結果:
- Tauriのdefault capabilityはmain/recorder windowにcore:defaultのみ。CSPのconnect-srcはIPCに限定。CIの `tools/check-no-network.sh` は通常依存からHTTP/telemetry系を除外し、UIのfetch/XHR/WebSocket等も検査する。
- Native ASR境界はC ABI struct size/offsetのテスト、バージョン・構造体サイズ照合、文字列上限、channel/rate/lengthの範囲検証を持つ。unsafeの主な境界はOS/FFI/native adapterに集中する。ネイティブ実装自体の全ポインタ妥当性はRust側の静的読解だけでは証明できない。
- ファイルexportは選択された保存先に対する一回限りのgrant、canonical parent確認、対象symlink拒否、create-new temp、rename直前の親パス再確認を行う。
- UIのsubscription/ResizeObserver/timerの主要箇所ではcleanupを確認。QuickMenuのfont readiness後fit等はunmount後のstate更新可能性を含め、実機挙動の追加確認余地があるが、今回のソース確認だけで重大リークとは判定しない。
- CIはWindows/UbuntuでRust fmt/Clippy/test、frontend typecheck/test/build、PowerShell・package script検査を定義。Stress workflowはWindows/Ubuntuでjournal失敗、イベント競合、multi-process、project open、shutdownを定期/手動実行する。Release workflowはASR source commitを固定し、英語モデルのSHA-256、ASR bundle manifest、portable/NSIS成果物を検証する。
- 予約録音の確定失敗と実行中キャンセルは、3回目でも反証できず、コード経路と不足テストが一致したため指摘として確定した。

### 確定した指摘

| ID | 優先度 | 確度 | 箇所 | 指摘と影響 |
|---|---|---|---|---|
| RES-P1-001 | P1 | confirmed | `apps/desktop/src/app/reservation.ts::startReserved`, `ReservedStart.commitDrafts`; 呼出元 `AppShell.tsx`, `MainEditor.tsx`; `useDrafts.ts` | 未確定テキストを文書へ反映する `commitDrafts()` の戻り値を確認せず、ASR停止・必要な編集処理・`NewProject`・`StartRecording` へ進む。編集側の `flushDrafts` は反映拒否時に `false` を返し、通常の `afterDrafts`/編集フローはfalseで次操作を止めるが、予約開始だけが結果を無視する。文書側に存在しない入力を保持したReact editorが新規文書に切り替わると、未確定テキストが失われ得る。 |
| RES-P2-001 | P2 | confirmed | `apps/desktop/src/app/useReservation.ts::check`, `reservation.ts::startReserved`, `components/ReservationDialog.tsx`, `AppShell.tsx` | 予約開始処理がjob/save等を待っている間にも、予約チップからdialogを開いてキャンセル/変更できる。キャンセルは保存中の予約とalarmを更新するが、既に始まった `startReserved` にcancel tokenは渡されない。完了後の `same` 判定は予約stateの上書きを止めるだけで、処理継続や `StartRecording` を止めず、キャンセル済みの録音が始まる可能性がある。 |
| RES-P3-001 | P3 | confirmed (hardening) | `apps/desktop/src/app/reservation.ts::parseReservation` | `minutes` は「numberかつ正数」しか検証しない。JSONの `1e309` はJavaScriptでInfinityになり、UIの選択肢にない小数/極端な値も受理される。終端時刻・OS alarmへの引渡し・表示が不正値に汚染される可能性がある。通常UIから生成される予約では起きないが、localStorageが壊れた/手修正されたときの復元境界として有限値と許可値の検証が必要。 |

#### 指摘ごとの根拠・推奨テスト

**RES-P1-001**
- `useDrafts.ts::flushDrafts` はdirty segmentごとのcommitが失敗するとfalseを返す。`commitText` は `CommitSegmentEdit` がrejectedならfalse。
- `MainEditor.tsx` のdraft commit wrapperは `Promise<boolean>` を返し、通常の移動/保存系はfalseの場合に進まない。
- `AppShell.tsx` は予約用callbackを `commitDraftsRef.current?.()` として渡すが、`startReserved`側のインターフェースが `Promise<unknown>`、実装も戻り値を捨てる。
- `reservation.test.ts` のstubは `async () => sent.push("drafts")` で、falseを返す失敗経路をテストしていない。draft commit拒否後に `NewProject` と `StartRecording` が呼ばれないことを保証するテストもない。
- 推奨方針: callback契約を明示的なbooleanへ統一し、draft commit false時は予約開始を失敗扱いとして直ちに中断する。AppShellでeditor未mountなら「未確定draftなし」を明示してtrueに正規化する。false時にCancelJob/TrimAudio/NewProject/StartRecording等の副作用が発生しないこと、入力draftが残ることをテストする。

**RES-P2-001**
- `useReservation.ts` の `busy` は二重alarm処理を防ぐだけで、`reserve(null)` や予約変更を拒まない。
- dialogは予約が残っている間、キャンセルと変更操作を表示し、busy状態を知らない。予約チップも開始処理完了まで状態に残る。
- `same = current.current === r` は保存済み予約を上書きしないための条件であり、その後の `onStarted()` や通知、既に進行する `startReserved` のcommandを止めない。
- `reservation.test.ts` は即時解決する逐次stubが中心で、waitFor/saveを保留している間のcancel/replacement raceを扱わない。hook自体の競合テストも見当たらない。
- 推奨方針: 予約世代/tokenまたはAbortSignalを開始フローへ渡し、破壊的なcommandの前と各await後に同じ予約が有効か再検査する。キャンセル・変更が始動中に起きた場合、まだ行っていないNewProject/StartRecordingを実行しないことを遅延Promiseで検証する。

**RES-P3-001**
- `parseReservation` はstartAtの有限性は見るが、minutesに `Number.isFinite` と許可時間リストの照合を行わない。
- 推奨方針: nullまたは `RESERVE_LENGTHS` に定義した有限の整数のみを受理し、それ以外は壊れた保存として破棄する。Infinity、NaN相当、不正な小数、巨大値、負数、未知の時間をテストする。

### 低優先度の性能観察（未計測、指摘確定には含めない）

- `windowStatus.ts::confirmedLines` は全文のsegmentsをfilter/sortしてから最新200件にsliceする。`RecorderWidget.tsx` はdocument objectが更新されるたびにこの処理を再計算する。数万発話の長時間録音では全件sortが繰り返される可能性があるが、今回の計測値はない。実データ量・更新頻度で計測し、表示順序/重複時刻の仕様を確認するまではP3候補に留め、修正対象として確定しない。
- 過去の性能レビューに記録されたplayback allocation、paragraph boundary検索、VDoc multichannel mix、resampler finish buffer、channel drainは、後段の実測・再評価を踏まえ、このレビューでP0〜P2として再掲しない。性能改善値は今回新規に測定していない。

### 良好な実装・既存対策として再確認した点

- VDocはサイズ/圧縮率/エントリ/JSON境界を検査し、全体hash/CRCと参照整合性を確認する。書込・バックアップは一時ファイル、fsync、検証、原子的置換、世代上限を持つ。
- 録音journalとASR journalは永続化境界、checksum、sequence/generation、破損tailの扱いを持つ。録音PCMの未保存保持、ASR PCM/イベント、event pumpには明示的な上限またはbackpressureがある。
- ASR engineは最大同時数を制限し、キャンセル/世代を区別する。プロジェクト読込workerも最大4本で、古い要求を無効化する。
- Playback callbackはリングバッファを使い、描画処理を別workerへ分離。出力streamの所有スレッドと終了待ちにも上限がある。
- Batch成果物は所有者stamp/hash/sizeで確認してから移動・削除し、出力がUnconfirmedなら回収用stagingを保持する。
- Tauri capability/CSP/CI静的検査はローカル処理要件に沿って外部通信・権限を絞る。export file grantもパス差替えとsymlinkを確認する。
- CIはWindows/Ubuntuの双方でRust/Frontendを検査し、別のStress workflowがjournal、event競合、multi-process、project-open、shutdownの試験を定期/手動で行う。

### フェーズ別判定・残り範囲

| Phase | 今回の状態 | 備考 |
|---|---|---|
| 0 ベースライン・棚卸し | 棚卸し完了 | tree 947追跡ファイルを確認。全行レビュー完了を意味しない。 |
| 1 アーキテクチャ・契約 | 重点経路確認 | workspace/API/IPC/保存/イベント/ASR主要契約を追跡。全公開関数の網羅表は未作成。 |
| 2 正常系・境界値・整合性 | 重点経路確認 | VDoc、batch、journal、編集・予約フロー。すべての操作組合せを実行したものではない。 |
| 3 並行性・ライフサイクル | 重点経路確認 | actor、event pump、open worker、予約cancel race、device lifecycleを静的追跡。故障注入再実行は未実施。 |
| 4 メモリ・速度・長時間 | 静的レビュー＋過去実測の再評価 | 今回の新規ベンチ/RSS/heap測定は未実施。RecorderWidgetの全件sortは測定候補。 |
| 5 セキュリティ・堅牢性 | 主要境界を静的確認 | capability/CSP/ネットワーク検査、export grant、FFI/unsafe境界、配布元固定を確認。外部侵入試験は未実施。 |
| 6 UI・状態同期 | 主要コンポーネント/新フローを確認 | IME実機、フォーカス全操作、長文/高密度更新の実機評価は未実施。 |
| 7 テスト・CI・配布 | 定義とテスト網羅性を確認 | workflow定義・テストソースを確認。今回のブランチでテスト/CIを再実行していない。 |
| 8 独立再レビュー | 3回目に実施 | RES-P1-001/RES-P2-001は呼出側・呼出先・UI・既存テストを再照合。 |

### 検証していない項目・実機が必要な項目

- このレビュー作業では `cargo test`、`cargo clippy`、`cargo fmt`、`pnpm typecheck`、`pnpm test`、`pnpm build` を実行していない。GitHub Actionsのworkflow定義を静的に確認したもので、今回のHEADでテストが通ると主張しない。
- 性能値（peak RSS、割当回数、p50/p95/p99/max、巨大document update latency）は新規測定していない。過去文書の測定値は、その文書の対象SHA/環境の証拠としてのみ扱う。
- Windows実機の実音声デバイス、ASRモデルロード、実会議音声、IME、sleep/resume、デバイスdisconnect、長時間録音/再生、disk full/共有フォルダ障害の実機再現は未実施。
- ネイティブASRライブラリの内部実装/全実行時ポインタ、OSドライバ/Media Foundationの実機挙動はRust側ソースとテストだけでは完全証明できない。
- 全947ファイルの全行逐一レビュー、すべての公開関数の呼出グラフ、UI全状態組合せのe2eは未完了。未確認ファイル/関数を列挙するファイル単位レビュー台帳の作成を次の棚卸し工程に残す。

### 総合判定と修正順（修正はまだ行わない）

- P0: 今回の3回のソースレビューで確定できたものは **0件**。全行・実機を含めたP0不存在の証明ではない。
- P1: **1件**（RES-P1-001、予約録音時の未確定テキスト喪失リスク）。
- P2: **1件**（RES-P2-001、予約開始中の取消/変更が進行中処理を止めない）。
- P3: **1件**（RES-P3-001、localStorageから読む予約時間の範囲検証不足）。
- 追加計測候補: RecorderWidgetの全segments sort。優先度は未確定。
- 修正順は RES-P1-001 → RES-P2-001 → RES-P3-001。各修正時に回帰テストを追加し、予約録音のcancel/replace raceとデータ保持を最初に検証する。
- 今回は結果の記録のみ。アプリケーションコードの修正、テスト実行、mainへのマージは行っていない。

### この結果の確度

本レビューは現行基点のソース読解と既存テスト/CI定義の照合である。RES-P1-001とRES-P2-001は制御フロー上の欠陥として確度confirmedとしたが、実機で入力消失や意図しない録音開始を再現したものではない。修正前に専用テストで再現/保護を確認する。RES-P3-001は不正なlocalStorage値に対する境界検証不足で、通常UIでの到達頻度は低い。


## 追加の多段階レビュー結果（2027-01-02、再実施）

### 対象固定とレビュー範囲の再評価

- コード基点は引き続き `main` / `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232`。
- レビューbranch HEAD（追記前）は `71996839aef3adc106060692c672284ac1aff6e9`。branchは基点mainから2コミット先行、behind 0。差分はレビュー計画書のみで、プロダクトコード差分はない。
- 再取得したGit treeは1,041 entries / 947 blobs。ソース系拡張子のファイルは775件、合計約6.66 MB。Rust 225件、TypeScript 362件、TSX 101件、CSS 64件を含む。
- 2026-12-28の全プロジェクトレビュー（HEAD `723fc479`）から現mainまでは135コミット、300ファイルに変更がある。このため旧レビューを現mainの全ファイルに対する最新の再確認とみなさず、変更が大きいUI・新設された予約録音・直近の重要な永続化/actor経路を重点的に再読した。

### 3回の追加レビュー

#### Pass A: モジュール契約・データ保護・境界値

重点確認:
- `app-core` の project / actor / recognition / recovery / backup / edit journal / voiceprint / lock。
- audio recorder / journal / capture / playback / player / resample / reader / output。
- VDoc read/write/backup/convert/encode、Batch staging/publish/recover/db。
- domain structure/recognition/segment、editing change、contract command/event、store。

再確認:
- 録音journalのCRC・長さ境界・破損tail処理、ASR journalとの永続化境界を確認。
- VDocの読込検証・原子的保存・バックアップ復旧、Batch stagingの所有権stampとhash/size照合を確認。
- Project Openのworker上限とgeneration/revisionによる古い結果の抑止を確認。
- FFI/unsafeは主にASR adapter/native境界とMedia Foundation/OS process層へ集約されている。Rust wrapperのABI size/offset検査はあるが、配布DLL内部の全実行時メモリ安全性は静的読解で証明できない。
- このPassでP0の新規確定指摘はなし。

#### Pass B: 並行性・ライフサイクル・メモリ/速度

重点確認:
- actor engine / recognition / ASR lane / shutdown / event pump。
- audio device worker、output、recorder、playback、resampler。
- Tauri alarm、startup、window lifecycle、file export。
- UI subscription、document session、draft管理、close flow、reservation hook。

再確認:
- ASR mailbox / event pump / PCMの上限・coalesce・journal退避・shutdown処理を確認。
- playbackの出力callbackとrender workerの分離を確認。callback側にrender用の通常Vec確保があるとは確認できない。
- UIの主要listener/timer/observerはcleanupを持つものが多い。個別にcleanupが無い箇所は、Promise解決後にactiveを確認して遅延登録を解除する方式を含めて評価した。
- `windowStatus.confirmedLines` はsegment全件をfilter/sortしてから末尾200件を取る。長時間録音でdocument更新のたびに全件sortされる可能性があるが、今回の新規実測はなく、P3計測候補に留める。
- 既存メモリ/速度レビューで最終的に優先度を下げた項目を、初期のP1/P2表だけから再掲しない。

#### Pass C: UI状態・エラー伝播・テスト反証

重点確認:
- `AppShell` / `MainEditor` / `useDrafts` / `useReservation` / `reservation` / `ReservationDialog` / `RecorderWidget`。
- `tauriBackend` / `channelSubscription` / `sharedSubscription` / `closeFlow`。
- 予約・終了・購読関連のunit testsとTauri alarm実装。

再確認:
- `useDrafts.flushDrafts` は編集command拒否時にfalseを返す。通常の `MainEditor.runOnText` と `AppShell.afterDrafts` はfalseを見て次の破壊的操作を止める。
- 一方 `reservation.startReserved` は `commitDrafts()` の結果を捨てる。AppShellは `commitDraftsRef.current` のboolean Promiseを渡しているため、拒否が起きると予約開始だけが未確定入力を残したまま `NewProject` / `StartRecording` に進み得る。既存 `reservation.test.ts` はcommit callbackを成功/void相当でしか扱わず、false拒否の回帰テストがない。RES-P1-001を再確認。
- `useReservation.check` のbusyは二重開始だけを抑止する。予約dialogはbusy中もキャンセル/変更でき、既に走った `startReserved` にcancel tokenは渡らない。予約stateの同一性判定はstate上書きを防ぐだけで、処理中断を保証しない。RES-P2-001を再確認。
- `parseReservation` はminutesを正数判定のみで受理し、InfinityやUIにない小数/巨大値を受け入れる。文字列等の不正値をnull（無期限録音）へ丸める挙動もテストで固定されている。RES-P3-001を再確認。
- Tauri `onAlarm` は `listen("app-alarm")` のPromiseにcatch/再試行/失敗通知がない。listen登録がrejectすると未処理Promise rejectionとなり、予約は保存・OS alarm設定済みでも画面がイベントを受け取れず、予約開始が発火しない可能性がある。close/open-files/file-dropのlistener登録にはcatch経路があるため、alarmだけ失敗処理が非対称。RES-P3-002として追加する。

### 追加・更新指摘

| ID | 優先度 | 確度 | 箇所 | 内容 |
|---|---|---|---|---|
| RES-P1-001 | P1 | confirmed | `reservation.ts::startReserved` / `useDrafts.ts::flushDrafts` | draft commit falseを無視してNewProject/StartRecordingへ進み、未確定入力を失い得る。前回指摘を再確認。 |
| RES-P2-001 | P2 | confirmed | `useReservation.ts::check` / `startReserved` / `ReservationDialog` | 開始処理中のcancel/replaceが既に進行中のcommand列を中断しない。前回指摘を再確認。 |
| RES-P3-001 | P3 | confirmed (hardening) | `reservation.ts::parseReservation` | minutesの有限値・許可値検証がなく、不正な保存値がInfinity/小数/無期限として復元され得る。前回指摘を再確認。 |
| RES-P3-002 | P3 | probable | `backend/tauriBackend.ts::onAlarm` | alarm listener登録Promiseのrejectを処理せず、予約イベントを受信できない可能性。失敗通知・再登録がない。 |

### 追加指摘の必要テスト

- RES-P1-001: commitDrafts false/reject/timeout時にCancelJob/TrimAudio/NewProject/StartRecordingが実行されず、draftが残ること。
- RES-P2-001: waitFor/Save/CancelJobをdeferred Promiseで停止し、その間にcancel/replaceした場合、まだ実行していないNewProject/StartRecordingを呼ばないこと。
- RES-P3-001: minutesがInfinity（JSON exponent overflow）、小数、巨大値、未知の整数、文字列、負数の場合の復元方針を明確にし、UI選択肢外の値を拒否すること。
- RES-P3-002: listen登録reject時に未処理rejectionを発生させず、失敗状態を表示し、限定回数で再登録するか予約を安全に無効化すること。登録Promise解決前のunmountでもlistenerを残さないこと。

### 今回のレビュー完了範囲と未完了範囲（重要）

- 3 Passは、主要な永続化/音声/ASR/actor/VDoc/Batch/Tauri/UI/予約の重点経路に対する多角的な再レビューである。
- 全947 blobsを棚卸しし、ソース系775件の規模を再確認したが、775件すべてをこの追加ラウンドで行単位に精読したわけではない。今回の重点ファイル群以外のUI小コンポーネント、全generated contract、全fixture、全test、全script、全設定/依存ファイルについて、ファイル単位の精読完了台帳はまだない。
- 2026-12-28の過去レビューが扱った旧HEADから135コミット/300ファイルの差分を今回すべて個別精読したわけではない。差分300ファイル全件のレビュー完了とは扱わない。
- `cargo test/clippy/fmt`、`pnpm typecheck/test/build`、性能ベンチマーク、Windows実機・IME・sleep/resume・実音声デバイスの検証は今回実行していない。
- よってPhase 0のtree棚卸しは完了、Phase 1〜8は重点経路レビュー/反証まで実施したが、計画書の「全対象ファイルのレビュー状態が記録される」という完了条件は未達。全コードレビュー全体は **継続中** とする。P0=0は今回確認できた重点経路に限定した判定であり、全コードにP0がないとの保証ではない。
- 今回はレビュー結果と台帳の追記のみ。製品コード変更・テスト実行・mainへのマージは行っていない。

### 次の分割レビュー工程

1. **Stage 1: Rust全域台帳** — 225 Rustファイルをcrateごとに分類し、全ファイルを実装/テスト/bench/example/buildの区分で一件ずつ確認。各ファイルの公開API、unsafe/FFI、I/O、allocation、lock/thread、panic/error、境界値、対応テストを記録。
2. **Stage 2: Frontend全域台帳** — 463 TS/TSXファイルをapp/backend/component/preview/generated/testへ分け、全ファイルのstate/effect/cleanup、非同期command、データ変換、巨大文書計算量、a11y/focus/IME関連を確認。
3. **Stage 3: Tauri/Script/Config/Dependency** — Tauri全command/capability/CSP、全workflow、package scripts、PowerShell/shell/python、manifest/lockfile/localeを確認。
4. **Stage 4: 横断反証** — 保存/復旧、録音/ASR、予約、編集、exportの各経路を呼出元から永続化まで追跡。重複指摘を統合し、全ファイルのレビュー状態を確定。
5. 上記Stage完了後に本計画書の全コードレビュー完了条件を再判定する。修正はその後も別工程とし、ユーザーの明示指示なしに行わない。


## Stage 1 Rust分割レビュー追記（2027-01-02）

### 対象と実施状況

- 対象基点: `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232`。
- Git treeからRustファイル225件を再抽出。Tauri 12件、app-core本体/テスト/例、ASR adapter、audio、batch、contract、domain、editing、events、messages、os-process、startup-splash、store、vdoc、tools/pocを含む。
- 今回の追加ラウンドでは高リスク実装25ファイルを直接再取得し、行数・panic候補・unsafe/FFI・thread/lock・I/O・境界検査を確認した。これは225件全ファイルの精読完了ではない。
- 対象ファイル: `app-core/actor/{project_io,shutdown,asr_lane,edit_journal,recording}.rs`、`audio/{recorder,journal,reader,capture,playback}.rs`、`asr-adapter/{live,journal,engine}.rs`、`vdoc/{write,read,backup}.rs`、`batch/{publish,staging}.rs`、`events/pump.rs`、Tauri `lib.rs` / `export_file.rs` / `alarm.rs`、`domain/{structure,recognition}.rs`、`store/lib.rs`。
- 3 passは同じ対象の単純な読み直しではなく、(1)データ契約/境界、(2)並行性/寿命/メモリ、(3)unsafe/エラー経路/既存テストによる反証、に分けた。

### 1回目: API契約・データ境界

- project I/Oは世代/revisionを伴う非同期worker結果の反映、失敗通知、lock ownershipの切替を確認。startup recovery inspectionはactor thread外で実行し、結果をproject ID/revision付きmessageで戻す。
- audio recorder/journalは「まず録音journalへ渡す」構造、永続化境界、CRC/length/checked arithmeticを確認。readerは全音声を一括ロードせず要求位置近傍を読む設計。
- VDoc read/writeはZIP directory/entry上限、CRC/SHA、manifest/JSON/参照整合性、同一フォルダtemporary、fsync、read-back検証、renameの契約を確認。
- Batch staging/publishはowner stamp・identity/hash/sizeを照合する既存対策を再確認。
- このpassで新規のP0/P1確定指摘なし。

### 2回目: 並行性・寿命・メモリ

- app-core actorはASR wakeを1回256 item/20ms目安で処理し、ASR mailboxの件数/byte上限・pending統計を持つ。project open workerは上限4本とgeneration管理を持つ（既存結果と整合）。
- shutdownは30秒の呼出側上限と20秒の依存worker join budgetを持つ。unfinished save/recording/journal/markerがある場合にproject lockを保持し、遅延writerが次プロセスのprojectを上書きする競合を防ぐ。
- audio captureの入力callbackは変換とring buffer投入に限定し、allocation/lockを避ける設計。recorder workerとdevice stream ownershipを分離。
- ASR liveはengine worker、command queue、delivery/event pumpを分離。partialを最新値slotでcoalesceし、確定イベントはjournal経由の復旧経路を持つ。
- `retry_until_durable`、marker cleanup、recording tail persistenceは永続化不能時にbackoff再試行を続ける。これはデータ保持優先の明示設計であり、shutdownの待機上限・プロセス終了後のmarker/journal recoveryと一体で評価する。単独で無限loopバグとは判定しない。
- 新規のメモリ/速度P1/P2確定指摘なし。RSS/heap/latencyの新規計測は未実施。

### 3回目: unsafe/FFI・panic/error・反証

- `asr-adapter/engine.rs` のunsafeはnative ASR API呼出しとcallback pointer境界に集中。Engineはraw pointerを保持しSendにせず、LiveEngineの専用threadへ閉じ込める。CallbackContextはEngine所有Boxで保持し、native destroy後に解放する設計。callback panicはcatch_unwindでC ABI境界を越えない。
- `vdoc/read.rs` のunsafeは不正ZIP名等を表す内部error helper名であり、実際のunsafe blockではない。ZIPのoffset/size計算にはchecked arithmeticとdirectory上限がある。
- 主要ファイルで観測したunwrap/expect件数の大半はtest module内。件数だけでpanic欠陥と扱わず、production経路の到達可能性で分類する。
- project I/Oのthread spawn失敗はrecovery inspection failure eventへ変換される。shutdownではwriterが未完了ならlockを保持する。これらは前回レビューの安全策と整合。
- ABIの構造体size/offset確認はwrapper側で行われるが、配布native DLL内部のメモリ安全性・callback停止保証はRustソースのみでは証明できない。DLL version/hashと実機stressの継続検証が必要。
- 3回目の反証でも新規P0/P1/P2確定指摘はなし。native callback teardown、長時間worker retry、OS audio device切断は実機/故障注入試験未実施のためPASS扱いしない。

### Rust Stage 1の暫定判定

| 観点 | 判定 | 未完了事項 |
|---|---|---|
| API/データ契約 | 重点25ファイル確認 | 残りRustファイル200件のファイル単位確認 |
| 境界値/整数/形式 | VDoc・journal・audio・batch重点確認 | 全crateの全public function/deserialize境界 |
| 並行性/ライフサイクル | actor/ASR/audio/shutdown重点確認 | 全worker/lock/channelの全経路と故障注入 |
| unsafe/FFI | ASR engine/VDoc parse周辺確認 | 全unsafe block・native dependency全件台帳 |
| メモリ/速度 | allocation/queue/reader/callback構造の静的確認 | 全hot path計測、peak RSS、長時間試験 |
| panic/error | 重点ファイルのunwrap/expectとerror経路を抽出 | 全225ファイルのproduction panic到達性 |
| tests | 関連テストの存在・設計を照合 | 今回のテスト実行、mutation/故障注入再実行 |

### Rust全域での次の作業

1. 225件すべてを crate/file単位で台帳化し、未読/確認中/確認済み/テストのみ/生成物を区別する。
2. 重点25件以外のRust実装・build.rs・examples・integration testsを分割して精読する。
3. `unsafe` 全件を検索結果だけで終わらせず、各blockのSAFETY根拠・pointer lifetime・thread affinity・callback teardownを確認する。
4. production codeのunwrap/expect/panicをテストコードと分離し、呼出条件とユーザー影響を確認する。
5. 既存指摘RES-P1-001〜RES-P3-002はFrontend/Tauriとの横断指摘として保持し、重複計上しない。

**結論:** Rustの高リスク25ファイルに対する3観点レビューを追加した。新規の確定指摘はなし。ただしRust 225件全域の精読・全unsafe台帳・実行試験は未完了であり、Stage 1は「重点レビュー済み、全域レビュー継続中」とする。コード修正・テスト実行・mainへのマージは行っていない。


## Stage 1 追加バッチ: audio出力・OS/Windows・Tauri起動（2027-01-02）

### 対象

基点は引き続き `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232`。前回の重点25件と重複しない領域を中心に、次の20ファイルを直接取得して確認した。

- Tauri: `build.rs`、`about.rs`、`applog.rs`、`hung_page.rs`、`launch_files.rs`、`linux_render.rs`、`main.rs`、`startup.rs`、`window_ui.rs`
- Audio: `device_worker.rs`、`output.rs`、`player.rs`、`resample.rs`、`rf64.rs`
- OS/encoder/splash: `aac-encoder/{lib,media_foundation}.rs`、`os-process/{lib,win}.rs`、`startup-splash/{lib,win}.rs`

### 1回目: 入出力契約・境界値

- RF64 parserはチャンク数4096上限、fmt長40 byte上限、ds64 entry上限、checked offset計算、短いファイルのread errorを確認。read_atは要求フレーム範囲だけ読み、長時間音声全体を保持しない。
- AAC writerは44.1/48kHz、1/2chに制限し、入力のチャンネル整列を検査。最大65,536 frames単位で変換し、途中失敗後の継続/Finalizeを拒否する。
- resamplerは0 rate/channel/targetを拒否し、streaming pending/outputを持つ。finishは期待フレーム数へtrimする。
- Win32 process wrapperはOpenProcess後にGetProcessIdでPID一致を再確認し、OwnedHandleでclose ownershipを明確化。開始時刻のepoch加算はchecked。
- このpassで新規の確定データ破損指摘なし。

### 2回目: スレッド・メモリ・ライフサイクル

- DeviceWorkersはCAS予約枠で同時worker数を制限し、timeout後もorphanを上限に数え、終了後にjoin/回収する。
- DeviceOutputはopen 10秒、close 3秒、flush 200msの上限を持つ。出力callbackはring buffer、volume、played counterに限定され、allocation/Mutexを行わない。
- Player mailboxはpending controlsを5件に制限し、同種のseek/range/speed/volumeをcoalesce。productionのPlaybackSinkはCore actorへのchannel sendであり、callback自体は重いUI処理を実行しない。
- RF64はseek+要求長takeでデータを読む。AAC変換はブロック単位のPCM16 bufferを生成し、長さの上限を持つ。
- startup splashは専用threadでwindowを生成/破棄し、Tauri側のSHOW_ANYWAY/PAGE_WAITにも待機上限がある。
- 新規の確定P1/P2メモリ/速度問題なし。Player Dropのjoinは上限を持たないが、production sinkのcallbackは非ブロッキングchannel send、DeviceOutputのflushは200ms上限であるため、現時点でユーザー影響のある欠陥とは確定しない。filesystem readやOS APIの異常停止を含む故障注入は未実施。

### 3回目: unsafe/FFI・panic/error・OS資源

- Media FoundationはCoInitializeEx/MFStartupの成功時だけSessionを保持し、DropでMFShutdown/CoUninitialize。SessionはPhantomDataでthread affinityを維持。COM interfaceはSessionより先にdropされるフィールド順を確認。
- Media Foundation bufferはLock後にbytesをcopyしUnlockする。#Safetyコメントと入力block上限を照合。Lock成功時のpointer/length保証はOS API contractに依存し、実機Windowsでの故障注入は未実施。
- startup-splash Win32実装のunsafe blockを追跡。window procedureは専用threadのmessage loopから呼ばれ、paint内のDC/bitmap/font/brush/iconは通常経路で選択解除・解放される。
- GDI CreateCompatibleDC/CreateCompatibleBitmap/CreateFont/CreateSolidBrush等の失敗戻り値を一貫して検査していない。通常時のメモリ安全性問題とは見ないが、資源枯渇時にNULL handleを後続APIへ渡す可能性があるため、**P3確認候補**として記録する。現時点で再現・クラッシュは確認していない。
- OS process unsafeはOpenProcess/OwnedHandle/FILETIME output pointerに限定。pointerはstack上の書込可能値、handle lifetimeはOwnedHandleで担保される。
- Tauri hung-page/startup threadはAppHandle cloneを保持するが、用途は監視/遅延reveal。現コードに終了フラグのない永続threadがあるため、アプリ終了時のprocess lifetimeに委ねる設計を確認。thread増殖は起動時/管理時に一回であり、イベントごとに増殖する形ではない。
- 3回目でも新規P0/P1/P2確定指摘なし。GDI failure handlingのみP3候補。

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| RF64/AAC/Resampler境界 | 対象ファイル確認 | fuzz/property test、極端な長さの実機試験 |
| Audio worker/callback | 対象ファイル確認 | OS driver hang、device hot-unplug故障注入 |
| Windows unsafe/FFI | 対象ファイル確認 | GDI failure injection、Media Foundation故障注入 |
| Tauri lifecycle | 対象ファイル確認 | close/reopen/exit競合の実機再現 |
| panic/error | 対象ファイルのproduction/test分離を確認 | Rust全225件の全panic台帳 |

**新規指摘候補:** `RES-P3-003` Windows startup splashのGDI作成API失敗時のNULL handle検査不足。P3候補/未再現/修正禁止のため計画書だけに記録。既存P1/P2指摘への昇格根拠はない。

**結論:** 追加20ファイルについて、データ契約・並行性/メモリ・unsafe/errorの3passを実施。新規P0〜P2確定指摘なし。GDI資源生成失敗時の処理をP3候補として登録。Rust 225件全域の精読は引き続き未完了。コード修正・テスト実行・mainへのマージは行っていない。


## Stage 1 追加バッチ2: app-core actor / project / recovery / backup（2027-01-02）

### 対象範囲

基点 `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232`。前回未確認だったapp-core中核20ファイルを直接取得して静的確認した。

- actor: `actor.rs`、`actor/app_db.rs`、`actor/asr_recovery.rs`、`actor/audio_export.rs`、`actor/batch.rs`、`actor/engine.rs`、`actor/maintenance.rs`、`actor/recent.rs`、`actor/recognition.rs`、`actor/rename.rs`、`actor/voiceprints.rs`
- project/recovery/storage: `audio_cache.rs`、`backup.rs`、`db_backup.rs`、`lock.rs`、`project.rs`、`recovery.rs`、`settings_file.rs`、`voiceprint_backup.rs`、`child_process.rs`

前回25+20件との重複ファイルは今回の新規20件に含めていない。app-coreの全ファイルを確認したという意味ではない。大規模ファイルは全行の意味解析を終えたと誤認させないよう、確認した主要関数・範囲と未確認領域を分けて扱う。

### 1回目: 契約・データ整合性・永続化

- Actorは単一writer threadを中心にCommand/ASR/recording/save結果を順序付きMessageへ集約。project open結果にはrevision/tokenを伴い、古い結果の反映を避ける構造を確認。
- Project saveはsnapshotを別workerへ渡し、save resultとrevisionをactorへ戻す。保存・別名保存・lock handover・closeの状態が分離されている。
- Recoveryはactive markerを完全なJSONとして一時ファイルへ書きfsync後に公開。復旧・tail repair前にmarkerを取り直し、所有者一致を確認してから削除する。emergency partはmain journalへ統合後に再読照合し、成功確認前に元partを消さない。
- Lockはownerにhost/PID/process start/instanceを含め、判断不能なownerを生存扱いに寄せる。claimのpending fileをsyncしてから公開し、stale claimの回収をOS guard下で行う。
- DB backupはsealed DBとmetadataを別々にstageし、metadataはsync後にrename、directory syncを行う。restore/pruneはclaimを見て並行restore中の世代を除外する設計を確認。
- Audio exportは同一フォルダtempへ書きsync後にreplaceし、既存ファイルを途中書込みで破壊しない構造。
- このpassで新規の確定P0/P1データ損失指摘なし。

### 2回目: 並行性・寿命・メモリ・速度

- Actor stateの変更をactor threadへ限定し、callbackはchannelへ通知する。subscriber panicはcatch_unwindで捕捉して購読解除する方針を確認。
- Recognition start/terminalはpending token、project/core revision、journal generationで関連付け、古いworker結果が新しいjobへ混入しないようにする。
- Engine replacementはgenerationで古いengineのdeliveryを捨て、旧engine停止を別threadへ逃がす。recognizer共有lockはengine/voiceprint側の短いアクセスに限定する設計。
- Project/recovery/audio cache/backupは大きい音声データの全体複製を避けるreader/snapshot/cacheを持つ一方、cache hit時のhash再計算やbackup list/metadata走査などはファイル数に比例する。今回の静的確認だけで性能欠陥とは断定しない。実データ件数で計測が必要。
- Audio export workerはsourceを所有して非同期に処理し、結果をactorへ通知する。actorの終了時にexport workerを明示joinするフィールドは今回の範囲では確認できなかった。終了時の書き出し継続/キャンセル仕様を確認する必要があるため、**P3ライフサイクル確認候補**とする。既存ファイル破損の証拠はなく、P1/P2へは昇格しない。
- 既存のshutdown save/feed/recording worker join budgetとlock保持は再確認。今回の対象で新規P1/P2メモリ/速度指摘は確定しなかった。

### 3回目: panic/error・競合・故障経路の反証

- unwrap/expectの出現数が多いproject/db_backup/lock/recoveryは、テストmodule内のassertion/fixtureが大きく件数だけではproduction panicを意味しない。production経路とtest-onlyを分離して判定する必要がある。
- recovery markerのpublishにhard-link対応とexclusive-create fallbackがあり、marker削除はowner照合付き。scan-to-inspect raceはdestructive repair前のmarker再取得で閉じる設計を確認。
- lock ownerのPID再利用はprocess start identityで識別。Linux proc statのcommに空白/括弧が含まれる場合も最後の')'からfield 3を読む。権限等でprocess状態が不明ならstaleと断定しない。
- DB backupのmetadata/sealed fileは世代claimを使いrestore/prune競合を抑止。残った一時ファイルのpruneとI/O failureの全組合せは今回すべて追跡できていない。
- Actor callback panic隔離とASR journal failure stop signalを確認。すべてのthread spawn failure・sender disconnect・worker panicの全分岐を今回の20ファイルで完全追跡したわけではない。
- このpassで新規P0/P1/P2確定指摘なし。Audio export shutdown ownershipはP3確認候補として登録。

### 追加指摘・候補

- `RES-P3-004`: audio export workerのshutdown ownership/終了時挙動が不明瞭。Actorはaudio_exporting状態を持ち、workerは完了通知をchannelへ送るが、shutdown join対象として明示管理されていることを今回確認できなかった。仕様（終了時に完了まで待つ/キャンセル/OSに任せる）と実際のプロセス終了時挙動を確認する。再現未確認、データ破損未確認、P3候補。
- 既存 `RES-P1-001`〜`RES-P3-003` は重複計上せず継続管理。

### Stage 1 app-core追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| Actor/Command ordering | 中核関数を確認 | actor.rs残り全message分岐・全subscriber path |
| Project save/open/lock | 主要関数を確認 | project.rs全public/private helperの全経路 |
| Recovery/marker/emergency | 主要関数を確認 | 全fault point×crash windowの再実行 |
| DB/voiceprint backup | 主要関数を確認 | prune/restore全競合・暗号化失敗故障注入 |
| Engine/recognition | 主要関数を確認 | worker panic/disconnect全経路・native callback連携 |
| panic/error | 件数抽出と一部production/test分離 | app-core全ファイルのpanic到達性台帳 |
| 性能/メモリ | 静的構造確認 | 実データ規模でのRSS/latency/throughput測定 |

**結論:** app-coreの追加20ファイルを3観点でレビューし、新規P0〜P2確定指摘はなし。RES-P3-004を終了時worker ownershipの確認候補として記録。Rust 225件全域の精読は継続中。コード修正・テスト実行・mainへのマージは行っていない。


## Stage 1 追加バッチ3: app-coreの入力・認識供給・射影・設定（2027-01-02）

### 対象範囲

基点 `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232` の次の9ファイルを直接取得し、実装と同一ファイル内テストを確認した。

- `crates/app-core/src/dictionary_csv.rs`
- `crates/app-core/src/enroll_quality.rs`
- `crates/app-core/src/fault.rs`
- `crates/app-core/src/feeding.rs`
- `crates/app-core/src/input_device.rs`
- `crates/app-core/src/key_bindings.rs`
- `crates/app-core/src/learning.rs`
- `crates/app-core/src/lib.rs`
- `crates/app-core/src/projector.rs`

大規模な `core.rs`、`playback.rs` 等は今回の取得出力で全範囲を検証できていないため、このバッチの完了件数に含めない。レビュー対象9ファイルは基点SHAの内容を確認した。テストは実行していない。

### 1回目: API契約・入力境界・データ整合性

- Dictionary CSVはUTF-8/BOM・BOM付きUTF-16を分岐し、CSV quoting、quoted newline、double quote、TSV、列名順序、alias重複、store共通検証を扱う。ファイルサイズ上限は16 MiB。
- UTF-16 decodeは `chunks_exact(2)` を使うため、BOM後のbyte数が奇数でも末尾1 byteを黙って捨ててdecodeが成功し得る。破損ファイルを不正形式として拒否せず、内容欠落した状態で取り込む可能性がある。**RES-P3-006**として登録する。現時点で実データ損失の再現は未実施。
- Input deviceは選択IDの存在、meeting loopbackの両デバイス、デバイス変更時のchannel設定リセット、meeting時のchannel選択禁止を確認。チャンネル番号は利用可能数を超える場合に拒否する。
- `set_input_channels` のエラー表示で `over + 1` をu16のまま計算する。利用可能チャンネル数が取得でき、かつ入力値が65535の場合、debug overflow panicまたはrelease wraparoundで誤ったチャンネル番号表示となる。**RES-P3-005**として登録する。通常UIがこの値を送る経路は未確認であり、P2にはしない。
- Key bindingsは件数・操作名・キー数・キー長の上限、操作重複、同一操作内の大文字小文字を無視したキー重複、versioned import、atomic exportを確認。
- Enrollment qualityは20ms frame、noise percentile、voice threshold、voiced duration、clipping ratioを分離して計算。空/短い入力は明示的に品質NGへ分類される。
- Learning candidate抽出は共通prefix/suffixを用いて変更区間を切り出し、漢字/カタカナ/英数字の語境界と長さ、control char、追加のみのケースを確認。
- このpassで新規P0/P1/P2確定指摘なし。

### 2回目: 並行性・メモリ・速度・長時間入力

- Feedingは音声を約1秒単位でrecognizerへ供給し、proceedでcancel/throttleを判定。file inputはread_atで範囲読込し、16kHz変換、meeting echo lead、mute範囲、damage範囲を扱う。
- Feedingの一時PCMはchunk/block単位で作られる。長時間ファイル全体を一度にPCMへ展開する経路は今回確認範囲にない。一方、EchoRemoverの実装・内部保持量は別crateの責務であり、app-coreだけで上限を証明しない。
- Projectorはsegment Arcの同一性とchunk差分を利用し、変更範囲だけを作り直す。changed_partは共通prefix/suffix、chunk_window/segment_windowで影響範囲を限定し、overlay差分も確認。ランダムな編集列で全体projectionと一致させるテストが存在する。
- `projector.rs` の現行テストは40回の乱択変更系列を実装しているが、今回実行していない。これは静的確認でありPASS結果ではない。
- Learningは編集対象segment IDを重複排除し、同じ候補の辞書検索をHashMapで共有する。大きな全文書の全件比較を毎回行う形ではない。
- Fault injectionはthread-local stateを用い、通常失敗・crash相当panic・nth hit・継続失敗・記録・子プロセスpauseを分離。試験用の仕組みでありproduction buildではpointはno-op。
- Key binding validationのHashSet、CSV parseの容量予約、音声供給のblock単位処理に明確な無制限のproduction queueは見つからなかった。
- 新規の確定P1/P2メモリ/速度指摘なし。性能計測・peak RSS・長時間試験は未実施。

### 3回目: panic/error・故障注入・反証・テスト実効性

- CSV parserは不正UTF-8、UTF-16 surrogate error、閉じていないquote、空語、重複語、store validation failureをエラーへ変換する。奇数byteのUTF-16だけは上記P3候補として残る。
- Input deviceの未検出/列挙失敗は選択変更を拒否し、選択済みデバイスが抜けた場合はselected_missingとして示す。黙って既定デバイスへ切り替えない契約と整合。
- Key binding importはread_versionedと共通checkを通し、失敗時に既存設定を置換しない。exportはatomic writerを利用。
- Fault injectionの子プロセスpauseはtest-onlyで、環境変数指定時に最初の該当pointでrelease fileを待つ。試験の親側がreleaseを作らない場合に子が待ち続ける設計だが、対象はテスト補助であり製品runtimeの欠陥とは扱わない。
- Projectorの差分適用はbase revision、anchor、remove ID列、chunk index/lengthを検証し、不整合時にNoneを返す。ランダム差分テストと全体projection比較がある。
- Enrollment qualityのpercentileはlevelsが空でないことを呼出側で確認してから使用。空入力は早期returnする。NaN/Infを含む入力の品質ポリシーは明示的に定義されていないが、今回の呼出元横断確認だけでは到達可能な不具合と確定できず、指摘には昇格しない。
- 3回目の反証で新規P0/P1/P2確定指摘なし。RES-P3-005/006は境界入力時の表示・不正形式受理の軽微な堅牢性候補として維持する。

### 追加候補

- `RES-P3-005`: `crates/app-core/src/input_device.rs` の `set_input_channels`。利用可能数を超えたchannel indexを表示する `over + 1` がu16演算。65535の入力でdebug overflow、release wraparoundの可能性。入力境界テストが必要。
- `RES-P3-006`: `crates/app-core/src/dictionary_csv.rs` のUTF-16 decode。BOM後の奇数byteを `chunks_exact(2)` が捨てるため、末尾byte欠落を検出できない。奇数byte拒否のテストが必要。

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| CSV/設定入力 | 主要parse・validation経路確認 | malformed UTF-16・CSV fuzz/property test |
| Device selection | selection/missing/meeting/channel経路確認 | 65535境界・driver変化・実機hot unplug |
| Recognition feeding | file/range/continued/joinedの主要供給経路確認 | echo remover内部・長時間実測・reader故障注入 |
| Incremental projection | 差分構造・反証テストコード確認 | テスト未実行・巨大文書benchmark |
| Fault injection | test-only lifecycleとthread-local state確認 | 全永続化pointの実行網羅は別工程 |
| Enrollment/learning | 品質指標・候補抽出ロジック確認 | 実音声の閾値妥当性・非finite input policy |
| panic/error | 取得9ファイルの主要production経路確認 | app-core全ファイルのpanic到達性台帳 |

**結論:** app-core追加9ファイルに対し、契約/境界、並行性/メモリ/速度、panic/error/反証の3passを実施。新規P0〜P2確定指摘はなし。P3候補RES-P3-005/006を登録。今回テスト実行・ベンチマークは行っていない。コード修正・mainへのマージは行っていない。Rust全225件の全域レビューは継続中。


## Stage 1 追加バッチ4: domain基礎型・Unicode編集・editing session（2027-01-02）

### 対象と取得範囲

固定基点 `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232` から以下の9ファイルを全体取得して確認した。

- `crates/domain/src/error.rs`
- `crates/domain/src/ids.rs`
- `crates/domain/src/position.rs`
- `crates/domain/src/text.rs`
- `crates/domain/src/timeline.rs`
- `crates/domain/src/transcript/segment.rs`
- `crates/domain/src/trim.rs`
- `crates/editing/src/session.rs`
- `crates/editing/src/text_edit.rs`

追加で `transcript/document.rs`、`editing/change.rs`、`editing/undo.rs`、関連editing testファイルを取得し、主要な契約と実装断片を確認したが、今回の出力で全範囲を精査できていないため完了件数には含めない。これらの大規模ファイルの全域レビューは未完了。テストは実行していない。

### 1回目: 型/API契約・境界値・データ整合性

- `Id16` は16byte固定、ASCII小文字英字/数字のみを受理し、typed IDは同一表現を共有する。RandomIdSourceは衝突時に最大64回再生成し、OS乱数を利用。
- `SampleRange` は半開区間かつstart<endを型生成時に保証。contains/intersects/hullは半開区間の意味と整合。
- `SampleRate` はNonZeroU32で0Hzを排除。sample/time変換はu128中間値を使い、通常のu64 sample位置のto_elapsedで中間積overflowは起きない。
- ただし `SampleRate::from_elapsed` はDuration×sample rateをu128で計算後、u64へtry_fromしてexpectする。外部から非常に大きいDurationを渡すとpanicする公開APIである。**RES-P3-007**として記録。音声アプリの通常再生長では到達しにくいが、API境界としてpanicをResult/Optionへ返すか、入力上限を明記する余地がある。
- TextPositionはSegment IDと書記素offsetで保持し、locate/locate_rangeで存在・offset・順序を検証。Segment間の順序はdocument indexで判定。
- Segment::newは空文字、改行、書記素クラスタ結合で不安定になる配列を拒否。先頭文字のparagraph属性はSegmentMarksへ正規化。with_charsは既存marks/editedを引き継ぐ。
- trimは音声keep範囲とのoverlapを使い、残す文字の時刻を新音声の先頭へ移動し、IDを保持。時刻なし文字は直前（先頭は次）のalignmentに従う契約。
- Text editは入力文書を直接変更せず、新しいDocumentを返す。範囲をlocate_rangeで検証し、改行は段落境界へ変換。書記素境界の安定性はSegment::newで再検証。
- このpassで新規P0/P1/P2確定指摘なし。

### 2回目: メモリ・速度・編集セッション・Undo/Redoライフサイクル

- EditSessionはbase/workingの文書を保持し、未確定編集のscopeをHashSetで管理。workingを更新する唯一のapply経路でscopeを更新する構造。scopeの差分再計算を読み取り側で繰り返さない。
- 未確定編集中はscope外Segmentへの移動/編集を拒否し、commitはbase→working差分を最新currentへ適用する。編集中に届いたscope外のASR Finalを維持する狙いと実装が整合する。
- Text editのinsert/delete/replaceは必要なSegmentだけArcを差し替える。SegmentReplacementsは発話ごとに処理してfinishで全体へ戻し、「すべて置換」の文書全体再indexを操作回数分繰り返さない設計。
- trimは対象Segment/Chunkだけを再構築するが、残す文字列・alignmentをVecへ収集する。これは必要な新文書を作るための一時領域で、今回確認範囲に長時間音声全体のPCM展開はない。
- DocumentChangeは全体snapshotでなく変更Segment block/Chunk/lineageのみ保持。apply時は順序走査を優先し、anchor順が成立しない場合にsearch fallbackへ移行する。
- UndoHistoryは256件/概算64MiB上限を持ち、最新1件は保持する仕様。estimated_bytesはcapacityとネストしたヒープを概算するが、allocator overhead/shared Arc重複などを含まない概算値である旨が明記される。
- 新規の確定P1/P2性能・メモリ問題なし。大規模文書benchmark、長時間編集、peak RSSは未測定。

### 3回目: panic/error・競合・Unicode境界・テスト反証

- DomainErrorは失敗を値として返し、ErrorKindからUI contract codeへ対応づける。未知ID/不正位置/不正範囲/書記素境界違反を区別。
- TextPositionはoffsetがlenと等しい末尾位置を許可し、len超過を拒否。逆順rangeを拒否する。
- Unicode操作はgrapheme cluster単位。join_stableで隣接クラスタが結合する入力を拒否し、暗黙のUnicode正規化を行わない。
- Segment::with_paragraph_startsはstarts.containsを文字ごとに呼ぶためO(segment grapheme count × starts count)。同様の全件処理が高頻度/巨大Segmentで問題になるかは実測が必要。以前のsegment境界検索候補と同様、今回P2には昇格しない。大きなstarts配列の境界テスト/benchmarkは未実施。
- EditSession::commitはDocumentChange::apply_toでcurrent側の変更箇所の一致を検証し、競合時はStaleRevision系エラーで失敗する設計。scope外に届いたFinalを残すテストコードを確認した。
- Text edit testには複数Segment、段落途中、Unicode結合、500回の乱択batch replace比較が存在。Undo/session testにはstale revision、ASR Final到着、redo破棄、未確定編集のcommit/rollback、scope一致テストが存在。ただし今回はテストを実行していない。
- `Generation::next`、`RandomIdSource` は異常上限時にpanicする実装。世代u64枯渇/64回連続ID衝突は通常利用では非現実的で、仕様上のfail-fastと判断し新規指摘にしない。
- `text::is_boundary` はbyte_index>text.len()でassertする。引数範囲を守るAPI前提であり、呼出側が不正byte offsetを渡す経路がないかは今後の呼出元横断レビュー対象とするが、単体で欠陥とは確定しない。
- 3回目の反証で新規P0/P1/P2確定指摘なし。RES-P3-007のみ維持。

### 追加候補

- `RES-P3-007`: `crates/domain/src/timeline.rs` の `SampleRate::from_elapsed`。大きなDurationと高いsample rateの組み合わせでsample countがu64を超え、expect panicとなる。極端な入力境界だが公開APIのpanic契約として確認/テストが必要。

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| ID/time/position型 | 主要型と境界契約を確認 | from_elapsed極端値・API panic policy |
| Unicode/Segment | grapheme/paragraph/marks不変条件を確認 | UAX edge corpus・巨大Segment |
| trim | 時刻/文字/Chunk再配置の実装確認 | 全alignment組合せproperty test |
| EditSession | base/working/scope/commitの主要経路確認 | 複数ASR更新との実機並行検証 |
| Text editing | insert/delete/replace/batch設計とtest code確認 | テスト未実行・fuzz |
| Undo/Redo | 差分適用・予算・競合方針の主要断片確認 | change.rs/undo.rs全域・全分岐の精査 |
| Domain document | index/Chunk/Segment検証の主要断片確認 | document.rs全域・全生成経路の精査 |

**結論:** domain/editingの基礎型・Unicode・trim・編集セッション等9ファイルについて、契約/境界、メモリ/速度/ライフサイクル、panic/error/反証の3passを実施。新規P0〜P2確定指摘なし。RES-P3-007を登録。大規模change/undo/documentファイルは部分確認に留め、完了扱いしない。テスト/benchmark未実行、コード修正・mainへのマージなし。全RustおよびFrontend/設定等の全域レビューは継続中。


## Stage 1 追加バッチ5: DocumentChange・UndoHistory・TranscriptDocument（2027-01-02）

### 対象と取得範囲

固定基点 `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232` の次の3ファイルを行範囲指定で全体取得し、production実装と同一ファイル内test codeを確認した。

- `crates/editing/src/change.rs`（全体）
- `crates/editing/src/undo.rs`（全体）
- `crates/domain/src/transcript/document.rs`（全体）

前バッチで部分確認に留めていた3ファイルを今回の完了対象とする。関連する呼出元全域・統合テスト・実行時挙動は別スコープであり、今回テストは実行していない。

### 1回目: API契約・差分適用・文書整合性

- `DocumentChange::compute` は共有Arcのprefix/suffixを先に除き、残るSegmentをpointer identityで対応付けて変更blockを生成する。変更されていないSegmentの順序入替とlineage非追記をassertで拒否する契約を確認。
- `apply_to`/`revert_from` は期待するArc列を検証してから新しい文書を作る。対象が一致しない場合はStaleRevisionで失敗し、入力documentを変更しない。
- 通常経路はanchor順の単一走査、fallbackはblockごとの探索。anchor欠落・期待Segment不一致・Chunk不足はエラーにする。Chunk差分はHashSetで集合差を求め、元の並び順を保持。
- `finish_apply` は現在の文書に残ったChunk/Segment/lineageを保持し、変更対象だけを置換する。新規lineageは追記、Undoでは当該Arc identityの追加分を除く。
- `TranscriptDocument::new` はChunkを開始位置順にsortし、Chunk ID重複・Chunk overlap・Segment ID重複・Chunkと交差しないSegmentを拒否する。Chunkが非重複かつ開始順である前提で、Segmentごとにpartition_pointで最初の交差候補を探す。
- Segmentは文書順と時間順が一致しないことを前提に、`segments_of` は文書順を維持する線形走査。Chunk範囲検索はpartition_point後の交差候補のみ走査する。
- このpassで新規P0/P1のデータ整合性欠陥は確定しなかった。

### 2回目: メモリ予算・速度・Undo/Redo lifecycle

- DocumentChangeのheap見積りはVec capacity、Segment/Character text、LineageRecordのID配列を加算し、加算はsaturating。allocator overheadを含まない概算であることが明記されている。共有Arcを複数entryが保持する場合の重複計上は保守的な方向。
- UndoHistoryはUndo/Redo合計256件・概算64MiBを基準に古いUndoからevictし、最新1件が単独で予算超過することは仕様上許容する。Undo/Redo移動では合計保持量が変わらないためbudget再計算を省く。
- **RES-P2-002**: `UndoHistory::amend_segment` は既存Undo entry内のSegment Arcを差し替えた後、`enforce_budget` を呼ばない。また `extra_of_mut` はHeapSize対象のextraを可変参照で公開し、呼出側が容量を増やしても履歴予算を再評価する仕組みがない。したがって履歴記録時に64MiB以内だった履歴が、後続のamend/extra更新によって上限を超えたまま保持され得る。最新1件の例外とは別に、古いentryの増量でも起こり得るため、メモリ上限の保証に対するP2として登録。今回、実運用での超過量/RSSは測定していない。
- `enforce_budget` 自体はentry数/byte数の両条件で古いUndoから捨て、Undoが最新1件だけになった後はRedoの古い側から捨てる。単一巨大entryを保持する仕様もテストコードで明示される。
- `DocumentChange::compute` は共有prefix/suffixの除去後にHashSetを作り、Chunk差分もHashSet化。spliceの通常経路は単一走査を優先する。fallbackはblock数×文書長になり得るが、通常経路から外れる条件があるため実測なしで性能欠陥とは断定しない。
- `TranscriptDocument::clone` はindex/Chunk index/lineage ID setをArc共有し、Clone時のHashMap/HashSet複製を避ける。新文書構築時はindexを再構築する。
- `chunk_summaries_in` は指定Chunk部分に対してSegmentを1回走査し、交差するChunkのみを処理する。話者集合はVecで重複排除するため、話者種類数が大きい場合の二次比較余地はあるが、通常の話者数・実測値なしではP2にしない。
- このpassでRES-P2-002以外の新規確定P1/P2性能問題はなし。大規模文書benchmark/peak RSS/長時間Undo連続操作は未実施。

### 3回目: panic/error・境界値・テスト反証

- `splice_in_order` はanchorの探索位置を現在の走査位置以降に限定し、expected Arc列の一致を検証する。anchorが文書順に見つからない場合はfallbackへ移る。fallbackもanchorとexpected Arcの存在を検証する。変更適用の失敗時にUndo/Redo stackをpopしないため、履歴状態は維持される。
- `DocumentChange::compute` のassertは公開API上のpanic契約として明示されている。順序変更・lineage置換をサポートしない前提であり、今回対象の呼出元では編集差分生成の前提と整合するかを今後も横断確認する。
- `TranscriptDocument::new` はSegmentごとに最初の交差Chunkを確認すればよい。Chunkが開始位置順・非重複なので、最初のChunkが交差しなければ後続Chunkも交差しないという探索条件は成立する。
- `chunk_summaries_in` は `self.chunks[part]` を直接sliceするため、範囲外/逆転Rangeを渡すとpanicする。APIは有効なRangeを前提としているが、前提が型/戻り値で表現されていない公開メソッドである。内部呼出元が有効範囲を渡すかは呼出元横断レビューで確認する。現時点ではP3候補に留め、確定不具合にはしない。
- UndoHistoryのID採番はu64加算。極端な回数での枯渇は理論上あり得るが、通常運用上の到達可能性が極めて低く、今回の指摘にはしない。
- 同一ファイル内テストにはChunk差分の旧実装との一致、5,000 Chunkケース、300回の疑似乱数splice比較、Undo/Redo round-trip、件数/byte予算、nested extra heap、巨大entry、clear、positionの検証コードがある。これらはコード上の存在確認であり、テストPASSを意味しない。
- 3回目の反証で新規P0/P1はなし。RES-P2-002を維持し、Range panicはP3確認候補として記録。

### 追加指摘・候補

- `RES-P2-002`: `crates/editing/src/undo.rs` の履歴byte予算が、`amend_segment` による既存Segment Arc差替え、および `extra_of_mut` 経由のextra容量増加後に再評価されない。64MiBは概算上限であり厳密RSS上限ではないが、古いentryの増量が上限超過を持続させる経路がある。再現試験・RSS測定は未実施。
- `RES-P3-008`: `crates/domain/src/transcript/document.rs` の `chunk_summaries_in(part)` は無効Rangeでslice panicする。呼出側の範囲保証を横断確認し、必要ならAPI契約または境界テストを追加する。現時点で不正Rangeのproduction到達は未確認。

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| DocumentChange生成 | compute・prefix/suffix・block・lineage・Chunk差分を全体確認 | 呼出元全域の前提検証 |
| Undo/Redo適用 | fast/fallback splice・stale conflict・stack移動を全体確認 | amend/extra変更後の予算再評価 |
| Undo履歴メモリ | 件数/byte予算・eviction・nested extra計算を確認 | 実RSSと共有Arcの実測 |
| TranscriptDocument | 構築検証・index・Chunk検索・summaryを全体確認 | invalid Rangeの呼出元横断確認 |
| 性能 | 主要計算量とallocation構造を静的確認 | 巨大文書benchmark/peak RSS |
| panic/error | stale/error/明示assert/Range境界を確認 | 呼出元全域・fuzz/property実行 |
| tests | 同一ファイル内テストコードを全体確認 | テスト未実行 |

**結論:** 大規模3ファイルを全範囲取得し、契約/整合性、メモリ/速度、panic/error/反証の3passを実施。新規P0/P1はなし。RES-P2-002を新規登録し、RES-P3-008を確認候補として登録。テスト/benchmarkは未実行。コード修正・mainへのマージは行っていない。Stage 1の全コードレビューは未完了。


## Stage 1 追加バッチ6: domain構造編集・再認識アルゴリズム（2027-01-02）

### 対象と取得範囲

固定基点 `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232` から次の4ファイルを全行範囲で分割取得し、production実装・同一ファイル内テストコードを確認した。

- `crates/domain/src/structure.rs`（全体）
- `crates/domain/src/recognition.rs`（全体）
- `crates/domain/src/transcript/chunk.rs`（全体）
- `crates/domain/src/transcript/mod.rs`（全体）

前回までに確認済みの `transcript/document.rs`・`segment.rs` と型/APIを照合した。呼出元全域・実行テスト・fuzz・性能測定は未実施。

### 1回目: API契約・入力境界・データ整合性

- Segment splitは文字位置を先に検証し、文字時刻が順序立つ場合は時刻境界を採用。使える時刻がなければChunkFallbackの共有範囲または文字長割合による推定へ分岐し、推定不能はエラーとする。左右の文字時刻を境界側に合わせて除外し、Segment/Chunk lineageを記録。
- Segment mergeはID存在・文書順連続性を検証し、文字順を維持して新IDを発行。精度は全入力がSegment精度の場合のみSegment、言語は全入力一致の場合のみ保持。分割由来のChunk境界だけを系譜から復元して結合する。
- Chunk mergeは存在・重複排除・隣接性を確認し、Segmentは変更せず時間範囲を統合。Chunk/Segmentの構造操作はimmutable documentから新しいpartsを作り、最後にTranscriptDocumentの不変条件検証へ通す。
- Speaker replace/assignは対象文字だけを更新し、ID・文字順・alignmentを維持。span単位変更はspeaker span境界を利用する。paragraph/note/reviewedはmarksのみを変更し、note/headingはnormalizedで上限・形式検証。
- extract_chunkは選択端のSegment分割を後ろ側から実行し、選択範囲の文書順Segment/Chunkを一体で抽出する。複数Chunkにまたがる場合はjoin_into_chunkへ集約。
- move_chunk_edgeは隣接Chunk・音声端・min_lenを検証し、接している場合は共通境界を動かす。端のSegment文字移動は隣接・非重複条件を確認し、移動文字のspeakerを受け取り側に合わせ、paragraph印を外す。
- move_segment_boundaryは同一Chunk内の文書順隣接Segment、Segment精度、非重複、全alignmentがtoの正しい側にあることを確認してから範囲だけを更新。
- RecognitionWindowはbefore/afterの接続を検証し、targetを必ず含むinput rangeを生成。plan_recognitionはaudio frame境界、Chunk境界、Segment跨ぎを考慮して前後コンテキストを拡張する。
- recut_chunkは対象rangeに掛かる既存文字を前/中/後に分け、残る文字・marksを保持し、結果を対象rangeへclampしてSegment/Chunk/lineageを構築。結果が空なら失敗し、元documentを変更しない。
- Chunkは音声範囲を必須とし、Null Chunkは永続モデルに含めずRecognitionWindowのContextSlot::Nullで表す。RepresentativeSpeakerは補助情報でSegment文字の話者を上書きしない。
- このpassで新規P0/P1のデータ損失・整合性欠陥は確定しなかった。

### 2回目: メモリ・速度・長時間処理・計算量

- split/merge/speaker/marks操作はSegment/ChunkのArcを共有し、変更対象のみを新しいArcにする。Document構築時のindex検証/再構築コストは発生するが、変更ごとに本文文字列を全複製する構造ではない。
- plan_recognitionはChunk境界をBTreeSetへ集約し、境界検索をlog Nで行う。Segment跨ぎの拡張は範囲が変化する間反復し、結果のChunk/Segment IDは文書順走査で抽出。
- recognitionのcut/place処理は文字単位のVecを作る。これは文字列差し替えとalignmentの再構成に必要な一時データだが、入力範囲・文字数の上限はこのdomain API単体では確認できない。
- **性能リスク候補（未昇格）**: `text_runs` はheard×writtenの二次元DP表を2本確保し、時間窓内の文字数の積に比例して時間・メモリが増える。通常は再認識対象の短い時間窓に限定されるが、文字数のhard capをこの関数内では確認できず、巨大/異常入力では大きなallocationとなり得る。入力上限と実際の最大文字数を呼出元・native ASR境界まで追跡し、測定するまでP2確定とはしない。
- `structure::set_reviewed` は対象IDごとにVecをposition検索するためO(target数×Segment数)。一括全件更新時の計算量候補だが、通常の選択数と実測がないためP2へ昇格しない。
- `set_paragraph_starts`/Segment::with_paragraph_startsは文字ごとにstarts配列を検索しO(chars×starts)。前バッチ記録済みの候補と重複するため新規指摘にしない。
- `without_repeats` は端の近傍Segmentに限定し、重複文字数を逆順で探索する。全文書の全ペア比較ではない。
- このpassで新規確定P1/P2性能問題なし。長時間音声・巨大文書・ピークRSS・DP最大入力のbenchmarkは未実施。

### 3回目: panic/error・競合・故障経路・反証

- Split/merge/extract/move operationsは不正ID、非連続selection、Chunk非隣接、文字時刻の不整合、時間範囲不足をDomainErrorへ変換する。変更途中で失敗してもimmutable入力documentを変更しない。
- Recognition recutのfresh IDはdocument既存IDと今回予約済みIDの両方を拒否する。Chunk/Segment/lineageをまとめてwith_partsへ渡し、最終不変条件違反はエラーとなる。
- `move_text` は受け取り側Segmentが非空であることをSegment invariantに依存し、最後の文字を残すようcut indexを制限。rebuild時にalignmentを新しい範囲へclampし、空/逆転範囲はエラー。
- `RecognitionWindow::input_range`、plan_recognitionのSampleRange::new等のexpectは、private構造/直前の範囲検証により対象区間が有効であることを前提とする。音声長/targetの呼出元保証は別途横断確認する。
- `cut_places` の時刻なし文字の比例推定は `own.start + own.len() * (2*i+1) / (2*count)` のu64積を使う。極端に大きいSampleRangeと文字indexの組合せで積がoverflowし、debug panic/release wraparoundとなり得る。実際の音声サイズでは到達性が低いが、公開処理の境界算術として **RES-P3-009** に登録。u128中間値またはchecked arithmeticが望ましい。再現テスト未実施。
- `text_runs` は `(heard.len()+1)* (written.len()+1)` をusizeで計算しDP Vecを確保する。極端な入力で乗算overflow/巨大allocationの可能性があるが、時間窓・ASR出力上限の実際の保証を未確認のため、現時点では性能リスク候補に留める。
- `nearest_time` は前後各16文字だけを候補にする一方、crossed判定は左右alignment全体を走査する。最大32候補×文字列長の処理だが、候補数は固定であり今回P2にしない。
- 同一ファイル内のtest codeは確認対象に含めたが、実行していない。property/fuzz/境界値テストのPASS判定はしていない。
- 3回目の反証で新規P0/P1/P2確定指摘なし。RES-P3-009を登録し、DP二次計算量は未昇格候補として残す。

### 追加指摘・候補

- `RES-P3-009`: `crates/domain/src/recognition.rs` の `cut_places`。文字時刻がない場合の比例位置計算でu64積がoverflowし得る。通常の録音長では到達しにくいが、境界算術をchecked/u128化するかAPI上限を明記する必要がある。再現未確認。
- `text_runs` のDP表はO(H×W)時間・メモリ。入力長のhard capがdomain内にないため、ASR境界まで上限確認が必要。未昇格。

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| Structure split/merge | Segment/Chunk/lineage/marksの全関数を確認 | 呼出元横断・全組合せproperty test |
| Chunk edge/text movement | 境界検証・文字移動・alignment再構築を確認 | 競合/overlap/同時発話のproperty test |
| Recognition planning | context拡張・Chunk/Segment抽出を確認 | audio_frames/min_len極端値テスト |
| Recut/clear | cut/fill/carry/lineage全関数を確認 | malformed ASR結果・空range・重複range fuzz |
| Matching/repeat removal | settle_head/place_by_text/text_runs/without_repeatsを確認 | DP入力上限・大規模入力benchmark |
| Chunk model | Chunk/Lineage/RepresentativeSpeakerを確認 | serialize/DB境界は別crateで確認 |
| panic/error | 公開境界・expect/assert・算術を確認 | RES-P3-009再現テスト・呼出元横断 |
| tests/performance | test codeと計算量を静的確認 | テスト・fuzz・benchmark未実行 |

**結論:** domain構造編集・再認識関連4ファイルを全範囲取得し、契約/整合性、メモリ/速度、panic/error/反証の3passを実施。新規P0/P1/P2確定指摘なし。RES-P3-009を登録。text_runsの二次DPメモリ/時間は入力上限確認待ちの候補。テスト/benchmark未実行、コード修正・mainへのマージなし。Rust/Frontend全域レビューは継続中。

## Stage 1 追加バッチ7: ASR Adapter・Batch永続化/同一性/回復（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の以下12ファイルを全範囲取得して確認した。大きいファイルは行範囲指定で分割取得し、取得行数を照合した。

- ASR Adapter: crates/asr-adapter/src/error.rs、event.rs、library.rs、options.rs、power.rs、sys.rs、voiceprint.rs、lib.rs
- Batch: crates/batch/src/db.rs、identity.rs、recover.rs、lib.rs

既に別バッチで確認済みの engine.rs、live.rs、journal.rs、publish.rs、staging.rs とAPI・状態遷移を照合した。今回のテスト実行、ネイティブDLL/共有ライブラリを使った故障注入、Windows実機検証は行っていない。

### 1回目: ABI/API契約・入力境界・永続化整合性
- Library::loadはnative versionのmajor/minor/patchを解析し、header以降の同一majorだけを許可。AsrEvent/AsrConfigのnative struct sizeがRust側より小さい場合を拒否し、64bit環境のsize/alignment/field offsetテストコードも存在する。
- Native event文字列は最大1MiB、文字ごとの時刻は最大256Ki件、NULL/負数/0/上限超過を検証してからslice化する。callback中にアプリ所有値へコピーする契約を確認。未知event typeはUnknownとして保持。
- decode_fileはchannels 1..=64、rate 1..=768kHz、framesの符号、frames×channelsのchecked multiplication、isize上限、NULL buffer整合を検証。拒否時もNativeSamples Dropでnative bufferを解放する構造。
- EngineOptions/VoiceprintStoreOptionsはNUL、semicolon、equals等のoption separatorを拒否し、language tupleのcomma/colon区切りを個別検証。Partial cadenceは実行中変更可能な項目に限定。pathはlossy string化されるため、非UTF-8 pathの完全な往復性は保証しないが、Windows主体の製品要件と現行API契約に照らし今回新規不具合とは判定しない。
- Voiceprint JSONは必須field/type/statusをDeserializeで検証し、secondsのNaN/Inf/負値を拒否。profile IDの空文字も拒否。sample state文字列は自由文字列として保持するため、既知stateの列挙検証はnative schemaとの契約確認が必要。
- Batch DBはSQLite WAL + synchronous FULL + quick_check、schema version上限確認、Immediate transactionでstaging_id列を追加。enqueueは一括transaction。負のsize/progress/attemptsや未知state/stageは該当JobだけFailedに倒し、他Jobの一覧/実行を継続する。
- Jobの状態遷移、publish予定情報、staging owner stamp、入力identity fingerprint、recover時のsha照合を確認。Completed回復時は存在とsizeを確認し、Publishing/Unconfirmedではoutput/stagingのSHA-256を照合する仕様。
- このpassで新規P0/P1のデータ破損・ABI不整合は確定しなかった。

### 2回目: FFI lifetime・並行性・メモリ/速度・回復処理
- Library/API関数表はArcでnative library lifetimeを保持。NativeSamplesはallocator/free関数を保持してDropで1回解放し、immutable Derefのみを公開。VoiceprintStoreはSendのみでSyncではなく、&mut selfでnative DB handleへの同時呼出しを抑止。
- LiveEngine/Engine側のcallback contextはBoxで固定し、engine destroyまで保持する既存設計と照合。event callbackはnative pointerを越えて保持せずowned eventへコピーする。native callback停止・destroy順序の実行確認は未実施。
- VoiceprintStoreの各操作はnative側のfile lock/latest read-modify-write契約に委譲。ロック待ち・初回モデルロードでブロックする可能性があるためUI threadから呼ばない旨をAPI docsで明示。
- Batch fingerprintは先頭/中央/末尾各最大1MiB + sizeをhashし、大容量ファイル全体を登録時に走査しない設計。実行開始時のcontent SHAは別に全体読込する既存契約と区別した。
- Batch recoverはRunningのstageをowner stampで確認して削除しInterruptedへ、Publishingはoutput/staging SHAで冪等に再開。外部出力先が読めない場合は記録とstageを保持し、未確認を維持する。completedはsize checkのみで、公開後の意図的なユーザー編集を誤って「破損」としない設計判断と考えられ、SHA未照合を欠陥とはしない。
- **RES-P2-003**: crates/asr-adapter/src/sys.rs::read_string_rc はnativeが返す正の必要長を上限なく受け入れ、buffer.resize(len + 1, 0) で確保する。戻り値はi32なので理論上約2GiBまで単一allocationに進み得る。Voiceprint DB由来JSONやnative診断文字列が異常/破損時に巨大長を返すと、OOM・プロセス終了につながる可能性がある。nativeライブラリが信頼済み配布物である点から攻撃容易性は限定的だが、nativeデータ境界のresource capがないためP2候補として登録。上限値・エラー返却方法をAPI仕様と照合し、実データ上限を決める必要がある。再現・native fault injectionは未実施。
- 性能計測・peak RSS・長時間バッチ処理・voiceprint store lock contentionは未実施。静的に確認できた範囲で新規の確定P1はなし。

### 3回目: panic/error・native failure・DB破損・反証
- read_string_rc はnegative rcをerrorへ返す一方、positive lengthの最大値・整数変換後のallocation上限を検証しない。初回64KiB bufferから返却長を受けて再確保するため、nativeが異常長を返す境界は実装上到達可能。RES-P2-003を反証後も維持する。ただしnative実装の返却長契約・最大JSONサイズは別途確認が必要であり、実害を再現した確定クラッシュではない。
- Library::config は asr_config_init_sized のi32戻り値を無視している。現状はnative struct size照合後にRust側sizeで初期化し、zeroed configを基礎にする。init失敗が起きた場合に既定値設定失敗を検知できないが、native APIの戻り値仕様・失敗条件が未確認のため **RES-P3-010** の確認候補に留める。戻り値が常に成功/予約値である契約なら指摘を閉じるべきである。
- JobDb::enqueue は seq += 1、start はSQLite内で attempts = attempts + 1 を行う。seqがi64::MAXまで到達した場合はdebug panic/release overflowの可能性があり、attemptsがu32上限を超えるとread_jobが該当JobをFailedに倒す。現実的なJob件数/再試行回数から到達性は極めて低く、P2にはしない。DBを手動改変した場合の境界テストも未実施。
- JobDb::read_job は壊れた数値/未知state/stageを個別JobのFailedへ変換する一方、SQL列型そのものが不正でrusqlite getが失敗する場合はjobs全体の取得エラーとなる。SQLite型制約・DB破損検出と合わせた現行方針の範囲で、追加の不具合とは確定しない。
- InputIdentity::check_at はsize、同一path時のmtime/file identity、fingerprintを照合。fingerprintは全体hashではなくサンプルhashであるため、同じsize/mtimeを保ち、先頭/中央/末尾以外だけを書き換える敵対的/特殊なケースを数学的に排除しない。設計上の高速指紋であり、処理開始時に全体SHAを記録する別段階があるため、通常の同一性判定欠陥とは扱わない。
- recover のcompleted確認はsizeのみだが、公開後に利用者が出力ファイルを編集することを想定すれば、SHA不一致を一律lostにする方が誤検出となる。Publishing途中のみSHAを必須照合する現在の区別は合理的と判断。
- seal_file / unseal_file のnative buffer解放は成功時に確認。native APIが失敗時にもout pointerを設定する契約かは未確認。失敗時に非NULL bufferを返す契約ならリーク候補となるため、header/API契約の確認事項として残すが、コード欠陥とは確定しない。
- 3回目の反証で新規P0/P1なし。RES-P2-003を維持し、RES-P3-010を確認候補として登録。

### 追加指摘・候補
- **RES-P2-003**: crates/asr-adapter/src/sys.rs::read_string_rc。nativeのpositive required lengthにhard capがなく、最大約2GiBの再allocationへ進み得る。異常/破損native出力でOOMを誘発する可能性。native API最大長と実データ上限の確認、上限超過テストが必要。確度: probable / needs native contract confirmation。
- **RES-P3-010**: crates/asr-adapter/src/library.rs::Library::config。asr_config_init_sized の戻り値を無視する。native APIで失敗が定義されるか確認し、失敗時のAsrError伝播または無視可能な契約の明文化が必要。確度: needs native contract confirmation。

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| ASR ABI/struct | version/size/offset/alignとevent copyを静的確認 | 実native ABI実機照合・複数版compat |
| FFI pointer/lifetime | NativeSamples/VoiceprintStore/Callback ownershipを確認 | native failure injection・destroy race実行 |
| Options/voiceprint | separator・JSON schema・値検証を確認 | native最大応答長・sample state schema |
| Batch DB | schema migration、transaction、破損値隔離、state遷移を確認 | SQLite fault injection・大規模Job DB |
| Input identity | metadata/file ID/sampled fingerprintを確認 | 同時書換え競合・特殊FS/OS実機 |
| Publish recovery | Running/Publishing/Completedの回復契約を既存publish実装と照合 | disk full・共有フォルダ切断・native FS実機 |
| resource/performance | allocation/queue/scan構造を静的確認 | peak RSS・benchmark・native fault injection |
| panic/error | rc・整数・path・破損DBの経路を確認 | config init rc・seal/unseal failure ownership |

**結論:** ASR Adapter・Batchの12ファイルについて、ABI/API・整合性、FFI lifetime/メモリ/回復、panic/error/反証の3passを実施。新規P0/P1はなし。RES-P2-003を登録し、RES-P3-010をnative API契約確認候補として登録。今回テスト/benchmark/native実機検証は未実施。コード修正・mainへのマージは行っていない。全追跡コードレビューは継続中。

## Stage 1 追加バッチ8: Audio残領域・Meeting/Echo・Event generation（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の以下13ファイルを全範囲取得して確認した。長い echo.rs、meeting.rs、source_adapters.rs、extract.rs、events/pump.rs は分割取得または行数照合を行った。

- crates/audio/src/device_info.rs
- crates/audio/src/echo.rs
- crates/audio/src/extract.rs
- crates/audio/src/host.rs
- crates/audio/src/meeting.rs
- crates/audio/src/pulse.rs
- crates/audio/src/source_adapters.rs
- crates/audio/src/lib.rs
- crates/audio/tests/device.rs
- crates/events/src/generation.rs
- crates/events/src/lib.rs
- crates/events/src/pump.rs
- crates/events/tests/threading.rs

events/pump.rs は既存レビューで確認済みのため、今回の主眼はgenerationとthreading testとの再照合。native audio device、PulseAudio/PipeWire、WASAPI、macOS実機は未使用。テストは実行していない。

### 1回目: 音声フォーマット・同期・データ整合性
- EchoRemoverは16kHz stereo入力を固定hopで処理し、入力/出力の時間軸と長さを維持する設計。非finite PCMは0へ置換し、FFT/overlap-add、遅延推定、適応filter、gateの状態を確認。テストコードには近距離/遠距離echo、相手音声のみ、自分の声、重複発話、短い入力、NaN/Infがある。
- processはinterleaved sample列をpendingへ追加し、2*HOP単位で処理する。呼出しごとのreceivedカウントはinterleaved.len()/2を加算するため、奇数sample数で分割して呼ぶとフレーム数を過少計上する。通常のsourceはframe単位で供給する想定だが、公開APIはodd lengthを拒否/明示していない。finish時の出力長保証に影響し得るため **RES-P3-011** として記録。
- MeetingSourceは左右をmono/16kHzへConformし、片側の欠落・遅延・再接続・dropped frameを無音で補い、両側の時刻を合わせる。片側故障時に他方を継続し、両方故障時にFailedを返す。停止後はmicが稼働していた場合mic長、そうでなければPC音長を基準にdrainする契約を確認。
- Audio extractはAAC packetを再圧縮せずMP4/M4Aへ移し、timestamp、packet bytes、codec config、decoded shapeを読み戻して照合する。Matroskaの粗いtimestampはAAC frame lengthへ正規化し、範囲外末尾packetを除外。MP4 atom/offset/sample tableは32/64bit境界を検証して構築。
- PulseAudio monitorはsource indexを固定し、no_moveを指定。Float32LEの4byte単位でdecodeし、20ms fragmentを指定してcapture Writerへ流す。host選択はLinuxでALSAを通常I/O、PulseAudioをloopback専用に分離。
- このpassで新規P0/P1の音声時刻・チャンネル混線は確定しなかった。

### 2回目: ライフサイクル・メモリ・速度・device recovery
- Meeting laneはsource、queue、filled、stalled、resumed、anchor、reopeningを別状態で管理。queue alignmentはSLACK内で待ち、超過時は無音補完、遅着分をdiscard_lateで除去。reopenは専用threadで行い、受取先が無くなった場合はchannel send失敗でsourceをdropする。
- **RES-P3-012**: PickChannels::newの範囲外channel error文字列で c + 1 をu16演算する。channelsの入力はu16であり、c=65535は常に範囲外だが、debug buildでは加算panic、releaseではwrapして誤った番号を表示する。以前のinput_device.rsの同型境界問題と同じ根本原因群として扱える。再現テスト未実施。
- Conformはraw/converted/resampler bufferを再利用し、channel countが異なる場合だけmono mixして再配置。stop後のresampler残りをflushし、inner read panic時も書きかけの音をconvertしてからpanicを再送出する。Peak meterはintervalごとにchannel peakを通知。
- EchoRemoverはHISTORY/held/waitingを固定長またはHOLD上限で管理し、heldはlag推定待ち4秒上限。pendingはhop単位処理後に端数のみ保持する。queue全体の無制限増加は確認範囲で見つからない。
- ただしEchoRemover::render/Path::removeではhopごとにwindowed/time/ready/spectrum/estimate/error/power/step等のVecを複数生成する。16kHzで125 hop/s、2方向処理のためallocation頻度は高い。録音/ASRと同時実行するCPU・allocator負荷の候補だが、EchoRemoverが動く実スレッド、allocation数、RTF/RSSの計測がないためP2へ昇格しない。allocation reuseのbenchmark候補として記録。
- MeetingSource::reopenはcancel flagをretry sleep後に確認するが、open(true)呼出し中にはキャンセルを確認できない。OS/device openが長時間または永久停止した場合、Reopeningをdropしてもthreadはjoinされず残留する可能性がある。OS APIのtimeout保証とopen callback実装の確認が必要で、今回 **RES-P3-013** のlifecycle確認候補に留める。
- EventPumpはpending件数/概算payload byte上限、producer backpressure、shutdown時の限定超過受理、worker panic隔離、drain/close_within、thread spawn failureを実装。既存reviewのbounded delivery結論と矛盾する新規欠陥は見つからない。size estimatorはpayload概算でallocator overheadを含まない仕様。
- JobGenerationTrackerはMutex下でlatest generation/active setを更新し、cancel後の遅延eventを拒否。invalidate後もlatest mapは保持し、古いgeneration再利用を防ぐ。終了Job IDが無期限に増える場合のmap成長はあるが、Job ID lifecycle/retentionの実測がなく新規P2とはしない。
- 性能/peak RSS/長時間device reconnectは未計測。

### 3回目: panic/error・境界値・故障経路・反証
- **RES-P3-011**: EchoRemover::processはreceived += interleaved.len()/2を呼出しごとに計算する。odd length入力が複数callに分割されるとpending上ではsampleが後続callと組み合わさる一方、receivedは各callで切り捨てるため、finishの長さ計算が実際のframe数より少なくなる。API側でeven lengthを拒否するか、pendingを含む累積sample数からframe数を計算する必要。通常Sourceはinterleaved frame単位で渡すが、公開関数の前提は型/Resultで表現されていない。確度: confirmed by arithmetic, production reachability needs caller confirmation。
- **RES-P3-012**: PickChannels::newの範囲外channel表示にu16の c+1 overflow。エラー表示のみだがdebug panic/release wraparoundとなる。65535境界テストが必要。
- **RES-P3-013**: MeetingSource::reopenのopen(true)が停止しない場合、cancel後もdetached threadが残り得る。timeout/join policyを確認し、長時間block時の回復を故障注入する。確度: needs OS/API reproduction。
- extractのMatroska packet timestamp→frame変換はchecked/saturating処理を使う箇所と、next = at + lengthの通常加算を使う箇所が混在。極端な壊れたPTSでu64 overflowの理論可能性はあるが、symphonia timestamp上限・format parser validationと呼出元を未確認のため新規指摘へ昇格しない。
- loopback_silence_deficitはu128中間値を使い、Duration×rateの最大値でもu128範囲内。expected > emitted + 2*slack条件下でexpected-slack-emittedは正。通常の境界算術は成立。
- MeetingSourceのfinish/alignはmic live stateを先に取得してからdrainし、選んだlaneの長さへ揃える。required input、片側のみ、両側故障、drop/reopen、dropped frame、stopのテストコードを確認。
- Audio extract testsは複数fixtureのAAC packet identity/decoded samples/seek読み出しを比較。Echo testsは複数delay/own voice/overlap/nonfinite/short inputを含む。Event testsはgeneration stale event、multi-producer order、single-thread handler、panic isolationを含む。すべてコード上の存在確認で、実行PASSではない。
- 3回目の反証で新規P0/P1/P2確定なし。RES-P3-011/012を登録、RES-P3-013を確認候補として登録。

### 追加指摘・候補
- **RES-P3-011**: crates/audio/src/echo.rs::EchoRemover::process。odd-length interleaved inputを複数callに分けるとreceived frame countが過少計上され、finish時の長さ保証が崩れ得る。API前提明記/even-length validationまたは累積カウント修正と境界テストが必要。
- **RES-P3-012**: crates/audio/src/source_adapters.rs::PickChannels::new。範囲外channel 65535のエラー表示 c+1 がu16 overflow。checked/wider arithmeticと境界テストが必要。
- **RES-P3-013**: crates/audio/src/meeting.rs::Lane::reopen。open callbackが長時間blockした場合、cancel flagだけでは停止できずthreadが残留する可能性。OS/API timeout・join policyの確認が必要。
- EchoRemoverのper-hop Vec allocationは高頻度の性能候補として未昇格。実スレッド/allocator/RTF計測後に優先度判定する。

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Echo removal | lag/filter/gate/finishと主要test code確認 | odd-length API contract・per-hop allocation計測・実音声評価 |
| Meeting source | dual clock alignment/loss/reopen/stop確認 | OS device disconnect・open hang・long reconnect実機 |
| Audio extraction | AAC packet/timestamp/MP4 table/round-trip検証コード確認 | malformed container fuzz・巨大ファイル |
| Linux loopback/host | ALSA/Pulse separationとmonitor stream確認 | PipeWire/PulseAudio実機・source hotplug |
| Source adapters | channel pick/meter/conform/resampler flush確認 | 65535 channel・partial frame・異常rate境界 |
| Event generation/pump | generation invalidationとbounded queue/shutdown/panic処理確認 | stress test実行・長期Job map growth測定 |
| panic/error | odd frame/overflow/reopen cancellation経路確認 | native/OS fault injection・テスト未実行 |

**結論:** Audio残領域・Meeting/Echo・Event generation関連13ファイルについて、契約/データ整合性、lifecycle/メモリ/速度、panic/error/反証の3passを実施。新規P0/P1/P2確定指摘なし。RES-P3-011/012を登録し、RES-P3-013を確認候補として記録。Echoのper-hop allocationは測定待ち候補。今回テスト/benchmark/実機検証は未実施。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ9: Contract wire・Store DB・Domain/Editing test support（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の以下17ファイルを全範囲取得して確認した。command.rs、event.rs、store/src/lib.rs、editing testsは行範囲指定で分割取得し、u64 wire fieldの注釈も全ファイル横断で照合した。

- crates/contract/src/command.rs、common.rs、document.rs、event.rs、lib.rs、status.rs、wire.rs
- crates/contract/tests/contract.rs、wire_integers.rs
- crates/messages/src/lib.rs
- crates/store/src/lib.rs、tests/store.rs
- crates/editing/src/lib.rs、tests/text_edit.rs、tests/undo_session.rs
- crates/domain/src/lib.rs、testing.rs

contract/src/bin/export-ts.rs、contract tests、store testsはコードとして確認したが実行していない。Tauri IPCの実際のシリアライズ/生成TypeScriptとの実機照合は未実施。

### 1回目: wire契約・schema・永続化境界
- Commandはserde tagged enumでUI→Coreの操作を表し、document mutationにはbaseDocRevisionを付ける。CoreEventはtagged enumでDocumentSnapshot/Patch、Partial/Final、Status、Project、device、dictionary、batch等を表現。DTO自体は入力値の業務検証をせず、Core側で検証する責務分担。
- SamplePosはu64をJS numberへ写す際にMAX_SAFE_INTEGERをserialize/deserialize両方で拒否。Progress、DocumentView/Patch、Partial、recovery generation、eventのoptional u64 fieldsを横断検索し、すべてjs_safe/js_safe_optの注釈が付くことを確認。未注釈u64 wire fieldは今回の範囲で見つからない。
- Id16はwire上のString wrapperであり、16文字/ASCII制約をcontract deserializer自体では強制しない。Core/domainのtyped ID境界で検証する前提を確認。UIから不正IDが来た際の変換経路はCore command handler横断レビューで継続確認。
- DocumentView/SegmentViewは書記素offset、speaker spans、paragraph starts、suggestion、reviewed、notes、chunk links等を明示。DocumentPatchはbaseRevision/docRevisionと連続Segment block/Chunk blockを持ち、UIが不一致時に再同期する契約。
- StatusViewは録音取得境界と永続化境界を別々に持ち、保存失敗・engine状態・batch progressを分離。Progressのu64はJS-safe wrapperを経由。
- Store DBはWAL、foreign_keys ON、synchronous NORMAL、quick_check、schema version checkを実施。version1→2はcategory列追加で、VACUUM INTOによる移行前backup後に単一transactionでmigrate。新しいDB版は変更せず拒否。
- Storeのdictionary/category/term件数・文字数・alias数・boostを制限し、全体置換/import/transferはtransaction内で検証後commitする。common辞書削除禁止、dictionary ID衝突回避、同じ語の位置維持mergeを確認。
- このpassで新規P0/P1 wire契約破損・DB transaction欠陥は確定しなかった。

### 2回目: メモリ・計算量・migration・test coverage
- Storeのterm_positionsはHashMapで既存語を索引化し、merge/importでincomingごとに全件線形検索しない。MAX_DICTIONARIES=100、MAX_TERMS=20,000、MAX_ALIASES=16、MAX_CATEGORIES=500の上限がある。
- set_terms/write_termsは全語をtransaction内で置換。transfer_terms/importはsource/targetを読み、検証後に書き、途中エラーはtransaction rollback。import settingsも同一transaction内なので辞書検証失敗時に設定だけ残らない。
- all_dictionariesは辞書ごとにterms queryを行うN+1構造だが、辞書数100上限であり、今の規模で重大性能問題とは判断しない。
- backup_fileはread-only connectionからVACUUM INTOし、verify_fileはintegrity_check/schema version/summaryを確認。migration backupは初回のみ保持し、移行失敗時も元DBをrollback。
- contractは多数の型・optional/default/rename rulesを持つが、TS exportは生成物のため、生成差分とRust wire serialization testを同一CIで確認することが重要。今回のテストコードにはcommand/event roundtrip、JS safe integer境界、契約形状の比較が存在する。
- editing testsはUnicode段落境界、randomized text edit、undo/redo stale revision、ASR Final到着、scope差分の整合を確認するコードがある。domain testing helpersはtest-support feature限定で、production exportに含めない。
- 性能/DB大規模データ/peak RSS/移行中kill試験は未実施。

### 3回目: malformed DB・wire境界・反証
- js_safeは2^53-1を超える値をserialize/deserialize双方で拒否し、js_safe_optはnullをNoneとして保持。contract内u64 field検索でannotation漏れは見つからなかった。
- Store::check_textは空/前後空白/文字数超過/control charを拒否。読みはひらがな/カタカナ、boostはfiniteかつ0超〜10、aliasは16件以内、term重複は拒否。カテゴリも重複・空・制御文字・500件超を拒否。
- **RES-P3-014**: Store::terms / terms_inはdictionary_terms.aliasesをserde_json::from_str(...).unwrap_or_default()で読む。DB内のaliases JSONが不正なら、エラーにせず空配列へ置換して返す。後続のterms編集や辞書importでwrite_termsされると、不正JSONに残っていた可能性のあるalias情報を空として確定保存する。SQLite quick_checkはJSON意味検証をしないため、DBの意味的破損を検出できない。通常はStore自身が有効JSONを書き込むため発生頻度は低いが、破損DBを静かに正常データへ変換する挙動としてP3登録。read pathでStoreError::Corrupt/Sqlへ返すか、DB整合性検査でJSONを検証する方針が必要。
- Store::settingも不正JSONをNoneへ落とすが、schema shape mismatchを既定値扱いする明示契約であるため、aliasesの破損時dropとは区別し新規指摘にしない。
- Store::verify_fileはschema version1を許容し、version2で追加されたcategory列をsummary_ofでは参照しない。古いbackupの検査後にStore::openでmigrationする用途と整合するため欠陥とはしない。
- Store migration backupはbackup.exists()確認後にVACUUM INTOするため、複数プロセスが同時に初回migrationする場合にbackup作成競合の可能性がある。単一インスタンス制約/SQLite lockで防げるかはアプリ起動側の確認が必要で、今回P2には昇格しない。
- command/event DTOは長いVec/Stringをserde段階で上限拒否しないが、業務上限はCore handlerで検証する設計。Core command handlerのすべての入力上限は別バッチで照合する。
- 3回目の反証で新規P0/P1/P2なし。RES-P3-014を登録。

### 追加指摘
- **RES-P3-014**: crates/store/src/lib.rs::Store::terms / terms_in。aliases JSON parse failureをunwrap_or_defaultで空配列に変換し、後続保存でalias情報を失う可能性。破損DBの意味検証・エラー伝播を追加する必要。確度: probable / requires malformed DB fixture.

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Command/Event wire | enum/DTO/rename/optional/defaultを確認 | Core handler全commandの入力上限横断 |
| JS integer safety | 全u64 fieldを検索しsafe wrapper付与を確認 | TS生成artifactとの実CI照合 |
| Document projection | Segment/Chunk/Patch/Status schemaを確認 | UI patch applyの全分岐 |
| Store validation | term/category/name/boost/alias/件数制限を確認 | malformed DB semantic validation |
| Store transaction | set/import/transfer/migration/backupを確認 | concurrent app instance migration・disk-full kill |
| Memory/performance | HashMap indexing・件数上限を確認 | 20k terms/100 dictionaries benchmark |
| Test support | domain/editing/contract/store test codeを確認 | tests未実行・fuzz/property未実行 |

**結論:** Contract/Store/Domain・Editing test supportの17ファイルについて、wire/DB契約、メモリ/transaction/test設計、malformed input/error/反証の3passを実施。新規P0/P1/P2なし。RES-P3-014を登録。テスト/benchmark/TS生成比較は未実行。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ10: App Core settings・backup・lock・batch・import（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の以下10ファイルを全範囲取得して確認した。settings.rs、lock.rs、db_backup.rs、batch.rs、audio_cache.rsは行範囲指定で分割取得し、実装とtest moduleを照合した。

- crates/app-core/src/audio_cache.rs
- crates/app-core/src/backup.rs
- crates/app-core/src/batch.rs
- crates/app-core/src/child_process.rs
- crates/app-core/src/db_backup.rs
- crates/app-core/src/import_check.rs
- crates/app-core/src/lock.rs
- crates/app-core/src/project_metadata.rs
- crates/app-core/src/settings.rs
- crates/app-core/src/settings_file.rs

child_process/lock/db_backupのsubprocess・故障注入test codeを静的に確認した。テスト実行、実機OSのlock semantics、電源断試験、長時間batch/native hang再現は未実施。

### 1回目: state・data integrity・filesystem trust boundary
- AudioCacheは同一directoryのin-process gate + stable cross-process file lockを使い、quota/prune/copyを直列化。cache filenameはSHA-256+extension、再利用時はsame sizeだけでなくhash照合。copyは1MiB bounded buffer、temp file、sync、hash verification後rename。cancel時はtempを削除し、MAX_CACHE_BYTES=2GiBを超えるcacheを拒否。
- BackupStateはautosave/backupの起点・running/manual flag・project dirty/path/trimを分離。backup restoreは既知backup ID、project switch guard、target pathを確認。leftoverは起動時検査と利用者の明示回収/削除。
- Batch jobはinput identity、全体SHA-256、stop flag、engine readiness、realtime governor、per-job Core、staging、publish/recoverの順。Publishing stateではrecognitionを繰り返さずresumeを試み、Lost時だけ再認識へ戻す。進捗DB更新は1秒周期、stop pollは100ms。
- Shared project lockはcreate_newで所有権を確保し、host/user/PID/process-start/instanceを記録。読めない/他host/生存中/生死不明はfail closed。stale lock takeoverはstable OS guard + claim + observed bytes再照合で直列化。claimはpendingへwrite+sync後hard_linkで公開し、crash windowをtestする。
- App DB backupはSQLite VACUUM INTO、integrity/schema/summary検査、seal→unseal→size/SHA照合、manifest公開の順。manifestとsealed fileの両方がある世代だけlistに出す。create/extract/replace/pruneはOS operation lockで直列化し、世代上限7。
- Restoreはintentを先にsyncし、DB sidecarを先に動かし本体を最後にrename。失敗時はrollback、process kill時はstartup recoveryで旧/新DBのどちらかへ収束。sidecar collisionは全体をpreflightしてから移動。
- Settings importは16MiB上限、format/version、hotword/backup interval、辞書名/term validationを先に確認し、Store::importのsingle transaction後にmemory stateを更新。UI displayはobjectのみ受ける。
- Project metadata trimはrecorded_at/end_atをISO風日時として解析して切り取り秒を加減する。custom fields/extraを保ち、title/metadataをvdoc validatorへ通す。
- このpassで新規P0/P1のlock race・backup transaction破損は確定しなかった。

### 2回目: concurrency・memory・performance・recovery
- AudioCacheは同一directoryの複数instance間でもArc<Mutex> registryでgate共有し、OS file lockを併用。hash/copyは固定長buffer。全cache fileをquota計算するため、cacheが多数ある場合のdirectory scanはO(file count)だが、MAX_CACHE_BYTESが上限。SHA-256再確認コストは前回レビュー候補と同じく測定待ちであり、P2再登録しない。
- Batch EngineCacheは設定一致時だけrecognizerを再利用し、RouteをJobごとに付け替え、new_sessionで古いsessionを分離。設定変更時は古いengineをdiscardしてから新engineを作るため、model二重保持を避ける。stop時cancel、終了後feeder join、正常完了かつ次Jobありの場合だけcache keep。
- **RES-P3-017**: batch recognizeはFed::Finished受信後にfeeder.join()を無期限に待つ。stop時はrecognizer.cancel()をpoll loopから繰り返すため通常は解除される設計だが、native feed/finishがcancelで戻らない場合はJob threadが永久待機し、engine release/次Job処理も進まない可能性。native cancellation guaranteeとtimeout/reaper policyを故障注入で確認する。
- Lock claim guardはstable inodeで、OSがprocess crash時に解放。claim ownerのPID/start identityを照合し、経過時間だけでlive ownerを消さない。Linux /proc statのfield 22、Windows start ticks、macOS ps lstartを使う。legacy lockはprocessStart無しでもPID生存中なら安全側でactive。
- DB backup createはDBを一度Vecへ読み、seal、Vecをdropしてからunseal verificationするため、seal/unsealの同時二重bufferを避ける。全DBを一括VecにするためDBサイズに比例したpeak memoryは残るが、現行storeの辞書件数/語数制限と実DB規模を測定せずP2には昇格しない。
- DB backup testsはoperation lock競合、stale claim、crash point、restore/rollback/parent sync failure、WAL/SHM sidecar、multiprocess backup/restore/pruneを広く網羅するコードを確認。実行PASSではない。
- Settings stateはengine/dictionary/hotword versionを分け、hotword applyの古いversion結果を捨てる。辞書JSONはengine config生成時に作り、dictionary_versionで再生成を制御。設定値の上限はhotword 200、各word 64 chars、辞書側制約はStoreに委譲。
- settings read pathの一部はsetting/query errorを.ok().flatten().unwrap_or_default()で既定値扱いする。壊れたJSON shapeを既定値へ落とす仕様とSQL I/O errorの区別が曖昧なため、storage warningが漏れないかは候補。DB read fault injectionがなく、現時点でP2へは昇格しない。
- 性能/peak RSS/大量辞書/長時間cache prune/long-running batchは未計測。

### 3回目: path validation・date/time・I/O error・反証
- **RES-P2-004**: crates/app-core/src/db_backup.rs::finish_interrupted_restore はrestore-intent.jsonからdb/aside/restoredのPathBufをdeserializeした後、backup directory内への所属や期待されるpath関係を検証せずにis_file/rename/move_dbへ渡す。通常はreplace()がdbを実アプリDB、aside/restoredをbackup dir内に作るが、intent fileが壊れた/改変された有効JSONであれば、asideを任意の既存ファイル、dbを任意の不存在パスとして復元時にrenameさせる可能性がある。復元処理はDBを開く前のstartup pathで実行されるため、信頼できないintent pathを使った意図しないファイル移動・データ所在喪失の境界。dbはアプリDBとして許可されたroot/expected filename、aside/restoredはbackup dir配下の正規化済み専用prefix/nameに限定し、拒否時はintentを保持して何も動かさない必要。local data tampering/corruptionが前提で、外部remote exploitではないがdata-loss riskとしてP2登録。malformed-intent fixture未実施。
- **RES-P3-015**: crates/app-core/src/project_metadata.rs::delayed はdayを1..=31だけで検証し、月ごとの日数/閏年を検証しない。例: 2026-02-31T12:00を受理し、days_from_civilで別月の日付へ正規化してしまう。trim後のrecorded_at/end_atが誤った日付になる。日付の実在性を確認する境界テストが必要。
- **RES-P3-016**: crates/app-core/src/settings_file.rs::read_versioned はmetadata(path).len()で16MiBを確認後にstd::fs::readする。検査とreadの間に同じファイルが差し替え/拡大されると、上限を超えるbytesを無制限readするTOCTOUが残る。File::take(MAX_FILE_BYTES+1)等で実readを制限する必要。ローカル同時書換えが必要で通常到達性は低い。
- **RES-P3-017**: crates/app-core/src/batch.rs::recognize のfeeder.join()はtimeoutなし。cancelがnative feedを確実に解除する契約か確認し、解除不能時にJob threadを保持し続けない仕組みを検討。
- **RES-P3-018**: crates/app-core/src/settings.rs::Settings::use_store / refresh_dictionaries / engine_dictionary は複数のStore read errorを.ok()/unwrap_or_default()/skipで吸収する。破損JSON shapeをdefaultにするsetting()仕様とは別に、SQL I/O/DB corruptionの読み取り失敗まで静かに既定値/空辞書に見せる可能性。storage_problem/noticeへの伝播を確認する。現時点ではP3確認候補。
- Restore intentのdb/aside/restoredを正規化したpathで比較する実装は未確認。intent fileが存在しない/壊れている場合はエラーで保持するが、有効JSONのpath内容は未検証。RES-P2-004を反証後も維持。
- Lockのstale takeoverはclaim guard下でobserved bytesを再読込し、owner_process_alive==Some(false)を再確認してからremove。並行contenderのtest codeはthread/multiprocessでexactly one ownerを確認。競合の静的反証で追加欠陥は見つからない。
- Project metadata日付の不正例はテスト未追加。設定file size TOCTOU、batch cancel hang、Store read errorは故障注入未実施。
- 3回目の反証で新規P0/P1なし。RES-P2-004を登録し、RES-P3-015〜018を登録/確認候補化。

### 追加指摘
- **RES-P2-004**: crates/app-core/src/db_backup.rs::finish_interrupted_restore。restore-intent.json内のdb/aside/restored pathを信頼してrenameする前にroot/prefix/path relationshipを検証しない。改変/破損した有効JSONで任意のファイル移動・データ所在喪失につながり得る。確度: probable / malformed intent fixture and allowed-path contract required.
- **RES-P3-015**: crates/app-core/src/project_metadata.rs::delayed。日付が月内に存在するか/閏年かを検証しない。
- **RES-P3-016**: crates/app-core/src/settings_file.rs::read_versioned。metadata size checkとstd::fs::readのTOCTOUで16MiB上限を実readで保証しない。
- **RES-P3-017**: crates/app-core/src/batch.rs::recognize。feeder.joinにtimeoutなし。native cancel guaranteeを確認。
- **RES-P3-018**: crates/app-core/src/settings.rs。Store read errorを既定値/空一覧へ吸収する経路があり、DB read failure通知が漏れる可能性。

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Audio cache | quota/hash/temp/cancel/cross-instance lockを確認 | symlink/FS race・2GiB boundary・SHA cost benchmark |
| Project backup | due/running/restore/leftover stateを確認 | actor callback stale generation・filesystem fault |
| Batch worker | engine cache/route/governor/feeding/save/publishを確認 | native cancel hang・late callback stress・thread join timeout |
| Shared project lock | process identity/claim/guard/stale takeover/releaseを確認 | NFS/SMB lock semantics・OS実機 |
| App DB backup | seal/hash/manifest/prune/restore/WAL/intent recoveryを確認 | malformed intent path validation・large DB peak RSS |
| Settings | validation/version/apply/project overrides/dictionary commandsを確認 | Store read I/O error propagation |
| Import | audio probe/settings versioned import/size capを確認 | settings file read TOCTOU |
| Metadata | ISO-like time trim/title/extra preservationを確認 | calendar date validity tests |

**結論:** App Coreの10ファイルについて、state/filesystem integrity、concurrency/memory/recovery、path/date/error/反証の3passを実施。新規P1なし。RES-P2-004を登録し、RES-P3-015〜018を登録。テスト/benchmark/実機検証は未実施。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ11: Actor app DB・audio export・level test・recent・rename・voiceprint worker（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の以下6ファイルを全範囲取得して確認した。

- crates/app-core/src/actor/app_db.rs
- crates/app-core/src/actor/audio_export.rs
- crates/app-core/src/actor/level_test.rs
- crates/app-core/src/actor/recent.rs
- crates/app-core/src/actor/rename.rs
- crates/app-core/src/actor/voiceprints.rs

関連するdb_backup.rs、lock.rs、settings.rs、replacing.rs、actor shutdown worker join helperと照合した。actor全体のMessage dispatch/teardown順序は別バッチで継続確認する。実機OS・audio device・native voiceprint storeは未使用、テスト未実行。

### 1回目: Actor state・command validation・filesystem/data integrity
- App DB openはrestore intent recoveryをDB open前に実行し、recovery不能ならDBを開かずunavailableを通知。壊れたDBは有効な最新backupからextract/verify/replaceし、壊れた原本をasideへ保持。restoreはworking guard、backup ID確認、extract後にStoreを閉じ、replaceして再attach、失われる辞書/語を表示。
- App DB backup workerはDB path/DbBackups cloneを保持し、create結果をMessageでactorへ返す。worker spawn failureはworking flagを戻す。終了時backupはworking中なら待たずskipし、異常終了時のclaim/staging回復はdb_backup側に委譲。
- Audio exportは録音中/trim中/同時exportを拒否。sourceをcloneし専用threadでexportし、replace_withのtemp write→sync→replaceで既存targetを失敗時に保持。AACはWindowsのみ。written bytesを通知する。
- Level testはRecorderと排他、選択device/channelを使い20ms read、50ms meter event。停止時source.stop。shutdownは共有deadlineでjoinし、期限超過時はthreadをdetachする。通常stopはjoinする。
- Recent projectsは最大20件、project searchは各fileにつき最大20hitを返し、開くたび状態/permission/lock ownerを確認。remember/rename/forgetはStoreへpersist。検索は別threadで実行。
- Renameはtarget filename validation後、同一file判定、target symlink_metadata、new lock acquisition、自動backup yield、playback stop、rename、parent dir sync、held lock/recent/journal更新の順。
- Voiceprint操作はdedicated worker threadで1つずつ処理し、native store lock/model load中もActorは応答可能。attach時にold senderをdropし、new service threadを起動。backup folder unavailableはwarning付きでvoiceprint store本体の使用を継続。
- このpassで新規P0/P1確定なし。restore intent path trust issueは前バッチRES-P2-004として継続。

### 2回目: thread lifecycle・blocking・concurrency
- App DB backup workerはMessage senderとDbBackups cloneを保持。Actor終了中にworkingならexit backupを重ねず、OS process終了時はclaimとstaging cleanupに任せる。job threadは専用のDB lockでbackup/restoreを直列化する。
- Audio export workerのJoinHandleをActor stateへ保持せず、完了Messageのみでaudio_exportingをfalseに戻す。Actor shutdown時のcancel/join/reaperとの連携はこのファイル内にない。途中終了時はreplace_withのtemp残留可能性があり、**RES-P3-019** としてworker lifecycle確認を記録。
- LevelTestのshutdown stopはdeadline-aware helperを使うが、通常のstop_level_testはLevelTest::endでworker.join()を無期限に待つ。Source::readは20ms timeout指定のため通常は早く戻る想定だが、driver/native readがhangした場合Actor command/device change/recording startを止め得る。**RES-P3-020** として確認候補に記録。
- Recent search threadはActorがJoinHandleを保持せず、検索完了Messageで返す。連続検索の古い結果を抑止するgeneration tokenはこのファイルに見えず、Message queryをUI側で照合する必要がある。actor.rs dispatchを追加確認する。
- Voiceprint workerはchannel receiverを順次処理し、sender drop後も既にqueuedの操作を終えてから終了する。新store attachと旧workerの完了Messageが競合する可能性はあるが、Message dispatchで旧operation結果が現在stateを上書きするかをActor全体で確認するまで指摘へ昇格しない。
- Rename target existence checkとstd::fs::renameの間に外部processがtargetを作成すると、Unix renameのreplace semanticsでそのtargetを上書きし得る。アプリ内lockは外部processを拘束しない。**RES-P3-021** としてno-replace rename/atomic reservation確認候補に記録。
- Recent searchの各segmentでlowercase Vecを生成し、needleとのslice scanを行う。MAX_RECENT=20、MAX_HITS=20だがquery length上限はこのファイル内で見えない。UI/Core command validationと照合が必要。性能測定は未実施。

### 3回目: stale messages・failure・path race・反証
- App DB backup resultはMessage::AppDbBackedUpとしてactorへ返り、app_db_backup_finishedがworking=falseへ戻す。open_app_dbはstartup pathで一度呼ぶ設計のため、別DB attach後の古いbackup result競合は現状想定しにくい。Actor全体のshutdown dispatch確認を残す。
- Voiceprint attach時はold Senderをdropするが、receiverはqueue済みoperationを処理し続ける。old workerが送るVoiceprint completionはactor senderが生きていればdispatchされる可能性がある。operation結果はeventsを含み、new store stateに対してstale eventを出す可能性があるため、Actor Message handlerのgeneration guard有無を次バッチで確認する。確定P2とはしない。
- Recent search workerはActor senderへqueryとresultsをまとめて返す。複数検索が並行した際の順序はthread completion順で、呼び出し順ではない。UI側のquery一致確認がなければ古い結果が後着し得る。Actor dispatchとUI consumerの両方を照合する。
- Renameの同一file判定はcanonicalize成功時だけtrue。case-insensitive volumeではcase-only renameを同一fileとして扱い、lock fileを引き継ぐ。異なるfileならtarget symlink/dangling symlinkを含めsymlink_metadataで拒否し、新lock取得後にrename。TOCTOUの外部競合は残るが、通常のアプリ内競合はlockで防止。
- App DB restore pathの検証不足はRES-P2-004を維持。open_app_dbはfinish_interrupted_restoreをStore::openより前に呼ぶため、intent path検証をstartup recovery前に行う必要性を確認。
- Audio export temp cleanupはreplace_withのDrop/error pathに依存。Actor終了中にthreadが残ってもtargetのatomic replaceは完了前に行われないが、process killならtemp residueが残る可能性。data integrityよりresource cleanupの問題としてP3維持。
- Level test workerはsource.stopをread loop後に必ず呼ぶ。stop flagだけでreadを中断できる保証はSource実装次第。shutdown pathのbounded joinと通常stopのunbounded joinの差を確認。
- 3回目の反証で新規P0/P1なし。RES-P3-019〜021を登録し、voiceprint/recent stale message確認をActor全体レビューへ残す。

### 追加指摘・候補
- **RES-P3-019**: crates/app-core/src/actor/audio_export.rs::Actor::export_audio。worker JoinHandleを追跡せず、shutdown cancel/join/reaperを本ファイルから確認できない。process kill時にtemp residueが残り得る。Actor teardownとreplace_with cleanup確認が必要。
- **RES-P3-020**: crates/app-core/src/actor/level_test.rs::LevelTest::end。通常stopでworker.joinを無期限に待つ。Source::read timeoutがOS driver hangまで保証するか実機検証が必要。
- **RES-P3-021**: crates/app-core/src/actor/rename.rs::Actor::rename_project。target existence precheck後のstd::fs::renameに外部processとのTOCTOUがあり、Unixでは競合targetをreplaceし得る。no-replace renameまたはreservationが必要。
- Recent search stale result / voiceprint old worker completionはMessage dispatch/UI consumer照合待ち。現時点では指摘番号を付けず保留。

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| App DB actor | open/recover/backup/restore lifecycleを確認 | actor shutdown中worker・intent path validation (RES-P2-004) |
| Audio export | atomic replace/thread result/errorを確認 | shutdown join/cancel/temp cleanup |
| Level test | source/meter/stop/shutdownを確認 | device read hang・normal stop deadline |
| Recent projects | list/lock/search/snippet/persistを確認 | concurrent search stale result・query cap |
| Rename | same-file/new-lock/backup yield/rename/recentを確認 | atomic no-replace rename |
| Voiceprints | attach/dedicated worker/operation serializationを確認 | old worker stale completion generation guard |
| cross-thread | worker completion Message flowを確認 | actor.rs Message dispatch/teardown全体 |

**結論:** Actor app DB・audio export・level test・recent・rename・voiceprintsの6ファイルについて、state/data integrity、thread lifecycle/concurrency、stale message/path race/反証の3passを実施。新規P0/P1なし。RES-P3-019〜021を登録。voiceprint/recent stale messageはActor dispatch/UI consumer確認待ち。テスト/実機検証未実施。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ12: Core Actor mailbox・dispatch・shutdown（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の crates/app-core/src/actor.rs 全1484行を行範囲指定で取得して確認した。関連するactor submodule（app_db/audio_export/level_test/recent/voiceprints/recognition/shutdown/maintenance/project_io/engine/batch）、ASR lane metrics、shutdown helpersとdispatch順序を照合した。

### 1回目: message ordering・single writer・command boundary
- Actorはsingle writer threadでCoreを所有し、全command/messageをmpsc経由で順序処理。Audio/ASR/player/worker callbackはMessageへ送る。EventSink/StreamSink panicはcatch_unwindで購読解除。
- ASR deliveryと順序依存するJobFinished/InputModeUsed/AudioDamaged/EnginePanicked/Recording/Attach/Prepare/Shutdownの前にdrain_asr_laneを実行。1回のASR drain件数を区切る設計でもterminal messageが未処理deliveryを追い越さない契約。
- Command dispatch前にread_only_rejection、pending recovery中のLocked gate、OpenProjectの別thread化を実施。Save completionはsave_id/current saveを照合し、stale/duplicate completionがproject lock/recovery planを変えない。
- Prepareは最初のstartup taskとしてCore/Services/Engineを入れ替え、Attachを経由。Attachではservices/voiceprints/batch/maintenance/app DB/journal/device listを順に接続し、初期snapshot/recent/device eventを購読者へ配信。
- complete_commandはlock sync、accepted command後のplayback range更新、backup list refreshを行い、command resultを先に返してから同じActor threadでeventsをbroadcast。
- playback eventはstop後のlate positionをCore.playback_positionで拒否。FileProgressはOpen generation/Save ID一致時だけ配信。
- このpassで新規P0/P1 mailbox ordering/command raceは確定しなかった。

### 2回目: worker ownership・shutdown・backpressure・stale result
- Actorはfeed_workers/save_workers/recording_stopsをJoinHandleで追跡し、message loop中に完了workerをreap。shutdownは一つのdeadlineを全dependencyに共有し、level test/batch/edit journal/feeders/recordingを順に停止・join。timeout時はworkerをdetachし、journal/recording marker/project lockを保持して次回起動回復へ委譲。
- Shutdown後はreceiverに残るrecording/save/ASR eventsをdrain_shutdown_save_workで処理。録音tailのemergency persistence、journal_on_exit、app DB backup、active marker cleanup、project lock release、timer stop、project backup_on_exitの順を確認。
- CoreHandle::shutdownはworker handleをMutex下で一度だけtakeし、明示Shutdown message送信後、bounded join。Dropはshutdownを呼ぶ。ASR pipeline statsはrecognizer shared lockからcloneを取得した後、lockを保持せずstatsを読む。
- Voiceprint workerはMessage::VoiceprintにVoiceprintDoneを渡し、Actor handlerはgeneration/source identityを確認せずCore.voiceprint_finishedへ適用。attach_voiceprintsで旧senderをdropしてもqueued opは処理され、old worker completionがnew service attach後に届き得る。**RES-P3-022** としてstale worker result guard確認を登録。
- ProjectSearchはquery/resultsをMessageに格納するが、Actor handlerはrequest generation/current queryを確認せずbroadcastする。複数検索が並行した場合、古い検索が遅れて届いて新しい表示を上書きし得る。UIがquery一致を確認しているか未確認のため **RES-P3-023** としてActor/UI contract確認候補に登録。
- AudioExported/AppDbBackedUp/BackedUp/Voiceprint/ProjectSearchのworker completionは一部generation tokenを持たない。単一inflight制約やstartup-only attachがあるため即P2にはしないが、stale completionのactor lifecycle testが必要。
- Subscription IDはAtomicU64 fetch_addで発行。u64 wraparoundでID再利用する理論可能性はあるが、2^64回登録が必要なため現実的な不具合とは扱わない。
- shutdownではaudio export/voiceprint/app DB backup/recent search workerのJoinHandleを追跡していない。これらはbounded I/O/専用threadで、actor shutdown後はsender failureで終了またはprocess終了まで継続し得る。audio exportはRES-P3-019、voiceprintはRES-P3-022、app DB backupはclaim recoveryで保護される。Actor全体のshutdown budgetと各submodule teardownの整合を継続確認。
- このpassで新規P0/P1なし。

### 3回目: panic isolation・failure ordering・反証
- Sink panicはcatch_unwindでfalse扱い、ASR/worker callbackはsender failureを無視し、Actor thread panicへ伝播させない。CoreActor spawnだけはexpectでthread作成失敗時にpanicするが、startup failureとして扱う契約。
- Message::Openedはgenerationを比較し、current時だけopening.running/file progressを解除。Savedはcurrent save IDの一致を要求し、save completionの重複/古い順序を防ぐ。
- ASR terminal messageはlane drain後に適用。Shutdown時はpending_start signalをstop/failedにし、journal close、finish_job、deadline設定、feed worker join、recording stopの順。stop signal後のworker final eventsを外側のreceiver drainへ残す。
- Message::VoiceprintとProjectSearchにはgeneration guardがない点を再確認。VoiceprintDoneがnew serviceのCore stateに適用される実害はstore attach timing/operation payloadの確認が必要。ProjectSearchはquery文字列もeventへ含めるためUI側で古いqueryを捨てれば安全。いずれもActor単体での順序保証はないためRES-P3-022/023を維持。
- Message::AudioExportedはsingle active export flagを解除。Actor shutdown後のworker messageはreceiverがdropされるためsend失敗で終了するが、worker自体はjoinされず、processが生きていれば書出しを続ける。RES-P3-019を維持。
- Message::AppDbBackedUpはsingle app_db.working flagを解除。backup operation lock/claimによりprocess crash後のstaging回復はある。shutdown中にworkingであればapp_db_backup_on_exitは重ねて作らないため、最後の変更のbackupは次回周期/終了時に再試行される。明示的な終了時waitは未実施。
- 3回目の反証で新規P0/P1/P2なし。RES-P3-022/023を登録。

### 追加指摘
- **RES-P3-022**: crates/app-core/src/actor.rs Message::Voiceprint / actor/voiceprints.rs::attach_voiceprints。old voiceprint workerのqueued operation completionにgeneration guardがなく、new service attach後にstale result/eventを適用し得る。old/new service切替testが必要。
- **RES-P3-023**: crates/app-core/src/actor.rs Message::ProjectSearch。複数queryのcompletionをgeneration/current queryで制御せず到着順にbroadcast。UI consumerがquery mismatchを捨てる契約を確認し、必要ならrequest tokenを追加する。

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Actor mailbox | single writer、ASR ordering、command reply/event orderを確認 | stress test実行 |
| Save/Open completion | save ID/open generationによるstale result guard確認 | rapid open/save switch test |
| Shutdown | shared deadline、worker joins、recovery markers、project lock holdを確認 | detached export/voiceprint/app-db worker policy |
| Voiceprint message | dispatch順序確認 | stale worker completion generation guard |
| Project search | worker completion dispatch確認 | concurrent query/UI stale result guard |
| Playback/stream | late position rejection、sink panic isolationを確認 | subscriber churn stress |
| ASR stats | shared recognizer lock短時間取得を確認 | concurrent stats/engine replacement stress |

**結論:** Core Actor mailbox・dispatch・shutdownの全1484行について、ordering/command contract、worker lifecycle/backpressure、failure/stale message/反証の3passを実施。新規P0/P1/P2なし。RES-P3-022/023を登録。テスト実行なし、コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ13: ASR restart recovery・Engine replacement/journal routing（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の以下2ファイルを全範囲取得して確認した。engine.rsは861行を行範囲で分割取得し、journal tests/terminal failure testsまで静的確認した。

- crates/app-core/src/actor/asr_recovery.rs
- crates/app-core/src/actor/engine.rs

関連するActor Message dispatch、recognition start/terminal、ASR lane、settings dictionary/hotword version、asr_adapter DurableEventJournalを照合。テスト/benchmark/native engine実行は未実施。

### 1回目: journal identity・replay contract・engine generation
- recover_asr_journalはcurrent project path/held lock、dirty/saving/recording/recognition/pending state/audio tailを検証し、project bindingとowned journal candidateのproject/session/job/generation/content epoch/replay policy/lifecycleを照合。applied sequence cursorからreaderを開き、journal/session/snapshot cursorの一致とlast sequenceを確認。
- Active lifecycleはboundary saveを先に行い、Interrupted/Completedは保存済みplanを開く。PendingJournalRecovery token/project IDで非同期save completionを結び、boundary/final saveのdurabilityを検証してから次へ進む。
- Replayは1 turn最大128 recordsに制限し、ContinueRecovery messageでActor mailboxへ戻す。recordごとにCore.apply_recovered_journal_record、最後にRecoveryFinal save。失敗時はsource journal/owner sidecarを保持する。
- ActiveJournalはJournalOwner、project/job/generation、session ID、journal IDを保持。semantic Eventをmailboxへ送る前にdurable appendし、JournalReceipt(sequence)を付ける。Partialはjournalに書かない。terminal append前にcallback acceptanceを止め、journal write failureはfail-closedでstop/finalize signalを立てる。
- Engine generationをsink closureにcaptureし、active journalのengine_generationと一致しないsemantic eventをdrop。non-journal pathはreceiptなしで通す。Ready/Failed/other deliveryの扱いを確認。
- Engine config changeはrecording/feeding/pending_startがidleの時だけ。EngineFactory.createはnew generation sinkで作り、old recognizerは別threadでdrop。Ready後にlast_good更新。create失敗時はlast_good、なければenglish=false fallbackを試し、failed configを再試行しない。
- Hotwordsは別threadでset_hotwords、versionで古い設定変更結果を捨てる。辞書deltaは新engine作成までpending hotwordsへ足す。
- このpassで新規P0/P1 journal ordering/owner mismatchは確定しなかった。

### 2回目: resource/lifecycle・engine fallback・dictionary file
- Journal replayはbounded 128 records/turnでActorを長時間占有しない。reader/plan保持中はproject lockとpending_recovery gateで他commandを拒否。save boundary/finalのID tokenとproject IDを確認しstale completionを拒否。
- EngineSlotはshared recognizerをMutex<Option<Arc<dyn Recognizer>>>でvoiceprint workerと共有。set_recognizerはold Arc dropを別threadへ移し、Actorをmodel teardownで塞がない。EngineTurn側がold model releaseとnew model loadを直列化する前提。
- Dictionary JSONはcontent hash由来のfilenameで同一内容を再利用。write後に古いdictionary-*ファイルを削除するため、ASR data directory内の辞書ファイル数を抑える。surface_termsは旧辞書を読みpending termsを抽出。
- **RES-P2-005**: write_dictionaryは新dictionary JSONを書いた直後に旧dictionary-*を削除する。その後replace_engineで新設定のfactory.createが失敗すると、engine_failedはlast_good EngineConfig（旧dictionary path）でfallback createを試すが、その旧dictionary fileは既に削除済み。fallback recognizerが辞書を読めず再度失敗し、以前動いていた設定へ戻れない可能性。設定変更時の新モデルload失敗で発生し、辞書があった環境のrecognition availabilityを落とし得る。旧辞書fileをlast_good/active engineが不要になるまで保持し、fallback成功後にpruneする必要。コード経路から成立するためP2登録。
- write_dictionaryの新規ファイル作成はfixed temp name + write + rename。single Actorがdictionary_version変更時にだけ呼ぶためin-process concurrent writeは想定しにくい。process crashでtemp residueが残るが、次回同じnameのwriteでtruncateされる。symlink/外部process攻撃は別。
- Engine hotwords worker resultはversionのみをMessageに持ち、engine generationを含まない。engine replacementが起きてもuser hotword versionが同じなら旧engineの遅延結果が新engineのapply stateを上書きする可能性。**RES-P3-024** としてgeneration guard確認候補に登録。
- surface_termsはdictionary JSONをread_to_stringして全Vec<Value>へparseするため、dictionaryサイズに比例するpeak memoryを使う。Store側のterm limitsがあるが複数辞書合成JSONのサイズ測定は未実施。P2へは昇格しない。
- performance/large dictionary/engine load failover/native cancellationは未計測。

### 3回目: failure injection・stale callbacks・replay rollback
- Journal testsはstart barrier中のsemantic rejection、stale engine generation rejection、no-journal nonjournal path、append前sync/receipt、terminal barrier、journal write failure fail-closed、Partial除外、terminal append failureを確認するtest codeを持つ。未実行。
- Recoveryのrecord apply failure時はpending_recoveryをNoneにしwarningを返す。recordsの途中までCoreへ適用された場合に、保存前の部分replay状態をどのように戻すかはCore.apply_recovered_journal_record / open_journal_recovery_planのtransaction semanticsに依存。ここでは全体rollbackの証拠が見えないため、partial replay failure後のin-memory stateとretry semanticsをCore側で追加照合する課題として残す。P2には昇格しない。
- Engine replacementはgenerationをincrementしてold callbacksをdrop。ActiveJournal.engine_generationも更新し、new engine callbacksだけをcurrent journalへappend。old generationのnonsemantic Ready/Failedはsend_asr側のgeneration guardでdropされる想定で、Actor engine_deliveryもgeneration check。
- engine_failed fallbackでlast_good configを使うが、dictionary file pruningが先行するためRES-P2-005を反証できず維持。
- Hotwords Messageはversionだけでengine generationを照合しない。Core.hotwords_appliedもversionだけを確認するため、同じhotword versionのold engine failure/rejected resultが後着すればstatus/rejected listが古くなる。新engine側のapply結果が先に届く順序は保証されない。RES-P3-024を維持。
- Recovery tokenはwrapping_add(1).max(1)で0を避ける。pending recoveryは同時に1件だけなので通常collisionなし。Actor mailbox送信失敗時はpendingをclearしfailure notice。save completionのtoken/project/boundaryを検証。
- 3回目の反証で新規P0/P1なし。RES-P2-005、RES-P3-024を登録。

### 追加指摘
- **RES-P2-005**: crates/app-core/src/actor/engine.rs::write_dictionary / replace_engine / engine_failed。new dictionary publish時に旧dictionary fileを削除した後、new engine creation failureでlast_good configへfallbackするが旧pathが消えている。旧dictionaryをfallback engineが再利用できずengine復帰に失敗し得る。旧ファイルのretentionとpost-success pruneが必要。確度: code-path confirmed / factory failure reproduction required.
- **RES-P3-024**: crates/app-core/src/actor/engine.rs::apply_hotwords / hotwords_report。Hotwords messageにengine generationがなく、同一settings versionのold engine resultがnew engine apply statusを上書きし得る。Messageにgenerationを含める必要。
- Replay apply failure後のpartial in-memory state rollback/retry semanticsは追加確認候補（番号未付与）。

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| ASR recovery identity | project/session/job/generation/epoch/cursor/lifecycleを照合 | partial replay failure rollback test |
| Journal durability | semantic append/receipt/terminal/fail-closedを確認 | fault injection tests実行 |
| Engine replacement | generation/last_good/fallback/old dropを確認 | factory failover test、old dictionary retention |
| Dictionary lifecycle | version/hash/temp/prune/surface termsを確認 | fallback old path lifetime、large JSON RSS |
| Hotwords | settings version・pending dictionary deltaを確認 | engine generation stale result guard |
| callback routing | stale generation rejection・journal barrierを確認 | native callback race/teardown実機 |

**結論:** ASR recovery・Engine replacement/journal routingの2ファイルについて、recovery identity/engine generation、resource/fallback/dictionary lifecycle、failure/stale callback/反証の3passを実施。新規P2はRES-P2-005、P3はRES-P3-024。partial replay failure semanticsを追加確認候補として残す。テスト/benchmark未実行。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ14: Actor Batch queue・schedule・cancel/retry（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の crates/app-core/src/actor/batch.rs 全869行を4分割で取得し、batch::run_job、JobDb、recover/publish/staging、Actor Message::BatchProgress/BatchDoneと照合した。テストは実行していない。

### 1回目: Job state・DB transitions・input/output validation
- attach_batchはdata_dir/engines有無を確認し、JobDbを開いてrecoverを呼び、interrupted/completed/lost/unconfirmed/partial/keptをnotice化。paused metadataを復元しDB/pathを保持。
- BatchViewはDB jobsを読み、running stateとlive progressを照合。Completedは1/1、Recognizingはdone/total determinate、それ以外のrunningはindeterminate。Cancelledはtotalから除外。
- batch_scheduleはsingle running guard、paused/unavailable/engine Preparing guard、next_runnableを確認。Publishingはresume_publish、他はstartを先にDBへ記録し、JobContext/stop/governor/engine cacheを渡して専用threadでrun_job。spawn失敗時はFailedまたはUnconfirmedへ戻す。
- enqueueはoutput directory/pathsを検証し、AudioTrack::openで形式だけ確認、InputIdentityをcaptureし、全JobをJobDb::enqueue transactionで登録。output dir metadataは別書き。
- cancel jobはactive jobならstop flagだけを立て、pending jobならcancel helper。Publishing/Unconfirmedは成果物を失わないようmark_unconfirmed。pauseはmetadata保存後stop signal。
- retryはCompleted/Queued/Running/Publishingを拒否し、Unconfirmedはqueue_publish、Failed/Cancelled/Interrupted/NeedsInputはQueuedへ。Relocateはstate制限、identity check、content SHA照合後にDB relocate/state transition。Removeはfinishedだけ、Unconfirmedはstaging discard成功後にDB row remove。
- このpassで新規P0/P1成果物の誤公開/入力差し替えは確定しなかった。

### 2回目: thread scheduling・cancel ordering・partial transaction
- Batch workerはBatchDone messageをsendしてからthreadをreturn。ActorはBatchDone受信時にJoinHandleをjoinしoutcomeをrecordし、次Jobをschedule。shutdownはshared deadlineでjoinし、timeoutならDBをRunning/Publishingのまま残しstartup recoverに委ねる。
- governorはrecording/feedingのrealtime stateを受け、batch feedをFull/Reduced/Waitingに制御。progressはrunning job ID一致時だけ採用。
- **RES-P3-025**: cancel_batchはdb.jobs()のrunnable全件を順にcancel()してからstop_runningを呼ぶ。active Running Jobもこのloopに含まれ、DB stateをCancelledへ先に書いてからworker stop signalを立てる。cancel_batch_job単体はactive jobをDB変更せずstopだけにするため、CancelBatchとのstate orderingが異なる。workerが同時にfinish/publishするraceで最終stateがworker outcomeに上書きされるか、publish staging ownershipが崩れないかをstress testする必要。通常の最後のrecord_outcomeがstateを再確定するが、race windowを残すためP3登録。
- **RES-P3-026**: enqueue_batchはdb.enqueue成功後のdb.set_meta(META_OUTPUT_DIR, output_dir)エラーを無視してAcceptedを返す。Jobは登録済みだがlastOutputDirだけ永続化されない可能性。通知/rollbackは不要でも、警告または同transactionへの統合が必要。
- retry_failed_batch/cancel_batchは複数Jobを個別transactionで更新するため、途中DB errorで一部Jobだけstate変更された状態でcommand rejectedとなる。DB transaction一括APIがない。**RES-P3-027** としてpartial command semantics確認候補に登録。
- BatchView::view、batch_scheduleのnext_runnable、batch_done summaryはDB read errorをok().flatten()/unwrap_or_defaultで空扱いにする。SQL I/O error時にqueueが消えたように見える可能性があるが、Job rowは削除されず、次tickで再試行する経路もある。storage error noticeがない点をP3候補として記録。
- Batch attach時にrecoverがErrでもDBを保持しbatch scheduleを許可する。recover errorの種類がDB全体読取失敗ならnext_runnableも失敗してjobは起動しないが、per-job recovery error後のkept/unconfirmed stateはrecover側の扱いに依存。DB recovery error時は明示pause/unavailableにすべきか追加確認する。
- 性能はAudioTrack::open/InputIdentity captureをenqueue時に全paths sequentialで実行するため、巨大file数ではActor commandが長くなる。metadata/hash sampleはboundedだがAudioTrack::openのformat scan costは未測定。別thread化はP3 candidate。

### 3回目: failure/DB error・state race・反証
- Worker panic/JoinHandle join errorはJobOutcome::Failedへ変換。record_outcomeのDB state update失敗はbatchStateNotSaved notice。BatchDone ID mismatchは無視し、別Jobのrunningを消さない。
- cancel_batchでRunningを先にCancelledへ書いても、workerがStoppedならrecord_outcomeでCancelled、CompletedならCompletedへ更新する。Publishing中のcancel helperはUnconfirmedへ移し、publish側のdurable stage hashとrecoveryで再照合する。通常経路で成果物消失の確定証拠はないためRES-P3-025を維持しP2にはしない。
- retry_failed_batch/cancel_batchの途中失敗は部分反映。各DB callは個別transactionであり、API名はbatch全体atomicを保証するとは明記されないが、UI commandのall-or-nothing期待は確認が必要。RES-P3-027を維持。
- enqueue output dir metadata failureはJob enqueue自体が成功しているためcommand全体をrejectedに戻すとretry duplicateの危険がある。warning + metadata retryが安全な改善候補。RES-P3-026を維持。
- relocateはdb.relocateとdb.set_stateを別transactionで実行する。2つ目が失敗するとnew input pathは保存済みだがstateは元のまま。retry可能な一時状態ではあるが、atomic relocate+queue transitionが望ましい。P3候補として記録。
- DB read errorを空jobsにする箇所はUI/summaryの誤表示。DB file-level errorはbatch DB open/recoverで検出するが、runtime I/O errorは明示noticeが必要。P3 candidate。
- 3回目の反証で新規P0/P1/P2なし。RES-P3-025/026/027を登録。

### 追加指摘
- **RES-P3-025**: crates/app-core/src/actor/batch.rs::cancel_batch。runnable全Jobを先にDB cancelし、その後active worker stop。Running JobにもDB state updateが先行するためsingle cancelとorderingが異なる。concurrent finish/publish race stress testが必要。
- **RES-P3-026**: enqueue_batchのJobDb::set_meta(META_OUTPUT_DIR)失敗を無視してAcceptedを返す。lastOutputDir不保存を知らせない。
- **RES-P3-027**: cancel_batch/retry_failed_batchの複数Job state更新が個別transactionで、途中失敗時partial apply。all-or-nothing仕様とatomic batch APIを確認。
- DB read errorを空jobsとして扱う表示/schedule箇所、relocate+state更新の2transactionは追加候補。

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Queue attach/recovery | recover report・paused・DB attachを確認 | recover error時pause policy |
| Scheduling | single worker/start/resume/spawn failureを確認 | large enqueue command latency |
| Cancellation | job/batch/pause/shutdown state flowを確認 | concurrent cancel/publish stress |
| Retry/relocate/remove | state eligibility/input SHA/staging discardを確認 | relocate+state atomicity |
| Progress/UI | job ID/live progress/state mappingを確認 | runtime DB read error notice |
| Worker lifecycle | BatchDone join/shutdown deadline/recovery fallbackを確認 | full worker panic/cancel stress |

**結論:** Actor Batch queue・schedule・cancel/retryの869行について、DB/state contract、thread/cancel/partial transaction、failure/race/反証の3passを実施。新規P0/P1/P2なし。RES-P3-025〜027を登録。テスト実行なし、コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ15: Actor recognition start/feed/terminal/recovery replay（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の crates/app-core/src/actor/recognition.rs 全1276行を行範囲指定で分割取得して確認した。asr_recovery.rs、engine.rs、asr_lane.rs、actor.rs、Core recovery binding/apply/save APIs、feeding.rs、asr_adapter DurableEventJournalと照合した。関連test modulesは静的確認、実行なし。

### 1回目: recognition lifecycle・journal binding・save durability
- start_recognitionはrecognizer availability、durable start target (project path/base revision/read-only/saving)を先に検証し、Core start resultを取得。durable pathではActiveJournal open→content epoch確保→JournalRecoveryBinding upsert→RecognitionStart purpose save→save completion identity check後にfeed threadを開始する。
- PendingRecognitionStartはtoken/job/generation/engine generation/project ID/path/core revision/document revision/journal/session/input/recognizer/signalを保持。finish_pending_recognition_startは全identity・binding lifecycle・engine usable・journal identityを照合してからfeederをspawn。stale/failed saveはfail closedし、event acceptanceを止める。
- Feeder threadはaccept_eventsをtrueにし、meeting/input mode設定後、1秒供給unitでfeeding::supply。guarded panic catch、AudioDamaged通知、signal.failed check、recognizer.finish/drain_events、InputModeUsed、JobFinishedのFIFO順を確認。
- cancelはrecognizer.cancelを先に呼び、成功時はstopのみでfinalizeしない。cancel failure時はfinalize_on_stopをtrueにしてaccepted audioをfinishし、terminal stateをCancelledへ誤記録しない。
- end_jobはfeeder stop後のdrainが済んでからactive journal semantic recordsをCoreへapplyし、terminal boundaryをappend。Active bindingをCompleted/Cancelled lifecycle + terminal sequenceへ更新し、RecognitionTerminal purpose save後にjournalをclose。保存中の別saveがあればterminal binding stageを後へ遅延。
- terminal save失敗時はbindingをActiveへrollbackし、journalを保持して次回recovery可能にする。recovery replayは128 records/turnにboundedし、boundary/final save durabilityとproject identityを照合。
- このpassで新規P0/P1のjournal ordering/terminal boundary欠陥は確定しなかった。

### 2回目: worker memory・cancellation・actor latency・failure paths
- FeederはRecognitionInputを所有し、recognizer Arcとsignal atomicsを共有。feed_workersへJoinHandleを保存し、Actorがfinished workersをreap。shutdownはshared deadlineでjoinし、finalize_on_stopを立ててqueued audioをfinishする。
- drain_recognizer_before_job_finishedはRecognizer::drain_eventsをguardedで実行し、成功時だけInputModeUsedをJobFinishedより先に送る。ASR laneのcoalesced wakeとActor handleのfollows_asr_deliveries drainによりFinal eventをterminal finishが追い越さない。
- Durable semantic callbackはjournal mutex下でappend+syncしてからASR laneへreceipt付きで渡す。append failureはstop/finalize signalを立てDelivery::Failedへ置換。terminal boundary前に同じmutexでaccept_events=falseを設定するためdrain/terminal間のappend raceを防止。
- Recovery replayはMAX_RECORDS_PER_TURN=128でActorを解放し、ContinueRecovery messageで再開。pending_recovery gate中はsnapshot以外のuser commandを拒否し、project switch/open workerをsupersede。
- end_jobのdrain_active_event_journalはapplied sequence cursorから残りrecordを全件applyするが、通常はActorが既にASR lane deliveryを順次反映済みであり、残りは遅着/未適用分に限られる。大規模遅延journal時の最大record数/latencyは未測定。
- feeder cancellationはRecognizer trait contractのcancel non-blocking/suppress callbacks保証に依存。native adapterのcancel implementationが契約を守るか、native hang時にfeeder joinがdeadlineを超えるかは実機未検証。
- begin_durable_recognition_startでbindingをupsertした後、start save失敗時はjobを終了してjournalをcloseする。Core state上のbinding cleanup/dirty stateはCore recovery API側の責務として別途照合が必要。
- memory/RSS/large journal replay/cancel latencyは未測定。

### 3回目: stale identity・partial replay・rollback・counterexample
- PendingRecognitionStartはproject ID/path, core revision, document revision, job generation, engine generation, journal ID/session ID, Active bindingを照合し、engine replace/project switch/save revision driftを拒否。PendingTerminalはtoken/job/journal/generation/session/terminal sequenceを確認し、staged bindingだけをrollback。
- append_terminal_recordはActive bindingが存在することを確認し、journal mutexを取得してcallback acceptanceを止め、journal recordsをCoreへapplyした後にterminal recordをappend。write failureならsession.failしterminal stateへ昇格しない。
- Replay record apply failure時はpending_recoveryをNoneにしてfailure noticeを返す。途中までapply済みのrecordsがin-memory documentに残る可能性があり、retry/open/save時にapplied sequence cursorとdocument revisionがどう扱われるかはCore APIのtransaction semanticsに依存。rollbackを確認できないため追加確認候補として残すが、実データ破損の証拠はなくP2にしない。
- save start failure pathではjournal callback acceptanceをfalse、failed/stopをtrueにしてdrain後close。保存済みActive bindingが残るケースでは次回起動recoveryがjournal sequence/cursorで判定する。binding lifecycleがActiveのまま残るかはCore.finish_job/upsert behaviorを追加確認。
- terminal save rollbackはbinding_staged=falseならエラー通知、trueならrollback_journal_recovery_binding(journal_id, terminal_sequence)を実行。戻り値false/Errも明示通知。
- test codeはexplicit cancel no-final, cancel failure fallback finish, drained Final FIFO before InputModeUsed/JobFinished, cancel ordering, terminal boundary and journal failure testsを持つ。実行PASSではない。
- 3回目の反証で新規P0/P1/P2なし。partial replay failure/failed start binding cleanupを追加確認事項として残す。

### 追加確認候補
- Replay apply failure後にpartial in-memory stateをrollbackするか、次回retryが同一cursorから冪等に進むかをCore apply/recovery APIで確認する。
- durable start save failure後にActive bindingがmemory/diskへ残る条件と、次回起動の候補表示が妥当かをCore.finish_job/upsert pathで確認する。
- native cancel non-blocking contractの実機保証と長時間journal drainのlatencyを測定する。

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Durable start | target/binding/content epoch/save/token identityを確認 | failed start binding cleanup |
| Feeder | stop/finalize/cancel/panic/drain orderingを確認 | native cancel hang・stress |
| Journal append | semantic receipt/fail-closed/terminal barrierを確認 | fault injection test実行 |
| Terminal save | Completed/Cancelled binding/save/rollbackを確認 | disk-full save failure test実行 |
| Restart replay | owner/session/cursor/replay policy/bounded turnsを確認 | partial replay failure rollback/large replay latency |
| Mailbox ordering | Final→InputModeUsed→JobFinishedをtest codeで確認 | full ASR queue stress |

**結論:** Actor recognition lifecycleの1276行について、durable start/terminal contract、worker/cancellation/memory、stale identity/rollback/反証の3passを実施。新規P0/P1/P2なし。partial replay failure rollbackとfailed start binding cleanupを追加確認候補として記録。テスト/benchmark/native実機検証なし。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ16: Actor maintenance・backup scheduling・leftover recovery（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の crates/app-core/src/actor/maintenance.rs 全541行を3分割で取得して確認した。関連するvdoc BackupStore/restore/recover_leftover/find_leftovers、Actor shutdown/Save/Backup message、Maintenance stateを照合した。テスト実行なし。

### 1回目: persistence marker・backup state・restore contract
- save_startedはpending-saves内へtarget pathを含むJSON markerを書き、save_endedで削除。起動時scan_leftoversはmarkerからtarget parentを特定し、vdoc::find_leftoversでtemp候補を探し、inspect_leftoverでmanifestを検査してLeftover viewを作る。
- attach_data_dirはapp DB open/recovery、vdoc BackupStore、AudioCache、retired peaks cleanup、pending save scan、backup timerを順にattach。directory creation failureは設定DB unavailable noticeへ伝播。
- Backup workerはstore.create_until(path, project, stop)を専用threadで実行し、automatic成功時だけcompact_until。BackedUp messageでstate更新。save/rename前はautomatic backupへstop flagを立て、manual backupは完了を待つ。
- tickはrecording tail retry、autosave、backup dueを処理。start_first_backupは新規project/保存後にbackup世代が無い場合やinterrupted backup後に再開。exit backupはworker完了を待ち、current project pathの最新backupを作る。
- restore_backupはbackup IDをcurrent backup listで照合し、save markerを作成、BackupStore.restore後にopen_project。recover_leftoverはID照合/project switch guard/problem check後にvdoc::recover_leftoverし、open_project。discard_leftoverはvdoc::discard_leftover後に一覧から削除。
- このpassで新規P0/P1 backup corruption/restore contract欠陥は確定しなかった。

### 2回目: worker lifecycle・I/O・crash recovery
- backup_worker JoinHandleはMaintenanceに保持。save前にyield_backup_to_saveでtakeし、rename pathでjoinしてWindows共有フォルダのread lockを解放。backup_interruptedを立て、保存後start_first_backupで再作成。
- shutdown backup_on_exitはworkerをjoinしてからproject pathを再取得し、store.createで最後の世代を確保。CoreHandle側のshutdown waitはboundedであり、actor thread自体が期限超過した場合はdetachされる。
- scan_leftoversは別threadで実行し、Actor startupを止めない。markerが壊れている場合はskipして残す。temp候補は重複pathを排除し、inspect failureはproblemとしてUIに見せる。
- Marker fileのtarget pathはsave commandで指定した実際のtargetであり、scan時はparent folderを調べる。recover/discardは利用者が選んだLeftover IDをCore側で照合してから実行する。vdoc::recover_leftover/discard_leftover側のpath safety contractは別レビュー済み境界と照合。
- **RES-P3-028**: backup_on_exitはMaintenance.backup_worker.join()を無期限に待つ。CoreHandle.shutdownの外側にはwait timeoutがあるためUI shutdownはboundedだが、期限超過後もActor threadとbackup workerはdetach状態で動き続ける。プロセスが生き続ける環境ではresource/threadが残る可能性。shutdown時にbackup_stopを立て、bounded join後はstartup recoveryへ委譲する方針を確認する。
- BackupStore::create_until stop tokenはautomatic backup yield用。shutdown pathはbackup_stopを立てず、joinを続ける。保存中はWindows lockの都合でmanual backupをjoinする設計。manual operationとshutdown policyを分ける必要性は確認候補。
- save_started marker writeはsync_allを呼ばず、power lossでmarkerだけ失われる可能性。ただしmarkerはrecovery補助で、vdoc save itselfはatomic/durable save pathを持つ。marker lossだけでtarget破損にはならない。
- 性能/large backup/大量marker/long shutdown backupは未測定。

### 3回目: corrupt marker・path traversal・failure semantics
- scan_leftoversはmarker JSON deserialize failureをskipし、markerを削除しない。壊れたmarkerが残り続けるが、誤ったtemp recoveryを行わないfail-closed behavior。
- marker.target parentを直接scanするため、改変markerが任意directoryを指すとそのdirectoryのvdoc temp candidatesを表示する可能性。recover_leftoverはtemp/targetのmanifest/owner/hash validationをvdoc layerで行う必要。vdoc helperの契約は既存review対象で、ここで新規の任意file overwriteを確定しない。
- restore_backup/recover_leftoverは復元前にproject switch guardを確認。recover_leftoverはrecovery後にopen_projectが失敗してもtempはtargetへ移動済みなのでLeftover一覧から削除する。ファイル自体の回収は完了しているため整合する。
- backup_finishedはinterrupted backup errorをbackup_stoppedへ変換し、backup stateを再作成可能にする。worker resultの遅着/duplicate completionを抑止するgeneration tokenはないが、BackupState running guardとsingle backup worker制約で通常同時実行はない。
- 3回目の反証で新規P0/P1/P2なし。RES-P3-028を登録。

### 追加指摘
- **RES-P3-028**: crates/app-core/src/actor/maintenance.rs::backup_on_exit。shutdown pathでbackup workerをunbounded joinし、backup_stopを立てない。CoreHandle側はwait timeoutでactor workerをdetachするが、actor/backup threadはprocess終了まで継続し得る。shutdown cancellation + bounded join/recovery handoffを確認。

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Save marker | marker create/remove/startup scanを確認 | marker fsync・malformed path fixture |
| Backup worker | create/compact/stop/yield/restartを確認 | shutdown stop token・bounded join |
| Backup restore | ID/project guard/restore/open/noticeを確認 | filesystem fault injection |
| Leftover recovery | marker scan/inspect/recover/discardを確認 | malicious marker target/path contract |
| Shutdown | CoreHandle outer waitとactor backup joinを照合 | process remains alive after timeout test |
| Timer/autosave | due/tick/first backup/retry logicを確認 | long backup/large project benchmark |

**結論:** Actor maintenanceの541行について、marker/backup/restore contract、worker lifecycle/I/O/crash recovery、corrupt marker/path/failure反証の3passを実施。新規P0/P1/P2なし。RES-P3-028を登録。テスト/benchmark/実機検証なし。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ17: Core command/edit orchestration・revision history・projection（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の crates/app-core/src/core.rs 全1193行を行範囲指定で取得して確認した。domain/editing/ProjectState/RecognitionState/Projector/TextStage/Playback/Settings/Recovery、Actor command dispatch、DocumentChange/UndoHistoryを照合した。Core配下のprivate methodsは別module実装も参照。テスト実行なし。

### 1回目: domain invariant・command contract・revision semantics
- CoreはTranscriptDocument/revision/recent revision history/UndoHistory/SpeakerEntry/Projector/RecognitionState/Recording/Playback/Voiceprint/Project/Backup/Settings/TextStage/Recoveryをsingle-writer stateとして保持。
- ID conversionはSegmentId/ChunkId/SpeakerId::parseを通し、wire Id16の不正形式をdomain errorへ変換。TextPos/Spanはtyped ID + offset/rangeへ変換し、domain/editingがgrapheme/range validationを担当。
- CommitSegmentEditはempty opsをno-op、Paragraphs onlyを別labelにし、EditSessionで順に適用。ReplaceInSegmentsはreplace/deleteのみをSegmentReplacementsへ渡し、insert/paragraph opを拒否。
- edit_innerはbase revisionをrecent(64 revisions)から取得し、base document上でoperationを計算、DocumentChangeを作成してcurrent documentへapply。重複/重なり/stale conflictはreject。touches_lockで認識/録音の保護範囲を拒否し、successful user semantic editはcontent epochをadvance。
- Undo/Redoはsave/lock/trim constraintsを確認し、SpeakerOpを本文と同一Undo単位で適用/rollback。change historyはsetting record_changesに従い、before/after Segment IDsで変更を記録。
- publishはrevisionを進め、recentに最大64 snapshotを保持。Projector差分が作れ、trim stateが変わらない時はDocumentPatch、他はDocumentSnapshot。debug buildでは全体projectionとの一致をassert。
- Snapshot eventsはdocument/undo/status/playback/voiceprint/project/backup/leftover/recovery/settings/dictionaries/key bindings/features/app DB/batchを一括送信。
- このpassで新規P0/P1 command/data invariant欠陥は確定しなかった。

### 2回目: memory・projection・history・error handling
- Projectorは変更Segment/Chunkの差分だけを再生成し、Core.projectはOverlay(locked/auto replaced/suggestions)を反映。debug-only assert_projectionでfull projectionと比較する。
- Recent revisionsはTranscriptDocument cloneを最大64保持する。domain segment/chunkはArc共有のため本文全コピーではないが、revisionごとのVec/metadata cloneとhistory memoryの合算peakは未計測。UndoHistoryは256/approx 64MiB capを持つ。
- change_history_eventは該当recordsを逆順に抽出し最大1000件だけ表示。total/verifiedを含める。records全体をfilterしてmatching Vecを作るため、履歴件数が大きい場合の一時メモリは全件に比例する。VDoc側のhistory capと合わせて測定候補。
- statusはbatch counts/progress、engine availability, memory-limited features, recording/recognition, save/project, playback, recovery issuesを合成。Core::snapshot_eventsのイベント順はDocumentSnapshotから現在状態まで固定。
- edit_innerはoperationをbase documentで一度計算してDocumentChangeで最新documentへ適用するため、ASR Finalなど非重複変更を保持。restore_replaced_textで置換前テキストを復元できる場合のみ再適用する。操作後にhistory/epoch/commitを同じwith_history_op内で実行。
- ErrorKind→RejectCode mappingはユーザー入力由来のinvalid mark/range/ID等を適切に拒否コードへ変換。unknown/duplicate/invariant failuresはInvariantViolation。
- 性能/large document/64 revision memory/1000 history event allocationは未計測。新規P2へ昇格する測定根拠なし。

### 3回目: panic/error・stale revision・history atomicity・反証
- CommitSegmentEdit/ReplaceInSegmentsはops.is_empty guardがあり、apply_text_opsがops[0]を参照しても空配列panicにならない。
- EditSession/SegmentReplacementsが不正position/grapheme/range/unknown segmentを返すとrejectし、commit/history/epochは実行しない。
- Undo/Redoはsaving_rejection/history_lockedを先に確認し、history operationが成功した場合のみspeaker ops/revision/documentへ反映。失敗はreject_error。
- reset/publish/advance_content_epoch/revision incrementsはu64通常加算でoverflow checkなし。2^64回の文書revision/epoch到達が必要で、現実的な到達性はないため欠陥登録しない。
- break_paragraphのsplit result right segmentはsplit/cutの成功条件でdocument内に存在し、index fallbackは0。index 0時のprevious segment selectionはfirst segmentとなるが、at.offset>0のsuccessful splitではright segmentは新しい右側Segmentとしてindex>=1。現状のdomain contract上panic/誤assignは確認されない。
- edited_segmentsはTextOpの対象IDを集め、paragraph operationはsuggestion refresh対象外。Replace/Delete/Insertで本文を触るsegmentのみ候補再計算。empty ops no-op。
- Core.revision history, DocumentChange apply, UndoHistory stale/redo discard, Projector randomized differential testsは別module test codeで確認済み。ここでは実行なし。
- 3回目の反証で新規P0/P1/P2/P3なし。Core orchestrationの未測定性能候補のみ記録。

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Command boundary | ID/position/range/empty ops/read-only/save guardsを確認 | 全Command fuzz/property tests |
| Revision conflict | 64 revision window/DocumentChange apply/ASR overlapを確認 | long-running stale revision stress |
| Undo/Redo | history lock/speaker ops/epoch/change logを確認 | memory budget benchmark |
| Projection | delta projector/overlay/snapshot fallback/debug counterproofを確認 | release build perf/RSS |
| Status/events | snapshot/status compositionを確認 | UI contract consumer end-to-end |
| Memory/performance | Arc sharing/history capsを静的確認 | large doc/history/64 revision peak RSS |

**結論:** Core command/edit orchestrationの1193行について、command/revision invariant、projection/history/memory、panic/stale/atomicity反証の3passを実施。新規指摘なし。large document/history/64 revision peak memoryは測定待ち。テスト実行なし。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ18: Recording state・capture/persistence boundary（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の crates/app-core/src/recording.rs 全707行を3分割で取得して確認した。Actor recording/source lifecycle、audio::Recorder/RecordedAudio/UnsavedTail、journal writer、Core project/audio snapshot/save guardsと照合。test moduleは静的確認、実行なし。

### 1回目: recording state・audio timeline・persistence invariants
- RecordingSessionはpath/sample rate/channels/device/captured/persisted/reported/persistence_failed/phase/auto_resume/overrun/job/meeting/endedを保持。RecordingPhase Recording/Paused/Stoppingを分離。
- begin_recordingはrecording/recognition/document-empty/project-switch guard後にSampleRateをvalidateし、新project/new documentを開始、with_asr && engine_usableの場合だけJobを作り、recorded_at/AudioInfo/Status/Project eventを通知。
- stop_recordingはStoppingへ移しended時刻を固定。Stopping中の再stopはAccepted no-op。pause/resumeはStoppingを拒否し、device auto-resume waiting時の手動resumeも拒否。
- recording_source_lostはPaused + WaitingForDeviceへ移し、device lost noticeは録音中1回だけ。restoredはWaitingForSoundへ、auto_resumedはsound検出後にRecordingへ。
- recording_progressはcaptured/persistedの変化を保持し、status eventを1秒に1回まで抑制。persist_failed/recoveredはrecording stateと別のPersistenceStateを表示し、録音自体を止めない。
- recording_stoppedはRecordedAudio captured frame countを音声長としてAudioTrackへ設定し、unsaved tailをCore.audio_tailに保持。tailが書けるまでsave/project switchを拒否し、tail_writtenで状態を解除。
- このpassで新規P0/P1 captured/persisted boundaryやtail lossは確定しなかった。

### 2回目: failure paths・memory・long recording behavior
- overrunは録音ごとに1回通知、gaps_noticeは最大5箇所を表示し、合計欠落フレーム数/秒を出す。sample rateはbegin時にNonZero SampleRateへ検証済み。
- recording_unsaved_limitはStoppingへ移し、メモリ上限でdisk persistence不能のまま録音を継続しない。recording_source_failedもStoppingへ移す。
- recording_spilledはspill path/開始時刻をnoticeに含める。Audio::Recorder側がgap/unsaved tail/spill/journal persistenceを所有し、Coreは表示/保存制約だけを持つ。
- long recording中はcaptured/persistedの全Statusを毎frame送らず1秒間隔に制限。reportedはcaptured boundary基準で、status値自体は最後の更新値を保持。
- recording_stoppedはunsaved tailを含むcaptured lengthをDocument audioに反映し、persistedが追い付くまで保存拒否する。緊急part有無で通知文言を分ける。
- gap sumはu64 iterator sumだが、正常Recorderのgap rangesはcaptured timeline内の非重複範囲であり、合計はcaptured frame数以下。通常経路でoverflowしない。malformed internal gaps fixtureは未実施。
- memory/long duration/drive removal/unsaved spill performanceは未測定。

### 3回目: state transition・counterexample・test coverage
- begin_recordingはsample_rate=0を拒否し、AudioTrack total_samplesはRecordedAudio.capturedで構成。AudioInfo channels/rateはRecorder formatを使用。start/end recorded timeはlocal_timeを使い、音声durationから終了時刻を推定しない。
- stop中にsource lost/restored/auto resumeが届いてもphase checkでStoppingを維持。Recording source failureはStoppingにし、actorが実際のrecorder stop/flushを実行。
- recording_progressはpersisted<=capturedをCore内で再検証しないが、値はAudio::Recorderの単調増加counterからActor経由で届く契約。untrusted wire commandから直接呼ばれない。
- audio_tail_writtenはtailが存在する場合だけstatus/project/noticeを出し、2回目はno-op。set_audioはaudio_tail/trimをclearするためproject/audio replacement後に古いtailが残らない。
- testsはrecording start/stopのAudioInfo/metadata timestamp、unsaved tailによるsave/project switch rejection、tail written idempotency、1秒status throttleを確認するコードを持つ。実行PASSではない。
- 3回目の反証で新規P0/P1/P2/P3なし。

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Recording lifecycle | begin/pause/resume/lost/restored/stopping transitionsを確認 | device hotplug実機 |
| Capture/persistence | captured/persisted/unsaved tail/save guardを確認 | disk full/permission/disconnect fault injection |
| Timeline | AudioInfo/recorded_at/end_at/gaps/spillを確認 | multi-hour sample count/clock drift |
| Notifications | 1s throttle/overrun once/gaps top5を確認 | UI event load test |
| Memory safety | Core holds only counters/metadata, audio buffers in Recorderを確認 | long recording peak RSS |
| Error state | persistence failed/recovered/source failed/unsaved limitを確認 | repeated disk failure recovery |

**結論:** Recording state・capture/persistence boundaryの707行について、state/timeline invariant、failure/memory/long recording、state transition/counterexampleの3passを実施。新規指摘なし。実機/テスト/benchmark未実施。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ19: ProjectState・save/restore・journal recovery binding（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の crates/app-core/src/project.rs 全2423行を複数行範囲で取得して確認した。ProjectState lifecycle/save, preserved metadata/journal bindings, recovery plan/replay, project backup/revision restore, vdoc::save/BackupStore, Actor read-only gate/maintenance command dispatchを照合。test moduleの全test nameと主要assertionを静的確認、実行なし。

### 1回目: Project/Save contract・snapshot・journal binding
- ProjectStateはpath/meta/preserved/FileStamp/original/unsaved name/edits/saved edits/saved history position/saving SaveJob/monotonic save ID/failure/history/change log/base/settings/metadata/read-only/pending noteを保持。
- open_projectはcheck_project_switch、AudioTrack/Speaker/Document、history/changes/preserved/settings/metadata/manifest/FileStampを取り込み、save ID counterを保持したままproject stateを置換。resetでdocument revision/epoch/undo/projectorを更新し、audio viewを再project。
- begin_saveはsaving/recording/trim+recognition constraints、target/expected FileStampを検証し、immutable ProjectSnapshotを作成。trim時はtrimmed document/audio payload/metadata/history parent reset。SaveJobにedit counter/target/audio source/trim infoを保持し、save IDはchecked_add。
- save_finished_with_idはsave ID一致を最初に確認し、stale/duplicate completionはNone。成功時はsnapshot preserved metadataへlive applied-event cursorsをmergeし、trim adoption/audio source rebinding/history/base/stamp/saved timeを更新。snapshot作成後のASR editsはdirtyのまま残る。failureはtyped SaveFailure code/messageを保存。
- upsert_journal_recovery_bindingはread-only/saving/project IDを検証し、Preserved clone上でupsertしてからCore stateをcommit。apply_journaled_eventはPartial拒否、cursor連続性をcopy上で検証し、active job generation/read-only/rerecognitionを確認後にapply+cursor updateを1 Core mutationで確定。
- Recovery planはbinding/project/content epoch/lifecycle/replay policy/terminal sequence/owner/session/journal ID/cursor/terminal boundaryを照合。Interrupted planはActive bindingをInterruptedへfreezeし、その境界snapshotをdurably save/reopen verifyしてからrecord replayを許可。recordごとにgeneration/stream/terminal boundary/Final target/audio timelineを検証。
- このpassで新規P0/P1 save snapshot/journal binding破損は確定しなかった。

### 2回目: concurrency・save completion・restore path・memory
- SaveJobはCore内1件のみ。save IDはproject switchをまたいで維持され、stale completionが新projectのsaveをfinishしない。保存中ASR Finalはlive Coreへ適用されるがimmutable snapshotには入らず、completion後dirtyを維持して次回save対象になる。
- trim saveはrecognition job中を拒否。成功時はtrimmed documentへadopt、speaker維持、undo/text stage/playback reset、audio sourceをsaved VDocへ切替。journal sourceは録音終了後にreleaseする。
- preserved cursor mergeはsnapshot中に進んだmonotonic cursorを取り込む。merge error時はlive preserved全体へfallbackしてerror logを出す。durability Unconfirmedはwarning表示しつつ保存結果を採用する。
- Revision restoreはcurrent project switch guard/known revision/pathを確認し、document/speakersをresetしてbase revisionを変更。保存履歴自体は残し、次saveをそのrevisionのchildとする。
- Recovery testsはcontent epoch stability/rotation、idempotent cursor, interrupted freeze/save/replay/verify、overlapping Finals/relabels at every cursor、normalization target missing/stale epoch fail closed、cancelled terminal rollback、save in-flight rollback拒否、stale save completionを含む。
- **RES-P2-006**: Core::read_only_rejectionはRestoreRevision/Save/RenameProject/RecoverAsrJournal等を拒否するが、Command::RestoreBackupを拒否リストに含めない。ProjectState::check_backup_restoreはcheck_project_switchを呼ぶだけでread_onlyを検査しない。Maintenance::restore_backupはBackupStore::restoreを呼び、vdoc BackupStore::restoreはtargetが存在すればkept copyを作った後にatomic renameで置換するが、project lock ownership/FileStampを確認しない。別プロセスがproject lockを保持してこのCoreがread-onlyになっている場合、既定target=backup sourceでそのファイルを上書きできる。kept copyは残るものの、lock ownerのlive projectとdisk snapshotが乖離し、次saveがconflictになる。RestoreBackup targetがcurrent read-only pathと一致する場合は拒否し、別path restoreは明示確認/lock policyを通す必要。P2登録。
- project revision/edits/content epoch/save ID countersはu64通常/checked incrementを使う。save ID overflowはexpect panic、revision/edits/epoch overflowは通常加算。現実的到達性はないため別指摘にしない。
- memory: ProjectSnapshot cloneはDocument Arc/shared structuresを活用するが、metadata/history/changes/preserved/speaker vectorsはclone。save中のsnapshot + live state + 64 recent revisionsのpeak memoryを未計測。

### 3回目: read-only bypass・stale snapshot・rollback・反証
- read_only_rejectionはSaveAsをcurrent pathと同じ時だけ拒否し、別path保存は許可。これはread-only projectを別ファイルへ救出するため合理的。RestoreBackupはtarget optionを見ず除外されており、current pathと同じ時のread-only bypassを反証できずRES-P2-006維持。
- check_project_switchはrecording/recognition/saving/dirty/tailを検証するがread-onlyを拒否しない。Open/New/Close/Import/Recording開始などcurrent projectを捨てる操作をread-onlyでも許す必要があるため、全体的にread-only拒否する修正ではなくRestoreBackup same-targetだけを条件付きで拒否するのが適切。
- BackupStore::restoreはbackup manifest ID/project ID/hashを検証し、temp full SHA + VDoc open + project ID照合後にtargetを置換。置換前targetはunique kept copyへ残す。問題はrestore targetのproject lock/expected stampを確認しないこと。same-target read-only guardはCore/Actor側で実装可能。
- save_finished_with_idはstale/duplicate save IDをmutation前に拒否。save中ASR cursor mergeにより古いsnapshotがcursorを巻き戻さない。project switch後に遅着するsave resultはActor save ID guardとCore ID guardの二重防御。
- Recovery cursor updateはcopy Preservedでadvance検証後にCore event apply。Final applyが失敗した場合はspeakers/recognition speaker map/editsを戻しcursorを進めない。ignored eventでもcursor metadataをmark_changedし、snapshotに保存する。
- verify_recovered_journal_saveはdurability usable boundary、project ID/document equality/binding/content epoch/cursorを確認。Interrupted with no terminal recordはterminal_sequenceまでcursorを進める契約、terminal recordありはterminal_sequence-1までsemantic eventsをapplyしてからterminal markerを消費する契約。
- test codeはsame cursor retry idempotency、normalization missing target、stale epoch、terminal rollback/in-flight save、save completion project switchを検証。未実行。
- 3回目の反証で新規P0/P1なし。RES-P2-006を維持。

### 追加指摘
- **RES-P2-006**: crates/app-core/src/project.rs::read_only_rejection / backup.rs::check_backup_restore / actor/maintenance.rs::restore_backup。read-only projectでRestoreBackupが許可され、default targetのcurrent project pathをBackupStore::restoreで置換できる。project lock ownerとの競合を防ぐsame-target read-only gateが必要。確度: code path confirmed / multiprocess lock reproduction required.

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Project lifecycle | new/open/import/restore/revision/close guardを確認 | read-only backup restore guard |
| Save snapshot | immutable snapshot/expected stamp/save ID/dirty rebaseを確認 | large project snapshot peak RSS |
| Audio save | Original/Imported/Recording/Trimmed payload and rebindingを確認 | source replacement race fault injection |
| Journal binding | epoch/owner/cursor/lifecycle/terminal boundaryを確認 | crash/power loss integration test |
| Recovery replay | per-record validation/idempotent cursor/reopen verificationを確認 | partial replay failure rollback |
| Read-only/lock | save/edit/rename/recovery rejectionを確認 | RestoreBackup same-target bypass (RES-P2-006) |
| Revision/history | parent/base/restore/save history semanticsを確認 | long history file stress |

**結論:** ProjectState・save/restore・journal recovery bindingの2423行について、project/save/journal contract、concurrency/snapshot/memory、read-only bypass/stale/rollback反証の3passを実施。新規P2はRES-P2-006。テスト/benchmark/multiprocess実機検証なし。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ20: Crash recording recovery・active marker・emergency merge（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の crates/app-core/src/recovery.rs 全1470行を4分割で取得して確認した。audio journal recover/merge/reader, active marker, Owner/claim lock, emergency parts, Core recovery/apply/delete/link edit journal, Actor startup scanと照合。全test function名とkill matrix/fault pointsを静的確認、実行なし。

### 1回目: marker ownership・recovery data integrity・merge contract
- Active markerはowner host/PID/process start/instance JSONを持ち、temp create_new→write→sync→hard_linkで完全なmarkerをatomic publish。hardlink非対応FSはcreate_new fallback。marker creation/removal/reclaim fault pointsを確認。
- recording_is_activeはmarker missingだけinactive、read failure/foreign host/live/unknown ownerはactive扱い。unreadable legacy markerは60秒grace後のみstale候補。stale marker reclaimはowner dead確認→stable takeover claim→observed bytes再読込→owner death再確認→removeの順。
- remove_active_marker_ownedはcurrent bytesをownerと比較してからremove。merge emergency partはmain journalへ同じactive markerを取得し、merge後にreopen/compareして全frameを検証してからpartを消す。失敗時はpartを残しretry-safe。
- journals_inは.jrn regular fileを列挙しactive markerを除外。inspectはdestructive tail recovery直前にactive markerを再取得し、scan→inspect間にrecorderが起動するraceを閉じる。
- Recovery itemsはaudio::recoverのvalidated frames/format/discarded bytesまたはerrorを保持。apply_recoveryは検査時framesとopened AudioTrack.framesの一致を確認し、新project/audio timelineを作り、recorded times/gaps/pending noteを設定。削除はcurrently opened audio sourceを拒否。
- Emergency mergeは元journalのactive claimを取得し、part offset順にmerge、再確認してからpart削除。conflict/unknown main/active recordingのpartは残す。
- このpassで新規P0/P1 marker ownership race/duplicate frameは確定しなかった。

### 2回目: concurrent process・filesystem boundary・recovery UI
- marker publishのhardlink atomic pathはpartial JSON markerを外部へ見せない。kill後のcomplete markerはowner process dead確認後に回収。takeover claim自体もprocess start identity/guard/hardlinkを使い、parallel reclaimを一つへ限定。
- merge_emergency_partsはstartup recorder scanより先に動き、main journalのactive markerを作ってrecorder startupと競合しない。part removal前にmainを再openしてmerge_partをもう一度実行し、persisted framesが増えないことを確認するため、remove直前crashでもretryはduplicate-safe。
- **RES-P2-007**: journals_inのregular-file判定はPath::is_file()で、symlinkをfollowする。recording directory内に .jrn symlinkを置くと、inspectへsymlink pathが渡りaudio::recoverがtarget fileを開いて壊れた末尾をtruncate/repairし得る。merge_emergency_partsもmain.is_file()後にJournalWriter::open_append(&main)を行い、main symlink targetへappendする可能性。app-managed recording directoryに置かれたsymlinkをtrusted journalとして扱うfilesystem boundary欠陥。symlink_metadataで非symlink regular fileだけ許可し、merge part/mainも同様に検証する必要。local filesystem tampering前提だが、外部ファイル破損につながるためP2登録。
- Recovery UIは同一recording/edit journalのfilename/rate/frame/time windowでlinkし、複数候補時はlinkしない。newest edit onlyをlinked recordingと組み、音声を開けない編集は別表示。hidden recoveryは一覧からのみ外し、ファイルは保持。
- recovered_recording_notesはgap metadataをrecovered PCM prefix frame count内で再検証し、read errorはnotice。apply recoveryは音声ファイルを保存前に消さず、VDoc save後のrelease_journalをActorが削除。
- Recovery directory scan/inspect/mergeはstartup thread/Actor sequenceで実行。巨大ディレクトリ/長時間recoverのlatencyとsymlink/permission matrixは未測定。

### 3回目: malformed journal・integer/time overflow・counterproof
- Marker JSON invalid/empty/partialはactive扱いし、60秒以上経過してからstale reclaim。owner host mismatch/live/unknown is fail-closed。reclaim raceはclaim guard + bytes equalityで防ぐ。
- **RES-P3-029**: same_recordingはcreated_ms + length_ms + LINK_SLACK_MSを通常u64加算し、極端なmalformed journal created_ms near u64::MAXでdebug panic/release wraparoundの可能性。recorded_timesもUNIX_EPOCH + Duration::from_millis(created_ms)をuncheckedで計算し、OS SystemTime範囲外のtimestampでpanicし得る。audio::recoverがcreated_msを妥当範囲に制限しているか確認し、checked_add/checked SystemTime conversionが必要。確度: needs malformed journal fixture.
- recorded_timesはsample_rate.max(1)でzero divideを避け、frames*1000はsaturating_mul。iso8601はdays conversion checked fallback。通常sample rate/framesはaudio journal header validationを通る。
- merge failure後はpartを保持し、retry merge_partが既存frameをskip。part_is_in_journalはpersisted frame countが増えないことを確認し、誤った同一offsetの異内容partは消さない。
- Test codeはstartup scan skips active, dead marker reclaim, foreign process preserve, exactly-one marker multiprocess race, inspect does not modify active journal, emergency part merge order/duplicate/crash/active claim, marker publish/reclaim/remove kill matrixを含む。実行PASSではない。
- 3回目の反証で新規P1なし。RES-P2-007を維持しRES-P3-029を登録。

### 追加指摘
- **RES-P2-007**: crates/app-core/src/recovery.rs::journals_in / inspect / merge_emergency_parts。Path::is_file/main.is_fileはsymlinkをfollowし、audio::recover/JournalWriter::open_appendがsymlink targetの外部ファイルをrepair/appendし得る。symlink_metadataでno-follow regular fileを要求する必要。確度: code path confirmed / symlink fixture required.
- **RES-P3-029**: crates/app-core/src/recovery.rs::same_recording / recorded_times。malformed created_msのu64 addition/SystemTime range overflowをcheckedにする必要。

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Active marker | atomic publish/owner identity/stale reclaim/remove ownershipを確認 | symlink marker path・permission/FS matrix |
| Startup scan | active recording exclusion + inspect re-claimを確認 | no-follow file type validation |
| Emergency merge | ordered/idempotent merge + verify-before-deleteを確認 | symlink main/part・large part |
| Recovery linking | edit journal/recording filename/rate/time ambiguityを確認 | timestamp overflow malformed fixture |
| Apply/delete | inspected frame match/opened track/save-before-deleteを確認 | external file replacement race |
| Crash consistency | fault points/kill matrix/test code確認 | test suite未実行・実機 |
| Resource/performance | scan/merge bounded buffer/audio journal designを確認 | huge recovery directory/long journal benchmark |

**結論:** Crash recording recovery・active marker・emergency mergeの1470行について、marker/merge integrity、concurrency/filesystem boundary、malformed/time/error/反証の3passを実施。新規P2はRES-P2-007、P3はRES-P3-029。テスト/kill matrix未実行。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ21: Voiceprint enrollment・store restore・encrypted backup（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の以下2ファイルを全範囲取得して確認した。

- crates/app-core/src/voiceprint.rs（978行）
- crates/app-core/src/voiceprint_backup.rs（361行）

関連するasr_adapter::VoiceprintStore、VoiceprintService actor worker、recognizer import/export、enroll_quality、AudioSource/read_at、db_backup sha/write_atomicallyと照合。backup moduleにtest moduleはなく、voiceprint.rsはPhaseMixerのphase inversion testのみ。実行なし。

### 1回目: store contract・validation・backup integrity
- Voiceprints traitはstatus/list/enroll/rename/set_active/delete/store_file/reloadを持ち、adapter error codeをBusy/AccessDenied/OtherModel/NotFound/NotReady/Otherへ分類。平文store backupを拒否し、暗号化storeのままdevice backupを作る。
- VoiceprintOpはRefresh/Enroll/Rename/SetActive/Delete/Backup/Restore。run_opはoperation後にstatus/listを読み直し、profiles/backup list/auto backup resultをVoiceprintDoneへまとめる。
- EnrollはAudioSourceの[start,end)をmono化し、enroll_quality assessのproblemsが空のときだけnative storeへ渡す。Core command側は3..120秒、existing profile ID、recording禁止、audio exists/rangeを検証。native store側もID/name/sample rate/PCMをvalidate。
- PhaseMixerはchannelごとに累積energy/product/step correlationを計算し、逆相channelだけ符号反転してmono average。channel chunksを跨いでphase evidenceを累積する。test codeはnormal/silent/inverted channelを確認。
- Device backupはSEAVPE01 headerを要求し、store SHAが最新device backupと同じならskip。Passphrase backupはrecognizer.export_voiceprintsがSEASEC01 headerを生成したことを確認してからmanifestをcommit。
- Backup manifestはkind/size/SHA/profiles/createdAtを持ち、listはmetaとbodyの存在を照合。source(Backup)はbody SHAを再計算し、source(File)はSEASEC01 headerを確認。7世代上限、before-restore aside 3世代。
- Device restoreはset_aside→replace_store→reload/status、open failureならput_back→reload。Passphrase restoreはset_aside→recognizer.import_voiceprints→store.reloadを試みる。
- このpassで新規P0/P1の暗号化漏洩/backup hash bypassは確定しなかった。

### 2回目: memory・concurrency・restore rollback・failure
- Voiceprint workerはstoreを専用threadで&mutアクセスし、operationを逐次実行。Coreはworking flagで2つ目のoperationを拒否。native store lock/timeoutはadapterへ委譲。
- Enrollment read_monoは最大65,536 frames/readのchunked I/Oだが、最終mono PCM全体をVecへ保持する。3〜120秒上限でもhigh sample rate時は数十〜数百MiBへなり得る。PhaseMixerも同じ長さのoutput Vecを持つため、large sample rate enrollmentのpeak RSS測定候補。P2へは実機rate/peak測定なしで昇格しない。
- Device backup/restoreはstore fileをread/write atomicallyし、manifest SHAを検証。backup bodyとasideの世代pruneはmanifest有効世代のみを対象。
- **RES-P2-008**: Passphrase restoreはset_asideで現行storeを退避した後、recognizer.import_voiceprintsがErrを返してもput_backを呼ばない。native importがstoreを途中まで変更してから失敗する場合、現行storeがpartial/invalidになり、asideに元データが残るだけで自動rollbackされない。さらにDevice restoreのreload/status failure pathはput_backを呼ぶが、put_back自体はwrite_atomically/remove_fileのerrorを無視して成功/失敗を返さないため、rollback失敗を利用者へ知らせられない。import error時のrollback、rollback failureのnotice、成功後reload failureの扱いを統一する必要。P2登録。
- VoiceprintBackups::set_asideはbefore-restore-<millisecond>.oedを直接copyし、同時process restoreが同一msなら同名asideを上書きし得る。store native lock取得前にaside作成するため、cross-process restore raceの可能性。P3候補。
- new_idもmillisecond timestamp + exists loopで、cross-process concurrent backup時に同じidを選ぶraceがある。body/metaのatomic replaceが競合し、一方のmanifest/bodyを上書きする可能性。backup store native lockはbackup creationを囲わない。P3候補。
- passphraseはmin 8 chars/control checkのみで最大長なし。native adapter string max 1MiBはあるがCore/UI側上限なし。巨大passphraseでallocation/FFI buffer負荷の可能性はあるが、ユーザー入力由来でP3 candidate。
- put_back is best-effortでエラーを返さないため、backup/restore failure noticeだけでは元store復元の成功を保証できない。RES-P2-008維持。

### 3回目: partial import・backup race・counterexample
- Device restore replace_storeはsealed headerを再検証し、write_atomically後にstore.reload/status。失敗時はasideを戻す意図だが、put_back errorが無視される。
- Passphrase restoreはbackup source SHA (listed backup) or SEASEC01 header (external file)を確認してからnative importへ渡す。import error後にrollbackしない。native importのtransactional guaranteeが不明なため、partial writeの再現は未実施だが、既にasideを作成しているのにrollback pathがないため指摘成立。
- Backup metadata source uses list and SHA for internal backups. External file has header only; native import handles sealed payload/authentication. Wrong passphrase is native failure. Existing store backup aside is not restored on error.
- VoiceprintDone.changed() returns true for successful Restore even if status/list after operation fails. Actor may reload recognizer despite store reload failure. restore ignores store.reload result in passphrase branch; this can mark outcome success and trigger engine reload while store status/list are unavailable. This is included in RES-P2-008.
- Profile display name is trim/nonempty in Core; native store validates maximum/name. profile ID is typed generated ID or known profile. Enroll rate is inherited from AudioSource, and adapter validates nonzero/maximum.
- PhaseMixer::add uses chunks_exact(channels), dropping trailing partial frame; audio::read_at contract returns complete interleaved frames. Core path respects that contract.
- 3回目の反証で新規P0/P1なし。RES-P2-008を維持。aside/id cross-process raceとpassphrase max lengthはP3候補として記録。

### 追加指摘
- **RES-P2-008**: crates/app-core/src/voiceprint.rs::restore / voiceprint_backup.rs::put_back。Passphrase restore import failureでold storeをrollbackしない。Device restore rollbackのput_backもerrorを握り潰し、rollback失敗を通知しない。store partial-write/rollback failure時のvoiceprint data integrity risk。確度: code path confirmed / native import partial-failure injection required.
- VoiceprintBackups::set_aside/new_idのcross-process same-ms filename race、passphrase max length、large PCM enrollment peak RSSは追加測定候補。

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Enrollment | range/time/quality/mono phase mixingを確認 | high-rate 120s peak RSS・native quality |
| Store worker | serialized operation/status/list/changed semanticsを確認 | old worker stale generation guard (RES-P3-022) |
| Device backup | sealed header/SHA/manifest/skip duplicateを確認 | multiprocess backup race |
| Passphrase backup | native export/SEASEC01/manifest/SHAを確認 | wrong passphrase/partial export fault |
| Restore | aside/replace/reload/status/rollbackを確認 | import failure rollback・put_back error propagation |
| Backup retention | 7 generation + 3 aside pruningを確認 | concurrent same-ms id/aside race |
| Secrets | Passphrase Debug redaction/min/control validationを確認 | max length & secure zeroization |

**結論:** Voiceprint enrollment・store restore・encrypted backupの2ファイルについて、store/backup contract、memory/concurrency/rollback、partial failure/counterexampleの3passを実施。新規P2はRES-P2-008。cross-process backup race/large enrollment RSSは測定待ち。テスト/native fault injectionなし。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ22: Re-recognition range planning・result merge・speaker carry（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の crates/app-core/src/rerecognition.rs 全1022行を4分割で取得して確認した。domain::recognition plan/recut/insert/settle/without_repeats、Core edit/lock/projector, TextStage normalization, Unheard retention, speaker mapping, Actor recognition start/finish flowと照合した。test codeは静的確認、実行なし。

### 1回目: range/lock/recognition plan・result semantics
- rerecognize_chunksはID parse/document lookup、重複除去、range sort、隣接chunk連続性を検証してhull rangeへ。rerecognize_rangeはhalf-open SampleRangeを生成し、plan_recognitionで前後contextを決める。
- check_rerecognitionはengine availability/job/recording/trim/audioを検証。plan_recognitionはdocument chunks/segmentsとaudio frame boundsを照合し、window input rangeを作る。
- create_chunk/recut_chunkはbase revision、audio frame bounds、min 500ms、empty segment overlapを検証。Createは空白範囲のみ、Recutは既存文字を切り出す。
- ReRecognitionはplan/range/input/kind/label/finals/textsを保持。途中Partial/Finalをdocumentへ反映せず、正常終了時にsettled normalization/correctionを反映。cancel/error時は本文/Chunk/speaker/timeを保持してlock解除。
- finish_heardはFinalからchannel speakerを対応付け、recognized→settle_head→place_by_text→within→without_repeatsの順で対象range内へclamp。Createはinsert_chunk、Replace/Recutはrecut pathで一括DocumentChangeへ。前後contextは聞かせるだけで本文を置き換えない。
- speaker carryは旧range内の文字/話者/時刻を保持し、new resultへsame text alignment/near rangeで引継ぎ。channel speakerは新しいセッションのchannel labelから決め、voice speaker IDを別sessionへ直接流用しない。
- このpassで新規P0/P1のrange/lock/data overwrite欠陥は確定しなかった。

### 2回目: memory/performance・alignment・error path
- recognize_onlyはrange前後contextをwith_contextで拡張し、発話途中で切れた場合はsegment end + 0.5sまで、最大10s tailを追加。input framesをaudio.framesへclamp。
- create_chunk_with_textはnewlineをspaceへ置換し、grapheme化、insert_chunk、mark_edited(true)で再認識による上書きを防止。成功時engine usableならspeaker checkをqueue。
- finish_heardはresults emptyなら本文を変更せずnotice。insert/recut failureでも本文を変えず、noticeとrefreshを返す。成功時はspeaker mapping, text suggestions, view/lock/status eventを更新。
- withinはcharacter alignmentがある場合、range内文字だけを保持し、前の発話の句読点をskip。alignmentが無い場合はsegment midpointがrange内の結果のみ。音声rangeをclampし、空文字/invalid rangeを除外。
- fill_unheardは既存本文からASR結果に抜けた文字をcontext wordsと比較して保持し、結果segmentのrangeを広げる。move_paragraphsはunchanged text mappingで段落開始位置を移す。
- carry_speakersは同じ文字run長>=2を優先し、無い場合はrange middleに最も近い旧spoken charを採用。1文字一致だけで話者を変えない。channel speakerの結果は上書きしない。
- results/finals/textsは認識範囲に比例したVecで、context expansionは最大10s tail。大量Finals/長文のLCS/unchanged mappingは計測していない。
- project_locksはplan.chunksをString Vecへ変換し、view.chunksごとにcontainsするO(chunks×plan chunks)。巨大な一括再認識で計算量が増える可能性はあるが、selection上限/実測がなくP2へは昇格しない。

### 3回目: overflow・speaker mapping・transaction/counterexample
- new_chunk_rangeはfrom/to, audio.frames, 500ms minimum, base revisionを確認。sample rate u32×500msはu64範囲内。
- recognizedはFinal timeをto_sampleでinput lengthへclampし、offset + bounded offsetでoriginal timelineへ戻す。range start/end/speech t0/t1を整合させる。
- within/fill_unheardにはtime + least、at + 1、range.end + tailの通常加算があるが、timeはAudioTrack framesにboundedであり、現実のframe上限からu64 overflowは到達しにくい。malformed extreme timeline fixtureは未実施で、P3にも昇格しない。
- finish_rerecognitionはrerecognition/jobをtakeしてからfailure noticeかfinish_heardを実行。failure時に元documentは触らず、success時もDocumentChange/insert_chunk/recutがimmutable Documentを返すため部分適用はない。
- recognition_lockのlocked rangeはinput range、locked segment IDsはplan segments、locked chunksはplan chunks。touches_lockはbefore/after segment IDとbefore/after chunk rangeを照合し、overlap edit/undo/redoを拒否。range外のeditは許可する。
- test coverageはdomain recognition plan/recut/randomized structure tests、Core text/speaker carry testsを別moduleに持つ。rerecognition専用testは少ない。未実行。
- 3回目の反証で新規P0/P1/P2/P3なし。

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Range planning | chunk adjacency/context/audio boundsを確認 | edge-of-file context integration |
| Recognition lifecycle | partial buffering/normalization/cancel/finishを確認 | native engine end-to-end |
| Result merge | within/settle/place/dedupe/recut/insertを確認 | large result property tests |
| Speaker carry | channel speaker/same text/near-time fallbackを確認 | multilingual repeated phrase evaluation |
| Edit lock | input range/segment/chunk before-after lockを確認 | concurrent edit/re-recognition stress |
| Performance | bounded context/Vec/LCS/lock projectionを静的確認 | long audio/large chunk benchmark |

**結論:** Re-recognition range planning・result merge・speaker carryの1022行について、range/lock/recognition contract、memory/alignment/error path、overflow/speaker/transaction反証の3passを実施。新規指摘なし。長文/大規模chunkの性能計測待ち。テスト/native実機検証なし。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ23: Background text recognition・selection replacement・undo integration（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の crates/app-core/src/text_recognition.rs 全1216行を分割取得して確認した。editing::UndoHistory::amend_segment/record_result、DocumentChange、Core edit/undo/redo、TextStage、Unheard、speaker_check、rerecognition recognized/carry helpersと照合した。test codeは静的確認、実行なし。

### 1回目: target selection・text/time mapping・manual edit preservation
- TextRecognitionsはbackground waiting VecDeque、user selection、running, replaced history, Originals map, SpeakerChecksを保持。別documentでclearし、background recognitionはuser recognition/recordingへ順番を譲る。
- is_machine_textはSegment precisionかつnot edited/not reviewed。user-requested selection/explicit operationはmanual edited/reviewedも対象。
- sound_ofは単独segmentのChunkならChunk全体、そうでなければsegment range。sound_of_charsは端の文字alignmentを近傍から補い、audio.with_contextで認識器へ前後音を渡す。
- rerecognize_selectionはbase revision/engine/job/recording/trim/audio/segment/offsetを検証し、複数Segment targetを順番にqueue。全targetの結果が揃ってから1 DocumentChange/Undo unitでcommit。
- heard_partはbefore/selected/after textとASR resultのunchanged mapping、time midpoint、2文字連続一致、句読点規則で選択範囲だけを切り出す。without_echoは隣接segment端と2..12文字の一致でoverlap echoを除く。
- text_resultは待機開始時と同じsegment ID/text/rangeか確認し、途中にuser edit/undo/replaceが入ったtargetは破棄。結果から抜けた元文字はkeep_unheardで保持。with_resultはsame textへspeakerをcarryし、alignmentをsegment rangeへclamp、paragraph startsをunchanged mappingで移す。
- このpassで新規P0/P1 text/time/speaker invariant欠陥は確定しなかった。

### 2回目: queue・memory・history atomicity・performance
- Background split recognitionはMIN_MILLISECONDS=500ms未満をskipし、user-asked targetはmanual/reviewed textを含め認識。Extracted chunkがundoで消えた場合はskip。Selectionは全件完了後にcommit。
- text_resultはFinals/Text eventsを保持し、same_sideでmeeting microphone/other channelを混ぜない。Normalized/Correctionのsettled textを適用し、empty/unchanged resultsはno-op。
- **RES-P2-009**: commit_text_resultsはresults.iter().all(|(old,new)| history.amend_segment(old,new))でamend可能か判定するが、amend_segmentはhistory entryをその場で変更する副作用を持つ。先頭segmentのamendが成功し、後続segmentのamendがfalseになった場合、allはfalseで終了する一方、先頭のhistory entryは既に更新済み。その後、同じ全resultsのDocumentChangeをrecord_resultで新しいUndo entryとして追加するため、同一segmentが過去entryと新entryの両方に反映され、Undo/Redo順序・expected Arc stateが不整合になる可能性。事前に全segmentのamend可否をpure preflightするか、amend成功分をrollbackしてからrecord_resultへ進む必要。P2登録。
- Originals mapはmanual edit時に旧文字列をSegmentIdごとに保存し、split時にどちら側が未編集か判定する。mapはproject clear時に全消去するが、segment delete/merge/undo後のstale entry cleanupや上限がない。長時間編集で削除済みsegmentのoriginal textを保持し続けるため **RES-P3-030** としてmemory retention候補を登録。
- unchanged text mapping/LCSはoriginal × current charsに比例する。segment単位なので大半は小さいが、長文/selectionのworst-case allocation/timeを未測定。
- KEPT_REPLACED=64はrestore_replaced_text用のbefore/after Segment Arcを制限。UndoHistory itself 256/64MiB cap。Originalsは別mapで上限外。
- speaker carry uses same text sequence and near time fallback. paragraph starts use moved_starts. channel speaker from meeting is kept and voice speaker carry only where speaker None. no new speaker mismatch found.

### 3回目: Undo counterexample・selection boundaries・failure paths
- UndoHistory::amend_segmentはmatching undo entryをrpositionで探し、後続entryが同segmentをbeforeに持つ場合はfalse。成功時はreplace_after/rebase_redo/renumberでhistoryを即時mutate。これによりRES-P2-009のpartial side effectが実在する。
- commit_text_resultsのallはshort-circuitなので、amend成功した前半を元へ戻さず、後半false時にrecord_resultへ進む。複数segment selectionやsplit targetが混在する場合に再現可能なコード経路。test fixture未実施。
- restore_replaced_textもseen全件にamend_segmentを実行するが戻り値を無視し、Documentを戻してcommitする。amend不可のentryがある場合Undo entryとの同期を失う可能性がある。Core edit conflict pathと併せて追加確認候補。
- rerecognize_selectionはfrom/to offsetsをsegment lengthへclampし、empty targetはskip。first index > last indexはempty rangeとなりstart_text_recognitionがNoneを返してreject。sound_of_charsは非empty rangeだけに呼ぶ。
- same_side meeting filterはspeaker known時だけmicrophone sideを分け、speaker unknown時は全Finalsを保持。without_echoのMAX_ECHO_CHARS上限、heard_partのtime/unchanged fallbackを確認。
- text_result failure/cancelは元本文を保持。選択範囲の一部targetでerrorが起きた場合はselectionをclearし、done resultsをcommitせず全targetの一括性を維持。
- 3回目の反証で新規P0/P1なし。RES-P2-009/RES-P3-030を維持。

### 追加指摘
- **RES-P2-009**: crates/app-core/src/text_recognition.rs::commit_text_results。UndoHistory::amend_segmentに副作用があるのにIterator::allで順次実行し、後半false時に前半のmutationが残ったまま全体をrecord_resultへ追加する。複数segment結果のUndo/Redo chainを壊す可能性。pure preflight/transactional amend/rollbackが必要。確度: code path confirmed / mixed amend eligibility fixture required.
- **RES-P3-030**: crates/app-core/src/text_recognition.rs::Originals map。project clearまで削除済みSegmentのoriginal textを保持し、entry/byte上限やpruneがない。長時間編集のmemory retentionを測定し、segment removal/merge/undo時にpruneする必要。
- restore_replaced_textでamend_segment戻り値を無視する経路は追加確認候補。

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Background queue | split target eligibility/yield/retryを確認 | queue growth/latency stress |
| Selection recognition | revision/range/context/multi-target atomic commitを確認 | long selection/multi-segment tests |
| Text/time mapping | heard_part/without_echo/keep_unheard/alignment clampを確認 | multilingual overlap corpus |
| Manual edits | edited/reviewed preservation/Originals mappingを確認 | Originals memory pruning |
| Undo integration | amend/record_result/replaced historyを照合 | mixed amend eligibility regression test (RES-P2-009) |
| Speaker/paragraph | same text carry/paragraph starts/meeting channel splitを確認 | large text LCS benchmark |
| Failure paths | cancel/error/empty/stale target no-opを確認 | partial worker failure stress |

**結論:** Background text recognition・selection replacement・undo integrationの1216行について、target/text mapping、queue/memory/history、undo counterexample/selection failureの3passを実施。新規P2はRES-P2-009、P3はRES-P3-030。テスト/benchmark未実施。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ24: TextStage normalization/suggestions・speaker split checks（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の以下2ファイルを全範囲取得して確認した。

- crates/app-core/src/text_stage.rs（733行）
- crates/app-core/src/speaker_check.rs（677行）

関連するAsrEvent correction_options parsing, TextRecognitions, Segment/TranscriptChar, DocumentChange/UndoHistory, SpokenFinals, speaker operations, Actor speaker-check workerと照合。test codeは静的確認、実行なし。

### 1回目: ASR event correlation・suggestion semantics・speaker decision
- TextStage::record_finalはstream/channel/t0/t1をFinalKeyにしてSegmentIdへ対応付け、machine text/auto replace/pending suggestionsを保持。Normalized/Correction eventは同じFinalKeyのsegmentがdocumentに存在し、lockedでない場合だけ反映。
- replaceableはnot editedかつcurrent text==machine text。Normalized/Correction appliedはreplaceable時だけ本文を自動置換し、manual edited/reviewed時はDiff suggestionとして提示。Correction optionsが空/不正/選択肢なしなら本文を変えない。
- Suggestionはreference text/from/to/replacement/groupを保持し、適用時は今の本文上で一意に位置を再解決。targetが消えた/複数出現ならUnknownItem。Accepted後に同じgroupをremove。
- Auto replaceはDocumentChange + UndoHistory recordを1つ作り、edited flagを立てない。paragraph startsはunchanged grapheme mappingで移す。speakerはunchanged charsから引き継ぎ、inserted charsは近傍speaker。
- SpeakerChecksはsegment split後に2 sidesとoriginをqueue。reviewed/user-chosen/microphone speakerを対象外。1秒以上のside、各speakerの最大2 samples/合計6s、最大4 speakers、side最大10sをjoined RecognitionInputへ。recognized voice labelのmajority>=60%かつminimum secondsでSame/Other/Keepを決める。
- SpeakerCheckはsame-session speaker IDsを比較し、同じ話者の見本がない時は前sideをorigin候補、短い/曖昧な声はKeep。新規speaker作成はname labelを再利用し、speaker operationをsplit Undo entryへ追加。
- このpassで新規P0/P1 suggestion/speaker corruptionは確定しなかった。

### 2回目: memory・range arithmetic・queue/lifecycle
- TextStage keeps finals HashMap and per-segment machine/auto/pending suggestion entries. clearはproject reset時。normalized/homophone suggestions are re-issued by removing previous normalized/homophone kinds, preserving correction choices.
- **RES-P3-031**: homophone_choices parses native correction_options JSON at/len as u64→usize, then checks at + len > chars.len() with unchecked usize addition. Malformed/buggy native JSON can set at near usize::MAX; addition wraps and subsequent chars[..at] / chars[at..at+len] panics. checked_add and bounds validation required. Native correction_options is size-limited by adapter, but numeric fields are not bounded. P3登録。
- **RES-P3-032**: TextStage.finals and TextStage.segments entries are retained until project clear; no pruning when a Segment is deleted/merged or correction event is no longer possible. Each Final retains machine text and pending suggestion strings, duplicating some document content over long sessions. Project-sized memory retention is unbounded by entry/byte cap. Measure long transcript RSS and prune entries on segment lifecycle/final event retention expiry.
- SpeakerChecks.waiting and chosen are also retained until checks complete/project clear. One Check per split and one chosen ID per user-selected segment. No explicit cap, but each item is small and document-sized; no P2.
- Speaker sample audio is limited to 6s per speaker and 10s per side, max four speakers. Joined audio is bounded by 34s + gaps. read_at returns complete interleaved frames; PhaseMixer not used here.
- Running speaker check cancellation pushes check to front of waiting, then next attempt may run. Error removes running check without retry. finish_speaker_check revalidates segment identity/range/speaker/reviewed/chosen before apply.
- TextStage suggestion diff uses grapheme arrays, longest common prefix/suffix. Homophone choice at/len is Unicode scalar index then mapped to grapheme boundaries; invalid boundary is skipped. Correction choice list is native event size-limited but no explicit count cap.
- 性能/long transcript memory/large correction option counts not measured.

### 3回目: malformed native JSON・undo/speaker counterexample・反証
- homophone_choices at+len overflow is reproducible arithmetically for malformed u64 values; it can panic before any document mutation. RES-P3-031維持。
- correction_texts deserializes array of text options; invalid JSON/shape falls back to event.text. Each option is owned String and later added as suggestion; event payload byte cap limits total but count has no independent cap.
- apply_suggestion uses current document text to resolve pending reference and executes ordinary CommitSegmentEdit with base revision, so Core edit lock/read-only/revision guards apply. If command rejected, suggestion remains; accepted removes group and refreshes.
- auto_replace sets TextStage machine/auto state immediately before commit_recorded; commit_recorded is an infallible Core commit wrapper after DocumentChange computation and has no rejection path, so state/document stay consistent.
- SpeakerCheck set_checked_speaker revalidates side via checkable and uniform_speaker before change. If speaker was deleted while check ran, Same result is ignored. Other creates a unique SpeakerId and adds SpeakerOp to the same undo entry; history amend success extends extra, otherwise records a new result.
- speaker_check::clear clears waiting/chosen but not running. Core project reset/recognition clear must cancel/reap active job before clear; stale result is guarded by checkable (new document lacks old segment ID). Actor lifecycle cross-check found no confirmed stale mutation.
- head uses start + rate*limit/1000; sample rate is u32 and limit <=10s, but start near u64::MAX can overflow. Valid audio frames and VDoc frame bounds make practical reachability low; no new P3 beyond time arithmetic already tracked.
- 3回目の反証で新規P0/P1/P2なし。RES-P3-031/032を維持。

### 追加指摘
- **RES-P3-031**: crates/app-core/src/text_stage.rs::homophone_choices。untrusted native JSON at+len usize overflow後にslice index panic。checked_add + bounds check。
- **RES-P3-032**: crates/app-core/src/text_stage.rs::TextStage.finals/segments。segment delete/merge後もproject clearまでmachine text/suggestions entriesを保持し、entry/byte capなし。long session memory retention。

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Normalized/Correction | FinalKey correlation/replaceable/manual suggestion policyを確認 | malformed correction JSON fuzz |
| Suggestion | reference rebase/unique resolve/group apply/dismissを確認 | huge option count bound |
| Text layout | grapheme diff/paragraph/speaker preservationを確認 | long text diff benchmark |
| Speaker checks | split queue/sample limits/voice verdict/apply to undoを確認 | multi-speaker/noisy audio corpus |
| Native boundary | correction_options JSON numeric fields/byte capを確認 | at/len extreme regression |
| Memory | Finals/segments/original maps/queue retentionを確認 | prune/peak RSS benchmark |

**結論:** TextStage normalization/suggestions・speaker split checksの2ファイルについて、event/suggestion/speaker contract、memory/range/lifecycle、malformed JSON/undo/counterexampleの3passを実施。新規P0/P1/P2なし。RES-P3-031/032を登録。テスト/benchmark/native実機検証なし。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ25: Speaker relabel/CRUD・trim・unheard retention・atomic replace（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の以下7ファイルを全範囲取得して確認した。

- crates/app-core/src/speaker_fix.rs（246行）
- crates/app-core/src/speakers.rs（369行）
- crates/app-core/src/trim.rs（129行）
- crates/app-core/src/unheard.rs（243行）
- crates/app-core/src/resources.rs（164行）
- crates/app-core/src/replacing.rs（321行）
- crates/app-core/src/text_match.rs（125行）

関連するSpeakerCheck, TextStage, Rerecognition, UndoHistory/DocumentChange, VDoc atomic write/BackupStore, audio sample timelineと照合。test codeは静的確認、実行なし。

### 1回目: speaker identity・trim invariant・text retention
- SpokenFinalsはstream/time/channel/segment/current label/namedを保持し、RELABEL turn piecesがspeaker_countまで揃った時だけ、元Finalの半分以上を覆うpieceへspeaker labelを付け替える。microphone labelはvoice relabel対象外。
- apply_relabelはknown/allowed speaker、segment存在/reviewed/current speakerを検証し、機械が付けた同speaker charsだけを置換。使用されなくなった自動speakerをSpeakerOp::Deletedとして本文変更と同一Undoへ。
- Speaker CRUDはID/unique name/64 char/role lengthを検証。Merge/Deleteはstructure::replace_speakerで本文とspeaker listを一つのDocumentChange/Undo operationにまとめる。SpeakerOp extra heapはUndo budgetへ計上。
- Trimはrecording/recognition listening中を拒否し、保存時のminimum keep lengthをsample rateから計算。trim rangeをaudio frame boundsへclamp。trim_viewはdiscarded text offsetsをsegmentごとに返し、save成功後に本文/音声をadopt。
- keep_unheardはold/new token sequenceのunchanged mapping、2-char solid run、minimum 3 lost chars、new/around shared sequenceでASR結果から消えた文字だけを補う。言い換え/表記差/別箇所に移った文字を重複して復活させない。
- TextMatch::unchangedはprefix/suffix fast path + 4M cell budgetのLCS DP。budget超過時は前後共通部だけを対応させ、巨大DPを避ける。
- このpassで新規P0/P1 speaker/text lossは確定しなかった。

### 2回目: complexity・undo metadata・filesystem durability
- **RES-P2-010**: unheard::sharedはa×bのlongest common contiguous run DPをO(|a|×|b|)で計算するが、TextMatchの4M cell budgetを共有せず、old/new transcript word countにhard capがない。lost_partsでold/newがほぼ異なる長文の場合、shared(part,new)が最大O(N×M)となり、1MB native text payload等の大きいSegmentでCPUを極端に占有し得る。bounded DP/fallbackまたはtoken/window capが必要。P2登録。
- **RES-P2-011**: speaker_fix::remove_unused_speakersはrole=Noneかつnameが自動生成prefix + numeric suffixなら自動speakerと判定して削除する。しかしSpeakerEntryにauto/user-created flagがなく、create_speakerはユーザーが同じ「話者N」形式を自由に作れる。ユーザー作成の「話者3」等がRELABELで最後の文字参照を失うと自動speakerと誤認され、speaker listから削除される。user metadata loss。explicit origin flagを持つか、user-created name patternを除外する必要。P2登録。
- trim history uses SpeakerOp::Trimmed to make trim changes undoable with document/speaker changes. trim_blocked prevents undo/redo while listening. trim_audio minimum kept duration and sample bounds are checked.
- resources limited_by_memory uses available MB <1GiB to disable EnglishModel and Diarization on next engine rebuild, not mid-recording. Unknown memory means no feature disabled. thresholds are explicitly provisional.
- replace_with creates same-directory random create_new temp, keeps handle identity, writes, sync_all, rechecks identity and renames. Failure leaves target and removes only its own temp. Tests cover temp collision/symlink, swap during write, same-path concurrent writes, failure cleanup.
- replace_with/write_atomically do not sync parent directory after rename. Temp contents are sync_all'd, but directory entry durability after power loss is not guaranteed on POSIX until parent fsync. Caller-specific recovery/backup may mitigate; record as P3 durability candidate rather than confirmed data loss.
- TextMatch DP cell budget includes boundary row/column using saturating arithmetic; actual raw allocation is only reached when budget check passes, so (len+1)*width is bounded <=4M.
- SpeakerCheck queue/chosen are document-sized and not byte-capped; user can split/select many segments. Each Check is small. No P2.

### 3回目: malformed ASR counters・speaker origin・filesystem counterexample
- **RES-P3-033**: SpokenFinals::accept checks event.turn_index + 1 < event.speaker_count with unchecked i32 addition. Native ASR event turn_index=i32::MAX can overflow/panic in debug or wrap in release. Native adapter validates event strings/arrays but no upper bound on turn_index. checked_add is required; native malformed event fixture.
- remove_unused_speakers only deletes a speaker when no chars use it, role None, and generated-name pattern matches. This is valid for machine-created default speakers but not distinguishable from user-created same-name speaker, confirming RES-P2-011.
- unheard::shared O(N×M) loop is reached when unchanged solid runs leave a long lost part and few/no replacement matches. Existing LCS budget in text_match does not protect this separate DP. A long unrelated transcript pair can consume extreme CPU. RES-P2-010 maintained.
- write_atomically rename parent directory fsync omission can lose new directory entry after power loss even though temp file content was synced. This affects voiceprint store replacement/rollback and metadata manifests. Keep **RES-P3-034** as durability candidate pending platform-specific guarantee/parent sync contract.
- Temp::drop intentionally leaves file when file identity cannot be verified, avoiding deleting a bystander. This may leave stale temp on filesystems without reliable file IDs, but avoids data loss. Documented behavior.
- speaker_name trims and limits characters but allows embedded control/newline characters; VDoc/contract/UI display escaping may handle them. A role/name with line breaks can render awkwardly but no direct filesystem/security issue. P3 input validation candidate.
- trim sample arithmetic uses u64 frame/rate and range constructors; keep range clamps to audio.frames and minimum length. No overflow at valid sample rates.
- 3回目の反証で新規P0/P1なし。RES-P2-010/011、RES-P3-033/034を登録。

### 追加指摘
- **RES-P2-010**: crates/app-core/src/unheard.rs::shared/lost_parts。unbounded O(old_words×new_words) longest common substring DP can monopolize CPU for large unrelated text; apply shared cell budget/fallback.
- **RES-P2-011**: crates/app-core/src/speaker_fix.rs::remove_unused_speakers。generated-looking user-created speaker names are indistinguishable from machine-created speakers and may be deleted after RELABEL.
- **RES-P3-033**: crates/app-core/src/speaker_fix.rs::SpokenFinals::accept. i32 turn_index + 1 overflow on malformed native event.
- **RES-P3-034**: crates/app-core/src/replacing.rs::replace_with/write_atomically. parent directory not synced after rename; crash durability depends on filesystem/platform.
- Speaker name/role embedded control character validation is an additional UI input candidate.

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Speaker relabel | turn grouping/coverage/mic exclusion/undo cleanupを確認 | i32 turn overflow fixture・speaker origin flag |
| Speaker CRUD | unique name/ID/merge/delete/role/undoを確認 | control char validation |
| Trim | range/min duration/listening/undo/viewを確認 | large audio trim integration |
| Unheard retention | LCS/shared-run/owner/alignment restoreを確認 | unbounded DP budget (RES-P2-010) |
| Text matching | prefix/suffix/LCS 4M budget/orderを確認 | large text benchmark |
| Atomic replacement | create_new/temp identity/sync/rename/cleanupを確認 | parent directory sync (RES-P3-034) |
| Resource limits | memory thresholds/next engine rebuild policyを確認 | hardware telemetry and threshold tuning |

**結論:** Speaker relabel/CRUD・trim・unheard retention・atomic replaceの7ファイルについて、identity/trim/text contract、complexity/undo/filesystem durability、malformed counter/speaker/filesystem反証の3passを実施。新規P2はRES-P2-010/011、P3はRES-P3-033/034。テスト/benchmark/実機検証なし。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ26: Core recognition/audio timeline・playback/projection（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の以下4ファイルを全範囲取得して確認した。

- crates/app-core/src/recognition.rs（1396行）
- crates/app-core/src/playback.rs（712行）
- crates/app-core/src/projection.rs（401行）
- crates/app-core/src/rename.rs（120行）

関連するaudio::AudioSource/AudioTrack, domain TranscriptDocument/Chunk/Segment, Projector, Actor recognition/player dispatch, TextStage, Speaker mapping, playback audio playerと照合。test moduleは静的確認、実行なし。

### 1回目: ASR final/timeline・audio bounds・projection contract
- AudioTrack::open/open_sourceはAudioSource metadata/sample rate/frame countを保持。open_recordedはrecorded framesがsource実測と一致する場合だけaccept。input_range/with_context/rest_of_audioはaudio bounds内でrangeを作り、recognized segmentsをmuteしてresume。
- to_sampleはNaN/Inf/nonpositiveを0、finite positiveをsample rate乗算+round+u64 saturating cast、totalへclamp。final_rangesはsame-channel lane_endをstart lower boundにし、t0/t1/speech t0/t1からpadded/speech rangeを作る。完全overlap/zero lengthはreject。
- final_charsはraw_text/char_timesの同数時だけalignmentを付け、display textのgraphemeへunchanged mapping。normalizationで変わった文字はtime None、同じ文字は長いrewrite後も時刻を維持。
- apply_finalはcurrent non-cancelling job、rerecognition/text stage buffering、timeline、speaker label/status、chunk ahead、new_chunks/outside、Segment::new、final_position、Document.with_partsを順に適用。FinalCommitted後にlost_head warningを出す。
- restore_applied_finalはsaved document上でFinalが作ったsegment/chunkをrangeとchannel spoken mappingで探し、TextStage/SpokenFinalsを復元。restore_speaker_labelsはsegment char speakerからlabel→IDを戻し、決められないlabelを返す。
- Playback supports Off/Segment/Range loops. Text position uses grapheme offset→sample range interpolation; play_from_text/set_loop_segment validate segment exists, loop range, current span, playback rate/volume. Document edits retarget current playback to a valid span or preserve old span if deleted.
- Projection converts Segment/Chunk/lineage/marks/paragraph/speaker/status/trim/locks/suggestions into UI view. apply_patch requires base revision match, applies blocks by ID/anchor, then updates revision. If mismatch returns false and caller sends snapshot. Chunk summaries use range intersection.
- このpassで新規P0/P1 audio timeline/projection mismatchは確定しなかった。

### 2回目: memory/performance・playback lifecycle・event ordering
- AudioTrack::input_range/with_context uses bounded range and shared AudioSource, no whole-file PCM copy unless preloaded asr_samples. from_16k_mono stores Arc<[f32]>. rest_of_audio constructs Continued input with previously recognized segments muted.
- ASR start validates engine, no active job/recording, trim state, audio availability, resume position. whole-file job is true only for empty doc or valid interrupted/cancelled continuation. new_job increments Generation, clears whole_file flag, starts per-channel lanes at recognized_until.
- Partial is only shown when live_partials enabled, current job non-cancelling, no rerecognition/text selection. Empty partial clears one channel. Final clears only its channel partial, other channel partial remains.
- apply_final orders cross-channel overlapping finals by start time but does not reorder same-channel events or user-created chunk order. new_chunks subtracts future user chunks before adding, TranscriptDocument::new sorts chunks by start. Chunk IDs are collision-checked against document and prior new chunks.
- Playback rate finite and within [0.5,2], volume finite and within [0,1], range loop requires a<b and b<=audio.frames. Player events are routed through Actor mailbox and late playback positions after stop are ignored by Core.
- Projection caches Segment/Chunk views and derives summaries from document. Projector differential test compares random changed ranges against full projection; revision mismatch is fail closed.
- Projection segment/chunk arrays and playback state are bounded by document size; no new P2. Large doc projection/time-to-view benchmark not run.

### 3回目: stale jobs・malformed times・counterexample
- current_job excludes cancelling job for ordinary UI delivery; current_job_for_journal includes it so already accepted durable callbacks can be drained and replayed before terminal boundary. Actor drain_asr_lane runs before JobFinished. Cancel success suppresses native callbacks, cancel failure finalizes on stop.
- final_ranges clamps times to total and lane_end; empty/overlap final does not create Segment. final_chars alignment uses unchanged mapping and raw/time count equality. Segment/Document constructors validate range/ID/order/overlap.
- restore_applied_final uses get(*from..) and chunk? guard before index, so out-of-range cursor returns no chunk rather than panic. Cursor advances only when matching chunk found.
- AudioTrack::open_recorded mismatch rejects estimated/corrupt measured lengths; tests include VBR MP3 without known length and measured-length mismatch. Alignment tests cover long rewrite and no-times all-none.
- Playback loop range/segment deletion handling preserves old span if segment deleted while playing; invalid loop target when playing stops playback. Stopped mode may retain Segment loop mode until play attempts and rejects missing target, which is intentional UI state.
- Projection apply_patch validates base revision and block identity/anchors; stale patch returns false. No stale patch can be partially accepted because changes are applied to cloned view then swapped on success.
- No new P0/P1/P2/P3 in this batch. Numeric overflow in time conversion is bounded by audio frames in production; sample offset passed to final_chars is 0 in current apply_final path. No issue registered.

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Audio timeline | open/recorded/import/continued/mute/context boundsを確認 | long VBR/seek/read integration |
| Final application | per-channel lane/chunk/speaker/alignment/overlap orderingを確認 | multi-channel concurrent final stress |
| Recovery rebind | saved Final segment/chunk/speaker label restorationを確認 | full crash replay integration |
| Playback | rate/volume/loop/text seek/retarget/late position guardを確認 | real device callback timing |
| Projection | revision patch/anchor/summary/full projection counterproofを確認 | large transcript UI benchmark |
| Memory | AudioSource Arc/streaming range/no full copy pathを確認 | multi-hour transcript RSS |
| Rename wrapper | Core ProjectState::rename_project validation is reused | rename race covered in RES-P3-021 |

**結論:** Core recognition/audio timeline・playback/projectionの4ファイルについて、ASR/timeline/projection contract、memory/playback lifecycle, stale/malformed/counterexampleの3passを実施。新規指摘なし。テスト/benchmark/native実機検証なし。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ27: VDoc schema/conversion・history/recovery metadata・audio encoding（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の以下17ファイルを全範囲取得して確認した。

- crates/vdoc/src/applied.rs
- crates/vdoc/src/changes.rs
- crates/vdoc/src/content_epoch.rs
- crates/vdoc/src/convert.rs
- crates/vdoc/src/encode.rs
- crates/vdoc/src/error.rs
- crates/vdoc/src/flac.rs
- crates/vdoc/src/history.rs
- crates/vdoc/src/limits.rs
- crates/vdoc/src/metadata.rs
- crates/vdoc/src/model.rs
- crates/vdoc/src/progress.rs
- crates/vdoc/src/recovery.rs
- crates/vdoc/src/recovery_binding.rs
- crates/vdoc/src/storage_error.rs
- crates/vdoc/src/time.rs
- crates/vdoc/src/lib.rs

既レビューのvdoc read/write/backup、domain Segment/Chunk/Document、audio AudioSource/reader、app-core recovery/project와照合。全test codeは静的確認、実行なし。

### 1回目: schema/DTO・read/write invariants・recovery metadata
- VDoc manifest/entry path validation、project.json version, required files, file size/total size/string/depth/array caps、audio metadata/rate/channels/frames、document/segments/chunks/speakers/lineage/history/recovery bindingの構造を確認。
- convert::from_filesはsegment/chunk IDs、range、marks、paragraph starts、speaker spans、lineage、audio frame countをdomain TranscriptDocumentへ変換。segment charsはnonempty、speaker spansは順序/coverage/ID、chunk rangeはaudio bounds内、document constructorはID/range/orderを検証。
- CharTime alignment DTOはstart<=end/JS-safe numberを検証するが、alignment start/endがsegment.range内またはaudio_frames以下かはconvert::segment_ofで検証していない。Domain Segment::newもalignment rangeを検証しないため、VDoc内の不正alignmentが有効Documentとして開く可能性。**RES-P3-035** としてtimeline consistencyを登録。
- Applied cursor listはjournal count/ID/sequence capを持ち、duplicate IDs/invalid zero cursorを拒否。ContentEpochはnonzero generation/counterでdocument content lifecycleを識別。
- RecoveryBindingはschema version/project ID/journal ID/session/job/generation/content epoch/cursor/lifecycle/replay policy/terminal sequenceをvalidate。unknown future schema raw JSONはpreserveし、current codeはdecode/action対象外。max128 binding cap。
- ChangeLogはhash chainをverifyし、record count cap/retention、segment before/after IDs、operation metadataを保存。History fileはrevision ID/parent/manifest blob listを検証し、current revisionからparent chainを維持。
- Metadataはtitle/author/recorded times/location/participants/tags/custom fieldsの文字数/件数/制御文字/重複を検証し、unknown keysはextraでpreserve。Time parserはUTC calendar bounds/leap yearを検証。
- このpassで新規P0/P1 schema/path traversalは確定しなかった。

### 2回目: audio encode・memory・history graph・crash durability
- Export Audio Shape::convertはsource channels>2をmono mix、target rateへresampleし、chunked PCM16 outputを生成。multi-channel mixed Vecはchunkごとに新規allocation。前回memory review candidateと同じく計測待ち。
- same_formatはAudioSource::extension()とtarget extensionを比較し一致すればoriginal bytesをcopy。AudioSource::extensionは「format hint」で実codec/containerを保証しないため、拡張子と実内容が不一致のfileではwrong bytesを同じ拡張子でexportし得る。**RES-P2-012** として実codec/container確認を登録。
- FLAC encoderはbounded task/worker数、block size/channel/rate、PCM16 conversion、CRC/stream verificationを実装。最終frameがblock_len未満になり得るがSTREAMINFO min/max blocksizeは同じfull block_lenを記録。FLAC spec上minimum block sizeは実際の最小frame sizeを反映すべきで、third-party decoder interoperability/seek metadataに問題となる可能性。**RES-P2-013** としてheader min blocksize correctionを登録。
- FLAC workers max4、task PCM bounded、per-frame encoded bytes, frame number, CRC, footer, verification readを確認。unsupported sample/rate/channels returns error; caller must use temp output and delete partial file.
- History::from_file validates schema/revision IDs/parent links/unique blob names/sha and current revision chain. RevisionPlan::next compares file hashes and creates child only when content differs. prune keeps bounded recent revisions and required parent chain. ChangeLog hash chain verifies retained records.
- Progress meter is thread-local, monotonic percentage, 100ms throttle, cancellation callback. watch guard clears meter on panic/return. Nested watch would replace outer meter rather than restore it, but current vdoc call graph has no nested watch use found.
- Recovery leftover finder uses DirEntry.file_type().is_file() (no symlink follow) and filename convention. inspect/recover validate VDoc manifest and create recovered sibling with unused name; source temp is renamed, never overwritten. Direct helper callers should still enforce no-follow path checks.
- VDoc atomic write paths sync file and rename; parent directory sync behavior is handled in write/backup paths. replacing.rs general helper parent sync remains RES-P3-034.
- This pass finds P2-012/013.

### 3回目: malformed file・format compliance・counterexample
- Alignment time validation only checks start<=end and MAX_SAFE_INTEGER, not containment in segment/audio. A corrupt VDoc can supply char alignment far beyond segment/audio timeline. It may cause incorrect playback seek/selection or out-of-range UI time. **RES-P3-035** maintained; add segment.range/audio.frames bounds in conversion or domain constructor.
- same_format mismatch is code-path reachable because AudioSource.extension is only a hint from the file path. If MP3 bytes are named .wav and decoded by content probe, WAV export fast path can copy MP3 bytes into .wav. P2-012 maintained; exact codec/container metadata should gate byte-copy fast path.
- FLAC header uses min/max block size both equal block_len regardless of final partial block. For frame count not divisible by block_len, actual last frame is shorter. P2-013 maintained; header should advertise actual min frame size or pad final block consistently.
- History parent graph and applied/recovery binding limits fail closed for unknown schema, duplicate IDs, missing parent and invalid cursor. No new P1.
- Metadata free-form recorded_at is intentionally not calendar-validated at VDoc layer; app-core trim adjusts only ISO-like timestamps. Invalid date is not a VDoc invariant because arbitrary user string is allowed.
- Test code covers VDoc version migration, path/size/JSON depth caps, malformed segment/chunk/speaker/lineage, backup recovery, history hash chain, FLAC open/readback, interrupted write/rename fault points. Tests not run.
- 3回目の反証で新規P0/P1なし。RES-P2-012/013、RES-P3-035を維持。

### 追加指摘
- **RES-P2-012**: crates/vdoc/src/encode.rs::same_format。AudioSource::extension is a hint, not actual codec/container; matching extension fast path can copy mismatched source bytes into a misleading output extension. Probe actual format before byte-copy.
- **RES-P2-013**: crates/vdoc/src/flac.rs::header/write_with. STREAMINFO min block size always full block length, but last encoded frame may be shorter; external FLAC decoder interoperability/metadata can be invalid.
- **RES-P3-035**: crates/vdoc/src/convert.rs::segment_of. CharTime alignment can exceed segment range/audio frames despite start<=end and JS-safe validation. Enforce timeline containment.
- Prior RES-P3-034 (replacing parent directory sync) remains.

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| DTO/schema | manifest/model/limits/metadata conversionを確認 | alignment containment |
| Recovery metadata | applied cursors/content epoch/binding version/lifecycleを確認 | future schema mixed update behavior |
| History/change log | revision graph/hash chain/retentionを確認 | large history benchmark |
| Audio export | mix/resample/PCM16/FLAC CRC/footer/readbackを確認 | same-format codec probe, FLAC min blocksize |
| Progress | thread-local monotonic/throttle/cancelを確認 | nested watch behavior test (no current nested call found) |
| Leftover recovery | no-follow directory enumeration/manifest validation/unique renameを確認 | direct helper symlink fixture |
| Memory/performance | bounded FLAC workers/PCM task buffers/JSON limitsを確認 | multichannel export peak RSS |

**結論:** VDoc schema/conversion・history/recovery metadata・audio encodingの16ファイルについて、schema/read/write invariant、encoding/memory/history durability、malformed/format/counterexampleの3passを実施。新規P2はRES-P2-012/013、P3はRES-P3-035。テスト/benchmark未実施。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ28: Batch engine worker・EditJournal durable writer/scan/recovery（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の以下2ファイルを全範囲取得して確認した。

- crates/app-core/src/batch.rs（577行）
- crates/app-core/src/edit_journal.rs（1530行）

関連するActor batch scheduling/worker join, batch::JobDb/publish/recover, ProjectState edit journal cadence/save cleanup, vdoc save/open/history, project lock/recovery marker, child process kill testと照合。test codeの全crash points/multiprocess casesを静的確認、実行なし。

### 1回目: batch worker contract・edit journal generation pair
- Batch Governorはrealtime/recognizer backlogでFull/Reduced/Waitingをhysteresis制御。EngineCacheはconfig一致時だけrecognizerをreuseし、routeをJob channelへ付け替え、new_session成功時だけkeep。失敗/停止/次Jobなし/設定変更はcancel+drop。
- Batch runはPublishing stateならresume_publishし、Lostだけstartして再認識。InputIdentity check→full SHA256→AudioTrack open→dedicated Core→recognition→VDoc staging save→batch::publish。input変更/消失はNeedsInput。
- feederは1秒chunk、governorでrealtime pace、stop poll 100ms、Final deliveryをCoreへ適用してfinish_job後にsave/publish。進捗は1秒周期でDB/UIへ。
- EditJournalWriteはsnapshot + metadata + ticket。writeはglobal WRITE_LOCK、Published floor、primary/backup two-file pair、snapshot SHA256、atomic metadata replace、parent sync、reopen verifyの順。古いticketはnewer publish/remove後にno-op。
- primaryがvalidならbackup snapshot/metaを個別atomic copyし、primary snapshotをVDoc save、metaに新snapshot hashを書き、atomic replace。どのcrash pointでもprimary/backupの少なくとも1組を完全に残す構造。
- removeはbackup metadata→backup snapshot→primary metadata→primary snapshotの順で削除し、remove ticket floorを先に上げる。古いwriterが削除後にjournalを復活させない。
- scanはprimary/backup pairをinspectし、primary不整合時のみbackupを採用。version/hash/VDoc openを確認し、壊れたrecordは理由付きで一覧へ出し自動削除しない。active writerのhost/PIDはskip。
- このpassで新規P0/P1 durable pair破損は確定しなかった。

### 2回目: concurrency・I/O/memory・recovery metadata trust
- WRITE_LOCKはwrite/remove/sweepを同一processで直列化。Published floorはticket orderingを守り、late old writerがnew generation/remove後に復活しない。Atomic tempはsame directory + create_new、copyはsync_all + atomic replace + parent sync。
- **RES-P2-014**: inspect_pairはmetadata JSONをparseしてsnapshot SHAを照合するが、meta.project_idと開いたsnapshotのopened.meta.project_id、meta.base_revisionとopened.history.currentの一致を検証しない。restore_modeはmeta.project_id/base_revisionとoriginal VDocを比較してOverOriginalを選ぶ一方、apply_edit_recoveryはrecovered snapshotのproject_idを再照合せずcurrent Core documentを置換する。metadata sidecarだけを改変/破損させ、別project ID/base revisionを現在のoriginalへ合わせると、別project snapshotをOverOriginalとして既存projectへ適用し得る。metadataとsnapshotのidentity binding検証をinspect_pairで必須化する必要。P2登録。
- **RES-P2-015**: inspect_pairはmeta_pathをstd::fs::readでサイズ上限なしに全量読み込む。startup scanは全.vdoc sidecarに対してこれを実行し、巨大/壊れたJSON sidecarでunbounded allocation/OOMの可能性。metadata DTOは小さく、1MiB程度のhard cap + File::take(limit+1)で実読込を制限すべき。P2登録。
- Published(Vec<(PathBuf,ticket)>)はpathごとのfloorをremove後も保持し、project/run pathが増えるたびentryが増加。long-running processでunbounded VecとO(N) lookup/raise。**RES-P3-036** としてcleanup/bounded map確認候補。
- scan_untilはread_dir entriesをpathへ変換し.vdoc extensionで絞るがsymlink_metadata no-follow checkなし。inspect_pair/openはsymlinkをfollowしてread-onlyで開く。journal recoveryはuser-selected action後もoriginal fileは保存前に上書きしないが、local app data内symlinkはuntrusted read targetになる。P3 candidate。
- write holds global WRITE_LOCK while vdoc save/hash/copy, serializing every edit journal in one process. Actor has one Core writer, but other Core instances in same process/tests could block. no current parallel project writer in product.
- temp_owner_pid uses process_alive(pid)==Some(false) only; unknown/reused/live temp remains. safe fail-closed. startup scan tests SLO 220 entries/1s and cancellation.
- Batch recognize calls feeder.join without timeout; duplicate with Actor-level RES-P3-017 and no new ID. save_and_publish relies on JobDb.begin_publish state check, so a job cancelled before publish cannot transition from Cancelled to Publishing. Cancellation during final save may still finish save/staging but publish transition rejects; no wrong output publication.
- memory: journal snapshot SHA reads 64KiB; VDoc snapshot write has own size caps; sidecar read is the only unbounded allocation.

### 3回目: stale metadata・partial pair・crash/kill counterexample
- metadata project_id/base_revision are generated from Core project state and should match snapshot/history. Current inspect_pair validates snapshot_sha256 only. Because metadata itself has no hash/signature and is independently mutable, a valid JSON edit can misroute restore_mode. P2-014 maintained.
- EditJournalMeta.snapshot_sha256 is optional for legacy journals; legacy pair has no cryptographic snapshot/metadata binding. Current new writes always set hash. For legacy, project_id/base_revision cross-check remains necessary.
- sidecar read cap is absent in both primary and backup inspect. A huge .json file can be loaded during startup scan. P2-015 maintained.
- crash tests enumerate all fault points from probe and kill child OS process; recovery process reclaims lock, verifies primary or backup complete generation, writes next generation, releases lock. Tests also cover first generation incomplete, primary/meta mismatch, concurrent writers, cleanup failure, stale writer cannot resurrect, 200 journals/1s/cancel.
- remove failure can leave a broken primary snapshot after metadata removed and backup already removed; removal is called only after recovered project is durably saved, so source journal is no longer needed. A malformed leftover is shown with reason and not auto-applied.
- Edit recovery apply preserves source snapshot/meta until subsequent project save cleanup. restore_mode opens original only if project ID and base revision match metadata; otherwise AsNew. Without snapshot identity check, RES-P2-014 remains.
- Batch engine route is set None before cache release/new_session, so old callback delivery after route swap is dropped. new_session separates timeline. Batch feeder join unbounded but Actor has shared shutdown deadline and can detach job thread for startup recover.
- 3回目の反証で新規P1なし。RES-P2-014/015、RES-P3-036を登録。

### 追加指摘
- **RES-P2-014**: crates/app-core/src/edit_journal.rs::inspect_pair / restore_mode / Core::apply_edit_recovery。metadata project_id/base_revision not cross-checked against opened snapshot project_id/history.current; altered sidecar can make unrelated snapshot eligible for OverOriginal restore. Validate pair identity before listing/applying.
- **RES-P2-015**: crates/app-core/src/edit_journal.rs::inspect_pair. std::fs::read(meta_path) unbounded at startup for every recovery item. Hard file-size limit and bounded read required.
- **RES-P3-036**: crates/app-core/src/edit_journal.rs::Published. Path→ticket floor Vec never pruned after journal removal/project close; unbounded memory and O(N) floor lookup.

### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Batch worker | engine cache/governor/feed/save/publish/resume stateを確認 | native cancel/join hang (RES-P3-017) |
| Engine cache | route detach/new_session/release/dropを確認 | factory failure/late callback stress |
| Edit journal pair | primary/backup snapshot/meta/hash/atomic renameを確認 | sidecar size cap・identity cross-check |
| Writer ordering | ticket/floor/global lock/remove anti-resurrectionを確認 | Published floor pruning |
| Startup scan | active writer skip/backup fallback/cancel/220 item SLOを確認 | symlink no-follow check |
| Recovery apply | original vs AsNew/linked audio/source retentionを確認 | malformed metadata pair regression |
| Crash consistency | fault point/OS kill/restart/multiprocess testsを静的確認 | tests実行・Windows/macOS実機 |

**結論:** Batch engine worker・EditJournal durable writer/scan/recoveryの2ファイルについて、worker/generation contract、concurrency/I/O/metadata trust、stale/crash/partial pair反証の3passを実施。新規P2はRES-P2-014/015、P3はRES-P3-036。テスト/kill matrix未実行。コード修正・mainへのマージなし。全追跡コードレビュー継続中。

## Stage 1 追加バッチ29: Audio meeting mix・echo cancellation・video AAC extraction・source adapters（2027-01-02）

### 対象と取得範囲
固定基点 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の以下8ファイルを全範囲取得して確認した。

- crates/audio/src/echo.rs（761行）
- crates/audio/src/extract.rs（511行）
- crates/audio/src/meeting.rs（684行）
- crates/audio/src/host.rs（85行）
- crates/audio/src/pulse.rs（87行）
- crates/audio/src/source_adapters.rs（510行）
- crates/audio/src/device_info.rs（121行）
- crates/audio/src/lib.rs

関連するRecorder/Source contract、DeviceWorker/CPAL/Pulse loopback、app-core feeding/EchoRemover integration、VDoc audio export、meeting device selection/loopback silence deficitと照合。test codeは静的確認、実行なし。

### 1回目: source contract・meeting timeline・video extraction
- MeetingSourceはmic/PC audioをmono 16kHzへConformし、2ch interleave。open順/anchor差を無音で補い、2つのqueue length差をSLACK 600msまで待ち、超過は無音fill/late data dropで時間軸を合わせる。
- 片方のsource lost時はLost notice + Reopening worker、再open後はRestored notice。片方が欠けても他方で続行し、両方lostはSourceRead::Failed。stop時はreopen worker Drop cancelを立て、buffer tailをdrainして終了。
- dropped_framesは累積counter差分を無音で埋め、録音ごと最初の1回だけnotice。align/discard_lateはfilled silence分だけ遅着データを捨て、2チャンネルの同期を保つ。
- EchoRemoverは16kHz stereo, 512 FFT/128 hop, 32 taps adaptive filter, 32,768 sample lag search, 4s hold, dual direction cancellation。相互相関でlagが連続一致した時だけ更新し、front/back filterを比較して学習汚染を避ける。非finite inputは0へ置換。process+finishは入力と同じ長さのinterleaved outputを返す。
- Video extractionはAAC packetをdecodeせずMP4/MKVからm4aへ移し、stts/stsc/stsz/co64/moov/mdatを構成。書いた後に再openし、sample rate/channels/frames/codec/extra_data/packet bytes+pts CRCを確認。MatroskaはAAC LC 1024 frameのみ、1ms timebaseをframe timelineへ丸める。
- Audio host selectionはdefault input host/loopback host fallback、system-default device watch、meeting ID parser。Pulse monitor uses 16kHz/mono source adaptation.
- このpassで新規P0/P1 source ownership/meeting time alignment/video extraction corruptionは確定しなかった。

### 2回目: DSP/performance・buffer lifecycle・packet bounds
- MeetingSource buffers are drained per read; SLACK caps normal wait and late queue discard. Reopen thread has cancel-on-drop; sender failure drops newly opened source. Source stop prevents future reopen and drains tails.
- EchoRemover fixed history/tap/FFT buffers are bounded, but render/Path::remove allocates many Vecs per 128-frame hop: windowed/time/spectrum-ready plus per-path power/estimate/error/step. process also allocates two channel hop Vecs. At 125 hops/sec and two paths this creates substantial allocator churn in the live ASR feeder. **RES-P3-037** as realtime allocation optimization candidate; no benchmark/RSS to promote to P2.
- EchoRemover::release clones Frames/history and recent_cleaned once at initial held audio release, temporarily copying ~1MB of fixed spectra. It is a one-time session allocation, not per-hop.
- SourceAdapters::Conform performs streaming channel mix/resample and drains pending tail on stop. It stores a running amplitude limit to clamp resampler overshoot. limit initializes to 1.0, so inputs whose peak is below 1.0 are not actually constrained to their original peak; overshoot may raise low-level audio slightly. **RES-P3-038** candidate.
- Conform::dropped_frames rescales inner dropped frames by target/source sample rate with unchecked u64 multiplication; extremely long frame counters can overflow, but real session length/rates make reachability remote. **RES-P3-041** candidate.
- Pulse monitor computes fragment bytes as (rate/50)*channels*4 in u32. Invalid/extreme Pulse sample rate/channel metadata can overflow before BufferAttr is configured. **RES-P3-040** candidate; normal server formats are far below this.
- Extract AAC packet loop caps packet size at u32, rejects trim_start/trim_end, checks monotonic packet PTS, writes 64-bit mdat size, limits MP4 atom sizes to u32 and verifies output by reopening.
- Extract coarse Matroska computes next=at+length with unchecked u64 addition; malicious timestamp near u64::MAX can overflow/panic or wrap. **RES-P3-039** candidate; use checked_add and reject malformed packet timeline.
- MeetingSource::emit reserves count*2 samples, count is bounded by queue length; no practical overflow. Lane fill_to resize uses queue length and align drains every call.
- No new P2 without measurement.

### 3回目: device loss/reopen・malformed packet/timestamp・counterexample
- Reopening Drop sets cancel AtomicBool; MeetingSource.stop drops Reopening and stops live Source. Worker checks cancel before retry, and if receiver is dropped after a successful open, send fails and source is dropped. No detached infinite retry thread.
- If both meeting sources become unavailable, read returns Failed and leaves recovery to Recorder's source reopen/pause handling. A single source failure with other active emits Lost and keeps other channel. Required user-selected source failure aborts open.
- Echo process handles odd-sized input by buffering incomplete interleaved samples; finish emits exactly received frame count. NaN/Inf are zeroed before FFT. Short/empty inputs preserve output length. Search lag ranges are fixed and bounded; negative lag hops saturate to zero.
- SourceAdapters::PickChannels validates nonempty channel list and channel IDs against inner.channels; read chunks_exact(total) relies on Source contract of whole frames. Metered peaks vector is channel-sized. Conform input/output channel count/rate are validated at wrap.
- SourceAdapters::Conform.limit is initialized 1.0 and updated with max input abs; the existing test uses level 1.0 and 1.5, so it does not detect sub-unity peak overshoot. RES-P3-038 maintained.
- Pulse sample rate/channel values originate from server-provided Pulse sample spec; normal libpulse validates spec but explicit checked multiplication is missing. RES-P3-040 maintained.
- Extract AAC packet_frames only accepts AAC-LC 1024 samples, so unsupported 960/other profile returns false and caller can re-encode. next=at+length has no checked addition. RES-P3-039 maintained.
- Echo DSP correctness tests cover far voice removal, own voice preservation, double-talk learning, returning own voice, silence before first voice, short/nonfinite input. No tests executed.
- 3回目の反証で新規P0/P1/P2なし。RES-P3-037〜041を登録。

### 追加指摘
- **RES-P3-037**: crates/audio/src/echo.rs::Path::remove / EchoRemover::render/process. Per-hop/per-path temporary Vec allocations on live feeder DSP path; reuse fixed buffers to reduce allocator churn. Benchmark before severity promotion.
- **RES-P3-038**: crates/audio/src/source_adapters.rs::Conform. amplitude limit starts at 1.0, so resampler overshoot is not capped to source peak when input peak <1.0. Initialize from observed peak or first chunk; add low-level sine/square regression.
- **RES-P3-039**: crates/audio/src/extract.rs::copy_audio coarse Matroska branch. unchecked at+length for packet PTS near u64::MAX.
- **RES-P3-040**: crates/audio/src/pulse.rs::open_monitor. u32 multiplication for fragment bytes can overflow on malformed/extreme server sample spec.
- **RES-P3-041**: crates/audio/src/source_adapters.rs::Conform::dropped_frames. unchecked u64 multiplication when rescaling dropped frame counters.
 
### 追加バッチ判定
| 観点 | 判定 | 未完了 |
|---|---|---|
| Meeting sync | open anchors/SLACK/fill/drop/finish/reopenを確認 | dual device hotplug実機 |
| Echo DSP | lag search/adaptive filter/gate/double talk/nonfinite/lengthを確認 | live CPU/allocation benchmark |
| AAC extraction | packet copy/MP4 atoms/timebase/CRC/readbackを確認 | malformed PTS/large atom fixture |
| Source adapters | channel pick/meter/resample/mix/stop tailを確認 | low-level peak clamp test |
| Host/loopback | host fallback/system default watch/ID parserを確認 | Pulse malformed sample spec |
| Lifecycle | Reopening cancellation/drop/source stopを確認 | repeated device loss stress |
| Memory | fixed DSP history/task buffers + temporary allocationsを確認 | 1h meeting RSS/CPU |

**結論:** Audio meeting mix・echo cancellation・video AAC extraction・source adaptersの8ファイルについて、source/meeting/format contract、DSP/performance/buffer bounds、device/malformed/counterexampleの3passを実施。新規P0/P1/P2なし。RES-P3-037〜041を登録。テスト/benchmark/実機検証なし。コード修正・mainへのマージなし。全追跡コードレビュー継続中。


## Stage 1 追加バッチ30: Actor crash/restart・shutdown hang・linked recovery integration tests（2027-01-02）

### 対象と取得範囲

以下5ファイルを全範囲取得し、fixture setup/cleanup、process boundary、assertion、timeout、fault injection pointを確認した。

- crates/app-core/src/actor/asr_recovery_kill_tests.rs（293行）
- crates/app-core/src/actor/hung_shutdown_tests.rs（188行）
- crates/app-core/src/actor/linked_recovery_tests.rs（351行）
- crates/app-core/src/actor/restart_recovery_tests.rs（1173行）
- crates/app-core/src/actor/save_durability_tests.rs（246行）

参照した実装: actor/shutdown, child_process, fault, edit_journal, recovery, project save, lock, maintenance, ASR recovery, vdoc persistence. 実行は行わず、test codeの静的レビューのみ。

### 1回目: test scenario coverage・process/fixture contracts

- ASR recovery kill matrixはboundary save、project save write、final saveの3点で子プロセスを停止・killし、journal bytes/owner sidecar保持、cursor上限、再起動後のInterrupted lifecycle、terminal cursor、二重適用なし、再試行idempotencyを検査する。
- Hung shutdownはSource::readとRecognizer::feed_live/finishをそれぞれparkさせ、shared shutdown deadline後もactive markerを保持すること、子プロセス内で呼出し時間を測ることを確認。
- Linked recoveryは音声journalとEditJournal metadataのproject/time/range/link条件を組み合わせ、1件への統合、誤リンク防止、旧journal保持、Later/Deleteの両ファイル操作、音声open失敗時の分離fallbackを検査。
- Restart recoveryは子プロセスで実際のkill/releaseを行い、最後の正常journal generation、復旧後save前kill、save中kill、save後cleanup前kill、再復旧/重複なしを検査。read-only lock contention、複数project同時保存、2 process lock race、cross-project recovery isolationも含む。
- Save durability testはDirectorySyncUnavailable/Unconfirmedをtarget directory nameでinjectし、前者は認識継続とCompleted binding保存、後者は認識開始拒否と空Documentを検査。Windows shared-folder testは環境変数がない場合skip相当で終了する。
- fixturesはOS temp directory/child process/data dirを分離し、testごとにremove_dir_allを呼ぶ。timeoutはevent受信・状態pollに設定され、基本的に固定sleepのみで同期していない。

### 2回目: concurrency・isolation・test reliability・resource behavior

- Child process harnessによりhung thread/OS kill/lock ownerを親プロセスから観測し、テストプロセス自体の永久停止を避ける。restart scenarioでは古いPID/project ID/base revision/snapshot identityを再検査。
- Multi-instance testsは同じdata directoryで異なるproject lock/Recovery journalを作り、read-only sideのSave拒否とfile bytes不変、writer終了後のownership handoffを確認。別projectは並行save/shutdown後もmetadata/journalが混ざらない。
- Stress cyclesは環境変数で増やせる。thread leak/RSS testはLinux /procだけで実施し、他OSではskipする設計。RSS許容値に固定32MiB + cycleあたり64KiBの余裕を設ける。
- Startup candidate SLO testは200件/1秒、500件/3秒を3回中2回で判定し、shutdown後late eventが届かないことを検査。測定はCoreHandle attachからeventまでのwall-clockで、fixture journal生成時間を含まない。
- **RES-P3-042**: save_durability_tests.rsのtranscribeは3回目のsaved通知で終了を判定し、asrStartNotSaved/asrFailedでもbreakする。通知順序/duplicate saved eventが将来変わった場合、終端保存完了前にtestが抜ける可能性がある。現状は開始通知・terminal save通知のコード順に依存し、assert_transcribedのCompleted bindingが未完了を検出するため完全なfalse positiveにはならないが、phase/job IDを追って終了境界を識別する方が堅牢。P3のtest reliability候補。
- **RES-P3-043**: restart_recovery_tests::repeated_start_edit_shutdown_does_not_leak_threadsはcycle後に200ms sleepしてthread/RSSを測るが、非同期OS/allocator解放の静穏化を時間だけに依存。遅いCIや遅延reaperの完了前に計測してflakeまたは本当のleakを隠す可能性。explicit quiescence/worker count telemetryを使う候補。
- linked_recovery_tests::old_journal_is_linked...では2回目のApp::start(...).linked()の戻り値Appを保持しないが、CoreHandleはDropでshutdownする設計。temporary dropを通しており、リークとは判定しない。
- save_durability_tests::transcribeは最後にhandleをdropしてCore shutdownを通す。通知受信後の200ms quiet periodで同じcommandからの追加Noticeを集める設計。deadlineは全体15秒。
- 重大なtest-only P1/P2欠陥は確定しなかった。

### 3回目: boundary/counterexample・cleanup・false positive反証

- ASR kill testのWAV fixtureはframes * 2をu32計算するが、呼出しは32,000 frames固定。production inputには使わず、テストfixture境界の問題は現時点で登録しない。
- Linked recovery fixtureはtext_end.checked_add_signed(extra)を用いてframe数を計算し、負のaudio lengthをwrapさせない。unrelated/misaligned casesはseparate itemsへfallbackし、apply後saveまでsource recording/edit fileを保持。
- Restart recovery restart_and_recover_untilのstop-after-apply pathはjournal tickを1時間に設定し、recover直後/save前のmarkerで親がkillする。save中killでは元VDoc bytesの完全一致、save後cleanup前killではsaved metadataの保持と次回Deleteを確認。
- Lock race testは2 childがready後、同じgo fileで同時にacquireし、exactly one Ownedを要求。両者終了後に親がreacquireできることを検証。競争の直前まで同期するため時間依存の競合を適切に誘発する。
- Repeated thread testはprocessごと測るので別testのthread数に影響されない。/proc/self/task未対応OSはskip。現状のsleep依存はP3 test reliability候補として残す。
- save_durability_tests::injectはtarget.parent().file_name()で注入条件を判別し、target directory名のみを使う。同期結果以外を改変せず、実共有フォルダケースは実環境変数があるWindowsだけで実行される。
- No test was run; review conclusions are static only. No test false positive or production P0/P1/P2 issue was confirmed in this batch. RES-P3-042/043 are retained as test robustness improvements.

### 追加指摘

- **RES-P3-042**: crates/app-core/src/actor/save_durability_tests.rs::transcribe。saved noticeの通算件数でphaseを判定して終了し、保存通知の順序/重複に暗黙依存。save ID/ASR job IDとterminal binding lifecycleを追う方が堅牢。
- **RES-P3-043**: crates/app-core/src/actor/restart_recovery_tests.rs::repeated_start_edit_shutdown_does_not_leak_threads。200ms sleep後のthread/RSS計測が遅延reaper/allocator releaseを同期しない。explicit quiescence/worker telemetryが望ましい。

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| ASR restart kill | 3 crash points・cursor・owner・idempotency assertionsを確認 | test実行/OS kill実測 |
| Shutdown hang | Source/Recognizer hangを分離し期限とactive markerを検証する設計 | test実行/Windows driver |
| Linked recovery | time/range/project match・keep/delete/fallbackを確認 | test実行/境界fixture |
| Edit journal restart | kill/release/save/cleanup/lock race/multiprocessを確認 | test実行/長時間cycles |
| Save durability | unavailable/unconfirmed/shared folder分岐を確認 | Windows shared folder実機 |
| Test robustness | timeout/cleanup/child isolationを確認 | RES-P3-042/043の同期改善 |

**結論:** Actor fault-injection/restart integration testの5ファイルを3passで静的レビュー。新規production P0/P1/P2なし。test robustness候補RES-P3-042/043を登録。テスト実行・実機検証なし。コード修正・mainへのマージなし。全コードレビュー継続中。


## Stage 1 追加バッチ31: App Core integration tests（DB backup・ASR restart・batch・core・fault injection）（2027-01-02）

### 対象と取得範囲

以下5ファイルを全範囲取得し、test fixture、mock behavior、event wait、assertion、cleanup、OS conditionalを確認した。

- crates/app-core/tests/app_db_backup.rs（352行）
- crates/app-core/tests/asr_restart_recovery.rs（671行）
- crates/app-core/tests/batch.rs（859行）
- crates/app-core/tests/core.rs（730行）
- crates/app-core/tests/fault_injection.rs（1217行）

合計3,829行。production code（db_backup, actor batch/recognition, Core, edit journal, durable event journal, VDoc recovery, project persistence）との呼び出し契約を横断照合した。テストは実行していない。

### 1回目: behavior coverage・fixture correctness・state assertions

- App DB backup tests: 起動時/手動backup、暗号化header・平文語非露出、restoreで失われる辞書範囲のnotice、壊れたDBの保存/backup復旧、別key失敗時にDBを上書きしない、sealer無しの作成拒否、世代上限/改ざん検知、並行backup generationの一意性とpruneを検査。
- ASR restart tests: Active bindingのboundary/final snapshot、dirty project拒否、unmatched normalization failure、candidate scan後journal tamper、sequence gap/duplicate、cursor ahead、content epoch mismatch、owner sidecar mismatch、durable completion後のretry拒否を検査。
- Batch tests: output collision/invalid input、damaged audio notice、Job failure isolation/retry、InputIdentity mismatch/relocate、Running crash recovery、Unconfirmed publish resume/discard ownership、cancel/pause、realtime governor Reduced/Waiting/Full、engine unavailableを検査。
- Core tests: projection/event replay differential、multi-segment edit/undo atomicity、stale revision merge、domain RejectCode mapping、structure+speaker operations、subscription lifecycle、MoveBoundary、reviewed/note/heading inheritance、change history、paragraph operationsを検査。
- Fault injection tests: recognizer error/panic後の確定本文保持、durable Active barrier、cancel時accepted callback drain、whole-file resume、crash後複数speaker recovery、terminal cancel persistence、engine rebuild、missing model、unwritable project pathを検査。
- Test-only FakeSealerは意図的にXORであり、実暗号方式/強度を検証しない。目的はSealer trait契約・wrong-key failure・backup flow検証で、production cryptography testとは混同しない。
- このpassで新規production P0/P1の欠陥は確定しなかった。

### 2回目: concurrency・event synchronization・retry semantics・test reliability

- Batch Factoryは最初に生成するUI engineと次のBatch engineを識別し、per-job feed samples/backlog/live holdを計測。Job restart testsはDB stateをRunning/Publishingへ直接設定し、worker/DB/recovery境界を再現している。
- Unconfirmed testsはoutput directoryを別pathへrenameし、stagingをmissingにしてから復帰させる。discard時はinode/file identityが変わった同内容fileを削除しないこと、file access不可時にrecordを保持することを確認。Unix/Windowsで失敗の作り方を分離。
- Fault injectionのdurable-start BarrierRecognizerはnew_sessionでproject VDocを再openしActive recovery bindingの保存を確認してからfeedを許可。CancelBarrierRecognizerはfeedをgateで止め、cancel後のdrain_eventsからFinalを送るため、callback receipt→Final commit→Cancelled terminal saveの順を具体的に検査。
- ResumeRecognizerは初回sessionの2秒でcancel待機、再session origin/供給sample数/話者ID分離を検査。crashed_copyはproject VDocとASR events/owner sidecarを別rootへ複製し、再現をproduction process stateから分離。
- **RES-P3-044**: app_db_backup.rs::wait_for と asr_restart_recovery.rs::wait_for は各recv_timeoutに10/15秒を設定するが、predicate不一致eventを受信するたびtimeoutがリセットされる。event flood/意図しない定期eventが続くとテスト全体にwall-clock上限がなくなり、CI hangになり得る。関数開始時のabsolute deadlineを共有し、remaining timeをrecv_timeoutへ渡す方が堅牢。test reliability P3。
- batch.rsのthrottle testは1.5秒/0.8秒のsleep後にfeed量を比較するため、CPU負荷の高いCIで厳密な時間見積もりが揺れる可能性。上限に4秒余裕があり、waiting中はsample count不変を確認するため大きな誤判定リスクとはしない。
- fault_injection helper start_when_ready/asr_statusはpoll/snapshotで状態を確認する。Receiverを短命で作るが、Receiver drop後のsink sendがfalseを返し、subscriptionが解除される契約に整合。
- app_db_backup concurrent testはDB read-only snapshotを複数threadで作り、unique IDと各listed backup extractを確認。DB contentを同時更新するstressではないことをscopeとして明記。
- このpassで新規production P1/P2はなし。

### 3回目: malformed state・counterexample・cross-test interference

- ASR fixtureはsequence gapを作る際にfile preambleを残して2番目の完全recordから再構築し、record magicの検出数をassert。duplicate fixtureはfirst complete record全体をappendし、binary schema layoutに依存しない。payload内magicが偶然現れるfixtureは使用していない。
- cursor_ahead fixtureはcursor 1→2をcontiguousに進めてからjournal tailが1 recordだけのstateを作るため、API側のcursor validationを回避せず異常stateを正しく構成。
- Batch staging testsはowner stampとoriginal file identityを照合する。same-bytes/new-inodeを拒否するので、別processが置換したfileを誤削除しない契約をtestする。state transitionの後にDB rowを消し、filesystemが空であることまで確認。
- Core event replay helperはSnapshotで状態を置換しPatchをbase revision順に適用、patch mismatchならpanicする。Coreが出すevent streamとのstrict differential testで、stale patchのfallbackはproduction projection側testで別途担保。
- Fault injection whole-file resume testは前半Final/Cancel後にCancelled binding save、再openでresumable、session origin=2sec、fed=8sec、new speaker IDを確認。crash replay testsはjournalにFinal/Normalized/speaker eventsを追加し、recovered document/speaker mapping/continuation start=5secを確認。
- app_db_backup testsはFakeSealerのheaderとXORのみを検証し、暗号化security propertyの証明には用いていない。テスト説明と実装責務は整合。
- Temp dirsはprocess ID + case labelで構成。test runner内で同じtestは通常1回ずつだが、同一testの並行runまたは複数test processで同じPID/name空間が共有される場合はpath collision余地がある。現在のtest harnessはtest functionごとに固有labelを使うため、今回P3追加なし。
- 3回目の反証で新規production P0/P1/P2なし。RES-P3-044を維持。

### 追加指摘

- **RES-P3-044**: crates/app-core/tests/app_db_backup.rs::wait_for / crates/app-core/tests/asr_restart_recovery.rs::wait_for。predicate不一致eventごとにrecv_timeoutが再設定されるため、event flood下でabsolute test deadlineを超えて待つ可能性。single absolute deadline方式へ変更する候補。

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| App DB backup integration | encrypt/restore/corruption/wrong-key/generation/prune/concurrency scenariosを確認 | test実行/実Sealer Windows integration |
| ASR restart recovery | durable binding/cursor/sequence/epoch/owner/tamper/idempotencyを確認 | fault injection tests実行 |
| Batch integration | enqueue/output identity/failure/retry/recovery/publish/cancel/throttleを確認 | worker/FS integration tests実行 |
| Core projection/edit | patch replay/undo/revision/speaker/history/paragraph behaviorを確認 | property tests実行 |
| Fault injection | panic/error/durable barrier/cancel drain/restart/resume/model missing/save failureを確認 | Unix/Windows tests実行 |
| Test reliability | timeouts/temporary state/OS cfg/fake cryptographyを確認 | RES-P3-044 absolute deadline化 |

**結論:** App Coreの5 integration test filesを3passで静的Deep Review。新規production P0/P1/P2なし。test robustness候補RES-P3-044を登録。テスト実行・CI確認なし。コード修正・mainへのマージなし。全コードレビュー継続中。


## Stage 1 追加バッチ32: History・live ASR・long recording・new chunk・notice IPC tests（2027-01-02）

### 対象と取得範囲

以下5ファイルを全範囲取得し、fixture、test doubles、environment contract、event ordering、timeout、cleanup、assertionを確認した。

- crates/app-core/tests/history.rs（474行）
- crates/app-core/tests/live_asr.rs（896行）
- crates/app-core/tests/long_recording.rs（271行）
- crates/app-core/tests/new_chunk.rs（808行）
- crates/app-core/tests/notice_labels.rs（408行）

関連するProject revision/backup, Actor recording/ASR, LiveEngine/MeetingSource/feeding, AudioTrack, domain recognition/structure, TextStage/speaker, noticeLabels.ts/Notice IPC fixtureと照合した。3passすべて静的レビューであり、テスト・実ASRモデル・実機録音は未実行。

### 1回目: Behavior coverage・range/timeline・fixture assumptions

- History testsはProject saveごとのrevision parent graph、revision restore後の分岐、autosave interval validation/due/locked state、Actor backup generation/unchanged skip/restore、新規project first backup on shutdown、pending save markerによるtemp VDoc leftover scan/inspect/recover/discardを確認。
- Live ASR integration testsは実ASR library/modelを環境変数でロードし、imported file→Final commit、別channel simultaneous finals→document time ordering/overlap、短いrangeのinput_mode fallback、opposite-phase stereo mixing、live recording/partials toggle、settings/hotword/dictionary/English rebuild、real sealer DB backup、real batch engine reuse、meeting mic/PC echo suppression/re-recognitionを確認。全項目がignoreであり、既定test runでは実行されない。
- Long recording testは16kHz stereoを9h30m相当（4GB超の保存データ）生成するIgnored scenario。record→stop→crash recovery→SaveAs→reopen→全音声recognition feed→SaveAs copy→WAV export後に先頭/4GB境界近傍/末尾のsamplesとframesを比較する。
- New chunk testsは空白範囲へのCreateChunk、ASR範囲clamp/前後context、manual text edited flag、500ms minimum、SplitAtのalignment/nearest time、speaker check、recut/clear、外側text preserve、cross-channel overlap/early-late char times、paragraph preservationを多数fixtureで検証する。
- Notice labels testはsyn ASTでproduction Rust/Tauri sourceにあるliteral Notice codeを抽出し、noticeLabels.tsのtitle網羅性と、serde serialized Notice IPC fixture（unknown code/empty body/HTML-like body/duplicate/order）を比較する。
- このpassで新規production P0/P1 audio/text/recovery contract欠陥は確定しなかった。

### 2回目: Resource・timing・environment dependency・cleanup

- LiveEngine testsは一件ごとにreal library/modelをspawnし、ASR_AUDIO等の外部fileを読む。ignoredを外してCIへ無条件投入すると、model assets/license/OS native library無しでは開始不能。現在のignore/environment guardは目的に整合する。
- short_range_uses_the_known_input_mode は最初に20秒のaudio readを要求し、その後にseconds * 16,000 * channelsでsamples sliceする。ASR_AUDIO_MULTIが20秒に満たない場合、明示的な長さassertではなくslice panicとなる。test input contractを明示的に検証する改善候補。
- live_asr.rs::record_live は実時間Paced sourceを録音し、recording_dirにprocess ID + SystemTime Debug表記の一時directoryを割り当てる。終了後にdirをremove_dir_allせず、再実行時も異なるtime suffixで作るためrecording journal/part file等の残留・temp audio data蓄積の可能性。**RES-P3-045** としてcleanup漏れを登録。
- record_liveのevent loopは100ms receive timeout時のみ60秒経過を検査する。Partial/Status等のeventが絶えず届く場合、絶対時間上限が適用されない。live ASRの他loopやlong_recording App::waitは1イベントごと60/300秒待つため同様に総時間上限を持たない。既存RES-P3-044のabsolute deadline timeout patternの関連ケースとして追記対象。
- history.rs::wait_for は10秒、live_asr.rsのreal integration event waitは60秒/90秒、long_recording.rs::waitは300秒のrecv_timeoutを使うが、いずれもnon-matching eventでtimeoutがresetされる。
- long_recording.rsは18GB前後のdisk spaceを要求し、Ignored指定・test docsにrelease runを明示。失敗時cleanupは関数末尾のみなので、panic時は大容量temp directoryが残る可能性がある。**RES-P3-046** としてfailure-safe cleanup candidateを登録。
- meeting_recording_writes_each_voice_once はASR_AUDIO_MEETINGを一旦Vec全量へ読み、その後MeetingMicがcloneして再度Vec所有する。会議録音全体をメモリ上に保持するテスト専用pathで、実MeetingSourceのstreaming memory特性を測るtestではない。Scopeの誤読防止として記録。
- settings_reach_the_real_engine はdata dirを最後に削除するが、temp_dir直下のlive-settings-PID.vdoc file自体はremoveしていない。再実行時同一PID pathを上書きする可能性はあるが、single test processの一時artifact残留としてP3整理候補に留め、別IDは発行しない。
- Notice scannerのAST walkはCoreEvent::Notice struct、notice(...) call、NoticeLevelを含むtuple、vec!内部を認識する。任意macro展開、動的コード文字列、runtime-generated notice codeは静的ASTだけでは拾えない。現在のproduction literal constructor usageに合わせたscannerと判断。動的codeはUI fallbackへ流れるため重大欠陥とはしない。
- このpassでproduction P1/P2なし。

### 3回目: Counterexample・cross-channel/range boundary・test false positive

- New chunk fixturesはrecognized char timesが範囲外にずれる実機値、speech startよりchar timeが早い値、隣channelの次発話の先頭重複、partial text normalization/paragraph移動を含み、re-cut後の前後text/range exactnessを検査。半端な範囲に長さ0のSegmentを残さないassertもある。
- short_range_uses_the_known_input_mode の20秒sliceはinput file duration前提を満たす環境なら安全だが、一般的な短いmulti-channel audioを渡した時のpanicはコード上成立する。テスト専用の環境契約欠落としてP3に留める。
- record_liveのtemp directoryはloop成功時にもcleanupが無い。recording journal/owner markerの保存先として使われるため、source text/PCMの一部がtempへ残る可能性がある。通常OS temp cleanupに任せるのではなくDrop guard/explicit removeが望ましい。RES-P3-045維持。
- long_recordingはtest全体にignoreが付き、4GB境界を含むlarge file scenarioの実行責任を手動/専用環境へ限定。check_audioはFileAudioのread_atで四地点を照合し、expected sampleをusizeへ変換しても64bit runnerのFRAMES以内。32bit環境では4GB近傍sample offsetをusizeへ変換できないため、実行可能なrunnerは64bitに限定する必要がある。コメント/ignored commandにplatform restrictionが明記されていない点を **RES-P3-047** として記録。
- Notice scanner testはtest-only itemの除外後もproduction-after-test itemを検出するtest fixtureを持つ。cfg(test) test moduleのcodeが本番Notice一覧へ混入しない。一方、ASTが把握できないdynamic codeは意図的に範囲外。
- history.rs/live_asr.rs/long_recording.rs per-event timeout resetはイベントが継続する場合にabsolute deadlineを超過し得る。RES-P3-044に関連テスト群を追記し、新規IDは重複発行しない。
- 3回目の反証で新規production P0/P1/P2なし。RES-P3-045/046/047を登録。

### 追加指摘

- **RES-P3-045**: crates/app-core/tests/live_asr.rs::record_live。real recording integration helperが作成するrecording_dirを成功後に削除しない。録音journal/part/temp audio dataがtempへ残り、繰り返し実行で蓄積し得る。Drop cleanup guardが必要。
- **RES-P3-046**: crates/app-core/tests/long_recording.rs::recording_over_4gb_survives_recovery_save_reopen_and_export。大容量temp directory削除がtest正常終了末尾だけにあり、panic/failure時に最大約18GBのデータを残し得る。RAII cleanupが望ましい。
- **RES-P3-047**: crates/app-core/tests/long_recording.rs。4GB境界sample checkでu64 offsetをusizeへ変換するため、32bit runnerではrepresentabilityが保証されない。64bit-only test gating/documentationが必要。
- **RES-P3-044**: absolute deadlineを持たないper-event wait helperの対象にhistory/live-ASR/long-recording testsを追加。non-matching eventsが継続する場合のtest hang risk。

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| Revision history | save parent/restore branch/autobackup/leftover recoveryを確認 | test run・backup FS crash |
| Real ASR | import/multichannel/input mode/phase/partials/settings/batch/meeting flowsを確認 | ASR library/model実機 |
| Long recording | 4GB+ recovery/save/reopen/recognition/export/read_at testを確認 | 18GB stress未実行・64bit runner |
| New chunk | range/recut/clear/speaker/paragraph/channel overlap casesを確認 | randomized/property test実行 |
| Notice UI contract | Rust/Tauri literal code scanner + TS labels + serde fixtureを確認 | runtime-generated Notice coverage |
| Test cleanup/timing | ignored/resource/environment/timeout pathsを確認 | RES-P3-044〜047のtest reliability cleanup |

**結論:** History/live ASR/long recording/new chunk/notice IPC testの5ファイルを3passで静的Deep Review。新規production P0/P1/P2なし。test robustness/cleanup候補RES-P3-045〜047を登録し、RES-P3-044の適用範囲を拡大。実ASR/4GB stress/tests未実行。コード修正・mainへのマージなし。全コードレビュー継続中。


## Stage 1 追加バッチ33: Playback・Project persistence・Recognition/Recording・Re-recognition integration tests（2027-01-02）

### 対象と取得範囲

以下5ファイルを全範囲取得し、test doubles、event ordering、filesystem fixture、range/time assertions、cleanup、timeoutを確認した。

- crates/app-core/tests/playback.rs（709行）
- crates/app-core/tests/project.rs（2039行）
- crates/app-core/tests/recognition.rs（801行）
- crates/app-core/tests/recording.rs（666行）
- crates/app-core/tests/rerecognition.rs（894行）

合計5,109行。関連するCore playback/recognition/recording/project, Actor player/ASR ordering, VDoc save/recovery, Source/Recorder, Rerecognition/TextStage/SpeakerCheck, ProjectLockと照合。テストは実行していない。

### 1回目: Behavior coverage・event/state contracts・audio/text invariants

- Playback testsは実時間ベースFakeSinkを用い、segment loop/caret追従、文字位置再生、stop中seek、rate/volume validation、再生中Segment削除、pause/resume/end、A-B loop、Segment loopへ復帰を検査。FakeSinkのplayed positionと実際に出したsample値を別に照合。
- Project testsは未保存/保存/保存中拒否、immutable snapshot境界後のASR Final、open/replace/external FileStamp conflict、shared volume切断後local copy保存、video AAC extraction、active recording recovery/save cleanup、autosave、read-only lock owner、edit journal replay/cursor、audio export/hash、change history、dirty state/undo、metadata normalization、typed storage failure、extreme SamplePos/offset/commands、rename/lock handoffを検査。
- Recognition testsはengine/audio prerequisites、Partial/Final commit/alignment/Chunk fallback、simultaneous channel time ordering、late earlier Final、Normalized Undo、partial per-channel, enrolled-name late arrival, relabel atomic undo, reviewed/reassigned exclusion, no-time Final rejection, cancel stale delivery, actor feeding/known speakers, wall-clock change independent audio sample position, meeting microphone distinct speakerを検査。
- Recording testsはearly device request subscription replay、no microphone rejection、48kHz stereo→16kHz stereo capture/persistence/ASR, recorded timeline rate, device loss/reopen auto resume, recognizer backlog and catch-up, channel selection/input level, pause/resume, meeting input split channels and re-recognition to preserve channel modeを確認。
- Re-recognition testsはchunk context selection/locks, cancellation/error no mutation, out-of-lock edits allowed, adjacency/range validation, boundary chunk splitting, outside text retention, empty/short result, input-mode propagation, actor-specific sample feeding, merge+recognition single undo, normalization/homophone, paragraph/speaker/note retention, repeated phrase and short result recoveryを検査。
- This pass did not identify a new production P0/P1 data integrity issue.

### 2回目: concurrency・test synchronization・resource/lifecycle

- Playback FakeSink consumes samples from a separate wall-clock thread and exposes played frames. The closure exits once Player and Setup-owned sink are dropped; no JoinHandle is retained, so thread termination is observed indirectly rather than joined. This is acceptable for test output but not a deterministic teardown assertion.
- Project tests cover multiprocess read-only lock representation and VDoc path handoff, external modification conflict, snapshot/event cursor co-commit and second-save checkpoint. Recovery source files are kept until target VDoc save and deleted afterward. wait_for uses per-event 10s timeout, not one total deadline.
- Recognition and re-recognition actor tests use recv_timeout(5s) per event. Recording's wait_for uses 30s per event; playback uses 5s. A stream of unrelated but continuous events resets each receive timeout and may extend total test time beyond the expected limit. This is the same wait pattern already registered as RES-P3-044 and should use a single absolute deadline across loops.
- Recording::progress_where repeatedly creates a new subscription and samples current status while waiting for persisted/captured frame thresholds. The outer patience is 30s, but a status_where receive can itself wait the full 30s; the total bound can exceed the outer deadline. The repeated subscribe/drop churn is bounded by the normal event path but can make a slow CI test less deterministic.
- **RES-P3-048**: recording.rs::Setup/temp_dir creates deterministic per-process recording directories. Some tests (records_persists_recognizes_and_stops, recognizer_backlog_is_reported_once_and_recording_continues, pause/level paths) leave the Setup directory in place. records_persists... explicitly verifies a .jrn file remains after shutdown, but does not remove the containing directory. This leaves captured PCM/journal test artifacts in the OS temp folder across repeated test runs/processes. Add RAII cleanup or test teardown after assertions.
- Project tests mostly remove their temp directories, but some early assert panic paths can leave test artifacts. No new production risk.
- Rerecognition fake recognizers are per-test and hold sink behind Mutex<Option<...>>; no cross-test global mutable state. test event stream wait uses the same per-message timeout pattern.
- Project extreme position test recreates Core and reopens VDoc for each (value, operation), intentionally isolates mutation from previous cases. It tests serialization of all emitted events. This is a useful command boundary check, not a property/fuzz test.
- No new production P1/P2 issue confirmed in this pass.

### 3回目: Counterexamples・stale state・cleanup/false-positive review

- Playback test timing uses FakeSink clock derived from Instant rather than accumulated sleeps. Some assertions still rely on 50–700ms scheduling windows and exact sample positions; the source emits a frame-identifiable repeating pattern so wrong seek/loop boundaries are distinguishable. Under heavy scheduler load a small number of time-window assertions may be flaky, but no deterministic false positive was established.
- Project snapshot tests explicitly verify document and applied journal cursor remain paired across in-flight save/next save. Read-only lock fixture verifies foreign lock bytes are not removed and SaveAs to same target is rejected; SaveAs to another path acquires a new lock. Extreme positions include u64::MAX and JS-safe boundary; operation results are serialized to prevent invalid event DTO escaping.
- Project rename test uses an existing target and invalid separator path, checks target bytes and old lock remain; successful rename keeps dirty state/audio/speaker and transfers lock. External-process TOCTOU race is already recorded in RES-P3-021; this fixture uses an in-process controlled target.
- Recognition fixtures set char_times separately from raw_text normalization and test channel ordering without depending on delivery order. Known speaker restriction only assigns allowed profile IDs for identified status; unknown cluster labels remain normal diarization entries.
- Recording fake Source read produces complete interleaved channel frames and explicit stop/failure states. Device loss test toggles a shared atomic to cause SourceRead::Failed, then back to restore. The same deterministic Source factory is used for reopen, so this validates Actor lifecycle but not real device/driver discovery behavior.
- Recording Setup temp folder cleanup gap is code-confirmed. Because one test deliberately leaves the .jrn fixture after dropping CoreHandle, the directory contains audio data and not merely empty metadata. RES-P3-048 maintained.
- Rerecognition tests validate outside text/chunks remain unchanged, empty result no-op, failed/cancelled job creates no undo entry, split/merge and speaker/heading preservation. The recognized_core helper starts from a 10s sample backing but creates four chunks only through 8s; this is intentional fixture layout and tests end-of-audio constraints separately.
- Wait timeout reset pattern spans the five target files and is consolidated under RES-P3-044. No additional P0/P1/P2 or test-only P2 found.
- 3回目の反証でも追加のproduction defectは確定しなかった。RES-P3-048を登録。

### 追加指摘

- **RES-P3-048**: crates/app-core/tests/recording.rs::Setup/temp_dir。test recording directory is not removed after multiple successful tests; .jrn contains captured PCM and remains under OS temp after test process. Add Drop-based cleanup or explicit teardown after assertions.
- **RES-P3-044**: recv_timeout reset per unrelated event applies to playback/project/recognition/recording/re-recognition test wait helpers. Use a single absolute deadline and remaining duration for complete waits.

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| Playback integration | seek/loop/segment deletion/rate/volume/pause/resumeを確認 | test run・slow scheduler flake evaluation |
| Project persistence | snapshot/save conflict/restore/recent/read-only/rename/history/audio exportを確認 | FS crash/multiprocess実機 |
| Recognition | channel concurrency/partial/final/normalization/known speaker/time semanticsを確認 | real engine end-to-end |
| Recording | capture/resample/persist/backlog/device loss/meeting/channel selectionを確認 | real hardware hotplug/device driver |
| Re-recognition | lock/context/result merge/undo/speaker/paragraph/note carryを確認 | randomized long transcript tests |
| Test reliability | event timeout/temp artifact/fake device cleanupを確認 | RES-P3-044/048 remediation |

**結論:** Playback/Project/Recognition/Recording/Re-recognition integration testの5ファイルを3passで静的Deep Review。新規production P0/P1/P2なし。test cleanup候補RES-P3-048を登録し、RES-P3-044の適用範囲を拡大。全テスト未実行。コード修正・mainへのマージなし。全コードレビュー継続中。


## Stage 1 追加バッチ34: Settings・Shutdown lifecycle・Speaker checks/speaker CRUD integration tests（2027-01-02）

### 対象と取得範囲

以下5ファイルを全範囲取得し、test fixture/actor lifecycle、engine generation routing、dictionary/settings serialization、speaker undo replay、timeout、temporary directory cleanupを確認した。

- crates/app-core/tests/settings.rs（1620行、18 tests）
- crates/app-core/tests/shutdown.rs（31行、1 test）
- crates/app-core/tests/shutdown_lifecycle.rs（485行、7 tests）
- crates/app-core/tests/speaker_check.rs（236行、5 tests）
- crates/app-core/tests/speakers.rs（278行、6 tests）

合計2,650行。Settings/EngineFactory/Actor engine replacement/voiceprint warnings, Core::shutdown/recording finalization, SpeakerCheck/TextStage/UndoHistory, domain speaker operations, settings_file/store and dictionary CSV import implementationsと照合。3passは静的レビュー、実行なし。

### 1回目: Behavior contracts・engine/settings/speaker state

- Settings testsはapplication defaults、invalid hotwords、dictionary CRUD/term aliases/categories、engine mode/language changes、live partial toggle without rebuild、settings persistence/export/import、failed model fallback to last_good、recognition中の設定変更をidleまで遅延、認識中に追加された語をhotwordsへ先行適用、old engine callbackの遅延Final/Failedを新sessionへ混入させないことを検証。
- Project ASR overridesはNormalize/Speakers/RecognitionMode/selected dictionariesをVDocに保存し、open時にeffective engine configへ復元。deleted local dictionaryのproject referenceはavailable=falseとして保持し、engine dictionary generationでは利用可能な辞書のみを使用。
- Settings interchangeはformat/version/旧versionの辞書対応、merge semantics、重複importの冪等性、不正JSON/format/future version/invalid hotword/settingsのno-mutation、display settingsの別管理を確認。editor nameやvoiceprint/key bindingをexportへ含めないprivacy boundaryもassert。
- Dictionary CSV testsはBOM/header/category/reading/alias、invalid rowによるatomic rejection、copy/move、category renameを検証。Term suggestionは修正候補として提示し、ユーザーがAddDictionaryTermを実行するまで辞書へ登録しない。
- SpeakerCheck testsはsplit sides/known speaker exemplars/voice classification/Same-Other-Keep/new speaker/Undo single-step、user-selected speaker precedence、yielded check restart、paragraph speaker lock、short side/disabled diarizationを検査。
- Speaker CRUD testsはCreate/Rename/Merge/Delete/Roleのprojection event replayとundo/redo、invalid/duplicate names/unknown IDs/stale revision rejection、full-width numeric autogenerated name normalizationを検査。
- Shutdown lifecycle testsはin-flight save completion drain、stop後即時shutdown、録音中Drop、double stop、Source panic、subscriber panic、Source::read wait中shutdown、PCM sample sequence equality、Final exactly-once、active marker/emergency cleanupを検査。
- このpassで新規production P0/P1のengine state/dictionary/speaker/recording corruptionは確定しなかった。

### 2回目: concurrency・generation/lifecycle・test resources

- FakeFactoryはengineごとのSinkを保持し、古いengineのFinal/Failedを新engineのStartRecognition中に繰り返し遅延送信する。現行engine結果だけがDocumentへ入ることを検証し、RES-P3-024のengine generation routing candidateに対するtest coverageを確認。
- Settings FakeRecognizer::finishはtest-controlled Receiverを最大10秒waitし、testからreleaseして設定変更のidle barrierを進める。認識中のNormalize/Dictionary changeを即時rebuildせず、job完了後に再生成する順序を検査。
- Memory limit testはavailable_memory_mb=500でEnglishModel/Diarizationをeffective configから外し、8000MBへ回復後の次のengine rebuildで戻す。認識中にfeatureを無効化する設計ではない。
- Shutdown lifecycle uses a child thread to drop CoreHandle and waits up to 20s before collecting remaining events. Source read timeout and CoreHandle shutdown budget are tested at integration level; tests compare all captured sample values and exact count to detect partial-block loss/duplication/order change.
- **RES-P3-049**: settings.rs::dir creates a process-specific temp directory and removes an existing directory only before a test starts. Of 18 tests, only the corrupt database test explicitly removes its directory after the test; most create app.db, dictionary JSON, settings JSON, VDoc/audio fixtures, and backup files and leave them under OS temp after normal completion. Repeated test runs use new process IDs, so the artifacts accumulate rather than being cleaned on the next run. Use RAII TempDir or teardown guard. P3 test-resource retention.
- settings.rs::wait_for/wait_settings use a fresh 10s recv_timeout for every nonmatching event. shutdown_lifecycle.rs::wait_for has the same 10s per-event reset. Continuous unrelated Status/Partial/Notice delivery can extend total wait beyond intended bound. Consolidate into RES-P3-044.
- speaker_check/speakers use in-memory AudioTrack and no temp file. speaker_check::check may finish non-Joined jobs and continue; all generated recognition jobs are explicitly completed or consumed. No cross-test shared mutable state.
- shutdown.rs is a focused idempotency test for explicit shutdown twice, command rejection after shutdown, and Drop after explicit shutdown.
- このpassで新規production P1/P2なし。

### 3回目: Counterexample・stale engine・speaker precedence・cleanup

- Settings fallback test explicitly makes English engine fail, waits for engineConfigFailed and SettingsApply::Failed, verifies last_good no-English fallback engine is created exactly once and failed config is not retried on unrelated snapshot. Restoring requested config to false makes desired/effective configuration Applied.
- TappedFactory stores old Sink even after replacement. It sends stale Final and Failed from engine 0 while engine 1 is active and asserts all document segments come from engine 1. This test directly covers stale generation filtering but is Unix-gated because it creates a WAV fixture with platform-specific path behavior.
- Project dictionary merge keeps common dictionary first, applies selected dictionaries in user-selected order, deduplicates common term against additional dictionary and leaves unavailable references in Project settings rather than erasing them. No semantic mismatch found in fixture/implementation.
- CSV import failure asserts invalid rows cause InvalidSetting and no mutation; successful repeated import replaces duplicate term instead of duplicating it. Settings export includes old format dictionaries read compatibility but new format keeps dictionary database separate.
- SpeakerCheck user decisions are revalidated after recognition: user-selected/locked entries are not overwritten by the recognition result, and an Other decision adds a SpeakerOp to the undo chain. Existing test uses deterministic fake label/time ranges and tests session IDs do not leak between recognition sessions.
- Shutdown Source panic fixture writes a partial interleaved frame before panic; produced counts scalar samples, JournalReader is compared bit-for-bit against source sequence. Panic subscriber is isolated while the normal subscriber receives one Final. Shutdown test helper collects queued events only after Drop completes.
- settings.rs::dir cleanup is not automatic and its only final remove_dir_all occurs in the malformed app.db preservation case. Other test cases with data directory/model dictionaries/exports persist after test end. RES-P3-049 maintained.
- All wait_for patterns that reset per unrelated event are already grouped under RES-P3-044; extend its file list with settings.rs and shutdown_lifecycle.rs.
- 3回目の反証で新規production P0/P1/P2なし。RES-P3-049を登録。

### 追加指摘

- **RES-P3-049**: crates/app-core/tests/settings.rs::dir。18 test cases share a helper that only removes the previous directory on next invocation; only one test performs final remove_dir_all. Most successful tests leave DB/settings/dictionary/VDoc/temp files in OS temp. Add RAII TempDir or guaranteed teardown.
- **RES-P3-044**: Extend absolute-deadline wait coverage to settings.rs::wait_for/wait_settings and shutdown_lifecycle.rs::wait_for. A continuous stream of nonmatching events resets recv_timeout indefinitely.

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| Settings/Engine config | settings persistence, live partials, rebuild/fallback, delayed old engine callbacks, hotwords, memory limitsを確認 | test実行/real ASR library model |
| Dictionaries | CRUD/import/export/CSV/categories/aliases/merge/copy/move/term suggestionを確認 | property/fuzz and DB fault test |
| Project ASR overrides | project mode/language/normalize/speakers/selected dictionaries save/reopenを確認 | concurrent project switch/engine rebuild stress |
| Shutdown lifecycle | explicit double shutdown, in-flight save, recording stop/drop, Source/subscriber panic/waitを確認 | test実行・OS device fault |
| Speaker checks | sample selection/voice verdict/user precedence/retry/undoを確認 | noisy/multilingual corpus |
| Speaker CRUD | create/rename/merge/delete/role/full-width numbering/projection replayを確認 | fuzz/name-control validation |
| Test reliability/resources | temp directories and wait deadlinesを確認 | RES-P3-044/049 cleanup |

**結論:** Settings/Shutdown/Speaker integration testの5ファイルを3passで静的Deep Review。新規production P0/P1/P2なし。test resource cleanup候補RES-P3-049を登録し、RES-P3-044の適用範囲を拡大。全テスト未実行。コード修正・mainへのマージなし。全コードレビュー継続中。


## Stage 1 追加バッチ35: Startup・TextRecognition/TextStage・Trim・Voiceprint/backup integration tests（2027-01-02）

### 対象と取得範囲

以下6ファイルを全範囲取得し、test fixture、actor gates、undo/result timing、audio ranges, filesystem cleanup、voiceprint backup fake cryptographyを確認した。

- crates/app-core/tests/startup.rs（69行、2 tests）
- crates/app-core/tests/text_recognition.rs（999行、27 tests）
- crates/app-core/tests/text_stage.rs（233行、4 tests）
- crates/app-core/tests/trim.rs（410行、5 tests）
- crates/app-core/tests/voiceprint.rs（550行、9 tests）
- crates/app-core/tests/voiceprint_backup.rs（579行、4 tests）

合計2,840行・51 tests。Core startup/recognition/text recognition/TextStage/trim/project save/recovery/voiceprint worker and backup implementation, domain structure/recognition, UndoHistory, ASR adapter voiceprint APIと照合した。3passは静的レビューのみで、テスト・native ASR・Windows実機は未実行。

### 1回目: Behavior coverage・state/result contracts・fixture correctness

- Startup testsはPrepareが完了するまでempty Core snapshotを購読者へ公開しないこと、準備中に届いたcommandをqueueしてPrepared Coreで処理すること、shutdown後のposted/stream subscriptionを拒否することを検査。
- Text recognition testsはsplit paragraph後のchunk単位background re-recognition、manual/reviewed text skip、stale result rejection、edited-then-undo/re-split supersession、selection-only multi-segment atomic commit、overlapping phrase/character timing, chunk boundary move/join/merge/extract、speaker/paragraph/channel handling, playback continuity、undo/redo chain、background/user recognition priorityを確認。
- TextStage testsはNormalized/Correction/Choosable homophonesのauto replace vs suggestion policy、reference textからの現在文字列上の提案位置再解決、suggestion group dismiss/apply、Undoと本文保護を検証。
- Trim testsはsave前は本文/audioを保持してUndo可能、save failure時はtrim未確定、成功時だけAudioTrack/Segment/metadata time/historyをtrim後へadopt、SaveAsなら旧project/audio backupを保護、same target saveなら旧audio cache/backupを削除、crash recoveryでtrim planを再開することを検査。
- Voiceprint testsはstore unavailable/access denied/busy/other model、enrollment range 3..120s、mono phase mixing、quality gate、profile rename/active/delete、one operation at a time、engine reloadをFakeStore/Recognizerで検査。
- Voiceprint backup testsはdevice sealed store generation、same-PC restore、other-PC key mismatch rejection、passphrase pack export/import、wrong passphrase、engine unavailableの拒否を確認。XOR+1byte key/8bit passphrase derivation is explicitly a test fake; it does not claim to test production cryptographic strength.
- このpassで新規production P0/P1/P2は確定しなかった。

### 2回目: Concurrency・worker lifecycle・memory/cleanup・integration boundaries

- Background text recognition Gate uses Condvar and cancellation generation so a cancelled session does not emit its blocked Final; actor tests check user-requested re-recognition cancels/yields background work first, then resumes split jobs. Multi-target tests apply only after every selected target finishes, preserving selection atomicity.
- TextStage tests correlate events using Unix times/Final key and exercise a late/unknown Normalized/Correction event; suggestion apply uses current base revision and normal CommitSegmentEdit validation.
- Trim integration tests wait for backup/cache state using poll with a 10s absolute condition deadline, but CoreEvent wait_for uses a fresh 10s recv_timeout per nonmatching event.
- Voiceprint operations use FakeStore mutex/gate to model external process Busy and serialize single worker operation. Test Setup owns a CoreHandle and audio fixture directory. Setup has a custom Drop that calls remove_dir_all before Rust drops its fields; CoreHandle is the first field and therefore remains alive during the Drop body. An imported audio file may still be open by Core/AudioTrack at that time. On Windows, open file handles can prevent directory removal; the error is ignored. This can leave test temp folders. **RES-P3-050** recorded as cleanup-order issue; shutdown/drop CoreHandle before removing the test directory or use a guard that runs cleanup after handle shutdown.
- Voiceprint backup Pc tests explicitly drop each CoreHandle before remove_dir_all(root), avoiding that ordering issue in those tests. Most roots are removed only on successful completion; panic paths may leave OS temp data, common test fixture behavior not raised separately.
- Voiceprint backup Fake FileStore/PackEngine writes and reads data through std::fs::write and intentionally makes passphrase authentication fail before store replacement for wrong-key test. It does not simulate partial native import or rollback write failure, so it does not refute production RES-P2-008.
- voiceprint.rs::wait_for and voiceprint_backup.rs::wait_for reset timeout for every nonmatching event. text_recognition actor wait loops use per-event 5s recv_timeout; trim.rs::wait_for uses 10s per event. Extend common RES-P3-044 to these helpers.
- Startup's 100ms absence check is a negative assertion while Prepare is blocked by an explicit channel gate; it is not a general timing benchmark. no new P3 from this.
- Test support buffers imported WAV fixture data or AudioTrack in memory only where stated; it does not benchmark production long-recording memory behavior.
- このpassで新規production P1/P2なし。

### 3回目: Counterexample・undo chain・partial restore gaps・cross-platform cleanup

- TextRecognition tests repeatedly re-recognize a range with shifted character times and assert edge characters/neighbor segments remain. Recut/extract/join/merge tests assert half-open timeline boundaries, sample ranges, chunk starts, no empty selected range, and one-step undo returning both document and chunk topology.
- Actor background split test waits for both a user re-recognition completion notice and FinalCommitted from the later background split. Gate cancellation increments a session counter while holding the same mutex used by finish's wait predicate, preventing a lost wakeup between check and sleep.
- Trim failure test constructs a VDoc error and confirms the pending trim remains; second save commits trim, updates recorded_at/recorded_end_at by cut duration, rebases audio to zero and resets history. recovery test reopens interrupted trim and checks exact keep range.
- Voiceprint fake store's Busy/OtherModel/AccessDenied cases assert profile list and engine reload counter remain unchanged on failure. This validates app-core mapping/notification but does not validate native DLL cross-process locking or partial file import.
- Voiceprint backup test intentionally uses deterministic XOR fake and file headers, so passing tests would only establish workflow data movement; this review does not interpret it as security/cryptographic certification. Existing RES-P2-008 (passphrase import failure lacks rollback, put_back errors ignored) remains open because test fake does not inject partial store mutation or rollback failure.
- Voiceprint Setup Drop ordering is reproducible from field declaration and custom Drop: cleanup is performed in Drop body before fields are destroyed. FileAudio imported via ImportAudio can retain an open source handle; failed remove_dir_all is ignored, particularly relevant on Windows. RES-P3-050 maintained.
- The text_recognition test that opens another project while a background job is blocked uses a fixed 200ms sleep to release the gate and only asserts CommandResult::Accepted before dropping the handle. It does not wait for ProjectChanged or verify final opened project path. The test proves command acceptance and actor shutdown, but is weaker than a fully synchronized project-switch completion assertion. **RES-P3-051** recorded as test coverage/synchronization gap. Use event predicate for ProjectChanged path and assert no background result is applied to the new project.
- Wait timeout reset pattern is consolidated under RES-P3-044 and extended to text recognition, trim, voiceprint and voiceprint backup helpers.
- 3回目の反証で新規production P0/P1/P2なし。RES-P3-050/051を登録。

### 追加指摘

- **RES-P3-050**: crates/app-core/tests/voiceprint.rs::Setup::drop。Custom Drop removes the test directory before the Setup fields are dropped; CoreHandle is still alive and AudioTrack may still hold a source file handle. remove_dir_all errors are ignored, so Windows can retain the test directory/artifacts. Shutdown CoreHandle before cleanup or move cleanup to a post-shutdown guard.
- **RES-P3-051**: crates/app-core/tests/text_recognition.rs::裏の再認識が残っていて別の文書を開ける。A fixed 200ms sleep releases a gated recognizer and the test does not wait for/assert the final ProjectChanged path; acceptance is asserted but project switch completion/result isolation is not. Synchronize on the final project event and verify new document state.
- **RES-P3-044**: Extend absolute-deadline wait pattern to text_recognition.rs, trim.rs, voiceprint.rs and voiceprint_backup.rs wait helpers.

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| Startup preparation | prepare gate/queued command/initial snapshot/subscription shutdownを確認 | test run・startup stress |
| Text re-recognition | background queue/selection/chunk topology/undo/stale job/meeting sideを確認 | long text/property tests |
| TextStage | normalized/correction/homophone suggestion/apply/dismiss/undoを確認 | malformed correction fuzz (RES-P3-031) |
| Trim | save-before-adopt/failed save/metadata/audio/history/backup/cache/recoveryを確認 | disk-full/Windows filesystem test |
| Voiceprint app integration | enroll range/quality/phase mix/CRUD/busy/engine reloadを確認 | real native store contention/quality corpus |
| Voiceprint backups | device/passphrase workflow/other key/wrong passphrase/engine readinessを確認 | partial import & rollback fault injection (RES-P2-008) |
| Test reliability | waits/Drop ordering/fixed sleep/project-switch assertionを確認 | RES-P3-044/050/051 |

**結論:** Startup/TextRecognition/TextStage/Trim/Voiceprint/Voiceprint backup integration testの6ファイル、合計51 testsを3passで静的Deep Review。新規production P0/P1/P2なし。test robustness候補RES-P3-050/051を登録し、RES-P3-044の適用範囲を拡大。テスト/native実機検証なし。コード修正・mainへのマージなし。全コードレビュー継続中。


## Stage 1 追加バッチ36: ASR Adapter native integration・Voiceprint native integration・Audio device integration tests（2027-01-02）

### 対象と取得範囲

以下3ファイルを全範囲取得し、実native-library contract、ignored/environment gating、process/file lock、device lifecycle、temporary fixture cleanupを確認した。

- crates/asr-adapter/tests/live.rs（225行、5 ignored tests）
- crates/asr-adapter/tests/voiceprint.rs（309行、5 ignored tests）
- crates/audio/tests/device.rs（159行、3 ignored tests）

合計693行。LiveEngine/Engine/VoiceprintStore native FFI, MeetingSource, MicSource, Recorder, DeviceOutput, Player, journal readerと照合した。実ASR library/model/deviceは使用していない。テスト実行なし。

### 1回目: Native behavior・session/voiceprint/device contracts

- Live ASR native tests cover pre-ready feed queue drain, ordered Final delivery/sequence, cancel stops active stream delivery, subsequent session resumes, engine-thread controls for hotwords/edit_final/stats, new_session_at timeline offset, and meeting microphone exclusion from speaker embedding work.
- Test fixture requires explicit ASR_LIB, ASR_ROOT, ASR_AUDIO and decodes the audio with the loaded library. All tests are ignored by default. This is consistent with native model/runtime dependency.
- Voiceprint native tests cover enroll/rename/active/delete, file-backed visibility from another handle, concurrent writer merge semantics, cross-process lock BUSY behavior on Linux, engine reload of enrolled profiles, encrypted/passphrase migration to a different user key, and wrong passphrase no-mutation.
- Voiceprint tests require ASR_LIB/ASR_ROOT/ASR_AUDIO and a single test thread in the documented command because they share model/audio and use native persistent user store semantics. Ignored by default.
- Audio device tests are feature=device and ignored by default. They cover default microphone capture and persisted/captured frame counts, default output playback with volume change and position reports, and simultaneous meeting mic/PC input stereo length/samples dump. MIC_DEVICE/MEETING_ID/MEETING_SECONDS/MEETING_DUMP are external integration controls.
- このpassで新規production P0/P1 native FFI/device defectは確定しなかった。

### 2回目: Resource/lifecycle・interprocess lock・test reliability

- LiveEngine tests explicitly call shutdown(false) after sessions. Callback log is Arc<Mutex<Vec<Delivery>>> and captures owned deliveries. Feed-before-ready verifies queued_samples returns zero and pushed_samples equals input length after finish.
- Voiceprint concurrent writer test opens independent handles on one store, then starts three threads with cloned Library/options. It asserts all IDs survive the file lock/merge process. This is a genuine multi-handle/thread test, although it does not kill a writer mid-write.
- **RES-P3-052**: asr-adapter/tests/voiceprint.rs::a_store_locked_by_another_program_reports_busy uses a fixed 300ms sleep after spawning flock <path> sleep 15, then assumes the child has acquired the lock before attempting rename. No handshake confirms flock ownership. Under slow process scheduling, rename may run before lock acquisition and return success, making the ignored native integration test flaky. Wait for a ready signal emitted after lock acquisition, or query lock ownership with bounded polling.
- Voiceprint Fixture creates a process-specific temp directory; tests explicitly remove it only on the normal success path. Tests that return early when seal/diarization support is unavailable leave the directory behind. **RES-P3-054** recorded as ignored-test cleanup gap.
- **RES-P3-053**: audio/tests/device.rs::records_two_seconds_from_the_default_microphone creates mic-test-PID.jrn and removes a previous file at test start but does not remove the journal after stop/assertions. Successful device test leaves two seconds of captured PCM in OS temp. Add RAII cleanup after JournalReader/recover assertions.
- Audio device playback test waits for two seconds then stops, and only checks that at least one position report was received. This is an audible manual test, not a deterministic loopback sample-accuracy test. Correctly scoped as a human-in-the-loop smoke test.
- Meeting capture loops until elapsed duration while calling source.read with 20ms wait, then stops and drains until non-Ok. It reports PCM duration and optionally writes MEETING_DUMP by explicit user choice. This is intended for manual device validation, not a hermetic CI test.
- このpassでproduction P1/P2なし。

### 3回目: Counterexample・external process timing・cleanup/false-positive review

- Live cancellation test snapshots log length after cancel returns, then feeds a cancelled-session tail before opening a new session. It verifies no later event from the stale stream. It does not demand cancellation revoke events already delivered before the cancellation response; that matches the documented boundary.
- Session offset test records speech_t0 sequence from a first 10s session, performs late feed/cancel, starts a new_session_at(10s), and compares relative Final speech start positions within 100ms. This is a real time-sensitive comparison, but ignored and intended for model-specific integration.
- Voiceprint Busy test uses the external flock utility only on Linux and returns early if unavailable. The fixed 300ms startup delay is the sole lock acquisition synchronization; RES-P3-052 maintained.
- The voiceprint fixture's early returns for missing seal/diarization support happen after directory creation. The explicit remove_dir_all lies at the end of each test, so those returns leak directories. Since all tests are ignored, this mainly affects manual repeated native runs but still merits test hygiene.
- Audio device capture journal has a PID-derived filename and is truncated at start, preventing cross-run stale data from being mistaken as current capture; no final unlink means it remains on normal success. RES-P3-053 maintained.
- Native encrypted format tests inspect headers/absence of plaintext and key separation, while production cryptographic strength belongs to native implementation certification. The test suite correctly does not pretend its own pseudocode implements encryption.
- 3回目の反証で新規production P0/P1/P2なし。RES-P3-052/053/054を登録。

### 追加指摘

- **RES-P3-052**: crates/asr-adapter/tests/voiceprint.rs::a_store_locked_by_another_program_reports_busy. Fixed 300ms sleep after spawning flock is not proof that the external process acquired the lock; use a synchronization handshake or bounded acquisition polling.
- **RES-P3-053**: crates/audio/tests/device.rs::records_two_seconds_from_the_default_microphone. Successful capture test leaves the PID-named .jrn file in OS temp; add RAII cleanup.
- **RES-P3-054**: crates/asr-adapter/tests/voiceprint.rs::Fixture. Test temp directories are removed only on normal success, while early feature-unavailable returns bypass cleanup. Use Drop/TempDir guard.

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| Live native ASR | queue-before-ready/order/cancel/new session/controls/meeting embeddingを確認 | ASR_LIB/model integration run |
| Native voiceprints | CRUD/concurrent handles/BUSY/file lock/engine reload/passphrase migrationを確認 | real cross-process fault injection/cleanup |
| Audio device | microphone persistence/output playback/meeting stereo captureを確認 | real device run across Windows/Linux/macOS |
| Environment gating | ASR env vars/device feature/ignore conditionsを確認 | dedicated hardware runner |
| Test reliability | fixed lock sleep/temp journal/temp fixture cleanupを確認 | RES-P3-052〜054の修正候補 |

**結論:** ASR Adapter native integration・Voiceprint native integration・Audio device integration testの3ファイルを3passで静的Deep Review。新規production P0/P1/P2なし。test reliability候補RES-P3-052〜054を登録。ネイティブモデル/デバイス/テスト未実行。コード修正・mainへのマージなし。全コードレビュー継続中。


## Stage 1 追加バッチ37: Batch publish/recovery・Contract wire・Domain/Editing/Event/Store/VDoc tests（2027-01-02）

### 対象と取得範囲

以下13ファイルを全範囲取得し、test fixtures、state contracts、randomized differential assertions、crash/fault cases、DB/file cleanup、ignored benchmark scopeを確認した。

- crates/batch/tests/publish_recover.rs（596行、15 tests）
- crates/contract/tests/contract.rs（174行、5 tests）
- crates/contract/tests/wire_integers.rs（93行、3 tests）
- crates/domain/tests/document.rs（434行、17 tests、うち2 ignored measurements）
- crates/domain/tests/recognition.rs（110行、3 tests）
- crates/domain/tests/structure.rs（953行、38 tests）
- crates/domain/tests/text.rs（69行、5 tests）
- crates/domain/tests/values.rs（128行、9 tests）
- crates/editing/tests/text_edit.rs（410行、19 tests）
- crates/editing/tests/undo_session.rs（284行、14 tests）
- crates/events/tests/threading.rs（100行、4 tests）
- crates/store/tests/store.rs（329行、8 tests）
- crates/vdoc/tests/vdoc.rs（1,787行、37 tests、うち1 ignored 4GB+ test）

合計5,467行・177 tests（うちignored 3件）。Batch publish/recover/staging/identity/DB, Contract serde/export-ts, Domain structure/recognition/values, Editing DocumentChange/UndoHistory/EditSession, EventPump/GenerationTracker, Store SQLite transactions/backup, VDoc save/open/backup/history/recovery/limits/FLAC/AAC/audio exportと照合。3passは静的レビューのみで、tests/benchmarksは実行していない。

### 1回目: State contracts・serialization/range invariants・data integrity

- Batch tests cover output collision/no overwrite, invalid VDoc staging rejection, four publish fault points (AfterRecord/AfterLink/AfterSync/AfterUnstage), sync Unconfirmed, staging inode replacement (same bytes/different bytes), unavailable output directory, resume publish without re-running recognition, preserve third-party output, Running crash recovery, Completed missing output -> Failed, input file identity changes, job ordering/FIFO and old 0.2.0 DB schema compatibility.
- Contract tests assert tagged enum/camelCase wire shape, command result/reject/Progress, recovery lifecycle closed enum values, StreamEvent shape and generated TypeScript exact file/content match. wire_integers tests assert MAX_SAFE_INTEGER (2^53-1) round-trip and reject >safe, float/negative inbound values and optional u64 null/Some handling.
- Domain Document tests validate unique IDs, overlapping chunks, Segment/Chunk relation, half-open intersection, simultaneous overlapping speech, representative speaker, lineage IDs and chunk summaries. Recognition tests validate neighboring context window expansion and audio-edge null slots. Values tests cover Id16, nonzero sample rate, half-open ranges, elapsed/sample conversion and extreme duration.
- Structure tests cover split/merge/extract/join chunk, split time estimation, time alignment with nonmonotonic/repeated positions, boundary movement, chunk edge movement, speaker spans, paragraph marks, text/speaker/note preservation, lineage and mark propagation.
- Editing tests cover grapheme-safe insertion/deletion/replacement across segments, speaker spans/alignment preservation, paragraph marks and 500 deterministic randomized batched replacements compared with one-by-one execution. Undo tests cover stale revision conflict, redo branch discard, uncommitted session scope/cancel/commit, ASR Final arrival during edit, session scope differential, amend_segment and Undo chain.
- Event tests verify JobGenerationTracker invalidation and multi-producer EventPump delivery through one handler thread, per-producer ordering, no dropped queued events after close/drop, handler panic isolation.
- Store tests cover WAL-backed settings persistence, dictionary CRUD/input validation, engine dictionary priority/merge, malformed DB preservation, all-or-nothing imports, copy/verify of live DB and merge_terms behavior.
- VDoc tests cover full document/audio original roundtrip, old file handles across atomic replacement, FLAC/WAV audio save/readback/trim bounds, expected-stamp conflict detection (including same-size/mtime byte edits and same-mtime replacement inode), ZIP path traversal/duplicate/stray entry rejection, size/depth/entry count limits, malformed references/schema/hash, version compatibility, unknown field/entry preservation, revision DAG/blob reuse/pruning/branch restore, backup generation/shared audio/repair/rollback/compaction, interrupted temp recovery, ASR settings/applied cursor/change log, cancellation during open and extreme JSON numeric values.
- このpassで新規production P0/P1のstate/data integrity defectは確定しなかった。

### 2回目: Concurrency・performance/resource・crash consistency・test hygiene

- Batch publish/recover fixtures explicitly remove each test root on normal completion. Fault tests preserve file identity/owner stamp so recovery does not remove replacement files; Unconfirmed jobs remain non-runnable until explicit queue_publish/resume.
- Domain Document includes deterministic 200-round chunk-summary differential test against prior per-chunk lookup; two ignored benchmarks measure summary scan at 10k/100k/500k segments and 64 retained document revisions at 10k/100k/500k. Benchmarks report array memory estimate via size_of_val rather than allocator/total heap RSS; this is an estimate, not complete peak memory.
- Editing's 500 seeded random batch replacements validate accepted/rejected equivalence. Undo scope tests recompute DocumentChange and compare the incremental scope after every edit, refusal, no-op and commit.
- EventPump test producers are scoped/joined before close, then pump.close drains queued events; handler panic is caught and error callback counted once. It verifies per-producer order, not a total order across concurrent producers, which is the correct contract because concurrent enqueue operations have no externally serialized global order.
- Store DB backup test takes a consistent SQLite snapshot while Store remains open, mutates original afterward and confirms backup still contains prior generation; backup_file refuses existing destination. Tests that create filesystem directories generally remove them at end.
- VDoc save tests explicitly exercise atomic replace while an old file handle remains open; conflict tests ensure expected FileStamp captures identity/hash, not just length/mtime. Backup tests cover shared audio retention, corrupt shared blob repair from source, old backup compatibility compaction and preserve target/original.
- **RES-P3-055**: crates/vdoc/tests/vdoc.rs test helper dir(name) removes only a same-name directory on the next run with the same process-specific path, and tampered(name, ...) creates a directory/VDoc/audio fixture but returns without deleting it. Multiple tests destructure saved(...) as (_dir, target), so their roots are not removed; many tampered cases also leave original wav, source VDoc and tampered VDoc. These artifacts remain in OS temp after successful tests and across later processes because PID changes. A number of other vdoc tests explicitly delete roots, confirming the omission is selective. Use TempDir/RAII cleanup or cleanup in tampered caller teardown.
- **RES-P3-046 scope extension**: vdoc/tests/vdoc.rs::音声が4gbを超えても保存履歴を引き継いで続けて保存できる allocates a sparse file larger than 4GiB and removes its directory only at the successful end. A panic/failure before the last line can leave the large sparse VDoc/WAV test fixture under OS temp. Add a cleanup guard; no new ID because this duplicates the large-test failure cleanup category already recorded for app-core long_recording.rs.
- VDoc 4GB+ test is ignored and demands about 13GB free space; its performance/large-file assertion was not executed. Other two Domain ignored measurements were not executed.
- Contract generated-TypeScript test removes its fresh export directory before content assertions; a mismatch therefore doesn't leak the generation folder.
- No new production P1/P2 resource or concurrency issue was confirmed in this pass.

### 3回目: Counterexamples・malformed file/DB・partial failure・false-positive review

- Batch tests compare original output bytes before/after third-party target races, output SHA/size in Job DB, staging identity and Completed re-recovery idempotency. A same-content replacement with different identity is treated cautiously; a job that has already hard-linked/committed the original expected staging is not reprocessed. No test-code contradiction found.
- Contract wire integer tests cover the upper bound both directions and reject fractional and negative JSON numbers. TypeScript freshness test compares sorted filenames and CRLF-normalized full file contents, not just type count.
- Document randomized chunk summary test uses a deterministic xorshift-like local PRNG and generates non-overlapping chunk timelines with random overlap/edge-touching segments, then compares every summary with prior methods. It validates equivalence but is not a statistical benchmark.
- Structure split/extract tests explicitly feed nonmonotonic/equal character alignment times, confirm chunk/segment boundaries remain valid and every resulting alignment start is inside its chunk. UndoSession tests confirm edits outside the recorded DocumentChange range survive undo and invalidated same-segment replacement yields StaleRevision without dropping history.
- Store import test intentionally verifies invalid term makes setting and all dictionary contents unchanged. Corrupt DB open does not recreate or overwrite the damaged file. This reinforces existing RES-P3-014 (malformed aliases JSON is silently defaulted when read through terms), which remains a production read-path issue not covered by the integration fixture.
- VDoc adversarial tests rewrite manifest size/hash to test semantic cross-reference validation, not merely checksum mismatch. Speaker spans include zero/max/overflow arithmetic, unsafe ZIP entry names and unknown major versions; open must leave original file bytes unchanged. open_with_limits tests max entry count/depth boundary and decompression bomb prevention.
- VDoc history tests validate parent references/current revision/blob hashes, old 1.0 history-less files, 10 revision retention, restoring a pruned branch base, and shared content blobs. Backup restore validates SHA/manifest and preserves previous target as a sibling named 復元前; corrupted backup is not restored.
- tampered() and saved() test artifacts are local fixture files, not destructive production cleanup targets. Cleanup leak is limited to OS temp storage and remains P3.
- 3回目の反証で新規production P0/P1/P2なし。RES-P3-055を登録し、RES-P3-046にVDoc 4GB+ ignored testを追加。

### 追加指摘

- **RES-P3-055**: crates/vdoc/tests/vdoc.rs::dir/saved/tampered. Many successful tests and tampered fixtures leave process-named temp roots, WAV originals, source VDoc and tampered VDoc after completion. PID changes between runs, so next run won't clean old roots. RAII TempDir or guaranteed cleanup is needed.
- **RES-P3-046**: Add VDoc 4GB+ ignored history test to the existing large-fixture cleanup issue; failure before final remove_dir_all can leave a >4GiB sparse fixture.

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| Batch publish/recovery | fault point/replacement identity/Unconfirmed/resume/output collision/legacy DBを確認 | fault tests実行・OS filesystem matrix |
| Contract wire | tagged commands/events/JS safe u64/generated TS freshnessを確認 | TS generated artifact CI run |
| Domain | document/recognition/structure/text/value boundaries・random differentialを確認 | ignored performance measurements実行 |
| Editing | grapheme edit/batch random equivalence/undo/scope/stale revisionsを確認 | tests実行・large text benchmark |
| EventPump | single handler thread/order/drain/panic isolationを確認 | stress test実行・close/post concurrent boundary |
| Store | SQLite CRUD/import/backup/corrupt preservationを確認 | malformed alias JSON regression fixture |
| VDoc | ZIP schema/limits/roundtrip/history/backup/audio/restore/recovery/cancelを確認 | 4GB+ sparse stress・tests未実行 |
| Test hygiene | temp root cleanup across batch/store/vdoc fixturesを確認 | RES-P3-055 and RES-P3-046 guard |

**結論:** Batch/Contract/Domain/Editing/Events/Store/VDocの13 test files、計177 tests・5,467行を3passで静的Deep Review。新規production P0/P1/P2なし。test cleanup候補RES-P3-055を登録し、RES-P3-046にVDoc 4GB+ testを追記。テスト/benchmark/CIは実行していない。コード修正・mainへのマージなし。Rust crate testsのこの範囲は静的レビュー完了、Tauri/frontend/build/package/docs領域のレビューは継続中。


## Stage 1 追加バッチ38: Tauri startup/about/alarm/log/export/window/launch support（2027-01-02）

### 対象と取得範囲

以下14ファイルを全範囲取得して静的確認した。

- apps/desktop/src-tauri/build.rs
- apps/desktop/src-tauri/src/about.rs（196行）
- apps/desktop/src-tauri/src/alarm.rs（91行）
- apps/desktop/src-tauri/src/applog.rs（241行）
- apps/desktop/src-tauri/src/export_file.rs（357行）
- apps/desktop/src-tauri/src/hung_page.rs（282行）
- apps/desktop/src-tauri/src/launch_files.rs（137行）
- apps/desktop/src-tauri/src/linux_render.rs（56行）
- apps/desktop/src-tauri/src/main.rs
- apps/desktop/src-tauri/src/startup.rs（117行）
- apps/desktop/src-tauri/src/window_ui.rs（528行）
- apps/desktop/src-tauri/capabilities/default.json
- apps/desktop/src-tauri/tauri.conf.json
- apps/desktop/src-tauri/tauri.asr.conf.json

関連するapp-core shutdown/recording state, ExportGrants invocation and frontend file dialog, About UI/notice handling, LaunchFiles, CloseGuard, CoreState and command registration (別バッチlib.rs)と照合。実機OS/WebView/通知/ファイルダイアログは未使用。testsは静的確認のみ。

### 1回目: IPC/path trust・permissions・window and startup behavior

- AboutState stores app/asr notice roots; read only enumerates direct regular files, returns group/file-name IDs, rejects path traversal/unknown IDs, and caps file size at 4MiB. ASR license roots are switched only after engine load result.
- Alarm keeps a monotonically changing generation in AtomicU64; set/cancel replaces previous reservation. Worker checks generation at 500ms interval and emits only to main window. Documents directory falls back from OS documents dir to home.
- AppLog deliberately excludes raw panic String payload, strips user-supplied text in Japanese brackets/double quotes/backticks, records only warning/error notices and reject code/message, and rotates one 1MiB log generation.
- ExportGrants only accepts absolute file paths, binds each one-use grant to a canonical parent, removes grant on take, rejects symlink/directory target and rechecks canonical parent before atomic rename. Temp file uses create_new and sync_all; failures delete only that temp. Export IPC can only consume previously granted dialog paths (test path writer is cfg(test)).
- LaunchFiles only takes .vdoc args (case-insensitive extension), resolves relative paths against provided cwd, deduplicates by exact string and caps queue to latest 16. Second-instance forward emits open-files to main.
- Linux render workaround only re-execs with WEBKIT_SKIA_ENABLE_CPU_RENDERING when NVIDIA driver path exists and user has not set the variable; exec failure leaves app running. Linux web process termination is isolated to hung page recovery.
- Startup splash/page handshake has 20s reveal timeout, 5s wait-for-page timeout, once-only reveal flag and engine-ready timestamp.
- Window capabilities include only main/recorder and core:default. CSP restricts default source self, images to self/data, and connect to IPC endpoints; no arbitrary remote hosts. Tauri bundle uses local resources/licenses and separate ASR resource merge config.
- Window close guard is active only while page is loaded and actively handling close requests; hung page fallback waits 5s for acknowledgement, asks via OS dialog, stops recording through Core on accept and recreates window after destroy timeout. Recorder mini-window is pinned while recording and destroyed with main window. Taskbar status clamps percentages and uses fixed recording indication.
- このpassで新規P0/P1 IPC path/permission/window close data-loss issueは確定しなかった。

### 2回目: concurrency/lifecycle・resource bounds・filesystem race

- HungPage close watcher is single-flight (watching), sequence counts close requests and acknowledgement catches up to latest ask. Ping watcher only starts after page_alive and enables OS decorations after 3 missed pings; response hides them again. Reopen sets state before destroying main webview, waits up to 5s, resets close guard/frame state and reopens main.
- RecorderWindow open/keep commands serialize through a mutex. opened_by_recording distinguishes manually opened from auto-opened windows; close is prevented while pinned, main destroy closes recorder. Physical monitor work-area calculation uses i64 intermediates and clamps negative/outside coordinates.
- ExportGrants removes permission before write, uses canonical parent rather than untrusted original symlink path, and uses unique same-directory temporary file. Final parent canonicalization is checked again before rename. A symlink inserted at target path is replaced as a link rather than followed; target symlink existing before write is rejected.
- **RES-P3-056**: alarm.rs::set_alarm adds an unchecked u64 millisecond duration directly to UNIX_EPOCH with +. Extreme IPC value (e.g. u64::MAX or a JavaScript Date-range timestamp) can exceed platform SystemTime representability and panic before worker creation, especially on Windows where FILETIME range is narrower than Unix timespec. Use checked_add and reject values beyond supported date/future window. No repro run.
- **RES-P3-016 scope extension**: about.rs::read checks metadata.len() <= 4MiB and then calls std::fs::read without bounding the actual read. A replaced/growing license file between check and read can bypass the cap and allocate unbounded memory. Use File::take(MAX_NOTICE_BYTES+1) and reject over-limit content. Same TOCTOU pattern as settings_file.rs::read_versioned.
- **RES-P3-034 scope extension**: export_file.rs::write_atomically_in_parent syncs temp contents, then renames but does not sync canonical parent directory. Exported entry durability after sudden power loss depends on filesystem; add parent directory sync where supported or document best-effort export durability.
- launch_files::vdoc_paths resolves relative paths lexically against cwd but does not canonicalize. It is a file-open request queue, not a write authority; downstream project open validates project identity and file stamp. No new issue.
- applog log rotation checks size before writing a line, so file can exceed 1MiB by one line; next event rotates. This is bounded by a line, not an unbounded growth issue. The panic hook defaults unknown/non-static payload to a fixed placeholder and does not format arbitrary panic String.
- watch_frame thread is process-lifetime and polls every 4s, one thread per App. Close watcher is spawned only for one outstanding close sequence. These are fixed bounded worker counts.
- about license read size TOCTOU and export parent sync are retained under existing related IDs; no extra IDs.
- このpassで新規production P1/P2なし。

### 3回目: stale close/reopen・symlink/counterexample・failure path

- Repeated close requests increment asked while sharing a single watcher. An acknowledgement snapshots the latest asked value, so acknowledgement after a second request can also satisfy both queued close notices; page UI coalesces them into one dialog. If an additional request lands while a modal OS dialog is open and user cancels, the current watcher ends and clears watching; the later request is not independently prompted until another close action. This is a rare UX retry edge, not a recording/data-loss boundary, so no new finding.
- Hung page accept path sends StopRecording through Core and logs rejection but continues to reopen UI. Core remains alive with recording/journal state, so recreating the renderer does not discard the project/audio. If replace_window fails, app exits with code 1 through normal shutdown.
- Export target symlink race is safe against following target link because rename(temp,target) replaces the directory entry rather than writing through the symlink. Parent is canonicalized at grant/take/start/final-check; there remains an adversarial concurrent rename of canonical directory between final check and rename, but this requires local write access to same parent and final operation still targets resolved path. No confirmed outside-target write in reviewed code path.
- AboutState::list uses DirEntry::file_type (does not follow symlink) to enumerate direct regular files, but a path can be swapped after listing before read; files are from bundled license/resource folders. The material risk is the size TOCTOU already grouped under RES-P3-016, not path traversal.
- set_alarm does not clamp at/validate date before SystemTime addition; the Tauri invoke boundary is the input source, no checked arithmetic exists. RES-P3-056 maintained.
- linux_render::prepare uses CommandExt::exec, replacing process only if the environment variable is absent and NVIDIA driver path exists. Once replaced, the environment variable prevents loop. If exec fails, it logs and continues; test covers user-specified value not overwritten.
- CloseGuard is reset before replacement main window is opened, so startup renderer is temporarily not guarded until JS has subscribed. This is deliberate to avoid trapping the user behind a nonresponsive startup page; hung page monitoring remains active.
- RecorderWindow turn lock is held through Tauri window builder/show/close calls but command async path does not await inside the critical section; no .await while holding std MutexGuard.
- Window notifications accept title/body from frontend and display them through OS plugin; no shell execution/file operation. App code uses localized notices; arbitrary backend text is possible but the command is an internal first-party IPC surface.
- 3回目の反証で新規P0/P1/P2なし。RES-P3-056を登録し、RES-P3-016/034の対象へTauri about/export pathを追加。

### 追加指摘

- **RES-P3-056**: apps/desktop/src-tauri/src/alarm.rs::set_alarm。UNIX_EPOCH + Duration::from_millis(at) is unchecked for u64 IPC input. Extreme/out-of-platform-range values may panic. Validate range and use checked_add before spawning worker.
- **RES-P3-016**: Add apps/desktop/src-tauri/src/about.rs::read to the existing size-check/read TOCTOU item. Metadata is capped at 4MiB but std::fs::read itself is not length-bounded.
- **RES-P3-034**: Add apps/desktop/src-tauri/src/export_file.rs::write_atomically_in_parent to parent-directory sync durability candidate after temp sync + rename.

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| About/licenses | direct-file enumeration/ID lookup/4MiB check/UTF-8 replacementを確認 | actual read bound (RES-P3-016) |
| Alarm | generation supersession/500ms poll/cancel eventを確認 | SystemTime range validation (RES-P3-056) |
| App log | user text masking/panic privacy/rotation/time formatを確認 | Windows file rotation and concurrent stress |
| Export grant | one-use path grant/canonical parent/target symlink/temp sync/renameを確認 | parent fsync and adversarial FS race (RES-P3-034) |
| Launch files | .vdoc extension/cwd/dedupe/queue cap/single-instance forwardingを確認 | Windows/macOS file association run |
| Hung page/startup | ping/ack/deadline/OS dialog/StopRecording/reopen/splash fallbackを確認 | actual WebView hang recovery on three OS |
| Window UI | close guard/mini recorder pinning/taskbar/monitor work area/notifyを確認 | multi-monitor and OS event real device |
| Security/config | two-window capability/CSP/local resource bundling/Linux render overrideを確認 | built artifact CSP/permissions verification |

**結論:** Tauri peripheral runtime/window/filesystem supportの14ファイルを3passで静的Deep Review。新規P0/P1/P2なし。RES-P3-056を登録し、RES-P3-016/034の適用範囲をTauri about/exportへ拡大。テスト/実機検証なし。コード修正・mainへのマージなし。Tauri lib.rs/IPC registrationとfrontendは次段階でレビュー継続。


## Stage 1 追加バッチ39: Tauri lib.rs・IPC command registry・Core/ASR startup and shutdown bridge（2027-01-02）

### 対象と取得範囲

以下を全範囲取得し、command registration、frontend Backend contract、startup/teardown、Core/Engine/Audio ownership、path/file access境界を照合した。

- apps/desktop/src-tauri/src/lib.rs（1130行）
- apps/desktop/src/backend/Backend.ts（177行）
- apps/desktop/src/backend/tauriBackend.ts（250行）
- apps/desktop/src/app/AppShell.tsx（1851行、IPC call sites/import/export/save routingの該当範囲）
- apps/desktop/src/app/exportCommands.ts（159行）
- apps/desktop/src/app/importFlow.ts（67行）

実native ASR/OS/WebView/file dialogは未使用。静的レビューのみ。

### 1回目: IPC contract・startup dependencies・command registry

- Core event/stream channels are separate. subscribe_events uses subscribe_posted and receives ordered initial snapshot; non-JSON channel errors remove subscription. JSON serialization errors are logged and only that event is skipped, with later patch revision mismatch requiring frontend snapshot resync.
- execute_command uses spawn_blocking so Core synchronous commands do not occupy Tauri async runtime. Rejection logging extracts only the enum variant, never user text/path arguments.
- Tauri handler registry includes Backend surface: contract_version, execute_command, event/stream subscribe/unsubscribe, choose_paths, path_exists, directory_writable, import_temp_dir, write_export_file, app_info/read_notice, recorder/frame/taskbar/notify/close guard, hung-page page_alive/close ack, launch files, alarm and documents dir. Frontend tauriBackend invocations were cross-checked against the handler list.
- load_asr requires paired SHERPA_EMBED_ASR_LIB and SHERPA_EMBED_ASR_ROOT overrides, otherwise searches executable-adjacent portable asr and resource-dir asr. Library::load and bundle_check reject missing model bundles before engine creation.
- LiveEngines reuses sysinfo sampler (3s refresh), uses EngineTurn + one-second silence warmup for live ASR, offline preset/no warmup for batch, and explicitly configures normalization/correction/dictionary/diarization/language/input mode before option serialization validation.
- Core prepares on its own worker; audio player and ASR loading run in scoped threads while UI main thread creates WebView. Missing ASR selects demo Core but keeps editing/import/recording/playback services available.
- RunEvent::Exit explicitly calls CoreHandle.shutdown because Tauri managed state Drop isn't relied on. During HungPage replacement, ExitRequested is cancelled while page.reopening.
- Frontend callsite confirmation: AppShell.placeFor calls directoryWritable on the source folder before default project save path; if false, it uses tempDir and SaveAs to a new VDoc at that returned directory. Both file probe and temp fallback are in the production import-to-SaveAs path.

### 2回目: filesystem trust boundary・concurrency・ownership

- **RES-P2-016**: lib.rs::directory_writable builds a predictable hidden probe filename from process ID and calls File::create, which truncates existing files and follows symlinks. If that exact file exists, it is truncated then removed; if it is a symlink, its target is truncated and the link removed. Frontend calls this during media import to test source folder writability. A pre-existing .desktop-asr-write-probe-PID file can be silently destroyed, and a symlink target can be truncated. Use create_new with an unpredictable name, reject existing entries via symlink_metadata and delete only the file created by this call. Static code path confirmed, no reproduction run.
- **RES-P2-017**: lib.rs::import_temp_dir returns one predictable directory under std::env::temp_dir()/desktop-asr, calls create_dir_all and ignores errors, and doesn't verify owner/private permissions or reject symlinks. On Linux with default TMPDIR this is under shared /tmp; directory inherits umask (commonly 0755) and imported VDoc is saved there. Typical 0644 file mode can make transcript/audio readable to other local users; a pre-existing symlink/path may redirect fallback saves. Use per-user unpredictable directory with private ACL/mode, verify no-follow ownership, and propagate create failure. Environment-dependent, but production fallback path reaches it.
- ExportGrants only grants generic transcript/history export; write_export_file consumes one-use grant before atomic same-parent temp/rename. Settings/key-binding JSON pickers are separate workflows and don't use this raw-byte command in inspected AppShell routing.
- directoryWritable's probe is the only Tauri function creating a writability test file in user-selected source folder; other path existence checks are read-only.
- Voiceprint store opens only when native sealing is available; plaintext fallback is prohibited. LibrarySealer shares Library/user directory and DB backup receives sealer only when seal_available.
- Engine creation waits for startup page handshake while UI is being shown; player open runs concurrently with ASR load.
- directory_writable ignores remove_file failure, so probe can remain if cleanup fails. Included in RES-P2-016.
- import_temp_dir ignores create_dir_all failure and returns path anyway; later SaveAs fails, included in RES-P2-017.
- No further P1 confirmed.

### 3回目: Counterexample・callsite validation・failure path

- For RES-P2-016, PID is not a collision-resistant nonce. A normal pre-existing hidden file with current PID is sufficient for File::create to truncate it before directory_writable returns true and remove_file deletes it. Unix symlink target truncation is an additional local case.
- For RES-P2-017, AppShell.acceptMedia tests source parent; for unwritable source resolveImportFolder chooses Backend.tempDir; single import sets importSavePath to that folder plus suggested VDoc name; runImport runs ImportAudio, metadata update and SaveAs to the fallback path before StartRecognition. This is persisted project data, not scratch-only data. Shared /tmp is the confidentiality concern, although custom TMPDIR may be per-user.
- Generic file export grants bind canonical parent and selected path. Settings/KeyBindings path kinds aren't routed to write_export_file by inspected exportCommands; project SaveAs uses Core ProjectState path/lock checks. No missing-grant issue assigned.
- path_exists follows symlink for a non-destructive overwrite prompt only; actual Core SaveAs performs FileStamp/lock/target policy.
- choose_paths calls blocking dialog APIs in an async command. This may block a Tauri runtime worker, but calls are user-driven and no main-thread deadlock was established; performance needs runtime measurement, not P2.
- import_temp_dir is predictable/shared under Linux default /tmp and has no private ACL/no-follow guard. RES-P2-017 maintained.
- Paired ASR environment override semantics and Core shutdown/Exit ordering match the documented startup/teardown contract.
- 3回目の反証で新規P0/P1なし。RES-P2-016/017を登録。

### 追加指摘

- **RES-P2-016**: apps/desktop/src-tauri/src/lib.rs::directory_writable。PID-based probe uses File::create (truncate/follow symlink) and then removes it. AppShell invokes it on source folders before import/default SaveAs. Existing hidden file can be destroyed, symlink target can be truncated. create_new + unpredictable nonce + no-follow check required.
- **RES-P2-017**: apps/desktop/src-tauri/src/lib.rs::import_temp_dir。Predictable shared OS temp directory is used as persistent fallback SaveAs destination without private permissions, owner/no-follow validation or create error propagation. On Linux default /tmp and common umask, VDoc/audio may be readable by other local users. Per-user unique private directory and owner/ACL verification required.
- **RES-P3-056** from Stage 38 remains for alarm::set_alarm checked SystemTime range.

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| IPC registry | Backend invokes vs Tauri generate_handlerを照合 | runtime invoke smoke test |
| Event channels | initial snapshot/order/stream/error behaviorを確認 | reconnect/runtime verification |
| Startup/ASR | model location/bundle/warmup/config/fallbackを確認 | native DLL/model integration |
| Service ownership | Player/Microphone/VoiceprintStore/Sealer/Library lifetimeを確認 | Windows/macOS native fault |
| Filesystem commands | path grants/export/writability probe/import fallback/launchを確認 | RES-P2-016/017 remediation tests |
| Shutdown | single instance/hung page reopen/RunEvent::Exit Core.shutdownを確認 | GUI hang and process exit on OS |
| Platform/config | plugin/capability/CSP/portable dirs/Linux renderingを確認 | packaged artifact verification |

**結論:** Tauri lib.rs・IPC registry/Frontend bridge・Core startup/shutdownの6ファイル範囲を3passで静的Deep Review。新規P2はRES-P2-016/017。RES-P3-056はStage 38既出として継続。テスト/native/OS実機なし。コード修正・mainへのマージなし。次段階はfrontend全域・Tauri command consumer・CSS/UX/state contracts。


## Stage 1 追加バッチ40: Frontend Backend contract・Tauri backend・channel/shared subscription lifecycle（2027-01-02）

### 対象と取得範囲

以下7ファイルを全範囲取得し、TypeScript type/API contract、IPC mapping、subscription states、late completion/retry/cleanup、unit test coverageを確認した。

- apps/desktop/src/backend/Backend.ts（177行）
- apps/desktop/src/backend/index.ts（22行）
- apps/desktop/src/backend/channelSubscription.ts（102行）
- apps/desktop/src/backend/channelSubscription.test.ts（115行）
- apps/desktop/src/backend/sharedSubscription.ts（59行）
- apps/desktop/src/backend/sharedSubscription.test.ts（71行）
- apps/desktop/src/backend/tauriBackend.test.ts（68行）

先行確認済みのtauriBackend.ts（250行）とTauri handler registry、Core subscribe_posted/subscribe_stream, EventPump, frontend AppShell subscription lifetimeと照合。TypeScript test suiteは実行していない。

### 1回目: Backend contract・IPC mapping・subscription state machine

- Backend interface separates ordered CoreEvent and high-frequency StreamEvent subscriptions, Tauri/Mock implementations, file picker path kinds, optional capability methods and one-use file write. PathKind union matches the Tauri choose_paths supported values.
- createBackend selects Tauri only when __TAURI_INTERNALS__ exists, otherwise selects Mock scenario from URL query/hash with allow-listed scenario names and idle fallback.
- channelSubscription states are pending→ready, failed after bounded retries, closed on explicit unsubscribe. Each open attempt gets a generation; stale old Channel callbacks are ignored. If open resolves after closure/supersession, its new subscription ID is immediately closed.
- Retry uses exponential delay (250ms base, attempts 0..retries) and clears pending timer on unsubscribe. Successful ID is closed once on teardown.
- sharedSubscription shares one physical channel among current component handlers, isolates callback exceptions, and closes underlying subscription when last handler unsubscribes. joinAfterFirst distinguishes streams that can be shared after initial message from Core events requiring each later subscriber to receive a fresh initial snapshot.
- Tauri backend wires subscribe_events/subscribe_stream through Tauri Channel, routes event serialization errors to logged skip, and emits one visible subscriptionFailed Notice after bounded retries. The open/close IPC methods align with Tauri generate_handler.
- このpassで新規P0/P1 API mismatch/event loss pathは確定しなかった。

### 2回目: Concurrency・retry races・subscriber teardown

- channelSubscription protects the asynchronous open/close race: generation increments on every retry; old attempt callbacks are ignored; if a stale successful open arrives after retry or close it is explicitly closed. Stop clears retry timer and prevents later event handling.
- sharedSubscription snapshots handler Set before dispatch, allowing a handler to unsubscribe itself or others while event fan-out is in progress. One component exception is caught and does not block later handlers.
- For joinAfterFirst=false, once the current group has seen its first event, a late subscriber creates a new physical subscription and does not deprive existing handlers of their current group. Old groups close when their own last handler leaves.
- tauriBackend.onOpenFiles installs event listener before calling handler once to drain any launch-file queue accumulated during listener registration. Unsubscribe before listener registration resolves is handled by calling unlisten as soon as it arrives.
- onCloseRequested sends close_request_received before invoking the UI handler, avoiding the OS hung-page detector mistaking a modal close prompt for a dead renderer. Listener registration success triggers set_close_guard(true); teardown removes listener and sets false.
- Tests cover retry and stale-channel events, post-close open completion, retry timer cancellation, bounded retry exhaustion, shared open/last close, fresh snapshot for late subscriber, callback exception isolation, initial launch-file drain, onOpenFiles unsubscribe race and close request acknowledgment order.
- No P1/P2 found in the subscription implementations.

### 3回目: Counterexample・ordering・test gaps・false-positive review

- On retry failure test, attempts count is initial + configured retries; retries=2 yields three open attempts and two retry timers. The test loop matches the implementation and doesn't mistake retries for total attempts.
- A late channel callback from a previous generation is still callable in the FakeChannel, but generation check prevents it reaching subscribers. The test invokes old/new callbacks after a retry and asserts exactly one delivery from new.
- On unsubscribe during pending open, closed=true prevents callbacks; a later resolved ID is passed to close. Repeated stop is idempotent. Timer callback invoked manually after clear does nothing because closed/generation mismatch.
- sharedSubscription late subscriber test uses joinAfterFirst=false, ensures original handlers receive only their current stream, while the late subscriber receives a new subscription snapshot. If old group handlers remain, their group remains alive until their own unsubscribe, avoiding premature shutdown.
- Generic sharedSubscription invokes open before registering the first local handler, so an implementation that synchronously emits during open could drop that first event. Production Tauri open uses async Channel invoke and only delivers after command registration, so this synchronous-only hazard isn't reachable in current Backend; no finding registered. A future synchronous Mock/alternate Backend should preserve the async open contract or buffer until first handler.
- TauriBackend tests verify onCloseRequested ack ordering and onOpenFiles listener handshake. They do not directly test subscribe_events serialization failure, Tauri IPC rejection/retry under real WebView, or app-wide unmount/re-mount under a pending close-guard invoke; these require integration/runtime tests.
- 3回目の反証で新規P0/P1/P2なし。No new issue registered.

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| Backend interface | path kinds/optional methods/event types/Tauri vs Mock contractを確認 | compile-time consumer scan |
| Channel lifecycle | generation/retry/exponential backoff/late open/closeを確認 | real Tauri IPC disconnect/reconnect |
| Shared fan-out | late snapshot/new group/handler isolation/last closeを確認 | synchronous-open alternate implementation contract |
| TauriBackend event hooks | launch-file drain/close ack/file drop/alarm/listener teardownを確認 | full WebView lifecycle |
| Test coverage | unit state-machine/race tests were statically reviewed | test runner execution |
| Cross-layer | handler registry/Backend methods and frontend call sites matched in prior Stage 39 | end-to-end invocation smoke tests |

**結論:** Frontend Backend contract・Tauri backend subscription layerの7ファイルを3passで静的Deep Review。新規指摘なし。テスト/TypeScript build/runtime IPC未実行。コード修正・mainへのマージなし。次段階はMockBackend filesystem/project state and pure app helper modules。


## Stage 1 追加バッチ41: Mock Backend project/recovery/filesystem・rename contract cross-check（2027-01-02）

### 対象と取得範囲

以下をレビューした。projectOps.ts は816行全体、mockFs.ts / projectState.ts / recoveryOps.ts / importCheck.ts / scenarios.ts は全体、MockBackend.ts は初期化・project command dispatch・subscription/関連呼び出しの該当範囲、MockBackend.project.test.ts / MockBackend.test.ts / MockBackend.edit.test.ts は全体を取得。Rust側の rename actor/core contract と UI callsite も照合した。

- apps/desktop/src/backend/mock/mockFs.ts
- apps/desktop/src/backend/mock/projectState.ts
- apps/desktop/src/backend/mock/projectOps.ts
- apps/desktop/src/backend/mock/recoveryOps.ts
- apps/desktop/src/backend/mock/importCheck.ts
- apps/desktop/src/backend/mock/scenarios.ts
- apps/desktop/src/backend/mock/MockBackend.ts（dispatch / state / subscription該当範囲）
- apps/desktop/src/backend/mock/MockBackend.project.test.ts
- apps/desktop/src/backend/mock/MockBackend.test.ts
- apps/desktop/src/backend/mock/MockBackend.edit.test.ts
- Cross-check: crates/app-core/src/actor/rename.rs, crates/app-core/src/rename.rs, crates/app-core/src/project.rs, apps/desktop/src/app/MainEditor.tsx, apps/desktop/src/components/SideMenu.tsx, docs/ui-state-contract.md

### 1回目: API contract・state transition・filesystem mock semantics

- ProjectBundle は project/backups/leftovers/appDbBackups/recent/save failure/revision serial を保持。snapshot は各 view を structuredClone してイベントへ分離し、初期状態イベント順は MockBackend.test.ts の期待列と整合。
- Save は readOnly/pathなしを拒否し、saving→saved/failedを通知。成功時は revision追加・recent更新・trim適用を行う。SaveAs は新しい revision/pathを作成し、readOnly解除を模擬する。New/Open/Close/Import/Restore は dirty/discard条件を先に評価。
- SetProjectMetadata は tidyMetadata/metadataProblem を経由し、同一内容は no-op accepted、変更時のみ dirty/status/projectイベントを更新。
- Backup interval は10分以上、autosaveは null または10〜120分・10分刻み。バックアップ一覧は10件、App DB backupは7件、recentは20件に制限。
- RecoverLeftover は verified と problem を確認してから開き、成功後に一覧から除去。Delete/Discard/DiscardRecoveryLater はそれぞれ即時削除/保留通知のMock動作を区別。ApplyRecovery は dirty guard、ID、problemを検証後に openFromRecovery を呼ぶ。
- mockFs は Mapベースの固定ディレクトリツリーで、一覧結果を shallow clone。書き出しは一覧エントリ更新と downloadBytes を行うが、実ファイルシステムやパス正規化・権限を再現しない。UI preview専用の境界として扱う。
- importCheck は拡張子 allowlistとファイル名のmissing/broken markerで結果を生成。実デコード/実ファイル検査ではなく、UI状態確認用の決定的Mock。
- scenarios は固定サイズの代表文書（idle: 40 chunks/300 segments）、editing/recording/playback/home/recoveries/readOnly等を構築。Mock自身がCore不変条件を完全実装しない旨を明示している。
- このpassではMockの固定データや未実装動作を本番Coreの欠陥と誤認しないよう、契約上の責務とpreview-only責務を分離した。

### 2回目: concurrency・event order・lifecycle・cross-module consistency

- MockBackend.invoke は async command dispatch。Project command handler は単一のbundle/document/status mutatorを通して状態更新し、イベントはqueueMicrotaskでsubscriberへ配信。subscriber削除後の配送を完全に遮断する仕組みはMock event emitter自体にはないが、現在のemitはhandler iterableをqueueMicrotask実行時に走査するため、unsubscribe timingによって配送対象が変わる。これはMock実装の挙動として認識し、production EventPumpとは混同しない。
- projectSnapshotEvents/fullSnapshot は document/status/playback/project/backup/leftover/appDb/recent/settings/batch/recognition/recoveryを含み、各領域の初期購読snapshotの並びをテストが固定している。
- OpenProject/RestoreBackup/RecoverLeftover は loadNamed が document/status/history/project/backupsをまとめて更新し、snapshotを送る。NewProject/CloseProjectは document/status/history/project/backupsを初期化する。
- Recovery ApplyはopenFromRecoveryの後にcandidateを除去する。callbackが例外を投げた場合は一覧除去まで到達しないため、Mock state上の先行消失は起きない。
- SearchProjectsは120ms timeout後に結果をemitする。連続検索/プロジェクト切替/購読解除に対するgeneration cancelは持たず、遅延した古い結果が後から届く可能性がある。ただしこのコードはMock preview専用で、実Core検索の動作を示すものではない。Mockで競合UIを検証する場合のテストギャップとして記録し、製品P2にはしない。
- RestoreRevisionはtarget revisionの存在を確認してbaseRevision/save statusを更新する一方、実際のdocumentを履歴内容へ戻さず、現在documentのDocumentSnapshotをemitする。RestoreAppDbも一覧の実データを置き換えず成功Noticeのみ。両者はMockの簡略化であり、CoreのRestoreRevision/RestoreAppDbの正しさを評価する証拠にはならない。Mock parity test不足として残す。
- SaveAs/RestoreBackup/RecoverLeftover後のdirty状態・recent更新・backup状態を追い、recentの重複除去と上限20件、backup一覧の上限を確認。
- MockBackend.project.test.tsはCloseProject dirty guard、SaveLocationRequired、RenameProjectの入力検査/dirty維持、SaveFailed notice、verified leftover回収をカバー。RestoreRevision/RestoreBackup/RestoreAppDb/SearchProjectsの遅延競合や不正コマンドの網羅テストはない。
- MockBackend.test.tsは初期snapshotイベント順、Save、readOnlyのSave/Undo拒否、recovery候補、autosaveを確認。project testと合わせて主要happy/guard pathはあるが、実FS・実backup・実revision内容を検証するテストではない。

### 3回目: counterexample・contract cross-check・failure-path

- docs/ui-state-contract.md は RenameProject の読み取り専用時に Locked と規定。MainEditor.tsx と SideMenu.tsx はreadOnly状態でrename actionをUIから抑止する。
- crates/app-core/src/actor/rename.rs の rename_project は Core::rename_target の結果を受けてrename処理へ進む。crates/app-core/src/rename.rs::rename_target は saving/recording/recognition busyを拒否するが、project_state.read_only の明示チェックがない。Actor側もread_onlyを明示チェックせず、既存ファイルから新しいpathへのrenameを実行し得る。
- 読み取り専用状態は元pathのlock取得失敗を表す。read_onlyのままrename commandを直接呼ぶと、元pathのlock所有権を確認せず新pathでlock::acquireし、成功すればstd::fs::renameを行う。既存の他プロセスが保持する元path lockは新pathへ移らないため、read-only契約を越えてrenameし、以後の排他境界を崩す可能性がある。UIで通常操作は隠されるが、Core command境界で拒否すべき。
- **RES-P2-018** を登録。crates/app-core/src/rename.rs::Core::rename_target / crates/app-core/src/actor/rename.rs::Actor::rename_project。read_onlyを明示拒否しないため、直接Command経由でread-only projectのrenameが進行し得る。read_only checkをrename_targetの早期条件に追加し、Lockedを返す。既存UI guardだけに依存しないこと。
- RenameProject contractとUI guardを再確認。保存中/録音中/認識中のチェックはCoreに存在し、read_onlyのみが抜けている。バックアップ作成中はActor側で拒否する。よってread_only check欠落は単なるMock差ではなくCore側の契約境界問題として確定度が高い。
- Mock ProjectOpsのrenameはrecentに既存pathがあるかを簡易確認し、readOnly guardを持たない。MainEditor UIは抑止しているため通常のUI経路では到達しないが、Mock API直接呼び出し時の契約テストは不足。Core側RES-P2-018の再現/回帰テストではread-only projectからRenameProjectを直接invokeしてLockedを期待する。
- Mock SearchProjectsの遅延emit、RestoreRevision/AppDb restoreの簡略化、mockFsの非実FS動作は製品コードの欠陥として昇格しない。Mock fidelityの範囲として明記。
- 3回目の反証で追加P0/P1なし。新規P2はRES-P2-018のみ。新規P3は登録せず、Mock parity/test gapsを継続確認項目に記録。

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| Project lifecycle | Save/SaveAs/New/Open/Close/Import/Restore transitionsとdirty guardsを確認 | RestoreRevisionの実データ復元をMock parity testで確認 |
| Recovery | verified/problem/unknown/dirty guard/consume orderを確認 | ApplyRecovery open callback failure injection |
| Backup | interval/range/list caps/running stateを確認 | Mock backup async overlap and failure simulation |
| Filesystem mock | fixed tree/entry clone/download handoffを確認 | path separator normalization and write failure simulation |
| Search | result cap/snippet/time conversionを確認 | stale delayed result generation/cancel behavior |
| Rename contract | UI guard・docs・Core actor/targetをcross-check | RES-P2-018 read_only command-level regression test |
| Tests | existing project and general MockBackend tests statically reviewed | Vitest execution and missing command parity tests |

**結論:** Mock project/recovery/filesystemの6モジュール全体とMockBackend dispatch/test関連範囲を3passで静的Deep Review。新規P2としてRES-P2-018（read-only project renameのCore command境界チェック欠落）を登録。Mockの検索遅延/復元簡略化はpreview fidelity gapとして記録し、製品バグには昇格しない。テスト実行なし。コード修正なし。mainへのマージなし。次段階はMock batch/settings/edit/input modulesまたはASR adapter/batch remaining modulesへ継続。


## Stage 1 追加バッチ42: Mock Backend batch/settings/input-device operations（2027-01-02）

### 対象と取得範囲

以下を全範囲取得し、Mock command validation、state transition、event ordering、timer lifecycle、Core実装との契約差分を3passで確認した。

- apps/desktop/src/backend/mock/batchOps.ts
- apps/desktop/src/backend/mock/settingsOps.ts（930行）
- apps/desktop/src/backend/mock/settingsState.ts
- apps/desktop/src/backend/mock/inputDevices.ts
- apps/desktop/src/backend/mock/MockBackend.batch.test.ts
- apps/desktop/src/backend/mock/MockBackend.settings.test.ts
- apps/desktop/src/backend/mock/MockBackend.inputDevices.test.ts
- Cross-check: crates/app-core/src/key_bindings.rs、先行レビュー済みのbatch/input-device Core implementation and contract

### 1回目: command contract・validation・state invariants

- BatchBundleはBatchViewとinterval timer collectionを保持。EnqueueBatchは空pathを拒否し、queued jobsを生成してpauseされていなければ先頭をrunningへ移す。Cancel/CancelJob/Retry/RetryFailed/Relocate/Removeの状態条件とUnknownItem応答を確認。
- batch summaryはcancelledをtotalから除外し、completedのみをcompletedへ算入。StatusView.batchはrunning/queued数とdeterminate progressをBatchViewから再計算。advanceRunningBatchはrunningをcompletedにし、次のqueued jobをrunningへ進める。
- Pause/Resume/Cancelでpaused/throttle状態を変更。RemoveBatchJobはrunning/publishingを拒否。RetryBatchJobはfailed/interruptedだけを受理。unavailable時はbatch command群をFeatureUnavailableで拒否。
- SettingsBundleはASR settings/voiceprints/dictionaries/terms/categories/features/serial/keybindingsを分離。settingsSnapshotEventsは各viewをstructuredCloneし、辞書語一覧はDictionaryTerms要求時に別イベントで返す。
- Dictionary extrasはunknown dictionary、同一辞書へのtransfer、空transfer、category空白/重複、CSV parse errorを検証。Transfer move/copyはmergeTermsを通し、移動元削除はmoveのみ。CSV importはreplace/mergeを区別。
- ASR設定はproject overrideとeffective値をrecomputeEffectiveで再計算。主言語のavailability、英語モデル利用不可、known speakers/dictionariesのavailable表示、hotword BMP制約、voiceprint profile存在、backup passphrase最低長、common dictionary rename/delete禁止を確認。
- InputDevice Mockは固定デバイス、meeting ID parser、selectedMissing、channel selection、level-test lifecycleを確認。meeting modeはchannel override不可、device changeはchannels reset、invalid deviceはUnknownItem、channel indexはdevice channel countを超えられない。
- keyBindingsProblemは最大256 bindings/4 keys per action/64文字/action uniqueness/同一action内key重複を確認。Rust key_bindings::checkと同じく、異なるaction間の同じkeyはUI contextが競合判定するため許容される。
- このpassではMock preview implementationとCore persistent/native behaviorを分離し、mockのexport/importが実ファイルを読まないことを製品機能の欠陥と扱わない。

### 2回目: concurrency・timers・state isolation・event sequencing

- Batch timerはMockBackend batch scenarioで2秒間隔にadvanceRunningBatchを呼び、clearBatchTimersは全intervalをclearする。batch completionはemitBatch経由でBatchChanged/StatusChanged/Noticeをまとめて送る。pause時はadvanceを停止し、最後のjob完了時はthrottleをfullへ戻す。
- EnqueueBatchのIDはDate.now()+index。別々のenqueue commandが同一ミリ秒に同じ件数で実行されるとIDが重複し得る。重複時はfind(jobId)系commandが先頭jobだけを対象にし、UI key identityも衝突する。Mock-onlyだが再現可能なtimer/rapid interaction edge。
- SetProjectDictionariesはengine=applyingを通知後、900ms timeoutでappliedへ変更する。連続設定変更にgeneration tokenがないため、古いtimeoutが新しい設定のpending期間中にappliedを早出しする可能性がある。実Core engine lifecycleの証拠ではなくMock status fidelity issue。
- SetAsrSettings/SetHotwordsはapplying/waitingForIdleとappliedを同期呼び出し中に連続emitするため、実際の非同期エンジン完了待ちを模擬しない。UIの状態表示確認用として許容するが、競合/失敗の検証には使えない。
- Voiceprint workingは同一handler呼び出し内でtrue/falseの両方をemitする同期Mockで、実native storeの並行busy期間/失敗を模擬しない。RestoreVoiceprintsはbackup存在を確認するが実データを復元せず、Noticeと現在stateを再emitするpreview stub。
- ExportAudioは1秒無音WAVをmockWriteFileへ渡し、300ms後にNotice。ExportSettings/ExportKeyBindings/ImportSettings/ImportKeyBindingsは実ファイル内容の読み書きを行わず固定イベントを返す。これは明示的Mock limitationであり、本番export pathのレビュー結果とは分離。
- Input level testは開始前に既存intervalをclearし、device change/channel change/録音開始時もstopTestを通る。MockBackend instance teardown時にlevelTest timerを明示終了する公開disposeは見当たらず、component lifecycleがinstanceを破棄した場合のtimer残存はMock test/runtime fidelity gap。
- settingsStateのeditorName/recordChangesはmodule-level stateで、同一browser module内の複数MockBackend間で共有される。アプリ共通設定のプレビューとしては一貫する一方、unit test isolationは明示的resetを持たないため、テスト順序依存が生じないか注意。
- Testsはbatch enqueue、recognition lock、ASR settings/effective mode、dictionary add/update/delete/categories/CSV/transfer、voiceprint short passphrase、input device list/selectを静的に確認。timer collision/stale timeout/voiceprint restore data/timer teardownは直接テストされていない。

### 3回目: counterexample・Core parity・false-positive review

- Rust key_bindings::checkもaction uniquenessと同一action内key duplicateを検証し、異なるaction間の重複キーはUI contextに委ねる。Mockのlocal keys Setはこの仕様に一致し、cross-action collisionを欠陥として扱わない。
- Batch job id collisionは同じDate.now millisecond内に同じindexを生成する二つのEnqueueBatchを並行/連続投入すれば成立する。Mock UIでのjob操作とReact key identityに影響するため **RES-P3-057** として登録。Mock-only、実Coreのjob identityには波及しない。
- Project dictionary timeout raceはt0でA、t0+800msでBを設定すると、A timeoutがB設定から100ms後にengine=appliedを送る。Bはまだ反映待ちでも表示がappliedとなり得るため **RES-P3-058** として登録。Mock-onlyであり、実Coreのengine generation handlingを別途確認する。
- Input device timer teardownはMock backend objectの破棄時に明示cleanupを持たない可能性があるが、現在のBackend interfaceにdispose contractはなく、ブラウザpreviewでは画面寿命と同じwindow lifetimeである。独立P3にはせずMock lifecycle test gapとして残す。
- Module-level mock change history stateはアプリ共通のプレビュー設定を意図した可能性が高く、単純にinstance isolation defectとは断定しない。test setup/resetの有無を今後のtest infrastructure reviewで確認する。
- RestoreVoiceprints/ImportSettings/ExportSettings等はコメント/設計上Mock stub。実処理を行うと誤認させるテストはない。製品P2/P1へ昇格しない。
- 3回目の反証で新規P0/P1/P2なし。P3-057/058のみ追加。Core key binding validationとの不一致はなし。

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| Batch lifecycle | enqueue/pause/resume/cancel/retry/relocate/remove/progressを確認 | RES-P3-057 rapid enqueue ID collision |
| Settings validation | ASR/voiceprint/dictionary/CSV/keybinding constraintsを確認 | native settings integration and persistence tests |
| Dictionary operations | categories/transfer/merge/replace/term count/event shapeを確認 | malformed category/large import property tests |
| Voiceprint mock | enroll/rename/active/delete/backup/restore stateを確認 | real store busy/failure/restore behavior reviewed in native layer |
| Input devices | device existence/channel selection/level test stop-startを確認 | timer teardown test and real device hotplug |
| Async status | project dictionary delayed apply and export notice timersを確認 | RES-P3-058 stale timeout generation |
| Tests | 3 MockBackend test files reviewed statically | Vitest execution and timer race tests |

**結論:** Mock batch/settings/input-device 4 modules plus settingsState and 3 test filesを3passで静的Deep Review。新規P0/P1/P2なし。Mock-only P3としてRES-P3-057（rapid enqueue ID collision）とRES-P3-058（project dictionary apply timer stale completion）を登録。テスト実行なし。コード修正なし。mainへのマージなし。次段階はMock edit/recognition/speaker/text modulesと残るASR adapter/batch modulesへ継続。


## Stage 1 追加バッチ43: Mock Backend edit/recognition/speaker/text/trim/change-history（2027-01-02）

### 対象と取得範囲

以下のコードを全範囲取得し、関連するMockBackend dispatch/test callsite、仕様書、Core/domain implementationとの契約を照合した。

- apps/desktop/src/backend/mock/editOps.ts（1031行）
- apps/desktop/src/backend/mock/recognitionOps.ts（311行）
- apps/desktop/src/backend/mock/speakerOps.ts（180行）
- apps/desktop/src/backend/mock/textOps.ts（100行）
- apps/desktop/src/backend/mock/trimOps.ts（65行）
- apps/desktop/src/backend/mock/changeLog.ts（46行）
- apps/desktop/src/backend/mock/textOps.test.ts
- apps/desktop/src/backend/mock/MockBackend.speakers.test.ts
- apps/desktop/src/backend/mock/MockBackend.editing.test.ts
- apps/desktop/src/backend/mock/MockBackend.crossEdit.test.ts
- apps/desktop/src/backend/mock/MockBackend.newChunk.test.ts
- apps/desktop/src/backend/mock/MockBackend.trim.test.ts
- Cross-check: crates/app-core/src/core.rs（execute/edit_inner）、crates/app-core/src/speakers.rs、crates/domain/src/structure.rs、crates/app-core/src/text_recognition.rs、crates/app-core/src/recognition.rs、crates/app-core/src/actor/recognition.rs、docs/ui-state-contract.md、crates/contract/src/command.rs

※Core側は契約差分の確認対象。今回の全対象ではないため、Core/domain全域を再レビューした扱いにはしない。Vitest/Core testは実行していない。

### 1回目: API・state invariants・document transformation

- editOpsの各コマンドを、stale revision、target存在、segment/chunk隣接、locked状態、grapheme offset、speaker span、chunk mapping、paragraphStarts、undoイベントまで追跡した。
- CommitSegmentEditの単一Segment編集はtextOps.applyMarkedOps、複数Segment範囲編集はcrossSegmentEditを使い、跨ぎ範囲は単一のdelete/replaceに制限。対象のlocked確認、保存中確認、段落印移送、空Segment除去、DocumentPatchのremove/insert生成を確認。
- SplitSegment/BreakParagraphはsplitAtでSegment IDを再発行し、Chunkを中間時刻で分割。speaker spansとparagraphStartsを左右へ再配置。BreakParagraph offset 0では、前SegmentとのChunk共有時にChunkだけを分割する。
- MergeSegmentsは隣接/ID/lockedを確認し、先頭speakerを継承、Chunk ID集合をunion、paragraphStartsをオフセット補正し、1つのDocumentPatchとUndo entryを作る。
- MoveSegmentBoundaryはtimelineBoundariesを使って境界を検索し、min/max内に移動して隣接2 Segmentのend/startを同時更新。MergeChunksは隣接Chunkを一つにし、Segment.chunkIdsの重複を除く。
- AssignSpeakerはtarget IDsの存在、locked、空targetを検証し、指定Segment全体のspeaker spansを更新。ReplaceInSegmentsは同一Segment内replace/deleteのみを許可し、locked/保存中/ID/offsetを検証。
- SetSegmentsReviewed/SetSegmentNoteはtarget/locked/heading single-line 120文字/note 2000文字を検証。speakerOpsは名前の空白/全角数字/重複/64文字、role、ID、lockedの条件とUndo復元を確認。
- recognitionOpsはRequestReRecognition/ReRecognizeRange/RecutChunk/CreateChunk(null)でLockを作り、1500msタイマーで解除する構造。CancelJobはmatching job lockをcancellingへ変更し、400ms timerで解除。ReRecognizeSelectionは独立timerで完了Noticeを出す。Mockの簡略実装であり、native recognizerではない。
- textOpsはIntl.Segmenter由来のgrapheme配列を扱い、改行を段落頭へ写し、spliceで既存start markerを保持。textOps.testは複合書記素/段落挿入・削除・置換の代表例を確認。
- trimOpsはaudioのkeep範囲とsegmentsを等分文字時刻で対応付け、discarded TrimmedTextを作成。保存時のtrimmedDocumentはChunk/Segment時刻をkeep.start分移動し、音声サンプル長を縮める。
- MockChangeLogはSegment単位のbefore/after文字列を記録し、発話指定検索/新しい順/最大表示1000件。保存はせずMockのmemory内に持つ。
- このpassでは等分文字時刻、固定データ、recognizer timerはMockの近似仕様として扱い、実Coreの音声時刻精度やnative認識結果の品質とは混同しなかった。

### 2回目: concurrency・lock/saving gates・timer/history/resource lifecycle

- Core::edit_innerはsaving_rejectionをすべてのedit操作へ適用し、DocumentChangeに触れるRecognitionLockがあればtouches_lockで拒否する。一方Mock editOpsは一部経路（crossSegmentEdit、ReplaceInSegments、speaker command等）だけがsaving/lockedを明示し、構造編集の複数経路で同じ共通ガードが揃っていない。
- MoveSegmentBoundary、JoinParagraph、MergeChunks、ClearRange、ExtractChunkはMock側で対象Segmentのlocked判定が抜けている。Core側は通常のedit_inner/touches_lock経由で変更差分とlockを照合する。再認識中に直接Backend.invokeされたときMockだけがロック対象本文/構造を更新でき、ロック動作のUI preview/testを誤らせる。
- SplitSegment/BreakParagraph/MergeSegments/ReplaceInSegments/AssignSpeaker/SetSegmentsReviewed/SetSegmentNoteはそれぞれlocked guardを持つか、経路を確認した。未確認や対象外のものを一括で「すべての編集がlockを無視」とは扱わない。
- saving中の編集拒否はCore::edit_innerの共通契約。Mock側はcrossSegmentEdit/ReplaceInSegmentsと一部speaker操作に明示確認があるが、SplitSegment/BreakParagraph/MergeSegments/MoveSegmentBoundary/MergeChunks/JoinParagraph/SetSegmentsReviewed/SetSegmentNote等には統一guardがない。Mock Saveは同期的にsaving→saved/failedを連続更新するため、現在の標準preview経路では長いsaving windowがほぼ存在せず、実害はMockの並行/状態再現テストを弱める範囲。P3のMock fidelity gapとして記録。
- recognitionOpsのCancelJobはlockを400ms後に取り除くが、RequestReRecognitionで先に登録した1500ms timerは完了時にjob lockの状態/存在を再確認せず、rerecognitionDone Noticeを送信する。ユーザーがcancelした後でも、後続で「再認識が完了しました」と通知され得る。
- recognitionOps.timersは作成したtimeout handleをpushするが、発火後に配列から除去しない。clearRecognitionTimersは全handleをclearし配列を空にする関数として定義されるものの、MockBackend callsiteから呼ばれていない。長時間のpreviewで繰り返し再認識するとtimer handleの配列が増え続ける。timerの処理自体は完了するが、handle retentionは残る。
- MockBackendのUndo/Redo stackはDocumentView全体をstructuredCloneして積む。clearHistoryはProject switch時などに行うがMock stack自体にCore UndoHistoryの256 entry/約64MiB制限はなく、MockChangeLog.recordsにも保存上限/刈り込みがない。これは長時間のMock preview resource-fidelity gap。Coreのundo budgetレビュー結果を上書きしない。
- MockBackendはclearRecognitionTimers/clearBatchTimersを呼ぶdispose/unmount APIを提供していない。レベルテストやbatch scenario timerもMock windowの寿命に依存する。通常のアプリwindow終了時にはOSがtimerを破棄するが、同一window内でBackend instanceを交換するtest/hot-reload時はtimer残存を確認する必要がある。

### 3回目: counterexample・contract cross-check・false-positive review

- **RES-P3-059** を登録。apps/desktop/src/backend/mock/editOps.tsの複数編集handlerにsaving guardが不統一。Core::edit_innerの共通Saving拒否とMock挙動が一致せず、Save中の編集拒否/並行状態をMockで十分再現できない。Mock saveの同期性で通常preview上のwindowは短いためP3に留める。回帰確認はsaving状態を明示的に保持できるFake mutator/test harnessで行う。
- **RES-P3-060** を登録。apps/desktop/src/backend/mock/editOps.tsのMoveSegmentBoundary/JoinParagraph/MergeChunks/ClearRange/ExtractChunkでlocked対象Segmentの拒否が不足。Core::edit_inner→touches_lockの共通チェックに対応していない。RequestReRecognitionでSegmentをlockedにした後に上記Commandを直接invokeするcounterexampleでMockだけが受理/更新する。Mock-onlyのlock parity欠陥。
- **RES-P3-061** を登録。apps/desktop/src/backend/mock/editOps.ts::MergeSegments。Mockは先頭Segmentのspreadを中心にmerged objectを構成し、Core domain structure::merged_marks が定める reviewed = all sources reviewed、先頭heading、全source noteの改行連結を再現しない。先頭がreviewed=true・後続がfalseならMock結果もtrueのまま、後続noteも落ちる。Mock UIで結合後の校正状態/メモがCoreと異なる。
- **RES-P3-062** を登録。apps/desktop/src/backend/mock/recognitionOps.ts::RequestReRecognition timer。CancelJobでlockは400ms後に削除されるが、元の1500ms completion timerが取消状態を確認せずrerecognitionDone Noticeを遅れて送信する。Cancel済みなのに完了通知が表示されるMock-only counterexample。
- **RES-P3-063** を登録。apps/desktop/src/backend/mock/recognitionOps.ts::RecognitionBundle.timers。timeout handleがfire後も配列に残り、clearRecognitionTimersも現MockBackendから呼ばれない。再認識を大量反復した長時間previewで配列が単調増加するMock-only resource issue。
- No new P0/P1/P2. 既存Core/domainはgeneric edit pathのSaving/lock、Segment marksの正規化、cancel callback ownership等を持つことを確認。今回のP3は本番Coreの不具合として昇格しない。
- No tests were executed. Test source is evidence of intended coverage only; passing status is not claimed.

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| Text editing | single/cross Segment ops, graphemes, paragraph markers, stale/lock guardsを確認 | fuzz/property tests across multi-segment marks |
| Structural editing | split/merge/chunk/boundary/extract/clear/assign flowsを確認 | RES-P3-060 lock parity and edge-case tests |
| Speaker management | create/rename/merge/delete/role/undo checksを確認 | duplicate/stale/nonexistent speaker edge tests |
| Recognition locks | start/cancel/timeout/lock projectionを確認 | RES-P3-062 cancel completion race; multi-job overlap tests |
| Trim | keep/discard mapping and post-save shiftingを確認 | fractional timing/property tests |
| Segment metadata | reviewed/heading/note constraintsを確認 | RES-P3-061 MergeSegments metadata parity |
| Resource lifecycle | timer arrays/undo/history snapshots/teardownを確認 | RES-P3-063 timer retention; explicit Mock dispose |
| Saving state | Core shared guard vs Mock partial guardを確認 | RES-P3-059 controllable saving-window tests |
| Tests | six test files and relevant tests statically reviewed | Vitest execution; no runtime results claimed |

**結論:** Mock edit/recognition/speaker/text/trim/change-historyの6モジュールと6関連テストを3passで静的Deep Review。Mock-only P3としてRES-P3-059〜063の5件を登録。Core側のSaving/lock/marks/cancellation contractを照合し、製品Coreの新規P0/P1/P2は確認されず。テスト実行なし。コード修正なし。mainへのマージなし。次段階はASR Adapter未レビュー残り（error/event/library/options/power/sys/voiceprint）とBatch残余（db/identity/recover/lib）、続いてFrontend app/hooks/components/CSS、contract-ts/build/release scriptsへ進む。


## Stage 1 追加バッチ44: ASR Adapter ABI/Voiceprint + Batch DB/Identity/Recovery（2027-01-02）

### 対象と取得範囲

以下を全範囲取得し、ネイティブABI境界、ネイティブ所有メモリ、エラー変換、Voiceprint DB、SQLite永続化、入力同一性、クラッシュ回復、Batch runnerの実ファイル読み出しまで3passで確認した。

- crates/asr-adapter/src/error.rs（85行）
- crates/asr-adapter/src/event.rs（266行）
- crates/asr-adapter/src/library.rs（512行）
- crates/asr-adapter/src/options.rs（424行）
- crates/asr-adapter/src/power.rs
- crates/asr-adapter/src/sys.rs（365行）
- crates/asr-adapter/src/voiceprint.rs（466行）
- crates/batch/src/db.rs（554行）
- crates/batch/src/identity.rs（174行）
- crates/batch/src/recover.rs（168行）
- crates/batch/src/lib.rs（219行）
- Static test cross-check: crates/asr-adapter/tests/voiceprint.rs、crates/batch/tests/publish_recover.rs
- Cross-layer: crates/app-core/src/batch.rs、crates/app-core/src/recognition.rs::AudioTrack、crates/app-core/src/feeding.rs::supply_file、docs/asr-integration-assessment.md、tools/poc/asr-host/src/main.rs

以前のバッチで確認済みの asr-adapter engine.rs / live.rs / journal.rs と batch publish.rs / staging.rs は既存結果を参照し、今回それら全体を再レビューしたとは数えない。Cargo/native integration testは実行していない。

### 1回目: ABI/API contract・ownership・state invariants

- AsrErrorはDLL load/version/incompatible/options/create/call/stopped/decode/backlogを分離し、ネイティブ負のエラーコードをCall variantに保持。ERR_BUSYの判定はコード一致で行う。
- sys::Apiの関数テーブル、C型、AsrConfig/AsrEventのフィールド順・サイズを確認。既存ユニットテストは64bit ABIの構造体サイズとフィールドoffsetを照合する。Library::loadはAPI関数の存在、major/minor互換、Event/Configのネイティブサイズがアプリ写し以上かを確認。
- Event::copy_fromはイベント文字列をアプリ所有Stringへコピーし、char_timesはNULL/負数/0/256KiB超を拒否。sys::ownedは各C文字列を1MiBで上限化。ネイティブコールバック中だけ有効なポインタを永続化しない設計を確認。
- LibraryのNativeSamplesはApi Arcを持ち、ネイティブバッファの解放関数をDropで一度だけ呼ぶ。デコードmetadataはchannels 1..64、sample rate 1..768kHz、frame/sample lengthのusize/isize上限、NULL pointer整合を検証してから所有バッファへ移す。mono変換は新しいPCM bufferへ平均化する。
- VoiceprintStoreは&mut self呼び出しで非同期並行を防ぎ、Sendのみunsafe impl（Syncは付けない）。DLLの寿命をArc<Api>で保持し、Dropでnative DB handleをclose。ファイルロック/再読込/暗号化/STORE busyの責務はネイティブライブラリ側と分離。
- Voiceprint profile/detail JSONはrequired fields、ID非空、samples u32、status enum、seconds finite/nonnegativeを検証。list/getのJSON decode failureはERR_FORMATを持つCallに変換。パスフレーズやstore pathのoption stringは ; = NULを拒否。
- EngineOptionsはlive/offline preset、Noneはnative default、options stringは明示設定だけを出力。delimiter検証、path/language/dictionary/extra serializationを確認。ネイティブ側に妥当性を委ねる数値optionがあること自体は仕様とし、Rust側の重複validator不足を欠陥扱いしない。
- power::StayAwakeはスレッドローカルなSetThreadExecutionStateのRAII、Dropで解除。Tauri alarm workerが同スレッド内で値を保持する。disable_power_throttlingはstartupで一度呼び、失敗はログに記録。Windows API handle/thread契約に違反する呼び出しは見つからなかった。
- JobDbはWAL + synchronous FULL + quick_check + schema version、staging_id列はIMMEDIATE transactionで後方互換追加。enqueueはtransaction内、seq順、random ID。各状態更新はparameterized SQL、u64→i64 overflow拒否。
- read_jobは負数・未知state/stage・attempts overflowを壊れたJobだけFailedへ倒し、next_runnableはそのJobをスキップして次へ進む。進捗doneがestimate totalを超えることは表示値の性質として許容。
- InputIdentityはregular file、size/mtime、OS file identity、first/middle/last範囲fingerprintを組み合わせる。relocation時はpath-specific metadataを切り離しfingerprintを照合。app-core runnerは実行時にfull SHA-256をDBへ記録し、再試行/再指定で同一性をさらに確認する。
- recover.rsはPublishing/Unconfirmedのtarget/staging SHAを照合して冪等に再開し、他者所有/partial-looking fileは消さず別名公開を優先。Running stagingは自分のstampと照合後に扱い、Completedはoutputの有無/sizeを確認して欠損を再実行扱いにしない。
- batchの公開/回復テストは各fault point、既存file no-overwrite、staging置換、出力先切断、冪等回復、InputIdentityの変更/移動、前バージョンDB互換を静的に確認。実行はしていない。

### 2回目: FFI resource ceiling・input consistency・failure ownership

- RES-P2-019候補: sys::read_string_rcは64KiB bufferでnative callbackを呼び、返却lenが容量以上ならbuffer.resize(len + 1, 0)で返却値どおりに拡張する。lenはi32非負値で最大約2GiBを指定できる。明示上限が無く、Voiceprint DB list/get/path、Engine init warnings/export、Library options_dump等のnative string/JSON出力が巨大または破損した長さを返すと、巨大確保によるOOM/allocator abortを誘発し得る。初回buffer長のほか、拡張後のbuffer.len()をi32へcastするためi32::MAXを超えた次回呼び出しの長さ表現も安全でない。既存のMAX_NATIVE_TEXT_BYTES=1MiBはeventのC-string copyにしか使われていない。戻り値長を割当て前に検証するhard capと、上限超過エラーが必要。
- Voiceprint DB listにはprofile数上限をRust側で課していないが、native storeがデータ正本であるため、まずは応答バイト数のhard capを設けるべき。適正capは正規のprofile件数/JSON payloadサイズを測って決める。単に1MiBに固定すると正当な大規模storeを拒む可能性があるため、event string capとは別のvoiceprint JSON capを設ける設計が望ましい。
- RES-P2-020候補: Batch::runはjob.input.check()→batch::file_sha256(input)→DBのcontent_sha256照合/初回記録の順で入力を検査する。その後AudioTrack::open(path)で形式/framesを調べるが、AudioTrackはreader handleを保持せずAudioSource pathを保持する。実際にPCMを供給するfeeding::supply_fileは後で改めてaudio::open_source(source)を呼ぶ。ゆえにSHA-256を検証した実体と、認識が実際に読むファイル実体が同じopen handle/snapshotへbindされていない。
- Counterexample: batch runnerがfull SHAを確定した直後からdecoder readerをopenするまでに、別プロセスや同期クライアントが同じpathのファイルを置換/更新すると、Job DBには検証済み側のSHAが残る一方、ASRは差し替え後の音声を読む。feed中の同一pathへのin-place writeでも、readerが固定snapshotを保証しない限り後半データの不整合が起こり得る。再試行時のhash guardは次回開始前の検出であり、このrun中に読んだデータとの一致は保証しない。
- 入力同一性の既存処理（stat/fingerprint/full SHA）は、hash実行時点でのファイル内容検証として正しい。問題は検証後の再openと長時間stream readの間、同じimmutable inputを保証しないこと。検証済みのhandle/snapshotからdecodeする、またはprivate immutable staging copyをhashして同じcopyをfeedするなど、検査と使用対象の結合が必要。
- Batch DBのtransaction/SQLite durability、publish/recover output no-overwrite、file stamp、symlink metadataの検証は本件の入力TOCTOUとは別の境界で適切に実装されている。出力側のrobustnessを理由に今回の入力raceを誤検出としない。
- Library::configはzeroed MaybeUninitを確保してからnative asr_config_init_sizedを呼び、戻り値を捨ててassume_initする。zeroedにより即座の未初期化メモリUBは防いでいるが、native init failureを検出できず、既定値が設定されないall-zero configでengine createまで進む可能性がある。docs/asr-integration-assessment.mdはsuccess時にstruct size（positive）を返すとし、tools/poc/asr-hostはrc > 0をassertしている。失敗コードを伝搬すべき候補としてRES-P3-064に分類。
- Eventのf64値をcopy_from時に一括sanitizeしていない点も追跡。timestampはCore to_sampleでnonfinite/negative/clamp処理し、lost_head_secは閾値比較で異常値が直接index/alloc sizeに使われない。今回の確認範囲からデータ破壊・panicにつながる新たなcounterexampleは確定せず、P2/P3に登録しない。
- read_string_rcの現在のsys unit testsはABIサイズ/offset中心であり、native length上限超過やi32最大値近傍を検証していない。Voiceprint parse unit testsはJSON schemaの型/値異常を確認するが、native関数の巨大返却長はカバーしない。native integration testsはASR_LIB/ASR_ROOT/ASR_AUDIOが必要なignored testが中心。今回のテスト実行なし。

### 3回目: Counterexample・cross-layer verification・false-positive review

- RES-P2-019を登録。crates/asr-adapter/src/sys.rs::read_string_rc。Native returned lengthが最大i32近傍まで増大できるのにbuffer expansionにhard capが無く、最大約2GiB allocation/次callでのi32 length cast overflowが起こり得る。呼び出し先はVoiceprint JSON/list/detail/path、options dump、engine export/init warnings等。データ形式が壊れている場合や巨大store outputでprocess OOM/abortにつながる。正当payload sizeを考慮した上限を割当て前に検証し、上限超過をAsrErrorにする。現状の1MiB native text capが他APIに適用されているため、一貫性の欠落も確認。
- RES-P2-020を登録。crates/app-core/src/batch.rs::run、crates/app-core/src/recognition.rs::AudioTrack::open/open_source、crates/app-core/src/feeding.rs::supply_file。Batchの入力SHA-256検証対象と後刻のdecoder readが同じhandle/snapshotに束縛されていない。ハッシュ確認後のpath置換/変更でJob DBに記録したSHAと実際に認識した音声が不一致になり得る。入力の不変snapshot/verified handleを通してhashとdecodeを一貫させる。
- RES-P3-064を登録。crates/asr-adapter/src/library.rs::Library::config。asr_config_init_sizedのpositive success size / nonpositive failure returnを検査せず、zero-initialized configをそのままnative engineへ渡す。異常native libraryの時にdefault config適用失敗を隠し、engine createの二次エラー/不正設定にする可能性。failure returnをAsrError::Create/Callへ変換する。
- Native return numeric fields、profile/sample parse、AudioShape size checks、DB state corruption, retry/recover flowを再反証し、3指摘以外に新しいP0/P1/P2は確定しなかった。P3はRES-P3-064のみ。
- Tests were inspected statically only. Native/library/SQLite integration and fault-injection tests were not executed.

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| Native ABI | struct sizes/offsets/function presence/version checksを確認 | Windows配布DLL ABI smoke and failure injection |
| FFI text memory | C-string 1MiB cap/event char capを確認 | RES-P2-019 native out-buffer length cap |
| Voiceprint store | Send/Drop/locking/status/list/get/enroll/backup-related calls and JSON validationを確認 | real encrypted DB corruption/large profile store integration |
| Engine options/config | live/offline preset, delimiter validation and defaultsを確認 | RES-P3-064 config init failure handling |
| SQLite Job DB | WAL/FULL/transaction/schema extension/invalid row isolationを確認 | multi-process writer/process-kill SQLite stress |
| Input identity | stat/file-id/fingerprint/full SHA/relocation checksを確認 | RES-P2-020 hash-to-decoder immutable input binding |
| Recovery/publication | staging ownership, SHA, idempotence, no-overwrite crash recoveryを確認 | real power-loss/network-share fault injection |
| Tests | adapter voiceprint + batch publish/recover tests statically reviewed | cargo test/native library execution |

**結論:** ASR Adapter残り7モジュールとBatch残り4モジュールを3passで静的Deep Review。新規P2としてRES-P2-019（native returned string lengthによる無制限allocation）とRES-P2-020（Batch input hashと実際のdecoder read間のTOCTOU）、P3としてRES-P3-064（native config init return未検証）を登録。既存のVoiceprint locking/JSON validation、SQLite durability、Batch publish/recoveryは今回範囲で新規P0/P1を確認せず。テスト/native integration未実行。コード修正なし。mainへのマージなし。次段階はFrontend app純粋ロジック/hooks/componentsを領域単位で進め、CSS/contract-ts/Tauri commands/build/release scriptsを網羅する。


## Stage 1 追加バッチ45: Frontend本文編集・跨Segment選択・検索/置換・辞書UIロジック（2027-01-02）

### 対象と取得範囲

基準コードはmain baseline 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232。以下の実装を全行取得し、DOM/UTF-16/grapheme境界、Document contract、Core text edit semantics、React lifecycle、検索/置換、Mock/Core辞書validatorとの整合を3passで確認した。

- apps/desktop/src/app/bodyCaret.ts（370行）
- apps/desktop/src/app/bodyEditing.ts（458行）
- apps/desktop/src/app/documentSelection.ts（321行）
- apps/desktop/src/app/textOffsets.ts（73行）
- apps/desktop/src/app/findInText.ts（160行）
- apps/desktop/src/app/replaceText.ts（79行）
- apps/desktop/src/app/paragraphs.ts（156行）
- apps/desktop/src/app/useCrossSelection.ts（375行）
- apps/desktop/src/app/dictionaryCsv.ts（全範囲）
- apps/desktop/src/app/dictionaryGrid.ts（全範囲）
- Static tests: bodyCaret.test.ts、bodyEditing.test.ts、documentSelection.test.ts、textOffsets.test.ts、findInText.test.ts、replaceText.test.ts、paragraphs.test.ts、dictionaryCsv.test.ts、dictionaryGrid.test.ts
- Supporting cross-check: useDocumentSession.ts（event/resync/run lifecycle）、useFindReplace.ts（replace sequencing/revision）、keyboardShortcuts.ts（cross-selection key routing）、shared tests/fixtures/dictionary-csv-validation.json
- Vitest/Playwrightは実行していない。AppShell/MainEditor/Transcript/SegmentTextの大規模UI component全域はこのバッチに含めない。

### 1回目: UI/contract state・text position・editing semantics

- textOffsets.tsはIntl.Segmenter("ja", grapheme)をcanonical offsetとし、DOM UTF-16 offsetとの変換で書記素途中をnullにする。graphemes/graphemeLength/graphemeSlice/codeUnitFromGraphemeを確認。textLinesはCR/LF/NEL/LS/PSで分け、空行/複数行の空白のみ行を除去するCore互換ルール。
- documentSelection.selectionSpanは両端のSegment IDを文書順に解決し、UTF-16からgrapheme offsetへ変換して昇順に正規化。unknown Segment、empty selection、grapheme途中をnullにする。paragraph breakの前後をstartAfter/endAfterで保持する。
- spanEditOpsは段落境界の前/後の意味を保持し、必要ならparagraphs operationを先に送り、cross Segment replace/deleteを1つのTextOpにする。caret insertionとmulti-line paragraph marker移送、段落境界自体を消す選択をテストで確認。
- pointFromDom/domPointInはnontext decorationを除外し、host内のText nodeとparagraph breakをUTF-16位置へマッピング。hostBreaksは本文中のbreak markerだけを数え、先頭/末尾の境界はparagraphとして数えない。
- bodyEditingはdraft flush後に最新docRefから対象とlockを再確認。IME started spanは開始時revisionを送信し、Coreにstale conflict判定を委ねる。CommitSegmentEditの後はwaitChangedで結果を待ち、元のSegmentが消えた場合は次/前の位置へcaretを移す。
- BreakParagraph/SplitSpeakerはlocked check、speaker span split plan、paragraph tail、undo caretを確認。ReRecognizeSelectionのchunk抽出/結合/通常認識経路、Undo/Redo時のcaret復元も確認。
- bodyCaretは段落をまたぐword movement、line edge、page scroll、document edge、near pointer hit test、caret revealを実装。wordBoundaryはIntl.Segmenter("ja", word)のUTF-16 indexを使う。
- paragraphsはspeaker key/paragraph marker/headingで段落を組み、同話者のSegmentはChunkをまたいでも結合。long paragraph line blocks/paragraphBlocksはID hashに基づき境界を決め、未変更block/paragraphを参照再利用する。
- findInTextは全角英数記号の半角化と小文字化を、UTF-16長を変えない範囲で適用。段落ごとにSegmentを連結し、必要な欧文空白を補ってcross Segment matchをTextPartへ戻す。最大5000件で打ち切る。
- replaceTextは一致をSegment別に集めて後ろからTextOpを作成し、cross Segment matchは最初のpartをreplaceし残りをdelete。各端点をgrapheme boundaryに変換できない一致はskip。emptiedSegmentsで空になるSegmentを検出。
- dictionaryCsvは16MiB byte cap、UTF-8/UTF-16 BOM decode、CSV quote/escape、TSV、header aliases、term/reading/category/aliases/boost validationを実装。dictionaryGridはpaste expansion、trailing blank row、duplicate/required/term validation、existing boost preservation、diffを確認。
- useDocumentSessionはDocumentSnapshot/Patchのresync gate、patch apply failureでsnapshot再取得、partial RAF batching、Backend invoke rejection conversionを確認。useFindReplaceはreplace lock, latestDocument, docRevision, ReplaceInSegments command, post-command waitを確認。ここではHook全体のline-by-line再レビューとは数えず、本文編集契約のcallsite cross-checkとして扱う。

### 2回目: browser/IME edge・lifecycle・performance・data consistency

- RES-P2-021候補: useCrossSelection.ts::stepPointはShift+Arrowによる跨Segment選択を自前で伸ばす際、UTF-16 code unitを1ずつ進め、low-surrogateだけを検査してsurrogate pairの途中を避ける。Intl.Segmenter/graphemeの境界は参照していない。よって結合濁点/結合アクセント（例: か\u3099）、絵文字skin-tone modifier、ZWJ sequence（例: 👩‍💻 / family emoji）、regional-indicator flagの途中にfocusを置ける。
- documentSelection.selectionSpanはgrapheme途中をnullにするため、上記位置を端とする跨Segment選択を作った後、bodyEditing.editSelection/reRecognizeSelectionがrange=nullとなり編集・再認識を拒否する。通常のSegment内selectionとbrowser native selection.modifyの挙動は別経路。stepPointのcustom cross-selection key pathで再現可能なUI機能不全。
- stepPointがサロゲートペアだけを避ける点はBMPの結合文字で確実に破れる。例: text node か\u3099X、offset 0からArrowRightを1回でoffset 1となり、graphemeOffsetFromCodeUnit(text,1)はnull。ZWJ emojiでは複数回押下の途中で同様の無効位置となる。
- useCrossSelectionはdrag pointerを保持しrequestAnimationFrameでauto-scroll、cleanupでcancelAnimationFrame/listener解除。component effect cleanupで残存animation frameを止める。cross mode enter/exitはdata-was-editable markerで元のeditable要素を復元。selection.setBaseAndExtentのDOM stale例外はcatch。
- bodyCaret.wordBoundaryは毎回Intl.Segmenterを生成し段落文字列全体をsegmentする。通常はkeypress単位であり明確な遅延証拠はない。paragraph-wide concatenation/hostBreaksも一回の操作範囲に限られる。計測なしでP2にしない。
- findMatchesは段落をjoinして全体をfoldし、各queryのindexOfをlimit 5000まで繰り返す。limitはdefault 5000で、空queryは即return。段落長にhard capはないが、UIのdocument size cap/実データ規模と計測なしに新しいP2とはしない。
- replaceOpsはfindMatchesのnon-overlap orderを前提にSegmentごとdescending sort。CoreのTextOpは同一base revisionで処理される。useFindReplace.commitReplaceはlocked Segmentと空になるSegmentを除外し、ReplaceInSegmentsを1 commandで送る。辞書登録が失敗した場合に置換を続ける仕様かどうかは別のUX policyであり、本レビューでdata corruptionとは断定しない。
- dictionaryCsv.csvRecordsはquote内改行/escaped quote/CRLFを扱い、UTF-8 decodeはfatal。UTF-16 TextDecoderはdefault replacement behaviorでmalformed surrogate/odd byteをU+FFFDへ変換し得る。Rust dictionary_csv parser側にもUTF-16 odd trailing byteをdropする既存RES-P3-006があるため、同じ境界の既存課題と重複させず新規IDは付けない。
- dictionaryGridのserialはmodule-global monotonic number。長期稼働でinteger precisionに達する現実的条件はなく、React row key reuseの問題は確認されない。
- paragraphBlocksは前blockのfirst idをkeyとしてreuse。paragraph ID uniquenessはDocument contractに依存する。CoreのSegment ID uniqueness invariantを前提にすれば衝突しない。
- useDocumentSessionのresync gateはsnapshot pending中のpatchを抑止し、snapshotでdocumentRefを置換。Subscription cleanupとRAF cancelを確認。contractVersion().then(setCoreVersion)はdisposed flagを持たないが、backend変更/unmount後のReact state update以外のdata integrity impactや再現可能なwarningは確認されず、issue登録しない。

### 3回目: counterexample・tests gap・false-positive review

- RES-P2-021を登録。apps/desktop/src/app/useCrossSelection.ts::stepPoint。custom Shift+Arrow cross-segment selectionはUTF-16 code unit単位でfocusを動かし、low-surrogate boundaryだけを避け、extended grapheme boundaryを使わない。BMPの具体例 か\u3099X でoffset 0からArrowRightするとoffset 1（結合書記素の途中）になる。selectionSpanはその内部位置を拒否するため、結果のcross-selectionをTextSpanに変換できず編集/再認識がno-opとなる。skin-tone、ZWJ、flag sequenceでも同様。修正方針はIntl.Segmenterのgrapheme境界でtext node間を移動し、DOM境界へ戻すこと。結合濁点/emoji modifier/ZWJ/flagのテストが必要。
- RES-P3-065を登録。apps/desktop/src/app/findInText.ts::findMatchesはUTF-16 substring matchingであり、TextPartのstart/endがgrapheme cluster内かを検証しない。replaceText.replaceOpsは後段のgraphemeOffsetFromCodeUnitがnullになる一致をdropする。分解形かな/Latin文字の結合markだけをqueryするcounterexampleではUIはhitを表示するがreplace operationが黙ってskipされる（全一致がinvalidならcommandも送られない）。検索生成時にgrapheme境界でfilterするか、置換不可hitを明示する。通常の日本語全文/語単位検索には影響しないためP3。
- 既存test確認: documentSelection.testはgrapheme途中の拒否を明示。textOffsets.testはcombining marks/emoji modifiers/ZWJ/flagとboundary mappingを確認。replaceText.testはfamily emojiのUTF-16→grapheme変換とcross-Segment replacementを確認。しかしuseCrossSelection.stepPointの各grapheme類を跨ぐテスト、およびfindMatchesがgrapheme途中の一致を返すケースはない。これらはtest sourceを静的確認した結果で、実行していない。
- False-positive review: stepPoint自体のコメントはsurrogate pairを避けると記載し、graphemeを直接うたっていない。ただしeditorの他の境界契約はextended graphemeをcanonical characterとして明示し、selectionSpanは途中位置を拒否する。よって単なるスタイル差でなくcross-module contract mismatch。
- text normalization、paragraph break handling、replacement ordering、stale revision flow、lock handling、dictionary constraints、notice queue boundsを再確認し、追加のP0/P1/P2/P3は確定しなかった。

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| Grapheme/UTF-16 | textOffsets + documentSelection boundary contract確認 | RES-P2-021 custom Shift+Arrow cross-selection must preserve grapheme boundaries |
| Cross-Segment editing | selectionSpan/spanEditOps/bodyEditing stale revision/lock/draft flush確認 | DOM interaction regression tests across combining/ZWJ/flag |
| Caret navigation | line/word/page/document movement and paragraph stops確認 | real Chromium/WebKit keyboard/IME matrix |
| Search/replace | normalized cross-segment matching, 5000 cap, reverse-order edits, lock/empty checks確認 | RES-P3-065 grapheme-interior match filtering |
| Paragraph rendering model | speaker/heading/paragraph grouping and stable block reuse確認 | large-document React profiler and memory trace |
| Dictionary UI | CSV/TSV/BOM/16MiB cap/term constraints/grid paste/diff確認 | malformed UTF-16 byte/surrogate test; Core/Mock parity execution |
| React event/session | backend event patch/resync/partial batching/invoke rejection and hook callsite確認 | component-level remount/late-promise/RAF integration tests |
| Tests | 9 focused Vitest files statically inspected | Vitest/Playwright execution not performed |

**結論:** Frontend本文編集・跨Segment選択・検索/置換・辞書UIロジックの主要10実装モジュールと9関連test modulesを3passで静的Deep Review。P2としてRES-P2-021（custom Shift+Arrow cross-selectionがgrapheme途中へ移動し、選択編集が拒否される）を登録。P3としてRES-P3-065（検索がgrapheme途中の一致を返し、置換側で黙ってskip）を登録。新規P0/P1なし。テスト未実行。コード修正なし。mainへのマージなし。次段階はuseDocumentSession等のHooksを独立batchで残余確認し、AppShell/MainEditor/Transcript/SegmentText、各component、CSS、Tauri command/type/build/release scriptsへ継続する。


## Batch 46: React document/editing/playback hooks and draft-commit lifecycle (2027-01-02)

### 対象と範囲

基点 `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232` の次の実装を全行取得してレビューした。

- `apps/desktop/src/app/useDocumentSession.ts` (427 lines)
- `useDocumentUpdates.ts` (51)
- `useDrafts.ts` (94)
- `useFindReplace.ts` (約300 lines)
- `useBodySelection.ts`
- `useCaretKeeper.ts`
- `useCaretOperation.ts`
- `useFollowPlayback.ts`
- `useFollowTail.ts`
- `useRangeQueue.ts`
- `useSelectionLoop.ts`
- `usePlaybackCommands.ts`
- 補助実装: `partialDisplay.ts`, `resyncGate.ts`, `textDiff.ts`, `carriedCaret.ts`, `heldOperation.ts`
- 関連callsite cross-check: `MainEditor.tsx`, `Transcript.tsx`, `Timeline.tsx`, `SegmentText.tsx`, `TranscriptParagraph.tsx`, `useNameEditing.ts`
- 関連test: `useSelectionLoop.test.ts`。ほかのhook群には専用testが見当たらず、該当componentや既存テストの静的確認に留めた。
- このbatchは上記hooksの完全レビュー。MainEditor/Transcript/Timeline/SegmentText全体のcomponent reviewは別batchで実施する。

### 1回目: 契約・状態遷移・機能正当性

- `useDocumentSession` のDocumentSnapshot/DocumentPatch適用、resync gate、patch failure時のsnapshot再取得、event switch、partial RAF batching、notice dedupe、FinalCommitted follow、command invoke rejection変換、backend subscription cleanupを追跡。
- `useDocumentUpdates` のrender-time docRef更新、layout effectによるwaiter通知、segment object identityによるwaitChanged、1.5秒timeout fallbackを確認。
- `useDrafts` と `SegmentText` のdirty ID、draft callback registry、差分TextOp生成、CommitSegmentEdit、revision指定、waitChanged、focus離脱時commit、readOnly解除後commitを追跡。
- `useFindReplace` のparagraph match、segment order、origin selection、F3方向移動、match reveal、replace locked filter、empty segment filter、辞書登録、revision guard、replace-one/all index更新を確認。
- `useBodySelection` / `useCaretKeeper` / `useCaretOperation` のselection保存・差替え追従、focus restoration、readOnly transition、IME proxy、composition completion、holding、name editへの入力受渡し、unmount cleanupを確認。
- `useRangeQueue` は時刻範囲の順次dispatch、busy/blocked、accepted/started、結果待ち、total変化時reset、takeBackの状態遷移を確認。Timeline側のonRecutがrunOnText経由でdraft commit後にReCutChunkを送ることをcross-check。
- `useSelectionLoop` / `usePlaybackCommands` / `useFollowPlayback` / `useFollowTail` はselection-to-A/B、text-to-time、manual loop、play/pause/seek/rate/volume、scroll follow/away、resize、observer/listener cleanupを確認。
- `PartialDisplayBuffer` はgeneration順、job clear、rAF scheduled flagの状態を確認。`ResyncGate` は重複snapshot要求抑止とaccepted/rejected応答後のpending状態を確認。

### 2回目: 競合・障害・長時間稼働・性能

- **RES-P2-022候補**: `SegmentText.tsx::sendDraft` は最大5 roundのcommitを行うが、5 roundを使い切った場合に最後のDOM本文が文書と一致するか再確認せず unconditional `return true` する。各roundのCommitSegmentEditを待つ間にも利用者が入力を続けると、5回目のcommit後にもhost本文が変わり得る。呼出元の`useDrafts.flushDrafts`はtrueを返し、MainEditorの`commitDrafts`→`runOnText` / `runAfterDrafts` は保存・再認識・構造変更などの後続処理へ進む。最後の入力はDOM上に残るだけでCoreへ未commitとなり、readOnly化やcomponent unmountで失われる可能性がある。
- この上限は無限commit loopを避ける意図として妥当だが、上限到達を成功扱いするのは契約違反。5 round後に`sameBody(host, segmentRef.current)`を再確認し、未一致ならfalse/保留エラーとして破壊的後続操作を止めるか、明示的な継続commit設計にする必要がある。
- `useDocumentUpdates.waitChanged` の1.5秒timeoutは待機を永久化しないが、documentが変わらなくても現在値でresolveする仕様。呼出側がtimeoutと実更新を区別しないため、遅延event環境ではUI上の成功/完了を誤認する余地がある。現状は明示されたfallback仕様であり、新規P2にはせず、実機event latencyと呼出側期待を追加検証項目にする。
- `useDocumentSession` のcontractVersion promiseはbackend差替え/unmount後のsetStateを抑止するdisposed guardがない。React外部副作用/データ破損の根拠はなくP3未満。partial RAF cleanupはcancelするがbufferのscheduled flagをresetしないため、同一hook instanceでbackend propが差し替わる場合は次のpartial scheduleが抑止され得る。通常のbackend lifetimeで差替えが起きるか未確認。
- `useRangeQueue` はtotal変化時にwaiting/sentをresetする一方、既に開始したonSend command自体はcancelしない。遅れて返るpromiseはsent IDでstate更新を抑止するが、backend処理やproblem通知は止まらない。total変化が別音声への切替で発生する場合のstale recut到達可否を追加のintegration test対象とする。現時点でtotal変更とaudio identityの実際の対応が未証明のため新規P2にはしない。
- `useFindReplace.commitReplace` は辞書登録をawaitした後、古いdoc revisionをbaseDocRevisionとして送信する。間にdocument revisionが変わればCoreのrevision guardで拒否されるため、ずれたoffsetへの適用には至らない。replaceAllの表示件数はskip件数を含むが、skip warningも出るため、データ整合性欠陥とは判定しない。
- Playback/selection loopの複数commandは一部後続commandのrejectionを確認しない。主に競合時のUI表示/操作成功判定の問題で、Core側のloop point validationと現行状態からデータ破損へつながる根拠は確認できず、P2にはしない。
- `useBodySelection` のmodule-level saved selection、replacement chain limit 16、observer/timer/RAF cleanup、`useCaretKeeper` のMutationObserver/listener cleanup、`useFollowPlayback` のglide cancel/ResizeObserver cleanup、`useSelectionLoop` のtimer/listener cleanupを確認。長時間稼働で増え続けるlistener/timer/arrayは確認しなかった。
- 大規模文書に対するselection/replacement/findの全件処理はあるが、今回のhook群だけで実測可能なhot pathまたは現実的な入力規模での性能劣化は立証できず、推測で優先度を上げない。

### 3回目: 反証・境界counterexample・test gap

- **RES-P2-022を確定**。根拠行: `apps/desktop/src/components/SegmentText.tsx:186-202`。round 0..4で本文差分をcommitし、5回すべてを使い切るとline 202の`return true`に到達する。最後のround後のDOM/Core一致確認がない。MainEditorの`commitDrafts`はこのbooleanを後続のrunOnText/runAfterDraftsへ伝えるため、commit完了の誤報が実際のsave/re-recognition/structure operationの前提を破る。確度: confirmed（コード経路から成立。実ブラウザでの連続入力再現は未実施）。
- 修正方針: 5 round上限は維持しても、上限到達時に本文が未同期なら成功を返さない。dirty stateを維持し、呼出元に再試行/キャンセルを返す。成功条件はDOM本文と最新Segment本文が一致したこと。回帰テストは遅延commit promiseを使い、各roundのawait中に入力を差し替えて6回目相当の未同期状態を作り、flushDraftsがfalseになり後続save/re-recognition commandが送信されないことを確認する。
- 既存の`useSelectionLoop.test.ts`はspanTimes/isWholeTextの単体ケースを持つが、hookのasync command rejection race、selection change中のstale document、timer cleanupのintegration testはない。
- useDocumentSession / useDocumentUpdates / useDrafts / useFindReplace / useRangeQueue / useBodySelection / useCaretKeeper / useCaretOperation / playback hooksについて専用hook testが見当たらない。特に遅延IPC、unmount中promise、backend差替え、partial event job順序、連続入力5-round上限、queue total切替、selection-to-loopの競合をtest不足として残す。
- False-positive review: waitChanged timeout、range queue total reset、loop commandのrejection未確認、partial clear job mismatchは設計/呼出条件の証拠が不足しておりP2登録しない。Performance concernも計測なしで登録しない。
- 新規P0/P1なし。新規P2はRES-P2-022のみ。新規P3は確定なし。

### 追加バッチ判定

| 観点 | 判定 | 未完了 |
|---|---|---|
| Document event/session | snapshot/patch/resync/event dispatch/notice/partial/follow/undo stateを確認 | backend差替えと遅延・順序逆転eventのintegration test |
| Draft/IME lifecycle | diff commit、dirty registry、flush、focus離脱、composition/held operationを確認 | RES-P2-022: 5-round上限到達後の未同期本文を成功扱いしない |
| Find/replace | match navigation、locked/empty filter、revision guard、dictionary pre-registrationを確認 | grapheme-interior matchはRES-P3-065で既登録。skip countとreplaceAll表示件数のUX整合 |
| Body selection/focus | selection carry、readOnly、popup/focus restore、observer cleanupを確認 | browser/IME/focus-remount integration |
| Range queue | FIFO dispatch、busy/blocked、accepted/started、takeBack、total resetを確認 | audio identity切替中のin-flight recut cancel/ignore integration |
| Playback/follow | loop A/B、seek、playback scroll follow、tail follow、cleanupを確認 | async command rejection raceと実機スクロール/再生検証 |
| Tests | useSelectionLoop.test.tsと関連callsite/testを静的確認 | hook単位の遅延IPC・unmount・連続入力・queue切替テスト。テスト未実行 |

**結論:** Document/session、draft/IME、find/replace、body selection/focus、range queue、playback/followの12 hookと5 helperを3 passで静的Deep Reviewし、MainEditor/Transcript/Timeline/SegmentTextの呼出契約をcross-check。RES-P2-022（SegmentTextのdraft commitが5 round上限後も未同期状態でtrueを返し、save/再認識等の後続操作を通す）を追加。新規P0/P1なし。hook integration testsおよびVitest/Playwrightは未実行。コード修正なし。mainへのマージなし。次段階は残りのapp hooksとMainEditor/Transcript/Timeline/SegmentTextのUI component全域、続いてcomponents配下の各dialog/panel/controls、CSS、backend adapters、Tauri command/type/build/release scriptsを継続する。


---

## Batch 46: 本文入力補助・キャレット位置変換・選択復元ユーティリティ（2027-01-02）

### 対象ファイル

完全取得した実装ファイル:
- `apps/desktop/src/app/bodyClipboard.ts` (83 lines)
- `apps/desktop/src/app/bodyKeys.ts` (247 lines)
- `apps/desktop/src/app/bodyText.ts` (52 lines)
- `apps/desktop/src/app/caretTime.ts` (98 lines)
- `apps/desktop/src/app/carriedCaret.ts` (129 lines)
- `apps/desktop/src/app/centerSegment.ts` (31 lines)
- `apps/desktop/src/app/changedPoint.ts` (96 lines)
- `apps/desktop/src/app/movedOffset.ts` (71 lines)

関連テストを完全取得・静的確認:
- `bodyText.test.ts`
- `carriedCaret.test.ts`
- `centerSegment.test.ts`
- `changedPoint.test.ts`
- `movedOffset.test.ts`

関連契約のcross-check:
- `documentSelection.ts`: UTF-16 DOM pointからgrapheme offsetへの変換、grapheme途中を拒否するselectionSpan、DOM selection復元。
- `useBodySelection.ts`: carriedSelectionの復元呼出経路。
- `useCaretOperation.ts`: OpResultのselection/point復元。
- `verticalCaret.ts`: grapheme単位のglyph収集と上下移動。
- backend indexのBackend抽象化。これらcross-checkファイルは本バッチで全域再レビューしたとは扱わない。

### 1回目: 機能契約・状態・座標系のレビュー

- bodyClipboard: 本文をまたぐcopy/cut/paste、独自MIMEの優先、話者名を含む共有テキストと本文のみの内部テキストの分離、readOnly gate、native cut fallbackを追跡。
- bodyText: CRLF/LF正規化、空行除去、和文/欧文の空白挿入、paragraphStarts、segment境界、grapheme indexによる範囲抽出を確認。
- bodyKeys: transcript capture/bodyのkey policy、Ctrl/⌘A、cross-selection collapse/extend/move、composition開始、本文外focus移動、段落三連クリック選択を確認。
- carriedCaret/movedOffset: replacement counterpart構築、削除時の時間位置fallback、複数segment連結文字列上のoffset移送、境界とselection方向の保持を確認。
- changedPoint: 共通prefix/suffix、surrogate pair補正、split/join undo/redo、marks-only変更、同一chunkの前段差替えを確認。
- caretTime: selectionchangeのrAF coalescing、LocateText request/response matching、external store subscription、cleanupを確認。
- centerSegment: reduced-motion、large segment threshold、scrollIntoViewのfallbackを確認。

### 2回目: Unicode・競合・性能・異常系レビュー

- **RES-P3-066候補**: movedOffsetはUTF-16 surrogate pair途中を補正するが、combining mark/variation selector/ZWJ等のgrapheme境界は保証しない。carriedPointが返すcodeUnitをdocumentSelection.selectionSpanがgraphemeOffsetFromCodeUnitで検証し、grapheme途中ならnullを返すため、再認識等で本文が結合文字列へ変化した際にcollapsed caretやselectionの復元が成立しないケースを構成できる。
- movedOffsetのLCS DPは積4,000,000を上限に割合fallbackへ切替え、DP配列は最大約4,000,000要素のUint16Array。上限判定は積であり、対象文字列長が極端に大きい場合の配列サイズ/割当失敗を別途考慮すべきだが、通常のsegmentサイズや呼出上限の実測根拠がないためP2へ昇格しない。割合fallbackの選択精度は別のUX検証項目。
- bodyKeysの本文全選択は全editable hostのtext nodeを列挙し、三連クリックはparagraph内hostを列挙する。全体走査はあるが、ユーザー操作時のみであり、今回のコードだけから実害のあるhot pathは立証できない。
- bodyText.selectedTextは対象segment sliceと各segment grapheme配列を処理する。巨大選択時のメモリ増加はあるが、文書全体の複製や無制限再帰はない。入力サイズ上限・実測が不明のため性能findingにはしない。
- caretTime.locateTextはsubscriptionを先に登録し、invokeがaccepted以外ならunsubscribeしてnullを返す。accepted後に対応eventが来ない場合はresolveされないため、event delivery failure時の待機が無期限になる可能性がある。現行Backendのevent delivery保証と呼出側timeout/cancel契約を追加確認すべきだが、delivery failureが実際に発生する根拠が不足するためfindingにはせずtest gapへ記録。
- useCaretTimeのasked keyはsegmentId+grapheme offsetでありrequest generation/revisionを持たない。同一位置の文書差替えで旧responseと新responseが同じkeyになる可能性はあるが、backend event orderingとdocument replacement時のLocateText動作の保証を確認できないためP2/P3登録しない。
- bodyClipboardのmodule-level lastCopyは共有文字列一致で内部MIMEを復元する。外部clipboardが直前の内部copyと同じtext/plainを持つ場合も内部plainを選ぶが、同一共有文字列に対応する本文を貼る挙動であり、データ損失やsecurity boundaryの破綻とは判断しない。
- centerSegmentはelementの高さとscroller.clientHeightを比較し、reduced motion時にautoを指定する。scrollIntoViewが未実装/throwする環境での挙動、scroll container nested layoutはbrowser integration test項目。
- changedPoint/commonPrefixは共通prefixがhigh-surrogateで終わる場合に一つ戻し、tail側も最後の位置を調整する。combining grapheme全体を保持する保証はなく、caret復元のgrapheme境界はRES-P3-066と共通の課題。

### 3回目: counterexample・反証・test gap

- **RES-P3-066を確定**。根拠: `movedOffset.ts::movedOffset` はUTF-16位置の前後一致/置換範囲を使い、surrogate low-halfだけを補正する。`carriedCaret.ts::carriedPoint` はこの値をSegmentPoint.codeUnitとして返す。`documentSelection.ts::selectionSpan` はgraphemeOffsetFromCodeUnitがnullならselection全体をnullにする。
  - Counterexample: before text `"か"` の末尾codeUnit=1にcollapsed caretがある状態で、after textが分解表現 `"か\\u3099"`（基底文字+結合濁点）に変わる。movedOffsetは共通prefix長1としてoffset=1を返すが、afterのcodeUnit=1は1 graphemeの途中。carriedPointはこの位置を返し、selectionSpanはnullとなる。useBodySelection.restorePointsではそのselection/caretの復元に失敗し得る。
  - 影響: 再認識・segment差替え後のキャレット/選択位置の復元失敗。本文そのものの破損は確認していないためP3。variation selector、emoji modifier、ZWJ sequence、regional indicatorも同種の回帰テスト対象。
  - 修正方向: movedOffsetまたはcarriedPointの出力をafter textのgrapheme boundaryへ正規化し、selection anchor/focusの方向とend semanticsを保持。境界へ丸める規則を仕様化し、結合文字・異体字セレクタ・skin tone・ZWJ family・flagを追加テスト。
- Existing tests cover common ASCII/Japanese text replacement, split/join, deleted segment, multi-step replacement, surrogate-related code point handling in changedPoint/movedOffset. They do not cover combining mark/variation selector/ZWJ grapheme boundaries through carriedPoint -> selectionSpan integration.
- bodyClipboard/bodyKeys/caretTime have no dedicated tests in this reviewed set. Add tests for cross-segment clipboard payload, external identical text clipboard, readOnly cut/paste, IME Process/229, Ctrl+A field exclusions, stale TextLocated event ordering, accepted-without-event timeout/cancel.
- False-positive review: no evidence of unbounded retained state in the eight implementations; replacement history is capped at 16; caretTime listeners and RAF are cleaned up. No P0/P1/P2 finding from this batch. RES-P3-066 is the only new finding.
- Tests were statically inspected only. Vitest/Playwright/browser/IME and Tauri runtime tests were not run.

### Batch 46 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Clipboard/body text | copy/cut/paste payload、paragraph formatting、internal MIMEを確認 | cross-browser clipboard integration |
| Keyboard/IME | edit key routing、cross-selection、Ctrl+A、composition startを確認 | IME/browser integration、field edge cases |
| Caret replacement | split/join/re-recognition replacement chain、LCS offset alignmentを確認 | RES-P3-066 grapheme boundary normalization |
| Changed point | undo/redoのchanged rangeとsplit/join positionを確認 | combining grapheme cases |
| Caret time | subscription、request key、rAF、cleanupを確認 | event missing timeout/cancel、stale same-key response |
| Scroll centering | tall element/reduced motion behaviorを確認 | nested scroller/browser behavior |
| Tests | 5 test filesを静的確認 | bodyClipboard/bodyKeys/caretTime専用tests、Vitest未実行 |

**結論:** 本文clipboard/keyboard/text helper、caret time、replacement/caret mapping、changed point、center segmentの8実装ファイルと5テストファイルを対象に3 passの静的Deep Reviewを実施。RES-P3-066（movedOffset/carriedPointがUTF-16位置を返し、combining graphemeの内部へキャレットを置くためselectionSpanがnullとなり復元に失敗する）を追加。新規P0/P1/P2なし。コード変更なし。Vitest/Playwright/browser/IME実行なし。mainへのマージなし。次はMainEditor/AppShellおよびTranscript/Timeline/SegmentTextのコンポーネント群をサイズ別に分割し、呼出契約と実装を3 passずつレビューする。


---

## Batch 47: Transcript本文コンポーネント・話者編集・本文メニュー（2027-01-02）

### 対象ファイル

完全取得した実装:
- `apps/desktop/src/components/SegmentText.tsx` (344 lines)
- `apps/desktop/src/components/TranscriptParagraph.tsx` (401 lines)
- `apps/desktop/src/components/paintTextRuns.ts` (122 lines)
- `apps/desktop/src/components/SpeakerNameEditor.tsx` (162 lines)
- `apps/desktop/src/components/EmptyTranscript.tsx` (97 lines)
- `apps/desktop/src/components/EditorCommandMenu.tsx` (258 lines)

完全取得した関連UI:
- `apps/desktop/src/components/Transcript.tsx` (641 lines)
- `apps/desktop/src/components/Transcript.module.css` (452 lines)

テストを完全取得・静的確認:
- `EmptyTranscript.test.tsx` (36 lines)
- `SpeakerNameEditor.test.tsx` (32 lines)

### 1回目: React lifecycle・編集契約・DOM ownership

- SegmentTextのcontentEditable DOM ownership、useLayoutEffectによるpaint、dirty/pending/inflightの状態遷移、draft registryのregister/unregister、blur時のflush、onCommit failureを追跡。
- TranscriptParagraphのstableActions ref delegation、memo境界、segment identity、paragraph block virtualizationのintrinsic size estimate、speaker label/name edit、notes/review markersのNON_TEXT_ATTRを確認。
- paintTextRunsのdeterministic DOM build、sameBody/key shortcut、selection/caret snapshot、replaceChildren、movedOffsetによるselection復元を確認。
- SpeakerNameEditorのone-shot early typed input、done guard、blur/escape/enter/tab、candidate cycling、known/new/unassigned candidate生成を確認。
- EditorCommandMenuからsegmentCommands/CommandMenuへのreadOnly・targets・revision・onClose/onLeaveの接続、suggestion apply/dismiss、trim、export、voiceprint blockerを確認。
- Transcriptのdraft flushとsuggestion apply、API ref lifecycle、selection/caret operations、follow tail、virtualized paragraph list、partial text reveal、readOnly focusをcross-check。

### 2回目: Unicode・競合・性能・異常系レビュー

- **RES-P2-023候補**: SegmentText.extendAcrossEdgeはShift+Arrowで隣segmentへ選択を伸ばす際、forwardはtext node offset=1、backwardはtarget.length-1を固定指定する。これはUTF-16 code unit位置であり、最初/最後のgraphemeが複数code unitの場合に内部境界へ入る。例えば隣segmentが `😀`（surrogate pair）、`か\\u3099`、variation selector付き絵文字、ZWJ family、flagの場合、offset=1等がgrapheme内部となる。CrossSelectはselection pointをdocument TextSpanへ変換する際にgrapheme boundaryを要求するため、selection conversion/後続編集が失敗する経路を構成可能。既存RES-P2-021のstepPointとは別の実装経路だが、同じ種類のユーザー可視障害。
- SegmentText.sendDraftの5回上限後にtrueを返す問題はBatch45/RES-P2-022に既登録のため重複登録しない。pending/dirtyの再描画条件とinflight single-flightも再確認。
- paintTextRunsのselection restoreはbefore DOM textとsegment.textをmovedOffsetへ渡し、anchor/focusのend semanticsを維持する。grapheme interiorへの丸めは担保されず、Batch46/RES-P3-066と同じoffset mapping境界の横断的な課題。
- TranscriptParagraph lineCountは文字数ベースの高さ推定で、実測と異なる場合はcontent-visibility placeholder高さに誤差が出るが、実表示後の実測高さに更新される。重大なデータ/機能障害とはしない。
- Transcript.tsxのparagraphBlocks/reuseParagraphs、segmentList map、useMemo、memoにより長文書での不要再描画を抑制。各paragraph segment arrays/suggestion filters/markedTextRunsは描画時に生成されるが、表示範囲のcontent-visibilityを含む既存設計上、今回の証拠だけでは性能P2へ昇格しない。
- SpeakerNameEditor候補配列はspeakers数に比例するが、話者数はドメイン上の集合であり、入力ごとにspeakerCandidatesを再計算する。候補上限/実測不足のため性能findingにはしない。
- EditorCommandMenuはnames Map/segmentCommandsをrenderごとに生成する。メニュー表示中の限定範囲であり、データ整合性の問題は確認しない。
- EmptyTranscriptのdisabled判定はblocked !== undefined。空文字列blockedはdisabledとなるが、契約上undefinedが利用可能を示すため仕様どおり。
- Suggestion applyはdraft flush成功後に最新doc revisionで実行。dismissは独立commandでflushを待たないが、text base revisionを要求しない操作のため未保存本文との競合は立証されない。
- Transcript API refはeffectごとに最新closureを差し替え、cleanupでnull化する。親が同じapiRefを複数Transcriptに共有する契約は見当たらないため競合なし。
- CSS content-visibility/contain-intrinsic-block-size、reduced-motion、IME proxy、focus outline、speaker/heading stylesを静的確認。ブラウザ別layout/IME挙動は実行未確認。

### 3回目: counterexample・反証・test gap

- **RES-P2-023を確定**。根拠: `SegmentText.tsx::extendAcrossEdge` のtarget offsetが `forward ? 1 : target.length - 1`。offsetはDOM text nodeのUTF-16 code unit offsetである。
  - Counterexample A: 次segmentの最初のtext nodeが `"😀x"`。Shift+ArrowRightでtarget offset=1となり、😀のsurrogate pair内部を指す。
  - Counterexample B: 前segmentの最後のtext nodeが `"x😀"`。Shift+ArrowLeftでtarget.length-1=2となり、😀のsurrogate pair内部を指す。
  - Counterexample C: `"か\\u3099x"`、variation selector、skin-tone modifier、ZWJ family、regional-indicator flagも複数UTF-16 code unitのgraphemeで同様。
  - 影響: segment境界をまたぐShift+Arrow選択がgrapheme内部へ入り、CrossSelect/documentSelectionのgrapheme boundary validationでTextSpanへ変換できず、編集・再認識等の後続操作で選択を扱えない。本文データの破損は立証されないが主要編集操作の失敗のためP2。RES-P2-021とは別経路として追跡し、共通のgrapheme-aware boundary helperへ統合する修正が望ましい。
  - 修正方向: forwardは最初のgrapheme長、backwardは最後のgrapheme開始codeUnitを利用。text nodeの分割位置とDOM node offsetを混同せず、複数text node/inline wrapper/empty nodeを含むhostTexts順で境界を求める。絵文字・結合文字・異体字セレクタ・ZWJ・flagを含むShift+Arrow両方向テストを追加。
- Existing tests: EmptyTranscript tests cover card variants and disabled reasons; SpeakerNameEditor tests cover SSR option list and inputMode. No dedicated SegmentText/TranscriptParagraph/paintTextRuns/EditorCommandMenu integration tests were found in this component directory. Existing app utility tests cover grapheme conversions but not extendAcrossEdge DOM offsets.
- Add integration tests for cross-segment Shift+Arrow with multi-code-unit graphemes, dirty draft while commit is in flight and user continues typing, unmount during dirty draft, selection restoration after run changes, suggestion popover stale callback lifecycle, and paragraph virtualized height correction.
- False-positive review: no second new P0/P1/P2 beyond RES-P2-023. RES-P2-022 and RES-P3-066 are pre-existing plan findings and not duplicated. No evidence in this batch of persistent listener leak: paintTextRuns replaces DOM nodes, so event listeners on detached suggestion marks become collectible; current host nodes retain their listeners.
- Tests were statically inspected only. Vitest/Playwright/Chromium/WebKitGTK/IME were not run.

### Batch 47 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| SegmentText draft lifecycle | dirty/pending/inflight、registry、commit routingを確認 | RES-P2-022は別バッチ既登録。継続入力raceのintegration test |
| Segment boundary keyboard | cross edge、vertical selection、join、pasteを確認 | RES-P2-023 grapheme-aware offset |
| TranscriptParagraph | memo/stable actions、paragraph blocks、speaker labels、notesを確認 | virtualized height correction browser test |
| paintTextRuns | DOM painting、suggestion marks、selection restoreを確認 | grapheme-safe restore、callback lifecycle test |
| SpeakerNameEditor | early input、candidate/keyboard/blur/escapeを確認 | keyboard/IME interaction tests、accessibility active descendant |
| EditorCommandMenu | command target/readOnly/revision/close routingを確認 | command-level integration tests |
| Transcript/CSS | hook composition、draft/suggestion flow、partial/follow-tail、content-visibilityを確認 | browser/IME/runtime test |

**結論:** Transcript本文コンポーネント6実装、Transcript本体とCSS、関連テスト2ファイルを静的に3 passレビュー。RES-P2-023（SegmentText.extendAcrossEdgeがShift+Arrow境界でUTF-16 offset=1/length-1を使い、emoji/combining/ZWJ/flagのgrapheme内部へ入る）を追加。新規P0/P1なし。コード修正なし。テスト未実行。mainへのマージなし。次はTimeline/TimelineEdit/TimelineNewChunk/TimelineTrimを分割し、pointer/keyboard gesture、audio time mapping、commit/undo、virtualization、CSSを3 passでレビューする。

## Batch 48: Timeline・TimelineEdit・TimelineNewChunk・Trim・timeline helpers

### 対象ファイル

- `apps/desktop/src/components/Timeline.tsx` (1,074 lines)
- `apps/desktop/src/components/Timeline.module.css` (366 lines)
- `apps/desktop/src/components/TimelineEdit.tsx` (733 lines)
- `apps/desktop/src/components/TimelineEdit.module.css` (165 lines)
- `apps/desktop/src/components/TimelineNewChunk.tsx` (294 lines)
- `apps/desktop/src/components/TimelineNewChunk.module.css` (129 lines)
- `apps/desktop/src/components/TimelineTrim.tsx` (166 lines)
- `apps/desktop/src/components/TimelineTrim.module.css` (93 lines)
- `apps/desktop/src/components/TrimBar.tsx` (66 lines)
- `apps/desktop/src/components/TrimSaveDialog.tsx` (45 lines)
- `apps/desktop/src/app/timelineView.ts` (516 lines)
- `apps/desktop/src/app/timelineEdit.ts` (113 lines)
- `apps/desktop/src/app/newChunk.ts` (65 lines)
- `apps/desktop/src/app/trim.ts` (50 lines)
- `apps/desktop/src/app/useRangeQueue.ts` (115 lines)
- `apps/desktop/src/app/useFollowPlayback.ts` (122 lines)
- Static tests: `timelineView.test.ts` (392), `timelineEdit.test.ts` (76), `newChunk.test.ts` (48), `trim.test.ts` (34).

### 1回目: 契約・状態遷移・UI/ドメイン接続

- TimelineのDocumentView/audio/sampleRate/totalSamplesとtimelineY/samplesAtY/zoom/clock表示の接続、スクロールアンカー、ResizeObserver、scroll event/flushSync、overscan、visibleRange、Bands、active/selected/locked表示、seek/jumpの分岐を追跡。
- TimelineEditのcaret/anchor/range、mode enter/exit、selection signature通知、range clamp、grip/edge/inner境界、readOnly/recognition lock、keyboard/pointer drag、commit/cancel、merge/clear/recut/split/recognizeへのコマンド接続を確認。
- NewChunkのemptyGaps/firstSpan/movedEdge、create/recognize/type-in、waiting/recognizing/result wait/made判定、blocked時のdraft破棄、Escape/keyboard/pointer captureを確認。
- TimelineTrimのkeptSpan/movedSpan/trimTarget、drag/key/blur/commit/cancel、TrimBarのCSS HighlightとDOM属性cleanup、TrimSaveDialogのsave/saveAs/continue確認UIを追跡。
- useRangeQueueのwaiting/sent/accepted/started、busy/blocked、結果待ち、takeBack、最新callback参照を確認。useFollowPlaybackのsubscription/glide/resize/away/held/cleanupを確認。
- Timeline API refの同期代入とコールバックの最新値、unmount cleanup、keyboard context/ARIA/CSS reduced-motionを確認。

### 2回目: 境界値・重複/非同期・性能・異常系

- **RES-P2-024候補**: `timelineView.ts::visibleRange` は二分探索で `segments[mid].end < from` を判定し、「endも単調」とコメントに置く。しかしUI側の`bandLanes`とテストは重なる発話をサポートし、segmentsのstart順だけではend単調性を保証しない。ネストする区間 [0,100], [10,20] に対してfrom=50ではmid側end=20によりloが末尾へ進み、[0,100]を含むにもかかわらず空範囲を返す。Timelineの仮想描画から長い発話帯が消え、segmentAtTimeも誤ったindexへ進む。契約/生成元にend単調性保証が存在するか確認が必要。
- **RES-P2-025候補**: `useTimelineEdit.commit` は境界移動callbackをawaitした後、成功時に無条件で`place(position)`と`release()`を行う。await中にTab/境界移動で次のgripをholdすると、先行commitの成功応答が後から新しいgrip/toを解除し、カーソルも旧positionへ戻す。generation/tokenまたはcommit中の操作制御がなく、非同期完了順でユーザーの新しい編集状態が消える。
- useRangeQueueはonSend promise中のsent id照合で古い応答による新しいsentの直接上書きを避ける。一方takeBack/blocked/total変更中にbackend operation自体を中断する保証はhook内に無く、caller側の取消契約/実機確認が必要。hook内のonDoneはtimer時点のlatest segmentsを参照するため、recognition completionとdocument publicationの遅延がRESULT_WAITを超えると空結果扱いになりうる。実際のbusy/segments更新順をcallerと合わせて確認するテストを要するが、今回は新規P2に昇格するだけの証拠はない。
- useNewChunkのsendはdraftをwaitingへ変更してからonCreateをawaitする。cancel/blocked/音声差し替えがawait中に発生した際のbackend operationとUI callbackの関係を確認。draftが消えた後のproblem応答はfunctional updateでnullを維持し、消えたUIを復活させない。作成成功後のmade検出/onCreatedはsegments反映に依存するため、遅延反映のintegration testが必要。
- Timeline drag pointer capture、Shift選択、pointercancel、setTimeoutによるdragMoved reset、external scroll eventのqueueMicrotask、ResizeObserver cleanupを確認。useFollowPlaybackはsubscription/observer/listener/glide cleanupあり。window listenerやtimerの残留を示す根拠は確認しない。
- TrimBarはsegmentIdをCSS.escapeし、CSS Highlightとdata-trimmed属性をcleanupする。複数TrimBar同時mountやHighlight API未対応ブラウザのfallbackはintegration/browser確認事項。現状の通常single-instance contractで新規データ破損は立証されない。
- `emptyGaps`は呼び出しごとにsegmentsをtoSortedするため、open/move中の大規模documentでは繰り返しsortのコストがある。ただし操作頻度とデータ規模の測定が無くP3候補。visibleRangeの誤探索のほうが先に解消すべき。
- Timeline CSSのscrollbar hiding、fixed/absolute guide/time、compact breakpoint、band half lane、focus-visible、reduced-motionを静的確認。レイアウト・pointer/touch/IMEのブラウザ実行は未実施。

### 3回目: counterexample・反証・test gap

- **RES-P2-024を確定**。根拠: `visibleRange`の二分探索はendの単調増加を前提にするが、重複発話が許容されるデータ経路に対してその前提を検証/強制していない。
  - Counterexample: start順のsegments=[{start:0,end:100},{start:10,end:20}]、query [from=50,to=60]。mid=1のend=20<50でlo=2となり、返却[2,2]。本来index0は50〜60に重なるため[0,1]相当を含める必要がある。
  - 影響: Timelineの表示範囲から長い/ネストした発話帯が抜ける。segmentAtTimeはvisibleRangeのfirstをそのまま採用するため、クリック位置を含む発話を取り違える。重複発話を左右2列に分けるbandLanesがあるため、overlapは単なる理論上の入力ではない。
  - 既存testはendが単調なsegsだけを使い、bandLanes overlap testはvisibleRangeへ同じnested dataを渡していない。nested/partial overlapとquery境界を追加し、start順だけを前提にした正しい探索（prefix max end等）またはend単調性のドメイン保証を明示すべき。
- **RES-P2-025を確定**。根拠: `TimelineEdit.tsx::commit`はawait後の成功分岐で無条件にcaretを移しreleaseする。待機中に別gripをholdする経路は同hookのrunBoundary(go)から利用可能。
  - Counterexample: grip AをEnterでcommitし`onMoveEdge(A)`がpending。応答前にTabでgrip Bへ移動しhold(B)してtoを変更。Aのpromiseが成功すると、古いcommitがplace(A.position)/release()を実行し、Bのgripとdraftが消える。
  - 影響: 非同期boundary operationの間に行った次の境界選択/編集が失われる。旧結果が新状態を上書きする競合。操作のデータそのものが誤更新されるとは立証されないが、編集状態を消失させるためP2。
  - 修正方向: commitごとのgeneration/tokenとgrip identityを記録し、応答時に同じcommit generation/同じgripが現在も有効な場合だけUI stateを更新する。代替としてpending中のboundary操作を明示的にdisable/queueし、応答後に次操作を許可する。A/Bのdeferred promiseを使うcomponent hook testが必要。
- RES-P2-024とは独立に、`followTarget`はstartedIndexで最後に始まったsegmentを選ぶ設計。overlap時の再生追従とvisibleRangeの描画対象の整合を確認する必要があるが、仕様が「開始時刻が最後のsegment」を明示しているため新規findingにしない。
- `TimelineTrim.onBlur=commit`とpointerUpの重複commitはdraftRefを先にnullへ更新するため二重送信しない。blocked effectはdraftを解除し、keyboard moveもblocked時returnする。
- `useNewChunk`はcreate中のdraftをwaitingにしてUI操作を隠す。cancel後のpromise resultはdraft nullを保つ。作成backend処理自体をcancelできない点はAPI契約上の制約で、誤ってキャンセル成功を表示していない。
- Tests statically inspected: timelineView tests cover monotonic visibleRange only, simple overlap lane examples but not nested overlap; timelineEdit tests cover pure caret/grip functions but not asynchronous hook commit races; newChunk tests cover pure gap/span logic but not React lifecycle/deferred create; trim tests cover pure sample bounds but not pointer/blur/blocked lifecycle. No dedicated Timeline/TimelineEdit/TimelineTrim/NewChunk component integration test was found in these paths.
- False-positive review: no additional P0/P1. The two P2 findings are distinct from earlier RES-P2-021..023 grapheme findings. Other concerns remain test/measurement follow-ups rather than confirmed defects. Tests were statically inspected only; Vitest, React DOM, browser pointer, ResizeObserver, CSS Highlight, and playback integration were not run.

### Batch 48 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Timeline rendering/virtual range | nested overlap can be omitted | RES-P2-024: correct range search or enforce invariant |
| Timeline editing async commit | stale promise can clear newer grip | RES-P2-025: generation guard or serialize pending edits |
| NewChunk lifecycle | draft and async create/result path traced | deferred create/cancel/late publication integration tests |
| Range recognition queue | id guard, busy/blocked, takeBack traced | verify backend cancel and delayed publication contract |
| Trim UI/save warning | bounds and cleanup statically checked | browser/CSS Highlight fallback and pointer lifecycle tests |
| Playback follow/scroll/zoom | subscription, glide, observer and listener cleanup traced | browser scroll/resize/playback integration tests |
| Helper algorithms | sample/time conversion, gap and boundary limits reviewed | nested-overlap and adversarial ordering tests |

**結論:** Timeline本体・編集・新規チャンク・trim・再生追従・range queue・関連helper/test/CSSを3 passで静的レビュー。RES-P2-024（visibleRangeのend単調性前提がoverlap segmentで破綻）とRES-P2-025（TimelineEdit.commitの遅延成功が新しいgrip stateを消す）を追加。新規P0/P1なし。コード修正なし。テスト未実行。mainへのマージなし。次バッチはTimeline関連の親画面/コマンド接続、trim save/restore commandsと関連backend bridgeへ進み、同じく3 passでレビューする。
## Batch 49: Trim save orchestration・MainEditor/AppShell command integration

### 対象ファイル・範囲

- apps/desktop/src/app/MainEditor.tsx (1,851 lines): trimBlocked/trimCommands、Timeline props/handlers、runAfterDrafts、openExport、menu/shortcut wiring、TrimBar integrationを重点レビュー。
- apps/desktop/src/app/AppShell.tsx (1,043 lines): confirmTrim、chooseSaveAsPath、settleTrim、trimWaiters、saveThenClose/close dialog、MainEditor settleTrim injectionを重点レビュー。
- apps/desktop/src/app/trimCommands.ts (54 lines)
- apps/desktop/src/app/trimSave.ts (45 lines)
- apps/desktop/src/app/trimSave.test.ts (53 lines)
- apps/desktop/src/app/saveFlow.ts (22 lines), closeFlow.ts (173 lines), closeFlow.test.ts (211 lines)
- apps/desktop/src/app/windowStatus.ts (selected helper functions)
- apps/desktop/src/components/TrimSaveDialog.tsx (45 lines), CommandMenu.tsx (trim item wiring)
- crates/app-core/src/project.rs (read-only rejection, saving rejection, begin_save selected ranges)
- apps/desktop/src/backend/mock/MockBackend.ts (TrimAudio dispatch/read-only gate selected ranges)
- docs/ui-state-contract.md (v0.56 trim/save contract)

### 1回目: ユーザー操作・コマンド接続・永続化契約

- MainEditorのtrimBlocked計算（readOnly/recording/asrRunning/saving/noAudio）、trimCommands生成、Timeline onTrim、本文CommandMenuのtrimBefore/trimAfter/cancelTrim、shortcut dispatchを追跡。
- trimCommands.runTrimはblocked確認→draft commit→caret取得→locateText→latestDocument取得→movedSpan→trimTarget→TrimAudioの順。trimToはdraft commit後にTrimAudioを実行。caretの非同期取得中にdocumentが変わった場合も、最新DocumentViewから境界を計算することを確認。
- StartRecognitionはrunAfterDrafts内でsettleTrimをawait。openExportもcommitDrafts後にsettleTrimをawaitしてExportDialogを開く。Timeline/Editorの認識queueとtrimBlockedの役割を確認。
- AppShell confirmTrimはsave/saveAs/continue目的の確認promiseを生成。chooseSaveAsPathは先にsaveAs確認し、選択先が同じファイルならsave確認を追加。Windowsの大文字小文字・slash・extended UNC path比較、Linux等のcase-sensitive pathを確認。
- settleTrimはcontinue確認後にrunSaveFlowを呼び、before statusを保存し、trimが消えるか今回のsave failureになるまでtrimWaitersで待つ。trimSaveResult/saveFailedSinceの参照差分と状態遷移を確認。
- close dialogはtrimmed && canSaveBeforeClose時にbody3の不可逆trim warningを追加する。saveThenCloseのsave callbackはrunSaveFlowを使うが、利用者がclose dialogで保存を明示確認する導線であることを確認。
- Core契約ではTrimAudioは録音中/利用者開始認識中にLocked、保存中の編集はsaving_rejection、read-onlyではTrimAudioを拒否。begin_saveはtrim spanから音声/文書を切り詰めたsnapshotを作り、trimmed save後にhistoryをresetすることを確認。

### 2回目: 非同期順序・キャンセル・エラー・状態遷移

- trimWaitersはstatus/document trim更新ごとにsettleTrimWaitersを実行し、今回のsave failureまたはtrim消失でresolve。before statusを使うため、過去のfailed状態だけで今回のsaveを失敗扱いしない。trimSave.testのdirty/saving/failed/unchanged state testを確認。
- saveAsはpath選択後にSaveAsを送る。currentPathとのsamePathがtrueの場合のみ上書き確認を再要求。cancel path/confirmation falseはnullへ収束し、SaveAsを送らない。
- closeFlow.saveThenCloseは録音停止・最後の認識待ち・save・saved/failed待ちを行い、保存失敗やSaveLocationRequired cancelでcloseしない。closeFlow.testの録音停止、recognition completion、retry save、timeout、failure、cancelを確認。
- MainEditorのrunTrimは初回draft commit後、caretPosition/locateTextをawaitし、trimTo内でもdraft commitする。二度目のcommitはcaret lookup中に追加された入力をTrimAudio前にflushするための再確認であり、単純な不要重複とは断定しない。
- trimCommandsがawait中にblocked条件が変化してもUI側の初回checkだけでは防げない経路を検討。ただしCore側にread-only/saving/recording/recognition gateがあり、状態遷移後のTrimAudioは拒否される。エラー通知/操作中のUIフィードバックは別途integration test対象で、新規P2にしない。
- confirmTrimが複数要求を受けた場合は既存resolverをfalseにして新しいpurposeを表示する設計。modal open中のdocument close/switch、同一tick複数request、unmount時のresolver完了は専用testがない。通常のmodal/close guardをcross-checkし、現状は実際の未解決promise経路を確定できないためP2にしない。
- trimWaitersのstatus eventとDocumentSnapshotの順序を確認。Core save completionがtrimmed snapshotを反映し、trimが消えた状態がsave successの根拠となる。保存中はCoreが文書編集を拒否するため、別trim操作が同じsave snapshotへ混入する競合は成立しない。
- trimSaveResultはtrimmed=falseならtrueを返す。これは保存対象のtrim自体がなくなった場合に続行可とする設計であり、通常はtrimmed snapshot publication後にfalseとなる。trim取消とsave failureの同時競合はCore saving lockで抑止される。
- closeReasons dialogはtrimmed && canSaveBeforeClose時にbody3を追加し、保存操作前に不可逆性を明示する。saveThenCloseがonSaveのconfirmTrimを直接呼ばない点だけを見てwarning漏れと誤判定しない。

### 3回目: counterexample・false positive・test gap

- **新規P0/P1/P2なし**。TrimAudioの永続化前の警告は、通常Save/SaveAs/continueではconfirmTrim経由、closeではclose dialog body3経由で存在する。SaveAsで現在のファイルを選んだ場合の再確認もsamePath testで担保。
- Core begin_saveはtrim snapshotを作り、trimmed flagをSaveJobに記録。成功時にtrimmed document snapshotへ移る契約を確認。read-only/saving/recording gateもcross-checkし、UI側のasync stale callbackだけで禁止操作が実行される根拠はない。
- trimSave.testはWindows drive/UNC extended path、case/slash正規化、Linux path case sensitivity、SaveAs cancel、二段確認、過去failed状態をカバー。closeFlow.testはsave failure/cancel/timeoutをカバー。ただしAppShellのconfirmTrim/trimWaitersとMainEditor/Timelineの連携はcomponent/integration test未確認。
- Test gap: confirmTrimの同時要求/ドキュメント切替、settleTrimのsave success/failure/trim cancellation event ordering、close dialogでtrim warningが必ず表示されること、StartRecognition/ExportAudioのtrim settle gate、caret lookup中にdraftが増えた場合のflush、backend rejectionの通知を統合テストで追加。
- False-positive review: close save pathがrunSaveを直接使うのはwarningを迂回しているように見えるが、close confirmation bodyにはtrimmed && canSaveBeforeCloseで不可逆警告が明示される。Core save/trim contractと合わせて警告欠落には該当しない。trimToがblockedを再確認しない経路もCore gateで拒否されるためデータ破損は立証されない。
- 静的レビューのみ。Vitest/React Testing Library、Tauri/Native save、OS file picker、実ファイル上書き/復旧、Core save actorの故障注入は実行していない。

### Batch 49 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Timeline/CommandMenu trim entry points | trimBlockedとcommand routingを確認 | blocked transition/error UX integration test |
| TrimAudio command | latest document/caret mappingとCore rejectionを確認 | asynchronous caret lookup integration test |
| Save/SaveAs confirmation | warning、same-path detection、cancel pathを確認 | confirmTrim concurrency/modal lifecycle tests |
| Continue before recognition/export | settleTrim gateとwaiter stateを確認 | AppShell end-to-end status/document event order test |
| Close/save flow | trim warningをclose dialogに表示、failure/cancelでcloseしない | close dialog trim warning assertion |
| Core persistence | trim snapshot、history reset、save lock/read-only gateを確認 | native save failure/restore integration test |

**結論:** MainEditor/AppShellのtrim command wiring、TrimSaveDialog、trimSave/saveFlow/closeFlow、関連テスト、Core save/read-only gateを3 passでcross-review。新規P0/P1/P2なし。RES-P2-024/025を再確認し重複追加なし。コード修正なし。テスト未実行。mainへのマージなし。次はMainEditorのTimeline/Transcript/Playback/keyboard command integrationの残りと、export/save/audio command境界を次バッチに分けてレビューする。
## Batch 50: Export・Playback・SelectionLoop・CaretTime・keyboard edge commands

### 対象ファイル

- apps/desktop/src/app/exportCommands.ts (159 lines)
- apps/desktop/src/app/usePlaybackCommands.ts (233 lines)
- apps/desktop/src/app/useChunkEdgeKeys.ts (56 lines)
- apps/desktop/src/app/playbackMode.ts (48 lines)
- apps/desktop/src/app/useSelectionLoop.ts (189 lines)
- apps/desktop/src/app/caretTime.ts (98 lines)
- apps/desktop/src/app/useSelectionLoop.test.ts (35 lines)
- apps/desktop/src/app/playbackMode.test.ts (41 lines)
- apps/desktop/src/app/transcriptExport.test.ts (278 lines)
- apps/desktop/src/app/download.ts (13 lines)
- apps/desktop/src/components/ExportDialog.tsx (133 lines)
- Integration cross-check: MainEditor exportCommands wiring, openExport/settleTrim, playback command callbacks; prior batch's Timeline/overlap contract.

### 1回目: 契約・データフロー・状態管理

- exportCommands.writeOutのnative backend writeFile/OS pickerとbrowser download fallback、error notification、history CSV、transcript formats、audio export commandを追跡。
- exportTranscript/currentDocument/copyAll/copyWithSpeakers/copySegmentsのdoc source、speaker map、sample rate、metadata、subtitle preference、selection filteringを確認。
- ExportDialogのformat list、AAC availability、audioAvailable/asksPath、segmentCount、paragraph-like optionsとconfirm callbackを確認。
- usePlaybackCommandsのplayFromSegment/resumePlayback/playFromCaret/toggleLoopFromCaret/playOn/seekTo/seekBy/setLoopPoint/rate/volume/loop cyclingを追跡。loop modeとplayback modeの分離、Core command sequenceとrejection handlingを確認。
- useSelectionLoopのselectionchange debounce、activeElement scope、grapheme-safe TextSpan、spanTimes/locateText、applied/placed/pressed refs、A-B release/placement、playing中の選択更新を追跡。
- caretTime storeのuseSyncExternalStore、selectionchange RAF、LocateText event matching、document refresh、dirty input suppression、listener/frame cleanupを確認。
- useChunkEdgeKeysのmodifier release/escape/window blur、latest actions ref、moving guard、event capture/bubblingとcleanupを確認。

### 2回目: 失敗・非同期・境界・性能

- **RES-P2-026候補**: exportCommands.currentDocumentはcommitDrafts()をawaitするが戻り値を検査しない。MainEditorのcommitDraftsはPromise<boolean>で、falseは「入力を文書へ確定できなかった」を意味する。falseでもlatestDocument.currentを返すため、copyAll/copyWithSpeakers/copySegments/exportTranscriptは未確定入力を含まない古いDocumentViewから出力を続行する。commitDraftsがPromise<unknown>型で契約を隠している。
- **RES-P2-027候補**: useSelectionLoop.evaluateはspanTimesのawait後にapplied.current===keyを検査するが、その後のSetLoopPointsをawaitした後はkey/generationを再検査せずplaced.currentを設定しSetLoop(range)/Seekを実行する。AのSetLoopPointsがpending中にBへ選択変更されBのevaluateが進んでも、Aの遅延応答がBのloop selectionを上書きする可能性。
- **RES-P2-028候補**: playbackMode.segmentAtも二分探索でsegments[mid].endとpositionを比較する。start順だけではend単調性が保証されず、nested overlap [0,100],[10,20],[30,40]のposition=50ではmid=1のend20から右へ進み、index0の包含区間を見落としてnullを返す。resumePlayback/seekToでsegment loop対象を誤る可能性。
- usePlaybackCommands.resumePlaybackはbefore=session.playbackをawait前に捕捉し、SetLoopSegment等の後にbefore.cueを参照する。途中で再生位置/モードが変化した場合に古いcueをseekする競合候補だが、backend commandの直列化とユーザー操作のタイミングを確認できず、新規P2にしない。
- useSelectionLoop.placeもSetLoopPoints/SetLoop/Seekを順にawaitする。複数placeが重なった場合の順序制御はないが、RES-P2-027のstale async loop placementに含める。
- locateTextはTextLocated eventまたはinvoke rejectionでresolveする。invoke accepted後に対応eventが届かない異常系ではPromiseがpendingのままになるが、backend event contract違反時の症状であり、今回の静的根拠だけではP2に昇格しない。
- downloadBytesはBlob dataをsliceしてURLを作り、anchor click後1秒でrevokeする。large exportsのcopy cost/URL lifecycleは確認したが、ブラウザ実行/メモリ計測なしに性能findingへ昇格しない。
- useChunkEdgeKeysはmodifier release時のWebKit event差異を考慮し、key itselfを除外してmodifier判定。window blurはcommitを行う仕様。listener cleanupとlatest action refを確認し、新規findingなし。

### 3回目: counterexample・反証・test gap

- **RES-P2-026を確定**。根拠: MainEditor.commitDraftsの明示契約はPromise<boolean>でfalseが失敗。exportCommands.currentDocumentはawaitだけで結果を捨てる。
  - Counterexample: ユーザーがTranscriptに未確定入力を持つ。commitDraftsRef.current()がfalseを返す（validation/revision conflict/確定拒否）。exportCommands.currentDocumentは最新DocumentViewを返し、copyAllやexportTranscriptは成功通知/出力を行うが、入力中の文字は含まれない。
  - 影響: コピー/テキスト書き出しが欠落内容で成功する。プロジェクト原本を破壊しないが、出力内容の欠落をユーザーが気付きにくいためP2。
  - 修正方向: commitDraftsの型をPromise<boolean>へ狭め、falseならnull/失敗結果を返してcopy/exportを中断し、ユーザーに入力確定失敗を通知する。commitDraftsが拒否/throwした場合も出力へ進まない。false/throwの各テストを追加。
- **RES-P2-027を確定**。根拠: evaluateはLocateText後にkeyを検査するが、SetLoopPoints後の非同期境界で同じ検査がない。
  - Counterexample: selection Aでevaluateを開始しspanTimesが終わる。AのSetLoopPointsがpendingの間にselection Bが発生し、Bのevaluateがapplied.currentをB keyへ更新してSetLoopPointsを送る。Aのpromiseが後からresolveすると、A側はB keyへの変更を検査せずplaced=A、SetLoop(range)、Seek(A.a)を実行し、Bの選択を上書きする。
  - 影響: 選択した範囲と実際のA-B再生範囲が一致しなくなり、再生開始位置も古い範囲へ戻る。複数placeの競合も同一クラス。
  - 修正方向: evaluation generation/request tokenを増分し、各await後に現行tokenを確認。stale resultではplaced/loop mode/seekを更新しない。deferred SetLoopPointsを使うhook integration testを追加。
- **RES-P2-028を確定**。根拠: segmentAtはstart順の配列を受け取るがend単調性の前提を検証しない。Timelineでoverlap bandsを扱うことはBatch 48で確認済み。
  - Counterexample: segments=[{start:0,end:100},{start:10,end:20},{start:30,end:40}]、position=50。binary search mid=1/end20で右へ、mid=2/end40で右へ進みnull。index0の区間はpositionを含む。
  - 影響: playbackMode=segmentの再生中にseekしたとき、包含する発話のloop segment更新が行われない。resumePlaybackでもcueが含まれる発話を特定できない。
  - 修正方向: overlapを許すならprefix-max-end等の検索へ変更し、同時発話時の優先規則を定義。非重複/端点半開区間の契約が本当に保証されるなら型/validation/testで明示する。
- Existing tests: playbackMode.testはend単調・非重複の3 segmentsだけを使用。useSelectionLoop.testはpure spanTimes/isWholeTextだけで、hook async raceを検証しない。exportCommands/currentDocument/commitDrafts falseのテストは対象ディレクトリに見当たらず、transcriptExport.testは純粋なformatting tests中心。useChunkEdgeKeysにもbrowser keyup/blur integration testは見当たらない。
- False-positive review: currentDocumentが最新DocumentViewを参照するだけでは、failed draft commitを補えない。SetLoopPoints accepted後のselection changeはapplied key guardがあるものの、SetLoopPoints完了後に古い結果が状態を更新するため競合は残る。segmentAtのnested overlap counterexampleはTimelineで重複発話を扱うデータモデルと整合する。
- 新規P0/P1なし。Vitest/React hook/browser playback/clipboard/native file writeは未実行。

### Batch 50 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Export/copy draft consistency | commitDrafts falseを無視 | RES-P2-026: abort export/copy and notify |
| SelectionLoop async consistency | stale A-B response can overwrite newer selection | RES-P2-027: generation guard and deferred hook tests |
| Playback segment lookup | nested overlap can be missed | RES-P2-028: overlap-safe lookup or enforce invariant |
| Playback command sequence | awaits and captured state traced | stale cue interleaving tests/serialization review |
| CaretTime/LocateText | request matching and cleanup traced | missing event/timeout integration test |
| Chunk edge keyboard | keyup/escape/blur cleanup traced | browser keyup/blur test |
| Export format/download | format pipeline and fallback traced | large export memory/browser download tests |

**結論:** Export/copy、Playback command、selection loop、caret time、chunk edge keyboard、ExportDialog、関連testsを3 passで静的レビュー。RES-P2-026（draft commit失敗を無視して古い内容を出力）、RES-P2-027（非同期A-B選択のstale response競合）、RES-P2-028（nested overlapでsegmentAtが対象発話を見失う）を追加。新規P0/P1なし。コード修正なし。テスト未実行。mainへのマージなし。次はMainEditorのkeyboard shortcuts/command dispatch、segmentCommands、export audio/core boundaryを分割してレビューする。

## Batch 51: Keyboard shortcut model・Space/IME handling・segment command menu

### 対象ファイル

- apps/desktop/src/app/keyboardShortcuts.ts (1,097 lines)
- apps/desktop/src/app/keyboardShortcuts.test.ts (265 lines)
- apps/desktop/src/app/editKeyPolicy.ts (191 lines)
- apps/desktop/src/app/editKeyPolicy.test.ts (324 lines)
- apps/desktop/src/app/spaceKey.ts (170 lines)
- apps/desktop/src/app/spaceKey.test.ts (verified source/test contents)
- apps/desktop/src/app/useSpaceKey.ts (212 lines)
- apps/desktop/src/app/segmentCommands.ts (86 lines)
- apps/desktop/src/app/segmentCommands.test.ts (24 lines)
- apps/desktop/src/app/editorCommands.ts (168 lines)
- apps/desktop/src/app/editorCommands.test.ts (55 lines)
- apps/desktop/src/app/shortcutHints.tsx (37 lines)
- apps/desktop/src/app/shortcutHints.test.ts (22 lines)
- apps/desktop/src/components/menuCommands.ts (30 lines)
- apps/desktop/src/components/EditorCommandMenu.tsx (258 lines)
- apps/desktop/src/components/CommandMenu.tsx (902 lines)
- Integration cross-check: MainEditor commandsRef, runShortcut, useSpaceKey callback routing, timeline command ownership.

### 1回目: キー割当・状態機械・コマンド経路

- SHORTCUT_ACTIONS/TimelineAction/BoundaryAction/ShortcutWhen、defaults、categories、FIXED_SHORTCUTS、RESERVED、EDIT_KEYS、CTRL_EDIT_KEYSを追跡。
- comboFromEventのMac Meta→Ctrl正規化、Alt+physical key、Linux WebKit Shift+Tab、NFKC、SpaceKeyとの接続を確認。
- resolveBindings/overridesFrom/bindingProblem/assignKey/clashingKeys/tableOf/shortcutActionOfの保存・重複・既定更新・dispatch contractを追跡。binding scopeのoverlaps(app/editor/text/caret/range/timeline/boundary)とkey collision判定を確認。
- isTypingTarget/isCleanSegmentTarget/isRedoableTarget/isBrowserKey/isCommandCombo/REPEATABLEのevent routing条件を確認。
- editKeyPolicy.decideEditKeyのwindow/transcript-capture/transcript-body/segment surface、IME composing/229、readOnly、structure edit suppression、caret move/vertical/cross-segment/join/shortcut dispatchを確認。
- SpaceKeyのsince/combined/shifted/fromIme/down state、tap threshold、keyDown/keyUp/imeBlank/reset、Shift+Space blank、combo repeat、modifier orderingを確認。
- useSpaceKeyのglobal capture listener、popup/key-capture suppression、park/unpark selection、IME blank prevention/cleanup, held ref, late input timer, blur reset, latest callbacksを追跡。
- segmentCommandsのtargets/recognitionLocks/adjacency/copy grouping、EditorCommandMenu→CommandMenu callback、readOnly/noAudio/locked/trimBlocked disabled state、menu quick layout/side items/player commands、shortcut tooltip bindingを確認。

### 2回目: 異常系・競合・キー衝突・IME・境界

- resolveBindingsは既定とoverrideを合成後、fixed/typing/browser keyを除外し、変更されたactionとのcollisionを反映。assignKeyはtaken actionから同じkeyを除外する。既定shortcut全件に同時有効scopeのcollisionがないtestと、同時に効かないscopeで同一keyを許すtestを確認。
- bindingProblemはreserved keys、Space in text/timeline、plain typing chars、edit/navigation keys、same-scope conflictsを拒否。Ctrl+Arrow/Alt+key/Timeline scopeの例外とcollision tableを確認。
- keyboardShortcutsの物理Alt key、AltGraph/IME、Mac Option、NFKC、unknown key、shortcut action dispatchを確認。設定値が壊れた場合のunknown action/unknown key/duplicate layout handlingを確認。
- SpaceKeyはIMEがSpaceをProcess/Unidentifiedで通知するケースを扱い、imeBlankのtimestamp windowとfromIme repeat抑止、Shift+Space+vertical combo、Space/key release order、window resetを確認。
- useSpaceKeyのparkはselectionPointsを保存してbodyへfocus、unpark時はbodyがactiveの場合だけrestoreし、別の所へ移動したfocusを奪わない。beforeinput/compositionendはpreventDefault失敗時のみblank cleanupを行う。listener/timer cleanupを確認。
- editKeyPolicyはcomposition/229とreadOnlyを先に抑止し、transcript-bodyの矢印はfocus-text、segment surfaceではShift+矢印を選択伸長、range中のcross-segment joinを抑止。Ctrl+Backspace/Delete、Home/End、PageUp/Downの境界条件を確認。
- CommandMenuはreadOnly/noTarget/noAudio/lockedを使ってedit/rerecognition/trim/speaker actionsをdisable。EditorCommandMenuのsegmentCommands callbacksはMainEditorから渡されたrunAfterDrafts/session command wrapperを経由することを確認。
- segmentCommands.reRecognize/reRecognizeChunksは対象をdocument orderで抽出し、chunk IDsをSetで重複排除。cancelReRecognitionは対象を含む最初のactive lockを選ぶ。複数lock時の一括cancel仕様は確認できないが、単一job lockが一般的なUI経路であり、新規P2にしない。
- nearestSuggestionはUTF-16 caret codeUnitからgrapheme prefix lengthへ変換してsuggestion distanceを算出。grapheme途中のcodeUnitに対するUI挙動は既存のselection validationに依存するため、候補選択の軽微な精度問題をP3候補として残し、P2にしない。
- MainEditor useSpaceKey onComboはSpace+Escapeをchunk edge cancelに専用dispatchし、その他をshortcutActionOfへ渡す。Space releaseはcommitChunkEdge。global commandsRefはmodal guard後にdecideEditKey/shortcutActionFromEventを通し、Timeline固有キーはTimeline側のsurface handlerが受ける構成を確認。

### 3回目: counterexample・false positive・test gap

- 新規P0/P1/P2なし。既定key collision test、same-key disjoint scope test、custom key swap、fixed OS key、IME Process/Unidentified、Shift+Space、Space release order、composition/readOnly suppressionを確認。
- False-positive review: CommandMenuのrerecognize disabled条件はreadOnly/noAudio/lockedを含み、EditorCommandMenuのsegmentCommands.reRecognize自体に同じguardが無くても、disabled item経由の通常UIでは起動しない。shortcut dispatch側はMainEditorのonSegments callbackでrecognizeBlockを確認する。Core command guardもあるため新規の無防備実行としない。
- resolveBindingsの同時に効く2つのuser overridesが同じkeyを持つ場合、両方を残してshortcutActionOfのdefinition orderで先頭を選ぶケースを検討。設定UIのassignKeyはtaken actionを除外し、bindingProblem/clashingKeysはcollisionを表示する。imported config conflictの自動修復は別仕様で、今回のコードから意図しない通常ユーザー経路を確定できないためP2にしない。
- useSpaceKeyのcleanupはheldRef.currentを明示falseにしないが、hookとheldRefはMainEditorの同じlifecycleで所有され、unmount後に操作継続する参照先を確認できない。別mountで同じrefを再利用する根拠がないためfindingにしない。
- Test gap: CommandMenu/EditorCommandMenuのdisabled/run integration、複数recognitionLocks cancel、imported conflicting overridesのUX、Windows/macOS/Linux native IME/browser key event、Space hold中のwindow blur/unmount、key capture設定画面の実機テストを追加。
- Existing tests are mostly pure logic. React key listener/IME composition/selection restore/command menu keyboard navigation/OS browser default interception were not run in a real browser. Vitest was not run in this review.
- No source changes, no P0/P1/P2 added. RES-P2-026..028 remain separate Batch 50 findings; no duplicate registration.

### Batch 51 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Shortcut definitions/collision model | defaults, override, scope and collision traced | imported conflicting override UX test |
| Edit key policy | composition/readOnly/navigation boundaries reviewed | browser/IME component tests |
| Space/IME state machine | hold/tap/combo/release and cleanup traced | cross-OS IME event verification |
| Command menu/segment commands | target filters, locks, callbacks and disabled states traced | multi-lock cancel semantics/integration tests |
| Menu layout/shortcut hints | saved choices and dynamic labels reviewed | UI settings persistence integration |
| MainEditor dispatch | global vs timeline vs boundary routing traced | browser end-to-end keyboard tests |

**結論:** Keyboard shortcut定義/設定/衝突検出、editKeyPolicy、SpaceKey/IME、useSpaceKey、segmentCommands、CommandMenu/EditorCommandMenu、関連テストを3 passで静的レビュー。新規P0/P1/P2なし。Batch 50のRES-P2-026〜028を重複登録せず維持。コード修正なし。テスト未実行。mainへのマージなし。次はexport audioのCore/actor/backend経路とMainEditorの残りcommand dispatch、speaker/voiceprint actionsを分けてレビューする。
## Batch 52: Audio export actor・VDoc encoder・Tauri export file boundary

### 対象ファイル・範囲

- crates/app-core/src/actor/audio_export.rs (216 lines)
- crates/app-core/src/replacing.rs (321 lines)
- crates/vdoc/src/encode.rs (371 lines)
- apps/desktop/src-tauri/src/export_file.rs (357 lines)
- apps/desktop/src/backend/tauriBackend.ts (250 lines)
- apps/desktop/src/backend/tauriBackend.test.ts (68 lines)
- crates/app-core/src/actor.rs (1,484 lines): ExportAudio dispatch, AudioExported message, actor lifecycle and worker ownership selected ranges
- crates/app-core/src/actor/shutdown.rs (779 lines): shutdown drain/join and unfinished worker tracking selected ranges
- apps/desktop/src-tauri/src/lib.rs (1,130 lines): choose_paths/export grant/write_export_file/handler registration selected ranges
- apps/desktop/src/app/exportCommands.ts (159 lines), StatusBar.tsx (268 lines), MainEditor.tsx (audio export dialog wiring) cross-check
- Related vdoc audio source and format tests inside encode.rs/audio_export.rs.

### 1回目: command flow・data ownership・file write contract

- ExportDialog→exportCommands.exportTranscript→askExportPath→Backend.writeFile/ExportAudio→Tauri invoke/Core actor→VDoc encoder→atomic replacement→CoreEvent Notice/StatusBar resultの経路を追跡。
- Actor::export_audioのsingle-flight flag、recording/trim rejection、audio source clone、format feature gate、worker spawn、AudioExported mailbox、success/failure Noticeを確認。
- Tauri choose_pathsはexportFile dialogで選ばれたpathをExportGrantsへ追加。write_export_fileはraw IPC bodyとencoded path headerを検査し、grantを一度だけ消費してwrite_atomically_in_parentへ渡す。
- ExportGrantsはabsolute path/file name/parent canonicalizeを要求し、exact path + canonical parentを保存。write_atomically_in_parentはparent canonicalize、selected parent一致、target symlink/directory拒否、unique create_new temp、write_all/sync_all、parent再canonicalize、rename、failure cleanupを確認。
- app-core replacing::Tempはcreate_newのunique temp、opened file identity (same_file::Handle)、sync前のfile identity、replace後のcleanup ownershipを確認。Windows AAC writerがtemp pathを再openするケースのidentity確認も追跡。
- VDoc export_audioはsame_formatならcopy_original、WAV/FLAC/MP3/AAC encoder、AAC native path、sample rate/channel conversion、BufWriter flushを確認。既存Batch 27のsame_format extension-only findingをcross-check。
- MainEditor audioAvailable/recording/AAC platform gating、session.run rejectionがlastResultへ反映されStatusBarで表示されることを確認。AudioExported success/failure NoticeもCore event streamで表示される。

### 2回目: failure・concurrency・durability・security

- Actor single-flight: actor message処理は直列で、thread spawn成功後にaudio_exporting=trueをセットし、AudioExported messageはexecute return後に処理されるため、極短時間worker完了でもflag false raceは成立しない。2本目はLockedで拒否。
- Audio export workerはaudio source cloneを保持し、actor mailboxへ完了を送る。shutdown時のworker JoinHandleは保持されず、shutdown drainはsave_workers/journal/recording等を待つがaudio_exporting workerはjoin対象でない。これは既存RES-P3-004（Audio Export worker shutdown lifecycle）の根拠を再確認。
- replace_withは書き込み前にunique tempをcreate_newし、途中失敗時は元targetを維持し、自分のtempだけをidentity確認後に削除。並行書き込みはtempが分離し、rename結果は1つの完全ファイルになる。replace targetのsymlink/parent path behaviorを確認。
- Tauri ExportGrantsはone-shot exact path authorization。parent symlink retarget before take/after takeのテストがあり、canonical parent mismatchで拒否。target symlinkはsymlink_metadataで拒否し、renameはtemp→canonical targetの置換。raw IPC body以外は拒否。
- ExportGrants::takeはcanonical parentのpath stringを比較するため、親ディレクトリ自体が同じcanonical pathで別inodeへ置換される極端なraceはidentityで検出しない。ただし攻撃者が選択済み親directory自体をrename/recreateできる権限を持つ場合であり、通常のsymlink retargetとは異なる。P2へ昇格する根拠は不足、directory-handle/openatによる強化候補として記録。
- ExportGrants::takeはwrite前にgrantを消費する。write失敗後は同じpathを再利用するためにdialog再選択が必要だが、再選択で復旧できるため安全性/データ整合性のP2ではない。
- Tauri export_fileのrename後に親directory fsyncはない。プロセス異常終了後のrename durabilityは保証されないが、export outputは再生成可能で、既存targetの途中破壊は避ける設計。P3 durability candidateに留める。
- Actor::audio_exportedはaudio_exporting=falseを先に戻し、bytes/path successまたはerror Noticeを出す。thread spawn failureはCommandResult rejectedを返し、useDocumentSession.runがlastResultへ設定、StatusBarはrejected messageをrole=alert表示する。
- VDoc same_formatはAudioSource.extension()を形式判定に使う。拡張子と実codec/containerが一致しない場合に誤ったbyte copyを行う既存RES-P2-012を再確認。Batch 52で別IDを追加しない。
- Audio export tests statically inspected: WAV/FLAC/MP3/AAC output sizes, temp replacement, mid-write failure preserving old target; replacing tests cover concurrent writes, identity swap, stale temp, target folder; Tauri export_file tests cover percent decode, grant one-shot, symlink target/parent, replacement cleanup. Tests were not run.

### 3回目: counterexample・false positive・test gap

- 新規P0/P1/P2なし。RES-P2-012（same_format extension-only detection）を再確認。source extensionだけではactual container/codecを証明できず、same extension but wrong bytesのcounterexampleは成立する。format probe/verified source metadataを使う修正方向を維持。
- RES-P3-004を再確認・根拠補強: AudioExport worker is spawned with detached thread and only sends Message::AudioExported; Actor does not retain JoinHandle. shutdown worker join/drain does not include audio_exporting. If process exits while long export is in flight, export may be interrupted and its temp file may remain; actor won't deliver completion Notice. Target file is replaced only after completed write+sync, so this is a cleanup/notification/lifecycle P3, not target corruption.
- False-positive review: actor rejection from a second export or recording/trim transition is not silent: session.run stores rejected CommandResult in lastResult and StatusBar renders message/role alert. Do not add a duplicate rejection-notification issue.
- write_atomically_in_parent parent symlink retarget tests cover both before grant consumption and after take. Path string canonicalization does not prove inode identity under a directory replacement race, but local process requires write/rename rights to selected parent; no P2 exploit demonstrated.
- replace_with may not fsync parent directory after rename. Since exported file is user-regenerable and temp sync is performed, retain as P3 durability follow-up, not a confirmed data-loss P2.
- Tauri export path grant one-shot behavior and failure retry requiring reselect are deliberate least-privilege behavior. No bypass path identified outside explicit test-only DESKTOP_ASR_PATH_PROMPT mode.
- No dedicated Tauri IPC integration test validates raw body, percent-encoded path header and grant together. Current unit tests cover underlying helpers only. Windows Media Foundation AAC, real file dialog, same-file overwrite, large-file memory, app shutdown during active export, and cross-platform rename semantics require CI/device testing.
- Static inspection only; cargo test/clippy, VDoc codec integration, Windows AAC, Tauri IPC, filesystem fault injection and shutdown integration were not executed.

### Batch 52 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| ExportAudio actor lifecycle | single-flight and completion event traced | RES-P3-004: retain/join or safely drain worker at shutdown |
| Audio format/codec | WAV/FLAC/MP3/AAC path traced | RES-P2-012: actual codec/container probe |
| Atomic replace | temp identity, sync, failure cleanup reviewed | parent directory sync durability follow-up |
| Tauri path grant | one-shot exact path and symlink checks reviewed | directory identity race hardening and IPC integration |
| Rejected command feedback | lastResult/StatusBar shows rejection | none beyond UI tests |
| Native AAC | Windows-only path and file handle semantics traced | Windows device test and shutdown interruption test |

**結論:** Audio export actor/worker、VDoc encode path、atomic replace helper、Tauri export grant/file writer、backend IPC、StatusBar rejection feedbackを3 passで静的レビュー。新規P0/P1/P2なし。既存RES-P2-012を再確認し、RES-P3-004のshutdown lifecycle根拠を補強。コード修正なし。テスト未実行。mainへのマージなし。次はspeaker/voiceprint actions、recognition command dispatch、app-core actor command guardの残りをレビューする。

## Batch 53: Speaker・Voiceprint・speaker relabel・backup/restore flow

### 対象ファイル

- crates/app-core/src/speakers.rs (369 lines)
- crates/app-core/src/speaker_fix.rs (246 lines)
- crates/app-core/src/voiceprint.rs (978 lines)
- crates/app-core/src/voiceprint_backup.rs (361 lines)
- crates/app-core/src/enroll_quality.rs (197 lines)
- crates/app-core/src/actor/voiceprints.rs (161 lines)
- crates/app-core/src/actor/recognition.rs (1,276 lines; relabel/recovery/voiceprint synchronization ranges and call sites)
- crates/app-core/tests/speakers.rs (278 lines)
- crates/app-core/tests/speaker_check.rs (236 lines)
- crates/app-core/tests/voiceprint.rs (550 lines)
- crates/app-core/tests/voiceprint_backup.rs (579 lines)
- crates/asr-adapter/src/voiceprint.rs (466 lines)
- apps/desktop/src/app/voiceprintSource.ts (53 lines)
- apps/desktop/src/app/voiceprintEligibility.ts (54 lines)
- apps/desktop/src/app/speakerUsage.ts (51 lines)
- apps/desktop/src/components/SpeakerManager.tsx (314 lines)
- apps/desktop/src/components/VoiceprintList.tsx (187 lines)
- apps/desktop/src/components/VoiceprintDialog.tsx (86 lines)
- MainEditor voiceprint dialog/command callbacks and actor voiceprint service lifecycle cross-check.

### 1回目: ドメイン契約・状態遷移・データ整合性

- Speaker create/rename/role/merge/delete, duplicate name normalization, stable SpeakerId, recognition label remapping, Undo/Redo SpeakerOp ordering and history integrationを追跡。
- merge/deleteはdocument structure replacementとspeaker list/recognition labelsを1 transactionで更新し、base revision、saving rejection、speaker referencesの一貫性を確認。
- SpokenFinalsのFinal stream/span/channel/label/named tracking、Relabel turn batching、speaker_count/turn_index handling、microphone overlap exclusion、manual assignment/reviewed protectionを確認。
- apply_relabelはcurrent job/re-recognition/text recognition stateをguardし、document snapshotを作り、speaker identityの変更をDocumentChange + SpeakerOpとしてcommitする経路を追跡。
- VoiceprintStore正本とDocument speakerの分離、VoiceprintState ready/loading/accessDenied/unavailable/working、single operation busy guard、専用worker、VoiceprintDoneのoutcome/status/profiles/auto_backup/backupsを確認。
- Enroll range validation（recording、audio、sample bounds、3〜120秒、profile existence、passphrase validation）、mono conversion/PhaseMixer、quality assessment、engine reloadのタイミングを追跡。
- Backup/restore: device sealed store vs passphrase sealed pack、7 generation retention、manifest SHA-256、source validation、set-aside, replace_store, store.reload, put_back, recognizer reload and noticesを追跡。
- UI SpeakerManager/VoiceprintList: readOnly/storeReady/working/segment eligibility, speaker name matching, active segment and isolated segment selection, confirm-before-delete, merge/delete confirmation, command rejection displayを確認。
- voiceprintEnrollBlockerのaudio/readOnly/locked/precision/sampleRate/duration/mixed-speaker constraintsとCore側の独立validationを照合。

### 2回目: 異常系・競合・リソース・復旧

- Voiceprint workerはCoreがworking=trueにしてからspawnし、actor側で1件ずつ処理。完了後はVoiceprintDoneをactor mailboxへ返し、done.changed()時のみrecognizer.reload_voiceprints。voiceprint_readyがworkingを拒否するため二重変更は抑止。
- Native adapterのVoiceprintStore.reloadはResultを返し、list/statusはnative storeの現在状態を読む。VoiceprintStoreのstatus/list/enroll/rename/active/deleteのerror code分類とAccessDenied/OtherModel/Busy/NotFound/NotReadyを確認。
- run_opは変更outcome後にstatus/listを取り直し、profilesをUIへ反映。変更失敗時はauto backupを作らず、Refresh成功時と成功した変更だけdevice backupを検討する。
- Device restoreはset_aside→atomic replace→store.reload→statusの順で検証し、失敗時put_back→reloadする。既存RES-P2-008（Voiceprint recovery failure rollback）と照合。
- Passphrase restoreはset_aside後にrecognizer.import_voiceprintsを実行し、成功後store.reloadを呼ぶ。import failure時にset_asideをput_backしない点は既存RES-P2-008の対象として再確認。store.reload()の戻り値も無視しているが、その後run_opがstatus/listを呼び、actorがdone.changed()時にrecognizer.reload_voiceprintsするため、今回の静的証拠だけで独立した誤成功/データ不整合とは断定せず、新規P2にしない。reload error injection testは不足。
- VoiceprintBackups::listは.jsonをread_dirから列挙しserde parse、body existenceを確認する。manifest size fieldはlist/sourceで実データ長と比較されず、metadata/body読み込みはunbounded。app-managed backup folder内の破損/巨大ファイルで起動後のrefresh/backup listがメモリを消費する可能性はあるが、利用者profile内のローカルファイルで、実際の規模/到達性も未測定のためP3 hardening candidateに留め、P2へ昇格しない。
- Backup generation uses timestamp ID and existence loop; body is written before metadata, metadata atomic write failure removes body. prune runs after successful manifest commit. source(Backup) re-reads list and body and validates SHA-256; source(File) validates header only, with actual passphrase/decryption delegated to engine.
- set_aside uses timestamp-only name and std::fs::copy, trim_aside retains newest 3 lexicographically. Same-millisecond restore collision is theoretically possible; repeated restores can overwrite an aside. Worker serializes operations, and no reproducible user-impacting case was established, so no P2.
- read_mono reads audio in bounded 65,536-frame chunks and PhaseMixer averages channels, retaining phase sums across chunks. Core validates start<end and end<=audio frames before enqueue; no underflow path from public command.
- Enroll quality assessment computes 20ms frame RMS, clipped ratio, voiced duration and SNR; samples empty/short and sample_rate zero paths are handled. Extremely large PCM allocation remains bounded by 120-second Core range.
- SpokenFinals.accept uses event turn_index/speaker_count and stream continuity. Native ASR event source is expected to supply valid nonnegative turn index/count; integer overflow/malformed event boundary lacks external untrusted event ingress evidence. No P2.
- Speaker merge/delete operations are history-backed and document structure validation ensures only existing IDs are reassigned. apply_speaker_ops/revert_speaker_ops use stored labels/indices and preserve manual name/role.
- UI VoiceprintList has busy disabling destructive/status controls while store loading/working/unavailable; rename uses PersonRow's own command callback. Add-voice and enroll derive a candidate segment and Core revalidates actual audio quality.
- voiceprintSegment prefers active eligible segment; otherwise longest isolated speaker-only utterance then longest usable candidate. This can select overlapping utterance if all overlap, explicitly documented fallback; it is still single-speaker. No finding.
- No tests were run. Test source covers speaker Undo/Redo, relabel/manual-review behavior, enrollment quality/phase cancellation, busy serialization, restore device/passphrase, wrong passphrase, and backup generations.

### 3回目: counterexample・false positive・test gap

- 新規P0/P1/P2なし。既存RES-P2-008（passphrase restore失敗時にset-asideした元ストアをrollbackしない）、RES-P2-011（user-created speaker誤削除）と照合し、別IDを重複追加しない。
- Device restore failure counterexample: device key mismatch makes store.reload/status fail; original aside is restored and store reload attempted. This path has explicit rollback.
- Passphrase restore failure counterexample: wrong passphrase is rejected by import before writing in the tested fake engine; existing real engine import failure may occur after partial mutation, and no put_back occurs. Existing RES-P2-008 correctly remains open. Tests verify wrong passphrase on a fresh empty store, but do not verify preservation of a populated destination store after malformed/partially-written import.
- False-positive review: ignoring passphrase branch store.reload() error alone is not promoted because run_op immediately queries status/list and actor reloads recognizer on done.changed(). Add a fake reload failure test to clarify whether UI can report success with stale profiles.
- Voiceprint backup metadata unbounded read and missing Meta.size verification remain P3 hardening candidates; not counted as new confirmed P2 because backup folder is app-managed local data and no practical resource-exhaustion path was demonstrated.
- Speaker rename normalization intentionally folds full-width digits, while same exact original name returns unchanged. It does not apply Unicode case folding beyond documented frontend nameKey matching; UI voiceprint matching is case-insensitive and full-width digit aware. Core speaker duplicate check is narrower by design; no collision that breaks identity mapping was confirmed.
- Test gaps: backup malformed/oversized manifest cap and body size validation; restore rollback after partial passphrase import and reload failure; worker panic/disconnect while working=true; VoiceprintStore native cross-process lock timeout; concurrent external store modification between status/list and engine reload; React command rejection/throw handling; SpeakerManager selection stale revision and dialog lifecycle; relabel out-of-order/duplicate turn indices and overlapping microphone pieces.
- No P0/P1/P2 newly identified. Static source review only. cargo tests, ASR native library, filesystem fault injection, React/Vitest, cross-process lock and device restore were not executed.

### Batch 53 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Speaker CRUD/merge/delete | history atomicity and label remapping reviewed | existing RES-P2-011; test stale revision/rollback |
| Speaker relabel | turn batching, overlap, manual protection reviewed | malformed/out-of-order turn integration tests |
| Voiceprint operations | validation, worker serialization, status and engine reload reviewed | worker panic/disconnect recovery test |
| Voiceprint enrollment | sample bounds, phase mixer, quality and profile identity reviewed | quality thresholds/native model tests |
| Backup/restore | device rollback, passphrase import and hash verification reviewed | existing RES-P2-008; partial import/reload failure tests |
| Backup metadata | manifest parsing and body checks reviewed | P3 cap metadata reads/validate Meta.size |
| Speaker/voiceprint UI | eligibility, busy/readOnly and confirmation flows reviewed | React rejection/throw and stale-selection tests |

**結論:** Speaker CRUD/Undo/Redo、speaker relabel、voiceprint store/worker、enrollment quality/audio conversion、device/passphrase backup/restore、adapter、SpeakerManager/Voiceprint UI、関連testsを3 passで静的レビュー。新規P0/P1/P2なし。既存RES-P2-008/011を再確認し、重複登録しない。Voiceprint backup metadataの無制限read/size検証不足をP3 hardening candidateとして記録。コード修正なし。テスト未実行。mainへのマージなし。次はrecognition command dispatchとapp-core Actorのcommand guardをレビューする。
## Batch 54: Recognition command dispatch・Actor guards・re-recognition lifecycle・Core event/UI synchronization

### 対象ファイル
- crates/app-core/src/actor.rs (1,484 lines; Message::Execute guard, command dispatch, SaveDone routing, JobFinished, AsrWake, subscription, shutdown)
- crates/app-core/src/actor/recognition.rs (1,276 lines; start/save barrier, feeder, cancellation, terminal journal, event drain)
- crates/app-core/src/actor/asr_lane.rs (ASR mailbox lane, bounded delivery, spill/replay, wake ordering)
- crates/app-core/src/recognition.rs (Core recognition state, start/resume/cancel/finish, Delivery handling, Final/Partial/relabel)
- crates/app-core/src/rerecognition.rs (range/chunk re-recognition planning, lock, buffered Finals and atomic commit)
- crates/app-core/src/text_recognition.rs (background split/selection re-recognition, queued targets and replacement)
- crates/app-core/tests/recognition.rs (Core and Actor recognition integration tests)
- apps/desktop/src/app/useDocumentSession.ts (CoreEvent reducer, document patch/snapshot, command result)
- apps/desktop/src/app/useDocumentUpdates.ts (document update waiters)
- apps/desktop/src/app/resyncGate.ts (single-flight snapshot resynchronization)
- apps/desktop/src/backend/Backend.ts (event/command contract)
- apps/desktop/src/backend/tauriBackend.ts (Tauri command and event channel)
- apps/desktop/src/backend/channelSubscription.ts and tests
- apps/desktop/src/backend/sharedSubscription.ts and tests

### 1回目: command契約・状態遷移・データ整合性
- Message::Executeからread_only_rejection、pending_recovery guard、OpenProject workerへの分岐、execute dispatch、complete_commandまでを追跡。拒否時はCore commandを実行せず、Accepted時だけplayback/backups等の後処理を行う構造を確認。
- StartRecognitionはrecognizer availabilityとproject save targetを確認し、CoreでJobを作成した後、durable pathではevent journalとActive recovery bindingを準備し、RecognitionStart purposeのsaveを通過してからfeederをspawnする。保存完了時にはtoken、job/generation、engine generation、project ID/path、Core revision、journal/session/binding identityを再照合する。
- save failure、保存中cancel、stale token、project switch/revision change、journal mismatchの各分岐を追跡。古いSaveDoneはis_current_saveとsave_finished_with_idで排除され、RecognitionStart/Terminalのpurpose tokenも一致確認される。
- Job終了時はfeeder drain完了後にterminal journal recordをappendし、Active bindingをCompleted/Cancelledへ遷移させてsaveする。既存saveが進行中ならbinding transitionを後段へ遅延し、失敗時はbinding rollbackする。
- command dispatchでは全体認識、chunk/range/selection再認識、CreateChunk/RecutChunk/ExtractChunk、CancelJobをActorが専用経路へ分配。Core側もengine/job/recording/trim/audio/range/revision/target等を独立検証する。
- 再認識中のFinal/Partialは通常文書へ反映せずbufferし、成功時のみ一括置換してUndo単位化する。失敗/cancel時は元の本文・Chunk・話者・時刻を保持する契約を確認。
- TextRecognitionsはwaiting/selection/runningを分離し、利用者が始めた認識・録音・文書切替等が来た場合にbackground recognitionをyieldし、JobFinished後に待機commandを再実行する。
- CoreEvent reducerはDocumentSnapshotでresync gateを解除し、DocumentPatchを順番にapply。patch適用不能時は単一のGetDocumentSnapshotを要求し、snapshot到着までのpatchを捨てる。FinalCommittedは追従segmentのみを更新し、DocumentPatchそのものを置き換えない。
- Backend契約はcommand resultをAccepted/Rejectedに限定し、状態データはsubscribe eventで受信する。Tauri channelは画面単位で共有し、初回snapshotを後続subscriberが取りこぼさない設定を確認。

### 2回目: 異常系・競合・キャンセル・資源制御
- durable recognition startの失敗点（journal open、active journal取得、content epoch、binding構築/upsert、save start）ごとにJob finish、journal close、notice、pending token解放を追跡。save完了前にfeederが動き出さない。
- feeder spawn failureはrecognizer event acceptanceを閉じ、failedを設定し、queued callbacksをdrainし、journalを閉じてCore Jobをfinishする。戻り値Acceptedはcommand自体が開始処理として受理された後の非同期worker failureを意味し、Status/Noticeで終了状態を通知する設計として確認。UIに成功完了を意味する別イベントは出していない。
- cancelはrecognizer.cancelを先に呼び、feeder stopを後に公開する。cancel failure時はfinalize_on_stopを立て、受理済み音声をfinish/drainしてからJobFinishedを送る。明示cancelとshutdownのfinalize policyを区別。
- drain_recognizer_before_job_finishedはdrain_events後にInputModeUsed、JobFinishedを同一senderへ順に送る。ActorはJobFinished等の後続message前にASR laneをdrainする。ASR laneはwake_pendingをlock下で管理し、配送とJobFinished等のmailbox順序逆転を防ぐ。
- ASR laneはresident item数/bytesを制限し、durable semantic eventはreceipt rangeへspillしてjournalから再読込。Partialは同一channelの直近をcoalesceし、spilled rangeは連続receiptをまとめる。wake上限（256件/20ms）後も残件があればwakeを継続する。
- Spilled receiptのgeneration/journal/job/sequence identity、journal read error、event欠落、apply error時のfail signal、close_lane時のpending/metrics清算を追跡。現在のコード上、durable eventを無言で本文破棄する経路は確認されない。
- Rerecognitionのtarget/input/range、document revision、active job、buffered Finals、normalization/correction eventの関連付け、空結果、重複echo、失敗、cancel、Undo/Redoを確認。再認識中はrange lockを公開し、他commandの競合を抑止。
- Background text recognitionのyieldはselection処理と自動待機処理を区別。yield後のJobFinishedでqueued commandsを再投入し、通常message loop末尾のcontinue_text_recognitionで次の待機対象を起動する。
- UI event subscriptionはchannel generationで旧channelを無効化し、遅れて完了したopenをclose、retry timerを解除。sharedSubscriptionはsubscriberごとの例外を隔離し、最後のsubscriber解除でchannelをcloseする。
- DocumentPatch欠番時のresyncはsingle-flight。GetDocumentSnapshot拒否/Promise rejectionでpendingを解除し、次のpatch失敗で再試行可能。Snapshot受信時にdocumentRef/stateを更新する。
- useDocumentSession.runはinvoke例外をFeatureUnavailable rejectionへ正規化しlastResultを更新する。イベントとCommandResultを別責務に保つ。PartialはrequestAnimationFrameでまとめ、unmount時にframeをcancelする。
- No tests were run. Test source includes start/duplicate start/cancel/stale delivery/Final/Partial/relabel/Actor feeder behavior, subscription retry/late open/double delivery, and shared subscriber lifecycle.

### 3回目: counterexample・false-positive・test gap
- 新規P0/P1/P2なし。既存RES-P1-001（reservation commit失敗時のdraft loss）、既存RES-P2-001..023のうち本Batchの経路に直接該当する追加確証はなく、既存IDの重複登録なし。
- Stale completion counterexample: old SaveDoneはsave ID確認前にrecovery purpose処理へ進まず、core save completionでもcurrent save mismatchを拒否する。pending recognition start/terminalはtoken mismatch時にpending stateを戻し、別jobへ誤適用しない。
- Cancel race counterexample: recognizer cancel→feeder stop→drain callbacks→JobFinishedの順序を保つ。cancel failure時はaccepted samplesのfinalizationを要求する。Coreはcancelling jobの通常Deliveryを無視し、durable journal drainだけはcurrent_job_for_journalで継続する。
- Durable journal terminal counterexample: callbackと同じmutexでacceptanceを停止し、既存append完了後にdrainし、最後にterminal markerをappendする。Active binding identityを再検証し、save failureはterminal bindingをrollbackする。
- Re-recognition false-positive review: Finalを即時documentへ書かないこと、失敗時に元データを保持することは仕様上のtransaction boundary。worker終了後のCore finish_jobがrerecognition/text recognition専用finishへ分岐するため、通常全体認識のfinish処理漏れとは判断しない。
- Event/UI false-positive review: DocumentPatchはbase revisionを含み、applyPatch失敗時はsnapshot resyncへ移る。CoreEvent streamの順序保証とActorのsingle-thread broadcastにより、FinalCommittedとDocumentPatchの順序は保持される。FinalCommittedが独立した文書データをUIへ二重適用する経路はない。
- P3 hardening/test candidates: (1) channelSubscriptionはopen Promise失敗時のretryを持つが、open後にChannelが無通知で切断された場合を検出する専用disconnect signal/testはこの層に見当たらない。Tauri channel実装/OS側の挙動を含むintegration testが必要。(2) contractVersion() Promise rejectionのUI handling testが不足。(3) recognition feeder panic、drain_events panic、cancel failure、thread spawn failure、journal append/drain failureを各fault pointでend-to-end検証するActor testsが不足。(4) SaveDoneのstale/duplicate、terminal save failure rollback、cancel during start-saveの競合テストを追加すると回帰検出力が上がる。(5) background text recognitionのyield/requeue中に複数commandが連続到着する順序・取消テストが不足。(6) snapshot resync invoke accepted後にsnapshot eventが到着しないケースはsubscription reconnect/initial snapshotとの結合試験が必要。
- Potential false positive: useDocumentUpdates.waitDocument timeout後にwaiterを解除し、現在のdocumentを返すのは明示された1.5秒 fallback contract。waitChangedはimmutable DocumentView segment object identityを変更検出に使うが、contract reducerはpatch applyでimmutable viewを生成する設計のため、現状で不具合とは断定しない。
- Potential false positive: feeder spawn failureがCommandResult::Acceptedを返すのは非同期Job開始受付後のfailure通知設計。Job status/Noticeで失敗を伝え、同期command rejectionと混同しないため、新規P2にしない。
- Static source review only. cargo test/clippy、Vitest、Tauri runtime channel disconnect、filesystem fault injection、native ASR、実機での長時間再認識/キャンセル競合は実行していない。

### Batch 54 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Recognition command dispatch | Core/Actorの二重guardと専用dispatchを追跡 | command拒否理由とUI表示の組合せテスト |
| Durable start/save barrier | token・job・generation・project・revision・binding照合を確認 | start-save cancel/stale SaveDone fault tests |
| Feeder/cancel/finish | cancel順序、drain、JobFinished、shutdown policyを確認 | panic/cancel/spawn/drain failure injection |
| ASR mailbox lane | wake ordering、bounded resident、spill/replay、Partial coalesceを確認 | spill read failure/close race stress tests |
| Re-recognition | buffered result、range lock、atomic replace、rollbackを確認 | yield/requeue・multi-command race tests |
| CoreEvent/UI sync | snapshot/patch reducer、single-flight resync、command error normalizationを確認 | snapshot missing/reconnect integration tests |
| Tauri subscription | generation guard、retry、late-open cleanup、shared lifecycleを確認 | established channel disconnect detection/integration |

**結論:** Recognition command dispatch、Actor command guards、durable recognition start/terminal lifecycle、ASR lane spill/replay、Core全体認識/再認識/文字再認識、CoreEventからReact stateへの同期、Tauri subscriptionと関連testsを3 passで静的レビュー。新規P0/P1/P2なし。新規P3確定登録は行わず、subscription disconnect、fault injection、resync reconnect、background yield/requeue等をP3 hardening/test candidatesとして記録。コード修正なし。テスト未実行。mainへのマージなし。次は録音開始/停止・入力デバイス切替・録音中ASR deliveryとrecovery boundaryの統合経路をレビューする。
## Batch 55: Recording lifecycle・input device recovery・live ASR feed・recording journal/recovery boundary

### 対象ファイル
- crates/app-core/src/actor/recording.rs
- crates/app-core/src/recording.rs
- crates/app-core/src/input_device.rs
- crates/app-core/src/actor/level_test.rs
- crates/app-core/src/actor/asr_lane.rs
- crates/app-core/src/actor.rs
- crates/app-core/src/actor/shutdown.rs
- crates/app-core/src/recovery.rs
- crates/audio/src/recorder.rs
- crates/audio/src/capture.rs
- crates/audio/src/device_worker.rs
- crates/audio/src/meeting.rs
- apps/desktop/src/app/inputLevel.ts, recordingStatus.ts, inputModeUsed.ts, useStreamVisuals.ts and useStreamVisuals.test.ts
- apps/desktop/src/components/RecorderWidget.tsx, InputDevicePanel.tsx, RecordingSourcePicker.tsx and RecordingSourcePicker.test.tsx
- crates/app-core/tests/recording.rs, crates/app-core/tests/long_recording.rs, audio recorder embedded tests (statically inspected; not executed)

### 1回目: 契約・状態遷移・データ整合性
- StartRecordingはmicrophone presence、Core.check_recording_start、selected input open、Conform format、recording config、recognizer new_session、active marker、Recorder::start、Core.begin_recordingの順。Core側でも空文書・active recording/job・project switchを再確認し、録音開始時に新規project/document/audio timelineを作る。
- active markerはjournal createより前に作り、Recorder::start失敗/Core begin失敗時に除去。開始成功後はActorがmarkerを保持し、保存/回復/終了処理が確定するまで他プロセスのrecovery scanから保護。
- Recorder workerは入力PCMをjournalへappendしつつ同じsample streamをresampleしてASR callbackへ送る。journal persist境界はProgress(captured,persisted)で分離し、CoreはStatus更新を1秒単位へ間引き、RecordingHeadは高頻度StreamEventとして分離。
- Pauseはsourceを開いたまま入力を読み捨て、journal/ASR双方の時間軸を進めない。DeviceLostはNoInputへ切替えてPaused/WaitingForDeviceにし、新source install後に音声RMSが一定時間続いた場合だけprerollを含めAutoResumed。手動pauseはresume_armedを解除し、自動再開を抑止。
- StopはCore phaseをStoppingにし、ActorがRecorderを別workerでstop/join。Recorder Stoppedは末尾のpersist/finish後に届き、Core.recording_stoppedでAudioTrack、captured length、unsaved tail、gapsを文書へ接続。ASR finishは別workerで行い、Final callbacksのdelivery barrier後にJobFinishedを送る。
- 入力デバイス選択は現在のdevice list照合、meeting support、channel countを検証し、device変更時にchannel選択をreset。SetInputChannelsは重複除去、空選択/meeting拒否、available channel数チェック。選択変更は次回録音に適用し、録音中のデバイス差し替えはActor/Core guardで拒否される。
- MeetingSourceはmic/loopbackを独立laneとしてConformし、clock offset、SLACK、missing lane silence fill、per-lane loss/reopenを管理。2ch timelineを維持し、ASRへのchannel preservationとmeeting echo cleanupを録音ファイルとは独立に実施。
- ASR backlogはRecordingFeedが失敗区間をlost_rangesに蓄積し、最初のInputLostだけASR laneへ通知。Recorder Stopped後にcatchup rangeをCore busy解除後に順次ReRecognizeRangeへ渡す。
- persist failureはmemory bounded max_unsaved_frames/max_unsaved_bytes、spill_after後のemergency journal、unsaved tail保持へ接続。UnsavedTail.retryはmain journalへpartをmergeし、成功するまでtail/markerを保持。audio_tail_rejectionにより保存前に未永続化末尾を残さない。
- Gap sidecarは欠落範囲をfsync appendし、read_gapsは行数/行長/順序/overflowを検証。read_gaps_within_framesはrecovered PCM範囲内であることを確認。
- Recoveryはactive markerを取得してからdestructive tail repairし、emergency mergeもmain journal markerを取得してから実行。merge後にpart内容がmainに存在することを再検証してからpart削除。失敗時はpartを残す。
- UIはCore StatusのRecordingState/AutoResume、StreamEvent RecordingHead/InputLevelを分離。StreamStoreはrAFで高頻度値をまとめ、RecorderWidgetはcapturedUntilを表示、停止/一時停止/再開の操作状態をStatusに追従。InputDevicePanel/RecordingSourcePickerはdevice listとmeter streamを購読し、画面離脱でlevel testを停止する。

### 2回目: 異常系・競合・キャンセル・資源制御
- Recorder::runはrun_loopをcatch_unwindし、Source panic後もsource.stopとSourceFailed通知を試み、finishでpending PCM/journalをpersistしてStoppedを通知。read_source panic時にSourceがpartial outputをappend済みなら、そのbufferをtakeして保全。
- Stop worker spawn前にRecorderをArc<Mutex<Option<Recorder>>>へ保持し、Builder::spawn失敗時にRecorder::drop/joinをActor thread上で実行しない。spawn失敗時はrequest_stop_and_detach、unfinished.recording=true、recovery marker維持、jobへ失敗JobFinishedを送る。成功時はrecording_stopsにJoinHandleを保持し、Actor message処理時に完了workerをreap。
- Recorder workerのStopはread sourceにstopを伝え、残りbufferをtake後にfinish。Stoppedイベントは最終Progress/PersistFailedより後に送られる。Actorのmessage queue順序でRecording(Stopped)とJobFinishedの非同期到着を許容し、Core state/jobを別々に完了。
- SourceLost後のreopenは500ms周期でselected deviceを開き直し、失敗時はmeeting fallback/既定deviceへ切替。SourceSlot::offerは未使用sourceをstopし、Recorder workerがslotから受け取ってConform後にsourceを交換。キャンセルAtomicBoolでstop/次のopenを抑止。
- DeviceWorkersはCAS reservationで同時open数を上限管理。timeoutしたOS device workerもorphan数へ残し、上限を超えてdriver threadが増殖しない。worker終了後にorphanedで回収。
- MeetingSource各laneはSourceRead::Failed/Ended時にstopし、片laneをsilenceで維持しながらreopen workerを起動。reopen receiverをdropした場合は送信sourceを閉じる。required inputは初回open失敗時にmeeting open全体を失敗させる。
- Persistはmain journal failure時にspill thresholdを超えたらemergency journalへpending samplesを移し、chunk単位でpersist。両方失敗時はpending byte/frame上限を超える前にUnsavedLimitで録音停止。gap sidecar failure時はSourceFailedを通知しstopを要求し、音声timelineを無音で埋めた状態で終了へ向かう。
- Input level workerはsourceを専用threadに所有させ、stop時にjoin。Actor shutdownではshared deadlineを使い、期限超過ならworkerをdetach。録音開始時/画面離脱時/設定変更時にlevel testを止める。
- recording_tail retryはworker threadで実行し、TailRetriedのtail identityが現行tailと一致する場合だけCore.audio_tail_written。文書切替後はCore audio_tailが無いことを確認してstale tailを破棄し、旧結果が新しいdocumentを変更しない。
- Shutdownはrecording stop workers、save/feed workersをdeadline付きでjoin/reap。期限超過はunfinished flagsを記録し、active markerを不用意に除去しない。起動時recoveryにdurable journalを残す。
- Existing tests statically cover normal record/persist/recognize/stop, final sample-rate mapping, device loss/reopen/autoresume, ASR backlog catchup, input-level channel selection, manual pause/resume, source panic partial-read preservation, manual pause after source loss, emergency/spill/gap/tail behavior in audio recorder tests, and long recording memory/persistence. No tests were executed.

### 3回目: counterexample・false-positive・test gap
- 新規P0/P1/P2なし。既存RES-P2-007 recording recovery symlink validation、RES-P2-008 voiceprint restore rollback、RES-P3-004 export worker lifecycle、RES-P3-005 input channel display overflow、RES-P3-037..041 audio pipeline arithmetic/resource concernsなどを再確認したが、Batch 55の対象経路で別個の新規P2として追加する根拠なし。既存IDを重複登録しない。
- SourceLost/Stop race: stop requestがRecorder workerに観測されるとstopping=trueとなり、SourceRead::FailedをSourceLostとして再openへ流さず終了扱いにする。Actorのfinish_recordingもcancel_reopenする。遅れて届くSourceRestoredはCore側のrecording presenceを確認するが、Stopping phaseを明示拒否しないため、stopping中のdevice name/auto_resume noticeの扱いは追加テスト候補（現状で録音再開やPCM再投入は確認されず、P2にはしない）。
- Reopen spawn failure: spawn_reopenはcancel tokenをself.reopenへ格納した後にthread spawnし、spawn失敗時はログのみでreopen tokenをclearせず、CoreのAutoResume=WaitingForDevice状態を解消するnotice/再試行経路がない。資源枯渇等のまれなOS thread spawn failureで録音はPausedのまま入力を再取得できず、UIからResumeも拒否されるがStopは可能。データ損失ではなく停止操作でrecover可能なためP3 resilience candidateとして記録。再試行/状態解除/noticeとfault injection testを推奨。
- Reopen thread自体はActorのJoinHandle collectionに含まれず、cancel flagはsleep/open_deviceの戻り後に確認される。OS/driver openが長時間blockする場合、cancel後もthreadが残る可能性があるが、Capture DeviceWorkersがbounded reservation/orphan countを管理するため無制限増殖とは判断しない。stop/open timeoutとshutdown統合テストを候補にする。
- recording_stop spawn failureは専用fault pointを持つが、unit testはfault helperがspawn closure前に失敗することのみ確認。実際のActor/Recorderでmarker保持、Stopped到着、unfinished flag、JobFinished、再起動Recoveryを結ぶfault injection integration testが不足。
- Recorder workerのfinishはrun_loop catch_unwindの外で実行される。finish中のunexpected panic時にStoppedを通知できない可能性はあるが、通常のIO failureはResultで処理され、panic faultの具体的な入力は見つからない。P3 hardening/test candidateに留める。
- Input device set/reset, missing device, channel selection, input-level auto-stop and UI signal rendering have unit/integration source tests. Missing: live device list refresh while unplugged/replugged; selected device disappearance while level test is running; level test open/read panic and spawn failure; channel layout changes after device replacement; stale InputLevel events from a previous level-test worker after a new test starts.
- Meeting lane tests cover one-side loss/reopen and clock alignment, but add stress tests for repeated asymmetric mic/loopback failure, both lanes lost, reopen thread spawn failure, late opened source after stop, and drift/SLACK boundaries.
- Live ASR catch-up ranges are merged by add_range when adjacent within 48,000 frames and replayed sequentially after recording. Tests cover one backlog range and one notice, but not multiple separated lost intervals, catch-up rejection after document/project change, huge range queue, or recognition failure midway followed by remaining ranges. These are test gaps, not confirmed defects.
- Gap sidecar is fsynced per dropped interval; long-running/high-frequency overrun can generate up to MAX_GAP_LINES. read_gaps has bounded count and line size. No dedicated crash/fault-injection test was found for partial line write, file sync failure, parent sync uncertainty, or journal recovered prefix shorter than gaps.
- Potential false positive: SourceLost silence interval is intentionally excluded from captured frames while recorder is paused; this is not an unreported input gap because no samples are captured and timeline pauses. InputOverrun is different and explicitly inserts silence plus gap metadata.
- Potential false positive: RecordingFeed.fed16 advances before feed_live; when ASR rejects a block, the exact range is added to catch-up queue. This is deliberate because the block is present in recording journal and will be re-recognized after stop.
- Potential false positive: Core.recording_progress trusts Recorder's monotonic captured/persisted boundaries. Recorder is the sole producer and computes persisted from journal/emergency durable writers. No external IPC can directly set these values.
- Static source review only. No cargo test, clippy, Vitest, device/driver runtime, long-recording soak, crash/power-loss, disk-full/permission fault injection, multi-device unplug/replug, or actual ASR model execution.

### Batch 55 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Recording start/stop | marker→journal→Core state、async stop/finalizationを追跡 | stop spawn faultのActor-level integration test |
| Pause/source loss/reopen | NoInput、SourceSlot、preroll autoresume、cancelを確認 | reopen thread spawn failure recovery (P3 candidate)、stopping中late restore test |
| Audio journal/persistence | persist boundary、spill、unsaved tail、gaps、bounded memoryを確認 | partial gap sidecar write/sync fault tests |
| Live ASR/catch-up | feed failure range、single notice、post-stop replayを確認 | multi-range/rejection/project switch/mid-replay tests |
| Input device/level test | enumeration、selection、channel validation、meter worker lifecycleを確認 | unplug/replug and stale level event integration |
| Meeting source | two-lane clock alignment、silence fill、per-lane reopenを確認 | repeated/both-lane loss and stop/reopen race stress |
| Recovery/shutdown | marker ownership、emergency merge verification、bounded joinsを確認 | crash/power-loss and recorder finish panic fault injection |
| UI/stream | status vs high-frequency stream separation、rAF batching、widget controlsを確認 | multi-window stream lifecycle/device state e2e |

**結論:** Recording lifecycle、input device/level test、audio Recorder/capture/device worker/meeting lanes、live ASR feed/catch-up、journal persistence/gap/unsaved-tail/emergency recovery、shutdown marker policy、関連UIとtestsを3 passで静的Deep Review。新規P0/P1/P2なし。新規P3候補として「recording source reopen thread spawn failureでWaitingForDeviceが解除されず、UI再開不可のまま停止のみ可能」を記録。その他の異常系fault injection/stress test不足を明示。コード修正なし。テスト未実行。mainへのマージなし。次はAudio journal format/reader/recovery/merge、resampler/source adapters、meeting/echoの全経路をさらに深掘りし、既存RES-P2/P3との重複を避けて確認する。

## Batch 56: Audio journal format/reader/recovery/merge・resampler・source adapters・meeting/echo・RF64/extract

### 対象ファイル
- crates/audio/src/journal.rs
- crates/audio/src/reader.rs
- crates/audio/src/resample.rs
- crates/audio/src/source_adapters.rs
- crates/audio/src/meeting.rs
- crates/audio/src/echo.rs
- crates/audio/src/extract.rs
- crates/audio/src/rf64.rs
- crates/audio/src/pulse.rs
- crates/audio/src/host.rs
- crates/audio/src/lib.rs
- 関連する各ファイル内の unit tests（静的確認のみ。未実行）

### 1回目: format・契約・境界・データ整合性
- Journal v1 headerはmagic/version/channels/rate/created_ms/reserved/CRCを固定32 byte LEで符号化。decodeはmagic、header CRC、version、channel(1..=64)、sample rate>0を検証。blockはmagic/frames/first_frame/CRC/bodyで、CRC対象はframes・first_frame・PCM body。未知versionは拒否し、旧形式を誤読しない。
- Writerはcreate_newで既存ファイルを上書きせず、header sync後に利用可能とする。persistは最大65,536 frames単位でwrite+syncし、persisted_len/framesを成功単位で進める。失敗時はpersisted_lenへtruncateし、成功済みprefixだけpendingから除き、失敗block以降を保持。finishは失敗時にWriterを返してpendingを回収可能。
- recoverはJournalReaderで完全block prefixを走査し、壊れた/途中のtailをvalid offsetへtruncate+sync_all。open_appendはrecover後のmetadata lengthとrecovered frame数を引き継ぐ。Readerはblock frames上限、channels乗算、body byte上限64MiB、連続first_frame、CRCを検証し、壊れたtailをclean EOFと区別する。
- merge_partはmainを先にpersistし、formatとstart<=persisted_framesを検証。既存範囲のoverlapはPCM bit patternで照合し、同一部分だけskip、不一致は拒否。追記分はblock単位でpersist。part_is_mergedは別ReaderでPCMを比較し、全part blockが一致しdamaged tailがない場合だけtrue。全録音をRAMに載せずcursorで逐次比較する。
- index_blocksはheader/各block header/連続frame/サイズ/EOF内bodyを検査してblock indexを構築し、JournalAudioは要求blockのみCRC検証してcache。FileAudioはSymphoniaを使い、長さ推定を避けるMP1/2/3/ADTSの再probe、Matroska packet skip、FLAC/MPEG/MP4 seek・reopen、破損packetのsilence fill/damaged rangesを分離。
- AudioReader.read_atは要求start/maxを基準に範囲を返し、FileAudioは近傍pendingを再利用し遠距離はseek。SliceFile/AudioSourceはvdoc内byte sliceをMediaSourceとして扱い、拡張子は形式hintとしてのみ使用。RF64/BW64はds64/fmt/data chunkを走査し、PCM 8/16/24/32bit・float32/64bitをフレーム単位でdecode。RF64 readerは要求範囲だけを読む。
- StreamResamplerは入力をmono downmixし、rubato FFT FixedSync Inputで16kHz/targetへ変換。先頭delayをskipしfinishでzero padしてceil(input_frames*target/rate)へ合わせる。ChannelResamplerは各channelを独立変換し、最短の共通出力長でinterleave。Conformは録音target rate/channelに合わせ、device切替時のchannel mismatchはmono mixを複製し、振幅上限を元入力peakに制限。
- PickChannelsは重複選択を除去し順序を維持。Meteredはchannel peakをinterval単位でdBFS化。MeetingSourceはmic/PCを独立Conform laneにし、open時刻差の先頭silence、SLACK以内待機、遅延時silence fill、late samples discard、片lane loss/reopen、両lane loss通知、2ch interleaveを管理。EchoRemoverは16kHz stereoの相互回り込みを遅延推定・適応filter・gateで抑え、入力/出力時刻長を維持し、録音PCM自体は変更しない。
- extractは音声packetをAAC/M4Aへcopy可能か判定し、packet timing/codec config/hash/再probe後のshapeとpacket identityを照合。不適合形式・破損・表現不能時はfalseとしてfallback可能。Pulse monitorはFloat32LE dataをbounded ring writerへ供給し、no_move/20ms fragmentでmonitor sourceを固定。Linux host選択はALSAとPulse loopbackを分離。

### 2回目: corruption・failure・overflow・concurrency・resource
- Journal header partial write/sync失敗時はcreate側が新規作成した不完全fileをremove。block write/sync失敗時はtruncateを試み、truncate失敗も別messageとして記録。persist後のpending.shrink_toで巨大spill capacityを保持し続けない。
- Readerはheader EOFをFormat error、block header/body EOF・magic/CRC/frame continuity不一致をdamaged tailとして扱う。recoverは破損以降を切り捨てる。index_blocks/read_block_atはbody allocationを64MiB以内に制限し、遅延CRC検証で未読blockを即時decodeしない。mergeはoverlap比較にto_bitsを用いNaN/符号付きzeroを含むPCM一致性を保つ。
- merge_partの追記中persist失敗時はmain.pendingをclearするが、source partは呼び出し側で削除されず残るため再試行元は保持される。既存overlap不一致/part damaged tail/format不一致/start不整合はpartを成功扱いしない。recovery側のmarker取得・part削除条件はBatch 55までのrecovery reviewと合わせて確認対象とした。
- FileAudioは破損packetのdecode error/IO errorを飛ばし、後続packetのtimestamp gapをsilenceへ変換。MP3等のcounted lengthと実読込不足はnote_shortage/damagedへ反映。seek失敗後のformat Option=None、再open、decoder reset、pending clearの状態遷移を確認。read_atの連続/遠距離/EOF/短い末尾の分岐を追跡。
- RF64はchunk count 4096、fmt read 40 bytes、ds64 table entry countを制限。chunk位置/size+padding、data body end、block alignmentをchecked arithmeticで検証。data truncationは完全frameのみ返す。Pulse fragmentはrate/channelsから算出し、Writer側ring bufferでcallbackからconsumerへ受け渡す。
- Resamplerはrate/channels/target=0を拒否。ChannelResamplerは各channelに同じframe sequenceを与え、出力の共通最短frameだけinterleave。ConformはSource panic時に可能な変換済みpartial audioをoutへ渡してpanic再送出し、変換エラーはSourceRead::Failed。stop後はresampler tailをflushし、空readで終了。
- Meeting lane reopenは独立thread+channel、受信側drop後のopened sourceはsend失敗でdropされる。stop時にReopening receiverをdropし、sourceへstop。align/emit/finishのqueue操作とlane別drop accountingを確認。EchoRemoverは非finite入力をzeroへ置換、HOP単位処理、held audioの学習passとoutput passを分離、finish時にdelay分silenceを流してreceived-delivered長へtrim。
- Echo FFT処理は毎hopにwindow/spectrum/estimate/power/ready/time等のVecを生成し、履歴も複数channel分保持する。既存RES-P3-037のallocation/performance懸念を再確認し、同じ内容の重複登録はしない。既存RES-P3-038..041の音声経路のclamp/arithmetic/pulse buffer/drop concernsも重複登録しない。

### 3回目: counterexample・false-positive・test gap
- 新規P0/P1/P2なし。RES-P2-012 VDoc same_format extension hint、RES-P2-013 FLAC STREAMINFO min block size、RES-P3-034/035 VDoc metadata/duration alignment、RES-P3-037..041 audio echo/extract/source/pulse pipeline、RES-P3-007/009等の既存境界懸念を照合。今回確認範囲で同一根因を別IDに重複登録しない。
- 新規P3候補: MeetingSource::Lane::reopenはthread spawn失敗時もReopening{cancel, opened}を保持する。spawn errorはlogのみで、sender threadが存在しないためreceiverはDisconnectedとなるが、take_reopenedはtry_recv().ok()?でEmpty/Disconnectedを区別せず、Reopeningをclear/retryしない。片lane loss後のthread spawn failureまたはreopen closure panicで、そのlaneは録音終了まで復帰しない可能性がある。もう片laneの録音継続とstopは可能で、直ちに全音声消失/破損とはならないためP3 resilience candidate。spawn失敗・worker panic・channel disconnectを注入し、再試行/notice/状態解除を検証する。
- 新規P3候補: RF64 WAVE_FORMAT_EXTENSIBLE parse_fmtはfmt>=40時にSubFormat GUIDの先頭2byteだけをtagとして扱い、残りGUID bytes、cbSize、validBitsPerSample、channel maskを検証しない。非標準/破損GUIDでもData1がPCM/float tagなら受理し、誤ったsample decodeにつながる可能性。通常の標準PCM/float extensibleは動作するためP3 validation/compatibility hardening候補。正規GUID/不正GUID/valid bits境界/short fmtのfixtureが不足。
- Journal testsはheader/block CRC、truncated tail、writer retry、partial storage failure、spill merge idempotency/overlap mismatch、bounded block、reader random access等のunit coverageがあるが、process kill/power-lossの実FS crash test、truncate自体のfailure後の再起動、sync成功応答と媒体永続性差、同一journalへの複数writer競合、極端な長期frame counter overflowは未確認。
- Reader testsは各codecのread/seek/EOF/damaged gaps/FLAC/MKV/MPEG regressionsを静的に確認したが、巨大・敵対的timestamp、u64境界、SliceFile offset+target境界、並行ファイル置換/truncate、symlink/TOCTOU、codec fuzz/property corpusを追加候補とする。index_blocksはheader index段階でbody CRCを検証せず、実データread時にread_block_atが検証する設計であり、open時に全PCMを読み込まないための遅延検証。これ自体はfalse positive。
- Resampler tests cover length ratio, time alignment, small-chunk equivalence, stereo isolation, invalid zero format. Missing: randomized chunk boundary/channel split, many rates/extreme rate ratio, empty input/finish repeated/process-after-finish contract, long duration counter overflow, NaN/Inf/very large samples, per-channel unequal failure injection. Existing API documents incomplete interleaved frame remainder is ignored; that is not a defect if caller contract supplies whole frames.
- Source adapter tests cover PickChannels order/dedup/range, Metered peak, Conform stereo conversion/tail flush, panic partial audio and peak limiting. Missing: channel count changes after source replacement, malformed partial frames, callback panic, dropped_frames multiplication overflow and device switch with differing channels/rates. Existing RES-P3-041 overlap retained.
- Meeting tests cover aligned reads, slack/late discard, one lane lost/reopened, single-lane start, both lanes lost, drops notice and stop drain. Missing: reopen spawn failure/disconnected receiver, reopen closure panic, both lanes repeated loss, simultaneous loss/reopen/stop race, queue growth under a permanently stalled lane, very large burst/checked reserve arithmetic, clock drift over long sessions.
- Echo tests cover delay discovery, crosstalk suppression, own voice preservation, chunking/finish length and finite input path. Missing: adversarial white noise/silence/near-end double talk, lag outside search range, abrupt clock drift, long-running memory/allocation profiling, repeated finish and nonfinite/very high amplitude corpus. Existing allocation-heavy path remains P3 performance candidate, not P2 correctness.
- RF64 tests cover PCM/float encodings, arbitrary read position, odd chunk padding, malformed/truncated files, unsupported encoding, zero channels and overflow ds64 fixture. Missing: malformed extensible GUID/subformat, validBits/channelMask, ds64 table duplicates/missing entries, RIFF declared-size mismatch, data size not frame-aligned, huge but sparse file and exact u64 seek boundaries.
- Extract tests cover AAC copy/reopen/hash/packet shape and fallback for unsupported/invalid media. Missing: very large sample tables/atom-size boundaries, malformed AAC descriptors, timestamp arithmetic near u64/i64 boundaries, write/flush/seek fault injection and cancellation mid-copy.
- Static review only. cargo test/clippy, fuzz/property tests, crash/power-loss, real PulseAudio/PipeWire/ALSA loopback, long-session memory profiling, actual audio device, codec corpus and ASR runtime were not executed.

### Batch 56 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Journal format/writer/recovery | v1 header/block CRC、bounded block、persist boundary、tail repairを確認 | crash/power-loss、truncate/sync fault、multi-writer test |
| Spill merge | overlap PCM identity、idempotent retry、part retentionを確認 | partial merge + process restart integration |
| Journal/File/RF64 reader | lazy block CRC、seek/decode gap、slice/RF64 range readを確認 | fuzz、malformed extensible GUID、u64 boundary |
| Resampler/Conform | delay trim、flush、channel isolation、panic partialを確認 | randomized chunk/rate/channel tests |
| Source adapters | channel pick、meter、format conversionを確認 | replacement channel changes、callback panic |
| Meeting lanes | align/silence/reopen/finish lifecycleを確認 | reopen spawn/disconnect recovery (P3 candidate)、long drift/queue stress |
| Echo | delay estimate/filter/gate、length preservationを確認 | allocation optimization、adversarial acoustic corpus |
| Extract/Pulse/host | AAC remux verification、monitor format/host separationを確認 | write fault, real server/device and codec corpus |

**結論:** Audio journal format/writer/reader/recovery/merge、FileAudio codec seek/decode、RF64、resampler/channel converter/source adapters、MeetingSource、EchoRemover、extract/Pulse/hostを3 passで静的Deep Review。新規P0/P1/P2なし。新規P3候補はMeeting lane reopen worker spawn/disconnect時の永久復帰停止と、RF64 WAVE_FORMAT_EXTENSIBLE GUID検証不足の2件。既存RES-P2/P3の重複は避けた。コード修正なし。テスト未実行。mainへのマージなし。次はAudio playback/output/player、VDoc audio slice integration、audio export/replace周辺の境界と関連UIをレビューする。


## Batch 57: Audio playback/output/player・VDoc audio slice integration・audio export/replace・Playback UI

### 対象ファイル
- crates/audio/src/output.rs
- crates/audio/src/player.rs
- crates/audio/src/playback.rs
- crates/audio/src/reader.rs（AudioSource / SliceFile / source_media / open_source）
- crates/vdoc/src/read.rs（AudioEntry / audio_entry / source）
- crates/vdoc/src/model.rs（AudioMeta）
- crates/vdoc/src/write.rs（AudioPayload / write_audio / Trimmed / export_audio）
- crates/app-core/src/playback.rs
- crates/app-core/src/actor.rs（playback command dispatch / PlayerReport / shutdown）
- crates/app-core/src/actor/audio_export.rs
- crates/app-core/src/actor/project_io.rs（prepare_open / local_audio / cache fallback）
- crates/app-core/src/audio_cache.rs
- crates/app-core/src/replacing.rs
- apps/desktop/src/app/usePlaybackCommands.ts
- apps/desktop/src/app/useFollowPlayback.ts
- apps/desktop/src/app/playbackMode.ts / playbackMode.test.ts
- apps/desktop/src/components/PlayerBar.tsx / PlayerBar.module.css
- 各ファイル内 unit tests と audio cache / replacing 関連テスト（静的確認のみ）

### 1回目: 契約・状態遷移・データ整合性
- OutputSink契約: sample rate/channels/free frames、interleaved push、flush後に旧queueを鳴らさない、played_frames単調増加、volume即時反映、failure/reopen後のrate/channels/counter再取得を追跡。
- DeviceOutputはCPAL streamを専用worker threadが所有し、callbackはring buffer read/volume/sample convert/silence fill/atomic counterのみ。callback内に明示的なallocation/lockなし。flush request/done handshakeでflush以前のqueueだけを破棄。open timeoutとclose timeoutはDeviceWorkers枠で追跡。
- Playerはbounded/coalescing ControlMailbox（最大5件）でPlay/Stopが古いseek/rangeを無効化し、rate/volumeは維持。Workerはsink failure検知→halt→Failed report、次Play時reopen、flush後Renderer再構築。出力format変更に合わせRendererを作り直す。
- RendererはAudioReader.read_atで現在位置周辺のみ読む。range clamp、seek、speed 0.1..10 clamp、loop modulo、線形補間、channel map、WSOLAの先読み・重ね合わせ・未再生分巻き戻し、range変更時の先読み破棄を確認。Playerのmarksは出力frameとsource位置/stepの対応からplayed_frames基準で現在位置を推定。Endedはdraining完了後のみ送る。
- Core PlaybackStateはmode/loopMode/cue/position/segment/span/rate/volumeを分離。Stop/Pause/Play、text位置→sample位置、segment/range loop、A-B点、seek、編集後retarget、音声差替え/reset、device/read failure/Endedの状態反映を追跡。ActorはPlaybackActionをPlayerへ送り、PlayerReportをactor mailboxで反映。停止中はresting_positionをStreamへ通知。
- VDoc AudioEntryはManifest必須/Stored/sha256/サイズ/AudioMeta sample_rate/channelの整合性を検査し、entry data offset+lenをByteSliceにする。open時のAudioTrack::open_recordedで実decoderのsample_rate/channels/framesを照合。AudioCacheはsliceをsha256照合してアプリ管理領域へコピーし、以後はローカルsourceを使う。cache作成失敗時はnoticeを出して元のsliceへfallback。
- SliceFileはファイル内byte sliceをMediaSourceとして公開し、readはslice.lenで上限をかけ、source_mediaはmetadata sizeに対してoffset+len checked_add。seekはslice先頭からのpositionを持ち、Symphoniaへ部分ファイルとして渡す。
- Audio exportは録音中/別export中/trim中/音源無し/OS非対応形式を拒否し、threadでvdoc::export_audio→同一directory temp→file sync→rename。既存targetは書込み完了まで維持。ActorのAudioExportedでaudio_exporting解除とNotice。replace_withはcreate_new temp、identity検証、write/sync/rename、失敗時は自分のtempだけcleanup。Windows AACの場所ベースwriterも識別handleで検証。
- PlayerBarはPlaybackViewとstream positionを分離し、seek/play/stop、loop/A-B、rate、volumeをCommand経由で操作。usePlaybackCommandsは再開時のsegment/cue/A-B範囲、rewind preference、typing pause、loop cycleを処理。useFollowPlaybackはstale positionを避けてfollow開始、ユーザーscroll away、held/resize/pps変更を扱う。

### 2回目: failure・concurrency・resource・境界値
- DeviceOutput open worker spawn/open timeout/late completion、DeviceWorkers reserve/orphan、stream drop、failure callback、ring buffer容量、channel alignment、flush timeoutを確認。open timeout時はstop senderのdropで後からopenしたstreamを閉じる。DropはCLOSE_TIMEOUT内でjoinし、超過workerは枠に残す。
- Player mailbox close→worker loop終了→sink.flush→joinの順序。Workerは5ms polling中にfailureを監視し、playing/draining時にのみsink failureを処理。read_at/render failureはhalt+Failed。Play時のreopen failureはhalt後にFailed。SetRange/Seekはflush後にpositionを維持/変更。Volume/SpeedのcoalescingとStop/Playの優先関係を確認。
- Player worker thread自体はPlayer::DropでJoinHandle::joinを直接呼び、join deadline/cancel tokenを持たない。workerがRenderer::render→AudioReader::read_at、またはOutputSink::reopen等で戻らない場合、Dropは無期限待機しうる。Actor shutdownはPlayerをdropしてからjournal/lock cleanupへ進むため、停止しないreader/device backendではactor workerがshutdown budget後もdetach状態で残り、project lock/cleanup完了が遅延する。ローカル通常ファイル/CPAL DeviceOutputは通常戻るが、cache失敗時の共有/ネットワーク .vdoc sliceや応答しないfilesystem等は境界。P3 lifecycle candidate。
- Player::current_position marksのpop、played/pushed差分saturating、source positionのstep換算、loop wrap、draining Ended判定を確認。marksはqueue分の少数に収まる設計。極端なu64 frame/step arithmetic、output callbackの長時間停止、reopen中のcontrol burstを追加検証候補とする。
- Renderer ensure/read buffer、read_at 0/short read、loop end、empty range、range change、WSOLA pending input、grain/search/discard、channel mapを追跡。reader channels=0はopen_sourceのFileAudio/Journal/RF64で拒否されるが、public AudioReader traitを直接渡すRendererではsource channelsを再検証せずmap_channelsのchunks_exact(0)に到達し得る。外部実装/不正Readerに限る契約防御候補。Rendererのout_rate/out_channels=0は拒否。
- SliceFile::readはremainingでsliceを超える読込みを防ぐ。source_mediaは最初にoffset+lenとfile sizeを照合する。一方SliceFile::seekはStart/End/Currentからtargetを算出するがtarget<=slice.lenを確認せず、基底offset+targetもchecked_addせずにseekする。正常なSymphonia seekは範囲内だが、敵対的/壊れたcontainer parserが極端なseekを要求すると整数overflow/panicまたはslice外位置へのseekを招きうる。read側はposition>lenなら0なので通常のbyte disclosureは確認されない。P3 boundary-hardening candidate。
- VDoc AudioCacheのcopyはslice length分だけ読み、SHA256を比較してからsync+rename。open時のsource hashをキャッシュ側でも照合し、same-size corrupted cacheは再構築。cache容量2GiB上限/OS lock/in-process gate/TTL cleanupを確認。cache failure時fallbackは通知されるが、その後の外部file mutationに対して直接slice playback時の再hashはしない。共有フォルダ利用時のfallback/外部置換の再現テスト候補。cache成功時はlocal copyで外部変更から分離。
- VDoc AudioMetaはrate/channels/framesとproject sample rateを確認し、AudioTrack open時に実音源shapeを照合。ByteSlice境界はmetadata file sizeとchecked_add。AudioSource.slice自体はimmutable metadataとして保持されるが、FileAudioを開く時点で再度slice boundsを確認。
- Audio export workerはJoinHandleを保持せず、Actor shutdownでjoin/cancelしない既存RES-P3-004を再確認。temp fileはwrite/sync/renameでtargetを保護し、thread結果通知を失っても不完全tempがtargetになる経路は確認されない。replace_withのparent directory fsync不足は既存RES-P3-034と重複するため再登録しない。
- Core playback commandはActor単一writer順序で処理。Play actionでopen_sourceに失敗したらplayer.stop + playback_failed。編集後のretarget、project switch/import/recordingのstop_after、lock range中のsegment loop停止を追跡。Actor shutdownではPlayer dropを行うが、Player::Dropのjoinはtimeoutなし。
- UI async commandsはsession.runの結果を見てrejectionをnotifyする箇所とfire-and-forget箇所が混在。A-B点/seek/rate/volumeはCore側で再検証。follow scrollはstore subscribe/ResizeObserver cleanupとuser-scroll awayを確認。

### 3回目: counterexample・false positive・test gap
- 新規P0/P1/P2なし。RES-P3-004 audio export worker lifecycle、RES-P3-034 parent-directory sync、RES-P3-007/009等の既存境界指摘と重複しないよう整理。
- 新規P3候補: Player::Dropがworker JoinHandleを無期限joinする。AudioReader::read_at/OutputSink::reopenにキャンセル契約・timeoutがなく、応答しないfilesystem/ネットワークslice/backendにworkerが入るとPlayer dropとActor shutdown後処理が完了しない可能性。DeviceOutput自身はopen/closeにworker deadlineを持つが、Player worker全体にはない。reader/sinkのblocking fault injection、Drop/shutdown deadline、project lock release/marker cleanupの検証を推奨。
- 新規P3候補: SliceFile::seekでtargetのslice内検証とoffset+target checked_addがない。通常のreadはslice.lenで止まり、source_media初回boundsも検査するため、現時点でslice外byteのread成功は確認していない。極端なseekでoverflow/panicやdecoderの異常終了を誘発する境界硬化課題として登録候補。u64::MAX近傍、Start beyond EOF、End positive、Current overflow、ZIP entry adjacent bytesを含むproperty/fuzz testが必要。
- 検討したが正式課題にしない点:
  - Player mailboxはstate-like controlsをcoalesceし、Play/Stopが古いseek/rangeを消しつつrate/volumeを残す仕様。bounded 5件はunbounded command growthではない。
  - DeviceOutput callbackはlock/allocationなしのring read/convert/silence fill。flush request/doneのhandshakeとplayed counterは設計意図どおり。
  - Renderer WSOLAの先読みはpending_inputで巻き戻し、speed/range変更時に未再生分を保持する既存回帰テストあり。短いloop wrap/連続操作のtestも確認。
  - AudioCache fallback時はcache failure noticeを表示し、direct slice利用は明示されたfallback。外部mutationの再hash不足は環境依存のtest gapとして扱い、既存データ破損の実証なし。
  - set_playback_volumeはCoreでfiniteかつ0..=1を検証（NaNもRange contains false）。UI range inputも0..100。
  - SliceFileはseek後のreadをslice.lenで制限するため、seek targetがslice外でも直ちに隣接entryを返すわけではない。P3 hardeningに留める。
- 既存unit testsで確認: Player range playback/Ended/position、device loss/reopen/volume/stop、loop target flush、mailbox coalescing/bounds。Renderer loop/non-loop/rate/channel mapping/WSOLA pitch/length/position continuity/speed change/range shrink/short loop/near-only read。DeviceOutput timeout/worker limit/drop close。AudioReader codec seek/damaged gaps/RF64、AudioCache hash/corrupt cache/slice copy/locking、replacing temp identity/failure/concurrent replacement。これらは静的確認であり実行していない。
- 追加テスト不足: Player drop while blocked read_at/reopen, panic in on_report callback, sink flush stall, worker spawn failure integration; Output callback error/underrun/format edge and real device unplug/reopen; Renderer AudioReader channels=0, malformed read_at contract, extreme u64 positions/rate, non-finite float PCM, randomized WSOLA chunk/speed/range operations; SliceFile seek beyond slice/u64 overflow and concurrent vdoc replace/truncate; cache-full/cache permission fallback then external source mutation; VDoc audio entry offset/length against ZIP64/extreme file sizes and actual codec corpus; Actor shutdown while playback read blocks and project lock retention; UI hook race from rapid play/pause/seek/loop changes, stale stream snapshot, PlayerBar accessibility/keyboard and full integration tests; export worker actor shutdown/result notification, parent directory durability and Windows AAC cancellation/fault injection.
- Static review only. cargo test/clippy, Vitest, CPAL device runtime, unplug/reopen, long-duration playback, network filesystem stall, codec fuzz/property tests, actual OS shutdown and Windows AAC runtime were not executed.

### Batch 57 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Output / DeviceOutput | ring buffer callback、flush、device worker期限を確認 | real device failure/callback fault injection |
| Player lifecycle | bounded mailbox、position marks、Ended/failure/reopenを確認 | Player Dropの無期限join (P3 candidate) |
| Renderer / WSOLA | loop/seek/rate/channel/continuityを確認 | malformed AudioReader、extreme positions、nonfinite samples |
| VDoc audio slice | AudioMeta/Manifest/hash/cache/source shape/boundsを確認 | SliceFile seek overflow/range validation (P3 candidate) |
| AudioCache | hash verify、atomic copy、quota、fallbackを確認 | fallback後の外部mutation test |
| Core / Actor playback | command/state/event/retarget/shutdown連携を確認 | blocked playback shutdown integration |
| Playback UI | seek/loop/rate/volume/follow/scroll lifecycleを確認 | rapid async command integration/accessibility |
| Audio export / replace | temp/write/sync/rename/identityを確認 | detached worker (RES-P3-004)、directory sync (RES-P3-034) |

**結論:** Audio output/player/renderer、VDoc AudioEntry→ByteSlice→AudioSource→AudioCache→AudioReaderの統合、Core/Actor playback、PlayerBar/UI、Audio export/replaceを3 passで静的Deep Review。新規P0/P1/P2なし。新規P3候補はPlayer::Drop無期限joinとSliceFile::seek境界検証不足の2件。既存RES-P3-004/034は再確認のみ。コード修正なし。テスト未実行。mainへのマージなし。次はTauri command/event/backend bridge、起動・終了・window lifecycle、全UIの統合境界を対象にレビューする。


## Batch 58: Tauri command/event bridge・startup/shutdown・window lifecycle・Frontend integration

### 対象ファイル
- apps/desktop/src-tauri/src/lib.rs（CoreState、execute_command、subscribe/unsubscribe、Core prepare、Tauri setup/run/Exit）
- apps/desktop/src-tauri/src/startup.rs、window_ui.rs、hung_page.rs、launch_files.rs、alarm.rs
- apps/desktop/src/backend/Backend.ts、tauriBackend.ts、channelSubscription.ts / tests、sharedSubscription.ts / tests
- apps/desktop/src/main.tsx、apps/desktop/src/app/AppShell.tsx（startup、close request、status waiter、launch files）
- apps/desktop/src/app/closeFlow.ts / tests、useWindowStatus.ts、windowStatus.ts / tests
- crates/app-core/src/actor.rs、crates/app-core/src/actor/shutdown.rs
- 関連するTauri/UI/Actor testsと設定（静的確認のみ）

### 1回目: 契約・状態遷移・境界の整合性
- Tauri command境界: contract_version、execute_command、subscribe_events/unsubscribe_events、subscribe_stream/unsubscribe_streamの引数・返却型とBackend interfaceを照合。execute_commandはspawn_blocking経由でCoreHandleへ送り、CommandResultのrejectedとTauri task join errorを分離。イベント配送はChannel::sendのJSON範囲外値のみイベント単位でdropして購読継続、window/channel errorでは購読終了する設計を確認。
- Core event購読: posted subscriptionが登録直後のDocumentSnapshot/Statusを先行配送し、その後の順序付きCoreEventを同じsinkへ流す契約を確認。channelSubscriptionはgenerationで古いChannelを無効化し、open完了がunsubscribe後に遅れてもsubscription idをclose。retryは指数backoff、上限後failed。sharedSubscriptionはCore snapshotを後参加者に渡すためjoinAfterFirst=false、streamは高頻度かつsnapshot不要のためtrue。最後のlistenerでclose。
- Frontend state sync: Batch54のuseDocumentSession/useDocumentUpdates/resyncGate確認結果と接続し、snapshot/patch/version gap、contractVersion mismatch、購読失敗Noticeの流れを再確認。stream eventはstatus/documentとは別経路で、RecordingHead等をtaskbar/visual stateに利用。
- startup: Tauri setupでLaunchFiles/ASR info/CoreState/window state/export grantsをmanageしてからmain windowをbuild。Coreはempty_coreで先行起動後prepareで音声出力/ASRを初期化し、画面側を先に起動。LiveEngine作成はpage loadをPAGE_WAITだけ待つが上限後も進行。Windows splashはSHOW_ANYWAYで主windowを可視化し、page load時にも一度だけreveal。
- window lifecycle: CloseGuardはFrontend listener登録後だけcloseを止め、未ロード/登録失敗時は閉じられるfail-open。confirm_closeはconfirmedを立ててmain window destroy。Main Destroyedでrecorderを破棄。録音中はRecorderWindow.pinnedでCloseRequestedをpreventし、録音終了時は自動起動windowのみ閉じる。Recorderのopen/keep/closeはturn mutexで直列化し、window event threadではmutexを取らない。
- HungPage: close requestはasked/answered counterで応答を追跡し、ANSWER_WAIT後も未応答ならnative dialogへfallback。frame pingはPING_EVERYごとにpage_aliveを確認し、missed thresholdでOS decorationsを出し、復帰時に隠す。画面再生成中のExitRequestedはprevent_exit。
- shutdown: Tauri RunEvent::ExitでCoreHandle::shutdownを明示呼出（managed state Dropに依存しない）。Actor側はshutdown deadline、save worker join budget、recording/journal persistence、active marker cleanup、project lock holdを使い、残る依存workerはdetachしつつ書込み可能性がある限りlock/markerを保持。
- LaunchFiles/alarm/taskbar: 起動引数・single-instance argsは.vdocのみ抽出し、同一path dedup、MAX_PENDING=16で古いものを落とし、UI listener登録後にtakeを呼ぶ。Alarmはgeneration counterで前予約を無効化し、壁時計を500ms間隔で確認。useWindowStatusはstreamからRecordingHeadを受けてtaskbarを更新し、状態keyが同じならinvokeを抑制。Batch完了通知はactive job idの差分で1回にまとめる。

### 2回目: failure・concurrency・resource・shutdown
- command dispatchはspawn_blockingでTauri async executorを塞がず、CoreHandleのActor mailboxが単一writer順序を保持。Tauri command futureが画面closeで不要になってもspawn_blocking側の処理をキャンセルする契約はないが、command自体はユーザー操作としてActorへ投入済み。window close時のin-flight commandとActor shutdownの統合試験は不足。
- channelSubscriptionのopen pending中にunsubscribeするとclosedになり、遅延open結果はclose。retry timerはcleanupでclear。generation mismatchの古いmessageは無視。retry exhaustedはCore event channelでSUBSCRIPTION_FAILEDをhandlerへ配送。Stream channel側はonState通知を設定していないため、retry exhausted後はstream依存のtaskbar/高頻度表示が更新停止しても利用者向けNoticeが出ない。文書/StatusのCore channelとは影響範囲が異なる。
- sharedSubscriptionはlistener Setのsnapshotを反復し、listener throwを隔離。unsubscribeはentry単位でidempotent。joinAfterFirst=falseの新group作成時に旧groupは既存listenerのため生存し、各groupが独立closeされる。Tauri Channelのopenは非同期なので現行実装でhandler登録前の同期イベント喪失は通常発生しない。汎用open callbackが同期emitする場合は初回messageを落とし得るが、現行呼出し元での再現根拠なし。
- close requestはFrontendが受信直後にclose_request_receivedを返し、commitDraftsに5秒上限。timeoutしたcommitはcancel不能なのでlate Promiseとして保持し、次回close requestは先行処理完了後に再commit、同時要求はinFlightで集約。失敗初回は閉じずwarning、再要求時に失われる入力を明示して確認。blockersは予約/録音/dirty・failed・saving/batch activeを反映。
- AppShell.waitForStatusは現在statusを先に検査し、未成立ならstatusWaitersへ登録。status更新時にpredicate成立したwaiterだけをfilterで除去する。useReservation側はPromise.raceでRESERVE_WAIT_MS timeoutを設定するが、timeout時にwaitForStatusのwaiterを解除する仕組みがない。statusがpredicateを満たさないまま予約待ちが繰り返されると、statusWaitersに未解決closureが累積し、後続status updateごとに全件評価される。RES-P3-067 candidate（timeout cancellation / waiter cleanup）。後でpredicate成立すれば回収されるため、永続リークとは断定しない。
- onCloseRequested / onAlarm / onOpenFiles / onFileDrop / windowFrame.onMaximizedはlisten Promise解決前のunsubscribeもactive flagで処理し、遅れて返るunlistenを実行。CloseGuardはlistener登録後にactive=true、cleanupでfalse。登録失敗時はactive=falseとなりclose confirmationはfail-open。HungPage fallbackはCloseGuardがactiveな場合のみ作動するため、listener setup failure時にUI確認が省略されることはavailability優先の設計だが、失敗通知・integration testは不足。
- Main closeはconfirmed flag後にdestroyし、Destroyed eventでrecorder windowも破棄。RecorderWindowのturn mutexはasync command内で同期guardを保持するが内部にawaitはなく短いwindow操作だけ。Window event callback側はturn mutexを取得しないため、close eventとkeep/openのmutex deadlockは見つからない。
- HungPageのwatch_frame/close_requested、startupのSHOW_ANYWAY、Alarm timerはthread::spawnでdetachされ明示join/cancelはない。watch_frameはプロセス寿命の常駐thread。close_requested workerは最大ANSWER_WAIT後に終了。Alarmの古いthreadはgeneration mismatchを最大TICK間隔で検出して終了する。頻繁なalarm reschedule時は短時間に複数thread/StayAwake guardが重なる可能性があるが、各旧threadのsleep上限は500ms。持続的なthread leakや終了阻害は確認されず、rapid-reschedule stress test候補。
- Actor shutdownはSHUTDOWN_WAIT_TIMEOUT=30s、join budget=20s。期限切れsave/recording workerをdetachし、ShutdownLockHoldがjournal writer/recording/save/marker残存を追跡してproject lockを保持。active marker cleanupは削除成功までbackoff retryし、録音末尾はprimary/emergencyのいずれかがdurableになるまでretry。Player dropの無期限joinはBatch57の既存候補として再確認し、新規重複にはしない。
- launch_files push/takeはMutexで直列化、MAX_PENDINGでbounded。single-instance forward時にstateがまだ存在しない場合はevent emitだけになるが、通常plugin callbackはsetup後の既存processへ到達する。state未登録時のpath lossを検証するintegration testは不足。初回起動分はsetup前にLaunchFiles::newで保持。
- Alarm set_alarmはAtomicU64 generationで旧timerをcancel、SystemTimeを毎tick再評価するためsleep/時計変更後に期限超過を検知。Detached timerはprocess終了時にjoinされない。u64極端値のSystemTime addition panic/rapid replacementは境界試験候補だが、通常UI timestamp範囲での発生根拠なし。
- useWindowStatusのtaskbar invokeはPromise rejectionを握りつぶし、lastSentはinvoke失敗時も更新されるため、同じstatus keyのままでは自動再送しない。次の異なるstatusで再送されるが、最後の更新だけが失敗した場合taskbar表示が古いまま残り得る。OS API失敗を利用者へ出さない設計と見られ、再送/telemetry test候補。
- createBackendはwindow roleで選んだroot componentにだけ生成。StrictModeのeffect再実行はsubscription cleanupのidempotencyで吸収。RecorderWidget/MainEditor別windowはそれぞれ独立Backend/Channelを持ち、Coreはapp全体で1つ。

### 3回目: counterexample・false positive・test gap
- 新規P0/P1/P2なし。既存RES-P1-001、RES-P2-021..023等の本文編集/予約課題とは独立。RES-P3-004 audio export detached worker、Batch57 Player::Drop無期限join候補は再確認のみ。
- 新規P3候補 RES-P3-067: AppShell.waitForStatusが追加したwaiterにcancel/unsubscribeを返さず、useReservationの120秒timeout Promise.raceから元waiterが残る。予約開始待ちがtimeoutし、その後predicateが成立しないまま同様の試行が繰り返されるとclosure配列が累積し、status更新ごとにpredicate評価が増える。status更新で条件成立したwaiterは回収されるため通常は一時的retention。timeout/cancelでwaiterを除去する契約と、反復timeout後の配列長/評価回数testを推奨。
- 新規P3候補（正式IDなし）: Stream subscription retry exhausted時の利用者通知がなく、Core event channelは生きていてもRecordingHead由来のtaskbar elapsed/progressが停止し得る。streamは補助表示でCore state/recording自体は継続するためP3 observability/recovery候補。stream subscription failed stateを明示し、taskbar resync/Noticeの要否を検証。
- false positiveとして除外:
  - CloseGuardの未登録時fail-openは「画面が読み込めないときに閉じられなくしない」という明示設計。HungPage fallbackはguard active時の応答遅延を対象とするため、登録自体の失敗と役割が異なる。無確認closeのデータ損失を新規確定せず、listener registration failure testを残す。
  - closeFlowのcommit timeout後もworkが動くのは意図的。遅れて確定する文字を考慮し、late Promise完了後に再commitしてから閉じる。cancelできないこと自体は欠陥としない。
  - Main window Destroyedでrecorder windowをdestroyするのは録音中の小窓だけが残ることを防ぐ設計。RecorderWindow.pinnedはユーザー操作で勝手に閉じないための制御で、主window close時は強制終了が仕様。
  - Alarm旧threadは500ms以内にgeneration mismatchを検知するため、予約変更のたびに無期限増殖するわけではない。thread burst/StayAwakeの短期重複だけstress test候補。
  - useWindowStatusのlastSent更新後にtaskbar invokeが失敗すると同一状態の再送がないが、次状態で更新される。アプリのCore stateや保存データの破損ではない。
  - channelSubscriptionのlate open/close、stale generation、retry timer cleanupは既存テストでカバー。sharedSubscriptionのlast listener cleanup/late join/listener exception isolationも既存テストでカバー。
- 既存テスト（静的確認）: channelSubscriptionのready/unsubscribe、late open close、retry時のold channel無視、timer cleanup、failed。sharedSubscriptionのsingle group、last unsubscribe close、joinAfterFirst=false late listener、handler throw isolation。closeFlowのrecording stop/wait、save/re-recognition loop、commit timeout、late commit、同時close集約、再要求確認。windowStatusのrecording/taskbar progress/batch completion logic。launch_filesのvdoc filter/relative path/dedup/cap。startup.rsにはwait/page/revealの専用testなし。window_ui/hung_pageはOS/WebView integrationに依存しunit coverageが限定的。Actor shutdown testsはbounded join/late worker/project lock hold/recovery markerを含む。
- 追加テスト不足: statusWaiters timeout/cancel cleanupと反復reserve timeout memory/CPU、stream retry exhaustion時のNotice/taskbar recovery、Core event Channel JSON serialization error/disconnect/unsubscribe race、late subscribe snapshotとpatch ordering、contract version mismatchでの操作抑止、close guard listener setup failure/cleanup race、close_requested repeated request/answer timeout/dialog cancel/reopen、HungPage ping false positive/renderer recovery/exit prevention、Recorder open/keep/close/manual close raceと複数monitor/scale factor、main close中のrecorder cleanup、launch file single-instance delivery before/after UI ready・queue overflow/invalid paths、alarm rapid reschedule/system clock jump/extreme timestamp、taskbar invoke rejection retry、Exit event時にin-flight Tauri command/ASR prepare/player/export/recordingを横断する実プロセス終了試験。
- Static review only. cargo test/clippy、Vitest、Tauri build、WebView2/WebKitGTK runtime、Windows/macOS/Linux実機window lifecycle、single-instance OS file association、実録音中close/recovery、native hung-page recovery、OS notification/taskbar、sleep/resume/clock adjustmentは実行していない。

### Batch 58 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Tauri command/event bridge | contract型・spawn_blocking・Channel subscription順序を確認 | serialization/disconnect/in-flight shutdown integration |
| Frontend subscriptions | generation/retry/late close/shared listener lifecycleを確認 | stream retry exhaustionの可視化 (P3 candidate) |
| Startup / ASR prepare | Core先行起動・page wait・splash fallbackを確認 | PAGE_WAIT/SHOW_ANYWAYの実機・race test |
| Close / hung page | close guard、commit timeout、native fallback、reopenを確認 | listener failure・renderer recovery integration |
| Window / recorder | pinned/auto-open/manual ownership/turn serializationを確認 | open/keep/close race、multi-monitor runtime |
| Actor shutdown | bounded join、durable tail、marker/project lock holdを確認 | Tauri Exit横断fault injection、既存Player Drop候補 |
| Launch files / alarm | bounded queue、dedup、generation cancellationを確認 | single-instance delivery、rapid timer replacement |
| AppShell waiters | status waiterの即時判定/成立時回収を確認 | timeout/cancel cleanup不足 (RES-P3-067 candidate) |
| Taskbar / notifications | stream-driven updateと重複抑制を確認 | invoke failure retry、stream disconnect recovery |

**結論:** Tauri command/event bridge、Core startup/ASR prepare、Frontend subscription/state sync、close confirmation/hung-page recovery、main/recorder window lifecycle、single-instance launch files/alarm、taskbar/notification、Actor bounded shutdownを3 passで静的Deep Review。新規P0/P1/P2なし。新規P3候補はAppShell statusWaitersのtimeout後残留（RES-P3-067）1件。Stream channelのretry exhausted時に利用者通知がない点はP3 observability候補として記録。既存shutdown/Player/AudioExportの課題は再確認のみ。コード修正なし。テスト/CI未実行。mainへのマージなし。次は未レビューのアプリ画面統合・各画面/モーダル・ファイル操作/OS連携を依存境界で分割して継続する。

## Batch 59: Home / Import / FilePicker / Project metadata / Libraries / Export UI integration

### 対象ファイル
- apps/desktop/src/components/HomeScreen.tsx / HomeNewProject.tsx / ImportReview.tsx / FilePickerDialog.tsx と関連CSS
- apps/desktop/src/app/AppShell.tsx の Home・import・open・save/export・screen navigation接続
- apps/desktop/src/app/importFlow.ts / pathKinds.ts / projectMetadata.ts / projectMetadata.test.ts
- apps/desktop/src/components/ProjectInfoPanel.tsx / ProjectCare.tsx / LibrariesScreen.tsx / DictionaryDialogs.tsx / VoiceprintList.tsx / AsrSettingsPane.tsx
- apps/desktop/src/app/exportCommands.ts / transcriptExport.ts / transcriptExport.test.ts / ExportDialog.tsx
- apps/desktop/src/backend/Backend.ts / tauriBackend.ts / mock/MockBackend.ts / mock/mockFs.ts / mock/projectOps.ts と関連テスト

### 1回目: UI・command契約・データフロー
- HomeScreenはproject/recent/recovery/leftover/backupsをevent由来propsで描画し、RecentProject stateごとにOpen/ReadOnly/Refresh操作を分ける。本文検索は2文字以上で300ms debounceしSearchProjects command、結果はquery一致時だけ表示。最近一覧のfilterはname/folder部分一致。
- HomeNewProjectは録音/予約/メディア導線を分離。nativeDrop有効時はDOM FileListからの取り込みを避け、Tauri onFileDropを使用。MockではDOM dropのFile.nameだけをonDropPathsへ渡す契約であり、Mockの実ファイル内容を読み込む機能ではない。
- AppShell acceptMediaは先頭pathを使って出力folder writableを確認し、単一ならInspectAudio、複数/batchならbatch output folderを確認。ImportReviewは単一ファイルのinspection verdictがsupported/environmentDependentのときだけImportを許可し、title長・busyも制御。batchはpath一覧と出力先をEnqueueBatchへ渡す。
- runImportはImportAudio accepted後に任意titleをSetProjectMetadata、SaveAs、save status settle待ち、StartRecognitionの順に行う。batchはEnqueueBatch accepted後にHomeからBatch screenへ移る。失敗時はaccepted結果を見て処理を止める箇所と、metadata command結果を確認せず続行する箇所が混在する。
- FilePickerDialogはBackend.fileRoots/listDirectoryを使う独自picker。filterは拡張子、directoryは常時表示、openManyはCtrl/Meta/Shift selection、saveはfolder navigation時にfile nameを維持、folder modeは選択folderを返す。Enterでtyped pathを確定、double clickでfile open / directory navigate。
- Backend.choosePathsがundefinedならUI prompt/FilePicker fallback、nullならcancel、string[]ならOS選択結果。AppShellはOS選択arrayを改行joinした後、改行/comma/semicolonで再splitしている。独自FilePickerも同じdelimiter parserを使う。
- ProjectInfoPanelはProjectMetadataViewをstructuredCloneしたdraft、tidyMetadata serialization、metadataProblem、800ms debounce/blur/shortcut/unmount commitでSetProjectMetadata。echo配列で自分のevent反映と外部更新を区別し、recordedAt/recordedEndAtだけの自動補完では入力中draftを保つ。readOnlyは編集/commit禁止。
- Project metadataはcore上限と同じ200-char line、4000-char text、100 items、重複/empty custom keyをUIで検査。recordedAt parserはNFKCと和文/全角表記を扱い、invalid dateは元文字列として保持。custom field key候補はlocalStorageに最大50件。
- LibrariesScreenはvoiceprint/dictionary/settings tabsを切替。dictionary selectionはactive project dictionariesと同期、termsはselectedDict一致時だけ表示。CreateDictionary後は最大1秒pollして新規idを待ち、initial terms/CSVを順に投入。辞書CSV exportは対象dictionaryのterms responseを待って書出し。voiceprint backup/restoreはpassphraseを先に確認し、辞書/voiceprint/settings操作はCore commandへ委譲。
- ExportDialogは形式・話者・時刻・文書情報を選択。exportCommandsは書出し前にcommitDraftsしてlatestDocumentを取得し、audioはExportAudio command、text/docx/csv/subtitleはfrontend buildExport、保存はBackend.writeFileかbrowser download。CSV formula injection escaping、Markdown escaping、DOCX ZIP/OOXML、subtitle split/time allocationの実装とtestを照合。

### 2回目: failure・race・path/resource・save/export
- FilePickerDialogの初期directory読込はalive flagでunmount後のsetStateを抑止し、候補dirを順番にlistDirectory。go()の複数連打にはrequest generationがなく、遅い先行listDirectory応答が後発navigation後に到着するとdir/entriesを巻き戻す可能性がある。UIの高速連打時に限るP3 race候補。goの例外rejectも呼出側でcatchされないため、Backend filesystem errorはunhandled rejectionになり得る。
- FilePicker crumbsはdirをslashで分割後、先頭からpathを再構成するため、POSIX absolute path /home/user/... の先頭slashが消える。breadcrumbをクリックするとrelative pathをlistDirectoryへ渡す。Windows drive path (C:/...)では先頭driveを保持する。Linux/macOSのabsolute pathでbreadcrumb navigationが壊れる明確なP3候補 RES-P3-068。
- paths(raw)およびAppShell chooseMediaのOS string[]再結合後parseは改行/comma/semicolonをseparatorとするため、合法なfilename/path内のcomma/semicolonを区切りと誤認して1つのpathを複数に分割する。Tauri choosePathsの配列は最初から構造化されているのにjoin後splitでpath情報を破壊する。単一import/複数import/FilePickerの手入力に影響するP3候補 RES-P3-069。
- FilePickerのdirOf/crumbsはWindows区切りを先にnormalizeしない。Tauri path bridgeがslash-normalized pathを返す場合はWindowsで概ね動くが、backslash raw pathのbreadcrumbは単一crumb化する可能性。Tauri path normalizationとplatform integration test不足として記録。
- openMany Shift range selectionでlastClickedが現在shown listに存在しない場合、index=-1をsliceへ渡し末尾側から予期しない選択集合になる可能性。directory移動時はselected resetするがlastClicked.currentはresetされず、filter/dir変更後のShiftクリックで古いpathを起点に誤選択し得る。P3 candidate。
- FilePickerのlistDirectory連続要求はcancelされず、unmount guardは初期ロードだけでgo()にはない。dialog unmount後のgo応答がsetStateを呼ぶ可能性。遅延応答で表示folderが古くなるraceを優先して扱う。
- ProjectInfoPanel commitはonSave Promiseのrejectをcatchしていない。正常なBackend契約はCommandResultをresolveするが、Tauri invoke rejection/bridge failureではechoesにvalueを残し、sent.currentもvalueのまま、error表示も出ず、同じ値の次回commitをskipする可能性。rejected CommandResultではechoを削除しsentを戻す実装あり、Promise rejectは別経路。
- ProjectInfoPanel unmount cleanupでcommitRef.current()を呼ぶ。readOnly/invalidならno-op。pending timerはcommit内でclear。unmount時のasync onSave完了後にsetErrorが走る可能性はあるが、state update後のunmountはReactで無視される。複数in-flight commitsはecho FIFOで外部更新を区別するものの、古いcommit rejectionがsent.currentを巻き戻す条件はsent.current===valueに限定。
- AppShell runImportはImportAudio accepted後のSetProjectMetadata結果を検査せずSaveAsへ進む。通常ImportReviewのtitle validationとCore validationは同一制約で拒否は通常起きないが、contract mismatch/metadata command failureではtitle未保存のままproject保存・画面遷移・recognitionへ進む可能性。P3 failure-path candidate。
- AppShell placeForはdirectoryWritableがrejectするとacceptMedia全体がrejectし、drop/choose handler側でcatchしていない。tempDir rejectも同様。OS permission/path raceではImportReviewを出さずunhandled rejectionになる可能性。Backend API error handling/integration test不足。
- LibrariesScreen CreateDictionaryはcreate command accepted後にdictionaries event更新をpollする。timeout時にinitial terms/CSVは適用されず、作成された空辞書が残る。後からeventが来ても再試行なし。command acceptedとprojection更新遅延の競合に関するP3候補。
- LibrariesScreen CSV exportはdictionaryTermsが前回と同一objectでないこととdictionaryId一致を確認してから出力。RequestDictionaryTermsがrejected/timeoutの場合exporting stateが残り続ける。異なる辞書への切替/同時exportでは単一exporting stateが後の要求で上書きされ、先の応答は捨てられる。
- RestoreVoiceprints / SetVoiceprintActive / DeleteVoiceprint等はCoreのworking/state gateに依存。UI側は一部Refreshボタンのみworking disableで、連続操作はCore拒否を受ける設計。二重実行・dialog close後late responseのintegration coverage不足。
- ProjectCareのRestoreRevision/RestoreBackupはHomeScreen側onCommand wrapperでrunGuardedを通す。HomeScreenから復旧を押すとaccepted時editorへ遷移。BackupProjectはpath存在でdisableだがreadOnly時はUIから呼べる可能性がありCore rejectionに依存。
- Export timestamp formatter clock(samples, rate)はrate=0/non-finiteや極端samplesを防御しない。Core DocumentViewのaudio sampleRateは正値契約だがMock/malformed eventで無効rateが来るとInfinity/NaN表示。subtitle cueはend>startのsegmentだけを出力し、逆転/zero durationを除外。
- exportCommands.writeOutはpath選択後にwriteFile失敗をcatchしerror notice。音声ExportAudioはpath取得後void session.runで、非同期command Promiseのrejectをcatchしない。Browser downloadはdownloadBytesへ委譲。
- transcriptExport splitCueはend-startが負の場合cues側filterで排除される。rateが0の場合はNaN/Infinityで時間計算。speakerBlocks partial spanのoffsetはcallerが正規化済みselectionを渡す契約。CSV formula injection test、Markdown multiline escape、DOCX ZIP CRC test、subtitle timing/splitting testは存在。Large document peak memory/ZIP32 size limitsは別途stress test不足。

### 3回目: counterexample・false positive・test gap
- 新規P0/P1/P2なし。RES-P2-012..023のRust/VDoc/ASR/segment editing findingsはこのUI境界で重複登録しない。RES-P3-067 statusWaitersはBatch58で登録済み、ここでは再確認のみ。
- 新規P3正式候補 RES-P3-068: FilePickerDialog crumbsがPOSIX absolute pathのroot slashを落とし、Linux/macOSでbreadcrumb navigationがrelative pathになる。
- 新規P3正式候補 RES-P3-069: FilePicker/AppShellのcomma/semicolon delimiter parserが合法なpath中の文字をseparatorと誤認し、OS dialogの複数pathもjoin後splitで破壊する。
- P3候補（正式IDなし）: FilePicker go() concurrent directory requestのresponse ordering、Shift selection anchor stale、ProjectInfoPanel onSave Promise reject後のsent/echo stale、AppShell SetProjectMetadata rejectionを無視するimport flow、placeFor permission/temp lookup rejection未処理、LibrariesScreen dictionary create/export response timeout/rejection state cleanup、audio export command rejection handling、clock invalid rate defensive guard。
- false positiveとして除外: HomeNewProjectのMock DOM dropがFile.nameのみを渡すのはMock BackendのfixtureとnativeDrop分離のため。ImportReviewで単一inspectionがnullならdisable、batchはCoreが各fileを検査する契約。canImport(environmentDependent)はCoreがこのPCで実デコード可能と判定した場合だけ許可。HomeScreen検索はquery一致を要求するため古い結果を表示しない。ImportAudio accepted後のSaveAs失敗でも取り込み済みdocumentは存在する。ProjectInfoPanelのCommandResult rejected経路はecho削除/sent rollback/error表示。sourceFolder/joinPathはslash/backslash両対応。audio ExportAudioを待たないのはActor通知で完了する設計。
- 既存テスト（静的確認）: importFlowのverdict/name/folder/fallback、projectMetadataのtidy/limits/duplicate/recordedAt/localStorage/metadataRows、transcriptExportのspeaker partial spans/SRT/VTT/CSV/formula injection/DOCX ZIP CRC/Markdown escaping/subtitle split、MockBackend project metadata rejection、TauriBackend channel open/close lifecycle、Dictionary CSV parse/safety/library selectionを確認。FilePickerDialog自体のunit testは見当たらず、ProjectInfoPanel component-level async failure testsも確認できない。
- 追加テスト不足: POSIX root breadcrumb and parent navigation、comma/semicolon filenames through native choosePaths and typed multi-path input、FilePicker go() out-of-order responses/unmount/permission failure/Shift anchor reset、AppShell import title command rejection and SaveAs failure/late inspect response/new selection race、directoryWritable/tempDir rejection、ProjectInfoPanel transport rejection followed by retry/unmount/rapid edits/external metadata update、LibrariesScreen dictionary create event delayed beyond 1s/CSV request rejection and overlapping exports/voiceprint concurrent actions、audio export command invoke rejection、large DOCX/CSV/SRT output memory and ZIP32 boundary、clipboard unsupported/permission denied。
- Static review only. Vitest、TypeScript/lint、Tauri build、Windows/macOS/Linux実機file picker、OS native drag/drop、permission denied/network share、clipboard API、巨大文書exportは実行していない。

### Batch 59 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Home / Recent / Recovery | command/event projectionとquery debounceを確認 | stale search work抑止、画面統合test |
| Import / Batch | Inspect→review→Import/SaveAs/Recognitionとbatch flowを確認 | metadata command rejection handling、permission lookup failure |
| FilePicker | roots/list/filter/multi-select/save/folder/submitを確認 | POSIX breadcrumb root loss (RES-P3-068)、path delimiter ambiguity (RES-P3-069)、navigation race |
| Project metadata | limits/tidy/echo/debounce/commit lifecycleを確認 | transport reject後のretry/echo cleanup |
| Libraries / Dictionary | selection、terms request、create/import/export、voiceprint操作を確認 | delayed/rejected response cleanup |
| Transcript export | text/Markdown/subtitle/CSV/DOCX/audio routeを確認 | malformed rate、audio command rejection、large output stress |
| Backend / Mock | choosePaths/writeFile/listDirectory/drop contractを確認 | path fidelity・platform integration test |

**結論:** Home/Recent/Recovery、media import/Batch、FilePicker、Project metadata、Libraries（voiceprint/dictionary/settings integration）、transcript/audio exportのUI・Backend境界を3 passで静的Deep Review。新規P0/P1/P2なし。新規P3はPOSIX breadcrumb root loss（RES-P3-068）、comma/semicolonを含むpathのdelimiter誤認（RES-P3-069）の2件。その他の非同期失敗・race・large exportは追加検証候補。コード修正なし。テスト/CI未実行。mainへのマージなし。次は各画面の残り（Editor/Timeline/Transcript、Recording、Batch、Settings/Dialogs、Notice/Modal、CSS/a11y）を複数Batchへ分割して継続する。

## Batch 60: Editor / Timeline / Transcript 統合レビュー（2027-01-02）

### 対象と境界
- MainEditor の編集モード・選択状態・revision同期・draft commit・Undo/Redo・ショートカットdispatch。
- Timeline / TimelineEdit / timelineView / useFollowPlayback / Transcript の統合経路。
- timelineView.test.ts、関連する契約・projection・domain不変条件を照合。
- 既レビュー済みの SegmentText/Unicode offset helper、TranscriptParagraph内部、PlayerBar内部は再レビュー対象にせず、統合境界に限定した。

### 1回目: composition・状態契約・データフロー
- MainEditor は document revision を latestDocument ref に追従させ、runOnText は draft commit 後に最新revisionを採用して編集commandを送る。StartRecognition/ReRecognize/RecoverAsrJournal は本文draftを先にcommitし、StartRecognitionではtrim settleも要求する。
- Timeline選択はTimelineEditのcaret/rangeから作り、selection segmentIds/chunkIdsは時間範囲との交差で抽出。MainEditorは選択segmentIdsを本文側のselectedSegmentsへ反映し、最初の発話をactiveSegmentIdにする。
- Timeline boundary移動はMoveChunkBoundary/MoveSegmentBoundaryへ接続し、拒否時はエラー表示。チャンク境界の移動前には本文caretをUndo用に記録し、拒否時は記録を破棄する。
- Transcriptのactive segment通知はSetLoopSegmentへ接続。Timeline帯クリックは本文へjumpしてからseek。再生追従はuseFollowPlaybackからtimelineView.followTargetを使用する。
- 重要な契約矛盾を確認: crates/domain/src/transcript/document.rs の TranscriptDocument は Segment を「文書順」で保持し、同時発話では時間範囲が重なり得るだけでなく、明記されたコメントで「時間順とは限らない」としている。crates/app-core/src/projection.rs::document_view は document.segments().iter() をそのまま DocumentView.segments に射影し、時間順へのsortを行わない。
- しかし apps/desktop/src/app/timelineView.ts::visibleRange は「開始順」かつ「終わりも単調」と仮定して二分探索し、Timeline.tsx はこの結果をそのままBandsのsegments.slice(first,last)に使う。segmentAtTimeもvisibleRangeを利用する。startedIndex/followTarget/useFollowPlaybackもsegmentsのstart昇順を仮定する。bandLanesも開始順を前提とする。
- したがってTimelineの時間順配列前提とDocumentViewの文書順契約が一致していない。文書順と時間順が異なる有効なDocumentViewで、表示対象の欠落、時刻からの発話選択誤り、再生追従対象の誤りが発生し得る。新規P2正式指摘 RES-P2-024 とした。

### 2回目: race・failure・resource・操作境界
- MainEditorのkeydown listenerはmount時に一度登録し、commandsRef.currentを毎render更新する方式。unmount時にlistenerを解除する。Transcript/Timelineのref APIも最新callbackを保持する構成で、固定closureによる主要なstale stateは確認されなかった。
- Timelineのscroll listener/ResizeObserver/wheel listenerはcleanupで解除。useFollowPlaybackはstore subscription、ResizeObserver、scroll listener、glide処理をcleanup。Timelineのfollowing timeoutもMainEditorでcleanupする。
- Timeline virtualized band renderingはview top/heightをoverscan付きで更新する。scroll時はstale判定後にflushSync(update)し、帯が一時的に空になるのを避ける構成。ただし、元配列順序の不一致はこの仮想化境界で直接顕在化する。
- TimelineEdit::commitはonMoveEdge/onMoveInnerのPromise完了後にcaretを更新してreleaseする。commit中に別境界へholdし直す操作を禁止するin-flight token/generationは見当たらず、先行commitの完了が後から選んだ新しいgripをreleaseし得る。通常はActor revision guardが二重編集を拒否するが、UI上の選択状態が失われる低リスクrace候補 RES-P3-070。
- MainEditorのrunOnTextはcommitDraftsをawaitしてからlatestDocument.current.docRevisionを読むため、draft commitを跨ぐrevision staleを抑止する。複数操作が同時にcommitDraftsを呼ぶ場合の重複commitはTranscript側のdraft coordinator契約に依存し、今回の範囲では新規のデータ損失経路を確定できず正式指摘にはしない。
- Timelineのqueue/recognitionはrangeBlocked、recognizeBlocked、shortestChunkを確認してからenqueueする。onRecutのreject/timeout後のqueue state cleanupはuseRangeQueue側の追加確認が必要で、P3候補として保留。
- MainEditorのsetTimeoutによるfocus/rename復帰はunmount時cancelが無い箇所があるが、DOM query後のoptional focusまたはReact state updateであり、データ破壊につながる確証がないため正式指摘にはしない。

### 3回目: 反証・false positive・テストギャップ
- RES-P2-024を反証: domain document.rs の不変条件はChunkの時間順・非重複のみを保証し、Segmentは文書順で時間順とは限らないと明示。projection.rsは文書順のまま射影する。従ってUI側で暗黙の時間順を仮定していることを、domain invariantで防げない。
- 同時発話が重なるケースだけでは不十分で、文書順が時間順と異なるケースでもvisibleRangeのbinary search条件が破れる。例えば文書順のstartが [100, 0] のように逆転する場合、lower-boundの比較が単調でなく、表示範囲から該当segmentを落とす。endの単調性もdomainで保証されていないため、endを用いたlower-boundにも同じ問題がある。
- 影響箇所: Timeline.tsxのvisibleRange→Bands描画、Timeline.tsxのsegmentAtTime→帯のない場所クリック/seek先の本文選択、useFollowPlayback.ts→followTarget→startedIndexによる再生追従。bandLanesも開始順前提であり、lane割当の表示不整合を増幅し得る。
- timelineView.test.tsのvisibleRange/segmentAtTime/startedIndexテストは、全て時間順・end単調な配列のみを使う。文書順と時間順が逆転するケース、endが非単調な重なりケース、projectionを通した実配列のテストはない。既存テストは前提契約の欠落を検出できない。
- RES-P3-070を反証: TimelineEdit.commitのawait後に無条件でplace/releaseするコード経路と、commit待機中もgrip操作が可能なkeyboard/pointer経路を確認。先行commitの結果が後発grip状態を消す可能性はある。ただしデータ変更自体はCore revision guardで保護されるためP3に限定する。
- false positiveとして除外: MainEditor.runOnTextのrevision取得はdraft commit後であり、最初に渡されたbaseDocRevisionを無条件で再利用してはいない。Timeline boundary rejection時にはcaret undo markerをforgetする。Timeline event listener/observer/store subscriptionはcleanupされる。既存P2-021〜023の本文Unicode境界指摘は別責務であり重複登録しない。
- 追加テスト不足: 非時間順DocumentViewのvirtualized bands、重なり・end非単調データでのvisibleRange/segmentAtTime、文書順から時間順へのindex projection、再生追従時のstartedIndex/followTarget、boundary commit待機中の別境界選択と遅延resolve/reject、Timeline unmount中のrange queue completion。
- Static review only。Vitest、TypeScript、lint、Tauri build、巨大transcriptの描画性能、実機のキーボード/ポインター/スクロール操作は実行していない。

### Batch 60 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| MainEditor composition | draft commit→latest revision→commandの順序とedit mode/selection同期を確認 | 同時draft commitの統合テスト |
| Timeline rendering | overscan/observer/scroll cleanupを確認 | 文書順と時間順の契約矛盾 RES-P2-024 |
| Timeline selection/navigation | caret/range、segment/chunk交差、クリック/seek連携を確認 | 非時間順データでのhit test |
| Playback follow | store subscriptionとcleanupを確認 | startedIndex/followTargetの時間順前提を解消 |
| Boundary editing | lock/range/commit/reject/undo markerを確認 | commit中grip変更race RES-P3-070 |
| Transcript integration | selection、active segment、loop、draft commit boundaryを確認 | UI統合テストと長文性能検証 |

**結論:** Editor / Timeline / Transcript統合を3 passで静的Deep Review。新規P0/P1なし。新規P2はRES-P2-024（文書順Segment配列を時間順と仮定するTimeline検索・仮想化・再生追従の不整合）1件。新規P3はRES-P3-070（Timeline boundary commitの遅延完了が後発gripを解除するrace）1件。コード修正なし。テスト/CI未実行。mainへのマージなし。次BatchはRecording/RecorderWidgetを予定。

## Batch 61: Recording / RecorderWidget / Source Picker統合レビュー（2027-01-02）

### 対象と境界
- apps/desktop/src/components/RecorderWidget.tsx / CSS、RecordingSourcePicker.tsx / CSS / tests、StopRecordingDialog.tsx。
- apps/desktop/src/app/recordingStatus.ts / tests、windowStatus.ts、useDocumentSession.ts、useTextReveal.ts。
- crates/app-core/src/actor/recording.rs、crates/app-core/src/recording.rs、actor.rsの録音イベント・コマンド境界。
- 音声Recorder内部の永続化/SourceSlot/再開実装はBatch55/56のレビュー対象と重複するため、今回の主対象はActor接続・状態遷移・UI反映。既存P3候補を再確認した場合は重複新規計上しない。

### 1回目: UI・状態契約・データフロー
- Actor::start_recordingはmicrophone availabilityとCore::check_recording_startを確認し、input level testを終了してから選択デバイスをopen/format conform。recording config、active marker、Recorder::startの成功後にCore::begin_recordingし、Recorderとactive markerをActorに保持する。失敗時はmarkerを除去する経路を確認。
- Core::begin_recordingはsample rateを検証し、audio/project/documentを新しい時間軸に初期化し、必要なら録音中ASR Jobを生成。recording sessionにはpath/rate/channels/device/captured/persisted/phase/auto_resume等を保存し、開始時刻・AudioSnapshot・StatusChanged/ProjectChangedを発行。
- StopRecordingはCore側をStoppingにし、Actor側finish_recordingがreopenをcancel、Recorderへrequest_stopを送って別workerでstop/joinとRecognizer::finishを行う。StoppedイベントでRecordedAudioをCoreへ反映し、音声snapshot/status/project、gap notice、unsaved tail noticeを発行する。
- Pause/ResumeはCore phaseとRecorder操作をactor command経路で同期。DeviceLostはPaused + WaitingForDevice、SourceRestoredはWaitingForSound、AutoResumedでRecordingへ戻す。手動pause/resume時はauto_resumeを解除し、WaitingForDevice中の手動resumeは拒否。
- 永続化失敗は録音を継続したままPersistenceState::Failedとnoticeを発行。PersistRecoveredで復帰。UnsavedLimitではStoppingに遷移してfinish_recording。末尾未永続化はCore::audio_tailに保持し、保存拒否、retry worker、成功時audio_tail_writtenで保存可能にする。
- RecordingSourcePickerはInputDevicesChangedをuseDocumentSessionが保持し、selected/selectedMissing/loopbackSupportedをUIに射影。選択はSetInputDevice、meterはSetInputLevelTest true/false。meeting IDはmic/outputを別フィールドとして保持。
- RecorderWidgetはuseDocumentSessionでStatusChanged/DocumentSnapshotを購読し、recording state・autoResume・capturedUntil・audio sampleRateを表示。停止確認中も録音継続、stop確認でStopRecording。空でない文書からの開始はNewProject→StartRecordingの順。
- confirmedLinesはtrim済みの確定発話のみ、end順で最新200件を表示。useTextRevealはactive期間に追加された発話だけを流し、rate=0/cleanupでfinish。windowStatusのtaskbarStatus/closeBlockersもrecording stateを参照する。

### 2回目: race・failure・resource・保存境界
- Recorder::start前にactive markerを作成し、Recorder::start失敗時にmarkerを削除。Core.begin_recording拒否時もRecorder dropとmarker削除を行う。成功時はmarkerを保持し、保存/終了のrecovery cleanupへ委譲する。
- finish_recordingはRecorder所有権をArc<Mutex<Option<Recorder>>>に保持したままspawnを試す。spawn成功後だけworkerへ所有権を渡し、spawn失敗時はactor thread上でRecorder::drop/joinを起こさずrequest_stop_and_detachし、unfinished.recordingとactive markerで回復可能性を維持する。
- workerはRecorder.stopを先に実行し、StoppedイベントがActor queueへ送られた後にRecognizer.finishを実行。Recognizer::finishのdelivery barrier後にJobFinishedを送る順序で、最終ASR callbackとJobFinishedの逆転を抑止。
- SourceLostではCoreをPaused/WaitingForDeviceへ遷移させ、既存reopen workerをcancelしてから新workerをspawn。workerは設定デバイス→既定デバイスの順で再openし、SourceSlot.offer。SourceRestoredでreopen cancel。spawn failure時はログだけで、CoreはWaitingForDeviceのまま再試行workerが存在しない経路を再確認（Batch55でP3候補として認識済み）。
- recording tail retryはtail cloneをworkerに渡し、Message::TailRetriedで同じtailか確認してからCore audio_tailを解除。文書切替後の古いretry結果はtail identity比較で無視。thread spawn失敗時はtailを保持し、次のretry機会に再試行できる。
- RecordingSourcePickerのonCommandはrefで最新callbackを保持し、RequestInputDevices effectはmount時のみ。metering effectはmetering/selected/kindを依存としてtrueを開始しcleanupでfalse。command promiseはCommandResultへresolveするuseDocumentSession.runがbackend rejectionをrejected resultへ変換するため、UI側のthen(report)は通常例外を外へ漏らさない。
- useDocumentSessionはInputDevicesChanged/StatusChangedを購読し、unsubscribeとpartial RAF cancelをcleanup。runはbackend.invoke rejectionをCommandResult rejectedへ変換し、RecorderWidget/Pickerがresult rejectionをUI表示へ反映する。
- RecorderWidgetのstop/pause/startはsession.runを通りbackend transport rejectionを吸収。recording active時はclose buttonを非表示、busy(starting/stopping)時はrecord/pause操作をdisable。StopRecordingDialogのconfirm/cancel/secondaryの各操作は親commandへ分離される。
- confirmedLinesのsortはfilterで作った新規配列に対して行われるためDocumentView.segments自体を変更しない。200件上限で小窓のDOM量を抑制。SignalIndicator interval、useTextReveal、session event subscriptionのcleanupを確認。
- 新規P0/P1/P2は確定しなかった。既知P3の再確認以外に、データ損失へ直結するUI raceは静的コード上で確認できず。

### 3回目: 反証・false positive・テストギャップ
- SourceLost→spawn_reopen→SourceRestored/AutoResumedの順序を検討。SourceRestoredはreopen cancel後にWaitingForSoundへ、AutoResumedはPausedかつauto_resumeがSomeの場合だけRecordingへ遷移する。手動pauseでauto_resumeを解除した後に遅延AutoResumedが届いても無視されるため、Core phaseだけが勝手にRecordingへ戻る経路はない。
- SourceFailed/UnsavedLimitはCoreをStoppingにしてからfinish_recordingへ進む。Stopped eventはCore::recording_stoppedでsession.takeし、録音音声をdocumentへ設定。Stoppedが遅れて届いた場合に二重takeで重複反映する経路はない。
- Stop worker spawn失敗時はRecorderをdetachしunfinished.recordingを保持する。actor threadでnative worker joinを行わない設計は妥当。ただし回復markerを保持し、workerがjournalを非同期完了する可能性があるため、クラッシュ/終了直前の実機検証は必要。
- recording_progressはcaptured/persistedをStatusViewへ反映し、full status通知は1秒間隔に抑制。高頻度のRecordingHeadはStreamEventで別送。UI timerに依存せずsample rateに従って時間表示する。
- UI startのNewProject→StartRecordingはsession.runをawaitするためcommand orderingを保持。二重クリック等の重複startはCore.check_recording_startでrecording存在/recognition busy/非空documentを拒否する。NewProject自体の保存確認は既存command契約に委ねられる。
- RecordingSourcePickerのselected/kind変更でmetering effectのcleanup false→setup trueが順序付きcommandで送られる。Actorが単一writerで処理するため、通常の連続切替で最後の選択状態とmeter test状態が逆転する証拠はない。
- windowStatus.confirmedLinesはendで並べ替えるため、録音中の確定文表示は文書順に依存しない。表示上限200件は全documentをfilter/sortするので、長時間録音時の計算量はO(N log N)で残るが、DOMは200件に制限。性能測定がないためP3候補として残す（新規IDは付けない）。
- useTextRevealはcreateRevealを初回renderで作り、hostOfはRecorderWidgetでmodule-level lineHost固定。onTipはlatestTip ref経由なのでstale callback問題なし。finishはrate<=0とunmountで呼ばれる。
- RecordingSourcePicker.test.tsxはactiveSource、meetingId/meetingParts、default fallback、meeting/mic/loopback表示、unsupported環境、loading、compact missing deviceを確認。recordingStatus.test.tsはidle/recording/paused/stoppingのnote遷移を確認。Core recording testsは48kHz/2chのAudioSnapshot、unsaved tail save block、1秒ごとのstatus通知を確認。Actor stop worker fault testはspawn failure時にclosureが実行されないことを確認。
- 追加テスト不足: spawn_reopen failure後の再試行/明示的回復、source loss連続発生・restoreとcancel競合、stop worker spawn failure後のjournal recovery marker/unfinished flag、tail retry thread spawn failureと再試行、録音中のdevice hotplugと選択デバイスfallback、UI double-click/Start拒否/Stop拒否の実イベント順、長時間録音でconfirmedLines sort性能、録音中ウィンドウ終了/クラッシュ境界。
- false positive除外: RecorderWidgetのNewProject→StartRecordingはawait順。useDocumentSession.runはtransport rejectionをcatch。confirmedLines.sortは新規配列。recording_auto_resumedはphase/auto_resume guard。active markerはRecorder::start前に作り失敗時に削除。録音stop workerはRecognizer delivery barrierを守る。

### Batch 61 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Recording start/stop | marker・Recorder・Core sessionの順序、worker ownershipを確認 | spawn fault後の実機journal recovery |
| Pause/resume/device loss | WaitingForDevice/WaitingForSound/AutoResumed契約を確認 | reopen spawn failure回復（RES-P3-071） |
| Audio persistence | persisted/captured、failure/recovered、tail retry/save blockを確認 | disk full・権限・再接続の故障注入 |
| ASR integration | live feed/lost range/catchup/final barrierを確認 | multi-channel/overrunの実機検証 |
| Source picker/meter | device selection・meter lifecycle・missing deviceを確認 | hotplugと選択切替のUI統合test |
| RecorderWidget/status | status/stream/confirmed lines/taskbar/close blockerを確認 | long recording performance・multiwindow test |

**結論:** Recording / RecorderWidget / Source PickerのUI・Actor・Core統合を3 passで静的Deep Review。新規P0/P1/P2なし。Batch55でP3候補としていたrecording reopen thread spawn failureを再確認し、RES-P3-071として正式登録（spawn failure後にWaitingForDeviceから自動回復しない）。その他の新規P3確定なし。confirmedLinesの全件sort性能、worker spawn fault後の実機recovery、hotplug競合は追加検証候補。コード修正なし。テスト/CI未実行。mainへのマージなし。次BatchはBatch processing UI / job progress / cancel / output integrationを予定。


## Batch 62: Batch processing UI / job progress / cancel / output integration（2027-01-02）

### 対象と境界
- `apps/desktop/src/components/BatchScreen.tsx` / `BatchScreen.test.tsx` / CSS、`AsrJobsBar.tsx` / tests、`FileProgressLabel.tsx`、`ExportDialog.tsx`。
- `apps/desktop/src/app/fileProgress.ts` / tests、`exportCommands.ts`、`transcriptExport.ts`、AppShellからのBatchScreen command/dialog wiring。
- `crates/app-core/src/actor/batch.rs`、`crates/app-core/src/batch.rs`、`crates/batch/src/db.rs`、`publish.rs`、`crates/app-core/tests/batch.rs`。
- Mock batch command/state implementationとcontract/ADR/UI-state contractを照合。Batch DB identity/recoveryの内部全域はBatch28/44/52/53/55/56でレビュー済みのため、今回はUI/Actor command境界・実行worker・progress/cancel/outputの接続に絞り、既存所見を重複登録しない。
- TranscriptExportのフォーマット生成はBatch50/52の既存レビュー範囲を尊重し、今回の主眼は現行呼び出し元・ファイル出力境界とする。

### 1回目: state / contract / dataflow
- BatchScreenはBatchView.jobsを投入順で表示し、queued/running/publishing/completed/failed/interrupted/cancelled/needsInput/unconfirmedを状態ラベルへ写像。recognizingの実測progressのみ割合表示し、checking/saving等は不定またはダッシュとする。completedは100%。Core側BatchRun.viewはrecognizing以外をindeterminate、completedを100%にし、Progress契約と一致。
- BatchScreenの操作表示はstate別に分岐。RetryBatchJobはfailed/unconfirmed/interrupted、RelocateBatchInputはneedsInput/failed、CancelBatchJobはqueued/interrupted/running、RemoveBatchJobは終了状態だけ。publishing中は取消・削除を出さない。unconfirmed削除のみConfirmDialogでdiscardResult=trueを明示する。
- 全体操作はPauseBatch/ResumeBatch/CancelBatch、RetryFailedBatch。failed集計はfailed+unconfirmed、needsInputは別集計。CoreのRetryFailedBatchはfailed/unconfirmedを対象にし、NeedsInput/Interruptedは個別再試行または入力再指定を要求する。表示文言と対象集合に重大な不一致はない。
- AppShellのaskEnqueueは入力パス選択→出力先選択→パス分割/trim/filter→EnqueueBatch。askRelocateはパス選択→RelocateBatchInput。Coreは出力dir存在、入力AudioTrack open、InputIdentity captureを確認し、失敗ファイルをskipしてwarning通知。最後の出力先はDB metaに保持。
- Actor::batch_scheduleはrunnable jobを1件だけ取り出し、DBをRunning/Publishingへ遷移後、専用workerをspawn。BatchProgressはjob idとstage/done/totalをMessageへ送信。Actorはactive running idと一致するprogressだけ採用。BatchDone受信後にJoinHandleをjoinし、JobOutcomeをDB state/Noticeへ反映して次Jobをschedule。
- batch::run_jobは入力Identity→SHA-256→AudioTrack open→EngineCache acquire→recognition→save_and_publish。進捗は1秒ごとにDBとActorへ通知。認識中のdone/totalだけ実測値、保存/検証/公開はindeterminate。Governorは録音/画面認識のbacklogに応じFull/Reduced/Waitingを制御。
- save_and_publishはoutput dir確認→unique staging path→DB set_staging→Core begin_save→vdoc::save→batch::publish。publishはstagingをvdocとして検証、SHA/sizeを記録、既存出力を上書きせず空き名へpublish、親dir sync、staging cleanup、最後にCompleted記録。公開を確認できない場合はUnconfirmedとしてstaging/記録を残し、再試行でpublishを再開。
- Transcript exportはcurrentDocumentでdraft commitをawaitして最新DocumentViewを読み、テキスト/字幕/CSV/Wordを生成。Backend.writeFile利用時は保存先選択後にwriteFile、非対応BackendではdownloadBytes。音声exportはCore ExportAudioへ委譲。Tauri export_fileは一回限りのpath grant、canonical parent検証、symlink拒否、create_new temp、sync_all、renameで既存ファイルを置換。
- FileProgressはopen/saveのoperation単位で400ms遅延表示。progressPercentはdeterminateかつtotal>0の場合だけ割合を出し、FileProgressLabelはindeterminateをaria-valuenowなしで表現。useShownProgressはoperation変更/unmount時にtimerをcleanupする。

### 2回目: race / failure / resource / persistence
- BatchProgressのstale messageはrunning idと一致しなければprogress stateへ反映しない。BatchDoneはrunning idが一致する場合だけtake/joinし、重複/古いDoneは無視。workerはBatchDone送信後にreturnするため、Actorのjoinはworker returnまで待つ。progress reportは同じjobのstage値を上書きするが、単一workerで順序が直列化される。
- Job worker spawn failureはDB stateをFailed、publish resume worker spawn failureはUnconfirmedへ戻す。Job workerがpanic/JoinHandle join errorの場合もbatch_doneはFailedとしてrecord_outcomeする。shutdown deadline超過時はworker DB書込みと競合させないためRunning durable stateを残し、startup recoveryへ委譲。
- 個別CancelBatchJobはactive jobならstop_runningのみ実行し、DB state変更はworker停止後のBatchDone/record_outcomeへ委譲。CancelBatchはdb.jobsの全runnable jobに対して先にcancel(db, job)を呼び、Running jobもJobState::Cancelledへset_stateした後でstop_runningする。この非対称性を確認。
- run_job::recognizeはfeeder join後にstop flagを一度確認し、trueならStoppedを返す。しかしfalseならsave_and_publishへ進み、save_and_publish内およびpublish/finish/settleの経路にはstop flagの再確認がない。したがってrecognition終了直後の確認を通過してからCancelBatchが到着した場合、DB rowはcancelledへ変更されてもworkerはstaging write/publishを続け、begin_publish/completeでpublishing/completedへ再遷移し得る。取消がsaving/publishing境界で競合すると、利用者が取消を要求した後に成果物が公開される、または一時成果物/DB記録の状態がworkerとの競合で不整合になる可能性。RES-P2-029として正式登録。
- さらにCancelBatchがRunning rowへset_state(Cancelled)するとset_state SQLはstaging_path/output_path/output_size/output_sha256をNULLにする。workerが既にstagingを作成/書込み中の場合、cleanup/recoveryが参照するdurable staging情報を消す競合が成立する。publish側はその後own_staging/begin_publishで更新し直す場合もあるが、取消直後にクラッシュする境界では回復記録を失う可能性がある。P2-029の同一根因/同一修正境界に含め、別IDにしない。
- PauseBatchはpaused metaを保存してstop flagを立て、active jobは停止後Interruptedへ。次回ResumeBatchで先頭から再実行する。CancelBatchのqueued jobsは即時Cancelled、active jobはstop flagでworker終了待ちにするべき契約だが、現行のbulk pathはactive rowも先にDB変更する点が不整合。
- RetryBatchJobはUnconfirmedだけqueue_publish（認識を再実行せず公開を再開）、Failed/Cancelled/Interrupted/NeedsInputはQueuedへ。RetryFailedBatchはFailedをQueued、Unconfirmedをqueue_publish。RelocateBatchInputは入力identityと既知content SHAを確認してからDB relocate/state queued。既存のP2-020 hash→decoder TOCTOUはBatch44既存指摘であり今回重複登録しない。
- RemoveBatchJobはfinished stateだけ許可し、UnconfirmedはdiscardResult=true必須。stagingを先にdiscardし、残存時は記録を残して拒否する。Completed成果物や通常Failed入力は削除せず、Job記録だけを除去。出力先既存ファイルはpublish側のno-clobber方式で保護される。
- UIのaskEnqueue/askRelocateはPromiseのthen chainでcommandを送るが、picker promise rejectionのcatchを持たない。AppShellのaskPathもrejectionをcatchしていないため、dialog/backend failure時はunhandled rejectionになり、利用者向け通知が出ない可能性がある。データ変更の根拠はなくP3候補（dialog rejection test不足）に留める。
- BatchScreenはenqueue/relocate/全体pause/resume/cancel/retryのcommand送信中にbusy stateを持たず、同一commandの連打をUI側で抑止しない。Actor/DB側のstate guardが多くを拒否するが、同一選択ダイアログの重複起動や連続コマンドは可能。現時点でデータ破壊を示す証拠はなく、P3候補/UX hardeningとする。
- ExportCommands.writeOutはpath選択キャンセルをno-opとし、writeFile rejectionはerror noticeへ変換。Audio ExportAudioはsession.runをvoidで開始し、完了通知はCore/Actor eventに委譲。Tauri export writerはparent canonicalizationとtarget symlink拒否、temp create_new、sync_all、親symlink再確認を実施。親directory syncはこの経路で未実施だが、既存P3-034のVDoc replace durabilityとは異なるTauri export durability観点で、今回の静的根拠ではデータ破損を確定できないためP3候補に留める。
- ExportDialogはaudio formatをaudioAvailable/asksPathでdisableし、segmentCount=0時に非音声exportをdisable。AAC availabilityはOS capabilityに連動。copyTextはclipboard write promiseのresolve/rejectをnotice化する。transcript format generationの大半はBatch50/52既存範囲であり、新規問題は確認しなかった。

### 3回目: counterexamples / false positives / test gaps
- RES-P2-029反証: 「取消がrecognition中ならfeeder stop→join後stop flag検査→Stopped→Cancelled」という経路は成立し、個別取消もこの契約を守る。しかしsave_and_publishへ入った後のstop検査は存在しないため、取消がこの境界より後に到着するcounterexampleを排除できない。
- 具体的な順序: workerがrecognizeのstop検査をfalseで通過→save_and_publishでstaging作成/保存開始→ActorがCancelBatchを処理し、Running rowをset_state(Cancelled)してstaging metadataをclear→workerがvdoc::save/publishを続行→begin_publish/completeがrowを再びpublishing/completedにする。CancelBatchJobはactive jobにDB set_stateを行わずstop flagのみ立てるため、このbulk/single cancel非対称性は明確。
- 既存testsの「取り消しと一時停止」はPauseBatch後にenqueueし、queued jobをCancelBatchJob/CancelBatchでcancelする。active jobがrecognition中/保存中/公開中にCancelBatchを受けるfault-injection testは見当たらない。既存batch publish fault testsはAfterRecord/AfterLink/AfterSync/AfterUnstage等のcrash recoveryを扱うが、Actor cancelとの同時実行を扱わない。
- RES-P2-029の追加テスト: workerをsave開始直前/途中/after begin_publish/after linkでbarrier holdし、CancelBatchとCancelBatchJobをそれぞれ実行。取消後にoutputが新規公開されないこと、DB stateがcancelled/interruptedの契約どおりに終わること、staging_path/staging_idと実ファイルが回復可能なこと、連続cancel/retry/ResumeBatchで重複publishしないことを検証する。
- BatchScreen.test.tsxはstateごとのaction visibilityのみをstatic markupで確認し、progress表示・command rejection・picker rejection・二重クリック・state change中のConfirmDialogは未検証。Mock batch testsはenqueue eventと基本command state transitions中心で、real Actor/DBのrace semanticsは再現しない。UI/Actor cross-layer integration testが不足。
- fileProgress testsはdeterminate/indeterminateの表示だけを検証し、PROGRESS_DELAY_MS timerの表示遅延、operation切替、rapid completion、unmount cleanupをfake timerで確認していない。exportCommandsのpath cancel/write failure/audio command rejection/clipboard rejectionを横断するテストも確認できず。
- false positive除外: BatchProgressはactive job idでstale progressを除外。BatchDoneもid一致時のみconsume。EngineCache routeはrelease時Noneへ切替えて遅延Deliveryを次Jobへ混入させない。completed statusはpublish完了後のみ。stage pathは既存ファイルを避け、publishは既存outputを上書きしない。Tauri export file grantは1回限りで、parent symlink/target symlinkを検査。FileProgress timerはcleanupされる。既存P2-020、P3-004/034等は同じIDを維持。
- P3候補: picker promise rejectionの利用者通知、BatchScreenのcommand pending/連打抑止、FileProgress timer lifecycle test、Tauri export parent-directory sync durability、batch long-queue status/progress integration test。これらは現時点で新規P3正式登録をせず、検証/UX hardening候補とする。
- Static review only。Vitest、cargo test、clippy、TypeScript、lint、Tauri build、real audio/long batch、Windows/macOS/Linuxのfilesystem、disk-full/permission/kill/restart fault injectionは実行していない。

### Batch 62 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Batch UI / state actions | state別actionとcontract guardは概ね一致 | picker rejection/command pending tests |
| Progress / status | recognizing実測値とsaving indeterminateの契約を確認 | progress timer・end-to-end status test |
| Actor worker lifecycle | one-job worker、stale progress/Done guard、join/shutdown境界を確認 | save/publish境界のcancel race RES-P2-029 |
| Cancel / pause / retry | single cancel/pauseはstop flag後に結果記録、bulk cancelはactive rowを先にcancel | bulk/single cancelの順序統一、barrier fault tests |
| Output / recovery | staging→verify→publish→sync→complete、no-clobberとUnconfirmed recoveryを確認 | cancelとの競合、filesystem crash/disk-full test |
| Transcript/file export | path grant、atomic temp write、format/export command wiringを確認 | picker rejection、directory durability test |

**結論:** Batch processing UI / progress / cancel / retry / output publish、関連Actor/DB/Mock/contract/tests、transcript/file export bridgeを3 passで静的Deep Review。新規P0/P1なし。新規P2は **RES-P2-029**（CancelBatchが実行中Jobをstop flag前にDB Cancelledへ遷移させ、save/publishへ進んだworkerと競合して成果物公開・state再遷移・staging recovery metadata消失を起こし得る）1件。新規P3正式登録なし。picker rejection/command連打/file progress timer/出力dir durabilityは候補として記録。コード修正なし。テスト/CI未実行。mainへのマージなし。次BatchはBatch processing command routing / startup restore / app shell state bridgeの残余と、その他未レビュー範囲を重複排除して継続する。


## Batch 63: Startup / app state bridge / event generation and delivery（2027-01-02）

### 対象とレビュー境界
- Tauri startup: apps/desktop/src-tauri/src/startup.rs、lib.rs::run/start_core/prepare_core/open_main_window、hung-page監視、page-loaded/splash/engine-ready同期。
- Core actor startup: CoreHandle::prepare、Prepare/Attach/Subscribe/Unsubscribe、Core::snapshot_events、startup recoveryの初期状態配送、crates/app-core/tests/startup.rs。
- Frontend bridge: useDocumentSession.ts、AppShell.tsx、startupPhase.ts、resyncGate.ts、partialDisplay.ts、Tauri Backend、channelSubscription/sharedSubscriptionと関連tests。
- Event transport: crates/events/src/generation.rs、pump.rs、threading tests、およびASR adapter/Actor mailboxとの呼び出し関係。
- Batch58でレビュー済みのwindow lifecycle/close/hung-page/subscribe retryの全体を重複再登録しない。Batch63はstartup sequencing、state snapshot、Frontend buffer lifecycle、EventPump public barrier APIに限定。Batch54/58で確認したASR mailbox/terminal orderingは呼び出し契約の確認に留める。

### 1回目: startup state / contract / dataflow
- Tauri runはstartup::begin→setup→splash→CoreHandle::spawn(empty_core)→CoreHandle::prepare→open_main_window。Core準備はActorのPrepare messageで実行し、UI側setup/main threadをASR library/device initializationで塞がない。
- PrepareはActor message loopの先頭に投入され、Prepare closureが完了するまで後続Execute/Subscribeは処理されない。準備完了後、ActorはPrepared.coreを置換してAttach処理を同期実行し、その後にキュー済みSubscribeを処理する。起動途中のempty_core snapshotをUIへ漏らさない設計で、startup testが100ms内にsnapshotを受けないこと、prepare完了後にprepared document/statusが届くことを確認している。
- subscribe_postedは登録を待たずidを返す。Subscribe処理はCore.snapshot_events + RecentProjectsChanged + 必要ならInputDevicesChangedを先にdeliverし、sinkが全イベントを受け取れた場合だけActor.sinksへ格納する。Tauri Channelの失敗時は非JSONエラーでsinkを外す。unsubscribeはActor messageで登録を除去し、CoreHandle::unsubscribeはActorの処理完了を待つ。
- snapshot_eventsはDocumentSnapshot、UndoStateChanged、StatusChanged、PlaybackStateChanged、Voiceprint、Project、Backups、Leftovers、Recoveries、ASR settings、Dictionaries、KeyBindings、Features、AppDbBackups、Batchの現在値を送る。Attach後に変化するrecent/recovery/device等はActorが追加イベントをbroadcast。UIは初回snapshotを受けて状態を初期化する。
- useDocumentSessionはbackend.subscribeをEffect内で開始し、DocumentPatch適用失敗時はcreateResyncGateでGetDocumentSnapshotを同時1回に制限。accepted時はDocumentSnapshot到着でsettled、rejected/invoke failureではpending解除。backend切替/Unmount時はsubscription解除とpending rAF cancelを行う。
- PartialDisplayBufferは最新Partialを保持し、generationが古い同一jobイベントを捨て、rAF単位でpaint。PartialClearedは対象jobのpendingを落とし、clear markerを次回paintで消費。これは高頻度PartialをReact state更新から間引く役割。
- channelSubscriptionはgenerationで古いchannelを無効化、遅延open成功時はclose、失敗時に指数backoff retry、exhaustion時failed通知。sharedSubscriptionはCoreEventを1本のchannelで共有し、first snapshotを後から購読するcomponentが取りこぼさないようjoinAfterFirst=falseを設定。Streamはsnapshot不要なのでtrue。
- EventPumpはsingle workerで受理順にdispatch。max_pending/max_pending_bytesでbackpressure、shutdown時は有限待機後もFinalを捨てずに受理、handler/on_panic panicを隔離し、queued_at/pending metricsをhandler完了後に整合させる。JobGenerationTrackerはjobごとのlatest generationとactive setでcancel/restart後のstale eventを拒否。
- startupPhaseはstatus nullならcore、live engine preparingならengine、それ以外はnull。ASR unavailable/errorでもcore UIは操作可能で、準備表示が永久に残らない。

### 2回目: async race / failure / resource / persistence
- Prepare closureがpanicした場合はActor threadのmessage loop外側にcatch_unwindがなく、Actorが停止し得る。ただしproduction prepare pathはload_asr/engine initializationをResultで扱い、player join panicはunwrap_or_default、voiceprint/store setupの失敗はUnavailableへ縮退する。通常のOS/モデル不備でpanicする証拠は見当たらず、panic injection未実施のため新規P2にはしない。panicが起きた場合にUI側のsubscription retryだけではCore Actorを再起動できない点はP3 fault-injection候補。
- CoreHandle::prepareは送信失敗を無視し、voidを返す。ただしstart_coreが直後に作るActorを保持して呼び、通常はshutdown前の起動経路のみ。Actor spawn自体はthread::Builder spawn結果をexpectでpanicする。thread resource exhaustion時の起動回復UIはなく、環境故障時のhardening候補に留める。
- subscribe_postedはSubscribe message enqueue成功だけでSome(id)を返し、Actor側の初回deliver結果は返却しない。Tauri invoke側はIDを受け取りready扱いするため、subscribe commandがaccepted後に初回snapshot deliveryが失敗した場合はActor sinkが登録されない一方Frontendはreadyのままになる可能性。ただしChannel送信がcommand応答より先に失敗する実際の再現条件は未検証。channel close/failed retryと重複するためP3 observability/test candidateとして記録。
- channelSubscriptionはopen promiseのreject時のみretryする。open promiseがresolve/rejectどちらにもsettleしない場合、状態はpendingのままretryしない。Tauri invokeの永久hangは通常のIPC失敗とは別で、hung-page監視もUI main page aliveを監視する別経路。subscribe invokeのtimeout/retryは未実装候補だが、現在のTauri invokeがsettleしない故障の実証がないため正式指摘にしない。
- resyncGateはacceptedのGetDocumentSnapshotに対してsnapshot eventが来るまでpendingを維持する。ActorのGetDocumentSnapshotはacceptedとsnapshot_eventsを同じActor command経路で返し、command resultよりevent deliveryが遅れてもsnapshotでsettledする。rejected/IPC failureではpending解除する。受理済みsnapshot eventがchannelで失われた場合はsubscription retryが新しいsnapshotを再送するため、通常のchannel recoveryで復旧可能。
- PartialDisplayBufferの_flushScheduledはtakeForPaintでのみfalseへ戻る。useDocumentSession cleanupはpending rAFをcancelAnimationFrameするが、bufferのscheduled flag/pending/cleared markerをresetしない。backend prop切替またはEffect teardownがrAF callback実行前に発生すると、callbackはcancelされる一方_flushScheduledはtrueのまま残る。新BackendからPartialUpdated/PartialClearedを受けてもmarkScheduled()がfalseを返し、以後rAFが再予約されずPartial表示が永久に更新されない。さらに古いbackendのpending Partialがbuffer/stateに残り、新backendの初回Partialが届くまで古い一時本文を表示し得る。RES-P3-072として正式登録。
- EventPump::drainはsender lock下でposted targetを取得し、completedがtargetへ到達するまでCondvar待機する。worker handler自身がdrainを呼ぶと、現在処理中のsequenceがtargetに含まれる一方、completedはhandler return後にしか進まないためself-deadlockする。EventPoster::postはworker_threadを検出してreentrant capacity waitを避けるが、drainはworker thread判定を行わない。public APIとしてcallbackから誤用できる。RES-P3-073として正式登録（callback context禁止の明記またはworker threadでno-op/errorにする防御が必要）。
- EventPump close/close_withinはsender sealとpending drain/join、timeout時detachを行う。handler panicとpanic callback panicを隔離し、accepted eventsは順序維持で処理する。drainは呼出元がworker外である前提ならsequence barrierとして整合。既存stress testsは複数producer/close race/handler panicを扱うが、handler内drainを扱うテストはない。
- JobGenerationTracker::invalidateはactive setからjobを外し、latest generationを保持する。startはlatest.next()で世代を進めるため旧generationを再有効化しない。generation overflowの扱いはdomain::Generation実装側の境界であり今回の主対象外、既存のJobId/Generation validation範囲と重複する新規所見なし。
- Core actor startup snapshotはsingle writer message orderによりAttach前のSubscribeが準備待ちとなり、Attach後にsnapshotを生成する。subscription delivery順序はActor内で直列化される。Initial snapshotと後続broadcastの間にイベントを取りこぼす窓は確認しなかった。
- useDocumentSession effectはpartial RAFだけをcancelし、backend.contractVersion().then(setCoreVersion)にはcatch/cancellationがない。IPC rejection時にunhandled promise rejectionとなる可能性があるが、状態同期や音声データに影響せずP3の小規模hardening候補。session stateをbackend変更時に初期化する設計ではないため、同一componentでbackend instanceを差し替えるケースではsnapshot到着まで前backendの状態が一時表示され得る。通常起動ではBackendはstable instance。
- AppShell close/status waiterのtimeout後cleanup不足はRES-P3-067既存。Batch63で再確認したが重複登録しない。Tauri window reload/close/hung page/channel retriesの既存課題はBatch58でレビュー済み、今回の新規課題と混同しない。

### 3回目: counterexamples / false positives / test gaps
- RES-P3-072 counterexample: Backend A emits PartialUpdated → schedulePartial sets _flushScheduled=true and stores RAF id → backend prop changes before RAF callback → effect cleanup cancels RAF but leaves buffer scheduled flag true → Backend B emits PartialUpdated → markScheduled returns false → no paint callback is queued. The bug is independent of event generation; it is buffer scheduler lifecycle mismatch. If old callback already ran before cleanup, takeForPaint resets flag and this specific failure does not occur.
- RES-P3-072 tests: use fake requestAnimationFrame/cancelAnimationFrame. Emit partial on A, hold callback, rerender hook with B, assert A callback cancelled, emit B partial, flush frame, expect B text visible and no stale A text. Also test PartialCleared during backend swap and StrictMode effect cleanup/restart.
- RES-P3-073 counterexample: EventPump handler is invoked for sequence N; inside handler call pump.drain(); drain reads posted >= N and waits while completed < N; current handler cannot return to worker loop to publish completed=N until drain returns. Deadlock is deterministic. Existing asr_adapter::LiveEngine uses drain from an external engine thread after native cancel/reset, not inside pump handler; therefore current production caller avoids the issue. This is public API robustness issue, P3 rather than current production P2.
- RES-P3-073 tests: create pump with handler that attempts drain via shared holder; assert callback-context call is rejected/no-op or add compile-time/documented contract plus debug guard. Keep external drain barrier test verifying all accepted events complete.
- false positive exclusions: actor Prepare is queued before Subscribe in start_core, and actor processes Attach before subsequent Subscribe, so empty-core snapshot is not leaked. subscribe snapshot and subsequent broadcasts share single Actor thread. Resync gate resets on rejected/error and accepted snapshot delivery; subscription retry replays initial snapshot. EventPump close seal wakes blocked posters, handler panic is isolated, pending counters are settled before completed sequence publication. JobGenerationTracker retains latest generation after invalidate. Batch58 RES-P3-067 remains existing.
- Coverage gaps: no useDocumentSession backend-swap/RAF-cancel integration test; PartialDisplayBuffer unit tests cover generation ordering but not schedule cancellation. EventPump tests cover concurrent post/close and handler panic but not reentrant drain. Startup tests cover Prepare-vs-Subscribe and shutdown registration but not Prepare closure panic or worker spawn failure. Tauri channel tests cover delayed open completion/retry/close but not indefinitely pending open or initial snapshot send failure. No startup fault-injection/real WebView multi-window reconnect test in this pass.
- P3 candidates not formally numbered: contractVersion invoke rejection is unhandled; channel open promise hang has no timeout; Actor Prepare panic is not contained and actor cannot restart; Tauri first snapshot delivery failure isn't surfaced to frontend.
- Static review only. No Vitest, cargo test, clippy, TypeScript, lint, Tauri build, real WebView restart, OS startup, or fault-injection tests executed.

### Batch 63 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Startup sequencing | Prepare→Attach→SubscribeのActor順序を確認 | Prepare panic/spawn fault injection |
| Initial snapshot / state sync | 初期snapshotと後続broadcastはActor内で直列化 | 初回Channel delivery failure observability |
| Frontend resync | rejected/errorでgate解除、accepted後snapshotでsettle | channel invoke hang timeout candidate |
| Partial buffer lifecycle | rAF cleanupとbuffer flag lifecycleが不一致 | RES-P3-072 backend swap後にPartial表示停止 |
| EventPump | ordering/backpressure/panic/close barrierを確認 | RES-P3-073 handler内drain self-deadlock |
| Generation tracking | cancel/restartで旧世代を無効化 | overflow/fault boundary tests |

**結論:** Tauri startup/Prepare/Attach、Actor initial snapshot、Frontend Backend subscription/state bridge、resync/Partial buffer、EventPump/JobGenerationTrackerを3 passで静的Deep Review。新規P0/P1/P2なし。新規P3は RES-P3-072（useDocumentSessionのbackend切替時にrAF cancel後もPartialDisplayBufferのscheduled flagが残り、以後のPartial表示が停止）と RES-P3-073（EventPump handler内からdrainを呼ぶと現在イベントの完了を自分で待つself-deadlock）の2件。その他、startup panic containment、channel open timeout、初回snapshot delivery failure、contractVersion rejectionは候補記録。コード修正なし。テスト/CI未実行。mainへのマージなし。次Batchは残る画面/OS bridge/全体統合境界を依存グラフで分割し、既レビュー領域との重複を除いて継続する。


## Batch 64: Window / keyboard shortcuts / settings import-export / OS integration（2027-01-02）

### 対象と境界
- Window/OS bridge: apps/desktop/src-tauri/src/window_ui.rs、apps/desktop/src/app/windowRole.ts、windowFrame.ts、windowStatus.ts、useWindowStatus.ts、WindowControls.tsx、QuickMenu.tsx、RecorderWidget関連の状態同期。
- Shortcut/menu: keyboardShortcuts.ts、shortcutContext.ts、shortcutHints.tsx、shortcutNotes.ts、ShortcutSettings.tsx、CommandMenu.tsx、menuLayout.ts、menuPlace.ts、quickMenuFit.ts、editorCommands.tsと関連tests。
- Settings persistence/import-export: crates/app-core/src/settings.rs、settings_file.rs、key_bindings.rs、settings tests、apps/desktop/src/app/uiPrefs.ts、displayPrefs.ts、lineHeight.ts、timelineView.ts、typewriter.ts、Mock settings operations。
- Batch60/61/63で既レビューのtimeline core/recording UI/startup bridgeは重複再レビューせず、window/taskbar/close guard/keyboard shortcut/settings file境界とそれらの呼び出し契約に絞る。

### 1回目: state / contract / dataflow
- WindowRoleはTauri window labelを優先し、previewでは?view=recorderを参照。WindowFrameContextはOS frame有無を表し、useWindowFrameはtitlebar内の操作対象外領域だけでdrag/maximizeを実行。WindowControlsはframe nullなら非表示、buttonはmousedownでfocus移動を防ぎ、clickからframe actionを実行。
- Tauri CloseGuardはactive/confirmedをAtomicBoolで管理。画面がguardを引き受けているときだけCloseRequestedをpreventし、app-close-requestedをemit。confirmed_closeでconfirmedを立てmain windowをdestroy。画面未ロード時は閉じられなくなるのを防ぐためguard inactiveのまま通す。Window Destroyed時はrecorder pinnedを解除してrecorder windowもdestroy。
- RecorderWindowはpinned/opened_by_recording/last position/turn mutexを管理。open_recorder_windowはuser-open扱いにして録音終了後も残し、keep_recorder_window(true)はpinnedして表示しauto-openを記録、falseはauto-openのみ閉じる。async commandとturn mutexでwindow create/closeを直列化。位置は最後の位置がcurrent monitorにfitすれば再利用しなければmain monitor右下へ。
- taskbarStatusはrecordingを最優先、次にactive batch、その他はnone。recording paused/errorはpaused marker、starting/stoppingはindeterminate、batchはcompleted/totalとpaused state。minimizedLabelはASR/save/playback/dirty状態を補完。Tauri set_taskbar_statusはMainTitleを保持し、minimized/restored eventで適切なtitleを再設定し、progressを0..100にclamp。
- closeBlockersは予約録音、active recording、dirty/failed/saving document、queued/running/publishing batchを列挙。batchFinishedは前回active job id集合と次状態を比較し、今回終わったjobだけを集計、cancel-onlyは通知しない。Batch61/62でレビューしたbatch lifecycleとの状態名は一致。
- keyboardShortcutsはAction/ShortcutWhen/defaults/fixed/reserved keyを宣言し、comboFromEventはMac MetaをCtrlへ正規化、Alt+letterはphysical codeを優先。bindingProblemはOS/browser reserved、text editing key、入力文字妨害、context overlapを検証。resolveBindingsはdefaults+overridesを合成し、利用者変更を優先して競合する未変更defaultを除く。shortcutActionOfはWeakMapでBindings object identity単位にlookup table cache。
- ShortcutSettingsはcapture→bindingProblem→assignKey→overridesFrom→SetKeyBindings。付替え時はtaken actionからkeyを外す。Core set_key_bindingsは256 binding/1 action 4 keys/action name/key length 64/重複を検証してsettings persistしKeyBindingsChangedをbroadcast。Coreはcontext collisionを知らずUIが検証する契約。
- menuLayoutはQuickLayoutのplacement/moveをpure functionで更新。menuPlaceはviewport内にmenuを収める。quickMenuFitはラベルを消してからdropOrder順にoverflowへ移し、saveState/documentNameを保持。QuickMenuはResizeObserverとfonts.readyでfit再計算し、observer cleanupする。
- settings_fileはformat/versionを確認、16MiB上限、全体をprepareしてからStore::import transaction、設定を適用しCore eventsを返す。exportはwrite_atomically。DisplaySettingsImportedはFrontend displayPrefsでparseし、uiPrefs/lineHeight/partialRate/showSpeakers/timelineZoomを個別validate/clampして反映。focusModeは移さない。key_bindings import/exportは同じversioned file readerとatomic writerを共有。

### 2回目: race / failure / resource / persistence
- WindowFrame useEffectはlistener登録/cleanupが対称で、frame change時にdatasetを削除。onTitlebarはbutton/link/input/select/textarea/label/contenteditable/dialog/alertdialog/data-nontextを除外。titlebar dragはmousedownでfocusを保ち、3px超移動でOS drag開始。double clickはtoggleMaximize。
- CloseGuard resetはpage reload時にactive/confirmed falseへ戻す。confirmed_closeはconfirmed=trueを先に立ててdestroyする。destroy失敗後はconfirmedが残り次のclose requestをguardなしで通す可能性があるが、destroy failureの実再現がなく、画面の明示確認後にcloseが再試行される意図とも一致するため正式指摘にはしない。page not ready時にguard inactiveでcloseを通すのは設計上のfail-openであり、閉じられないアプリを避ける仕様として扱う。
- RecorderWindowのturn mutexはopen/keep操作を直列化。WindowEvent handlerはpinned atomicだけ参照しmutexを取らないためwindow event threadとのdeadlockを避ける。手動open中にrecordingが終了してもopened_by_recording=falseで残る仕様。keep(true)中のwindow build failureはResultで呼び出し元へ戻り、pinnedはtrueのままなのでcloseを防ぐが自動retryはない。Backend呼び出し側が失敗を通知するかは別途実機検証候補。
- confirmedLines はfilter→sort→sliceで全segmentを処理し、最後の200件に切り詰める。長時間録音でO(N log N)の再ソートと全件一時配列を作る。既存Batch61でP3候補として記録済みのため新規IDを付けない。
- batchFinished はprevious active idsとnext.jobsの共通集合だけを通知。jobが削除されてnext.jobsに無ければfinishedから外れるため通知対象外となる。ただしBatchScreenはactive jobをRemoveできず、取消後のremoveはfinished stateのみなので通常UI経路で発生しない。DB snapshotの同時削除/再同期を注入したテストは候補。
- resolveBindings はoverridesを複数回走査し、変更actionのkey collisionはchanged側を優先、default側から取り除く。UIで保存されたoverrideはCoreがaction uniquenessを検証。Frontendはoverride import時にinvalid bindingProblemを落とす。未知actionはresolve時に無視される。bindings objectをimmutable扱いすることでWeakMap cacheは妥当だが、同じobjectを外部でmutateするとlookup tableが古くなる。React state/contract eventは新配列を渡し、実コードでin-place mutationは見当たらずP3未満。
- ShortcutSettings.saveは呼び出し時点のbindingsから全override listを作りSetKeyBindingsへ送る。save中のpending/busy guardがなく、次のcapture操作がKeyBindingsChanged event反映前に完了すると、同じ古いbindingsから作った2つ目の全置換commandが先の変更を上書きする競合が成立する。Coreはcommandを直列処理するが、全置換payloadなので後着のstale snapshotが勝つ。P3-074として正式登録。
- SetKeyBindings commandの成功responseとKeyBindingsChanged eventの到着順はTauri invoke/event transportで独立。ShortcutSettingsは保存完了後にproblemだけ更新し、local bindingsをoptimistic updateしないため、短時間に複数設定を保存するraceが残る。対策候補はsave pending中のcapture/submit抑止、pending draft stateの更新、revision/CAS等。二つの保存をbarrierで並行化したcomponent integration testがない。
- settings_file::read_versionedはmetadata(path).len()で16MiB制限を確認した後にstd::fs::read(path)する。checkとreadが別path openであり、検査後にファイルが差し替え/拡大されるTOCTOUで実read bytesが16MiBを超えても拒否しない。大容量readとserde_json::Value→SettingsFile二重構造化でCore actor threadのメモリ/応答性を損なう可能性。key_bindings importも同じreaderを共有する。P3-075として正式登録。通常の静的ファイルでは制限どおりであり、同時書換えを必要とするためP2にはしない。
- Settings importはStore::importが先にDB transactionを完了した後、in-memory settingsを反映。DB成功後に後続処理がpanicした場合はmemoryとDBの不一致になり得るが、後続処理はvalidated values/events作成中心でpanic証拠なし。正常なエラー経路ではStore::import失敗時にmemoryを変更せずtransaction rollback。transaction semanticsは維持。
- DisplayPrefs importはuiPrefs parserでenum/number/bool/listを検証し、lineHeight/timelineZoomはclamp、partialRateは許可値のみ、showSpeakersはbooleanのみ。malformed JSON/non-objectではno-op。storage write例外をcatchしないためlocalStorage quota/security error時にevent dispatchまで到達せず、一部項目だけ適用される可能性があるが、localStorage通常容量と設定サイズを踏まえP3候補に留める。
- QuickMenu fit uses ResizeObserver cleanup. fonts.ready promise callback has no cancellation guard; component unmount後にfit closureがheader referenceを保持し、detached headerへのquery/measurement/setMovedを試みる可能性。header detachedでも操作はDOM-localで重大な影響なし。StrictMode/unmount test gapとして候補記録。
- menuPlace handles menu larger than viewport by pinning left/top to EDGE, but cannot make oversized menu fit. Component scroll/height CSS controls are responsible; no arithmetic overflow. window UI position helpers validate monitor bounds and dpi scale. taskbar set_progress_bar failure is intentionally ignored for unsupported OS.

### 3回目: counterexamples / false positives / test gaps
- RES-P3-074 counterexample: initial bindings B0; user assigns key K to action A; save1 sends full overrides(B1) and returns Accepted, but KeyBindingsChanged event has not updated ShortcutSettings props. Before event arrives user assigns key L to action C; handler still closes over B0 and sends full overrides(B2). Core processes save1 then save2, final state B2 lacks A's K. Each individual command is valid and Actor serialization does not prevent the stale full-replacement overwrite. Tests should hold first KeyBindingsChanged delivery, perform second capture, then release events and assert both bindings survive; also test rejected first/second save and rapid reset-default.
- RES-P3-075 counterexample: attacker or another process replaces/grows settings file after metadata length check and before std::fs::read; bytes length can exceed MAX_FILE_BYTES while the import path proceeds to JSON parse. Since both settings JSON and key-binding JSON use read_versioned, one bounded-read helper correction and a deterministic race/reader test should cover both. Prefer opening once and reading at most MAX_FILE_BYTES+1, rejecting over-limit before parse; metadata can remain an early hint only.
- false positive exclusions: CloseGuard inactive on unready page is deliberate fail-open to avoid permanently uncloseable window. RecorderWindow event handler does not acquire turn mutex; avoids lock inversion. Taskbar value is clamped in Rust. Batch finish notification is transition-based and excludes cancel-only. DisplayPrefs import validates all recognized fields and ignores unknown keys. Core key_bindings check does not verify known action names or context collisions by design; Frontend resolveBindings ignores unknown action and validates user-visible conflicts. UI import from settings file only carries a JSON map and is parsed through allowlisted UI prefs.
- Test gaps: no Tauri integration tests for CloseGuard page reload/destroy failure, RecorderWindow open/keep/close lifecycle, monitor DPI/multi-monitor changes, titlebar drag/focus, or OS taskbar progress. WindowFrame tests cover selector decision only, not React listener cleanup/double-click/drag threshold. ShortcutSettings tests do not cover two saves before event propagation or command pending disable. Keyboard shortcuts browser reserved key behavior across Windows/macOS/Linux/WebKit needs real device checks. settings_file tests do not inject replace/grow between metadata/read; no >16MiB adversarial file race. UI displayPrefs tests cover malformed values but not localStorage quota/security failure or storage event multiwindow race. QuickMenu fonts.ready unmount/ResizeObserver lifecycle test missing.
- P3 candidates not formally numbered: recorder window build failure leaves pinned until next recording state event; localStorage write exception can partially apply imported display prefs; fonts.ready fit callback after unmount; close guard destroy failure leaves confirmed flag set. These are not promoted without runtime evidence.
- Static review only. No Vitest, cargo test, clippy, TypeScript, lint, Tauri build, OS multi-monitor/DPI, actual shortcut capture, taskbar/toast, or filesystem race/fault injection executed.

### Batch 64 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Window / CloseGuard | close confirmation/fail-open lifecycle coherent | Tauri close/destroy/reload fault tests |
| Recorder mini-window | serialized open/keep/close and pin semantics | build failure / multi-monitor / DPI device tests |
| Taskbar / notification | recording/batch priority, clamp, minimized title | OS-specific taskbar/toast acceptance |
| Keyboard shortcuts | normalization, reserved keys, context conflict and Core shape validation | RES-P3-074 stale full-replacement save race |
| Menu layout / titlebar | pure layout and ResizeObserver cleanup | fonts.ready unmount test |
| Settings import/export | version/format, transaction, UI allowlist, atomic export | RES-P3-075 metadata/read size TOCTOU |
| UI preference storage | parsed/clamped fields and multiwindow storage event | storage quota/security failure test |

**結論:** Window/CloseGuard/RecorderWindow/taskbar、Keyboard Shortcut/QuickMenu、settings import/export/key bindings/display preferencesを3 passで静的Deep Review。新規P0/P1/P2なし。新規P3は RES-P3-074（ShortcutSettingsが保存event反映前の古いbindingsから全置換payloadを複数回作り、直前の割当を後続commandで失うrace）と RES-P3-075（settings_file::read_versionedのmetadata size checkとstd::fs::readが別操作で、TOCTOUにより16MiB上限を超えるreadを許す）2件。既存Batch61のconfirmedLines O(N log N)候補は再確認のみで重複登録しない。コード修正なし。テスト/CI未実行。mainへのマージなし。次Batchは未レビューのsettings UI remainder/menus/dialogs/accessibilityとOS bridge周辺を依存グラフで分割し、重複を避けて継続する。


## Batch 65: Settings UI / dialogs / file picker / modal accessibility（2027-01-02）

### 対象と境界
- Modal/focus infrastructure: apps/desktop/src/app/focusTrap.ts、focusTrap.test.ts、useModalFocus.ts、AppShell.tsxでのhook接続、SettingsPanel.tsxとCSS。
- Dialog components: ConfirmDialog、PromptDialog、DialogWindow、ChangeHistoryDialog、AboutPanel/NoticeViewer、ReservationDialog、FilePickerDialog、ExportDialog、NoteDialog、StopRecordingDialog、TrimSaveDialog、VoiceprintDialog、DictionaryDialogs。
- Settings search and accessibility: settingsSearch.ts/test、SettingsPanelの検索/カテゴリ/controls、AsrSettingsPane、SettingsPanel.module.css、関連UI tests。
- Batch64で確認したShortcutSettings/QuickMenuは再レビューせず、Batch58/63のstartup/bridge lifecycleはモーダルからの呼び出し境界のみ確認。

### 1回目: component contract / state / dataflow
- useModalFocusはdocument内のaria-modal=trueをDOM順で列挙し最後をtop modalとみなす。focusout/pointerup後にactiveElementがbodyとなった場合だけtop modalへfocusを戻す。AppShellで常時hook登録。非editor画面のglobal shortcut handlerはopenModal()存在時にshortcut actionを実行しない。Editor側のuseCaretKeeperもdialog/alertdialog/menu/listboxを本文caret復元対象から除外。
- SettingsPanelは独自にwindow keydown listenerを登録。Tab/Shift+Tabの端だけnextTrapIndexで反対端へ回し、内部はbrowser default。初期focusはdata-autofocusかpanel root。unmount時にopen時のactiveElementへfocus復帰。SettingsPanelだけは完全なtab loopを実装。
- ConfirmDialogはalertdialog、title/bodyをlabelledby/describedbyで関連付け、data-autofocusを優先しなければconfirm buttonへfocus。Escapeはdialog内のkeydownでcancel。PromptDialogはdialog、入力欄autoFocus、Enterでconfirm、Escapeでcancel。DialogWindowはdialog、titleをaria-labelで関連付け、初期focusはdata-autofocusかroot、Escapeはwindow listenerで閉じる、backdrop mousedownで閉じる。
- ChangeHistoryDialogはdialog、titleをaria-labelledbyで関連付け、filterへfocus。Escapeはroot keydown。NoticeViewerもdialog、閉じるbuttonへfocus、Escapeで閉じる。FilePickerDialogはdialog、path inputへautoFocus、Escapeでcancel、Enterでpath submit。file listはul role=listbox / li role=option / aria-selected、openMany時aria-multiselectable。
- Settings searchはNFKC + lowercase + katakana→hiragana folding後、space-separated query terms全てを含むか確認。nodeTextはReact childrenを再帰的に走査してtextをjoinし、option名も検索対象に含める。
- ExportDialogはformat/options/infoをlocal state/prefsから構成し、audio formatsのavailability、segmentCount、asksPathをconfirmDisabledへ反映。VoiceprintDialogはname.trimでconfirmを制御し、ConfirmDialogにdata-autofocus inputを渡す。NoteDialogはheading/note長をcodepoint単位で検証し、save時にheadingの改行を空白化、trimする。TrimSaveDialogはdiscarded segment ID unique countとtrimSummaryから確認詳細を組み立てる。
- DictionaryDialogsはDialogWindowを共有し、辞書作成/編集/CSV import/export/bulk grid/delete confirmationを組み合わせる。CSV importはFile.arrayBuffer→decodeCsvBytes→parse preview→Core ImportDictionaryCsv command、native file dropはpath sourceをCoreへ渡す。非同期CSV parse errorはproblem stateへ反映。

### 2回目: keyboard / focus / async race / failure / resource
- useModalFocusのcheckはactiveElement===bodyのみを対象とする。Tab移動でmodal外のbutton/link等にfocusが移った場合、activeElementはbodyではないためfocusを戻さない。SettingsPanel以外のConfirmDialog/PromptDialog/ChangeHistoryDialog/NoticeViewer/FilePickerDialogにはTab trapがなく、focusがbehind pageへ逃げる。aria-modal=trueが宣言するmodal interaction modelと不一致。外へ移動後はdialog内onKeyDownが発火せずEscapeで閉じられないdialogもある。RES-P2-030として登録。
- DialogWindowのEscapeだけはwindow listenerなのでfocusが外に移動しても反応するが、Tab isolationはない。ConfirmDialog/PromptDialog/ChangeHistoryDialog/NoticeViewer/FilePickerDialogはdialog/root keydown中心で、focusが外へ移るとEscape handlerにも届かない。複数modalが重なる場合に全dialogへEscapeが伝播する可能性もあり、top modalのみがkeyboard eventを処理する統一managerがない。
- FilePickerDialogのlistboxはul/ liにrole=listbox/optionを付けているが、containerにtabIndexがなく、optionにもtabIndex/keyboard handlersがない。ArrowUp/Down/Home/End/Spaceのselection/activationが実装されず、directory entriesはpointer click/double click中心。path inputへ直接入力する代替はあるが、listboxとして公開する以上、keyboard operabilityが欠ける。RES-P2-031として登録。
- SettingsPanelのFOCUSABLE selectorはbutton/link/input/select/textarea/tabindex要素を対象にし、disabledを除外。offsetParent nullを除外している。itemsが0件ならnextTrapIndexはnullでrootへ戻さないが、rootはtabIndex=-1でprogrammatic focus only。panel内にfocusable elementがないとTab移動のbrowser defaultへ任せるためfocus leakが起きる可能性はあるものの、通常panelにはcontrolsがある。P2-030の共通focus管理課題に含める。
- useModalFocusのtimerは毎回clearTimeoutしてsetTimeout(0)、unmount時clearTimeoutとlistener cleanup。openModalはquerySelectorAllの最後をtopとみなすため、DOM順とz-indexが逆転する構成ではtop modal誤判定の可能性。現行backdrop z-index/React mount orderでは大半が後mount優先だが、nested overlaysで保証するテストなし。P3候補。
- DialogWindowはmount時にrootまたはdata-autofocusへfocusするが、open前のtrigger elementを保持せず、unmount時にtriggerへfocus復帰しない。ConfirmDialog/PromptDialog/ChangeHistoryDialog/NoticeViewer/FilePickerDialogも同様。SettingsPanelだけはopener restorationあり。modal close後にfocusがbodyへ落ちる/Reactで消えた要素を指す可能性があり、keyboard userの操作位置が失われる。RES-P3-076として登録。
- ConfirmDialog uses fixed ids confirm-title/confirm-body. 同時に複数ConfirmDialogがDOMへmountされるとidが重複し、aria-labelledby/describedbyが別dialogを指す可能性。通常AppShellではcloseReasons/unsaved/prompt等のmodal stateは別々だが、child flow/secondary stateとの重複mountを保証するcomponent testなし。P3候補として留める。
- PromptDialogのEscape handlerはpreventDefault/stopPropagationせずonCancelだけ実行。親のwindow/global handlerが同じEscapeを受ける構造で、modal closeと他のshortcut/UI actionが同時発生する可能性を検討。AppShell global handlerはopenModalを見てapp actionを抑止し、DialogWindowのlistenerはdefaultPrevented確認なしのため同じeventで二重closeの可能性。現状close callbacksはstate reset型で再入に耐えるが、event propagation contractのcomponent testなし。P3候補。
- ChangeHistoryDialog recordsはloaded?.recordsをfilterしauthor unique/sort。各record segmentsを描画し、r.segments keyはsegmentId。1 record内に同じsegmentIdが重複する契約ならReact key collisionとなるが、Coreのchange record semanticsでは同一record内のsegment uniquenessを前提とするため新規指摘にしない。
- FilePickerDialog初期effectはalive guardを持つ。fileRoots/listDirectoryのawait後にalive確認しunmount後state updateを防ぐ。ただしbackend promiseがnever settleならclosure/Promiseが残り、cancel後もnative backend requestをcancelできない。directory goも複数requestの順序制御なし。連続で異なるfolderを選択し古いrequestが後から完了すると、古いpathのentriesが新しいdirへ上書きされるraceが成立。goはpathをclosureで保持しsetDir(path)/setEntries(found)するため、request generation guardなし。RES-P3-077として登録。
- FilePickerDialog shown useMemoはentries.filterで新配列を作ってsortするためbackend entries配列をmutateしない。multi-select shift rangeのaが-1の場合slice(negative,b+1)になり、lastClickedが現在のshown filesにないケースで誤った範囲選択となる可能性。dir changeでsetSelected clearするがlastClicked.currentはclearしない。go後にshift-clickすると古いdirectoryのlastClicked pathが新しいfiles listに無いためa=-1となり、index 0から選択する。新directoryの最初からの範囲選択になるため不自然だが危険度はP3候補。
- FilePicker paths()は改行/カンマ/セミコロンをdelimiterとして使う。Batch59でP3-069に記録したpath delimiter limitationと同一系統であり重複登録しない。Windows pathではcomma/semicolon合法文字のためtyped multi path parserでpath破損し得るが既存ID参照。
- DictionaryCsvActions/DictionaryCreate/Editのasync importはfile.arrayBuffer/command await後にsetStateする。dialog unmount中のsetStateはReactで無視されるが、native file drop callback cleanupはuseEffect returnを使用。DictionaryEdit import commandはdictionaryIdをclosureで保持し、dictionary.id changeでeffect cleanup/re-registerする。rapid dictionary switchとold async resultのproblem display cross contaminationを避けるalive/generation guardはないが、command target自体はold IDで固定され誤更新はしない。P3候補。
- Settings search fold is locale-independent toLowerCase; Turkish dotted/dotless I and language-specific casing behavior not explicitly tested. Japanese/ASCII app labels中心なのでP3未満。
- ConfirmDialog details key=item.labelは同一labelが複数あるとReact duplicate key。現在の呼び出し側は項目labelが一意であることを前提としているが型で保証されない。P3候補。

### 3回目: counterexamples / false positives / test gaps
- RES-P2-030 counterexample: open ConfirmDialog and focus confirm button; press Tab repeatedly until focus moves to background app control. Because useModalFocus only redirects when activeElement is body, the background control keeps focus. Press Escape: ConfirmDialog onKeyDown is no longer in event path, so confirmation dialog does not close. Same defect applies to PromptDialog, ChangeHistoryDialog, NoticeViewer, FilePickerDialog; DialogWindow still catches Escape globally but focus isolation remains broken. Tests should mount each modal with focusable background controls, cycle forward/backward through all focusables, assert focus never leaves top modal, verify Escape and nested-modal topmost behavior.
- RES-P2-031 counterexample: focus FilePickerDialog path input and Tab into browsing UI; listbox is not focusable and li options are not keyboard operable. A keyboard-only user cannot move selection through displayed files/folders or activate an entry. Native path entry remains an alternate workflow but does not replace keyboard semantics for advertised listbox. Implement roving tabindex/active descendant and arrow/Home/End/Enter/Space semantics or expose entries as ordinary buttons with clear selected state. Test open/openMany/folder modes and disabled/empty list.
- RES-P3-076 counterexample: open modal from Settings/About/FilePicker trigger; modal moves focus inside; user closes by button/Escape/backdrop; component unmounts without storing/restoring trigger. Focus can fall to body, so next keyboard action loses context. SettingsPanel does restoration correctly and is a false-positive exclusion; other modal components need shared focus manager or explicit return-focus ref. Test close by all routes and trigger unmount fallback.
- RES-P3-077 counterexample: directory request A starts; user immediately navigates to B; B response arrives and renders; A response arrives later and overwrites dir/entries with stale A. The async go(path) has no request sequence/AbortSignal guard. Add monotonically increasing request id and apply only latest result; test with deferred promises resolved out of order.
- false-positive exclusions: useModalFocus does correctly recover focus when a modal loses focus to document.body; DialogWindow Escape listener is window-level and survives focus escape; SettingsPanel has its own Tab trap and opener restoration; FilePicker initial fileRoots/listDirectory effect has alive guard; FilePicker shown sorting does not mutate backend entries; FilePicker path delimiter issue is already recorded as RES-P3-069; ChangeHistory stale segment response is rejected by segmentId match.
- Test gaps: focusTrap unit test only tests nextTrapIndex arithmetic, not actual DOM tab sequence. No shared Modal/ConfirmDialog/PromptDialog/DialogWindow/FilePickerDialog focus integration tests for Tab escape, Shift+Tab escape, focus restoration, nested modal order, or Esc after focus escape. FilePicker listbox has no keyboard interaction tests and list options are not focusable. FilePicker go() out-of-order deferred directory responses are untested. Dialog title/body ids and multiple dialog semantics are not tested. Async dictionary CSV import unmount/switch races not covered. Settings search tests only NFKC/case/kana/space and option text; no empty React children, punctuation, long query performance, or multilingual casing. Accessibility tree/axe and screen-reader checks not run.

### Batch 65 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Modal focus infrastructure | SettingsPanel loop works; generic modal focus only recovers from body | RES-P2-030 |
| File picker accessibility | path entry works; file list pointer-first, no keyboard listbox navigation | RES-P2-031 |
| Modal return focus | SettingsPanel restores opener; other dialogs do not | RES-P3-076 |
| Directory navigation async | initial load has alive guard; interactive go has stale response race | RES-P3-077 |
| Settings search | NFKC/case/kana folding and token AND search correct | multilingual/punctuation edge tests |
| Dialog semantics | labels/descriptions generally present; duplicate IDs/escape propagation edge tests remain | nested modal and accessibility tests |
| Dictionary CSV workflows | decoding and command boundaries clear; async unmount/switch candidates | deferred command lifecycle tests |

**結論:** Settings UI remainder、generic dialogs、FilePicker、ChangeHistory/About/Dictionary dialog、settings searchを3 passで静的Deep Review。新規P0/P1なし。新規P2は **RES-P2-030**（SettingsPanel以外のaria-modal dialogでTab focusが背景へ逃げ、Escape handlerも届かなくなるmodal focus isolation欠落）と **RES-P2-031**（FilePickerDialogがlistbox/option roleを公開しながらcontainer/optionsがfocusableでなくkeyboard navigation/activationを提供しない）2件。新規P3は **RES-P3-076**（generic modal close後にopenerへfocusを戻さない）と **RES-P3-077**（FilePickerDialog go()のdirectory requestsがout-of-order完了すると古い結果で新しいfolder stateを上書き）2件。既存P3-069 path delimiter limitationは重複登録しない。コード修正なし。テスト/CI/axe/実機スクリーンリーダー未実行。mainへのマージなし。次Batchは残りのmenus/context menus/side panels/notification stack、OS permission/error presentationと未レビューUI/CSSを依存グラフで分割して継続する。


## Batch 66: Context menus / popovers / side panel / notice stack / status presentation（2027-01-02）

### 対象と境界
- Context / command menu: `CaretMenu.tsx` / CSS、`EditorCommandMenu.tsx`からの接続、`PopoverButton.tsx` / CSS、`MenuItems`、PlayerBar / QuickMenu / AddCommand / RecordingSourcePicker / Timelineの呼び出し境界。
- Side panel: `useSidePanel.ts`、`SideMenu.tsx` / CSS、WidthHandle、ProjectInfoPanelとそのメタデータ保存経路、HistoryPanel。
- Notices and status: `NoticeStack.tsx`、`noticeQueue.ts`、`noticeIpc.test.tsx`、NoticeBadge、StatusBar、StartupStatus、RecordingSourcePicker / SignalIndicator。
- Batch64のQuickMenu/keyboard shortcut設定、Batch65のgeneric modal/FilePickerは再レビュー対象外。Batch58/63のTauri通知・window lifecycleは通知の表示境界だけを確認。

### 1回目: component contract / state / dataflow
- CaretMenuはbody直下のportal。表示位置はmenuPlaceでviewport内にclampし、ResizeObserverとwindow resizeで再配置。初期focusはdata-autofocus、次にinput/button/select/tabIndex=0。Escapeはwindow keydown、outside mousedown captureで閉じる。子のメニュー項目はbuttonを基本とし、role=dialogでlabelを付ける。
- PopoverButtonはtriggerのIconButtonとbody直下portalのpanelを持つ。open時にchecked buttonまたは最初のenabled button/inputへfocus。Escapeはclose()経由でtriggerへfocus復帰、outside pointerdownとresizeで閉じる。Tab keydownではpanelを閉じる。MenuItemsはrole=menu、button role=menuitem/menuitemradio、ArrowUp/Downでenabled button間を循環。利用箇所はPlayerBar、QuickMenu、AddCommand、RecordingSourcePicker、Timeline。
- useSidePanelはUI prefsのopen/pinned/width/tabに加え、ephemeral peeking/beside stateを持つ。900px以下は常時overlayでpin無効。wideではpinned/besideで本文横、unpinnedはoverlay。resizeでpeekingをreset。useAutoHideはoverlay時のみpointerenter/leave、focusout、outside pointerdownを監視し、350ms後にmouse/focusが外れた場合close。data-popover/aria-modalはパネルの一部として扱う。
- SideMenuはaside/section/rail構造。panel tab triggerにaria-expanded/aria-controls、railはrole=group。WidthHandleはvertical separator、pointer captureによるdrag、ArrowLeft/Right、double-click reset。HistoryPanelはrevision/historyBusy変化後300ms debounceしてGetChangeHistory。SegmentPanelはactiveSegmentIdで対象を引き、speaker usage/talk timeをmemoize。
- ProjectInfoPanelはdraft/latest/sent/echoes refsで入力とCore echoを分離。入力停止800msまたはblurでtidyMetadataしてSetProjectMetadata。unmount cleanupでもcommit。拒否時はerror表示、sentを条件付きrollback。metadata受信時は自己echoを除外し、録音時刻だけの更新は編集中の他フィールドを保持。custom field reorder/add/remove、saved key suggestions、readOnly分岐を持つ。
- NoticeStackはfloatingNotices上限5件。普通のnoticeは5秒、attention noticeは12秒でfade transition 400ms後にonFade。hover中はheldでtimer停止。attention noticeはfadedでqueueに残りNoticeBadgeへ。NoticeQueueは同code/message重複除去、MAX_NOTICES=5、MAX_ATTENTION=50、resolution codeで旧noticeを除去。NoticeCardはerror=alert、その他=status。NoticeBadgeはattention一覧をrole=dialogで表示しEscape/outside mousedownで閉じる。
- StatusBarは録音/ASR/batch/engine/issue/lastResult/memory limitをまとめてrole=status表示。lastResult rejected時はrole=alertとrejectGuide/action。録音停止8秒超でstall文へ切替。StartupStatusはphase開始から60秒でslow文へ切替。RecordingSourcePickerは一覧を初回取得し、表示中はSetInputLevelTestをon/off、SignalIndicatorがinputLevelsを購読して状態を表示。

### 2回目: keyboard / focus / async race / failure / resource
- PopoverButtonのTab処理はevent.preventDefaultせずsetOpen(false)だけを実行する。Tab keydown時点でfocus中のportal内button/inputをunmountするため、ブラウザ既定のTab移動が実行される時点でactive elementがDOMから消えている。triggerへfocusを戻す処理もTab経路にはない。次のTab先がtrigger直後の自然な順序になる保証がなく、document先頭側へ飛ぶ/ bodyへ落ちる可能性がある。PopoverButtonは複数の画面で共用されるためkeyboard focus orderへの影響が横断的。RES-P2-032として登録。
- PopoverButtonのEscape/item selection closeはclose()でtrigger focusを戻すが、Tab closeだけはsetOpen(false)。close semanticsが経路によって異なる。MenuItemsはArrowUp/Down循環のみでHome/Endを実装せず、role=menuの一般的なkeyboard contractと差がある。主問題はTab unmount/focus orderであり、Home/End不足はP3未満の改善候補。
- CaretMenuはfocusを最初の項目へ移すが、Escape/outside click後に元のeditor caret/triggerへfocusを戻さない。呼び出し元はCtrl+Spaceのcaret menuで通常のボタンtriggerを持たないため、保存すべきactiveElement/selection復帰先を別途設計する必要がある。メニュー項目unmount後にfocusがbodyへ落ちる可能性。RES-P3-078として登録。
- NoticeBadgeはtrigger clickでpanelを開くが、panel内へfocusを移さない。panel内のbuttonへTab移動後、EscapeでsetOpen(false)するとfocused descendantがunmountし、triggerへのfocus復帰がない。outside mousedown closeでも同様に、閉じる操作の前にpanel itemへfocusがあればfocus contextを失う。role=dialogだがaria-modalは指定せず非modal popoverとして扱われる。RES-P3-079として登録。
- useAutoHideのhideIfLeftはholdsFocus(root)とglobal querySelector('[data-popover], [aria-modal]')でcloseを抑止。別の場所に存在するpopover/modalでもquerySelectorがtrueになり、現在のSideMenuと無関係なoverlayが開いている間はside panelのauto-hideが抑止される。通常は短時間の共存でありデータ破壊なし。対象popoverの所有関係を識別しない点はP3候補に留める。
- useAutoHideのoutside handlerはroot.contains(target)またはtarget.closest(PART_OF_PANEL)を判定。PointerEvent targetは通常Elementだが、型上はEventTargetであり、将来Shadow DOM/Text node等の境界でElement前提が崩れるとclosest呼出しが安全でない。現行のpointerdown target実装ではElementが通常であり、実害未確認のため指摘にしない。

- ProjectInfoPanel commitはsentを先行更新し、echoesに値を追加。reject時はecho除去し、sentが同じ場合のみbeforeへ戻す。連続commitのreject/resolve順が逆転した場合、古いrejectが後続成功後にもsetError(result.message)を行い、現行値が保存済みでも古いエラー表示が残る可能性。Core command処理順と応答順の保証がこのUIコードからは分からないためP3候補として記録し、command response order testが必要。
- ProjectInfoPanelのunmount cleanupはcommitRef.current()を呼ぶ。commitはtimerをclearし、readOnly/invalid/sent equalityを確認。readOnlyでは送信しない。送信中の値はechoesで保持する。unmount後のpromiseはsetErrorを試みるがReact側で無視される。明確な未保存消失経路は静的には確定せず、既存P2-001等との重複なし。
- NoticeStack held effectはheld切替時にtimerをclear/restart。notice object identityが変わるとtimerも再始動するが、notice itemが同じならqueueは既存item参照を維持する。MAX_ATTENTIONで古いattentionを落とす仕様は明示されており上限を超えた無制限保持ではない。
- NoticeBadge countが0になるとclose effectでpanelを閉じる。items dismiss-allは同期的に複数onDismissを呼ぶが、React state batchにより最終countでcloseする。NoticeStack error role=alertと親aria-live=politeの組合せは二重通知の可能性を検討したが、ブラウザ/AT依存で断定できずP3未満。
- RecordingSourcePickerのmetering effectはselected/kind/metering変更で旧active=false、新active=trueを送る。command promiseをawaitせず、rapid toggleではactive=true/falseの完了順序が逆転し得る。Backend actor command順序が送信順を保持するなら問題なし。既存Actor command serializationの境界であり、UI単体からraceを確定できないため重複登録しない。
- SignalIndicatorは250ms intervalでnowを更新し、levelsを読むたびlastSoundAtを更新。音声レベルの購読がある間だけmountされる。interval cleanupあり。レベル値は最大値を0..1へ表示用clamp。状態テキストはwaiting/sound/silentの離散状態であり、数値ごとにaria-live更新する構造ではない。
- StatusBarのstatus wrapper内にrejected role=alertを置く。parent statusのpolite live regionとchild alertのassertive live regionが重なるため、ATによって重複読み上げとなる可能性はあるが、現行のnotice/accessibility integration testがなく再現未確認。P3候補に留める。

### 3回目: counterexamples / false positives / test gaps
- RES-P2-032 counterexample: PopoverButtonをキーボードで開き、panel内の最初のbuttonへfocusした状態でTabを押す。onKeyDownがsetOpen(false)を実行し、focused buttonがportalごとunmountする。Tab既定動作はpreventDefaultされていないため、削除済みactiveElementからのfocus navigation結果が環境依存となり、trigger直後の次のcontrolへ進む保証がない。Escape closeはtriggerへ戻すためTab経路だけ挙動が不統一。PopoverButtonを使うPlayerBar/QuickMenu/AddCommand/RecordingSourcePicker/Timelineの各コンテキストで、Tab/Shift+Tabの遷移先を実DOMで検証し、close前に次のfocus targetへ移すか、close後に明示的にfocusを移す必要がある。
- RES-P3-078 counterexample: Ctrl+SpaceでCaretMenuを開くと最初のmenu itemへfocus。Escapeまたはoutside clickでportalをunmountすると、CaretMenu自身は元のeditor/caretへfocusを戻さない。editor caret selectionが保持されることとDOM focusが戻ることは別であり、次の文字入力/shortcutの受け先が失われる可能性。open前のactiveElement/selection ownerを保存し、close reason別に安全な復帰を行う統合テストが必要。
- RES-P3-079 counterexample: NoticeBadgeを開いてTabで一覧内のdismiss/action buttonへ移動し、Escapeで閉じる。focused childがunmountしtrigger focus復帰がない。focusはbody等へ落ち得る。triggerから開いた直後にfocusがtriggerに残る経路はfalse positiveであり、panel内へ移動した後のcloseをテスト対象にする。

- false-positive exclusions: PopoverButtonのEscape/item closeはtrigger focus復帰あり。CaretMenuはwindow-level Escape listenerでfocusがpanel外でもEscapeを受ける。SideMenu pinned/wideではoverlay auto-hide effectを登録しない。ProjectInfoPanelはtimerをcommit時/unmount時にclearし、readOnly時の保存を抑止。NoticeQueueはattention上限50を設け、duplicate/resolutionを処理。SignalIndicator intervalはunmount cleanupあり。RecordingSourcePicker initial device requestはonCommand refでeffect loopを回避。
- Test gaps: PopoverButtonのTab/Shift+Tab、Escape、outside click、resize、portal内外focus orderを実DOMで検証するテストが見当たらない。MenuItemsのHome/End/disabled-only/role semanticsテストなし。CaretMenu Escape/outside close後のeditor focus復帰、ResizeObserver/unmount raceテストなし。useSidePanelの900px breakpoint、pin/beside/peeking遷移、pointercancel、focus-visible/auto-hide、popover共存の統合テスト不足。ProjectInfoPanelの連続commit/resolve順序逆転、reject rollback、unmount commit、Core echo欠落のdeferred promise tests不足。NoticeBadgeのEscape/outside close focus restoration、NoticeStack hover/timeout/attention retention integration tests不足。StatusBar/NoticeStack/SignalIndicatorのaria-live重複/読み上げ頻度をaxe・NVDA/VoiceOver等で検証していない。OS notification permission denied/disabledの実機確認はBatch64/58のOS bridge acceptanceに残し、本BatchではUI通知表示のみ確認。テスト・CI・axe・実機スクリーンリーダーは未実行。

### Batch 66 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Popover keyboard lifecycle | Escape closeはtrigger復帰、Tab closeはportal unmountと既定Tab移動が競合 | RES-P2-032 |
| Caret command menu | viewport placement/resize/escape/outsideは実装、close後focus復帰なし | RES-P3-078 |
| NoticeBadge | attention保持/一覧表示/escape/outsideは実装、panel childから閉じた際のfocus復帰なし | RES-P3-079 |

| Project metadata autosave | debounce/echo/reject/unmount経路あり、連続保存応答順の競合テスト不足 | deferred promise tests |
| Notice/status accessibility | notice queue bounded、alert/status semanticsあり | nested live-region and screen-reader acceptance |
| Recording source signal | metering lifecycle cleanup、signal state discrete | rapid command ordering / device hotplug acceptance |


| SideMenu auto-hide / resize | pin/overlay/besideとpointer/focus制御を確認 | overlay ownership / focus integration tests |

**結論:** CaretMenu/PopoverButton、SideMenu/useSidePanel/ProjectInfoPanel、NoticeStack/NoticeBadge/noticeQueue、StatusBar/StartupStatus/RecordingSourcePickerを3 passで静的Deep Review。新規P0/P1なし。新規P2は **RES-P2-032**（PopoverButtonがTab keydownでfocus中のportal panelをunmountし、既定Tab移動先が不定となるkeyboard focus-order欠陥）1件。新規P3は **RES-P3-078**（CaretMenu close後のeditor focus復帰なし）と **RES-P3-079**（NoticeBadge panel内からEscape/outside closeした際にtriggerへfocus復帰なし）2件。ProjectInfoPanel連続保存応答順、global popover ownership、nested live-regionの読み上げは候補/テスト不足として留める。コード修正なし。テスト/CI/axe/実機スクリーンリーダー未実行。mainへのマージなし。次Batchは残存UI components / overlays / OS error and permission presentation、未レビューのCSSとcomponent integrationを依存グラフで棚卸しして継続する。


## Batch 67: Home / media import / batch screen / libraries / workspace shell（2027-01-02）

### 対象と境界
- `AppShell.tsx` の media selection/import flow: `placeFor`、`acceptMedia`、`chooseMedia`、file-drop、save-path selection、`runImport`。
- Home UI: `HomeScreen.tsx`、`HomeNewProject.tsx`、`ImportReview.tsx`、recent project search / open / recovery entry points、`ProjectCare.tsx`。
- Batch UI: `BatchScreen.tsx`、queue controls、retry/relocate/remove/cancel actions、confirm flow。
- Library UI: `LibrariesScreen.tsx`、dictionary create/edit/import/export、voiceprint backup/restore/actions、feature/settings status presentation。
- Shared workspace shell: `WorkspaceShell.tsx` / CSS、navigation, progress, responsive layout.
- Batch62のbatch worker/cancel backend、Batch65/66のgeneric dialogs/notice/popover internalsは再レビュー対象外。Batch59/66で記録済みのpath delimiter issueも再登録しない。

### 1回目: component contract / state / dataflow
- AppShellはHome/Editor/Libraries/Batchを単一screen stateで切替。open/new/restoreはrunGuarded経由で未保存確認、Workspace navigationはreturnScreenを更新。native launch filesはsubscribe後takeで取りこぼしを防ぎ、openPathRefで最新callbackを参照する。
- media選択はOS choosePathsまたはPrompt fallbackからraw path listを得て、newline/comma/semicolonで分割しacceptMediaへ渡す。acceptMediaはHomeへ遷移、source folder writable確認、temp dir取得、paths/title/batch/path state設定。single fileはInspectAudio、multiple/batchはoutput folderをセット。file-dropも同じacceptMediaRef経由。
- ImportReviewはsingleとbatchを分け、singleはinspection verdictがsupported/environmentDependentの場合のみImport enabled。title lengthをMETA_LINE_MAXで検証し、save pathとfallback表示を行う。selection後scrollIntoViewを実行。
- runImport batch pathはEnqueueBatch accepted後にreview stateをclearしてBatchへ遷移。single pathはImportAudio accepted、任意のSetProjectMetadata、SaveAs、Editorへ遷移し、saveSettled status後にStartRecognition。finallyでimporting解除。
- HomeScreen recent projectsはname/folder filter、2文字以上で300ms debounce SearchProjects。結果はprojectSearch.queryが現在queryと一致する場合だけ表示。recent rowはavailable/readOnly/unavailableでopen/refreshを分岐。RecoveryBanner/LeftoverBannerはapply/defer/delete/recover/discard commandへ接続。ProjectCareはrevision/backup restoreとBackupProjectを提供。
- BatchScreenはBatchViewを表示。queue-level pause/resume/cancel/retry-failed、job-level retry/relocate/cancel/remove、unconfirmed resultのdiscard confirmationを持つ。state/progress/detail labelはstate unionとprogress kindを分岐して表示。
- LibrariesScreenはvoiceprints/dictionaries/settings tab。dictionary selectionはactive dictionary snapshotからchecked stateを同期。terms requestはtab/selectedDict変更時。CSV exportは対象dictionary terms eventを待ち、native writeFileまたはbrowser download。create dictionaryはCreateDictionary accepted後に新しいIDがdictionariesへ届くのをpollし、initial terms/CSVを適用。voiceprint backup/restoreはpassphrase prompt後command。
- WorkspaceShellはheader/navigation/pageの3領域。960px以下でicon rail、600px以下で横スクロールnavigationへ切替。active page nav itemはaria-current=pageかつclick無効。FileProgressはuseShownProgress経由で表示。

### 2回目: keyboard / focus / async race / failure / resource
- **acceptMediaの非同期選択競合:** acceptMedia(paths)はplaceFor(first)のdirectoryWritable/tempDir await前にscreen=homeへ遷移するが、呼び出し単位のrequest sequence/cancellation guardがない。複数のchooseMedia/dropが重なると、後から選んだBのplaceForが先に完了してBを表示した後、先行AのplaceForが遅れて完了するとAがimportPaths/importPath/importSavePath/importBatchを上書きし、InspectAudio(A)を発行する。ユーザーの最後の選択が古い処理に上書きされる。ImportReviewはその時点のstateをそのまま表示し、runImportも同stateを実行するため、誤ったファイルを意図せず取り込む可能性。**RES-P2-033**として登録。
- acceptMediaはdirectoryWritable/tempDirのrejectをcatchしない。onDrop callbackはvoid acceptMediaであり、chooseMediaのasync IIFEも呼出し元でcatchしないため、path access/temp directory query failureでunhandled rejectionとなり、review stateは更新されず利用者向け理由も表示されない。directoryWritable/tempDirが通常失敗し得るかの実装・OS条件を確認し、現状はP3候補。
- placeForはsource folderがwritableでもtempDirを必ずawaitする。tempDir取得が失敗した場合、source folderを使えるケースまでimport reviewを止める。tempDirはfallbackが必要なときだけ要求できるため不要なfailure coupling。実装上のtempDir failure頻度が不明なためP3候補。
- runImport singleはImportAudio accepted後、SetProjectMetadataのCommandResultを確認せず、SaveAsへ進む。title設定がrejectedでも保存/recognitionへ進み、入力したproject titleが反映されない可能性。UI側でtitle lengthは制限するが、Core側拒否や状態変化は残る。保存前のmetadata rejectionを扱うテストが見当たらずP3候補。
- runImport singleはSaveAs rejectedでもclearImportしてEditorへ遷移し、保存/recognitionは中止する。音声自体はImportAudioで文書へ入っているため失われないが、review panelと入力したtitle/save destinationを消す。SaveAs失敗後はユーザーが再試行できる画面状態を維持するべきであり、**RES-P3-080**として登録。
- runImport batchはEnqueueBatch rejectionならclearImportしないので再試行可能。finallyでbusyを必ず解除。single ImportAudio rejectionもclearImport前なのでreview維持。ImportAudio accepted後のSaveAs rejectionだけclearImportが先行する非対称性を確認。
- single importでSetProjectMetadataがrejectedでもSaveAsへ進むため、上記P3候補と関連する。StartRecognitionはsaveSettled後に呼ばれ、save failedなら開始しない。save waitはstatus predicateで解決される。
- startRecordingはNewProject accepted後にStartRecordingをawaitするが、StartRecordingのCommandResultを検査せずsetScreen(editor)する。録音開始拒否でもEditorへ遷移し、録音が開始したと誤認する可能性。状態バーで拒否理由が見える場合があり、画面遷移自体はデータ破壊なし。P3候補。
- HomeScreen search requestはqueryごとに300ms debounceしcleanupでtimerをclear。response orderはbackend側で最後の結果が遅れて到着する可能性があるが、projectSearch.query照合により別queryの結果は現query panelへ表示しない。古いquery結果が最後に保存されると現queryの検索結果が到着するまでloading表示が続くが、誤った結果を表示しない。
- HomeScreen highlightはsnippet.split(query)のcase-sensitive literal split。backend検索がcase-insensitive/normalization searchの場合、hit自体は返ってもcase差がある抜粋は強調されない。検索結果の欠落ではなく表示品質でありP3未満。
- LibrariesScreen createDictionaryはCreateDictionary accepted後、新規dictionary IDがlatestDictionariesへ現れるまで25ms間隔×40回（最大約1秒）poll。期限切れ時のerror/notice/retryはなくsilent return。実際のCore event→React projectionが1秒を超えるとdictionary自体は作成済みだが、initial terms/CSVのSetDictionaryTerms/ImportDictionaryCsvが実行されず、作成時に入力した用語/CSVが失われる。MockはDictionariesChangedを同期emitするため通常テストでは遅延を再現しない。**RES-P3-081**として登録。
- createDictionaryはSetDictionaryTerms/ImportDictionaryCsvの後続CommandResultを検査しない。後続commandがrejectしてもdialogは既にcloseし、作成済み辞書に初期用語が入らない/CSV未取り込みとなる。Core validation failure時にNoticeが出る場合はあるが、UIは成功/失敗を区別していない。P3候補。
- Dictionary exportはexporting single stateを使い、selected dictionary terms eventのidentity changeとdictionaryId matchでCSV化。連続exportは最後のexporting requestのみを待つ設計で、先行要求のresponseはid mismatchで無視される。古いrequestが最後に到着しても新しいexportのtermsを上書きしない。response identityが変わらないevent pathは追加確認候補。
- Voiceprint restoreはpassphrase prompt後RestoreVoiceprintsをawaitするが、UIで結果を直接表示せずbackend Notice/lastResultに依存。passphrase cancelは何もしない。RenameVoiceprintはwindow.promptで空文字/Cancelを無視、whitespace-onlyはcommandへ渡る。Core validation側で拒否される前提。Backup/restore actionsにbusy disableが一部なく、rapid repeated commandはCore busy rejectionをnoticeで扱う。
- BatchScreen queue controlsはbatch null/emptyでもPause/Resume/Cancel/RetryFailedを常時表示し、無効状態をbutton disabledで表現しない。commandはCore側が状態を検証するためデータ破壊は未確認。job-level stateに応じactionを出し分け、publishing中はremove/cancelを出さない。既存P2-029 bulk cancel raceと重複するUI defectは確認せず。
- RecoveryBanner delete dialogはpending idを現在のrecoveriesから再解決し、対象が消えればdialogも消える。LeftoverBannerはverified=falseでrecover disabled、discardは可能。ProjectCare restore commandsはHomeScreenからAppShellのrunGuarded wrapperへ渡され未保存確認を経由。
- WorkspaceShell active nav itemはclickを無効化、responsive navigationは横scroll。CSS grid/pageはmin-height:0とoverflow:autoで本文scrollを分離。狭幅時topbar/header controlsのoverflowは視覚的な実機検証が必要だが静的な確定不具合なし。

### 3回目: counterexamples / false positives / test gaps
- RES-P2-033 counterexample: chooseMedia(A)を実行し、AのdirectoryWritable/tempDirが遅延。直後にchooseMedia(B)を実行しBのplaceForが先にresolve。BのImportReviewが表示された後にAのplaceForがresolveするとAが全import stateを上書きし、InspectAudio(A)も発行される。最後に操作したBをimportするつもりでprimary actionを押してもAが対象になる。file-dropからも同じacceptMediaへ並行流入可能。request generation idを発行し、最新selectionだけがstate/InspectAudioへ反映されることをdeferred promise testで確認する必要。
- RES-P3-080 counterexample: single file importでImportAudio accepted、SetProjectMetadataを実行し、SaveAsがrejected (permission denied/disk full/path conflict)。runImportはsaved resultを確認する前にclearImport()とsetScreen(editor)を実行するため、review UIとtitle/save destinationを失う。document/audio自体はImportAudioで保持されるためデータ全損ではないが、save retryに必要な入力が消える。batch pathはenqueue rejection時にreviewを維持するため挙動が非対称。SaveAs rejectionをdeferred/rejected commandで検証し、retry pathを保つ必要。
- RES-P3-081 counterexample: CreateDictionary returns accepted but DictionariesChanged event/projection is delayed longer than 1 second. Poll loop exhausts and returns silently. The dictionary later appears but initial terms and CSV are never sent. Mock emits synchronously so current MockBackend tests cannot expose the timing boundary. Replace bounded blind polling with an event-backed waiter with timeout surfaced to UI, or retryable state; test delayed projection >1s and rejected follow-up commands.
- false-positive exclusions: HomeScreen projectSearch.query check prevents stale query results from appearing as current query; acceptMedia uses acceptMediaRef to avoid stale callback closure but does not solve overlapping async invocation order; runImport batch keeps review on enqueue rejection and always clears busy in finally; single ImportAudio rejection also retains review; RecoveryBanner re-resolves pending id before render; LeftoverBanner disables recovery for unverified items; ProjectCare restore actions are wrapped by AppShell unsaved confirmation; WorkspaceShell active nav button is not re-fired; BatchScreen hides job cancellation/removal in publishing state.
- Test gaps: No focused AppShell/acceptMedia deferred-promise tests for overlapping file selection/drop and placeFor failure; no single-import SaveAs rejection test that asserts review/title/path retention; no metadata rejection test after ImportAudio; no delayed DictionariesChanged projection test beyond 1s for DictionaryCreateDialog initial terms/CSV; no follow-up SetDictionaryTerms/ImportDictionaryCsv rejection tests; no export dictionary response-order tests; no rapid voiceprint backup/restore and device/passphrase error UI tests; no BatchScreen empty/paused/active-state command enablement tests; no responsive WorkspaceShell 960/600px layout and keyboard nav integration test. Existing MockBackend.settings.test.ts covers basic dictionary operations and CSV command behavior but not LibrariesScreen create polling. Tests/CI/axe/screen-reader/device verification not executed in this batch.

### Batch 67 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| Media selection/import | import flow and verdict gate are clear; overlapping placeFor completions can overwrite latest selection | RES-P2-033 |
| Single import save failure | document remains imported, but review metadata/path are cleared on SaveAs rejection | RES-P3-080 |
| Dictionary create with initial data | fixed 1s polling can silently skip initial terms/CSV | RES-P3-081 |
| Home project search | query identity guard prevents stale result display | deferred search response tests |
| Batch queue UI | state-gated job actions; queue-level controls remain enabled in empty states | empty-state command tests |
| Library voiceprint/dictionary flows | command/event flow mostly clear; follow-up rejection and async event delays under-tested | delayed projection / command rejection tests |
| Workspace shell | responsive navigation and content scroll separation | 960/600px visual and keyboard acceptance |

**結論:** AppShell media import, Home/HomeNewProject/ImportReview, BatchScreen, LibrariesScreen, ProjectCare, RecoveryBanner/LeftoverBanner, WorkspaceShellと関連CSSを3 passで静的Deep Review。新規P0/P1なし。新規P2は **RES-P2-033**（acceptMediaの非同期placeFor完了順により古いファイル選択が新しい選択を上書きし、誤ったファイルをimportする可能性）1件。新規P3は **RES-P3-080**（single importのSaveAs rejection時にreview/title/pathをclearして再試行情報を失う）と **RES-P3-081**（CreateDictionary後の新規ID検出を最大1秒pollし、timeout時initial terms/CSVをsilent skip）2件。SetProjectMetadata rejection/follow-up command rejection、placeFor failure、startRecordingのStartRecording rejectionは候補として残す。既存P3-069 path delimiter問題は再登録しない。コード修正なし。テスト/CI/axe/実機確認未実行。mainへのマージなし。次Batchは残存UI/CSSの棚卸しを続け、error/permission surfacesと未レビューの画面・統合境界を分割して確認する。


## Batch 68: 残存共通UI / About・Help・InfoTip / 基本操作部品 / ライセンス文書読込（2027-01-02）

### 対象と境界
- HelpPanel.tsx / CSS、AboutPanel.tsx / CSS、InfoTip.tsx / CSS。
- Toggle.tsx、Button.tsx、IconButton.tsx と各CSS、NoteDialog.tsx / CSS、AliasInput.tsx / CSS、PersonRow.tsx、CommandCard.tsx、FindBar.tsx。
- About UIの契約境界としてBackend.tsのappInfo/readNotice、Tauri about.rsの一覧・読込・サイズ制限を確認。
- Batch65/66で既に確認した汎用dialog focus trap/restore、popover/notice内部は再登録しない。Batch45/47で確認した検索一致・文字境界ロジックは既存指摘を再評価する範囲に留める。
- 設定画面全体の残りの状態管理・OSデバイス設定は次Batch以降の棚卸し対象とする。

### 1回目: component contract / state / dataflow
- HelpPanelは静的なオフライン説明を表示し、ショートカット表記のみshortcutHintsから取得。外部I/O・独自状態なし。
- AboutPanelはmount時に任意Backend.appInfoを要求し、version/ASR version or problem/license listを表示。license clickはNoticeFile.idをBackend.readNoticeへ渡し、返った本文をNoticeViewerに表示。NoticeViewerはcloseへ初期focus、Escapeで閉じる。Backend契約ではappInfo/readNoticeはoptional。
- about.rsは実行ファイル隣とresource/licenses、ASR root/licensesを列挙。グループ/ファイル名のIDのみ受け取り、一覧にある直接ファイルだけをread対象とする。最大4MiBのmetadata check後にreadし、UTF-8 lossy変換する。サブディレクトリ・外部パスをIDから指定できない。
- InfoTipはmouse hover delay、click pin、outside pointerdown/Escape/scroll/resize close。bubbleはfixed positioning、buttonとbubbleのpointer境界でhover timerを共有。useEffect cleanupでtimer/listener解除。
- Toggleはcontrolled switch semantics（role=switch/aria-checked）、Button/IconButton/CommandCardはnative button semanticsとdisabled/typeの伝播。IconButtonのvisible textはaria-hiddenで、accessible nameはlabel。
- NoteDialogはConfirmDialogへheading/note draftを渡し、heading 120 code points / note 2000 code pointsで保存を抑止。AliasInputはcontrolled aliases + local draft、separator/Enter/blurでcommit、Backspaceで最後のchipをdraftへ戻す。PersonRowはInlineField/状態/削除/詳細の合成。FindBarはCSS Custom Highlightで本文DOMを変更せず最大2000 ranges、一覧表示最大200件。
- CSSはAbout本文のmax-height/overflow、AliasInput chip wrap、IconButton label mode、Toggle reduced-motionを確認。Help contentは通常flowで、長文/狭幅時に折返す構造。

### 2回目: keyboard / focus / async race / failure / resource
- AboutPanelのlicense readはfile clickごとに独立したPromiseを開始し、request identity/generation guardがない。Aを開いてBを続けて押し、Bのreadが先に完了した後Aが遅れて完了すると、最後にAの本文でviewerを上書きする。表示対象とユーザーが最後に選択したライセンスが食い違う。RES-P3-083として登録。
- AboutPanelのreadNotice rejectionは共通errorへ表示されるが、複数要求の遅延順で古い要求のエラーが新しい成功後にも残り得る。上記request identity guardで合わせて解消できる。unmount後の完了も抑止されないが、主影響はstale state/誤表示。
- about.rs::readはmetadata.len()で4MiB上限を確認した後、別syscallのstd::fs::readで全体をallocateする。検査と読込の間にファイルが拡大/差し替えられると上限を超えるallocationが可能。通常は同梱licensesで外部書換えは想定しにくく、ローカルfilesystem race条件のP3 hardening。bounded read (take(MAX+1)) と読み込み後の実サイズ検査が必要。RES-P3-082として登録。settings_file::read_versionedの同型TOCTOU（既存RES-P3-075）とは別のread path。
- AboutPanel appInfo failureはerror文字列をloading位置に表示し、retry actionはない。component再mountで再要求されるため軽微な復旧性候補。
- InfoTipはbubbleのtopをbutton.bottom+6に固定し、viewport下端でflip/vertical clampしない。下端近くの設定項目ではbubbleがviewport外へはみ出す可能性。scroll/resizeで閉じるので配置後のscroll driftは防止。P3未満の表示改善候補として留める。
- InfoTip hover timers/listenersはcleanupあり。Escape listenerはcapture phaseで処理しtriggerへfocus復帰。outside pointerdownは閉じるがクリック対象へfocusは自然に移る。
- Toggle/Button/IconButton/CommandCardはnative buttonでEnter/Space/disabled/type semanticsをブラウザに委ねる。IconButtonのpressedはaria-pressed、PersonRow detailsはaria-expanded。Toggleはlabelをaria-labelに持つ。
- NoteDialog Enter保存はIME composing時を除外し、長さ条件を確認する。ConfirmDialogのconfirm button経路と同様のvalidationだが、heading Enter handlerはheading CR/LFを正規化せずh.trim()でonSaveする点が別経路。通常inputではEnterで改行が入らず、paste改行はあり得るため、heading newline normalizationの一貫性はP3未満の候補。
- AliasInput separator commitは入力文字列全体を分割しtrim/filter、既存値と重複を除外。termと一致したaliasはproblemを出して除外。composition中のEnterをcommitしない。blur commitによりフォーカス移動時もdraftを反映する。
- FindBarのmatchRangeはmatchPartsの非空配列を前提に末尾を取得。matches生成契約により非空であることを前提とし、DOM host欠落時はnull。highlight effectはmatches/index更新時にglobal registry keyをset/deleteしcleanupで削除。別FindBar同時mount時は同一global keyを共有するが、アプリ内同時表示は単一FindBar想定。
- FindBar list indexはresults.slice(0,200)の表示indexをonPickへ渡す。resultsはmatches順の先頭200件を前提とするため、生成元の順序/件数契約を引き続き確認する。現コード上の独立した破綻は確認せず。
- CSS: Toggleはprefers-reduced-motion対応。Button/IconButton focus-visibleを確認。IconButton text modeはnowrap/ellipsisだが狭幅時の実機layoutは未検証。About license list wrapとviewer text scrollは静的に妥当。

### 3回目: counterexamples / false positives / test gaps
- RES-P3-083 counterexample: AboutPanelでlicense Aを押してread A pending、続けてlicense Bを押してread B pending。BがresolveしてB viewer表示後、AがresolveするとA viewerが後勝ちし、最後に選択したBではなくAが表示される。Aがrejectした場合もB成功後にerrorを表示し得る。request sequenceを付与し最新requestのみviewing/errorを更新するdeferred promise testが必要。
- RES-P3-082 counterexample: metadataで4MiB以下と確認した直後に別プロセス/同一ユーザー権限のローカル処理が対象fileを4MiB超へ拡張し、std::fs::readが新しいサイズ全体をallocateする。事前metadata checkだけではread時点の上限を保証しない。4MiB+1までのbounded read、またはFile::takeで上限を強制し、超過を拒否するテストが必要。
- false-positive exclusions: appInfo/readNoticeのoptional chainingはBackend optional method欠落時に呼出し連鎖を短絡する。About notice idは一覧から選ばれたgroup/nameのみをreadへ渡し、../等の外部パスはlist lookupで拒否。InfoTip timer/listener cleanupあり。Toggleはnative switch role/checked state、IconButtonはaccessible labelを持つ。NoteDialog/FindBarはIME composing中のEnterを保存/検索操作へ変換しない。AliasInputは重複aliasとterm同値aliasを抑止する。
- Test gaps: AboutPanel/InfoTip/HelpPanelの専用component testsは検索上見当たらず。AboutPanelのappInfo reject/loading、readNotice reject、連続read応答逆転、unmount時の応答を検証するdeferred promise testsが不足。about.rsの4MiB境界は現行テストで確認されていない（確認できたunit testsは一覧/path拒否とASR状態遷移）。InfoTipの下端配置、hover enter/leave delay、pin/outside/Escape、scroll/resize closeを実DOMで検証するテスト不足。ToggleのSpace/Enter、disabled、aria-checked更新、InfoTipとの狭幅/高contrast表示はaxe・実機で未確認。AliasInputのIME separator、paste複数区切り、blur commit、term collision、controlled parent update tests不足。NoteDialogのheading paste newlineとEnter save、境界長、IMEのintegration tests不足。FindBarの200/2000上限、global CSS Highlight非対応ブラウザ、複数mount、DOM更新後のRange invalidationのintegration tests不足。テスト/CI/axe/スクリーンリーダー/OS実機は未実行。
- 3 passを通じ、HelpPanelの静的説明、Toggle/Button/IconButton/CommandCardのnative semantics、AliasInputのseparator/blur/backspace、NoteDialogの長さ制限、FindBarのhighlight/list capに新規P0/P1/P2の確定指摘なし。視覚配置・テスト不足は受入検証項目に留める。

### Batch 68 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| About license viewer | 複数readの完了順により最後の選択と表示が逆転 | RES-P3-083 |
| License file read bound | metadata checkとreadが別操作で、TOCTOUで4MiB制限を越える可能性 | RES-P3-082 |
| InfoTip | hover/pin/cleanupは実装、viewport下端のvertical clampなし | visual acceptance |
| Shared controls | native keyboard semanticsとdisabled/pressed stateは明確 | high contrast / screen reader acceptance |
| NoteDialog / AliasInput | validation/IME/commit経路あり | paste/blur/deferred integration tests |
| FindBar | highlight/list capあり、CSS Highlight依存 | unsupported browser / multiple mount tests |
| Help/About content | offline static help and license display | locale completeness / narrow viewport acceptance |

**結論:** HelpPanel/AboutPanel/InfoTip、共通Button/Toggle/IconButton/CommandCard、NoteDialog/AliasInput/PersonRow/FindBarと関連CSS、およびBackend/about.rsのライセンス文書境界を3 passで静的Deep Review。新規P0/P1/P2なし。新規P3は RES-P3-082（about.rsのmetadata size check→std::fs::read間TOCTOUで4MiB上限を迂回する可能性）と RES-P3-083（AboutPanelの複数readNotice応答順逆転で最後に選択したライセンスと異なる本文を表示）2件。InfoTip viewport下端配置、AboutPanelのretry UX、IME/blur/Highlightの統合テスト不足は候補・受入項目に留める。コード修正なし。テスト/CI/axe/実機検証未実行。mainへのマージなし。次Batchは計画書のファイル棚卸しと既レビュー対象を照合し、残存設定UI・テスト/スタイル・配布/ドキュメントを未確認単位で継続する。


## Batch 69: 設定ペイン / UI設定永続化 / 入力デバイス設定 / エンジン状態表示（2027-01-02）

### 対象と境界
- `AsrSettingsPane.tsx`（全2176行を範囲分割）、`AsrSettingsPane.module.css`、`SettingsPanel.tsx` / CSS。
- `InputDevicePanel.tsx` / CSS、`RecordingSourcePicker.tsx` / CSS、`inputLevel.ts`、`useStreamVisuals.ts`、関連contract / app-core input_device / Mock command flow。
- `uiPrefs.ts` / test、`localPref.ts`、`settingsSearch.ts`、`engineDetails.ts` / test、`EngineDetails.tsx` / CSS。
- Batch64でレビュー済みのShortcutSettings本体とkeyboard shortcut command race、Batch61でレビュー済みのRecorderWidget/RecordingSourcePicker lifecycleの主要項目は再登録せず、AsrSettingsPaneからの組み込み・設定画面固有の境界のみ確認。
- Batch65/68でレビュー済みの共通modal focus / InfoTip / Toggle/Buttonは呼出し契約のみ再確認。

### 1回目: contract / state / dataflow
- SettingsPanelはrole=dialog/aria-modal、open時にdata-autofocusを優先してfocus、Tab trapはfocusTrap.nextTrapIndexを使用、close/unmount時にopenerへfocusを戻す。Backdrop clickとEscapeでclose。
- AsrSettingsPaneはpage/panelの2 layout、basic/detailの2 level、カテゴリ選択、全カテゴリ横断検索をPageView contextで統合。基本表示対象はBASIC_CATEGORIES、プロジェクト上書きやengine failure/memory limitがある場合は該当カテゴリを追加。設定本体がnullでもPC表示設定・入力設定・バックアップ/データ管理を表示。
- 設定検索はNFKC + lowercase + カタカナ→ひらがなfold、全検索語が対象文字列に含まれる方式。Rowはscope/label/desc/controlの文字列を対象にし、Foundはカテゴリ・グループの説明文字列を対象にする。検索中はCSS :has([data-found])で空カテゴリ/グループを非表示。
- UI prefsは1 JSONをlocalPrefへ保存し、parseUiPrefsでenum/数値範囲を検証。updateUiPrefsはcopy/assist/subtitle/sideMenuをshallow mergeしてcurrentを置換し、storage eventで別window同期。localPrefはstorage access例外をcatchして保存不可時は当該起動中のみ適用。
- AsrSettingsPaneのcore settingsはCommandResultを返すonCommandへ委譲。project/app settings、recognition mode/language、hotwords、known speakers、save/backup、settings/key export-import、app DB backup/restoreを各commandで操作。SettingsPanelのカテゴリ/節開閉はlocalPrefへ保存。
- InputDevicePanelはInputDevicesViewのselected/selectedChannels/levelTest/errorを正本として表示。RecordingSourcePickerはRequestInputDevices、SetInputDevice、SetInputLevelTestを送る。InputDevicePanelはチャンネル選択と手動level testを追加し、level test中だけLevelMetersを購読。
- contract/app-coreはSetInputChannelsを0始まり・null=allで保存し、Web会議では拒否。デバイス切替時にチャンネル指定を全選択へ戻す。SetInputChannels実行時はlevel testを終了し、InputDevicesChangedを発行する。
- EngineDetailsはlive/offline engine state、limitedByMemory、feature unavailable、English model unavailable、voiceprint access denied/unavailableをlabel単位でdedupeして表示。InfoTipでdetail/remedyを提示する。

### 2回目: keyboard / focus / async race / failure / resource
- FileTransferRowのpick/runはasync関数だが、askPath rejectionとonCommand transport rejectionをcatchしない。通常のCommandResult rejectedはinline alertへ表示する一方、Promise自体のrejectはunhandled rejectionとなり、resultが更新されない。呼出元のcommand adapterが常にresolveする保証が契約上明文化されているか、transport failure時のerror pathが不足。
- SaveSettings.commitIntervalは入力draftをnullにしてからSetBackupIntervalを送る。UI inputはmin=10/max=60/step=10だが、これらはnative constraint hintであり、blur/Enter時にvalidityを検査せず、11/15/70等も送信する。Core contractは10〜60の10分単位以外をInvalidSettingでrejectする。CommandResultも確認せずdraftを破棄するため、無効値・一時的なcommand rejectionで入力値と理由が消え、利用者は再入力が必要。RES-P3-084として登録。
- ChangeHistorySettings.commitもdraftをclearしてからvoid onCommandし、rejected resultを表示しない。BackupIntervalと同型の設定UX候補。FileTransferRow・ChangeHistorySettingsのtransport rejectionはcatchなし。独立P3として分けず、設定画面command rejection handlingのテスト候補に記録。
- InputDevicePanelのunmount cleanupはSetInputLevelTest(false)をvoid fire-and-forgetで送る。transport promise rejection時はunhandled rejectionとなるが、通常のCommandResult rejectedは表示されない（cleanup後に表示先もない）。RecordingSourcePickerのmount RequestInputDevices、metering start/stop、refresh、chooseも多くが結果を無視し、Promise rejectionをcatchしない。OS device listing失敗自体はInputDevicesView.errorへ反映される契約だが、transport/actor failureはUIで区別されない。
- RecordingSourcePickerのmetering effectはselected/kind変更ごとにfalse cleanup→true startを送り、最新onCommandをref経由で呼ぶ。dependency churnによる無限再取得を避けている。InputDevicePanel cleanupもlatest command refを使用。二重start/stopのeffectは確認したが、同一画面内でpickerのmeteringとmanual levelTestを同時に所有する構造は単一InputDevicePanel配下にまとまる。
- InputDevicePanel channel controlsはselectedChannels propsを基にtoggleChannelし、commandを送る。rapid clicks before InputDevicesChanged projection can compute from stale selection and issue last-writer-wins requests; UI projection/event latency dependent. Since commands are serialized through Actor and each command updates view, second click may use previous render state. This is a possible interaction race but no confirmed data corruption beyond last selected state; P3 candidate.
- SetInputChannels on app-core calls end_level_test_events before changing channels and emits InputDevicesChanged. Selecting a channel while test is active stops metering; UI levelTest projection should hide meters. The UI does not explicitly disable channel checkboxes while testing, but command semantics handle stop.
- SettingsPanel keydown listener uses window bubble phase. Inputs like SettingsSearch stopPropagation for Escape only when query non-empty, allowing empty-query Escape to close the panel. Tab trap uses focusable query and visible offsetParent. The SettingsPanel is distinct from generic dialogs reviewed in Batch65; current opener restore exists.
- SettingsSearch mounts and focuses its own input while SettingsPanel also focuses data-autofocus. Both target same node, so redundant focus only; no competing focus target.
- UI prefs parse handles malformed JSON, wrong enum, numeric bounds, nested values; storage getter/setter exceptions are contained. updateUiPrefs persists JSON then notifies local listeners; storage event covers other windows. A failed localStorage write still updates in-memory current and remains effective for this run as documented.
- EngineDetails FEATURE_REMEDIES dictionaryLive currently references the hotwordsLive remedy translation key. Thus when dictionaryLive is unavailable, the displayed "how to restore" guidance is the hotword remedy rather than dictionary remedy. This is a deterministic user-facing copy/semantic mismatch. RES-P3-085 registered. Existing engineDetails tests check only remedy nonempty and do not assert feature-specific remedy text.
- AsrSettingsPane UI controls generally call onCommand without displaying rejected CommandResult for settings toggles/selects (recognition mode, primary language, app/project toggles, hotwords, autosave, backup, app DB backup/restore). Some backend operations publish Notice separately, but invalid settings are rejected as CommandResult; the UI can remain unchanged without contextual feedback. Record as broad hardening/test candidate; not enumerate every control as separate defect.
- CSS review: page split switches to one column <=900px; category buttons wrap <=900 and become compact <=600. Settings panel width is min(460px, viewport-16px), body overflow auto. Input selectors flex-wrap and meter widths are capped. Focus-visible is present on main controls; theme radio uses visually hidden native input with :has(:focus-visible) on card. Reduced motion explicitly disables EngineDetails busy pulse; other settings transitions remain short decorative transitions.

### 3回目: counterexamples / false positives / test gaps
- RES-P3-084 counterexample: backups.intervalMinutes=30. User enters 15 (step mismatch) or 70 (out of range) and presses Enter/blur. commitInterval converts Number, clears intervalDraft, sends SetBackupInterval. Core rejects because contract is 10–60 in 10-minute increments. UI ignores result; controlled value returns to saved 30 and no inline explanation remains. Add explicit integer/range/step validation and preserve draft/show rejection. Tests for 10,20..60 accepted; 0,11,15,70,NaN/empty rejected without losing user input.
- RES-P3-085 counterexample: engine feature list marks dictionaryLive unavailable; engineDetails builds a limited row and FEATURE_REMEDIES["dictionaryLive"] returns tr("engineDetails.featureRemediesHotwordsLive"). User sees hotword remedy despite dictionary feature being unavailable. Add dictionary-specific translation key and assert exact remedy for every FeatureKey.
- False-positive exclusions: SetInputChannels backend intentionally stops level test and resets selected channels on device change; this is not a lost user setting race. SettingsPanel's opener focus restoration and Tab wrapping are implemented; no duplicate generic modal P2. SettingsSearch's Escape stopPropagation is conditional on non-empty query so first Escape clears query and second closes settings, an intentional two-step interaction. localPref storage exceptions are intentionally best-effort and documented; in-memory current remains valid for current session. uiPrefs storage event only syncs other windows, while same-window subscribers are called directly.
- Test gaps: AsrSettingsPane.test is renderToStaticMarkup and verifies category/section order, basic/detail presence, selected scope and role attributes, but not interactive state transitions, search matching/empty state, category persistence, cross-window UI prefs, file import/export errors, invalid numeric interval, stale command rejection, or delayed/failed askPath. InputDevicePanel has no dedicated component test found; RecordingSourcePicker.test covers static selection labels/options but not command rejection, delayed RequestInputDevices, meter start/stop, unmount cleanup, or rapid channel toggles. engineDetails.test verifies dedupe/reason presence but not remedy mapping per feature; dictionaryLive typo escapes. uiPrefs.test covers malformed JSON/range/enum/migration/theme and side width, but not storage failure/event synchronization and nested patch preservation under successive updates. settingsSearch.test file not found; NFKC/fullwidth/kana behavior, all-word semantics, nodeText extraction and React element edge cases lack direct tests. CSS tests do not cover 900/600px widths, high contrast, zoom 200/400%, long translated labels, reduced motion or screen-reader navigation. No tests/CI/axe/screen-reader/device hardware were executed in this review.

### Batch 69 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| SettingsPanel focus | opener restore + Tab trap implemented | interactive focus tests |
| Settings search | NFKC/kana fold + all-word match + CSS filtering | unit tests / long label and locale acceptance |
| UI preferences | bounded parse + best-effort storage + multiwindow sync | storage exception and storage event tests |
| Backup interval input | native min/max/step but no commit validation or rejection display | RES-P3-084 |
| Engine remedy copy | dictionaryLive points to hotwords remedy | RES-P3-085 |
| Input-device controls | event-driven selected state, level test cleanup | command failure / delayed projection tests |
| Settings command feedback | many rejected CommandResults are ignored | centralized rejection UX review |
| Responsive CSS | 900px/600px layout transitions and overflow handling | 200/400% zoom, high contrast, narrow-window acceptance |

**結論:** AsrSettingsPane全域、SettingsPanel、InputDevicePanel/RecordingSourcePicker、UI prefs/settings search/localPref、EngineDetailsと関連CSS・テスト・input-device contract/Core/Mock境界を3 passで静的Deep Review。新規P0/P1/P2なし。新規P3は **RES-P3-084**（SetBackupIntervalのUI入力がstep/rangeをcommit時に検証せず、rejected resultを無視してdraftを破棄）と **RES-P3-085**（dictionaryLive unavailable時にhotwordsLive用の誤ったremedyを表示）2件。その他、settings command rejectionの一貫したinline feedback、InputDevicePanel/RecordingSourcePickerのtransport rejection handling、rapid channel toggleのstale projection、responsive/zoom/a11y acceptanceを候補として記録。コード修正なし。テスト/CI/axe/実機検証未実行。mainへのマージなし。次Batchは計画書の未レビュー一覧と照合し、残るMenuEditors/Project/Metadata/Settings integrationやアプリ起動・権限エラー表示を重複なく分割する。

## Batch 70: メニュー配置エディタ / プロジェクト情報・メタデータ（2027-01-02）

### 対象と境界
- `apps/desktop/src/components/MenuEditors.tsx` / `MenuEditors.module.css`。
- `apps/desktop/src/app/editorCommands.ts` / `menuLayout.ts` / `editorCommands.test.ts`。
- `apps/desktop/src/components/ProjectInfoPanel.tsx` / CSS、`SideMenu.tsx` の InfoPanel 組み込み・SetProjectMetadata dispatch。
- `apps/desktop/src/app/projectMetadata.ts` / test、`apps/desktop/src/backend/mock/projectOps.ts` の SetProjectMetadata、`useDocumentSession.ts` の command rejection transport wrapper。
- `packages/contract-ts/src/generated/ProjectMetadataView.ts`、`crates/contract` から生成されるメタデータ契約、`crates/app-core/src/project_metadata.rs`、`crates/app-core/src/project.rs` の trim metadata flow、`crates/vdoc/src/metadata.rs` の永続化検証。
- Batch69で確認したuiPrefsの永続化・parse境界は、メニュー配置エディタからの呼出し契約に限定して再確認。Batch67のImportReviewやBatch69の設定画面本体は再レビュー対象にしない。

### 1回目: contract / state / dataflow
- MenuEditorsのOrderedListはitemsの順序を表示し、上/下移動・削除・追加を提供。QuickMenuEditorはleft/center/rightの3領域に同一MenuCommandIdを重複配置しないよう、全領域のused集合からunusedを算出。placeCommandは全領域から対象IDを除去してから指定先末尾へ追加する。SideMenuEditorはSIDE_ITEMSに含まれるIDのみを表示・配置し、PlayerChooserはPLAYER_COMMANDSの既定値と異なるbooleanのみを保存する。
- editorCommands.tsはMenuCommandId / SideItemId / EditorCommandIdを分離。parseQuickLayout/parseSideItemsは未知IDと重複IDを除去し、既知の順序を保持。PLAYER_COMMANDS、MENU_COMMANDS、SIDE_ITEMSのID重複をテストで検査する。
- ProjectInfoPanelはProjectMetadataViewをdraft/latest/sent/echoesに分け、800ms debounceまたはfocus離脱でSetProjectMetadataを送る。入力中の録音時刻だけのCore更新はdraftの他フィールドを保持し、外部プロジェクト更新はdraft全体を置換する。送信した値のechoを識別して入力中draftを上書きしない。
- SideMenu.InfoPanelはproject.metadataをProjectInfoPanelへ渡し、onSaveをrun(SetProjectMetadata)へ接続。useDocumentSession.runはBackend.invokeのPromise rejectionをcatchし、FeatureUnavailableのrejected CommandResultへ変換するため、UIは通常のCommandResultとして処理できる。
- projectMetadata.tsは1行200文字、複数行4000文字、参加者/タグ/custom各100件をUI側で検査し、tidyMetadataで空白と空項目を正規化。Coreは同じ上限をvdoc::check_metadataで検査し、unknown metadata extraを保持する。
- 音声trim時、Project::trimmed系の生成経路はproject_metadata::trimmed_timesを呼び、録音開始時刻にhead秒を加え、録音終了時刻からtail秒を引く。Rust側delayedはYYYY-MM-DDTHH:MM[:SS]形式を解析し、days_from_civil/civil_from_daysで日時を移動する。

### 2回目: keyboard / focus / async race / failure / resource
- OrderedListはnative ol/li/selectとbuttonベースのIconButtonを使用し、並べ替え・追加・削除はキーボードから操作可能。端の移動ボタンはdisabled。QuickMenuEditorの移動先selectは現在位置をvalueにし、変更時にplaceCommandを通す。CSSは項目名をellipsisで省略し、配置selectを行内に収める。
- QuickMenuEditor/SideMenuEditor/PlayerChooserはuseUiPrefsのsnapshotを読み、updateUiPrefsが同期的にcurrentを置換してlistenerへ通知する。複数操作を同一snapshotから合成する箇所はあるが、通常のReact discrete eventごとに外部store更新が同期通知される。今回の静的証拠だけでは実害のある更新消失を確定できない。
- ProjectInfoPanelのcommitは送信前にsentを更新し、CommandResult rejected時にはechoを除去しsentを以前の値へ戻す。実際の呼出元はuseDocumentSession.runで、backend.invokeのtransport rejectionもrejected結果へ正規化される。したがって、onSave Promise rejectionが未処理になるという仮説は実際の本番呼出経路では成立せず、指摘にしない。
- ProjectInfoPanelのunmount cleanupはcommitRef.current()を呼び、残っているtimerをclearしてから有効draftを送信する。Promiseの完了をcleanupからawaitはできないため、ウィンドウ終了直前のflushは実機/統合テストで確認すべき候補。ただし通常のパネル切替ではBackendが存続し、Command invokeは継続する。現状ではデータ損失の確定条件を示せないためP2/P3の確定指摘にしない。
- ProjectInfoPanelはreadOnly時に編集コントロールをdisabled化し、commitもreadOnlyで停止する。metadataProblemが存在する場合は送信しない。送信中にdraftが進んだ場合、古い応答はsent.current一致時だけsentをrollbackする。
- Rust delayedのvalid条件はyear 1..=9999、month 1..=12、day 1..=31、hour/minute/secondの範囲を検査する一方、月ごとの日数・閏年を検査していない。days_from_civilはdayが月末を超えた値も隣月へ正規化する。Coreのcheck_metadataは日時文字列をline_okで検査するだけで、暦日妥当性を拒否しない。UIのrecordedPartsはDate.UTCによる実日付チェックを行うが、metadataProblemは暦日妥当性をcommit拒否条件にしていないため、警告表示のある不正日付も保存可能。
- Rust delayedのseconds加算はtrim head/tailから供給される。通常の音声長に対する整数演算は余裕があるが、巨大duration境界の追加検証は別途必要。今回の指摘は月日妥当性に限定し、整数overflowを根拠なく同じ問題へ統合しない。

### 3回目: counterexamples / false positives / test gaps
- **RES-P3-086** counterexample: metadata.recorded_atに `2026-02-30T10:00:00` を設定する。UIのrecordedParts/recordedClockは実日付として解釈できず注意表示を出すが、metadataProblemは改行/文字数のみを検査するためSetProjectMetadata送信を止めない。Coreのvdoc::check_metadataもline_okのみで受理する。後に音声の先頭を1秒trimすると、delayedはday=30を有効範囲1..31として受理し、days_from_civilが2月30日を3月2日相当へ正規化して `2026-03-02T10:00:01` を生成する。ユーザーが入力した不正な自由記述日時が、trim操作によって別の日時へ黙って変化する。末日を超える日付（例: 4月31日）でも同型。月ごとの日数と閏年を検証してから補正するか、日時として妥当でない値は元文字列を保持する必要がある。回帰テストは2月30日、4月31日、平年2月29日、閏年2月29日、通常の月跨ぎ/年跨ぎを含める。確度: confirmed（静的コード経路と入力条件が一致）。優先度P3。
- False-positive exclusions: onSave transport rejectionの未処理説は、useDocumentSession.runがinvoke rejectionをCommandResultへ正規化するため除外。メニュー配置の重複/未知IDはparseQuickLayout/parseSideItemsで除去され、moveItemはID未存在・端位置でno-op。readOnlyのcommitも停止される。これらを不具合として登録しない。
- UIとCoreの検証差: metadataProblemは参加者/タグの重複をtrim前の文字列で判定する一方、送信値はtidyMetadataでtrimされるため、`[" a ", "a"]` のような入力はUIの事前検証を通過しCoreで重複拒否される。またUIのsingle-line検証はCR/LFのみだがCoreのline_okは全制御文字を拒否し、description/custom valueも制御文字許可範囲に差がある。いずれもrejected結果がProjectInfoPanelのerrorへ表示されdraftは保持されるため、現時点ではUX/validation parityの改善候補とし独立指摘にはしない。
- Test gaps: editorCommands.test.tsはmenu IDの重複、parse、順序、未知ID除去を確認するが、MenuEditorsの操作イベント・複数領域間移動・rapid successive changes・keyboard/focus・狭幅表示はcomponent testで確認していない。ProjectInfoPanelの専用component testは見当たらず、debounce/blur/unmount commit、echoと録音時刻更新の競合、CommandResult rejection後の再送、readOnly、custom key候補の登録/削除、project switchを統合して検証していない。project_metadata.rsのdelayed testsは正常な月末/年跨ぎを確認するが、月日不正・閏年境界を検査していない。vdoc metadata testsは文字数/改行/重複/未知項目保持を確認するが、暦日妥当性は仕様として検証していない。テスト/CI/axe/実機は未実行。

### Batch 70 判定

| 観点 | 判定 | 残作業 |
|---|---|---|
| MenuEditors / layout | ID whitelist・重複除去・native controls | component操作/keyboard/focus/rapid event tests |
| ProjectInfoPanel commit | debounce/blur/unmount flush、echo保護、rejection rollback | unmount/close/project-switch統合試験 |
| Metadata validation | 文字数/制御文字/重複のUI-Core差が一部残る | trim後の重複判定・control validation parity |
| Metadata time trim | 月日妥当性の検査なしで暦日を正規化 | RES-P3-086 |
| Responsive / a11y | CSS overflow/ellipsis、native inputs、aria labels | zoom/long locale/high contrast/screen reader acceptance |

**結論:** MenuEditorsとeditorCommands/menuLayout、ProjectInfoPanel/SideMenuの保存配線、projectMetadata.ts、TypeScript contract、Mock、Rust Core/VDocのmetadata validationおよび音声trim時の日時補正を3 passで静的Deep Review。新規P0/P1/P2なし。新規P3は **RES-P3-086**（不正な暦日がmetadataとして受理され、trim時に別の有効日時へ暗黙正規化される）。UI/Core検証差、ProjectInfoPanelのunmount flush、メニュー操作の統合テスト不足は候補・受入項目として記録。コード修正なし。テスト/CI/実機検証未実行。mainへのマージなし。次Batchは残存ファイル棚卸しと照合し、起動・権限・エラー表示、未確認CSS/テスト、build/package/docs/lockfileを重複なく分割して継続する。

## Batch 71: CI / build・配布 / E2E・実機検証スクリプト（2027-01-02）

### 対象と境界
- .github/dependabot.yml、ci/docs/release/stress/trial workflows。
- root Cargo.toml / package.json / pnpm-workspace.yaml、apps/desktop/package.json、src-tauri Cargo.toml / build.rs / tauri config / capabilities / NSIS strings。
- tools/check-docs.mjs、check-messages.mjs、check-no-network.sh、check-version.sh。
- tools/package/*（asr-files manifest、source pins、bundle checker/test、stage-asr variants、portable packers、third-party-notices generator）。
- tools/e2e/*、tools/device-test/app-check.mjs、tools/design/*、tools/trial/*。
- Cargo.lock / pnpm-lock.yaml は形式・pin・integrity・importer整合を静的確認。lockfile全依存の脆弱性調査は完了扱いにしない。
- Batch58/68のTauri runtime実装は再レビューせず、workflow/config/scriptからの呼出し・権限・配布契約を照合。

### 1回目: architecture / contract / dataflow
- CIはWindows/LinuxでRust fmt/clippy/test、Windows SMB共有テスト、Linux no-network検査を実行。Frontend jobはNode 22 + pnpm frozen install、version/license/message check、PowerShell/shell syntax、typecheck/test/buildを実行。ActionsはSHA pin。CI permissionsはread-only、Release contents write、Trial contents/actions read。
- docs workflowはMarkdown変更・package script変更で相対リンク/anchorとASR bundle checker testsを実行。CIのMarkdown ignoreと対応。
- ReleaseはASR source repo/commit/versionをasr-source.envで固定し、英語モデルはSHA-256を検証。ASR staging後に全ファイルsize/hash manifestを生成し、portable ZIPとNSISを展開してmanifest照合。third-party noticesも再生成一致を確認。
- asr-files.txtが必須/確認のみ/optional/代替ファイルを定義し、stage scriptsとcheckerが共通参照。checkerはASR root下の通常ファイル・実ディレクトリを確認し、symlink・特殊ファイル・root外pathを拒否。manifestは全ファイルsize/SHA-256を比較。
- Third-party notices generatorはWindows/Linux targetのCargo runtime dependency graphとnpm production dependenciesから一覧を作り、ライセンス本文を集約。ASR配布物のライセンスは別ディレクトリ。
- Tauri capabilitiesはmain/recorderにcore:defaultのみ。CSP connect-srcはIPCに限定。check-no-networkはdesktop-asr normal dependency graph、capability、CSP、UI fetch/WebSocket/EventSource等を検査。
- root/package manifestsはworkspace importerと一致。packageManager pnpm 10.28.0、CI Node 22。Cargo workspace resolver 3、edition 2024、rust-version 1.85、unsafe_code forbid、clippy all/pedantic warning。Cargo/pnpm lockは依存バージョンとintegrity/checksumを固定。
- Trial updaterは成功したworkflow runからartifactを取得し、trial.jsonのexe SHA-256とASR commit互換性を確認してからexeを置換。Window-checkは試験専用データ領域で起動し、窓操作と終了を確認。

### 2回目: lifecycle / failure / path / security
- **RES-P2-034**: stage-asr.sh / stage-asr-windows.sh はユーザー指定OUTに直ちに rm -rf "$OUT"、stage-asr.ps1 は Remove-Item -Recurse -Force $Out を実行する。OUTが誤ってASR source root（DIST/ROOT/Repo）やrepository root等に一致・包含しても検査がない。例えば stage-asr.ps1 -Dist D:\asr -Repo D:\asr-src -Out D:\asr-src では、RepoをResolve-Pathした後に同じフォルダを再帰削除し、入力ソースを消す。Linux版も同じ。最小対策は正規化後のOUTをDIST/ROOT/Repoと比較し、同一/祖先/子孫の危険な重複を拒否すること。回帰テストは同一パス、OUTがsourceの親、repo root、通常の安全な別ディレクトリ。確度 confirmed。優先度P2。
- tools/device-test/app-check.mjs は各テスト失敗をcatchしてresに記録し、最後にprocess.exit(0)を無条件実行する。失敗を含む実行でもOS exit codeが0となり、runnerが終了コードだけで判定すると成功扱いになる。ログには失敗が出るが機械判定の契約は破綻。**RES-P2-035**。最小対策は全試験成功時だけ0、いずれか失敗なら1、初期化/cleanup失敗も非0。失敗1件・複数失敗・全成功・起動失敗を検証。
- tools/e2e/perf.mjs はcatchでFAILを表示しfail screenshotを撮るが、process.exitCodeを設定せずfinallyでquitするため失敗でもNodeが0で終了し得る。手動計測向けでCI未接続のためP3候補（RES-P3-088）。
- tools/trial/vdoc.ps1::Update-App は現行exeをdesktop-asr.exe.oldへMove-Itemした後、新exeを直接exe pathへCopy-Itemする。download/hash照合は先行するが、rename後のcopyがdisk full/permission/IO errorで失敗すると通常exe pathが欠落し、旧版は.oldに残るものの次回起動で自動復旧しない。temporary pathへcopy/hash確認後にreplaceし、rollback/backup restoreを持つべき。確度 probable（IO失敗注入未実施）。**RES-P3-087**。
- Releaseのsherpa-onnx tarballはversion固定URLから取得するが、英語モデルのようなSHA-256検証はない。HTTPSとversion pinはあるがartifact integrityの独立検証が欠ける。公式checksum/署名の有無を確認し利用可能なら固定hashを検証するhardening候補。P2には上げない。
- check-asr-bundle.mjsはlstat後にmanifest readを行うため、共有/同時書換え可能なディレクトリでTOCTOU耐性は限定的。ただしrelease runnerの専用staging treeで攻撃者が同時操作できる経路は今回確認できず、独立不具合にはしない。
- Trial updaterはexe hashをartifact内trial.jsonと照合するがtrial.json自身は同じartifact由来で署名されない。GitHub Actions artifactを信頼する試用版の前提と、配布releaseの署名要件を混同しない。
- Stage scriptsはbundle checkerを通しsymlink/non-regular entriesを最終manifest段階で拒否する。portable packersは必須項目を再検査する。二重検証として有効で、冗長バグとは判定しない。

### 3回目: counterexamples / false positives / test gaps
- RES-P2-034 counterexample: OUTがRepo rootと同じディレクトリ。PowerShell scriptはRepoをResolve-Pathした後、Remove-Item -Recurse -Force $OutでRepo全体を消し、その後のコピー/必須ファイル検査が失敗する。Linux版もOUTにrm -rfを実行する。入力と出力のpath identity/overlap guardがない。
- RES-P2-035 counterexample: 1つのtest functionがthrow。loop catchはres[t]にエラー文字列を格納し残りの試験を続行。最後は結果をconsole.logした後、無条件でprocess.exit(0)。個別test failureの経路がfalse green。初期アプリ未終了ガードのprocess.exit(2)とは別経路。
- RES-P3-087 counterexample: exe download/hash検証が成功し、旧exeのMove-Item成功後にCopy-Itemが失敗。通常exe pathが存在しないままUpdate-Appがthrow。callerはexeがないため例外を再throwしStart-Processに到達しない。.oldは残るが自動restoreなし。通常成功経路のhash照合は有効で、失敗時atomicityだけを指摘。
- RES-P3-088 counterexample: 長時間認識timeout、保存失敗、WebDriver disconnectでcatchに入ってもprocess.exitCodeが設定されず、ログにFAILが残るだけ。shellの終了コードで判定するとfalse greenになる。app-checkとは別ファイル・別修正箇所。
- False-positive exclusions: CIのMarkdown ignoreはdocs workflowがMarkdown変更を拾うため二重実行回避と整合。Release contents:writeはGitHub Release作成に必要。Windows installMode currentUserとWebView2 bootstrapperは明示設定。ASR bundle checkerはsymlink/path traversalを検出。Stage scriptsのOUT削除は通常の出力ディレクトリ再生成には意図された挙動だがsource/workspace path衝突guard欠如を残す。
- Test gaps: Stage scriptsのOUT collision/overlap試験なし。app-checkのexit status contract testなし。perf.mjs failure exit code testなし。trial updaterのcopy/replace failure injectionとrollback testなし。Release sherpa-onnx tarballのSHA/signature検証なし。E2EはCI通常jobに含まれず、README記載の実機/Linux WebDriver試験は未実行。Design compareはPlaywright/Chromium依存で未実行。NSIS install/upgrade/uninstall、WebView2 bootstrapper、署名付き/署名なし配布の実機確認は未実施。
- Lockfiles: pnpm lockfile v9、importersはroot/apps/desktop/packages/contract-ts。npm package specifierとresolved versionは一致しregistry packageにintegrityがある。Cargo.lock v4はregistry package checksumを保持。脆弱性DB照合・license再生成・依存最新性は未実行。DependabotはGitHub Actionsのみ対象でCargo/npm更新は自動監視対象に含まれない（運用改善候補）。
- Stress workflowはrun helperで各filterに1件以上のpassed testがあることを確認し、選択漏れをfalse passにしない。CI cargo test / pnpm test / typecheck / buildはworkflowに存在するが本Batchでは実行していない。
- Tool quality candidates: design compare scriptはbrowser.closeをfinallyで保証せずpage load失敗時にChromium processが残る可能性。固定1500ms待機でMock画面描画を待つためflaky候補。penrender.pyはframe未発見時StopIterationを表示するが開発補助ツールのCLI errorで優先度低。check-docsのdecodeURIComponent malformed escapeやcheck-messages parser edgeは追加unit testがなく別Batchで確認する。

### Batch 71 判定
| 観点 | 判定 | 残作業 |
|---|---|---|
| CI / workflows | action SHA pin、read-only permissions、Rust/Frontend/Windows/Linux gates | workflow実行結果・OS実機 |
| ASR packaging | required manifest・symlink/path guard・artifact hash manifest | stage OUT collision guard、official archive checksum |
| Test harness | app-check false-green、perf failure exit status missing | RES-P2-035 / RES-P3-088 |
| Trial updater | artifact exe hash check | atomic replace/rollback RES-P3-087 |
| Dependency / license | Cargo/pnpm lock pinned、runtime license generator | vulnerability scan、Dependabot Cargo/npm |
| NSIS / portable | bundle manifest re-check、artifact extraction verify in release workflow | install/upgrade/uninstall/WebView2/SmartScreen実機 |
| Design / E2E | WebDriver/Playwright/Perf tools static review | Windows/Linux実行 |

### Phase 0 棚卸し照合（暫定）
- Baseline tree 8e9ba8e...を再取得。追跡ファイル947件、tree truncated=false。領域別はapps/desktop 442、crates 231、packages 118、docs 97、tools 34、.github 6、design 6、locales 2、root等。
- Batch71でCI/build/package/E2E/device-test/design/trial scripts領域を静的レビューした。
- 現時点でレビュー計画本文にパス文字列が明記されていないファイルが610件ある。これは過去Batchのスコープ説明がファイル単位でなく機能領域単位のため、610件すべてが未レビューという意味ではない。一方、パス照合だけでレビュー済みとみなすこともできない。ファイル単位coverage ledgerを作り、過去Batchの実際の取得範囲と照合する必要がある。
- 未照合候補はdocs/ADR/spec/review/acceptance資料、design pen/画像、root dotfiles・license、残るexamples/benches/fixtures、Tauri NSIS/config、locale、generated contract、残存UI tests/CSS。Batch71だけでPhase0完全完了とは判定しない。
- したがって **未検査領域はまだゼロではない。全コードレビュー完了とは報告しない。** 次Batch以降でファイル単位coverage ledgerを段階的に埋め、未レビュー・対象外・既レビュー根拠を区別する。

**結論:** CI workflows、workspace/package manifests、Tauri build/config/capabilities、配布スクリプト、bundle checker、license generator、E2E/device-test/design/trial toolsを3 passで静的Deep Review。新規P0/P1なし。新規P2は **RES-P2-034**（ASR staging output pathがsource/workspace rootと衝突した場合の再帰削除）と **RES-P2-035**（device-test runnerがテスト失敗後もexit 0）。新規P3は **RES-P3-087**（trial updaterのexe置換失敗時に旧版を自動復旧しない）と **RES-P3-088**（perf harnessが失敗時exit codeを非0にしない）。コード修正なし。テスト/CI/E2E/実機/脆弱性scanは未実行。mainへのマージなし。

## Batch 72: Architecture ADR / 永続化・設定・UI状態契約・受入証跡（2027-01-02）

### 対象と境界
- docs/adr/0001-tech-stack.md 〜 0011-meeting-recording.md（11件、全件）。
- docs/acceptance-ledger.md、docs/ui-state-contract.md。
- 関連実装との照合: apps/desktop/src/components/SegmentText.tsx 等（Batch47でレビュー済み）、apps/desktop/package.json（Batch71）、crates/app-core/src/settings_file.rs / settings.rs、crates/contract/src/command.rs / status.rs、Tauri/ASR packaging workflow（Batch71）。現行実装の新規コード編集はしない。
- ADRに記載された実装済み/未実装、形式版、コマンド・イベント名、データ保持方針、受入証拠を現行baselineと照合した。基本仕様全文および残り84 docsファイルは今回の対象外で、未レビュー台帳に残す。

### 1回目: architecture / decisions / contract alignment
- ADR-0001: 採用技術はTauri 2 + React/TypeScript/Vite + Rust workspace + ts-rs。初期対象Windows 11 x64。ASRはC ABIを同一プロセスから利用する設計。本文エディタをCodeMirror 6拡張とする記載を確認。
- ADR-0002: SamplePosition/SampleRangeの半開区間、書記素クラスタ列、文字時刻と話者の文字単位表現、文書順Segmentと時間順Chunk、Arc共有、差分Undo、未確定EditSession、Job generation/EventPumpの契約を確認。I-16は後の仕様変更としてI-2の「時刻が無ければ分割しない」を置換することが本文に明記されており、単なる矛盾として報告しない。
- ADR-0003: VDoc 1.8、manifest・audio・chunks・transcript・alignment・speakers・lineage構成、ZIP安全検査、各JSON/音声上限、atomic save、revision 10世代、音声共有型backup、leftover recovery、audio cache、recording recovery、前後trim境界を確認。version 1.8とparagraphStartsの追加は整合。trimは保存時だけ音声実体を再生成し、保存失敗時は元のままというデータ境界を再確認。
- ADR-0004: waveform peaksはチャンネル別min/max包絡、4段階の集約、約16MiB上限、cache identity/CRC、generationによるstale response破棄を定義。音声・文書を変更しない表示専用データ。
- ADR-0005: app.dbのSQLite/WAL、設定キー、EngineConfig再生成、project override、辞書優先順、hotword、用語候補、import/export、app DB backup、voiceprint backupの分離と暗号化方針を確認。
- ADR-0006: batch Job状態、永続DB、入力identity、staging/publish、起動時冪等回復、1 job concurrency、live recognition throttleを確認。Batch28/44/52/55/56/62/67の実装レビューと主要契約は概ね整合。
- ADR-0007〜0011: post-ASR suggestionの編集保護/非永続化、shared VDoc lockとautosave、5秒間隔edit recovery、ADR-0010のsingle shutdown deadline/復旧順序、MeetingSourceの二系統音声/echo cancellation/clock drift制限を確認。
- ui-state-contract: 表示状態・Progressの正確性・FeatureState・本文テキストのStatusView混入禁止・永続化境界・拒否理由の提示、画面別Command/Eventの対応を確認。後半は契約v0.60/0.61相当の機能記述を含む。

### 2回目: lifecycle / failure / persistence / test evidence
- VDoc saveは元ファイルstamp確認→同一フォルダtemporary→fsync→再読込/検証→置換という順序。backupはmetadataとaudio content hashを照合し、有効世代が作成されてから古いものを刈る。Recoveryの読込候補と削除は分離され、勝手に上書き/削除しない。
- ADR-0008の共有ロックはcreate_newとinstance identityを使い、他PC・所有者確認不能ではread-only、時間だけではstale解除しない設計。自動保存はread-only/新規未保存/保存中の条件を避け、既定無効。
- ADR-0009のrecoveryは最大5秒間隔のProjectSnapshotを別スレッドで保存し、元文書のprojectId/baseRevisionが一致しなければ元ファイルを上書きしない新規プロジェクトとして開く。録音journal recoveryと編集snapshot recoveryは独立して保持。
- ADR-0010はActor shutdownに20秒の単一deadline、CoreHandle側に追加30秒、未完了worker/journal/lockを保持し、録音active markerを停止確定前に外さない。起動時にapp.db→lock→recording→editsの順に候補化し、自動オープン/削除しない。Batch58/63でレビューされたshutdown/event経路との大枠の対応を確認。今回この設計が現baselineで実機証明済みとは扱わない。
- ADR-0011はマイク/PC出力の別チャンネル、最大0.6秒差のbuffering、clock drift補正なし、片方が使えない場合のpartial recording、Separate/diarization、echo removerを定義。合成音源での52場面テストと実会議・実機未確認を明確に分離して記録している。
- acceptance-ledgerはPASSにSHA・artifact hash・証跡を必須とし、CIと実機受入を別管理している。記録されている最新の実機候補は2026-12-29のv27/f690a2f関連で、今回のbaseline 8e9ba8eとは一致しない。従って古いPASSを現baselineへ転用しない。この台帳の規則自体は正しいが、現在のbaselineに対するCI/実機の受入結果は本レビューでは確認できない。
- 主要な障害・復旧ケースはそれぞれ既存テスト/故障注入資料へ紐付いている。ただし、今回cargo test、UI test、実機、電源断、共有ストレージ故障注入は実行していない。

### 3回目: counterexamples / false positives / documentation drift
- **RES-P3-089**: ADR-0005の設定import/export仕様と未実装欄が現行実装に追随していない。ADR §8はASR項目をenglish/normalize/speakers/suggestTermsに限定し、backup settingsを「入れない」と記載し、hotwordsとdictionariesをJSONへ含める例を示す。一方、settings_file.rsの現在のSettingsFile/AsrPart/export_settingsはlivePartials・recognitionMode・primaryLanguageを含め、save.autosaveMinutes・backupMinutes、history.recordChanges、displayも出力する。現在のExportSettingsはdictionariesを空で出し、Commandコメントも辞書CSVは別ファイルと明記する（古いJSON辞書のimportだけを互換目的で残す）。さらにADR §11/§12はrecognition mode・primary languageを未実装と記載するが、現行contractにはSetRecognitionOptionsがあり、app-core settingsは値を保存しEngineConfig.mode/languageへ反映、AsrSettingsPaneにも設定UIがある。英語主言語を選べない制約（現在の主モデルがjaのみ）と、設定機能自体が未実装という表現は区別すべき。再現・根拠: crates/app-core/src/settings_file.rs SettingsFile/AsrPart/export_settings/import_settings、crates/app-core/src/settings.rs RECOGNITION_MODE/PRIMARY_LANGUAGE/EngineConfig/AsrSettingsView、crates/contract/src/command.rs SetRecognitionOptions、AsrSettingsPane.tsx。ユーザー動作への直接不具合ではないが、開発者・将来の移行作業者がエクスポート形式と利用可能な機能を誤認する。ADRの現行JSON例、辞書CSV分離、save/history/display/livePartials/mode/language、未実装欄を現行コードに合わせて更新する。確度 confirmed。優先度P3。
- **RES-P3-090**: ADR-0001とdesign/implementation-baseline.mdは本文エディタにCodeMirror 6を採用と記載するが、現行apps/desktop/package.jsonにCodeMirror依存はなく、本文UIはSegmentText / TranscriptParagraph等の独自Segment単位DOM/編集コンポーネントとして実装されている（Batch47で実装全域確認済み）。docs/product-level-refactor-execution-plan.md §8も「CodeMirror採用計画と現行Segment別DOM/textarea構成に差がある場合、先にADRまたは実装計画を更新」と既に差異を認識している。現行実装は意図された設計変更なのか未完了なのかがADR-0001単独では分からない。ADRとimplementation-baselineの技術選定表を現行のSegment単位editor architectureへ改訂し、CodeMirrorへの移行が予定に残るならfuture planとして明示する。確度 confirmed。優先度P3。
- **RES-P3-091**: ADR-0003内の実装状態が他の採用ADRと矛盾する。§9「未実装」には自動保存（10.2）と共有フォルダロック（16.17）が未実装と残るが、同一baselineのADR-0008はSetAutosaveIntervalと共有VDoc lockの採用・動作を規定し、contract v0.19以降と実装にも該当コマンド/状態が存在する。またADR-0003 §7.3はtrim後のVDoc versionを1.7のままと記載する一方、同ADR §1は現行version 1.8（paragraphStarts追加）と明記する。trim operationは現行minor versionを保つ、という意味なら固定値1.7ではなく「現行versionを維持」と書く必要がある。設計者が未実装と思って重複実装したり、versionを誤って扱う危険がある。§9の未実装一覧をADR-0008等と同期し、trim version表現を修正する。確度 confirmed。優先度P3。
- ui-state-contractのヘッダーは「v0.1 / 初版（レビュー待ち）」のままだが、本文に現在の複数契約版（v0.60/v0.61等）と現行command/eventを含む。document status/version metadataが更新されていない。RESとして独立登録するほどの実害は確認できないため、ドキュメント整備候補として記録。
- False-positive exclusions: ADR-0002 I-2とI-16はI-16が後発でI-2の一部を置き換える旨を明記しており、現行の仕様矛盾とは数えない。ADR-0006のpublishingとcompletedの区別は成果物publish/verification boundaryとして有効。ADR-0011のclock drift補正を行わない点は明示済み制約であり、隠れた挙動として数えない。acceptance-ledgerはPASSのSHAを新しいmainへ読み替えないルールを明記しており、古い証跡自体は誤ったPASSではない。
- Test/evidence gaps: ADRの設計テスト参照（VDoc limits/atomic replace/backup/recovery, app.db/voiceprint backup, audio meeting simulation）と現行source testとの最新一致確認は未完。実機会議・clock drift・スリープ・電源断・USB/BT device change・share disconnection・NSIS update/uninstallの実機受入は未確認。acceptance-ledgerのcurrent verdictと2027-01-02 baselineとの差分再受入が必要。全て未実行。

### Batch 72 判定
| 観点 | 判定 | 残作業 |
|---|---|---|
| Architecture ADRs | 11件を全文静的確認 | 現行実装に追随していないADRを修正する作業はレビュー確定後 |
| VDoc / durability | schema 1.8・save/backup/recovery/trim契約を確認 | 電源断/共有ストレージ故障注入は別工程 |
| ASR / dictionary / DB | Engine lifecycle、import/export、voiceprint privacy boundary | RES-P3-089 |
| Editor architecture | ADR CodeMirror記載と現行Segment editorが不一致 | RES-P3-090 |
| Shared lock / autosave | ADR-0008とimplementation contractを確認 | ADR-0003未実装一覧の同期 RES-P3-091 |
| Meeting recording | 2ch/echo/drift assumptionsとsynthetic testsを確認 | 実会議・OS/device実機受入 |
| Acceptance evidence | PASSはSHA-boundと明確 | 8e9ba8e baselineの新しいCI/実機証跡なし |
| UI state contract | command/event mappingを部分照合 | header version/statusを更新、残り文書未レビュー |

### Phase 0 ファイル台帳（更新）
- Baseline tree 8e9ba8e...: 947 tracked blobs、tree truncated=false。今回、docs/adr/0001〜0011（11件）、docs/acceptance-ledger.md、docs/ui-state-contract.mdの13文書を完全取得し、3 passで確認した。
- docs/ 配下は97ファイル。今回の13文書をファイル単位で確認済みとし、**残り84ファイルはまだ未検査またはレビュー証跡のファイル単位照合が未完**。とくにdocs/basic-specification.md（232KB）、実装計画/ロードマップ、過去レビュー/引継ぎ、ASR性能計画、配布計画、故障注入/受入手順、poc JSONは次Batch以降に分割する。
- design/ は6ファイル。penデータ・画像のバイナリメタデータと利用経路を含む全件レビューは未実施。
- docs以外もcoverage ledgerとbaseline treeの照合が未完。apps/desktop 442件、crates 231件、packages 118件、tools 34件、.github 6件、locales 2件、root等をファイル単位で「3-pass実施 / 過去Batchの範囲証拠あり / 未確認 / 対象外理由」に分ける必要がある。これまでのBatch説明は一部が領域単位で、path単位の全件対応表にはなっていない。
- **未検査領域はまだゼロではない。全コードレビュー完了とは報告しない。** docsの残り84件とdesign6件、さらにapp/crate/package/test/generated contractのcoverage mappingを続ける。

**結論:** ADR-0001〜0011、acceptance-ledger、ui-state-contractを3 passで静的レビューし、保存/復旧/共有ロック/ASR設定/バッチ/会議録音の設計契約を現行実装・過去レビューと照合。新規P0/P1/P2なし。新規P3は **RES-P3-089**（ADR-0005の設定export/import・認識設定の説明が現行形式に追随していない）、**RES-P3-090**（CodeMirror 6採用記載と現行Segment単位editor実装が不一致）、**RES-P3-091**（ADR-0003未実装一覧・trim version表記が同じ文書/ADR-0008の現行決定と矛盾）。コード修正なし。CI/test/実機は未実行。mainへのマージなし。

## Batch 73: 基本仕様書 v3.14 全章・実装クロスチェック（2027-01-02）

### 対象
- docs/basic-specification.md 全1,765行、v3.14（2026-12-05）。
- 全章を3パスに分けて読み、各パスで後続節の優先順位・関連ADR・実装・契約・受入文書と照合した。
  - Pass 1: §§1〜15、16.1〜16.18（line 1〜771）。プロダクト境界、ASR連携、入力・batch、VDoc、audio streaming、Chunk/Segment/Speaker、再認識、timestamp、Undo/Revision、save/backup、UI/shortcut、DB/Voiceprint、recovery。
  - Pass 2: §§16.19〜16.23（line 772〜1240）。ASR API成熟度・event/thread/alignment、multi-channel/language、voiceprint/data placement、export/backup、UI/editor、Segment操作、waveform/timeline。
  - Pass 3: §§16.24〜16.37（line 1241〜1765）。text/time/speaker-span invariants、Unicode、crash recovery、waveform aggregation/interaction、Undo、Segment time/chunk rules、batch identity/progress、security limits、global consistency、ASR static assessment、v3.14 normalization/voiceprint/live-offline/English model。現行コードとspec内の古い記述・追記を反例照合した。

### Pass 1: product/data/lifecycle contract
- §1〜3のオンプレ境界、ASR adapter、16kHz Float32、multi-channel mode、live/batch priority、file-per-job、restart replayを確認。音声入力とASRの分離、録音データ保全を第一にする規則を確認。
- §4〜5のVDoc ZIP、original audio immutability、manifest/schema/checksum、stored audio、partial read、bounded buffering、background workの要件を確認。具体的なVDoc 1.8 schemaはADR-0003/Batch72およびcrates/vdoc::modelと照合。
- §6〜8のChunk/Segmentの独立、document orderとtime order、multi-to-multi relation、speaker identity、3-chunk recognition context、integer Sample Positionとcalendar timeを確認。過去Batch24/27/60のdomain/VDoc/Timeline指摘との関係を確認し、既知P2-024等を重複起票しない。
- §9〜10のsession-only Undo stack、Revision履歴、autosave disabled by default、project backup max 10、音声世代共有、backup verificationを確認。ADR-0008/0009/0010と照合し、旧節に存在する「案」表現は後続確定節が置換する場合は誤検出にしない。
- §11〜15のUI同期、keyboard、local DB/voiceprint placement、corpus quality、technical verification tasksを確認。§15に実機依存のP0-01未完了が明示されており、全体完了と誤認しない。
- §16.1〜16.18の後続決定を追い、Chunk/Segment分割、再認識トランザクション、shared-folder lock、backup capacity failure、recovery、performance, batch cancellation semanticsを確認。古い記述は後続節の明示的な優先規則に従って解釈した。

### Pass 2: ASR / UI / waveform / implementation correspondence
- §16.19のASR callback pointer lifetime、threading、Partial/Final order、alignment validity、speaker/channel identity、language model load, Voiceprint separation, export, backup, RTF and resource prioritiesを確認。Batch44/54/71でレビュー済みのadapter/contract/packagingと照合。
- §16.20〜16.22の3-pane UI、ASR settings scope、Partial/Final editing protection、speaker controls、Segment selection/split/merge、loop playback、keyboard focus rulesを確認。Batch45〜49/65〜69のeditor/UI reviewとの重複は既存findingsへ紐付け。
- §16.23 waveform vertical timeline, aggregation, scroll sync, direct-operation priority, playback-follow updatesを確認。§16.23.4は2026-12-27/31のユーザー追記が先行ルールを部分置換する。後続の再生ヘッド追従規則と直接操作時の追従抑止を混同しない。Batch60のtime-order issue P2-024は再確認したが重複登録しない。
- §16.37.1/16.37.2 normalized raw_text, correction_applied, edit protection, suggestions and one-Undo replacementを、crates/asr-adapter event mapping、crates/app-core/src/text_stage.rs、docs/asr-performance-plan.mdのevent contractと照合。イベント型・実装経路は存在し、基本契約との大枠の整合を確認。
- §16.37.3 voiceprint source-of-truth、encryption, backup and no plain fallbackを、過去Batch53およびADR-0005と照合。Voiceprint store実機/OS credential protectionは今回検証していない。
- §16.37.5 English model bundle requirementをtools/package/asr-files.txt、tools/package/check-asr-bundle.mjs、release workflowの--require-english・SHA checkと照合。Batch71のpackaging reviewで確認済みのため重複起票なし。
- §16.37.4 Live/Offline split: current implementation has distinct EngineFactory::create and create_batch paths. create_batch uses EngineOptions::offline and EngineCache (crates/app-core/src/batch.rs, apps/desktop/src-tauri/src/lib.rs), while live uses the LiveEngine path. Therefore separate recognition paths are implemented. However OfflineEngineState status wiring is incomplete (see RES-P3-092).

### Pass 3: contradictions / false positives / coverage
- §16.35.8の2026-12-26改訂（Enter=改段落、Escで破棄しない、Segment離脱/保存前に確定）は§16.22.1の古いEnter/Esc操作記述に対する後発上書きとして扱う。仕様矛盾ではない。
- §16.23.4の2026-12-31 timeline centering update is later than 2026-12-27 no-follow update. The later update changes timeline follow only; body remains not auto-scrolled. Treat later scoped rule as authoritative, but the remaining generic bullet text can be clearer in a future doc cleanup.
- §16.37.3 explicitly redefines older "Voiceprint in app DB/DB backup" references as library encrypted store/its backup. This is an intentional global reinterpretation, not a current architecture contradiction.
- §16.36.2 says native Job Cancel is not confirmed in the published ASR header and that native immediate stop is not guaranteed. This matches the documented adapter-side stop/Job-generation invalidation model; do not treat app-level cancel UI as native inference cancellation.
- §16.19.4's language profile availability is not a promise of recognition quality. The English model is packaged by release tooling, but English default is disabled and model is loaded on demand. No false claim of always-loaded English model.
- **RES-P3-092**: OfflineEngineState is declared with Released/Loading/Ready/Busy and frontend engineDetails/StatusBar handle the non-Released states, but the current baseline writes only status.engines.live in crates/app-core/src/core.rs::Core::status; status.engines.offline remains the default Released from StatusView::idle. Search of baseline code found no transitions to OfflineEngineState::Loading/Ready/Busy. Meanwhile batch actually creates and caches a separate offline recognizer via EngineFactory::create_batch (app-core/src/actor/engine.rs, batch.rs) and Tauri's create_batch uses EngineOptions::offline. Consequently the Offline engine is functionally used for batch, but UI/StatusView always treats it as released and hides the offline row, so loading/ready/busy state and lifecycle promised by the Live/Offline status contract are not observable. Reproduction: start a batch job; EngineCache creates/reuses the offline recognizer, but StatusView.engines.offline remains Released because no state transition is wired. This is a status/observability gap, not evidence that batch ASR itself is unavailable. Add offline lifecycle transitions (create/load/ready/busy/release/error as appropriate) and tests covering create/reuse/release/failure and StatusView/UI. Evidence: crates/contract/src/status.rs EngineStatus/OfflineEngineState/idle default; crates/app-core/src/core.rs::Core::status updates only engines.live; crates/app-core/src/actor/engine.rs::EngineFactory::create_batch; crates/app-core/src/batch.rs::EngineCache::get/release; apps/desktop/src-tauri/src/lib.rs create_batch; apps/desktop/src/app/engineDetails.ts::offlineRow and StatusBar. Confidence confirmed. Priority P3.
- No new P0/P1/P2. Existing P1-001/P2 findings are not reclassified in this batch.
- P0-01 remains explicitly incomplete per §16.36.3: native cancel/destroy worker shutdown, target OS build/model loading, real audio benchmark, long-run stability, Partial/Final latency, RTF/RSS and GC have not been measured by this review.
- No cargo/pnpm tests, build, CI, ASR model inference, device tests, power-loss, physical media failure or real meeting acceptance were run in this batch.

### Batch 73 result
| 観点 | 判定 | 補足 |
|---|---|---|
| Basic product & data contract | 全章3-pass静的レビュー | §§1〜15 / 16.1〜16.18 |
| ASR and model lifecycle | 実装照合済み | Live/Offlineの認識器は別経路。Offline status wiringのみP3 |
| VDoc / timeline / editing invariants | 全章確認 | 既存P2/P3へ重複登録なし |
| Recovery / backup / security | 全章確認 | 物理故障・電源断は実機未検証 |
| Voiceprint / English bundle | ADR・package workflow照合 | 実機のcredential seal/restoreは未検証 |
| Acceptance / P0-01 | 未完了を維持 | spec自身がnative/real-device検証を未完了と明記 |

### Phase 0 ファイル台帳（更新）
- Baseline tree 8e9ba8e...: 947 tracked blobs, tree truncated=false.
- docs/basic-specification.md（1,765行）を全章3 passで確認済み。docs/内のBatch72までの13件と合わせ、ファイル単位で確認済みのdocsは14件、未確認または過去Batchのパス単位照合未完は83件。
- design/は6件。docs/ui-compare内の画像4件を含む全デザイン資産の視覚・寸法・出典・利用経路レビューは未完。
- apps/desktop 442、crates 231、packages 118、tools 34、.github 6、locales 2、root等は過去Batchの領域レビュー証跡と947-path baselineの1:1 mappingが未完。実装コードの全域が未検査と断定するのではなく、レビュー証跡をファイル単位で照合できていない状態として残す。
- 次Batchは docs/asr-performance-plan.md（40KB）、docs/performance.md、docs/implementation-roadmap.md、docs/implementation-code-plan.md、docs/distribution.md 等の性能・配布・実装計画を、現行コード・CI・受入条件と照合する。その後、remaining docs 83件を種類ごとに分割し、design 6件、root/config/fixtures/generated contract等へ進む。
- **未検査領域はまだゼロではない。全コードレビュー完了とは報告しない。**

**結論:** docs/basic-specification.md v3.14全1,765行を3 passで静的レビューし、製品・データ不変条件、ASR、保存/復旧、UI/波形、性能/セキュリティ、v3.14追加事項を現行実装・契約と照合。新規P0/P1/P2なし。新規P3は **RES-P3-092**（OfflineEngineStateが常にReleasedのままで、batchのoffline engine lifecycleがStatusView/UIへ反映されない）。コード修正なし。CI/test/実機は未実施。mainへのマージなし。



## Batch 74: 性能計画・実装ロードマップ・配布資料の3-passレビュー（2027-01-02）

### 対象と方法
- `docs/asr-performance-plan.md`（420行）、`docs/performance.md`、`docs/implementation-roadmap.md`、`docs/implementation-code-plan.md`、`docs/distribution.md`（168行）を全文取得し、基点 `8e9ba8e` のコード・既存ADR・基本仕様・過去レビュー結果と照合。
- Pass 1: ASR性能目標、RTF/latency/RSS測定条件、CPUスレッド予算、Live/Offlineエンジン、モデル最適化・暖機・音声供給の設計を確認。
- Pass 2: P0〜P9ロードマップ、P5編集仕様、UI/コア責務分担、受入AT-001〜025、実装コード計画の技術スタック・構成・所有権を現行コードと照合。
- Pass 3: Linux/Windowsの測定条件差、目標値と実測の意味、未検証/実機依存の表示、配布モデル・ランタイム・インストーラ・portable data・ネットワーク境界・更新/削除の説明を反証確認。
- `docs/distribution.md` のモデル同梱・英語モデル・SHA256・ORT 1.28.2・Windows NSIS/portable構成はBatch71のworkflow/package確認と再照合。Windows実機未確認の項目は未確認のまま扱った。

### Pass 1: ASR性能計画と計測の妥当性
- L1〜L8、T1/T2の定義と、ライブラリ単体の値・アプリ配線値・Windows目標機の値を区別。§12.1〜12.7の環境、音声、repeat、供給モード、Final本文一致、ORT版、話者分離有無を確認した。
- §12.2〜12.5のスレッド比較はLinux 4 CPUでの相対比較であり、目標機の絶対SLO達成を示すものではない。§12.6のWindows/i5-10310U実測は未実施として保持。
- §12.7のRTF 0.035〜0.040、CPU約0.10秒/音声秒、Final 22件一致、エンジン作成約1.85秒と、`EngineOptions::live/offline` の実装値（nt1/pw3/pool1、offline Partial無効、early_commit 12）を照合。計測条件と実装の大枠は一致。
- `docs/performance.md` の60分試験はLinux 4 vCPU・反復合成音声・ORT 1.23でtrunk embedding無効、2026-12-24以降の計測は同系統のLinux環境で条件が異なる。数値を同一条件の時系列比較として扱わない記載を確認。
- 性能SLOの暫定値と未測定項目（UI scroll 1万発話、長時間録音RSS増加、EventPump滞留等）は判定不可として明記されている。LinuxのPASSをWindows実機PASSへ転用していない。
- 新規の性能P0/P1/P2は確認しなかった。実機計測・長時間連続録音・複数話者実会議音声・低メモリ/同時録音+batchの測定は未実施。

### Pass 2: ロードマップ・コード計画・配布の実装照合
- `implementation-roadmap.md` のP0-01未完了宣言、P0〜P9の順序、AT-001〜025、リリース判定を確認。P0-01の実機ビルド/モデルロード/Destroy時worker終了/実音声benchmarkが未完了である点は基本仕様と既存レビューの扱いに一致。
- `implementation-code-plan.md` のRust/Tauri/React/TypeScript、契約/Mock、所有権、テスト方針を確認。CodeMirror 6採用記述と現行Segment DOM editorの差はBatch72のRES-P3-090と同一であり、重複起票しない。
- `distribution.md` のWindows 10 x64、Windows 11未確認、WebView2、NSIS/portable、ASR bundle、英語モデルSHA/license、署名なし配布、データ保持、更新/アンインストールを確認。Linux実機/クロスビルドの確認とWindows実機確認を区別しており、未確認項目は残課題として記載されている。
- 配布物のサイズ・モデル版・ORT版・NSIS/portableの説明は日付付きの測定/決定として記載されており、現行基点に対して矛盾する証拠は確認できなかった。モデルを別配布にするかは未決として残っている。
- 新規P0/P1/P2は確認しなかった。

### Pass 3: 反証・文書間矛盾・新規指摘
- **RES-P3-093**: `implementation-roadmap.md` §5 P5-01「Enter確定、Esc取消」と `implementation-code-plan.md` の本文編集記述が、現行基本仕様 v3.14 §16.35.8 / §16.22.1後続決定および `ui-state-contract.md` の現行操作契約「EnterはBreakParagraph、Escでは編集中の文字を消さない」と食い違う。現行仕様では段落離脱・保存/構造操作前に自動Commitし、Escで編集内容を破棄しない。古いロードマップを実装・受入の根拠にすると、実装済みの確定動作を誤ってEsc取消へ戻す危険がある。`implementation-roadmap.md` P5-01と `implementation-code-plan.md` の編集操作説明を基本仕様の後発決定へ同期し、古い「Esc取消」を削除または対象を別操作（名前編集等）に限定する。証拠: docs/basic-specification.md §16.35.8/§16.22.1、docs/ui-state-contract.md 本文編集状態表、apps/desktop/src/app/MainEditor.tsx / TranscriptParagraph.tsx。確度 confirmed。優先度P3。
- **RES-P3-094**: `asr-performance-plan.md` §5.1はOffline engineを「一定時間使わず、かつメモリが不足したとき」に破棄すると記載するが、同文書§12.7はキュー空・一時停止・設定変更で解放する方針を採用済みと記載し、現行 `crates/app-core/src/batch.rs::EngineCache` も次Jobがあり正常完了した場合のみ保持し、次Jobがない・stop・失敗・設定変更ではdiscard/clearする。一定時間のidle timeoutやmemory pressure条件はこの経路に存在しない。§5.1の古い保持/破棄条件を残すと、Offline engineの常駐メモリ・再生成タイミング・性能要件を誤認する。§5.1を§12.7と現行EngineCacheの「次のrunnable Jobがある間だけ再利用し、それ以外は解放」に更新し、再利用条件と解放条件を明記する。証拠: docs/asr-performance-plan.md §5.1/§12.7、crates/app-core/src/batch.rs EngineCache::release/run_job/clear_in_background、crates/asr-adapter/src/options.rs EngineOptions::offline。確度 confirmed。優先度P3。
- `asr-performance-plan.md` §3の事前最適化はインストーラ/初回起動で行う案を説明する一方、§12.5は配布時最適化維持、§12.7は起動時最適化を行わないと整理している。現行 `EngineOptions` にencoder指定の仕組みはあるが、このレビュー範囲で製品起動時に最適化処理を実行する経路は確認できない。§3の手順が現行の採用方針ではなく過去案であることを明示する文書整理候補として記録。単独の機能不具合とは判定せず、RES-P3-094に包含しない別の低確度候補として追跡する。
- False-positive exclusions: P0-01はロードマップ・基本仕様・受入台帳が未完了を明記しているため矛盾扱いしない。Linux性能値とWindows目標機のSLOは測定環境が異なるため直接比較しない。distributionのWindows未確認表記は最新の実機PASSがない限り古い記述と断定しない。CodeMirror記載は既存RES-P3-090へ統合。
- Test/evidence gaps: このBatchではcargo/pnpm test、build、CI、モデル推論、Windows実機、長時間録音、実会議音声、電源断/ディスク満杯/共有ストレージ故障注入を実行していない。記録された過去の測定は資料上の証跡として読み、今回再実行したとは扱わない。

### Batch 74 判定
| 観点 | 判定 | 残作業 |
|---|---|---|
| ASR performance plan | 全420行を3-pass静的確認 | §5.1のOffline保持条件を現行実装へ同期（RES-P3-094） |
| Performance measurements/SLO | 測定条件・暫定SLO・未測定を照合 | Windows目標機、UI 1万発話、EventPump/RSS実測 |
| Implementation roadmap | 全文確認 | P5-01 Esc semanticsを更新（RES-P3-093） |
| Implementation code plan | 全文確認 | CodeMirror 6記載は既存RES-P3-090 |
| Distribution | 全168行確認、Batch71のpackage evidenceと再照合 | Windows実機・署名・upgrade/uninstall受入 |
| Priority review | 新規P0/P1/P2なし | P3-093 / P3-094 |

### Phase 0 ファイル台帳（更新）
- Baseline tree `8e9ba8e`...: 947 tracked blobs、tree truncated=false。
- Batch74で `docs/asr-performance-plan.md`、`docs/performance.md`、`docs/implementation-roadmap.md`、`docs/implementation-code-plan.md`、`docs/distribution.md` の5文書をファイル単位で3-pass確認。Batch73までの14文書と合わせ、docs確認済み19/97、**残り78文書**。
- design/は6件。視覚・寸法・出典・利用経路を含む全件レビューは未完。
- apps/desktop 442、crates 231、packages 118、tools 34、.github 6、locales 2、root等の947-path coverage ledger照合は未完。過去Batchの領域レビューをファイル単位で証跡化する作業も残る。
- **未検査領域はまだゼロではない。全コードレビュー完了とは報告しない。** 次Batchは故障注入/受入・残りdocsの種類別レビューと、未照合のソース/設定/fixture/生成物のファイル単位coverage mappingを進める。

**結論:** 性能計画・性能測定記録・実装ロードマップ・実装コード計画・配布計画の5文書を3-passで静的レビューし、数値の測定条件、SLOの未測定項目、P0-01未完了、配布実機依存を区別した。新規P0/P1/P2なし。新規P3は **RES-P3-093**（P5-01のEsc取消が現行のEscでは破棄しない仕様と矛盾）、**RES-P3-094**（Offline engineの保持/破棄条件が§5.1と§12.7・現行EngineCacheで不一致）。コード修正なし。テスト/CI/実機は未実施。mainへのマージなし。

## Batch 75: 故障注入・受入台帳・実機検証手順・デザイン引継ぎの3-passレビュー（2027-01-02）

### 対象と方法
- docs/acceptance-ledger.md（211行）、docs/fault-point-ledger.md、docs/recording-fault-injection.md、docs/product-acceptance-2026-12-19.md、docs/p0-07-windows-acceptance-procedure.md、docs/ed-01-05-device-acceptance-plan.md、docs/ux-update-device-test-items.mdを確認。
- 設計引継ぎ資料としてdesign/README.md、design/component-handoff.md、design/implementation-baseline.mdを確認。Penファイル2件の全レイヤー・全画面の視覚レビューは未実施。
- 関連コードとしてcrates/app-core/src/fault.rs、child_process.rs、recovery.rs、db_backup.rs、crates/app-core/tests/shutdown_lifecycle.rs、crates/audio/src/journal.rsを照合。
- Pass 1: 故障注入の種類・注入点・期待不変条件・回帰試験の対応を確認。
- Pass 2: 受入台帳の状態語、試験SHA、Release artifact、CIと実機の区別、再試験条件、P0/P1の出荷ゲートを照合。
- Pass 3: panic/crash/killの意味、子プロセス試験の実際のOS終了、実機で残る境界、設計の正本と現行UI/仕様との矛盾を反証確認。

### Pass 1: 故障注入と永続化・終了処理
- fault-point-ledger.mdのedit journal、DB backup/restore/prune、claim、recording marker、emergency part、PCM journalの注入点とテスト名をfault.rs / child_process.rs / db_backup.rs / recovery.rs / audio::JournalWriterに照合。
- I/O failureはarm / fail_from、panicはarm_crash、OS killは子プロセスを注入点で停止させてChild::killする3種類に分かれる。DB backupのrestore/create/prune、edit journal、recording marker/emergency mergeでは子プロセスkill試験が実装されている。
- PCM journalはaudio::Storage差替えによるwrite/partial write/sync/truncateの組合せ行列を持つ。録音途中の実音源スレッドを子プロセスkillで止める試験がない理由も資料に明記されており、物理電源断や実媒体故障の保証とは分離されている。
- Shutdown lifecycleはsource panic、stop直後shutdown、二重stop、read待ち中shutdown、subscriber panicを統合試験する。Actor Stopと実OS disk-fullを同時に発生させる統合試験は未実施と明記されている。
- **RES-P2-036**: fault::arm_crashはassert!によるpanicを発生させ、テスト側はcatch_unwindで捕捉している。Rustの通常のunwindではpanic時にスタック巻き戻しが行われ、ローカル値のDrop/destructorが実行される。Cargo.tomlにpanic = "abort"のtest profile指定はない。したがってarm_crashは「後始末を一切走らせないプロセス強制終了」ではなく、Dropが走るpanic経路である。fault-point-ledger.mdのcrash説明とfault.rsのコメントが「後始末は走らない」と断定しており、panicテストをOS crash/kill相当と誤認する可能性がある。child_process::Child::killによる別プロセス試験は存在するが、arm_crashを使う全注入点がkill試験で覆われているわけではない。panicを「unwindする例外経路」と定義し直し、OS kill相当の保証は子プロセスkill試験に限定する。必要ならDrop実行の確認テストと、kill試験の点別coverage表を追加する。証拠: crates/app-core/src/fault.rs::hit/arm_crash、Cargo.toml profile設定、crates/app-core/src/recovery.rsのcatch_unwind、crates/app-core/src/db_backup.rsのcatch_unwind、crates/app-core/src/child_process.rs::Child::kill。確度 confirmed。優先度P2。
- 新規P0/P1は確認しなかった。P2-036は永続化障害試験の意味づけ・保証範囲に関するテスト信頼性の問題で、実装の本番経路が直接panicするという指摘ではない。

### Pass 2: 受入台帳と実機試験の証跡
- acceptance-ledger.mdの状態語、PASSに必要な試験SHA/artifact SHA-256、FAIL是正後の再試験ルール、CIと実機の分離、P0/P1の出荷不可条件を確認。
- PASS行はv7〜v27等の個別試験ビルド/Release runに結び付けられており、古いSHAのPASSを現行mainへ読み替えない規則がある。2026-12-29時点の出荷判定と2026-12-22 CI baselineが日付付き履歴として記録されている。今回の基点8e9ba8eのCI/実機PASSを意味しないため、古い結果を新しいSHAのPASSへ転用しない。
- NOT RUN/BLOCKED/既知の制約として残る項目（USB/物理disk-full、Windows 11、WebView2なし、SmartScreen、USB抜差し/スリープ、IME、複数画面/DPI、共有先切断、実機の電源断等）は台帳で区別されている。P0-07手順も試験SHA・artifact SHA-256・OS build・storage type・証跡を要求し、未実施をPASSにしない。
- ED-01〜05は実IME、composition中Final、Undo/Redo、stale revision、Chunk境界を対象とし、UI/Core双方のsnapshot比較と反復条件を定義している。自動CIを実IME/実画面の代用としない点は妥当。
- product-acceptance-2026-12-19.mdは2026-12-19時点の歴史的判定文書であり、後続の正本acceptance-ledger.mdが単一台帳と宣言している。歴史資料の「コードと自動試験の面では合格水準」を現時点の出荷PASSとして扱わない。
- 受入計画はAT-001〜025を合格条件として列挙する一方、個々の実機証跡はacceptance-ledger側に分けられている。資料上の役割分担は明示されており、IDの違いだけで重複・欠落とは判定しない。
- 新規P0/P1/P2はなし（P2-036を除く）。今回、Release成果物の実機試験や物理障害注入は実行していない。

### Pass 3: デザイン資料・矛盾・反証
- design/README.mdとdesign/component-handoff.mdは、Penファイルの状態見本と現行基本仕様/UI契約の役割を分けている。過去のペイン配置・CodeMirror記載等は旧設計/過去記録として注記されている部分がある。CodeMirror 6採用記述は既存RES-P3-090に統合し、重複起票しない。
- design/implementation-baseline.mdの旧リポジトリ構成・CodeMirror 6記載は現在の実装と合わないが、デザイン作業時点の参照メモとして明示されている。RES-P3-090の既存対象であり、新規指摘にしない。
- design/README.mdのSTEP 3/9等にあるEnter/Escの古い見本は、現行基本仕様v3.14の後発決定と食い違う。ロードマップ側はBatch74 RES-P3-093で記録済み。デザイン見本の実際の操作意味・状態名をPen内部まで確認していないため、別指摘を追加せず視覚/レイヤー単位の未検査として残す。
- recording-fault-injection.mdは自動注入と実機検証を区別し、電源断・揮発キャッシュ耐久性を保証しないと明記している。P0-07手順の実機ケースと整合する。
- 反証: arm_crashの影響を過大評価しない。OS killの別試験はDB backup、edit journal、recording marker/emergency mergeに存在する。問題はpanic試験をkill同等と誤解する説明、およびkill coverageの明示不足であり、全ての永続化試験が無効という意味ではない。
- 反証: acceptance-ledger.mdの古い試験日/対象SHAは証跡の欠落ではなく、個別SHAに紐付く歴史的PASSである。基点SHAへの転用禁止規則が明記されているため、stale PASSを現行PASSとする誤りはない。

### Batch 75 判定
| 観点 | 判定 | 残作業 |
|---|---|---|
| Fault injection map | 注入点・方式・不変条件・試験を照合 | panic/unwindとOS killの説明を正確化、kill coverageの点別明示（P2-036） |
| PCM / recording durability | Storage failure matrix・shutdown lifecycle・実機境界を照合 | 実音源途中kill、物理disk-full/USB切断/電源断は実機未実施 |
| DB backup / edit journal / marker | child process kill経路と再起動回復を確認 | 実OS/FSごとの実機試験 |
| Acceptance ledger | PASSのSHA/artifact紐付け・BLOCKED/NOT RUN・release gateを確認 | 現行候補SHAのReleaseで残る実機ケースを再試験 |
| IME/edit acceptance | ED-01〜05の手順と状態比較を確認 | Microsoft IME/Google IME実機反復は未実施 |
| Design handoff | README/component-handoff/implementation-baselineを静的確認 | .pen 2資産の全画面・全レイヤー検査は未完了 |

### Phase 0 ファイル台帳（更新）
- Baseline tree 8e9ba8e...: 947 tracked blobs、tree truncated=false。docs/97件、design/6件。
- Batch75でファイル単位3-pass確認した文書: docs/acceptance-ledger.md、docs/fault-point-ledger.md、docs/recording-fault-injection.md、docs/product-acceptance-2026-12-19.md、docs/p0-07-windows-acceptance-procedure.md、docs/ed-01-05-device-acceptance-plan.md、docs/ux-update-device-test-items.mdの7件。design/README.md、design/component-handoff.md、design/implementation-baseline.mdの3件も3-pass静的確認。
- docs確認済み26/97、**残り71文書**。designは文書3/6確認、.pen 2件とassets/.gitkeepは全内容レビュー未完了。
- apps/desktop 442、crates 231、packages 118、tools 34、.github 6、locales 2、root等の947-path coverage ledger照合は未完。過去Batchの機能別レビューを全パスに1:1対応させる作業も残る。
- **未検査領域はまだゼロではない。全コードレビュー完了とは報告しない。** 次Batchでは残りdocsのレビューを継続し、.penの構造/画面一覧/状態見本/トークンの確認を分割実施。並行して全ソース・テスト・設定・fixtureのcoverage mappingを進める。

**結論:** 故障注入・受入台帳・Windows実機手順・IME受入計画・デザイン引継ぎを3-passで静的レビュー。新規P0/P1なし。新規P2は **RES-P2-036**（arm_crashはcatch_unwind可能なpanic/unwindでDropが実行されるため、OS kill相当と説明するのは誤り。panic試験と実プロセスkill試験の保証範囲を明確化すべき）。コード修正なし。自動テスト/CI/実機は今回実行していない。mainへのマージなし。


## Batch 76: ADR-0001〜0004 技術選定・ドメインモデル・VDoc・波形設計の3-passレビュー（2027-01-02）

### 対象と方法
- baseline `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232` の `docs/adr/0001-tech-stack.md`（45行）、`0002-domain-model.md`（94行）、`0003-vdoc-format.md`（138行）、`0004-waveform-peaks.md`（34行）を全文確認。
- 現行実装との照合対象: `crates/events/src/pump.rs`、`crates/domain/src/transcript/document.rs`、VDocの仕様・保存/検査記述、波形の契約と関連する実装領域。ソース全域の3-pass完了を意味しない。
- Pass 1: 採用技術・型/不変条件・データ形式・容量上限・保存/復旧/キャッシュの設計整合性。
- Pass 2: ADR記載の実装状況、現行ソースの挙動、既存のレビュー指摘・後続決定との照合。
- Pass 3: 失敗経路・境界値・スレッド/永続化/互換性・古い決定の現行仕様への影響を反証確認。

### Pass 1: 技術選定・ドメイン不変条件
- ADR-0001のTauri 2 / React+TypeScript / Rust workspace / C ABI / ts-rs / OS対象決定を読み、ADR-0002/0003/0004の依存と整合することを確認。本文エディターのCodeMirror 6記載は現行Segment DOM editorと不一致で、既存RES-P3-090の対象。重複起票しない。
- ADR-0002のSamplePosition/SampleRange、書記素列、話者span導出、Segment不変条件、Chunk開始順/非重複、Segment文書順、ID系譜、差分Undo/Redo、EditSessionの各不変条件を確認。現行 `TranscriptDocument::new` もChunkを開始位置順へ整列し、Chunk重複を拒否し、Segment文書順を保持する。時刻順と文書順を混同しない前提は既存RES-P2-024とも整合。
- ADR-0003のVDoc 1.8、ZIP/Manifest/CRC/SHA検査、上限、atomic save、Revision、backup、pending save、audio cache、recording recovery、trim、動画音声抽出、互換性を確認。V-9の10世代と旧7世代の扱い、V-10のsize/mtimeは作成抑止だけで整合性判定には使わない点など、仕様上の区別を保持している。
- ADR-0004のピーク量子化、包絡を細らせないfloor/ceil、粗い段の集約、キャッシュ識別情報/CRC/上限、録音中波形を未提供とする制約を確認。未実装項目は後続として明記されており、現行機能として誤認しない。
- このPassで新規P0/P1/P2は確認しなかった。

### Pass 2: 現行コード・後続決定との照合
- `crates/events/src/pump.rs` は `EventPumpLimits::default` で未完了イベント4096件・概算payload 32MiBの上限を設け、満杯時は空きが出るまで投入側をCondvarで待たせる。停止時はshutdown_waitの範囲で待ち、その後はFinal等を捨てずに超過受理する。配送スレッド自身からの再投入は待たせない。
- **RES-P3-095**: ADR-0002 §1.6はEventPumpについて「任意スレッドからEventPosterで待たずに投入でき」と一般化しているが、現行 `EventPoster::post` は通常時にキュー上限へ達すると空きが出るまでブロックする。実装のdoc commentおよびEventPumpLimitsはこの背圧を明記している。非ブロッキング保証と誤認すると、ASR callbackや終了処理からpostする呼出側がスレッド停止/遅延を見積もれない。ADRの表現を「通常は待たずに戻るが、上限到達時は背圧で待つ。配送スレッドからの再投入は例外」と更新する。証拠: docs/adr/0002-domain-model.md §1.6、crates/events/src/pump.rs の冒頭コメント、EventPumpLimits::default/is_full、EventPoster::post。確度 confirmed。優先度P3。
- ADR-0002のEventPump shutdown drain / handler panic recoveryの説明は概ね現行実装と整合。ただしhandler内からdrainする場合の自己待ちデッドロックは既存RES-P3-073として記録済みであり、重複起票しない。
- ADR-0002のSegment文書順とChunk時間順の分離は現行 `TranscriptDocument` と整合。Timeline側のtime-order binary search問題は既存RES-P2-024であり、新規扱いしない。
- ADR-0003はVDoc 1.8・paragraphStarts追加・互換性・保存履歴/backup設計を明示。ADR内の古い未実装項目・仕様記載と現行機能の差は既存レビュー（特にRES-P3-091および関連ADR指摘）と照合し、同一論点を重複起票しない。V-4aの動画音声抽出・パケット検証は仕様上の要求として扱い、今回のレビューで実機動画コーパスを使った検証を実行したとはみなさない。
- ADR-0004のキャッシュ識別方式・上限・波形表示制約に、今回の範囲で新規の実装矛盾は確認しなかった。録音中波形等はADR自身が未実装としている。
- このPassで新規P0/P1/P2は確認しなかった。

### Pass 3: 反証・失敗経路・既存指摘の重複排除
- EventPumpの「イベントを捨てない」と「投入側が常に非ブロッキング」は別の性質である。上限未到達時は速やかに投入できるが、通常時の上限到達では待機する。shutdown時は待機時間上限後に超過受理するため、メモリ上限は停止中に絶対保証されるものではない。ADRの短い説明がこの例外を落としていることをRES-P3-095に限定した。
- EventPumpの再入投入、handler panic、drain、shutdownの既知の保証を分けて確認。handler panicを捕捉して後続配送を続けることは現行実装と一致する。handlerから自分の配送完了を待つ問題はRES-P3-073へ統合。
- VDocの保存・復元は一時ファイル、fsync、読み戻し検証、rename、履歴/backupの独立性を記載している。物理電源断、実共有FSの挙動、実際の動画コンテナ多様性、128GiB級データ等は今回実行していないため、仕様記載を実証済みと扱わない。
- Domainの差分UndoはArc identityと文書順アンカーを使う設計であり、全体snapshot Undoで後着Finalを消さない意図を確認。実際の並行更新競合の全経路はこのADRレビューだけで網羅したとは扱わない。
- false-positive除外: CodeMirror 6記載はRES-P3-090、ADR-0003の古い未実装/実装済み説明の整合はRES-P3-091等、EventPump handler内drainはRES-P3-073、Timelineの順序前提はRES-P2-024へ統合。既存指摘の再採番はしない。
- 新規P0/P1/P2はなし。新規P3はRES-P3-095のみ。

### Batch 76 判定
| 観点 | 判定 | 残作業 |
|---|---|---|
| ADR-0001 技術スタック | 全45行を3-pass静的確認 | CodeMirror 6記載はRES-P3-090 |
| ADR-0002 Domain model | 全94行と関連実装を3-pass静的確認 | EventPump背圧の説明を実装に同期（RES-P3-095） |
| ADR-0003 VDoc | 全138行を3-pass静的確認 | 実FS/電源断/動画コーパスは実機検証 |
| ADR-0004 Waveform | 全34行を3-pass静的確認 | 録音中波形等は後続/実機受入 |
| Priority review | 新規P0/P1/P2なし | RES-P3-095 |

### Phase 0 ファイル台帳（更新）
- Baseline tree `8e9ba8e...`: 947 tracked blobs、tree truncated=false。docs/97件。
- Batch76でADR-0001〜0004の4文書をファイル単位で3-pass確認。Batch75までの26件と合わせ、**docs確認済み30/97、残り67文書**。
- design/6件のうち本文3件を確認済み。Pen 2資産の全画面/全レイヤー検査とassets/.gitkeepの台帳上の扱いは未完了。
- 947-path全体のファイル単位coverage mappingは未完。apps/desktop、crates、packages、tools、.github、locales、rootのソース/テスト/設定/fixture/生成物について、過去の機能別レビューと各パスを1:1対応させる必要がある。
- **未検査領域はまだゼロではない。全コードレビュー完了とは報告しない。** 次Batchも残り文書を種別ごとに3-passレビューし、同時にコード・テスト・設定ファイルのパス単位台帳を進める。

**結論:** ADR-0001〜0004の4文書を3-pass静的レビュー。新規P0/P1/P2なし。新規P3は **RES-P3-095**（ADR-0002 §1.6のEventPump非ブロッキング表現が、現行EventPumpの上限到達時backpressureと不一致）。コード修正なし。自動テスト/CI/実機は今回実行していない。mainへのマージなし。


## Batch 77: ADR-0005〜0008 設定/辞書・Batch・Text Stage・共有ロックの3-passレビュー（2027-01-02）

### 対象と方法
- baseline `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232` の `docs/adr/0005-asr-settings-dictionary.md`（122行）、`0006-batch-processing.md`（74行）、`0007-text-stage-suggestions.md`（38行）、`0008-shared-vdoc-lock.md`（32行）を全文確認。
- 関連実装: `crates/app-core/src/settings.rs`、`settings_file.rs`、`text_stage.rs`、`batch.rs`、`lock.rs`、`crates/store/src/lib.rs`。本BatchはADRと該当実装の対応範囲をレビューし、これらの全ファイルを全行3-passしたという意味ではない。
- Pass 1: 設定値・辞書制約・インポート/バックアップ・Job状態/公開・Text Stage・ロック/自動保存の設計不変条件。
- Pass 2: ADRの仕様とbaseline実装・契約・既存レビュー指摘との照合。
- Pass 3: 失敗/競合/再起動/古いイベント/共有FS境界の反証、既存指摘との重複排除。

### Pass 1: 設計・データ・状態遷移
- ADR-0005のアプリ管理DB、設定既定値、Engine rebuild、辞書優先順位、project overrides、known speakers、Term suggestions、設定import/export、app DB/voiceprint backupsを確認。辞書の上限（100辞書・20,000語）、hotwords 200、設定ファイル16MiB、声紋を平文で退避しない境界を確認。
- ADR-0006のJob状態（queued/running/publishing/completed/failed/interrupted/cancelled/needsInput）、永続化、入力同一性、成果物検証、publish、起動回復、単一Job実行、Governor、終了処理を確認。
- ADR-0007のNORMALIZED/CORRECTION/homophone候補の区別、機械本文との一致条件、編集済み本文への提案、位置再解決、Undo単位、保存しない提案の設計を確認。
- ADR-0008のcreate_new lock、所有者確認、stale lock回収、read-only拒否範囲、autosave条件と間隔を確認。時間経過だけでロックを奪わない設計を確認。
- このPassで新規P0/P1/P2は確認しなかった。

### Pass 2: 実装との照合
- ADR-0005の設定・辞書仕様は現行 `settings.rs` / `store` に主要な制約と値が実装されている。一方、ADR本文の設定import/export項目・認識モード/主言語の未実装説明は現行 `settings_file.rs` / `settings.rs` の実装とずれがあり、既存RES-P3-089の対象。再起票しない。
- ADR-0005の `settings_file::read_versioned` はmetadataで16MiB上限を確認した後に `std::fs::read` する。metadataとreadの間でファイルが差し替わるTOCTOUは既存RES-P3-075として記録済み。ADR本文が上限を要求する点と実装の検証手順を照合し、同じ問題を再起票しない。
- ADR-0006の実行コードはJob専用Core/engine、認識、保存、検証後publishの順で実装されている。CancelBatch bulk pathとactive workerのpublishing競合は既存RES-P2-029、stage-asr output path collisionは既存RES-P2-034として追跡済み。今回、同じコード経路から別の独立したP0/P1/P2を追加しない。
- ADR-0007の `text_stage.rs` は同一確定のキーにstream/channel/t0/t1を用い、NORMALIZEDの再送時に前の正文・同音語提案を置き換える。採用補正は自動置換可能な未編集Segmentへ適用し、そうでない場合は提案にする。ADRの基本分岐と一致する。
- ADR-0008の `lock.rs` はOwnerにinstanceとprocess_startを持ち、stale takeoverをOS guardで直列化し、claimのpending/staged/publishedを経てatomic hard_linkする。ADR本文の初期設計より堅牢化された実装であり、旧説明のJSON owner recordを保ちつつ競合回収の追加策が入っている。自動保存設定・readOnly制約はADR-0008の主旨と矛盾する新規実装差を確認しなかった。
- このPassで新規P0/P1/P2は確認しなかった。

### Pass 3: 反証・競合・再起動境界
- 設定DBのopen失敗・新しいschema・壊れたDBで空DBへ黙って上書きしないこと、設定値のメモリ保持と保存失敗通知、importの全検証後トランザクション、app DB backupのsealed-only境界を確認。実鍵/異OSの全組合せを今回実行したとは扱わない。
- Batchのpublishing段階は公開先とSHAを先に記録し、起動時に公開先/一時成果物を照合する設計。完了済みJobの毎回の起動で全SHAを再計算しないという仕様上のtrade-offも明記されている。既存P2-029のbulk cancel raceは状態遷移とworker publishの競合として維持。
- Text Stageの提案は本文変更後に対象文字列を一意に再解決できない場合に出さず、同一箇所候補をgroup単位で適用/取り下げる。再認識中Segmentは対象外とし、再認識後のText StageはADRが後続として明記。既存の仕様範囲を超えた保証は推定しない。
- Shared lockは未知/読めない所有者を死んだと決めつけずread-onlyに倒す。stale claimはOS guardと所有者同一性の再確認で回収する。共有FSごとのhard_link/locking semanticsは実機・実共有FSで検証が必要であり、今回の静的確認を実機保証へ読み替えない。
- false-positive除外: ADR-0005 settings import/exportとrecognition settingsの古い記載はRES-P3-089、read_versioned metadata/read TOCTOUはRES-P3-075、Batch bulk cancel raceはRES-P2-029、staging path collisionはRES-P2-034へ統合。重複起票なし。
- 新規P0/P1/P2/P3は確認しなかった。

### Batch 77 判定
| 観点 | 判定 | 残作業 |
|---|---|---|
| ADR-0005 Settings/Dictionary | 全122行を3-pass静的確認 | ADR記載と現行設定import/export差はRES-P3-089 |
| ADR-0006 Batch | 全74行を3-pass静的確認 | bulk cancel race RES-P2-029、stage path collision RES-P2-034 |
| ADR-0007 Text Stage | 全38行と関連実装を3-pass静的確認 | 再認識後Text StageはADR記載どおり後続 |
| ADR-0008 Shared lock/autosave | 全32行とlock実装を3-pass静的確認 | 実共有FSでのロック/rename/hard-link検証 |
| Priority review | 新規P0/P1/P2/P3なし | 既存指摘を継続 |

### Phase 0 ファイル台帳（更新）
- Baseline tree `8e9ba8e...`: 947 tracked blobs、tree truncated=false。docs/97件。
- Batch77でADR-0005〜0008の4文書をファイル単位で3-pass確認。Batch76までの30件と合わせ、**docs確認済み34/97、残り63文書**。
- design/6件のうち本文3件を確認済み。Pen 2資産の全画面/全レイヤー検査とassets/.gitkeepの台帳上の扱いは未完了。
- 947-path全体のファイル単位coverage mappingは未完。apps/desktop、crates、packages、tools、.github、locales、rootのソース/テスト/設定/fixture/生成物について、過去の機能別レビューと各パスを1:1対応させる必要がある。
- **未検査領域はまだゼロではない。全コードレビュー完了とは報告しない。** 次BatchではADR-0009以降を継続し、ソース/テスト/設定のパス単位coverage mappingも進める。

**結論:** ADR-0005〜0008の4文書を3-pass静的レビュー。新規P0/P1/P2/P3なし。既存指摘RES-P3-089/075、RES-P2-029/034との整合を確認し、重複起票を避けた。コード修正なし。自動テスト/CI/実機は今回実行していない。mainへのマージなし。


## Batch 78: ADR-0009〜0011 編集復旧・耐久境界・Web会議録音の3-passレビュー（2027-01-02）

### 対象と方法
- baseline `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232` の `docs/adr/0009-edit-recovery-journal.md`（37行）、`0010-durability-boundaries.md`（46行）、`0011-meeting-recording.md`（49行）を全文確認。
- 既存の録音ジャーナル/復旧、shutdown lifecycle、MeetingSource、PulseAudio monitor、EchoRemover、Core shutdown、app DB/lockのレビュー結果と照合。過去Batchで記録済みの関連P2/P3は重複起票しない。
- Pass 1: journal snapshot、終了deadline、起動復旧順、recording marker、二系統録音/時刻同期/話者割当/echo removalの不変条件。
- Pass 2: ADR間の依存・実装との対応・受入台帳の未検証条件を照合。
- Pass 3: 強制終了・遅延worker・デバイス消失・時計ずれ・echo変動・データ保全境界を反証確認。

### Pass 1: 編集復旧と耐久境界
- ADR-0009はops再生ではなく最大5秒ごとのProjectSnapshotを保存し、.vdocを先に原子的に置換してからJSON metadataを置換する。metadataが古い/無いときは問題あり・削除のみとし、自動削除しない。復旧は元project ID/baseRevision一致時に元文書へ適用し、不一致時は新しい未保存プロジェクトにする。
- ADR-0010は.vdoc、編集journal、録音journal、active marker、app.db、exportの正本と確定点を一覧化。shutdownの20秒単一deadline、CoreHandle側の追加30秒、録音停止遅延時にactive markerを残す条件、復旧前のjournal length再照合を確認。
- ADR-0011はマイク/PC loopbackの2ch 16kHz録音、別時計の差0.6秒閾値、片系障害時の無音継続と再接続、固定マイク話者/PC側diarization、EchoRemoverの学習・遅延推定・認識へのみ適用する境界を確認。
- このPassで新規P0/P1/P2は確認しなかった。

### Pass 2: 実装・ADR間の整合
- ADR-0009のsnapshot方式はADR-0003のProjectSnapshot保存/検証経路と整合。録音中はrecording journalとediting journalを起動時にまとめるためのmetadataを持つ設計で、録音データ自体を編集journalへ複製しない。
- ADR-0010の終了処理はADR-0003/0008/0009およびBatchの停止を横断する契約。個別workerのdetach/late completion、期限超過時に状態を上書きしないこと、active markerを残すことが重要な安全境界である。shutdownの全ケースを今回再実行したとは扱わない。
- ADR-0011のWeb会議は2chの入力を保持し、ASRへ渡す音だけにEchoRemoverを適用し、保存音声は加工しないという設計。過去のaudio source/echo reviewで確認済みのsource adapters、clock drift、pulse monitor、resampler、echo arithmetic関連指摘と照合した。既存P3-037〜041等の関連指摘は重複起票しない。
- ADR-0011の合成音声52場面/実音声5本の結果は文書に記録された過去の測定として扱う。実際のWeb会議・Windows/macOS/Linux各実機での動作は未確認と明記されているため、今回のレビューで実機PASSに読み替えない。
- このPassで新規P0/P1/P2は確認しなかった。

### Pass 3: 失敗経路・反証
- 編集journalの.vdocとJSON metadataは別々の原子的置換であり、両者を単一トランザクションと誤認しない。metadataが不一致なら自動適用しない設計であり、最後のsnapshotが必ず復旧できるという保証までは置かない。
- Shutdownは全体deadlineを超えたworkerを待ち続けない設計。編集journal writerが未完了ならpath/stateとlockを残し、録音停止workerが起動できない場合もactive markerを残す。期限超過でデータが完全に確定したと推測しない。
- ADR-0011の2デバイス時計は長期のdrift補正をしない仕様で、0.6秒閾値で片側を埋める設計上のトレードオフ。3時間超の同期ずれ、device hotplug、Bluetooth遅延、PulseAudio/PipeWire monitor挙動、echo pathの途中変化は実機検証が必要。
- ADR-0011は会議アプリ単位loopbackを採用せず出力全体を録るため、通知音/動画等も含むという副作用を明示。録音音声とASR inputを混同しない。
- false-positive除外: EventPump/AudioExport/shutdown lifecycle/recording sourceの既存P2/P3群を新規指摘に転用しない。文書が実機未確認と記載すること自体を欠陥扱いしない。
- 新規P0/P1/P2/P3は確認しなかった。

### Batch 78 判定
| 観点 | 判定 | 残作業 |
|---|---|---|
| ADR-0009 Edit recovery | 全37行を3-pass静的確認 | journal writer遅延/異常終了は既存shutdown・recovery課題と実機試験 |
| ADR-0010 Durability | 全46行を3-pass静的確認 | 物理電源断・FS障害・deadline超過の実機検証 |
| ADR-0011 Meeting recording | 全49行を3-pass静的確認 | 実会議/実デバイス/長時間clock drift/echo変動 |
| Priority review | 新規P0/P1/P2/P3なし | 既存audio/shutdown/recovery指摘を継続 |

### Phase 0 ファイル台帳（更新）
- Baseline tree `8e9ba8e...`: 947 tracked blobs、tree truncated=false。docs/97件。
- Batch78でADR-0009〜0011の3文書をファイル単位で3-pass確認。Batch77までの34件と合わせ、**docs確認済み37/97、残り60文書**。
- design/6件のうち本文3件を確認済み。Pen 2資産の全画面/全レイヤー検査とassets/.gitkeepの台帳上の扱いは未完了。
- 947-path全体のファイル単位coverage mappingは未完。apps/desktop、crates、packages、tools、.github、locales、rootのソース/テスト/設定/fixture/生成物について、過去の機能別レビューと各パスを1:1対応させる必要がある。
- **未検査領域はまだゼロではない。全コードレビュー完了とは報告しない。** 次Batchは残りのアーキテクチャ/実装計画文書を継続し、コード・テスト・設定のpath coverage mappingを進める。

**結論:** ADR-0009〜0011の3文書を3-pass静的レビュー。新規P0/P1/P2/P3なし。実機会議/実デバイス/電源断は今回実施していない。コード修正なし。mainへのマージなし。


## Batch 79: APR-02設計・耐久ジャーナル・再起動復旧実装計画の3-passレビュー（2027-01-02）

### 対象
baseline `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232` の以下11文書を全文確認:
- `docs/app-structure-review-2026-12-08.md`（81行）
- `docs/apr-02-b-core-idempotent-application-design.md`（112行）
- `docs/apr-02-b-journal-instance-identity-design.md`（102行）
- `docs/apr-02-j-restart-recovery-binding.md`（91行）
- `docs/apr-02-j2-1-recognition-start-persistence-barrier.md`（65行）
- `docs/apr-02-j2-1-runtime-barrier-implementation.md`（56行）
- `docs/apr-02-j2-1-session-identity-prerequisite.md`（49行）
- `docs/apr-02-j2-1-to-j2-6-runtime-implementation-contract.md`（91行）
- `docs/apr-02-j3-j4-actor-orchestration-plan.md`（150行）
- `docs/apr-02-j3-j4-restart-recovery-implementation-plan.md`（134行）
- `docs/apr-02-lossless-event-queue-implementation-plan.md`（160行）
- 実装照合: `crates/app-core/src/actor.rs`、`crates/app-core/src/actor/recognition.rs`、`crates/app-core/src/project.rs`、`crates/app-core/src/actor/asr_recovery.rs`、`crates/asr-adapter/src/journal.rs`、関連Actor/再起動復旧テスト。コードの該当経路を照合したが、Batch79でこれらソース全行の3-passレビューを完了したとは扱わない。

### 3-pass実施記録

#### Pass 1: 要求・状態機械・データ不変条件
- APR-02-Bのjournal instance identityとsession identityを分離し、journal sequenceと組み合わせたEventIdentity、owner sidecar、cursor preamble、legacy v1のfail-closed条件を確認。path/job/generationだけからsession identityを捏造しない要件を確認。
- Core idempotent application設計の文書Snapshotとapplied cursorの同一耐久境界、順序逆転によるduplicate/loss、Coreメモリ適用と永続commitの区別を確認。
- APR-02-J/J2のrestart ownership binding、content epoch、lifecycle、terminal sequence、認識開始barrier、semantic event gate、terminal save、cancel/drain、異常終了時の保持要件を確認。
- J3/J4/J5のread-only inspection、lock-owning plan、Active→Interrupted境界保存、逐次replay、final snapshot reopen verification、source journal/owner sidecar保持を確認。
- APR-02-C/D/Eのbounded RAM、durable spill、単一sequence order、disk-full degraded state、shutdown accepted/applied barrier、fault-injectionとstress条件を確認。
- app-structure reviewは2026-12-08時点の実機報告/配布物/UI比較記録であり、当時の「直した結果」と「未確認事項」を現在の実装保証と混同しない前提を確認。

#### Pass 2: 現行ソース・文書間の整合
- `actor/recognition.rs` ではdurable recognition startがproject path/read-only/base revisionを事前検査し、journal/session IDからActive bindingを作り、SavePurpose::RecognitionStartで保存し、完了時にtoken・project/job/generation/engine/journal/session/binding等を再検証してからfeederを開始する経路を確認。J2-1 runtime実装文書の主要な順序と整合。
- 同ファイルのterminal pathはactive binding照合、callback queue drain、terminal record追記、binding lifecycle/terminal sequence更新、RecognitionTerminal保存の順序を持つ。J2-3/J2-4契約と既存レビューのshutdown/cancel課題を照合し、今回見た文書だけで全競合を実証したとは扱わない。
- `project.rs` はJournalRecoveryPlanがOwnedJournalReaderを保持する設計を持ち、restart recovery planとCore recovery applyの基盤を提供する。J3/J4文書のlock-owning plan、exact binding/epoch/cursor照合の記述と整合。
- J5 orchestration文書にはRefreshAsrRecoveryCandidates/RecoverAsrJournal、Active→Interrupted境界、128 record/turn、final save verification、source保持、Actor統合テストが記録されている。旧APR-02-B/J/J2文書の「まだActor接続されていない」「replay未実装」記述は各文書の時点/スコープに限定して読む必要がある。J2のterminal lifecycle、J5のuser-triggered recovery、APR-02-C/D/Eのbounded queueは別スコープであり、同じ「recovery」語で完了扱いを拡張しない。
- **RES-P3-096**: `apr-02-j2-1-to-j2-6-runtime-implementation-contract.md` はstart barrierの解放条件を「confirmed durable snapshot saveのみ」と規定。一方、後続の `apr-02-j2-1-runtime-barrier-implementation.md` は2026-12-25変更として `DirectorySyncUnavailable`（file sync/readback/replaceは完了しdirectory syncのみ未対応）でも認識開始を許可すると明記。前者の要求が後続決定で改訂されたことが文書上に反映されず、2文書を同時に参照する実装者/レビュー者が許容条件を誤る。contractに後続決定への参照・条件・失いうる電源断範囲を追記するか、旧条件をsupersededとして明示する。優先度P3、確度confirmed。
- APR-02-lossless-event-queue planは2026-12-13 reconciliationまでの状態を記録し、restart recovery ownership / bounded queue / spill / stressの残りを明示。後続J3/J4/J5文書が実装済みと記載する範囲はJ5のuser-invoked recovery orchestrationであり、APR-02-C/D/Eのbounded RAM/durable spillまで完了した根拠にはならない。矛盾とは断定せず、計画全体の進捗表を別途更新する必要がある状態と判断。
- app-structure reviewは当時の実機証跡が無い点を明記している。過去のUI/配布修正を現在のWindows実機PASSと誤認しない。
- 新規P0/P1/P2は確認しなかった。

#### Pass 3: 失敗境界・競合・false-positive排除
- Start barrierはjournal/owner/binding/snapshot saveが不成立ならfeederを開始せず、provisional jobを終了し、source journal/ownerを保持する。stale completionはtokenと全identity照合で拒否する。DirectorySyncUnavailableの許容は電源断時にdirectory entryが戻る可能性を残すため、Confirmedと同一の保証と表現しない。
- Terminal lifecycleはjournal terminal recordをdurable appendした後にbindingをCompleted/Cancelledへ遷移し、snapshot persistenceが失敗/UnconfirmedならActive bindingとjournalを保持する。accepted callbacksをdrainしてからterminal markerを作る順序を確認。
- Restart replayはproject identity一致だけでは許可されず、owner/session/generation/journal/content epoch/lifecycle/replay policy/terminal boundary/cursorを照合する。reader lockを保持し、境界save・final saveの再open verification前にsourceをcleanupしない。旧binding/legacy identity欠落はunresolvedでfail-closed。
- Recovery candidateの表示とreplayは自動実行ではなく明示的なRecoverAsrJournal要求による。startup inspectionのread-only性と、ユーザー確認後のreplayを区別。
- 128 records/actor turnは公平性のためのバッチ上限であり、全journal validationが同期的にActor threadで行われるというJ5文書記載の残課題は別途profileが必要。静的レビューだけで性能問題の実測値を作らない。
- APR-02-C bounded RAM/durable overflow、disk capacity policy、end-to-end memory bound、stress/RSS/latency、fault injection、Windows power-loss durabilityは未完了/未実証として維持。J5 recovery orchestration実装をもってAPR-02全体完了とはしない。
- false-positive除外: 古い「Actor未接続/ replay未実装」文言は当時の設計スナップショットまたはJ3/J4 primitive-only範囲として扱い、現行J5実装に対する独立バグとして重複起票しない。RES-P3-096のみ新規。

### Batch 79 判定
| 領域 | 判定 | 残作業 |
|---|---|---|
| app structure / packaging / UI evidence | 81行3-pass | 実機ログ/Windows受入は別途 |
| APR-02-B identity/idempotence | 214行3-pass | legacy migrationは未実装・fail-closed |
| APR-02-J/J2 start/terminal | 326行3-pass | P3-096の耐久条件記述を同期 |
| APR-02-J3/J4/J5 restart recovery | 284行3-pass | 実機/CI再確認、Actor同期journal validationの性能計測 |
| APR-02 lossless queue | 160行3-pass | bounded RAM/spill/disk policy/stress未完了 |
| 新規指摘 | RES-P3-096 | start barrier durability表現の文書不一致 |
| 新規P0/P1/P2 | なし | 既存指摘を継続 |

### Phase 0 ファイル台帳（更新）
- Baseline tree `8e9ba8e...`: 947 tracked blobs、tree truncated=false。docs/97件。
- Batch79で上記11文書をファイル単位で3-pass確認。Batch78までの37件と合わせ、**docs確認済み48/97、残り49文書**。
- design/6件のうち本文3件を確認済み。Pen 2資産の全画面/全レイヤー検査とassets/.gitkeepの台帳上の扱いは未完了。
- 947-path全体のファイル単位coverage mappingは未完。apps/desktop、crates、packages、tools、.github、locales、rootのソース/テスト/設定/fixture/生成物について、過去の機能別レビューと各パスを1:1対応させる必要がある。
- **未検査領域はまだゼロではない。全コードレビュー完了とは報告しない。** 次Batchは残り文書を継続し、ソース/テスト/設定のpath単位coverage mappingを並行して進める。

**結論:** Batch79の11文書を3-pass静的レビュー。新規P3はRES-P3-096のみ。新規P0/P1/P2なし。コード修正なし。テスト/CI/実機を今回実行していない。mainへのマージなし。


## Batch 80: ASR統合・ライブラリ機能・UI対応・CI/過去レビュー記録の3-passレビュー（2027-01-02）

### 対象
baseline `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232` の6文書:
- `docs/asr-feature-coverage.md`（23行）
- `docs/asr-integration-assessment.md`（242行）
- `docs/asr-library-features.md`（188行）
- `docs/ci-failure-patterns-and-preflight.md`（72行）
- `docs/code-review-2026-12-07.md`（33行）
- `docs/review-response-2026-12-08.md`（33行）
- 実装照合: `crates/asr-adapter/src/sys.rs`、`crates/asr-adapter/src/lib.rs`、`crates/asr-adapter/src/live.rs`、`crates/app-core/src/actor/recognition.rs`、`crates/app-core/src/actor/asr_recovery.rs`、`tools/package/asr-files.txt`、`.github/workflows/release.yml`、`packages/contract-ts/src/generated` の該当契約/UI配線。
- 3-passは文書全体の要求/根拠/現行性、実装照合、誤認・失敗経路の観点で実施。外部sherpa-embed-asrリポジトリの全ソースをこのBatchでレビューしたとは扱わない。

### Pass 1: ASR API・イベント・性能・UI機能・CI運用
- ASR統合assessment §1〜§8のC ABI、構造体互換、PCM、callback thread、pointer lifetime、Finalization worker、backpressure、cancel/destroy、voiceprint store、Linux試作ホスト測定の前提を確認。測定はLinuxコンテナ・特定ライブラリ/モデル版の記録であり、Windows実機性能保証ではない。
- asr-library-features §1〜§1.8の0.20.0 ABI、event struct 256 byte、input mode/relabel/channel、native decode、Windows path/ORT、voiceprint model更新、2027-01-02のf9d8ba5更新と、関数利用一覧を確認。
- asr-files.txtとrelease.ymlを照合し、campplus_split|campplus_ja_k2.onnx fallback、モデル取得/分割、release packaging、ASR bundle manifestと配布成果物照合の方針を確認。
- asr-feature-coverageは2026-12-17時点の契約/UI対応スナップショット、code-review/review-responseは2026-12-07/08時点の修正・残課題スナップショットとして扱い、現在の未解決バグ台帳へ無条件に転記しない。
- CI preflightのRust fmt/Clippy/workspace test/no-network/frontend/Ubuntu/Windowsの順序、fixture scanner AST要件、同一SHAでの全job確認ルールを確認。

### Pass 2: 現行実装との照合
- `crates/asr-adapter/src/sys.rs` のHEADER_VERSION=0.20.0、AsrEvent末尾のlost_head_sec、bounded native string copy、C ABI関数解決と、asr-library-features §1/§1.8の互換方針を照合。配布一覧とrelease workflowは新しい話者モデルを含む構成を参照し、旧モデル名への固定は見つからなかった。
- asr-library-featuresの「アプリはsplit modelを配布し、fallbackはwhole model」という説明は `asr-files.txt` の選択行とrelease.ymlのsplit_campplus_trunk.py実行に一致。
- asr-feature-coverageのRecoverAsrJournal UI対応は後続J5 backend/contractの実装記録と整合する。画面上の表示・操作を今回実機で操作したわけではない。
- **RES-P3-097**: `asr-integration-assessment.md` §8.7 item 5はNORMALIZED/CORRECTIONに時刻が無いため、FINAL/LLM_CONTEXT IDまたは到着順で結び付ける方式を「Adapterで決める（要追加調査）」としている。一方、後続実装 `crates/app-core/src/text_stage.rs` はstream/channel/t0/t1を含む確定キーでNORMALIZED/CORRECTIONを照合する実装を持ち、ADR-0007とBatch77でも確認済み。現行実装の採用方式と未解決の調査メモが同じ文書に残り、未実装と誤読される。§8.7 item 5を現行方式・制約へ更新し、到着順fallbackが現行実装にあるかは別途コード証拠に沿って記述する。優先度P3、確度confirmed。
- CI preflight文書の手順は現在のworkflow運用原則（Ubuntu/Windows/Frontendすべて、exact SHA）と整合。今回のレビューコミットに対するCIは未実行であり、CI成功の根拠には使わない。
- 旧code-review/review-response文書の残課題（CodeMirror 6、UIスクロール、第二保存先、ASR追いつき等）は当時の履歴として保持されている。後続のADR/レビューで解決・再定義されたものを現行未解決と二重計上しない。CodeMirror 6のアーキテクチャ記載は既存RES-P3-090に統合。
- このPassで新規P0/P1/P2は確認しなかった。

### Pass 3: 反証・誤認排除
- ライブラリ試作のLinux性能値、合成音声精度、2026-12-05の試験結果を現行f9d8ba5モデルやWindows製品機の性能保証へ転用しない。最新ライブラリ変更の定量値も文書記載の試験条件に限定する。
- Native ASR callbackのスレッド/Final順序、char_times pointer lifetime、destroy後callbackなしの主張は、対象ライブラリ版と実行試験条件に限定。アプリ側のjournal/Actor durable pathを含むend-to-end exactly-onceとは別の保証。
- Release workflowのモデル取得とchecksum/manifest検査は静的に確認したが、workflow run/NSIS/ZIP実生成を今回実行していない。署名はsecret有無でoptionalと明記される。
- CI fixture scannerの注意事項はscanner実装の変更時のガードであり、全テストが現在passしたという報告ではない。前回のCI #72等の履歴は現行SHAのCI結果に読み替えない。
- 旧文書の「未対応」は日付付き履歴であり、後続実装が存在する場合はその履歴自体を誤りと断定しない。現行設計の読者に誤解を与える具体的な未更新記述のみRES-P3-097へ限定。
- false-positive除外: 古いABIサイズ248のLinux試作値は歴史的測定、現在のsys.rs 256との矛盾ではない。CodeMirror 6はRES-P3-090。既存UI/queue課題は各既存RES番号へ統合。新規P0/P1/P2なし。

### Batch 80 判定
| 文書/領域 | 判定 | 残作業 |
|---|---|---|
| ASR feature coverage | 23行3-pass | 実機UI受入は別途 |
| ASR integration assessment | 242行3-pass | §8.7 correlation note更新（RES-P3-097） |
| ASR library features | 188行3-pass | Windows実機/長時間実音声性能は別途 |
| CI preflight | 72行3-pass | 現行SHAのCI実行は未実施 |
| code-review / review-response | 66行3-pass | 履歴として保持、現行課題へ重複転記しない |
| 新規指摘 | RES-P3-097 | Text Stage event correlationの古い「要追加調査」記載 |
| 新規P0/P1/P2 | なし | 既存指摘を継続 |

### Phase 0 ファイル台帳（更新）
- Baseline tree `8e9ba8e...`: 947 tracked blobs、tree truncated=false。docs/97件。
- Batch80で上記6文書をファイル単位で3-pass確認。Batch79までの48件と合わせ、**docs確認済み54/97、残り43文書**。
- design/6件のうち本文3件を確認済み。Pen 2資産の全画面/全レイヤー検査とassets/.gitkeepの台帳上の扱いは未完了。
- 947-path全体のファイル単位coverage mappingは未完。apps/desktop、crates、packages、tools、.github、locales、rootのソース/テスト/設定/fixture/生成物について、過去の機能別レビューと各パスを1:1対応させる必要がある。
- **未検査領域はまだゼロではない。全コードレビュー完了とは報告しない。** 次Batchは残りの文書群とsource/test/configのpath mappingを進める。

**結論:** Batch80の6文書を3-pass静的レビュー。新規P3はRES-P3-097のみ。新規P0/P1/P2なし。コード修正なし。テスト/CI/実機は今回実行していない。mainへのマージなし。


## Batch 81: コア過去レビュー・Windows再試験指示・実機受入/UX作業文書の3-passレビュー（2027-01-02）

### 対象
baseline `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232` の8文書を全文確認:
- `docs/core-multistage-review-2026-12-17.md`（271行）
- `docs/claude-cli-windows-retest-2026-12-19.md`（156行）
- `docs/claude-remaining-recovery-verification-handoff.md`（441行）
- `docs/cursor-real-device-verification-plan.md`（279行）
- `docs/cursor-remaining-verification-2026-12-19.md`（795行）
- `docs/cursor-ui-work-instructions.md`（300行）
- `docs/cursor-ux-acceptance-instructions.md`（182行）
- `docs/cursor-windows-test-instructions.md`（150行）
- 実装/契約の照合は、これまでにレビューしたapp-core、events、audio、ASR、UI契約、distribution、acceptance ledger、故障注入文書の結果を参照。今回、実機試験やコード変更は実施していない。

### Pass 1: 目的・要求・証跡の完全性
- core-multistage-reviewのP1/P2一覧、PR #101/#102後の完了状態、MEM-001/MEM-003の実測待ち、PERF-003/MEM-002/PERF-002等の後続実装条件を確認。古い初期レビューの未実装記述と、後半の統合済み/未計測記述を分離。
- Windows再試験指示の対象FAIL、実機環境、再試験コマンド、証跡採取、対象SHA固定を確認。実行した場合に限って結果節を更新する指示であり、CLI手順が存在することを再試験完了と扱わない。
- recovery handoffのjournal/recording/shutdown/queue/DB durability、fault injection、stress CI、PR/mergeの段階的作業条件を確認。古い基準SHA/PRを現在のmainと混同しない。
- 実機verification planの録音/デバイス切断/ディスク逼迫/強制終了/IME/複数Segment編集/UIアクセシビリティ/性能/配布更新/アンインストールの項目、環境記録とデータ保全手順を確認。
- cursor-remaining-verificationの項目別OK/NG/未実施、環境・ログ・観察事実を確認。C1-1/C5-1のNG、複数の未実施、保存時DirectorySyncUnavailable警告、配布モデル欠落、PowerShell 5.1でのpack script問題等を「当該セッションの観察」として区別。
- UI work instructionsのv0.20.0契約、Pen designからReactへの画面移植、正本文書/型契約/禁止変更領域、画面単位の作業条件を確認。
- UX acceptance instructionsのWindows実機受入と、Mock/単体/Linux CIで確認した内容の区別を確認。
- Windows test instructionsのNSIS/MSI/portable作成、WebView2、ASR bundle、IME/録音/復旧/配布試験と未実施項目を確認。

### Pass 2: 現行状態・後続文書との整合
- core-multistage-reviewのMEM-001/MEM-003/PERF-003等は後続実装進捗を同じ文書内に追記している。冒頭の「次のコード改善」と後半の「実装済み/計測待ち」は時系列スナップショットとして解釈し、冒頭だけを現行未実装と誤認しない。
- EventPump無界キューの初期P1は、後続のbounded/backpressure設計と実装に置換されている。Batch76のRES-P3-095はADRの一般説明と現行背圧の不一致として既に記録済みであり、過去レビュー記述から重複起票しない。
- recovery handoffは複数PR/段階の実装を促す文書であり、後続APR-02 J3/J4/J5の実装済み範囲と、bounded queue/spill等の未完了範囲を分けて読む。Batch79のRES-P3-096および既存P2/P3課題と照合し、同一事象を増やさない。
- cursor-real-device-verification-planとcursor-remaining-verificationは実機検証の正本/履歴関係にあり、acceptance-ledgerが残項目の正本と指定される。各項目のPASSは記載された対象SHA/端末/操作範囲だけに適用し、別SHAの出荷判定へ自動継承しない。
- 2026-12-19実機記録のNG/未実施は、当時のビルドと機器条件での観察。後続コードが修正済みでも、新しい実機証跡がなければ現在の実機PASSと扱わない。逆に古いNGだけを根拠に現在のコード欠陥と断定しない。
- UI/UX/Windows test instructionsは作業時点の契約/branch/対象SHAに結びつく指示書。現行のUI仕様と異なる箇所はbasic-specification/ui-state-contract/acceptance-ledgerを正本として扱う。これら指示書の存在はUI実装やWindows実機検証の完了証拠ではない。
- 新規P0/P1/P2/P3は確認しなかった。既存指摘との重複も追加しない。

### Pass 3: adversarial review・誤認防止
- 実機試験は destructive fault injectionを含むため、複製プロジェクト/音声・原本保全・証跡採取の条件を確認。ディスク満杯/強制終了/USB切断/OS再起動を実施していない状態をPASSへ読み替えない。
- Windows test instructionsの過去のビルド成功は、stage-asr.ps1を手動ステージで代替した事実やNSIS/MSI実機試験未実施を含む。配布スクリプト正常動作/インストール/アンインストール/WebView2/ASR認識の実機成功を意味しない。
- cursor-remaining-verificationのC1-1保存拒否とC5-1辞書一覧遅延は、ユーザー観察の再現事実として保持するが、現行mainの再現をこのレビューで行ったとはしない。C5-1は画面離脱/再訪で更新、2万語の永続化は確認された一方、3語の再起動後状態は未確認という限定を保持。
- 保存警告DirectorySyncUnavailableはファイル置換完了と親directory sync未確認の区別を維持し、データ消失/耐久保証を推測しない。配布ASR configs/英語モデル不足、声紋品質不足、Waveform初回表示等も、当時の環境/手順に限定。
- core review内のP1/P2は、後続Batchの既存RES指摘・実装済み状態と照合し、古い一覧を現在の未解決件数に加算しない。
- 指示書の「UIだけ変更」「mainへpush」等は当時の担当者向け手順であり、今回の作業制約（コード変更禁止/計画書のみ）を上書きしない。
- false-positive排除後も、新規P0/P1/P2/P3はなし。

### Batch 81 判定
| 文書 | 判定 | 残作業 |
|---|---|---|
| core multistage review | 271行3-pass | 旧課題は後続進捗/現行RESへ照合済み。実測は別途 |
| Windows CLI retest | 156行3-pass | 記載FAILの再試験は対象SHA固定で実施 |
| recovery handoff | 441行3-pass | APR-02残課題/実機検証は既存台帳に従う |
| real-device verification plan | 279行3-pass | 全実機項目はacceptance ledgerに従い証跡化 |
| remaining verification | 795行3-pass | C1-1/C5-1ほか未実施/NGの再試験 |
| UI work instructions | 300行3-pass | 現行仕様との最終整合はUI契約を正本にする |
| UX acceptance instructions | 182行3-pass | Windows実機受入の証跡 |
| Windows test instructions | 150行3-pass | NSIS/MSI/portable実機試験・PowerShell環境確認 |
| 新規指摘 | なし | 既存RES/acceptance項目を維持 |

### Phase 0 ファイル台帳（更新）
- Baseline tree `8e9ba8e...`: 947 tracked blobs、tree truncated=false。docs/97件。
- Batch81で上記8文書をファイル単位で3-pass確認。前回までの文書レビュー54件に加算し、**docs確認済み62/97、残り35文書**（重複パスは除外する最終機械照合を継続）。
- design/6件のうち本文3件を確認済み。Pen 2資産の全画面/全レイヤー検査とassets/.gitkeepの台帳上の扱いは未完了。
- 947-path全体のファイル単位coverage mappingは未完。apps/desktop、crates、packages、tools、.github、locales、rootのソース/テスト/設定/fixture/生成物について、過去の機能別レビューと各パスを1:1対応させる必要がある。
- **未検査領域はまだゼロではない。全コードレビュー完了とは報告しない。** 次Batchは残り文書を種別ごとに3-passし、source/test/configのpath coverage mappingを継続する。

**結論:** Batch81の8文書を3-pass静的レビュー。新規P0/P1/P2/P3なし。コード変更なし。Windows実機/CI/自動テストは今回実施していない。mainへのマージなし。

## Batch 82: 旧UI設計・統合レビュー・配布変更・Pen.dev指示書の3-passレビュー（2027-01-02）

### 対象
baseline 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232 の次の4文書を全文確認:
- docs/distribution-refactor-2026-12-19.md（37行）
- docs/editor-simplification-plan.md（308行）
- docs/final-integration-review-2026-12-11.md（95行）
- docs/pen-dev-ui-design-instructions.md（1,041行）
- 関連実装・正本: basic-specification v3.14、ui-state-contract、implementation-roadmap、distribution、acceptance-ledger、現行UI/Backend/Tauri/Audio/Contract実装。既存Batchの照合結果を参照。今回は静的レビューのみ。

### Pass 1: 要求・設計・作業完了証跡
- distribution-refactorのVDoc Studio名称変更、portable data/WebView2、ASR不足案内、.vdoc関連付け、署名見送り、WSOLA倍速再生、Markdown export、offline helpの「実装済み/今回実装」項目を確認。実機で必要な関連付け・旧版からの設定/辞書/声紋移行・倍速音質確認は別項目として分離されている。
- editor-simplification-planの3ペイン廃止、連続本文、話者段落、タイムライン、境界操作、ショートカット、検索、speaker rename、段階1〜9の実装記録、Core契約依頼§8を確認。§3.3冒頭の2026-12-26後発改訂（Enter=BreakParagraph、Escで編集内容を破棄しない）と、その直下に残る改訂前キー表（Enter確定/Esc破棄）を同じ節内の履歴として識別。
- final-integration-reviewの対象SHA 6d69046/PR #28〜31、CI結果、連続本文編集・speaker CRUD・device selection・ASR mode/language・import preflightの当時の未完了判定を確認。CI GreenとWindows hardware acceptance未実施が分離されている。
- pen-dev instructions全15節・主要APP/FLOW/STEP/acceptance criteriaを確認。v3.13/3-pane/右ASR pane/Enter確定Esc破棄は当時のdesign instructionで、冒頭に「完了済みの作業指示」「現行正本はbasic-spec v3.14とui-state-contract」と明記される。デザインファイルの作成指示と実機/アクセシビリティの実測は分離されている。

### Pass 2: 現行コード・仕様・後続Batchとの整合
- distribution-refactorはBatch74 distribution plan、Batch71 release/package workflow、Batch80 ASR bundle確認と照合。名称変更で変えた表示と変えない内部識別子の方針は、当時の配布計画と矛盾しない。.vdoc関連付け/二重起動受け渡しは既存launch_files実装レビューの対象で、旧レビューのREV5-003を現行欠陥として再掲しない。WSOLA速度変更は旧REV5-001/002のCI済み是正履歴であり、現行P2/P3一覧に重複させない。実機の関連付け/upgrade/音質確認は依然として実施証跡が必要。
- editor-simplification-planの段階実装記録は現行Segment DOM editor、Timeline、LeaderLines、cross-selection、shortcut/command menuの既存コードレビュー結果と照合。§3.3の古いキー表は直前の明示改訂によりhistoricalと解釈し、現行動作の仕様として扱わない。P3-093（roadmap/code-plan側のEnter/Esc記載）と同種の履歴残存だが、この文書は改訂前記録と明記しているため、現行契約違反として新規起票しない。
- editor planの§2.3 chunkLoop未対応時のdisabled/準備中表示と、§8-1でCore契約追加を要求した記録を、現行PlaybackMode/contract実装のレビュー済み結果と照合。後続実装の有無をこの古い計画だけから判断しない。§8-2は「隣り合う2発話境界を一操作で動かす」形へ仕様変更済みと文書内に追記されているため、旧MoveSegmentBoundary案を現行要求として扱わない。
- final-integration-reviewのUX-04/05/06/07/08未完了は2026-12-11の基点に限定。後続実装で連続本文UI、speaker CRUD、device selection、ASR settings、import preflightの進捗があるため、古い未完了表を現行未実装と誤認しない。現在の残課題は既存RES/acceptance ledgerへ集約し、過去スナップショットを二重計上しない。
- pen.dev指示書はv3.13/旧3-pane/波形/ASR右pane/Enter-Esc仕様を基準とする歴史資料であり、v3.14 basic specification、ui-state-contract、後続editor simplification planに優先しない。指示書自体がこの優先順位と現行正本を冒頭に明記する。デザイン上の3ペイン案が現行UIと異なることは、設計の時系列差であって現行コードのバグとはしない。
- 新規P0/P1/P2/P3は確認しなかった。既存RES-P3-090（CodeMirror/editor architecture documentation drift）・RES-P3-093（roadmap Enter/Esc mismatch）およびUI/Timeline既存指摘に統合できる重複を除外。

### Pass 3: adversarial / false-positive / acceptance boundary
- 「実装済み」「CI済み」は各文書に記録された当時の対象SHA・テスト条件に限定。distribution-refactorの倍速テストは合成220Hz/速度比条件であり、実会話の音質やWindows実機の聴感受入を保証しない。関連付けと設定移行も実機試験予定として残る。
- editor-simplification-planの「済」は段階ごとの2026-12-16時点の実装メモ。現在の全操作・全状態が受入済みという意味ではない。本文中の「現行」表記は作成当時の現行を指し、後発の2026-12-26改訂注記・basic-spec v3.14・ui-state-contractに従う。
- final-integration-reviewのCI run成功は対象main SHA 6d69046のGitHub Actions記録であり、baseline 8e9ba8eやreview branchのCI成功へ転用しない。実機受入をCI Greenから推定しない。
- pen.dev指示書はデザイン指示であり、Penファイルが存在すること、画面が設計どおりであること、実装がその設計に準拠すること、アクセシビリティ試験を通過したことの証明ではない。デザイン成果物の視覚的・レイヤー単位検査は別途必要。
- pen.dev文書のv3.13仕様、UIレイアウト、Enter/Esc等は歴史的仕様として明記されているため、誤った現行記述としてP3を増やさない。design/README等で歴史的ファイルの現行適用範囲を再整理する場合は、既存のdesign coverage taskとして扱う。
- false-positive排除後、新規P0/P1/P2/P3なし。

### Batch 82 判定
| 文書 | 判定 | 残作業 |
|---|---|---|
| distribution-refactor | 37行3-pass | .vdoc関連付け/旧設定移行/倍速音質の実機受入 |
| editor-simplification-plan | 308行3-pass | 現行契約との差分は基本仕様/既存RESを正本として追跡 |
| final-integration-review | 95行3-pass | 旧CI/UX未完了記録は当時の証跡として保持 |
| pen.dev UI instructions | 1,041行3-pass | design資産の視覚・レイヤー検査は別途 |
| 新規指摘 | なし | 既存RES/acceptance項目へ統合 |

### Phase 0 ファイル台帳（更新）
- Baseline tree 8e9ba8e...: 947 tracked blobs、tree truncated=false。docs/97ファイル（Markdown 80、その他17）。
- Batch82で上記4文書をファイル単位で3-pass確認。前回までの62件に加算し、**docs確認済み66/97、残り31ファイル**。残りにはMarkdown文書とPOC JSON/UI比較画像など非Markdown資産を含む。
- design/6件のうち本文3件の既存確認と、pen.dev指示書の文書レビューを完了。Pen 2資産の全画面/全レイヤー・視覚内容・参照asset・出典の検査、assets/.gitkeepの台帳処理は未完了。
- 947-path全体のファイル単位coverage mappingは未完。apps/desktop、crates、packages、tools、.github、locales、rootのソース/テスト/設定/fixture/生成物について、過去Batchのレビュー証跡と各パスの1:1対応を引き続き行う。
- **未検査領域はまだゼロではない。全コードレビュー完了とは報告しない。** 次Batchでは残りの過去レビュー/実装計画/受入/故障注入文書をさらに分割し、同時にsource/test/configのpath coverage mappingを継続する。

**結論:** Batch82の4文書（計1,481行）を3-pass静的レビュー。新規P0/P1/P2/P3なし。コード変更なし。テスト/CI/実機は今回実施していない。mainへのマージなし。

## Batch 83: 2026-12-18〜19の全コード5段階レビュー・独立3巡レビュー・R22〜R24是正記録の3-pass再監査（2027-01-02）

### 対象
baseline `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232` の次の5文書を全文確認:
- `docs/five-stage-deep-review-2026-12-19.md`（318行）
- `docs/five-stage-deep-review-post-pr109-2026-12-19.md`（244行）
- `docs/full-code-five-stage-deep-review-2026-12-19.md`（538行）
- `docs/gpt-three-pass-product-review-2026-12-18.md`（257行）
- `docs/gpt-review-fixes-r22-r24.md`（72行）
- 合計1,429行。参照先実装として `crates/audio/src/playback.rs`、`crates/audio/src/capture.rs`、`crates/audio/src/journal.rs`、`crates/app-core/src/actor.rs`、`crates/app-core/src/edit_journal.rs`、`crates/events/src/pump.rs`、`apps/desktop/src-tauri/src/launch_files.rs`、`apps/desktop/src-tauri/src/lib.rs`、`apps/desktop/src/app/transcriptExport.ts`、`tools/package/check-asr-bundle.mjs`、`tools/check-docs.mjs` の現行baseline内容を照合。これら11ソースは本Batchで関連箇所を照合したもので、全ファイル全行を3-passレビュー済みと数えない。

### Pass 1: レビュー設計・指摘・証跡の読み直し
- 2026-12-19の5段階レビュー、PR #109後レビュー、PR #110後の統合台帳について、対象SHA/tree規模、対象ファイル群、各Stageの観点、具体的指摘、受入条件、CI/実機境界、後続追記を確認。各文書自身が全treeの全行逐語確認ではないことを明記しているため、これらの過去レビューを947 pathの全ファイル3-pass証跡として扱わない。
- REV5-001〜007、S1/S2/S3/S4/R1〜R5各ID、GPT-REV-001〜011、R22〜R30の是正記録を分類し、現行計画内のRES-P2/P3および後続Batchで扱った課題との重複関係を確認。
- 古い実機FAIL、旧SHAのCI success、PR時点のコード状態、実装済み/CI待ち/実機待ちの区分を確認。特に録音停止、強制終了復旧、loopback長さ、配布モデル欠落、ASR ABI、Windows durability、clean VM、IME/アクセシビリティを現行SHAのPASSへ読み替えない。
- R22/R23/R24の実装記録は、変更内容・CI投入前チェック・別途残されたR22〜R30項目を分けて確認。実装メモのみでfault injectionやWindows受入が完了したとは扱わない。

### Pass 2: 現行baseline・後続レビューとの整合
- `playback.rs` は `rewind_unplayed` を `set_speed` と範囲変更で使用し、旧REV5-001/002の先読み未再生区間の巻き戻しを実装している。REV5-001/002は修正済み履歴であり、新規起票しない。複数wrap/速度連打等の追加音響受入は歴史文書にも残る実機・境界検証として維持。
- `launch_files.rs` は `MAX_PENDING=16`、重複パスの末尾移動、古い項目の削除、poison回復を実装し、最後の1件を開く仕様を明記。旧REV5-003/005の実装項目を現行未修正として再掲しない。Windows file association/未保存確認等の実機確認はコード実装と別。
- `transcriptExport.ts` は複数行を対象とする `m` フラグ付き行頭escapeとインライン記号escapeを実装。`lib.rs` はvariant名だけを得る `variant_name` を使い、旧REV5-004/007は修正済み履歴と確認。
- `capture.rs` は `MAX_ACTIVE_CAPTURE_WORKERS=4` と `DeviceWorkers` を用い、旧文書の `MAX_ORPHANS` 命名/2本上限の記述は後続変更前の履歴。現行コードでは同時capture worker全体の上限として説明されている。Windows driver hang、実機復旧は別ゲート。
- `check-asr-bundle.mjs` は `lstatSync` とsymlink/root外path拒否を実装し、`check-docs.mjs` はMarkdown linkとheading anchorを検査する。旧R4-001/R4-002の未実装記述は後続実装追記より前の履歴であり、現行コードの欠陥として再起票しない。実Release artifactのmanifest照合は別の受入証跡。
- Actor/EventPump、journal/edit-journalの現行コードにあるshutdown budget、payload boundの意味、snapshot hash、journal block/channel allocation boundを照合。旧レビューのP0/P1記載は対象SHAの当時の状態であり、現行状態は後続BatchのAPR-02/RES記録を正本とする。既存RES-P2-014/015/029/036、RES-P3-004/034等に重複するものは新規起票しない。
- 2026-12-18レビューにあるActor receipt metadata/全件drain課題は、後続のSpilledRun/range descriptor・bounded batch drain等の実装進捗とBatch80/81の確認に照合。現在の残存懸念は既存P2/P3および長時間stress/実測として扱い、旧GPT-REV IDを別件として重複計上しない。
- R22/R23/R24の修正記録は旧main SHA `187eda...` と当時の実装ブランチに結びつく。現在のjournal、edit-journal、EventPumpの実装は後続のADR/レビューで再確認済みであり、R22/R23/R24を現行未着手扱いしない。一方、文書に列挙されたR25〜R30は当時の別作業であり、現行のAPR-02/RES台帳へ対応づける。

### Pass 3: adversarial / false-positive / acceptance boundary
- 旧レビューに記載されたCI run、main SHA、PR merge SHA、Windows端末結果、Linux benchmarkは各文書の時点と条件に限定。現在のreview branchやbaseline `8e9ba8e` のCI成功・実機合格の証拠には使わない。
- 旧文書のP0/P1は、当時の実機FAILに根ざす項目と、静的コード疑義、計測待ち、将来設計提案が混在する。現行コードで修正済みの項目をopen issueへ戻さず、実機FAILの再試験未了をコード欠陥の断定へ変換しない。
- 旧文書の「全コード」「全域」等の題名・表現は、本文の明示的なレビュー限界に従って解釈する。tree inventoryや機能横断の重点レビューは、全947 tracked blobsの全行3-pass確認を意味しない。生成物・ライセンス・画像・バイナリの存在棚卸しも、内容の全行レビューとは別。
- R22〜R30のチェックリストで `[x]` となっている項目は当時のレビュー/実装者記録であり、本Batchでテストを再実行した結果ではない。実機・電源断・長時間負荷・実配布DLL ABI・clean VM・NVDA等は今回も実施していない。
- `check-asr-bundle` symlink拒否、docs heading anchor check、launch file queue bound、Markdown escaping、variant name軽量化、capture worker上限は現行コードの該当実装を確認。既存のRES/acceptanceにない新規P0/P1/P2/P3は確認しなかった。

### Batch 83 判定
| 文書/領域 | 判定 | 残作業 |
|---|---|---|
| five-stage review 2026-12-19 | 318行3-pass | 旧REV5は履歴。実機・音響受入は現行acceptance ledgerで管理 |
| five-stage post-PR109 | 244行3-pass | 録音/復旧/loopback/配布の旧FAILは対象SHAを固定して再試験 |
| full-code five-stage review | 538行3-pass | 旧R1〜R5は後続状態を正本へ照合。全path coverage証跡には数えない |
| GPT three-pass product review | 257行3-pass | 旧GPT-REVは後続RESへ統合。stress/RSS/Windows実測は別途 |
| R22〜R24修正記録 | 72行3-pass | R25〜R30の現行台帳対応と残るfault injection/実機項目を継続 |
| 実装照合 | 11ファイルの関連箇所 | 関連箇所の静的照合のみ。全行3-pass coverageとはしない |
| 新規指摘 | なし | 既存RES/acceptance項目を維持 |
| 新規P0/P1/P2/P3 | なし | 旧レビューの歴史的指摘を重複起票しない |

### Phase 0 ファイル台帳（更新）
- Baseline tree `8e9ba8e...`: 947 tracked blobs、tree truncated=false。docs/97ファイル（Markdown 80、その他17）。
- Batch83で上記5文書をファイル単位で3-pass確認。前回までの66件に加算し、**docs確認済み71/97、残り26ファイル**。既存ADR等の過去Batch重複を除く最終path-level機械照合は継続。
- 2026-12-19の過去レビュー文書が参照する654/731/734件のtree inventoryは各時点の履歴値。現行baselineの947 blobsと混同しない。
- design/6件のうち本文3件のレビュー記録は既存Batchで確認済み。Pen 2資産の全画面/全レイヤー・視覚内容・参照asset・出典検査、assets/.gitkeepの台帳処理は未完了。
- 947-path全体のファイル単位coverage mappingは未完。apps/desktop、crates、packages、tools、`.github`、locales、rootのsource/test/config/fixture/generated/binaryについて、過去の機能別レビューと各pathを1:1対応させる必要がある。
- **未検査領域はまだゼロではない。全コードレビュー完了とは報告しない。** 次Batchは未レビューの残りMarkdown/非Markdown docsを続け、並行してsource/test/configのpath-level coverage mappingを進める。

**結論:** Batch83の5文書（計1,429行）を3-pass静的レビュー。旧指摘は現行コード/後続RESへ照合し、新規P0/P1/P2/P3なし。コード変更なし。テスト/CI/実機は今回実行していない。mainへのマージなし。


## Batch 84: 全プロジェクト5段階レビュー・アーキテクチャ統合台帳・UX次工程文書の3-pass再監査（2027-01-02）

### 対象
baseline `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232` の次の3文書を全文確認:
- `docs/full-project-five-stage-deep-review-2026-12-28.md`（748行）
- `docs/gpt-architecture-deep-review-2026-12-22.md`（581行）
- `docs/ux-next-steps.md`（72行）
- 合計1,401行。文書内に記載されたコード、テスト、CI、実機証跡は記録の整合性確認に用いた。今回これらの過去CI/実機テストを再実行したものではない。

### Pass 1: 全体範囲・レビュー方法・証跡境界
- full-project reviewの対象HEAD、850/851件のtree inventory、661/624件のcode/source系集計、5段階のレビュー方法、最新HEADで重点確認したbatch publish/recovery/DB/Actor/audio/VDoc/ASR/UI実装、P1/P2指摘、修正要件、受入条件、CI/実機ゲート、後続追記を確認。
- 同文書が「全661コードファイルを1行ずつ再読したものではない」と明記し、Rust 12 crate/136 sourceの先行監査、最新差分の重点再読、フロントエンド全域/ネイティブ依存/実機固有挙動を区別していることを確認。これを現baselineの947 tracked blobsの全path 3-pass証跡に数えない。
- §18は旧§17以前より新しい現状判定として、staging所有権stamp・専用workspace退避・照合後削除、Unconfirmed破棄順序、VDoc Span checked_add、Project Open worker上限、ASR Engine保持上限、close commit timeout、IME proxyEvents、AAC境界、DB互換、export replacement等のコード/自動テスト状態を記載。§19〜21のWindows CI失敗と後続修正履歴を含め、各記載の対象SHAと未確認CI状態を分離。
- gpt architecture reviewの全ブロックA〜K、finding register、P1/P2/P3/VERIFY定義、refactor候補、削除承認方針、5段階実装roadmap、closure evidence、CI記録を確認。Historical / candidate / device verification / fixed の区分を保持。
- ux-next-stepsのA〜E、UX-04〜17、2026-12-11/19時点の完了メモ、実機受入項目、関連正本への参照を確認。チェックマークを現baselineでの再試験完了と解釈しない。

### Pass 2: 時系列・実装・既存RESとの整合
- full-project reviewの§3にあるP1 staging path無条件削除/SHAのみの所有権判定は初期レビュー時点の指摘。§18が後続のstaging_id/file stamp照合・不一致時保持・安全な片付け・専用回帰テストを明示しており、§18.2は現行コードで確認できる未着手P0/P1/P2なしと判定。旧P1-01/02を現行未解決として再掲しない。
- 同文書§18〜21の記載は、§17の旧CI #1569実行中/失敗記録を後続修正と再試験で更新している。§19のb8a4f2dc修正はWindows AAC共有違反を解消した証拠ではなく、§20/21での再評価を優先する。§21.1では属性読み取り専用ハンドルと実File IDの両立、Windows CI #1572〜#1579の失敗・修正経緯を時系列として保持。§21.2の「コードと自動試験で閉じられるP0〜P2なし」は2026-12-29時点の当該ブランチ記録であり、現baselineのCI/実機PASSへ継承しない。
- full-project reviewのP2性能候補は測定結果と構造的推測を区別。Linuxの100k utterance/Core p95やASR RSSをWindows UI/録音性能の証拠にしない。対象Windows長時間録音、IME/WebView、AAC実エンコード、loopback/device loss、NTFS/SMB、クリーン環境の回復試験は実機ゲートとして維持。既存RES-P2/P3と重複する項目は再起票しない。
- architecture reviewのD-01/E-01/E-02/B-01/G-01/R-01等の状態を、同文書内の本文・finding register・roadmap・旧retry table間で照合。D-01/E-01/E-02/G-01の修正証跡と、R-01のRelease run未実施、K-04のWindows soak未実施を区別。
- architecture reviewは自ら「歴史的状態を現行mainへ自動継承しない」と明記。baseline SHAが2026-12-22であるため、現行コード欠陥を示す根拠として単独利用しない。
- ux-next-stepsのA1〜A5/B1〜B3/C1〜C13の「済」は2026-12-11/19の作業記録。EのWindows実機受入項目が別枠で未完了と明示される。後続のacceptance ledger/現行UI契約を正本とし、古い作業手順を現行仕様へ昇格させない。
- 新規P0/P1/P2はなし。文書内の状態不整合を次のP3へ記録。

### Pass 3: adversarial / contradictory status / false-positive
- architecture review §4 E-01は `writer_spawn_failure_is_notified_once_backed_off_and_recovers` を直接のspawn-failure注入回帰として「Fixed」と記録する一方、§5 Previous journal retry findingsのR-23は「direct injection test remains missing」と記載する。両方を同時に現行状態として読むことはできない。§4/§5の他の記述に照らし、R-23の旧文を更新し、同じテストの証跡を一箇所へ集約する必要がある（RES-P3-098）。
- architecture review §4 D-01/§5 finding registerはD-01をFixedとするが、§7 Gate 1の手順は「Revalidate and, if present, fix D-01」と現行未解決を前提にしたまま。ロードマップの古い手順を完了済みに更新する必要がある（RES-P3-099）。
- architecture review §5 R-01は「Fixed」としながら、ZIP/MSI/NSISを実Release runで未実施と注記する。実装・workflow内検査の追加と、実Release artifactを検証した状態を分け、現状は少なくとも「実装済み・Release run未検証」と表記する必要がある（RES-P3-100）。
- full-project reviewの旧P1 staging指摘は§18で解決したと明示され、§21の最終状態にも矛盾しないため新規P1として復活させない。逆に§21の「自動試験で閉じた」はそのブランチ/対象SHAの記録であり、本レビューで再実行した試験として扱わない。
- ux-next-stepsの「済」は日付付き履歴と実機ゲートの明示があるため、現行仕様/受入完了との混同を避ける。新規指摘なし。
- false-positive排除後、新規P0/P1/P2なし。新規P3はRES-P3-098〜100の3件。

### Batch 84 判定
| 文書/領域 | 判定 | 残作業 |
|---|---|---|
| full-project five-stage review | 748行3-pass | §18〜21の対象SHA/CI/実機境界を維持。現baseline全path監査とは別 |
| GPT architecture deep review | 581行3-pass | RES-P3-098〜100の台帳内矛盾/古いroadmap状態を修正 |
| UX next steps | 72行3-pass | 日付付き実装履歴として保持。実機受入はacceptance ledgerで継続 |
| 新規P0/P1/P2 | なし | 既存RESと実機ゲートを維持 |
| 新規P3 | RES-P3-098〜100 | architecture ledger内のR23/E01、D01 roadmap、R01 release evidenceの整合 |

### Phase 0 ファイル台帳（更新）
- Baseline tree `8e9ba8e...`: 947 tracked blobs、tree truncated=false。docs/97ファイル（Markdown 80、その他17）。
- Batch84で上記3文書をファイル単位で3-pass確認。前回までのdocs確認済み71/97に加算し、**docs確認済み74/97、残り23ファイル**。残りにはADR/実装計画/POC JSON/比較画像等を含む。重複パスの最終機械照合は継続。
- design/6件のうち本文3件は既存Batchで確認済み。Pen 2資産の全画面/全レイヤー・視覚内容・参照asset・出典検査、assets/.gitkeepの台帳処理は未完了。
- 947-path全体のファイル単位coverage mappingは未完。apps/desktop、crates、packages、tools、.github、locales、rootのsource/test/config/fixture/generated/binaryについて、過去Batchのレビュー証跡と各pathの1:1対応が必要。
- **未検査領域はまだゼロではない。全コードレビュー完了とは報告しない。** 次Batchでは残りdocsの非Markdown資産とADR/POC、さらにsource/test/configのpath-level coverage mappingを進める。

**結論:** Batch84の3文書（計1,401行）を3-pass静的レビュー。新規P3はRES-P3-098〜100。新規P0/P1/P2なし。コード修正なし。テスト/CI/実機は今回実行していない。mainへのマージなし。


## Batch 85: GPT製品レビューRemediation・R22〜R30検証台帳・詳細P0〜P2コードレビューの3-pass再監査（2027-01-02）

### 対象
baseline `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232` の以下3文書を確認:
- `docs/gpt-product-review-remediation-2026-12-17.md`（188行）
- `docs/gpt-review-verification-r22-r30.md`（320行）
- `docs/p0-p2-r22-r30-detailed-code-review.md`（690行）
- 合計1,198行。過去のCI/テスト/実装記録は文書内証跡として照合し、今回再実行していない。

### Pass 1: finding/contract completeness
- GPT Product Review Remediation: MEM-002A（Actor mailbox）、ROBUST-002（EventPump shutdown/backpressure）、ROBUST-001A（VDoc central directory fingerprint）、PERF-002A（chunk projection）、ROBUST-004A（Windows gap parent sync）、MEM-001A/003A、ROBUST-003A、CHANGE-001、FFI-001の各findingについて、対象ファイル、失敗条件、影響、要求実装、テスト、受入条件、依存順序を確認。
- R22〜R30 verification: VDoc/edit journal/DB backup、recording journal/gaps、lock/marker/EventPump/worker shutdown、ASR Call/Final backpressure、memory、Actor I/O、large UI、error/log、fault injectionの各領域について、現状・修正要求・必須試験・受入条件を確認。
- Detailed P0〜P2 review: R22-A/B、R23-A/B、R24、R25、R26、R27、R28、R29、R30を全15節と受入チェックリストまで確認。優先度の意味、対象ファイル、failure points、rollback/recovery、test gapsを整理。
- 3文書はいずれも2026-12-10〜17時点の過去baseline（187eda、c8e138、7a6675等）に基づく静的レビューであり、現baselineのコード状態そのものではないことを確認。

### Pass 2: later implementation / current review ledger cross-check
- Remediation文書の末尾にはClaude/mainでの後続実装表が追記され、ROBUST-002/003A、MEM-002A、ROBUST-001A、PERF-002A、MEM-003A、FFI-001、CHANGE-001、ROBUST-004Aの実装/テスト状況と、MEM-001Aの計測後延期が記録されている。冒頭の「remediation specificationであり実装を主張しない」は文書作成時点の説明で、末尾の時系列追記と矛盾するものではない。
- R22〜R30の検証台帳と詳細コードレビューは古い基準SHAの時点で未解消とした事項を多く含む。後続レビュー/RESで扱われたもの（EventPump bounded queueとActor durable lane、journal writer spawn failure、shutdown deadline、recording gap/recovery、VDoc directory sync policy、DB backup read limit等）は後続の現行記録を優先し、古いP0/P1を現行未解決として再登録しない。
- P0〜P2詳細レビューのR22-A1/A2、R22-B1〜B6、R23-A1〜A5、R23-B、R24-1〜4、R25〜R30は、当時の必要修正/検証要求として保持。後続の修正記録がある項目も、該当する現在のRES状態・対象SHA・テスト証跡が揃わない限り「実機/CIで完了」と読み替えない。
- 既存RESとの照合では、R25のhash→decoder TOCTOUはRES-P2-020、batch cancellation raceはRES-P2-029、staging collisionはRES-P2-034、その他のbounded queue/worker lifecycle/DirectorySyncUnavailable等は既存Batch・RESに記録済み。重複findingは作成しない。
- GPT Product Remediationの「CI baseline success」は2026-12-17の当該SHA/Workflowに限定。現baselineやWindows実機、長時間負荷のPASS根拠に転用しない。
- R22〜R30検証台帳と詳細レビューは「静的レビューであり、テスト/CI/実機未実施」と明記。既存テストの存在を実行成功とみなさない。
- 新規P0/P1/P2なし。

### Pass 3: adversarial status / chronology / false-positive
- Remediation文書は冒頭で「本書は修正仕様であり実装完了を主張しない」とするが、後半に「Remediation progress (Claude, main)」を追加し、個々の項目をImplemented/Measured/Deferredとしている。追記の時系列を無視しない限り自己矛盾ではない。なお当該表の過去のCI/実機証拠は現baselineの検証証拠ではない。
- GPT検証台帳の「現行mainで確認」や詳細レビューの「PR #16で実装済み」は、それぞれ2026-12-10の基準SHA時点に限定。現baselineの状態へ無条件に適用しない。
- R22-B restoreの複数rename/rollback、R23 gap metadata、R24 worker lifecycle、R25 bounded final queue等の古い課題は、後続実装・RESで分割/更新されている。文書の旧要求だけを根拠にP0/P1を再起票することはfalse positiveとなる。
- 一方、過去文書の推奨テスト一覧は、現行実装のテスト有無を調べるための検査観点として有効。未実施のWindows power-loss、長時間RSS、real distribution DLL、device/IME/WebView2等は既存のVERIFYゲートへ残す。
- 文書上の状態と実コード/後続計画の照合で、新規の独立したP0/P1/P2/P3は確認しなかった。

### Batch 85 判定
| 文書/領域 | 判定 | 残作業 |
|---|---|---|
| GPT Product Review Remediation | 188行3-pass | 過去baselineと後続実装表を時系列分離。現行実装の再証明は個別RES/コードpath台帳で行う |
| GPT R22〜R30 Verification | 320行3-pass | 古いP0〜P2要求は後続RESと照合し、device-onlyを維持 |
| P0〜P2 Detailed Review R22〜R30 | 690行3-pass | 旧failure matrixをテストcoverage mappingへ紐付ける |
| 新規P0/P1/P2/P3 | なし | 既存RESとの重複を避ける |

### Phase 0 file inventory / coverage reconciliation
- Baseline tree `8e9ba8e...`: 947 tracked blobs、docs 97。Batch85で3つの新規document pathsを全文3-pass確認。
- 前回計画書のdocs 74/97は暫定集計。過去Batchの機能単位記録や文書内の相互参照がパス名の出現判定に混入するため、**74/97を確定coverageとして扱わない**。本Batchの3パスを加えた77/97は暫定値に留め、各Batchの対象pathを重複排除した証跡台帳を構築してから確定する。
- 現時点で明確に未確認/未対応として残る候補は、残りのdocs（ADR/実装計画/POC JSON/比較画像/設計画像）、design/Pen資産の視覚・レイヤー検査、947全pathのsource/test/config/fixture/generated/binaryの1:1 coverage mapping。
- **未検査領域は残存。全コードレビュー完了ではない。** 既存Batchのpath-level対象を再構成し、未レビュー文書を優先してからapps/desktop、crates、packages、tools、.github、locales、rootの各pathへ3-pass証跡を割り当てる。

**結論:** Batch85は3文書・計1,198行を3-pass静的レビュー。新規P0/P1/P2/P3なし。過去のR22〜R30 findingを現baselineへ誤継承せず、後続RES/実装記録へ照合。コード修正なし、テスト/CI/実機再実行なし、mainマージなし。


## Batch 86: Rust library five-stage review・GPT 3-pass product review・R22〜R24 fix recordの3-pass再監査（2027-01-02）

### 対象（baseline `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232`）
- `docs/library-five-stage-deep-review-2026-12-28.md`（457行、blob `532cf6edc9f7c0a173491e2bb74f1d9959426600`）
- `docs/gpt-three-pass-product-review-2026-12-18.md`（257行、blob `b05314b431cada6a61e7f066b4e81fd749dc3772`）
- `docs/gpt-review-fixes-r22-r24.md`（72行、blob `0653fb634a8685041131d92d7e513d6a8fa9905e`）
- 合計786行。全範囲を読み、関連する後続Batch/RES/implementation notesとの整合を照合した。過去記載のCI/bench/device runを今回再実行したものではない。

### Pass 1: scope and technical completeness
- library five-stage review: 12 Rust crates / 136 Rust source filesのinventory、Stage 1〜5（contract/invariants、invalid input/recovery、concurrency/shutdown、CPU/allocation/peak memory、tests/CI/device gate）、P1-01〜05、P2-01以降、P3候補、implementation order、acceptance matrix、未実施条件、2026-12-28以降の修正追記を確認。
- GPT three-pass product review: HEAD 05fc862時点の対象範囲（Rust core/ASR/events/persistence/FFI/editing/recording/Windows distribution/CI/docs、UI source excluded）、第1〜3巡の確認観点、GPT-REV-001〜011、prior finding status、remediation chronology、release/device acceptance limitsを確認。
- R22〜R24 fix record: edit journal replacement atomicity、recording journal overlap PCM equality、EventPump panic isolation、CI preflight and explicit remaining R22〜R30 backlog、acceptance gatesを確認。
- いずれも履歴文書であり、対象HEADと追記日が異なる。3文書を現baseline source pathの3-pass証明と同一視しない。

### Pass 2: implementation chronology / existing RES reconciliation
- library reviewのP1-01 Span checked_add、P1-02 no-clobber publish、P1-03 project open worker cap/cancel、P1-04 EngineTurn hard limit、P1-05 Clippy failuresについて、§12の2026-12-28対応記録と後続レビューのRESを照合。過去の「未修正」状態を現状へそのまま継承しない。
- library reviewのP2-02/03 VDoc open/save peak memory、P2-04 Segment text concat、P2-06 chunk speaker summary、P2-07 JournalWriter capacity、P2-08 gap metadata bounds、P2-09 voiceprint schema、P2-10 batch numeric conversion、P2-11 output device timeout、P2-12 EventPump estimate等の後続対応記録を確認。性能測定値はLinux/containerの記録でありWindowsのUI/実機性能保証ではない。
- library reviewの§13〜15は公開後のdirectory sync、cancelable Open、unconfirmed publication state、cleanup ownership、old-version recovery等の後続修正を時系列で追記。§15の「公開先を中身にかかわらず消さない」方針が§13の古いprefix matching cleanup案を置き換えることを確認。
- GPT three-pass product reviewのGPT-REV-001〜006は後続実装記録（SpilledRun、256件/20ms bounded wake、shutdown_wait、capacity-aware estimate、projection diff、single-pass block apply）で状態更新。初期レビューの未解決findingと後続のImplemented表を同時点の状態として混同しない。
- GPT-REV-007/008の文言・WebView2 policyは利用者決定/文書更新の範囲。完全オフライン導入を保証するものではなく、WebView2 Runtime未導入PCでは別途Runtime取得が必要という境界を維持。
- GPT-REV-009のRelease workflowは初期レビュー時点の未実行記録に対し、後続記録で2026-12-18手動実行run 50156085589の初回artifact pipeline成功を追記。実配布物のWindows実機起動・実ASR DLLロードはDIST-DEVICE-01等の別ゲートとして残る。初期状態と後続runを分離。
- GPT-REV-010/011はWindows directory durabilityと実配布DLL ABI確認が未完了。通常CI成功やRelease artifact生成成功でdevice acceptanceへ昇格させない。
- R22〜R24 fix recordはR22/R23/R24の選択したP0修正のみを記録し、R22 DB restore、R23 gaps/parts、R24 multi-process lock/Actor shutdown等のR22〜R30残作業は明示的に別項目として残す。タイトルにR22〜R24とあっても全領域完了を意味しない。
- 既存RES-P2-020/029/034、RES-P3-087/092等および既存のjournal/Actor/EventPump/device findingsとの重複を確認。新規P0/P1/P2はなし。

### Pass 3: adversarial contradictions / evidence boundaries
- library reviewは「136 Rust source filesを5段階確認」とする一方、同じ文書でRust以外のfrontend/tools/外部native library/OS driverを対象外と明記。136件はRust source inventoryだけであり947 tracked blobs全体の完了根拠ではない。
- library reviewの§12/13/14/15は同一のpublish/recovery論点について修正案を更新している。§15が後続の最終方針であり、§13の途中案を現行のcleanup仕様として引用しない。
- library reviewの§12「4 workerまで」および§13「4 workers concurrently」のピーク約1.3GBは、当該テストfixture/環境の記録。現在の全入力・全OSに対するメモリhard boundを証明するものではない。
- GPT product reviewの初期GPT-REV-001/002等は3巡のレビュー時点での指摘で、後半の是正表が後続状態を記録。是正表のImplementedは実装記録であり、当該コミット/CI以降のbaselineで再試験した証明ではない。
- GPT-REV-009は「Release初回実行成功」と「配布DLLを用いたWindows実機受入未完了」を区別。Release workflowの成功だけで実インストール/ASR E2EをPASSにしない。
- R22〜R24 fix recordの[x]項目は当時のCI投入前レビューであり、同文書自身がfmt/clippy/test/Windows rename CIを未実施チェックとしている。チェック項目を実行済みCIと読み替えない。
- 文書間の時系列・証拠境界を分離した結果、新規独立P0/P1/P2/P3は確認しなかった。古いfindingは既存RES/後続修正記録へ紐付ける。

### Batch 86 判定
| 文書 | 判定 | 留意点 |
|---|---|---|
| Rust library five-stage review | 457行3-pass | 136 Rust sourceのみ。frontend/tools/native/deviceは別範囲 |
| GPT three-pass product review | 257行3-pass | UI source excluded。Release/device evidenceは別ゲート |
| R22〜R24 fix record | 72行3-pass | 選択的P0修正記録。R22〜R30全体の完了ではない |
| 新規P0/P1/P2/P3 | なし | 既存RESと重複する再起票なし |

### Phase 0 path coverage ledger update
- Baseline inventoryは947 tracked blobs、docs 97（tree truncated=false）。Batch86で上記3 docs pathsをbaseline blob SHA付きで明示し、3-pass対象として記録。
- 過去Batchの「文書名が計画書に登場した」だけの一致はcoverageに数えない。Batchごとの対象path・baseline blob SHA・レビュー範囲・Pass 1/2/3を明記した証跡だけを確定対象とする。
- docsの正確な残数は、Batch 1〜86の対象pathを重複排除し、baselineの97 docsと1:1照合するまで確定しない。暫定の74/97・77/97は正式進捗値として使わない。
- 947全pathについてはsource/test/config/fixture/generated/binary/assets/docsを区別したcoverage ledgerが未完成。特にfrontend 442、crates 231、packages 118、tools 34、.github 6に対するpath-level 3-pass証跡の再構成が必要。
- Design 6件のうちPen 2画像の全画面/全レイヤー/asset参照検査とassets placeholderの扱いは未完。PNG比較画像4点はピクセル/画面内容の検査を別途実施する必要がある。
- **未検査領域は残存。全コードレビュー完了とは報告しない。** 次Batchでは未監査のdocs/ADR/POC・画像資産を続行し、並行して各Batchのpath-level証跡を再構成する。

**結論:** Batch86は3文書・計786行を3-pass静的レビュー。新規P0/P1/P2/P3なし。コード修正なし、テスト/CI/実機/benchmark再実行なし、mainマージなし。


## Batch 87: P0-2履歴台帳・APR音声/メモリレビュー・UI/Core配線レビュー・R22〜R30バックログ/進捗の3-pass再監査（2027-01-02）

### 対象（baseline `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232`）
- `docs/p0-2-remaining-work-ledger-2026-12-20.md`（553行、blob `d161883cae5beae0b57f2c936c931b6ae8305cab`）
- `docs/product-level-review-audio-memory-asr-editing-2026-12-12.md`（366行、blob `e564112656e0f0d16338907e292fe4760be1acc6`）
- `docs/product-review-ui-core-wiring-2026-12-19.md`（79行、blob `237b45b43d1721d32a26a8ea5c1dd8e8af41f65c`）
- `docs/r22-r30-code-only-backlog.md`（117行、blob `ea443f0cd6e464c15c0bd6845355500da170178c`）
- `docs/r22-r30-progress.md`（157行、blob `4e61e22753a4205ee21743c783b58e6b5e0836ed`）
- 合計1,272行。各文書全体を読み、Batch 72〜86の既存RES/後続実装記録と照合。記載された古いCI/Stress/実機結果は今回再実行していない。

### Pass 1: 文書の責務・構成・技術的主張
- P0-2 ledger: edit journalのgeneration/cursor/owner/lock、shutdown deadline、Recovery candidate→boundary save→replay→final save、cleanup、backup pair、P0/P1実機ゲート、各PR #141〜#155・補遺1〜8・2026-12-22時点の正本表を確認。PR/commit/test/runの証跡と「CIで確認」「未実施」「実機依存」を分離。
- APR product review: APR-01〜07、PCM frame boundary、Final mailbox/cursor/spill、TextStage projection、queue duration、memory sampling、Segment selection、AudioCache容量競合、APR-02-Bの永続cursorとCore replay idempotencyの境界を確認。
- UI/Core wiring review: SHUT-001 explicit Core shutdown、WIN-001 close guard、WIRE-001 rejected command reporting、PERF-001 delayed waveform、UX-001 mini-window navigation、A11Y-001 aria-live、WIRE-002 waveform removal、WIN-002 save-and-exit、NOTIF-001/MW-001/UX-002 residualsと当時のtest summaryを確認。
- R22-R30 code backlog: scope/exclusions、CODE-01〜22、P0/P1 ordering、fault injection、CI gates、real-device exclusionsを確認。
- R22-R30 progress: W0〜W7、R22 journal/DB restore、R23 PCM gaps/emergency parts、R24 EventPump, R25 queue, R26 encryption, R27 Open concurrency, R28 UI memoization/virtualization, R29 notices, R30 stress、CODE-01〜22 implementation chronologyを確認。

### Pass 2: 現行baseline・後続記録との時系列照合
- P0-2 ledgerの最終「正本」は2026-12-22 / `8729086` 時点の状態であり、文書冒頭や補遺のPR #143〜#155の個別「次ステップ」を現在の未完了作業として再掲しない。特にP0-01〜04のkill matrix完了、P0-05 fail-closed residue、P1の一部完了、P0-07 Windows実機受入の残りを、後続acceptance ledger/Batch75と区別。
- APR-01/03/04/06、APR-05/07、APR-02-B cursor foundationのPR #34〜#40時点の実装済み記録と、その時点で未完了だったCore replay idempotency/owner-session recovery/queue spill/Actor integrationを現行baselineの状態へそのまま転用しない。後続Batch・RESの実装照合結果を優先し、APR文書は履歴として扱う。
- UI/Core wiring reviewの「是正済み」は当時のコミット/テスト証跡に限定。NOTIF-001、MW-001、UX-002、Windows device itemsは当時の残件であり、現行受入状態は最新acceptance ledgerを参照する。古いPRレビューのPASSを現行baselineの実機PASSへ昇格しない。
- R22 backlog/progressの「未着手」「修正」「実装」はR22〜R30の当時の進捗表。後続のBatch80〜86で照合済みのbatch cancel、directory sync、recovery, ASR correlation、Offline engine status等は最新RESを優先し、古い一覧を現行残課題へ再起票しない。
- R22 progressおよびcode-only backlogにある `arm_crash` = panic / 「後始末を走らせない・プロセス停止の代わり」という記述は、Rust unwindでDropが実行され得る点で既存 **RES-P2-036** と同一。新規findingにせず、既存RESへの参照対象として再確認。
- P0-2 ledgerのP1-05 storage classification、P1-01 concurrency stress、P1-02 performance、P0-07 device acceptance等を、後続コード/acceptance記録に照合。CI green・古いStress run・過去Windows実機報告を現在のmainの再試験結果とみなさない。

### Pass 3: adversarial contradictions / false-positive rejection
- P0-2 ledgerは2026-12-22の「正本」節を明示し、上位の古い「残作業」記述はその節にない場合解消済みとする時間軸を持つ。PR #155やPR #143の古い「次の実装順」を現在の未完了と誤認しない。P0-07の実機受入だけは後続acceptance ledgerにも未確認項目が残る。
- APR文書はPR #40候補ブランチ時点を明示し、APR-02-BのCore idempotency/owner-sessionを未完了とする。後続実装の存在を確認せず現在も未実装と断定しない。逆にAPR-02-C/D/Eの未着手は、Final losslessnessやqueue boundednessの一般保証が完成したことを意味しない。
- UI/Core wiring reviewはSHUT-001/WIN-001等の修正後記録を含むが、古い画面・状態・契約のスナップショット。残件表のNOTIF/MW/UXは履歴として読み、最新のUI実装/受入台帳と区別する。
- R22 backlog/progressは `arm_crash` のpanicをkillと同等に説明する記述が複数箇所に残る。既存RES-P2-036の根本原因と一致し、重複起票を避ける。子プロセスkill試験が存在する範囲まで無効とは扱わない。
- 各文書は歴史的な作業時点・branch/HEADを明示しているため、古い状態表示自体を独立不具合とは判定しない。現行の正本・RESと参照関係を明確にする必要はあるが、今回の静的再監査では新規独立P0/P1/P2/P3を追加しない。
- 本Batchではソースコード・CI・stress・Release・Windows実機を再実行していない。文書に引用された既存証跡の再評価であり、現行コード挙動を新規実証したとは扱わない。

### Batch 87 判定
| 文書 | 判定 | 留意点 |
|---|---|---|
| P0-2 remaining work ledger | 553行3-pass | 正本は2026-12-22 / 8729086時点。P0-07実機ゲートは後続台帳で確認 |
| APR audio/memory/product review | 366行3-pass | PR #40候補時点の履歴。APR-02残件は現行状態と再照合が必要 |
| UI/Core wiring product review | 79行3-pass | 当時の修正・残件表。現行UI/受入PASSとは別 |
| R22-R30 code-only backlog | 117行3-pass | 実装バックログの履歴。実装完了の現在証明ではない |
| R22-R30 progress | 157行3-pass | `arm_crash` 記述は既存RES-P2-036 |
| 新規P0/P1/P2/P3 | なし | RES-P2-036の重複起票なし |

### Phase 0 path coverage update
- Batch87で上記5 docs pathsをbaseline blob SHA付きで明示し、各1,272行を3-pass対象として記録。
- Batch72〜86の対象一覧と重複排除し、過去Batchのpath単位証跡があるものだけを確定対象とする。単なる相互参照・検索ヒットはレビュー済み証拠にしない。
- docs 97件の正確な残数は、全Batchの明示的対象pathを重複排除してから算出する。暫定の旧集計値を再利用しない。
- 947 tracked blobsのpath-level 3-pass ledgerは未完成。apps/desktop、crates、packages、tools、.github、locales、root、test/fixture/generated/config/assetsの各ファイルに過去レビュー範囲を一対一で対応付ける作業が残る。
- Pen 2資産の全画面/全レイヤー検査、PNG比較画像4件の視覚検査、asset参照/出典の確認も未完了。
- **未検査領域は残存。全コードレビュー完了とは報告しない。** 次Batchでは残りの未確認docs（実装引継ぎ・リリース・UX計画等）を続行し、並行して947-path coverage ledgerを再構成する。

**結論:** Batch87は5文書・計1,272行を3-pass静的レビュー。新規P0/P1/P2/P3なし。既存RES-P2-036の重複記載を再確認。コード修正なし、テスト/CI/stress/実機再実行なし、mainマージなし。


## Batch 88: R22〜R30実装引継ぎ・実装検証計画・スタンドアロン配布計画の3-pass再監査（2027-01-02）

### 対象（baseline 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232）
- docs/r22-r30-claude-implementation-handoff.md（210行、blob e1c6512e55e3eef8a898e5dda7773f8cfe98fa69）
- docs/r22-r30-implementation-execution-plan.md（284行、blob 8274703660a824e48834407b684db3cea2671b4f）
- docs/standalone-release-plan.md（130行、blob d7b78c693f6adaeb87069d225831dd2c7c61d305）
- 合計624行。3文書全文を読み、Batch 80〜87の後続レビュー・RES・進捗台帳と照合した。文書に記載された過去のテスト/CI/e2e/Release/実機記録は今回再実行していない。

### Pass 1: 要求・不変条件・受入ゲート
- Claude引継ぎ書の絶対条件10項目、W0〜W12の作業分割、R22-A/B journal・DB backup/restore、R23 recording/gap、R24 lock/EventPump/shutdown、R25 lossless Final/backpressure、R26 memory/copy、R27 Actor workerization、R28 UI scale/IME、R29 error taxonomy、R30 integrated fault injectionを確認。
- 引継ぎ書の故障注入条件（write/sync/rename/truncate/remove/read/metadata、generation/checksum、複数writer、worker panic、shutdown race、Final sequence）と各作業の合格条件、CI投入前ゲート、PR/merge条件、報告フォーマットを確認。
- R22〜R30実装計画の目的・絶対原則、既存main取り込み済み機能の再実装禁止、R22-A/BからR30までの要求と必須テスト、依存順序、release acceptance conditionsを確認。実機マイク試験を計画対象外とする記述は、ソフトウェア故障注入必須という条件と併読。
- standalone release planの単体配布定義、ネットワーク通信境界、Backendの実装完結条件、データ保全、Windows実機受入、W1〜W4、リリースCI/ASR bundle/ライセンス/版番号/署名/WebView2/ユーザーデータ保持の要件と進捗表を確認。

### Pass 2: 後続実装・レビュー記録との時系列照合
- 引継ぎ書とR22〜R30計画は2026-12-10時点の実装前/実行計画スナップショット。Batch 85/87で確認した後続のR22〜R30 progress、code-only backlog、P0-2 ledger、後続RESの状態を優先し、当時の未着手チェックや作業順を現行の未実装一覧として再掲しない。
- 引継ぎ書のW0〜W12は実装単位と受入条件の設計資料として有効。特にFinalのlossless保証、録音PCMの原本保全、旧DB保護、bounded queue、fault injectionは後続のRES/実装証跡へ紐付けて追跡する。今回の文書監査だけではコードの現状や全CrashPointの実装・試験完了を再証明しない。
- 実装計画§2.1の「既にmainへ取り込まれた機能」は基準main時点の既存修正一覧。後続の機能追加や現在の実装状態の網羅表ではない。現行コードの有無・動作保証は対象pathのレビュー/テスト証跡で別途確認する。
- standalone release planの冒頭「現状（2026-12-17）」と後半の2026-12-18決定、ステージ進捗、2026-12-18以降のメモを時系列として分離。W1-1/W1-2、PERF-003、ROBUST-003、MEM-002、MoveSegmentBoundary、型/ABI/外部更新検知、release.yml等の「実装済み」は記録されたコミット時点の実装状態であり、現在のWindows実機受入完了を意味しない。
- WebView2について、インストール時のbootstrapperはRuntime未導入PCで通信を要し、Runtime同梱はしないという決定を確認。アプリ本体のno-network方針とインストーラがRuntime取得を行う条件を混同しない。完全オフラインPCでは別途オフラインRuntimeの用意が必要という制約を維持。
- 署名について、証明書をプロジェクト側で用意しないという決定と、利用者がSecretsを設定した場合に署名できるworkflow実装を区別。署名対応の実装を署名済み配布物の存在とみなさない。
- Release workflowの実装、ASR_REPO_TOKEN依存、ASR bundleの版固定、ZIP/NSIS成果物生成、実際のRelease run、Windows実機でのインストール/起動/ASR DLLロードは別ゲート。既存RES-P3-100の「R-01実装済み・実Release run未検証」区分およびBatch86のREV-009/010/011の証拠境界と整合。
- Windows実機、長時間録音、disk-full、強制終了/recovery、IME/selection/Undo、配布DLL ABI、ネットワークドライブ/外部更新検知などは、文書内の過去Linux e2e/CIやコード実装だけでは完了にできない。既存device acceptance/VERIFYゲートへ残す。

### Pass 3: adversarial / contradiction / false-positive
- Claude引継ぎ書の「実装前の引継ぎ」「W0〜W12未実施」表示は作成日2026-12-10の履歴状態。後続R22〜R30 progress文書が別に存在し、Batch85/87でその時系列を照合済みのため、現行の未実装を示す独立findingとして再起票しない。文書の歴史的性格を明記したまま保持する。
- R22〜R30実装計画§7の未完了チェックは同計画作成時のスナップショット。後続進捗台帳を正本として扱い、チェック欄だけを根拠に現行残件や完了を断定しない。
- standalone planのW3-5「証明書は利用者判断」と後続ステージ9の任意証明書Secrets対応は両立する。プロジェクトが証明書を提供しないことと、任意設定で署名可能な実装は別の事実。
- standalone planの「外部送信なし」とWebView2 bootstrapperの通信は、アプリ本体とインストーラ/Runtime provisioningの対象境界が明記されているため、現状の文面だけで矛盾とは判定しない。ただし利用者向け配布説明ではRuntime未導入時に通信が必要なことを明示し続ける。
- standalone planのRelease CI実装済みと初回Release run/ASR_REPO_TOKEN/実機検証の残件は別の段階として記載されている。workflowの存在を実成果物生成・実インストール・実ASR動作の証明に読み替えない。
- 3文書は日付・対象SHAのある履歴計画として扱う。後続資料と併読すれば状態の違いを説明でき、新規独立P0/P1/P2/P3は確認しなかった。既存RES-P3-100等の重複起票なし。

### Batch 88 判定
| 文書 | 判定 | 留意点 |
|---|---|---|
| R22〜R30 Claude implementation handoff | 210行3-pass | 2026-12-10時点の実装前引継ぎ。後続progress/RESを正本とする |
| R22〜R30 implementation execution plan | 284行3-pass | 要求/依存/受入条件の計画資料。§7チェックを現行状態へ継承しない |
| standalone release plan | 130行3-pass | 2026-12-17以降の時系列追記を分離。Release/Windows実機の証拠境界を維持 |
| 新規P0/P1/P2/P3 | なし | RES-P3-100等と重複する再起票なし |

### Phase 0 path coverage update
- Batch88で上記3 docs pathsをbaseline blob SHA付きで明示し、計624行を3-pass対象として記録。
- 計画書のBatch対象欄を機械的に抽出した保守的な照合では、Batch 87までの明示的対象122 unique pathsにBatch88の3 pathsを加え、125 unique paths。docsは97件中53件が明示的対象に対応し、44件が未照合のまま。これは過去の機能別レビューや対象欄以外に記載されたpathをレビュー済みに推定しない保守的な値であり、全体coverage確定値ではない。
- docs未照合候補にはADR/基本仕様/acceptance・fault ledger・distribution/device acceptance・performance/POC JSON・UI比較画像/設計・UX計画等が残る。過去Batchに明示的対象外で読まれた文書は、対象pathと3-pass証跡が計画書へ明記されているかを個別に再確認してから分類する。
- docs以外のbaseline pathは依然として大部分が個別対象欄へ対応付いていない。apps/desktop、crates、packages、tools、.github、locales、root、tests/fixtures/config/generated/binary/assetsの947-path 1:1 coverage ledgerを継続する。
- Pen資産・PNG比較画像の視覚/レイヤー/asset参照検査も未完了。テキスト文書のレビュー済みを画像資産の検査済みとは扱わない。
- **未検査領域は残存。全コードレビュー完了とは報告しない。** 次Batchでは未照合docsのうちUI/設計/受入・障害注入文書を優先し、並行して非docsのpath-level coverage mappingを進める。

**結論:** Batch88は3文書・計624行を3-pass静的レビュー。新規P0/P1/P2/P3なし。コード修正なし、テスト/CI/Release/実機再実行なし、mainマージなし。

## Batch 89: UI/pen整合・UI仕様ギャップ・機能UX実装計画の3-pass再監査（2027-01-02）

### 対象（baseline `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232`）
- `docs/ui-pen-alignment.md`（197行、blob `0ffa69df4cfa40c98845ab66e35c8cdf195e0774`）
- `docs/ui-spec-gap-refactor-2026-12-16.md`（156行、blob `83f5206f9211498262812daab678d72e4278ef3f`）
- `docs/ux-feature-implementation-plan.md`（279行、blob `912f734cac866ba67901cfeef962c989d508707f`）
- 合計632行。各文書のbaseline全文を対象に、Batch 84〜88の既存RES、後続文書内の追記、UI仕様の更新履歴と照合。ソースコード、テスト、CI、実機は今回実行していない。

### Pass 1: 要求・責務・記載範囲
- UI/pen整合文書: Command/CoreEventの配線主張、APP-01〜17の画面差分、未対応一覧、WorkspaceShell/辞書ライブラリ、2026-12-17以降のv5.12〜v5.19追記、本文レイアウト修正を確認。特に「未対応」欄と後続追記を別の時点の記述として抽出。
- UI仕様ギャップ文書: G1〜G13、D1〜D4の決定、R1〜R8、仕様改訂一覧、2026-12-16対応結果、v2.10編集支援追補を確認。R7の設定パネルfocus trapと、一般モーダルのfocus管理を同一実装とみなさず、対象コンポーネントの範囲を分離。
- UX実装計画: UX-01〜17の要求・優先度・受入条件、必須不変条件、CI投入前ゲート、2026-12-11 main状態表、UX各第1段、A1〜A5/B1〜B3/C1〜C6/D1〜D3の追補を確認。実装記録・Mock試験・実機受入の証拠区分を抽出。

### Pass 2: 後続記録・時系列照合
- UI/pen整合文書の冒頭「未対応」欄は2026-12-10時点の一覧を基礎にしている一方、同一文書後半には2027-01-01のv5.19まで追記されている。APP-09の2段取り込み画面はUX実装計画のUX-08で実装済みの記録があり、APP-13辞書カテゴリとAPP-14ショートカットもUX-12/UX-11の実装記録および後続の画面更新と整合しない。従って冒頭一覧を現行未対応一覧として読むことはできない。APP-05キャレット状態、APP-02時間アンカー、APP-12試聴等は別途現行仕様・コードを確認しない限り未解決と断定しない。
- UI仕様ギャップ文書はD1〜D4の決定後、R1〜R8と仕様改訂を完了したと明記し、残りをG12 pen.dev frame更新に限定。UI/pen整合文書の「旧レイアウトのpen frameのみ残る」と整合する。R7の設定パネル内focus trap完了は、既存RES-P2-030の汎用aria-modal dialog focus escape（対象は一般ダイアログ）を解消した証拠にはならない。既存RESを重複起票しない。
- UX実装計画のUX-14第1段にある「実アプリCoreはlimitedByMemoryを常に空、FeatureStates未送信」という観察は、同文書後段のA1にあるEngineFactory::features、resources、set_features、memory-based gatingの実装記録と時間的に競合する。第1段時点の観察としては保持できるが、A1後も現行状態として有効な記述ではない。既存RES-P3-092（OfflineEngineStateの遷移/表示）とは対象が異なるため、同RESでA1のFeatureStates送信まで解決済みと推定もしない。
- UX実装計画の基準仕様v3.14・基準commit 05f2237・2026-12-11 main表は当時のスナップショットとして扱う。現在のmain/基準仕様を示す値に読み替えず、後続の仕様・RES・実装記録を優先する。
- UI仕様ギャップ文書のR1〜R8完了表は実装記録であり、現在の全画面・全OSでのアクセシビリティ、長大リスト性能、実機レイアウトを再検証した証拠ではない。過去Mock/Playwright記録も今回再実行していない。

### Pass 3: adversarial / contradiction / false-positive
- UI/pen整合文書の「未対応」欄と後続追記は、同一文書内に異なる時点の状態が併存しており、現行の未対応表としては誤読を誘う。APP-09/13/14の古い未対応表示を現行課題として再起票せず、冒頭一覧に「2026-12-10時点の履歴」と明示し、後続更新で閉じた項目を反映する必要がある。これを **RES-P3-101** とする。
- UX実装計画UX-14のCore状態に関する第1段の観察は後続A1の同一文書内記録で更新されている。履歴として残すこと自体は誤りでないが、現行状態と読めるため「A1で更新済み、以後は後続RES/実装を参照」と明示する必要がある。これを **RES-P3-102** とする。RES-P3-092とは対象・結論が異なり、重複ではない。
- UI仕様ギャップ文書のG12以外のR1〜R8完了は、同文書内の決定・対応結果・v2.10追補と矛盾しない。汎用dialog focus issueを設定パネルのfocus trap完了で解消扱いにしない。
- UI/pen整合文書に記載された2027-01-02のWebKitGTK/Chromium挙動修正は、利用者報告と文書記載として記録されているが、今回のレビューでは再現・実機確認していない。完了した検証結果へ昇格させない。
- 3文書の記述から新規独立P0/P1/P2のコード不具合は確定しなかった。既存RES-P2-030/P3-092等を重複起票しない。今回の新規は文書の時点表示・状態整合に関するP3のみ。

### Batch 89 判定
| 文書 | 判定 | 留意点 |
|---|---|---|
| UI/pen alignment | 197行3-pass | 冒頭の未対応一覧は後続v5.12〜v5.19追記と時点が混在。RES-P3-101 |
| UI spec gap/refactor | 156行3-pass | D1〜D4/R1〜R8完了とG12残件を照合。一般dialog focus issueとは分離 |
| UX feature implementation plan | 279行3-pass | UX-14第1段観察は後段A1で更新。RES-P3-102 |
| 新規P0/P1/P2 | なし | ソース再検証なし。既存RESとの重複回避 |
| 新規P3 | RES-P3-101、RES-P3-102 | 文書の時点・状態表示の整合性 |

### Phase 0 path coverage update
- Batch89で上記3 docs pathsをbaseline blob SHA付きで明示し、計632行を3-pass対象として記録。
- Batch88までの保守的な明示対象125 unique pathsに3 pathsを加え、**128 unique paths**。docsは97件中**56件**が明示的対象に対応し、**41件**が未照合。これは対象欄の明示pathを重複排除した保守値であり、全体coverageの確定値ではない。
- 非docs 850 pathsのpath-level 3-pass証跡は未完成。過去の機能別レビューをpath単位へ対応付け、source/test/config/fixture/generated/binary/assetsを区分する必要がある。
- Pen資産2件の全画面・全レイヤー・asset参照検査、PNG比較画像4件の視覚検査、assets placeholderの扱いは未完了。
- **未検査領域は残存。全コードレビュー完了とは報告しない。** 次Batchではdocsの残りを続けるだけでなく、非docs 850 pathsのcoverage ledger再構成と、UI/設計画像資産の検査モードを明示して進める。

**結論:** Batch89は3文書・計632行を3-pass静的レビュー。新規P0/P1/P2なし、新規P3-101/102。コード修正なし、テスト/CI/実機再実行なし、mainマージなし。

## Batch 90: GitHub Actions / Dependabot pipelineの3-passコード・設定レビュー（2027-01-02）

### 対象（baseline 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232）
- .github/dependabot.yml（blob 2136c8e18cf5f7eac0680669fe593c55ce9d7b66）
- .github/workflows/ci.yml（blob 222b89f10c9a1dfc46ad88bfd1922e8bd6c59625）
- .github/workflows/docs.yml（blob e269e44bb43e422d9447ee1525ecaa25ae47b72d）
- .github/workflows/stress.yml（blob f4085e47a04214ec084701a05b96bb9c63ede38d）
- .github/workflows/trial.yml（blob af149295f0b41b54754a298474e433860cedcdd8）
- 合計5ファイル。baseline全文を3-passで確認。GitHub-hosted runnerでの実行、workflow_dispatch、cron、成果物の生成/取得、実Windowsウィンドウ検査は今回実行していない。

### Pass 1: trigger / permission / job / stepの網羅
- Dependabot: github-actions ecosystemのみ、root directory、weekly、dependencies/ci labels。Cargo/npmの依存更新をこの設定が直接管理するわけではないことを確認。
- CI: push対象main/claude/**、PR全ブランチ、design/**とMarkdownを除外。contents:read、Windows/Linux Rust matrix、Linux native deps、fmt、Windows PowerShell parser、Linux no-network静的検査、Clippy、Windows SMB share、workspace tests、Windows共有フォルダー試験、Frontend pnpm install/version/notices/shell syntax/messages/typecheck/test/buildを列挙。
- Docs: Markdown、check-docs、tools/package、docs workflow自身のpush/PR path filter。相対リンク検査とASR bundle parser testの2ステップで、通常Rust/Frontend CIとは別ワークフロー。
- Stress: daily scheduleとmanual dispatch、Windows/Linux matrix、60分timeout、DESKTOP_ASR_STRESS倍率、イベントpump/audio persistence/app-coreの固定試験、反復fault test、失敗時ログartifact uploadを確認。
- Trial: 特定claude branchesのpushのみ、docs/designを除外、concurrency cancel-in-progress、Windows build、exe/ps1/trial.json収集、30日artifact、別Windows jobで同一run artifactをdownloadしてwindow-check、常時artifact uploadを確認。

### Pass 2: 制御フロー・証拠境界・依存関係
- CIのMarkdown/design除外はDocs workflowが別に拾う設計。package tools変更はCI path-ignoreに該当しないためCIも対象となる。Docs workflowの成功だけではRust/Frontendのビルド・テストを証明しない。
- CIのLinux apt source調整はrunner上の一時環境に限定され、Windows側はPowerShell script parserとSMB共有テストを実施する。SMB試験用環境変数はWindows job内で設定される。Linux no-network checkerとWindows PowerShell parse checkは異なるOS/目的のゲートであり代替関係ではない。
- Stressは通常CIと別schedule/manual workflow。固定試験に加えてroundごとのfault filtersを実行し、各cargo test出力に1件以上のpassed testがあることをgrepで検証する。これはフィルタの空振りを防ぐが、個々のfault pointの完全な網羅やOS電源断相当の保証ではない。既存P2-036のpanic unwindとOS killの区別を維持する。
- Stress artifactはfailure()時のみuploadされるため、成功runの詳細ログがartifactとして必ず保存される設計ではない。成功runのjob log自体はGitHub runに残る。これを故障注入試験未実施の証拠と誤認しない。
- Trial artifactのsha256は生成exeのハッシュをtrial.jsonへ記録するもの。Trial workflow内でダウンロード後のhash照合やRelease署名・配布物検証を行うものではない。window jobは同一runのartifactを取得してGUI window checkを行う。Trial成功はRelease ZIP/MSI/NSIS、ASR bundle、実機音声認識の受入完了を意味しない（既存RES-P3-100の境界を維持）。
- Dependabotはgithub-actionsのみを対象とする。Rust crate/npm依存更新がこの設定だけで週次自動更新されると解釈しない。

### Pass 3: adversarial / false-positive / operational risk
- Stressのworkflow_dispatch input scaleはdescription/defaultのみで、数値型・最小/最大・許容範囲の検証がない。値は反復回数に直接使われ、job timeoutは60分。誤入力または過大値により、固定試験が成功しても反復部がtimeoutし、意図した反復数の完遂ができない。手動起動時の運用安全性として上限（例: 1〜適切な最大値）と数値検証を追加すべき。これを RES-P3-103 とする。GitHub workflow_dispatchを実行できる権限を持つ利用者による操作であり、外部未認証からの脆弱性とは判定しない。
- Stress workflowのtimeout 60分は無制限実行を防ぐが、scale入力の不正/過大値を早期に説明的エラーとして拒否する機能ではない。seqに非数値が渡れば失敗する可能性があるため、入力値を明示的に検証してからloopへ渡すのが望ましい。
- CI workflowのpush branch filterがmain/claude/**に限定される点は、PR workflowが別に定義されているため、通常のPR検証を欠くとは断定しない。直接pushでその他branchをCI対象外にする意図と整合。
- Trial workflowのbranch限定は試用配布対象を限定する設計。branch名の固定が将来の作業ブランチ変更でworkflow未起動を招く可能性はあるが、現時点で意図と異なる実行漏れの証拠はないためfindingにしない。
- CI/Docs/Stress/Trialいずれも今回の実行結果は未確認。workflow YAMLの静的レビューを成功run、branch protection設定、実機受入の証明に読み替えない。
- actionはcommit SHA pinningされていることを確認。コメント上のバージョン表記とSHAの実際のrelease対応は今回ネットワーク検証していないため、コメントだけで最新版/安全性を断定しない。
- 新規P0/P1/P2はなし。新規P3-103のみ。既存RES-P3-100、P2-036を再起票しない。

### Batch 90 判定
| 対象 | 判定 | 留意点 |
|---|---|---|
| .github/dependabot.yml | 3-pass | github-actions ecosystemのみ |
| .github/workflows/ci.yml | 3-pass | Rust/Frontend/Windows/Linux各ゲートを静的確認。未実行 |
| .github/workflows/docs.yml | 3-pass | Markdown/package docs gate。通常CIの代替ではない |
| .github/workflows/stress.yml | 3-pass | manual scaleに範囲/数値検証なし。RES-P3-103 |
| .github/workflows/trial.yml | 3-pass | Trial artifact/window checkとRelease acceptanceを分離 |
| 新規P0/P1/P2 | なし | workflow実行・実機の証拠なし |
| 新規P3 | RES-P3-103 | Stress manual scaleの入力検証不足 |

### Phase 0 path coverage update
- Batch90で上記5パスをbaseline blob SHA付きで3-pass対象に追加。Batch89までの128 unique pathsに単純加算した最大133 unique paths。ただし既存の過去Batch対象欄との完全な機械的重複排除を再実行するまでは暫定値とする。
- baseline treeは947 blobs、うちdocs 97、非docs 850、tree.truncated=falseを再確認。Batch90対象は非docsの5 workflow/config paths。
- 非docs未照合は、前回の保守的な754件から単純に5件減る見込みだが、path-level ledgerの正規化・過去Batchとの重複排除後に確定する。未照合候補には引き続きapps/desktop、crates、packages、tools、root、fixtures、locales、assetsが多数残る。
- **未検査領域は残存。全コードレビュー完了とは報告しない。** 次BatchではRust/TypeScriptの実装ファイルをpath単位で選び、関連テストも同じ3-pass対象として明示する。コードとテストの組を優先し、基準blob SHAと対象範囲を記録する。

**結論:** Batch90は5 workflow/config filesを3-pass静的レビュー。新規P0/P1/P2なし、新規P3-103。コード修正なし、workflow実行なし、テスト/CI/実機再実行なし、mainマージなし。


### Batch 90追記: 947-path対象欄の再照合（旧暫定カウント訂正）
- Batch 89以前の「128 unique paths」「docs 56/97」「非docs未照合754」およびBatch90本文の「最大133」「754から5減」は、過去Batch対象欄の全件再照合前の暫定値であり、正規化後のcoverage値としては使用しない。
- baseline recursive tree（947 blobs、docs 97 / non-docs 850、truncated=false）に対し、全Batchの「### 対象」節からbaseline treeの実在pathを完全path境界で照合した結果、**426 unique paths**が明示的対象に一致。内訳はdocs **70/97**、non-docs **356/850**。未照合はdocs **27**、non-docs **494**。
- これは計画書の対象節にパス名が現れることの機械的照合であり、3-pass証跡の品質・対象範囲の十分性を自動保証するものではない。個別Batchにおける対象SHA、全文/範囲、3-pass記録を引き続き確認する。曖昧なディレクトリ名・glob・文中の参照だけではcoverageへ算入しない運用を維持する。
- Batch90の5 workflow/config pathsは上記426 pathsに含まれている。今回の追加で新規unique pathが5増えたと単純加算しない。
- 旧カウントを使った過去のBatch報告は当時の保守的な進捗報告として保持するが、今後の全体進捗・完了判定は本追記の再照合値を基準にする。未検査/未証跡領域はなお521 paths（docs 27 + non-docs 494）相当残る。さらに対象範囲/3-pass記録の妥当性確認も必要であり、全域完了ではない。


## Batch 91: Editor state / SaveBanner / change history CSV / grapheme offsetsの3-pass実装レビュー（2027-01-02）

### 対象（baseline `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232`）
- `apps/desktop/src/app/editorState.ts`（84行、blob `8e8877822fbde3fe19e1f6bd230aa083f517e603`）
- `apps/desktop/src/app/editorState.test.ts`（145行、blob `f30a4fb5f87a4ddfdd4bf4f89648a26b755f6362`）
- `apps/desktop/src/app/SaveBanner.tsx`（86行、blob `f26e05822a8d1841cb194011ad9c9f9765436ff7`）
- `apps/desktop/src/app/changeHistory.ts`（56行、blob `5cbd2086a58661d274a4609c527a6f8c59f2b23b`）
- `apps/desktop/src/app/changeHistory.test.ts`（59行、blob `280bab48bc2cf548c4bf1722f713df3fda336aec`）
- `apps/desktop/src/app/csvSafety.ts`（9行、blob `c57168b7dbefc4c4601e055dedda6aeed7835ab1`）
- `apps/desktop/src/app/csvSafety.test.ts`（20行、blob `9be8863d38eb207e7cef91cafa3bda0a4dfad0e9`）
- `apps/desktop/src/app/EditorStatus.tsx`（119行、blob `5ca22d913a00fea345c222b1a6383427b4c5bd0e`）
- `apps/desktop/src/app/textOffsets.ts`（73行、blob `b26d03153c640a7fd555fc5b1a01bb1a29b65324`）
- `apps/desktop/src/app/textOffsets.test.ts`（51行、blob `0fffef5dcc38aa8b98d2ade559d6baa786ce5a28`）
- 合計10ファイル、702行。全ファイルbaseline全文を確認。関連呼出元としてMainEditor.tsxのPlayingHighlight配置とTranscript描画部分をspot-checkしたが、MainEditor.tsx全体はBatch91の対象に含めない。

### Pass 1: API / state transition / invariants
- editorStateLabelの優先順位（saving > recording > locked > editing > playing/idle）、transcriptTitleのsaving表示、nextSaveBannerのsaving/saved/failed遷移、失敗理由の後着、同一失敗の再通知抑制を確認。対応テストは優先順位の代表ケースと保存状態遷移、失敗通知ケースをカバー。
- SaveBanner hookはStatusViewからstate/lastSavedAt/failure.messageを抽出し、effectで純粋関数へ遷移を委譲。savedだけFADE_AFTER_MSで閉じ、failedは利用者が閉じるまで保持する。timer cleanupあり。
- csvCellは先頭空白/制御文字後の= + - @をアポストロフィで文字列化し、CSV quote/double-quoteを適用。change history CSVはBOM、CRLF、ヘッダ、1 segment/row、omitted row、null before/afterの空欄を確認。
- diffMiddleはIntl.Segmenterによるgrapheme cluster配列で共通prefix/suffixを除去。textOffsetsはDOM UTF-16 offsetとgrapheme offsetを分離し、クラスタ内部のoffsetをnullにする。負値/範囲外のclamp挙動も確認。

### Pass 2: 呼出元・データ契約・テスト照合
- SaveBanner.tsxはuseRefに直前snapshotを保持し、state/lastSavedAt/failure.messageの変更時にnextSaveBannerを呼ぶ。React effect内で前snapshotを更新するため、後続通知の比較基準が保存される。saving timerは存在せず、savedだけ共通fade timerで閉じる。現状の実装意図とテストは整合。
- changeHistory.tsはcsvSafety.csvCellを全セルに適用しており、author/label/segmentId/before/after/omittedの各入力に同一のformula-injection対策とCSV quotingが通る。toChangeCsvのテストはBOM/ヘッダ、quote/newline、authorと本文の数式文字列、omitted rowを確認。日時はISO文字列をJS Dateとして解釈しローカル時刻表示、invalid dateは原文へfallbackする。
- diffMiddleのsuffixはbefore側のgrapheme配列から返すが、共通suffixは同一cluster列であるためafter側と値は同一。empty string、完全一致、emoji ZWJ familyのテストを確認。
- textOffsetsはIntl.Segmenterをモジュール初期化時に生成。graphemeOffsetFromCodeUnitはcode-unit offsetを整数化/clampし、clusterの途中を拒否。graphemeSlice/codeUnitFromGraphemeはgraphemesを再生成するため反復呼び出し時の割当てはあるが、正確性上の欠陥とは判定しない。
- EditorStatus.PlayingHighlightはactive時にplaybackPositionからsegmentAtでidを求め、CSS.escapeしたdata-segment selectorにdata-playingを付与し、cleanupで除去する。MainEditorからstore/segments/playingを渡している。effect dependencyは[id]のみでsegments配列/本文DOM世代を含まない。
- editorStateLabelのテストは日本語表示値と優先順位を検証。SaveBannerの表示コンポーネント自体のDOM/ARIA/timer integration testは今回の対象に見当たらず、純粋遷移関数テストとは証拠レベルを分ける。EditorStatus.PlayingHighlightのDOM差し替え回帰テストも今回の対象ファイルには存在しない。

### Pass 3: adversarial / stale DOM / boundary / false-positive
- **RES-P3-104**: EditorStatus.tsxのPlayingHighlight effectは依存配列が[id]のみ。playback中に同じsegment idのままTranscript本文が編集・再描画され、対象data-segment DOM nodeが置換されると、effectは再実行されず新nodeにdata-playingが付かない。旧nodeへのcleanupは旧nodeから属性を除去するだけで、新nodeを探索し直さない。MainEditorはPlayingHighlightをTranscriptと同じ画面ツリーで描画し、segments配列もpropsとして渡すため、同一id維持の本文更新で発生し得る。キャレットや再生位置のデータ破損ではなく、再生中発話ハイライトが消えるUI表示不整合としてP3。依存にsegments/DOM更新世代を加える、またはReact ref/callbackによるDOM lifecycle追従と回帰テストが必要。今回再現テストは実行していない。
- editorStateLabelはsavingがrecording/locked/editingより優先されるため、複合状態時に保存中を表示する。現行テストの代表ケースと整合し、矛盾なし。
- nextSaveBannerのfailed再通知抑制はprevious.state failedかつcurrent nullまたは同じfailed reasonの時に同じバナーを再表示しない設計。saving描画がReact batchingで省略された場合、同一reasonの新しい失敗を識別できない可能性はあるが、state transition/lastSavedAt/failure idの契約が提示対象にないため新規findingにしない。実際に同一reason連続失敗で保存状態がsavingを経由しないか、StatusView producer側の保証を別途確認すべき確認事項として留保。
- csvCellの正規表現はBOMを含むJS whitespace、ASCII C0 control、spaceをformula marker前に許容し、テストにもBOM/tab/CR/spaceを含む。CSV quotingもformula prefix付与後に行われる。現時点で明白な回避経路は確認できず。
- csvCell/CSV exportは入力文字列全体を処理するため大きな履歴で出力メモリが増えるが、履歴上限/呼出側のページング契約を今回の対象だけで確定できないためfindingにしない。
- textOffsetsのcodeUnitFromGraphemeはoffsetをsliceへ渡す仕様（負値は末尾基準）であり、呼出元が非負/有効範囲を保証するかは各編集操作の責務。graphemeOffsetFromCodeUnitはNaNならnullに落ち、負値/大値はclampされる。新規の型安全性問題は確定しない。
- 新規P0/P1/P2なし。新規P3-104のみ。既存のgrapheme/UTF-16関連RES-P3-065/066、CSV関連RES-P3-069と重複しない（本findingはDOM lifecycleによるplayback highlightのstale node）。

### Batch 91 判定
| 対象 | 判定 | 留意点 |
|---|---|---|
| editorState.ts + test | 3-pass | 優先順位/保存バナー遷移の純粋関数 |
| SaveBanner.tsx | 3-pass | status snapshot/effect/timer lifecycle |
| changeHistory.ts + test | 3-pass | CSV export、diff、grapheme境界 |
| csvSafety.ts + test | 3-pass | formula injectionとCSV quoting |
| EditorStatus.tsx | 3-pass | PlayingHighlightのstale DOM依存を検出、RES-P3-104 |
| textOffsets.ts + test | 3-pass | UTF-16/grapheme境界 |
| 新規P0/P1/P2 | なし | 今回の対象範囲内で未確定 |
| 新規P3 | RES-P3-104 | playback highlightが同一IDのDOM置換に追従しない |

### Phase 0 path coverage update
- Batch91の10 pathをbaseline blob SHA付きで明示。947-path baselineとの再照合で、計画書の全Batch対象節をbaseline treeと完全path境界で再照合した結果、unique pathは**435/947**。内訳はdocs 70/97、non-docs 365/850、未照合docs 27・non-docs 485（計512）。今回の10 pathのうち1 pathは過去の対象節にも既出であり、新規uniqueは9件。
- Batch91はapps/desktop/src/appの10ファイル。MainEditor.tsxは関連呼出元としてspot-checkしただけで、3-pass対象・coverageには加算しない。
- 3-passは静的レビュー。Vitest、frontend typecheck/build、実機再生中編集シナリオは実行していない。
- **未検査/未証跡領域は残存。全域完了とは報告しない。** 次Batchは同じapp配下の未照合ファイルから、編集/選択/履歴・保存・Timelineの関連実装とテストを小ブロックで続ける。

**結論:** Batch91は10ファイル・702行を3-pass静的レビュー。新規P0/P1/P2なし、新規P3-104。コード修正なし、テスト/CI/実機再生検証なし、mainマージなし。


## Batch 92: selection / find-replace / timeline / undo-caret testsの3-passレビュー（2027-01-02）

### 対象（baseline `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232`）
- `apps/desktop/src/app/documentSelection.test.ts`（184行、blob `2a44a5d3d84ff04b7b8ec180cda56e18726091e4`）
- `apps/desktop/src/app/findInText.test.ts`（76行、blob `ee666d113472a6962fb1f772f202f786475a9b2a`）
- `apps/desktop/src/app/replaceText.test.ts`（54行、blob `7c4e1a1f3adb0cfa460a1b6e00dd82a1bdd6d75b`）
- `apps/desktop/src/app/timelineEdit.test.ts`（76行、blob `f8ff055e70fe86d1e0995600ca63d1b3b540ab2d`）
- `apps/desktop/src/app/timelineView.test.ts`（392行、blob `27e950b87da456fe7f9e0bb7487ecade3323dbfc`）
- `apps/desktop/src/app/undoCarets.ts`（32行、blob `bf5887b7e52871d193d5fd5119b626c300bf3bc7`）
- `apps/desktop/src/app/undoCarets.test.ts`（31行、blob `eda396a7289922865a3fe5ff35a5ca0de954f97a`）
- 合計7ファイル、845行。全対象ファイルをbaseline refから取得。documentSelection / find / replace / timelineの実装本体は過去Batchの対象節に既出であり、今回は新規レビュー対象に加算せず、テストと実装契約の照合に限って参照。undoCarets.tsは今回初めて明示的3-pass対象とした。
- 呼出元の `apps/desktop/src/app/bodyEditing.ts` と `apps/desktop/src/components/Transcript.tsx` はUndoCaretの保存・復元経路を追跡するため必要箇所を確認したが、今回の3-pass対象ではない。

### Pass 1: テスト意図・仕様境界・実装契約
- documentSelection tests: 文書順に正規化する複数Segment選択、UTF-16からgrapheme offsetへの変換、grapheme途中/未知ID/空選択の拒否、paragraph breakのbefore/after意味、複数行挿入、IME中の構造編集抑止、端での発話移動を確認。
- findInText tests: 全角/半角・大文字/小文字fold、空query、発話ごとのUTF-16範囲、段落内Segment境界をまたぐ一致、段落境界をまたがないこと、キャレット起点の前後移動とwrapを確認。
- replaceText tests: 複数一致を同一Segment内で後方から編集すること、grapheme offsetへの変換、空置換をdeleteへ変換、跨Segment一致を先頭replace＋後続deleteに分解、空になるSegment判定を確認。
- timelineEdit tests: Shift caret anchor、segment/chunk/gapの境界、chunk端とinner boundaryのgrip範囲、未知ID、切り出し範囲のclampを確認。
- timelineView tests: zoom保存/範囲、tick spacing/format、speaker lane/color、visibleRange、時間↔座標、boundary key/action、chunk/segment boundary制約、再生follow、segment scroll、録音時刻、overlap laneを確認。
- undoCarets: 最大50件のFIFO保持、文書スナップショット一致（id/text/start/end）、直近一致を検索し、一致位置以降を消費して一度だけselectionを返す設計を確認。bodyEditingのExtractChunk/JoinIntoChunk/ReRecognizeSelection後の記録とUndo復元、Transcriptのboundary focus前記録・forget経路を追跡。

### Pass 2: adversarial / 境界値 / 回帰テストの十分性
- documentSelection: reverse drag、同一Segment内のparagraph break前後、空文字/複数行、発話横断、ZWJ family emoji、IME keyCode 229を確認。テストhelperはparagraph-mark編集をmock textOpsへ適用し、代表ケースの結果を検証するが、Core実装やDOM Selection APIの統合試験ではない。
- findInText: Segmentをまたぐ一致はrest partsへ分割し、画面上のspace挿入と段落境界の扱いをテスト。limit=5000の上限、異常なlimit、Unicode case-foldで長さが変化する文字、検索結果大量時の性能は今回のテストに含まれない。実装foldは長さが変わるlowercase変換を元文字へ戻すため位置対応を維持する契約を参照。
- replaceText: grapheme途中の一致を除外する契約、複数Segmentへの置換順、空Segment警告を照合。重複/任意順で与えられた外部TextMatch配列や、検索後に本文が変化したstale matchはテスト対象外。現行呼出契約はfindMatchesの非重複・出現順結果を前提とするため、この不足だけではfindingにしない。
- timelineView: テスト入力は時間順/開始順に整列された配列が中心。文書順と時刻順が異なる非単調入力を対象にしたテストは見当たらず、visibleRange/segmentAtTime/startedIndex/followTarget/bandLanesの時間順前提は既存RES-P2-024のテスト不足と整合。重複起票せず、同RESの未解決証拠として扱う。
- undoCarets: テストは同一内容・境界違いの不一致、構造境界を含む一致、連続Undo、1回限りの復元を確認。LIMIT=50超過、同一スナップショットの重複、入力配列/Segment objectの後続mutate、同一内容でID順だけが変わるケースは直接テストされていない。実際の保存箇所ではDocumentView.segmentsをスナップショットとして保持する。immutability契約を今回の参照範囲だけで確定できず、mutationによる実害は断定しない。
- undoCarets.takeCaretはfindLastIndexで最後に記録された同一状態を選び、splice(index)でその項目と新しい項目を消費する。Undoが履歴を逆順にたどる用途と整合し、既存テストの連続復元とも一致。選択復元失敗時の代替changedPoint経路もbodyEditingで確認。
- 新規findingなし。テスト未実施のため、ここでの判定はテストコードと実装静的読解のレビューであり、実行成功の主張ではない。

### Pass 3: cross-file / false-positive / known issue重複確認
- selection → TextOp → backend mock testの対応、findMatches → matchParts → replaceOpsのUTF-16/grapheme変換、timelineEdit → timelineViewのboundary共有、UndoCaret保存 → waitDocument後のtakeCaret復元を追跡。
- documentSelection.testの跨Segmentケースは選択範囲/ops列を確認するが、Coreへの実送信・Undo transaction境界・実ブラウザIMEの振る舞いは証明しない。これらをテスト済みと誤認しない。
- findInText.testのfoldテストはASCII英数字の全角半角・大小文字に限定。一般UnicodeのNFKC/locale casefoldを仕様として保証するテストではない。実装コメントも全角英数記号とlowercaseの長さ保持変換に限定しており、現行仕様からの欠陥とは判定しない。
- replaceTextの跨Segment置換テストは先頭部分だけを置換して残りを削除する実装契約を確認。後続Segmentが空になる場合の通知テストもあり、P2-011（user-created speaker deletion）等とは異なる領域。
- timelineView testsが時間順入力に偏る点はRES-P2-024（document orderとtime orderの不一致をTimeline binary searchが扱えない）に統合。新規P2/P3として再起票しない。timelineEditの境界clampテストはP2-024の非単調配列問題を解消しない。
- undoCaretsのsnapshot aliasingはDocumentViewがimmutable snapshotである場合は成立しない可能性があり、今回の証拠だけでバグ認定しない。将来、mutable配列を渡す呼出元が追加される場合はcopy/freezeまたは契約テストが必要。
- 新規P0/P1/P2/P3なし。既存RES-P2-024を再確認。既存RES-P2-021/023等のgrapheme/selection issuesとも同一原因ではない。
- Vitest/typecheck/build、実ブラウザIME、Undo/Redo実機操作、Timeline実機操作は実行していない。

### Batch 92 判定
| 対象 | 判定 | 留意点 |
|---|---|---|
| documentSelection.test.ts | 3-pass | paragraph mark / IME / cross-segment |
| findInText.test.ts | 3-pass | fold / cross-segment / caret navigation |
| replaceText.test.ts | 3-pass | grapheme / reverse-order / cross-segment replace |
| timelineEdit.test.ts | 3-pass | caret / gap / boundary grip |
| timelineView.test.ts | 3-pass | time-order assumptions; RES-P2-024 |
| undoCarets.ts + test | 3-pass | snapshot equality / FIFO / consume semantics |
| 新規P0/P1/P2/P3 | なし | RES-P2-024のテスト不足を再確認 |

### Phase 0 path coverage update
- Batch92で上記7 pathをbaseline blob SHA付きで明示。過去Batchの「### 対象」節との完全path境界照合に追加した結果、unique pathは**442/947**。内訳はdocs **70/97**、non-docs **372/850**、未照合docs **27**・non-docs **478**（計505）。
- 既存対象節に既出のdocumentSelection.ts / editorCommands.ts / editorCommands.test.ts / findInText.ts / replaceText.ts / timelineEdit.ts / timelineView.tsは再加算しない。今回の新規unique pathは7件。
- 3-passの静的レビューであり、Vitest、typecheck、build、実機・ブラウザ統合試験は未実施。対象節のpath照合だけでは、他の全ファイルの3-pass証跡を保証しない。
- **未検査/未証跡領域は残存。全域完了とは報告しない。** 次Batchではapp配下の未照合UI/編集hookと、crates/editing等のUndo/selection coreをpath単位で選び、実装と対応テストを分割レビューする。

**結論:** Batch92は7ファイル・845行を3-pass静的レビュー。新規findingなし。既存RES-P2-024の時間順前提とテスト不足を再確認。コード修正なし、テスト/CI/実機再検証なし、mainマージなし。


## Batch 93: body selection / caret lifecycle / IME proxy / name editing / editing crate manifestの3-passレビュー（2027-01-02）

### 対象（baseline `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232`）
- `apps/desktop/src/app/useBodySelection.ts`（192行、blob `5cde0edb7c07811bb87bad082a39f5e5a9ae6808`）
- `apps/desktop/src/app/useCaretKeeper.ts`（123行、blob `cf0034601967d45eca69c74074e1714298d19bbd`）
- `apps/desktop/src/app/useCaretOperation.ts`（151行、blob `f2b207fe205aa852ff1999f60ba206129a5b3901`）
- `apps/desktop/src/app/useNameEditing.ts`（99行、blob `6d5c8da6074ab75ff11aabbdd2bdacfaf3bc70ff`）
- `crates/editing/Cargo.toml`（20行、blob `dcb027a26e89720646603c779a0e2d60bfec68c8`）
- 合計5ファイル、585行。すべてbaseline refから取得し、過去の対象節には未掲載であることを確認。今回は新規unique path 5件。
- 関連契約の追跡として `heldOperation.ts`、`carriedCaret.ts`、`bodyCaret.ts`、`useCrossSelection.ts`、`useSelectionLoop.ts`、`useDocumentUpdates.ts` を参照。これらは過去Batchで対象節に既出のもの、または呼出関係を追うための限定参照であり、今回の新規coverageに加算しない。
- `crates/editing/src/{change,session,text_edit,undo}.rs` と対応testsは過去Batchの対象節に既出のため、実装本体の再レビューとして加算せず、Cargo manifestの依存/lint構成との整合を確認。

### Pass 1: 制御フロー・状態遷移・API契約
- useBodySelection: 文書離脱時のmodule-scope snapshot（segments/selection/scrollTop/visible）、再入場時のID重複による同一文書判定、carriedSelectionによる差し替え追従、selectionchange/focusout listener、lostHost回復、readOnly切替時の選択退避/復帰を追跡。
- useCaretKeeper: document capture listenerでmousedown/pointer/keyboard/focusout/changeを監視。ボタン/ラベル等のmousedown既定動作抑止、入力/slider/combobox除外、popup中のcaret復帰抑止、timeline cursor優先、MutationObserverでfocus target除去を検知し、lastSelectionをcarryして復元する経路を確認。
- useCaretOperation: heldOperationで構造操作とIME composition終了を待ち、hidden textareaへ入力を集約。成功/拒否/例外時のcaret復元、nameEdit遷移、改行文字の分割・挿入、IME確定時のonComposed、画面unmount時のComposition.endを追跡。
- useNameEditing: F2 nonce requestからparagraph特定、showSpeakers guard、Shift+Enter直後のparagraph/revision/back point保存、Escape相当revert時のrevision一致確認、閉じた後のrequestAnimationFrameによるfocus/caret復帰を確認。
- crates/editing/Cargo.toml: workspace edition/rust-version/license/publish/lintsを継承。messages/domain依存、test-support feature、rand dev-dependencyの宣言を確認。manifest単独では依存featureの実際の有効化/lock解決/target条件は保証しない。

### Pass 2: race / lifecycle / IME / stale state / resource safety
- useBodySelection: module-scope `left` は画面遷移をまたぐ保存領域で、cleanupで次のmountへ引き継ぐ。単一editor画面遷移を前提とする実装。複数editorが同時mountする構成ではsnapshotの上書き競合があり得るが、アプリ構成が単一mountであることを今回の対象だけで独立確認できないためfindingにしない。IDの偶然一致による別文書復元もID生成契約の確認が必要で断定しない。
- useCaretKeeper: pointerDown中のfocusoutはpointerup後に再評価し、pointercancelも同じ経路。timerはeffect cleanupでclear、MutationObserver/listenersはすべてdisconnect/remove。change handlerの0ms timeoutは独立してcancelされないが、同じtick内の遅延であり、unmount後にbringが実行される可能性はある。callbackはlatest refを参照し、bodyRef/holding/lastSelectionのcurrent値を読む。unmount後にDOM focusを奪う実害はこの静的証拠だけでは確定せず、findingにしない。
- useCaretOperation: heldOperationはop例外とcomposition wait例外を捕捉し、finallyでholding=false。画面unmount時はcomposition.endで待機を解放。proxy切断後のreturnでもheldOperationのfinallyが先に実行される。op Promise自体が永久pendingの場合のtimeout/cancelはないが、文書コマンドの完了契約に依存するため本ファイルだけで欠陥認定しない。
- proxyEvents: compositionend/input/keydown/blurの到着順が異なる場合の二重commitを、textareaを空にする呼出側とholding状態で抑制する。composition中に別focusへ移った際の確定文字保持、229/isComposing判定を確認。IME実機/各OS入力メソッドの順序は未検証。
- useNameEditing: F2 request effectはrequest identityを依存値とし、readOnly/showSpeakers変更を直接依存しない。request nonceの更新を前提とする設計で、同一request objectを保持したままreadOnlyだけ解除される経路があるかは呼出元依存。実際の再要求でrequestが更新される契約を今回の範囲で完全追跡できないためfindingにしない。revertはparagraphIdとdocRevisionの両方を照合し、別編集後の誤revertを抑制。
- Cargo manifest: workspace dependency feature/unification、randの必要性、MSRVとの依存crate互換性、Cargo.lockの解決結果はmanifest単独から断定しない。cargo metadata/check/testは実行していない。
- 新規findingなし。

### Pass 3: cross-file / false-positive / regression / coverage
- useBodySelection → carriedCaret → documentSelection/bodyCaretの位置変換を追跡。Segment replacement時に同じ文字位置へ運び、失われたhostはDOM再描画後に復帰。既存RES-P3-066のgrapheme vs surrogate point問題、RES-P3-076等のfocus restoration issuesと比較し、同一の確定欠陥は追加検出しなかった。
- useCaretKeeper → useBodySelection.lastSelection/carry/restore → useCrossSelectionの経路を照合。popupが開いている間は復元しないことでdialog focusを奪わず、timelineカーソルがある場合はtimelineを優先する。RES-P2-030（modal focus trap）、RES-P3-076（汎用modal opener復帰）、RES-P3-078/079（個別popover/notice focus）を解決済みと誤認しない。
- useCaretOperation → heldOperation/Composition/proxyEvents → useNameEditingのnameOpening/takeTyped連携を追跡。IME確定文字と構造操作の入力順序を静的に確認したが、OS別IME、長時間変換、unmount、拒否/遅延を含むE2Eは未実施。
- useNameEditingのShift+Enter revertはdocRevision guardにより別操作後の取り消しを避ける。name editorの実DOM focus/keyboard動作は別UIコンポーネントに依存し、今回のhook静的レビューだけでは保証しない。
- crates/editing Cargo manifestは実装とテストが同crate内にある構成を確認。Rustコードの全パスレビューを今回再実施したものではない。
- 新規P0/P1/P2/P3なし。既存RESとの重複findingなし。
- Vitest、TypeScript typecheck/build、cargo metadata/check/test/clippy、実ブラウザIME、Windows/macOS/Linuxのフォーカス挙動は実行していない。

### Batch 93 判定
| 対象 | 判定 | 留意点 |
|---|---|---|
| useBodySelection.ts | 3-pass | navigation snapshot / replacement carry / focus recovery |
| useCaretKeeper.ts | 3-pass | document listeners / popup / MutationObserver lifecycle |
| useCaretOperation.ts | 3-pass | held operation / IME proxy / cancellation boundary |
| useNameEditing.ts | 3-pass | F2 / Shift+Enter revert / revision guard |
| crates/editing/Cargo.toml | 3-pass | workspace dependencies / test-support / lint inheritance |
| 新規P0/P1/P2/P3 | なし | 静的根拠で確定する新規欠陥なし |

### Phase 0 path coverage correction and update
- 947-path baseline tree（recursive tree、truncated=false）に対し、過去の全「### 対象」節をbaseline treeの完全pathと照合し直したところ、Batch93直前のunique明示pathは**440/947**（docs 69/97、non-docs 371/850）だった。Batch92末尾に記載した442/947（docs70・non-docs372）は、この厳密な再集計と一致しないため、coverage ledger上は本項の440を訂正値として採用する。過去の集計を証跡として遡及的に書き換えず、この訂正を明示する。
- Batch93で新規5 pathを追加し、unique明示pathは**445/947**（docs 69/97、non-docs 376/850）。未照合は**502 path**（docs 28、non-docs 474）。
- これは「### 対象」節にpath名が明示された数であり、3-pass証跡の完全性を自動保証しない。過去Batchの対象欄で複数pathを一括列挙した箇所、baseline blob SHA、pass別レビュー記録を引き続き照合する。対象欄に出ないコード、tests、config、fixtures、assets、generated filesは未検査/未証跡扱い。
- **未検査/未証跡領域は残存。全域完了とは報告しない。** 次Batchでは未照合のapp hooksとcrate modulesを優先し、実装/テストの関連単位で分割する。

**結論:** Batch93は5ファイル・585行を3-pass静的レビュー。新規findingなし。コード修正なし、テスト/CI/実機検証なし、mainマージなし。


## Batch 94: 辞書ライブラリ / 用語カテゴリ / 一括編集グリッドの3-passレビュー（2027-01-02）

### 対象（baseline `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232`）
- `apps/desktop/src/app/dictionaryLibrary.ts`（39行、blob `d3867b7c40c2f23bcb2da4a58a95aed26861a0a2`）
- `apps/desktop/src/app/dictionaryLibrary.test.ts`（27行、blob `0f39ff0f36f2183824d096f839d4f209b1a166c2`）
- `apps/desktop/src/app/dictionaryTerms.ts`（89行、blob `d83278aa93a4e40ffb7e423bf06b99b3d3c62b89`）
- `apps/desktop/src/app/dictionaryTerms.test.ts`（100行、blob `65212c50cabe346ad84ea5c1d1aeb89c3a4aa233`）
- `apps/desktop/src/app/dictionaryGrid.ts`（163行、blob `557c59475ee43ee0052f020bf2b7a454708e3989`）
- `apps/desktop/src/app/dictionaryGrid.test.ts`（65行、blob `041873bc28ca2f49fe4b339534e7805a80a128e2`）
- 合計6ファイル、483行。すべてbaseline refから取得し、既存の「### 対象」節に同一pathがないことを確認。新規unique pathは6件。
- 関連契約の追跡として `dictionaryCsv.ts`、`limits.ts`、`dictionaryBulkSave.ts`、`DictionaryBulkGrid.tsx`、`DictionaryTermList.tsx`、`DictionaryDialogs.tsx`、`LibrariesScreen.tsx`、`crates/app-core/src/dictionary_csv.rs`、`crates/store/src/lib.rs` を参照。今回の新規coverageには加算しない。
- Rust `store::check_text` は `chars().count()` でUnicode scalar value数を数え、辞書名を含むテキスト上限64を検証する。作成UIは `name.trim()` をCoreへ渡すことを呼出元で確認。

### Pass 1: 制御フロー・データ変換・API契約
- dictionaryLibrary: 辞書名の空/長さ/重複検査、exceptIdによる自己除外、共通辞書を除く一覧順selection、順序非依存のselection比較を追跡。LibrariesScreenではSet由来の選択とDB IDを比較し、ProjectDictionariesのID一覧と照合する。
- dictionaryTerms: category抽出・日本語locale sort、用語/読み/別名/categoryの部分一致検索、none/category filter、draftからのtrim/null化とalias分割、複数termのcategory置換/rename、固定行高のvirtual visible rangeを確認。
- dictionaryGrid: monotonic serial key、既存Termからの行変換と末尾空行、blank判定、alias split/dedup、複数セルpasteの行列拡張、行ごとのvalidation/duplicate検出、行からTermへの変換とboost保持、added/removed/changed差分計算を追跡。
- 各テストが主要正常系（辞書名、選択順、カテゴリ検索/編集、virtual range、grid paste、重複・validation、boost保持、diff）を確認することを対応付けた。

### Pass 2: Unicode / 境界値 / 整合性 / 計算量
- **新規 RES-P3-105**: `dictionaryNameProblem` が辞書名長をJavaScript `trimmed.length`（UTF-16 code unit数）で判定する一方、Rust `store::check_text` は `chars().count()`（Unicode scalar value数）で64文字上限を判定する。BMP文字では一致するが、補助平面文字はJS lengthで2、Rust char countで1となる。例として絵文字33文字はJS length=66のためUIで拒否されるが、Core基準では33文字として受理可能。辞書名入力のUIがCoreより狭い範囲を拒否する契約不一致。現行テストはASCII `x` 65文字のみで、補助平面文字境界を覆わない。優先度P3（入力互換性/境界不一致）。コード修正・テスト追加は未実施。
- dictionaryTerms.visibleRangeはrowHeightを除算するため0/負値/非有限値なら不正な範囲を返し得るが、実際の2呼出元（DictionaryTermList / DictionaryBulkGrid）は正の固定定数ROW_HEIGHT=36/34を渡す。外部入力で変更される契約は確認できず、現行呼出経路での欠陥とはしない。
- sameSelectionは長さ一致＋Set membershipで比較するため、重複IDを含む任意配列では集合としての誤一致があり得る。ただし実際の呼出元はorderedSelection（Set由来）とDBの主キー/ProjectDictionaries由来のID列であり、ID重複を生成する経路は今回確認できなかった。重複入力を前提とした欠陥としては起票しない。
- gridDiff/termsFromRowsはtermをMap keyとして扱うため重複termがあると差分/boost保持に曖昧さが出るが、rowProblemsが重複行を検出し、Coreのcheck_termsも重複termを拒否する。保存前validationを通る通常経路では整合する。
- pasteIntoGridは入力行・列の既存indexを前提とする。呼出元は現在のセルindexとGRID_COLUMNSの値を渡し、通常のUIイベントから負の行/不正列を渡さない。巨大pasteのメモリ上限はこの関数内にはないが、入力元のCSVサイズ制限とは別経路であり、現時点で実害/仕様上限を確定できずfindingにしない。
- dictionaryNameProblemのcase-insensitive重複検査はCoreの完全一致検査より厳しいが、UI側の重複拒否として一貫しており、データ破損や保存失敗を生じるものではない。
- 新規findingはRES-P3-105のみ。P0/P1/P2なし。

### Pass 3: cross-file / false-positive / regression / test coverage
- LibrariesScreen → orderedSelection → SetProjectDictionariesの経路を確認。common辞書は選択対象から除外され、チェック済み追加辞書は一覧順で送られる。activeIdsはprojectDictionariesから生成され、sameSelectionの順序非依存比較と整合する。
- DictionaryCreateDialogはdictionaryNameProblemで検証し、submit時にname.trim()をCreateDictionaryへ渡す。Coreのcheck_name → check_textが最終的な永続化境界となる。RES-P3-105はこのUI事前検証で有効入力を先に拒否する問題であり、Core側の不正データ受理やDB破損ではない。
- DictionaryBulkGrid → pasteIntoGrid/rowProblems/termsFromRows → saveDictionaryGrid → onSaveの経路を追跡。保存拒否/例外ではdialogを閉じず、成功時のみ閉じる既存save helperの契約と接続する。
- DictionaryTermListの検索/カテゴリfilter/選択/一括変更/削除/転送、カテゴリrename/deleteとterms更新を追跡。カテゴリとtermを同時更新するCommand経路はCoreのset_categories transaction/check_termsに接続される。
- dictionaryTermsの検索はlowercaseによる部分一致で、NFKC/locale case foldingではない。実装コメント/現行仕様に一般Unicode正規化保証はなく、仕様外挙動を欠陥と誤認しない。
- dictionaryGridのalias separatorは「、」「,」「|」で、CSV import側のseparatorは「、」「|」。Gridの列編集はカンマも区切りとして扱う独立UI仕様であり、CSV parserとの不一致をバグ扱いしない。
- 既存テストに補助平面Unicodeの辞書名上限テストがないことを確認。Vitest/typecheck/build/Cargo testは実行していない。
- 新規P0/P1/P2なし。P3はRES-P3-105を追加。

### Batch 94 判定
| 対象 | 判定 | 留意点 |
|---|---|---|
| dictionaryLibrary.ts + test | 3-pass | Unicode辞書名長のUI/Core不一致 RES-P3-105 |
| dictionaryTerms.ts + test | 3-pass | search/category/virtual range |
| dictionaryGrid.ts + test | 3-pass | paste / validation / diff / boost保持 |
| 新規P0/P1/P2 | なし | 保存経路/ID一意性/固定行高を照合 |
| 新規P3 | RES-P3-105 | UTF-16 lengthとRust scalar countの上限不一致 |

### Phase 0 path coverage update
- Batch93後のunique明示path **445/947** に今回の新規6 pathを追加し、**451/947**。内訳 docs **69/97**、non-docs **382/850**。未照合は**496 path**（docs 28、non-docs 468）。
- この数値はbaseline treeの完全pathと各「### 対象」節を照合した明示path数。3-passの証跡はBatchごとのPass 1/2/3記録とbaseline blob SHAを別途確認する。参照のみのファイルはcoverageに加算しない。
- **未検査/未証跡領域は残存。全域完了とは報告しない。** 次Batchでも未照合のapp実装/テストまたはcrateモジュールを関連単位で選び、3-passを継続する。

**結論:** Batch94は6ファイル・483行を3-pass静的レビュー。RES-P3-105を新規記録。コード修正なし、テスト/CI/実機検証なし、mainマージなし。


## Batch 95: 辞書CSV保存境界・画面/Core定数契約の3-passレビュー（2027-01-02）

### 対象（baseline `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232`）
- `apps/desktop/src/app/dictionaryBulkSave.ts`（29行、blob `038682b9341f12d38ed6d0237a29ef7c5ba8ca06`）
- `apps/desktop/src/app/dictionaryCsv.test.ts`（95行、blob `2575874854fc634637b14d373382d27fb945c492`）
- `apps/desktop/src/app/limits.ts`（37行、blob `f192210760e139f5f84023ee6c979c01aaf033e7`）
- `apps/desktop/src/app/limits.test.ts`（36行、blob `5b68840692dc9599f1164a1849de42cb0d593cc9`）
- 合計4ファイル、197行。baseline refから内容とblob SHAを取得。Batch94までの明示対象節に同一pathがない4件として追加。
- 関連実装を照合: `apps/desktop/src/app/dictionaryCsv.ts`（216行、blob `8e3e3fa82771896aca9541833291aa725e98018b`）、`crates/app-core/src/dictionary_csv.rs`（300行、blob `7a61e6ab87b08a1bb1dfe5f82571a5a16fd68988`）、`crates/store/src/lib.rs`（1,032行、blob `448abfeb878e4f09ae473119c8fcf5ce00a26444`）、DictionaryDialogs / DictionaryBulkGrid の呼出経路。これらは関連参照であり今回の新規対象path数には含めない。

### Pass 1: 制御フロー・契約・保存境界
- dictionaryBulkSave: saving開始 → onSave await → messageをproblemへ反映 → null/空文字のみ成功扱い → finallyでsaving解除 → 成功時のみonClose、例外時は翻訳済みエラーを表示しdialogを維持する制御を確認。setSaving(false)はonSave完了/失敗後に必ず通る。onCloseはfinally後に実行される。
- dictionaryCsv.test: termsToCsv/parseCsvTerms round-trip、引用符/カンマ/別名/boost、UTF-8 BOM、TSV、16MiB境界超過、UTF-8 decode失敗、filename sanitization、mergeTerms、カテゴリ順、共有Core/Mock fixture、Term validatorの主要契約を確認。
- limits: 再生rate、volume、cursor/boundary/chunk、dictionary、CSV、passphrase、enrollment/SNR、backup/autosaveのUI側定数と用途コメントを照合。
- limits.test: import.meta.globでCore Rustソースをraw importし、const宣言値を抽出してUI定数と比較する。対象定数の値配列比較により単純な定数乖離を検出する構成を確認。

### Pass 2: 競合・境界値・文字コード・メモリ
- **新規 RES-P3-106**: `dictionaryCsv.ts::decodeCsvBytes` のUTF-16LE/BE経路は既定の `TextDecoder`（fatal=false）でdecodeするため、不正なサロゲート列をU+FFFDへ置換して続行する。一方Core `dictionary_csv.rs::decode` は `String::from_utf16` を使い、不正UTF-16をエラーにする。ファイル選択UIはbytesを先にdecodeしてtext sourceとしてImportDictionaryCsvへ渡す経路があるため、不正UTF-16ファイルが置換文字入りの用語として通る可能性がある一方、OS pathを直接Coreへ渡す経路では拒否される。入力経路によって不正UTF-16の受理結果が異なる。既存テストは正常UTF-16/UTF-8不正byteのみで、孤立サロゲートを検証しない。P3（入力契約/文字コード検証差）。コード・テスト修正なし。
- **新規 RES-P3-107**: Core `dictionary_csv.rs::read_path` は `metadata(path).len()` で16MiB上限を確認した後、別操作の `std::fs::read(path)` で全体を読み込む。検査とreadの間に同一パスのファイルが差し替え/拡張されると、上限を超えるサイズを全量allocateしてdecode/parseへ渡し得る。ローカルファイルと競合更新が必要なため通常操作での発生可能性は低いが、上限をメモリ保護として扱う場合にTOCTOUで迂回可能。bounded read（上限+1で検出）または開いたfile handleのmetadataとbounded readの一貫性が必要。P3（ローカル入力由来のメモリ上限迂回）。今回は関連Core実装の追跡で確認した追加finding。
- 既存 **RES-P3-006** を再確認: Core UTF-16 decodeの `chunks_exact(2)` は奇数byte末尾を捨てる。今回も未修正/未解消として扱う。RES-P3-106は奇数byte末尾とは別の孤立サロゲート検証差であり重複ではない。
- 既存 **RES-P3-082**（AboutPanelのmetadata→read TOCTOU）と同じパターンだが対象ファイル/上限/入力経路が異なるため、辞書CSV側の個別指摘RES-P3-107を追加。共通bounded-read helper化は修正段階で検討事項とする。
- dictionaryCsv.tsのMock/UI Term validatorは `Array.from(value).length` でUnicode scalar数を数える一方、Batch94 RES-P3-105で指摘した辞書名validatorは `trimmed.length` でUTF-16 code unit数を数える。termと辞書名でCoreのMAX_TEXT_CHARS契約への一致度が異なる。RES-P3-105を再確認し、重複起票しない。
- `parseCsvTerms` は16MiBをTextEncoderで計測し、Core parseは既にString化された入力を受ける。file-path経路のread_path上限とは別の層であり、text sourceではUTF-8 byte length制限が適用されることを確認。
- `limits.test` はRustソースの定数表記を正規表現で抽出するため、定数が別名/式/改行形式に変わると誤検出ではなく空配列不一致としてテスト失敗する。現状の定義形式とは一致し、現在のfalse-greenは確認できない。
- dictionaryBulkSaveはonSaveがnever-resolvingならsaving状態が継続するが、UIの保存Promiseが完了しない以上、timeout/取消契約は上位Command層に依存する。今回の関数単独の責務違反とは断定しない。
- P0/P1/P2なし。新規P3はRES-P3-106/107。

### Pass 3: cross-file / adversarial / test coverage / false-positive
- DictionaryBulkGrid → saveDictionaryGrid → DictionaryEditDialogのSetDictionaryTerms commandを追跡。CommandResult rejected時はmessageを表示し閉じず、success時のみ閉じる。onSave throwもcatchされ閉じない。保存成功を誤認して閉じる経路は確認しない。
- DictionaryCsvActions/DictionaryEditDialog/DictionaryCreateDialogのファイル選択・画面drop・OS path dropを比較。選択/画面dropではFile.arrayBuffer→decodeCsvBytes→text source、OS dropではpath sourceとなり、RES-P3-106の経路差が成立することを確認。
- Core `read_path` はmetadata→readで上限確認、`decode` はUTF-16 BOM判定、`parse` はCSV構文/行番号/Term validation/重複を検証。RES-P3-107はparse/term validationより前のread allocation段階の問題である。
- dictionaryCsv shared fixtureはMock parserとCore parserの受理/拒否を比較するが、decodeCsvBytes/Core decodeのbyte-level parityは対象外。孤立サロゲート/odd trailing byte/UTF-16BE異常系は共有fixtureでカバーされない。
- limits.testの定数比較はRATE_RANGE、MAX_TEXT_CHARS、MAX_CSV_BYTES、MIN_PASSPHRASE_CHARS、ENROLL_SECONDS、MIN_SNR_DB、BACKUP_RANGE、AUTOSAVE_RANGE、MINUTES_STEP、MIN_NEW_CHUNK_MSを対象にする。コメント上のCURSOR_STEP_MS等はCore同等定数が存在しない/比較対象に含まれないため、ここでの定数差分テスト対象とは解釈しない。
- Vitest/typecheck/build/Cargo test/CI/実機テストは実行していない。P3-106/107の再現テストも未実施。コード変更なし。

### Batch 95 判定
| 対象 | 判定 | 留意点 |
|---|---|---|
| dictionaryBulkSave.ts | 3-pass | success/reject/throwのclose/save state |
| dictionaryCsv.test.ts | 3-pass | fixture/CSV/encoding/limits |
| limits.ts + limits.test.ts | 3-pass | UI/Core numeric contract |
| 新規P0/P1/P2 | なし | 保存状態/上限検査を確認 |
| 新規P3 | RES-P3-106/107 | UTF-16 malformed surrogate parity / read_path TOCTOU |
| 既存再確認 | RES-P3-006/082/105 | 未解消または関連境界を再確認 |

### Phase 0 path coverage update
- Batch94終了時の記録値451/947に、今回新規対象4 pathを追加し **455/947**。docs 69/97、non-docs 386/850、未照合492 path（docs 28、non-docs 464）。この進捗は明示対象pathの累計であり、3-pass証跡は各BatchのPass 1/2/3記録とblob SHAで別途担保する。
- path抽出の機械照合では対象節の見出し境界/同一pathの参照文を含むため、過去の集計に1件の差異が生じる可能性を確認。累計はBatchごとの新規unique path加算（Batch94記録値を起点）で維持し、次回に全Batch対象pathの重複排除付き再集計を行う。差異が解消するまでこの値を暫定とし、全域完了判定には使用しない。
- **未検査/未証跡領域は残存。全域完了とは報告しない。** 次Batchでもbaseline treeの未照合pathから対象を選び、3-passを継続する。

**結論:** Batch95は4ファイル・197行を3-pass静的レビュー。RES-P3-106/107を新規記録。RES-P3-006/082/105を再確認。コード修正なし、テスト/CI/実機検証なし、mainマージなし。


## Batch 96: Transcript selection / loop / document projection / draft commit lifecycleの3-passレビュー（2027-01-02）

### 対象（baseline `8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232`）
- `apps/desktop/src/app/useCrossSelection.ts`（375行、blob `389df1c7006dff7d2edbcbb8b988bed2e610d9ae`）
- `apps/desktop/src/app/useSelectionLoop.ts`（189行、blob `9e880771b71f10b7bcf423dbf89a72e066c5669e`）
- `apps/desktop/src/app/useDocumentUpdates.ts`（51行、blob `6a948a1d337ea1d2be60f6c7ef215e3afe19049e`）
- `apps/desktop/src/app/useDrafts.ts`（94行、blob `0a4d10709e3a186ebfbb09eccb3cd342e3b0a6ab`）
- 合計4ファイル、709行。baseline refから取得。Batch96では、これらを3-passの主対象として扱う。
- 関連呼出元/契約: `apps/desktop/src/components/Transcript.tsx`（641行、blob `8fc0fe096a7ba10a7c290ef9cdc97e10784fcb26`）、`TranscriptParagraph.tsx`（blob `9d05fdbc1b0abe9a66cf352f6a274ea3efc64931`）、`SegmentText.tsx`（344行、blob `90730f13d4c8ef5d8a74608ed167482551719217`）、`documentSelection.ts`、`caretTime.ts`、`textOffsets.ts`、`verticalCaret.ts` を追跡。関連参照はBatch96の主対象path数には含めない。

### Pass 1: 状態遷移・イベント・データ契約
- useCrossSelection: enter/exitでcontentEditableを退避/復元し、bodyのdata-cross-selectionを管理。mousedown capture、Shift+click、drag、auto-scroll、selectionchange、矢印/Esc、Home/End/Ctrl+矢印/PageUp/Down、readonly同期を追跡。listener/RAFはeffect cleanupで解除。Selection API失敗はDOM再描画/位置消失としてcatchし、既存selectionを壊さない。
- useSelectionLoop: 選択範囲をTextSpanへ変換し、locateTextで音声時間へ写像、SetLoopPoints→SetLoop(range)→Seekの順に実行。選択起点のA-Bと手動A-Bをplaced/latest loop pointsで区別。selectionchange/pointer lifecycleを250ms debounceし、再生中は既存loopを維持する制御を確認。
- useDocumentUpdates: docRefとshownDocumentを分け、useLayoutEffectでwaitersを通知。waitDocumentはready predicate成立または1.5秒timeoutで終了し、waitChangedは対象segment object identityが置換/削除されたかを検出する。
- useDrafts: dirtyIds/drafts Map、flushDraftsの逐次commit、commitTextのbaseDocRevision付き差分command、rejected時false、accepted後のwaitChanged、readOnly解除時のcommitLeft、外部commitDraftsRef登録/cleanupを追跡。
- Transcript→useDrafts→actionHandlers→TranscriptParagraph→SegmentTextのcallback配線を確認。SegmentTextはcommit成功後にcloseTypingし、DOMと最新Segmentが一致するまで最大5 round送信する。

### Pass 2: 非同期競合・境界・リソース・メモリ
- **新規 RES-P3-108**: useDocumentUpdates.waitDocumentはready predicateが成立した場合だけでなく1.5秒timeoutでもresolveし、その際にready条件の真偽を返さずdocRef.currentを返す。useDrafts.commitTextはwaitChangedの返値を検証せず、waitChangedがtimeoutで元Segmentがまだ残る場合もtrueを返す。呼出元SegmentText.sendDraftはtrueを「commit済み」と扱ってcloseTyping後、DOM本文とsegmentRef.currentが不一致なら最大5回まで同じdraft commitを再送する。projection/event遅延が1.5秒を超えると、最初のcommandが受理済みでもwaitChangedがtimeoutし、同一baseDocRevision/同一opsの再送が起こり得る。Core revision guardで後続がrejectされる可能性はあるが、余計なcommand/reject・draft確定遅延・通知のノイズを発生させる。timeoutとpredicate成立を区別していない非同期完了契約の欠陥。P3（projection遅延時の再送/状態不一致）。コード修正なし、再現試験なし。
- useDocumentUpdates.waitersはfinish時にSetからdeleteし、timerをclearする。unmount時にpending waiterを一括reject/cancelする仕組みはないが、各waitは1.5秒で終了するため永続リークとはしない。大量の同時待機が起きた際の一時的滞留は利用量/実測不明で別途観測対象。
- useDrafts.flushDraftsはdirtyIdsのsnapshotを逐次処理し、最初のfalseで停止。commit callbackが途中でdirtyIdsから削除/追加される可能性はあるが、snapshot semanticsとして理解できる。新規dirtyがflush開始後に追加されるとその回のflush対象外となるため、上位操作が入力をhold/readonly化してからflushする契約をTranscript/bodyEditing側で確認する必要がある。
- useSelectionLoop.evaluateはawait spanTimes後にapplied keyを再確認するため、locateText中に選択が変わった古い評価を止めるガードがある。一方、SetLoopPoints受理後にSetLoop/Seekの後続結果を検証せず、途中拒否時にplaced.currentとCore loop stateがずれる可能性はある。Commandの連続実行/状態反映契約が今回取得範囲だけでは十分でないため、確定findingにはしない。
- useCrossSelection.stepPointはUTF-16 surrogate pairの途中を避けるが、結合文字/ZWJ/variation selector等のgrapheme cluster境界は避けない。既存 **RES-P2-021**（useCrossSelection.stepPointのgrapheme boundary問題）と一致するため重複起票せず再確認。textOffsets.graphemesとの統一と複合emoji/結合文字テストが必要。
- pointer/selection event listenersはeffect cleanupで解除。autoScroll RAFはcleanupでcancelAnimationFrame。frame=0 sentinelを利用し、cancel後に再利用されるeffect closureは作り直される。
- P0/P1/P2の新規指摘なし。新規P3はRES-P3-108。

### Pass 3: cross-file / adversarial / false-positive / regression
- SegmentText.sendDraftを追跡。commit callbackがfalseならpendingをclearし、dirty状態を維持して再入力/再試行可能。trueならcloseTypingし、DOMとsegmentRef.currentが一致するまで最大5 round。useDrafts.commitTextはCore command rejectedならfalse、acceptedならwaitChanged後trueであり、timeoutを成功扱いする点がRES-P3-108の根拠。
- waitChangedはbefore.segmentsからID対象を抽出し、次docのSegment object identity Setに含まれないものを変更とみなす。immutable projectionで未変更SegmentのArc/objectを共有する契約に依存する。今回の呼出元DocumentViewは差分更新で不変Segment objectを共有する設計だが、同一内容を新objectで全置換するprojectionがあればfalse positiveとなるため、DocumentPatch contract/implementationでobject reuseを維持する必要がある。
- TranscriptのbodyEditing/paragraphJoinは構造操作前にflushDraftsを利用し、dirty textを先にCoreへ入れる。applySuggestionもflushDrafts成功後にApplySuggestionを送る。commitDraftsRefはeffectで登録しcleanupでnull化する。
- useCrossSelectionは本文外selection（検索欄など）を跨ぎ選択として取り込まず、selectionchangeではanchor/focus双方のhostがbody配下であることを確認。Escape/Shift矢印の処理はcross mode時だけ実行する。
- useSelectionLoopはactiveElementがtranscript body配下の場合だけselectionをloopへ反映。dirty markerが存在すれば評価を遅延し、検索欄選択/本文編集途中の不安定位置をloop pointにしない。whole document selectionはA-Bに変換しない。
- useSelectionLoopのmanual loopはplaced pointと一致しない場合にmanualとして保持し、selection解除時にmanual rangeをreleaseしない。選択から置いたrangeだけをsegment modeへ戻す仕様と整合。
- 既存テストファイルはこれら4 hook名を持つ専用testとしてbaseline treeで確認できなかった。関連するbodyCaret/documentSelection/textOffsets/useDrafts呼出元テストの存在は別途tree確認対象。Vitest/Playwright/React StrictMode/IME/ブラウザ実行は行っていない。
- RES-P3-108は1.5秒timeoutを意図的に発生させる統合テスト、Core command accepted後のprojection遅延、同一revisionでの再送回数を確認して再現性を確定する必要がある。
- 3-passで新規P0/P1/P2なし。既存RES-P2-021を再確認。

### Batch 96 判定
| 対象 | 判定 | 留意点 |
|---|---|---|
| useCrossSelection.ts | 3-pass | selection/drag/RAF/listener lifecycle、RES-P2-021再確認 |
| useSelectionLoop.ts | 3-pass | debounce/loop points/selection and manual range |
| useDocumentUpdates.ts | 3-pass | waiter/timer/timeout contract |
| useDrafts.ts | 3-pass | commit/flush/readOnly/projection wait |
| 新規P0/P1/P2 | なし | 非同期 command sequencing |
| 新規P3 | RES-P3-108 | projection timeoutを成功扱いしてdraft再送を誘発 |
| 既存再確認 | RES-P2-021 | surrogate-awareだがgrapheme-awareではない |

### Phase 0 path coverage reconciliation note
- 直近Batch94/95の計画書には累計451/947、455/947と記録されているが、計画書の全履歴からpathを抽出する際に、古いBatchでは対象節の見出し形式が「対象」「対象と取得範囲」「対象ファイル」等に分かれていること、説明文中の参照pathを対象pathと誤認しない必要があることを確認した。単純な「### 対象」節だけの抽出は古いBatchを落とし、path文字列の全文検索は参照だけのファイルを誤計上するため、いずれも正確な累計として採用しない。
- baseline recursive treeは947 blobs、tree.truncated=false。Batch96までの全Batchについて、各Batchの主対象リスト（対象ファイル/対象範囲/対象と取得範囲/対象固定等）から正確なpathを正規化し、重複排除する再集計が必要。既存の451/947・455/947は暫定値として扱い、今回新規pathを加算した確定値を提示しない。
- Batch96の4主対象pathはbaseline SHAとPass1/2/3証跡をこの節に記録した。Batch93/94/95の既存対象リストは過去節に残し、再集計が終わるまでcoverage完了判定に使用しない。
- **未検査/未証跡領域は残存。全域完了とは報告しない。** 次Batchでは対象pathの履歴正規化と未検査pathの抽出を継続し、3-passレビューを行う。

**結論:** Batch96は4ファイル・709行を3-pass静的レビュー。RES-P3-108を新規記録し、RES-P2-021を再確認。コード修正なし、テスト/CI/実機検証なし、mainマージなし。


## Batch 97: 外観適用・サンプル時刻フォーマッタの3-passレビュー（2027-01-02）

### 対象（baseline 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232）
- apps/desktop/src/app/appearance.ts（61行、blob 198685bf66be4140f287d62cd36d8ecd1dab21f3）
- apps/desktop/src/app/format.ts（45行、blob e166da243b1e442cc289d64a0bf9ceada86259a9）
- apps/desktop/src/app/format.test.ts（15行、blob 8638a4e279b8e99bc1d61853d41d593c02ebac67）
- 合計3ファイル・121行。過去Batch内のフルパス出現を検索し、上記3ファイルが過去の明示対象として記録されていないことを確認して選定。
- 関連参照（新規対象数に含めない）: apps/desktop/src/main.tsx（blob ce7972c8c78497bfa540c9b94fee1173abaaeec6）、apps/desktop/src/app/uiPrefs.ts（blob c53d3013c7d56260d5b2445f270fb2c3fdcd2389）、apps/desktop/src/app/lineHeight.ts（blob 14ce67107fe74cc4703dc4596078aaffaf2e5f4e）、apps/desktop/src/app/AppShell.tsx（blob 56b4379fe46cf7446a00428fe4e8021a80e528e6）、EditorStatus/VoiceprintDialog/PlayerBar/Timeline/Trim/ImportReview/projectMetadataのformat呼出元。

### Pass 1: API契約・状態/データフロー
- appearance.resolvedSchemeはthemeMode=system時だけOS dark preferenceを採用し、light/dark固定時はOS設定を無視する。toggleThemeModeは現在のresolved schemeの反対を固定themeModeとして保存するため、systemからのtoggleはOS現在値の反転に固定される。
- appearanceAttrsはUiPrefsのtheme/font/buttonSizeをCSS varsへ変換。font idはFONTS検索、未知idは先頭fontへfallback。icon sizeはICON_SIZES検索、未知idはscale=1へfallback。theme paletteはdark/lightそれぞれのallowlist型。
- applyAppearanceはdocumentElementのdata-theme/data-palette/colorSchemeと7つのCSS custom propertiesを更新。全変数が常に値を持つため欠落値でstaleになる経路はない。
- main.tsxはroot存在を確認後、removeRetiredPrefs→startAppearanceをReact root renderより先に一度呼ぶ。StrictMode配下のcomponent effect再実行とは独立しており、StrictModeがstartAppearanceを二重実行する構造ではない。OS theme listenerとUiPrefs subscriberはmain window lifetimeに結び付く。
- formatClock/formatShort/formatDurationはsample indexとsample rateから秒/ミリ秒を算出し、負値は0へclamp。formatDateTimeはinvalid Dateの場合に入力文字列をそのまま返し、valid時は端末local timezoneで表示。padは整数成分の2桁化。
- format callsitesはEditorStatus/VoiceprintDialog/PlayerBar等のsample position表示、Trim/ImportReview/projectMetadataのduration表示。各呼出元はDocument Audio.sampleRateまたはBackend sampleRateを利用する。format.test.tsは基本の分/時/ミリ秒境界を静的確認。

### Pass 2: 異常値・環境差・ライフサイクル・数値境界
- resolvedSchemeはsystemDarkのdefault引数を使うため、明示dark引数を渡す単体検証が可能。window未定義時systemDarkはfalseへfallbackする。ただしapplyAppearanceのdefault rootはdocument参照であり、start/applyはbrowser entrypoint専用。SSRから直接呼ぶ契約はない。
- startAppearanceはsubscribeUiPrefsのunsubscribe関数を保持せず、matchMedia listenerにもremove処理がない。ただし実際の呼出元はmain.tsxのmodule entryで1回だけ、listenerの寿命はwindow lifetimeと一致する。現構成で再起動/再mountのたびに同一windowへ積み増す経路は確認できず、リーク指摘にしない。関数を複数回呼ぶ将来の契約は明文化/guard候補。
- matchMediaは存在をtypeofで検査してからaddEventListener?.("change")を呼ぶ。古いMediaQueryList.addListenerだけの環境ではOS theme変更追従がない可能性があるが、現行Tauri対象WebViewの実バージョン/サポート表をこの静的レビューでは検証できない。runtime compatibility issueとは確定せず、Windows WebView2/macOS WKWebView/Linux WebKitGTKの実機確認項目に留める。
- format関数はrate=0/NaN/Infinityを内部検証しない場合、Infinity/NaNを含む表示文字列を生成し得る。しかし主要callsiteはDocument Audio.sampleRateまたは認識sampleRateを使用し、Core/domainでsample rateを正値に制約する契約を前提とする。今回の呼出元で0/非有限rateを生成する経路は見つからず、新規findingにしない。format単体のrate=0/NaN/Infinityテストは不足。
- samplesの巨大値はNumber safe integerを越えるとミリ秒/秒への丸め精度が失われ得る。Document sample indexはCore u64由来でJS numberへ変換される境界があり得るが、format.ts単体の問題とせず、contract/bridgeでsafe integerまたはBigIntを保証するかは別途横断確認が必要。通常の音声長の範囲で実測/再現根拠がなく、P2/P3に昇格しない。
- formatDateTimeはISO parserに受理される文字列をDateで解釈し、端末local timeへ変換する。関数名/コメントと表示目的に合致し、UTC表示と誤認させる実装ではない。タイムゾーンDST/invalid dateの追加testsはない。
- P0/P1/P2/P3新規指摘なし。テスト実行なし。

### Pass 3: 反証・呼出元横断・テストギャップ
- appearanceの実callsiteはmain.tsxの一度だけで、AppShellはtoggleThemeModeを利用するだけ。RecorderWidgetも同じmain entryでappearanceが先に適用される。設定変更はuiPrefs.updateUiPrefs→listeners→applyAppearanceの同期連鎖。OS changeはMediaQueryList change event→applyAppearance。初期描画前に適用するためtheme flashを抑える順序。
- UiPrefsは既にparseUiPrefsでthemeMode/lightTheme/darkTheme/font/buttonSizeをallowlist化し、bodySizeを有限値/13..28pxへclampする。appearanceAttrsのfallbackは防御的だが通常の永続化値はvalid。保存JSON破損時もparseUiPrefsが既定値を返す。uiPrefs内部のstorage failure/別window eventはBatch64の範囲で既存レビュー済みのため、今回の主対象に重複登録しない。
- format callsitesは音声sampleRateが未設定/nullableの場合にUI側でfallbackまたは表示条件を持つ箇所がある。ImportReviewはrate truthyを確認してからformatDurationを呼ぶ。projectMetadata/TrimはAudio存在時にsampleRateを利用する。EditorStatus/VoiceprintDialog/PlayerBarはCore Audio/stream sampleRateを利用する。呼出元で0を明示的にformat関数へ渡すcounterexampleは今回確認できず。
- format.test.tsは正のrateでclock 61.2s/3723.5s、short 76s/3676s、duration 132sを確認する。欠落: rate<=0/nonfinite、samples negative/nonfinite、safe integer上限、formatDateTime invalid/offset/DST、0時未満/24h超の期待仕様。これらは入力契約/UX仕様を定めた上で追加するtest gap。
- False-positive review: startAppearanceがcleanupを返さないことは単独ではleakを示さず、main entryのwindow-lifetime singletonとして設計されている。formatClockのhoursは24でwrapしないため長時間録音で24h超を表示できる。formatShortも時間が1以上ならhourを表示する。formatDurationも時刻ではなく長さとしてhoursを保持する。formatDateTimeだけlocal timezoneであることはコメントどおり。
- 3-passで新規findingなし。静的レビューのみ。Vitest/TypeScript/lint/build/ブラウザ/OS theme switching/複数window/長時間音声実機検証は未実施。

### Batch 97 判定
| 対象 | 判定 | 留意点 |
|---|---|---|
| appearance.ts | 3-pass | main entry singleton、theme/font CSS vars、OS preference listener |
| format.ts | 3-pass | sample/rate formatting、local datetime |
| format.test.ts | 3-pass | 正常系のみ。異常rate/非有限値/date境界tests不足 |
| 新規P0/P1/P2/P3 | なし | 入力制約はCore/contract呼出元に依存 |
| 実行検証 | 未実施 | Vitest/TS/build/OS theme/複数window/長時間音声 |

### Coverage reconciliation
- baseline treeは947 blobs、tree.truncated=false。過去Batchの「対象」「対象と取得範囲」「対象ファイル」「対象と境界」等の記載形式を正規化せずに単純抽出した数値は正確なpath coverageではない。本文中の関連参照pathを主対象と誤認することも避ける必要がある。
- Batch97では3主対象pathの過去計画書中のフルパス出現を確認し、いずれも過去の明示対象として記録されていないことを確認した。ただし全Batchの対象一覧正規化は未完了であり、全947ファイルの重複排除済み累計は引き続き未確定。
- **未検査/未証跡領域は残存。全域完了とは報告しない。** 次Batchでも対象pathの正規化と未検査pathの抽出を継続する。

**結論:** Batch97は3ファイル・121行を3-pass静的レビュー。新規P0/P1/P2/P3なし。コード変更なし、テスト/CI/実機検証なし、mainマージなし。


## Batch 98: デスクトップ基盤の予約時計・診断ログ・画面復旧・ウィンドウ制御の3-passレビュー（2027-01-02）

### 対象（baseline 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232）
- apps/desktop/src-tauri/src/alarm.rs（91行、blob 30f1225ea7eee28a2f3d28cf9fdb700bec3fb4d3）
- apps/desktop/src-tauri/src/applog.rs（241行、blob be02a2049089e6478074aa4baacbb7f3a073c4c8）
- apps/desktop/src-tauri/src/hung_page.rs（282行、blob ae6ee27118bf5fc7b1748fd8deeaa434458f348b）
- apps/desktop/src-tauri/src/linux_render.rs（56行、blob 6693474cb0b2f0a11e88ae09d6a113685dfe8671）
- apps/desktop/src-tauri/src/window_ui.rs（528行、blob c26620db299843882d02c303d3e94eff7ceb43b6）
- 合計5ファイル・1,198行。baseline commitから各ファイル本文とblob SHAを取得。関連参照のmain.rs（7行、blob a3d7933e7c4fc69589fb7eaf60a5f9498099a25c）も起動接続確認に使用し、主対象には含めない。

### Pass 1: API契約・状態遷移・データフロー
- alarm.rs: set_alarmはAtomicU64 generationを更新して旧workerを無効化し、Noneでキャンセル。workerはStayAwakeを保持し、wait_untilがSystemTimeをTICK=500ms間隔で確認。時刻到達時のみmain windowへapp-alarmをemit。documents_dirはDocuments取得失敗時homeへfallback。
- applog.rs: data_dir/logsへappend sinkを初期化し、panic hookを差し替え。logはwithout_namesで伏字化しUTC timestampと改行1行化を行ってstderr/ファイルへ出力。1MiB超過を次回log時に1世代rotate。eventはWarning/Error NoticeとStatusChanged issueの差分を記録し、rejectedはcommand名と拒否理由を記録。
- hung_page.rs: CloseGuardに連動するclose requestのasked/answered sequence、watching/reopening、Core statusからのrecording状態観測、page ping/pong、OS dialog、StopRecording、window destroy/recreateを追跡。Linuxはreplace_window前にWebKit web processをterminate。再生成後にCloseGuardとping stateをreset。
- linux_render.rs: NVIDIA driver file存在かつ環境変数未指定の場合のみself execでCPU renderingを設定。既存環境変数は尊重。hung-page recoveryからLinux web process terminateを呼ぶ。
- window_ui.rs: main/recorder window event、CloseGuard、RecorderWindowのturn mutex、録音中pin、自動open/close、multi-monitor位置復元、frame action、maximized state、taskbar title/progress、OS notificationを追跡。open/keep recorderはasync commandとして直列化。
- main.rsからdesktop_asr_lib::runへ接続されることを確認。実際のmanage/watch/command登録とopen_main_windowの接続はlib側の統合境界として確認対象。

### Pass 2: 並行性・異常系・リソース・境界値
- **新規 RES-P3-109**: hung_page.rsのclose_requested watcher終了にlost-wakeup raceがある。watcherはANSWER_WAIT後にunanswered()を確認し、その後watching=falseをstoreして終了する。この2操作の間に新しいclose requestが来ると、ask()はaskedを増加させる一方watching.swap(true)が既にtrueを返すため新しいwatcherをspawnしない。元watcherは直前のunanswered=falseを見ているためdialogを出さず、そのままwatching=falseにして終了する。新しいrequestへのpage answerが届かなければasked>answeredのままでも監視workerが存在せず、OS fallback dialogが起動しない。P3（画面終了操作のfallback監視が競合窓で失われる）。watching解除とasked/answered再確認を一体化するか、generationを用いて監視引継ぎを保証する必要がある。コード変更・再現試験なし。
- hung_pageのanswerはaskedの最新値をansweredへ反映するため、複数close requestがwatching中に集約される。通常の連続要求は一つのwatcherで扱えるが、上記watcher disarm競合は別問題。
- watch_frameはframed=falseの間miss countをresetし、pinged=trueのまま応答がない回数を数え、3 missed後にOS decorationsを表示。応答復帰時にdecorationsを隠しmissedをresetする。WebViewイベント/OS API失敗はbest-effortで無視される。threadはapp lifetimeの常駐workerであり、終了signal/joinはないがプロセス寿命と一致。
- offer_reopenのblocking dialog中にpageが復帰した場合、ユーザーが再生成を選んだ後でunansweredを再確認し、復帰済みならreplaceを行わない。StopRecordingのRejectedのみログ記録し、Accepted/Noopの結果で処理を分けない。StopRecordingがaccepted後に非同期停止中でもwindow recreationへ進むため、Core stateの維持と画面再接続契約は統合試験が必要。画面だけを作り直す設計意図と矛盾する確証はなく、新規findingにしない。
- alarmのgenerationはfetch_addで増分し、古いworkerは最大TICK程度でキャンセルを認識。予約変更ごとにthreadをspawnするが、キャンセル済workerは次回pollで終了する。極端なu64 generation wraparoundは実用上到達困難でfindingにしない。SystemTime/Durationの最大入力境界とOS別SystemTime表現は実機未確認。
- applogのrotate判定は現在ファイルmetadataがMAX_BYTESを超えた時点で行い、現在のwriteより前にrotateする。したがって単一の巨大messageや直前writeで1MiBを超える分は次のlog callまで現行ファイルに残り、厳密なhard capではない。通常のログ出力を1MiB以内に保証する上限ではないが、ディスク無制限増加ではなく次回呼出しで世代交代するため、P3以上の問題としては扱わない。巨大messageの切詰め/rotation後サイズ再判定は改善候補。
- applog::eventのseenはVec<String>で全issueを保持し、各issueをseen.containsで差分判定する。issue数に比例して二重走査となるが、StatusView.issuesは状態診断の小規模リストを想定し、今回取得範囲では上限超過根拠なし。SINK Mutexはwrite/rotateを直列化し、lock poison時はログを黙ってdropする。panic中に同じmutexを保持する経路は確認できず、再入deadlockを断定しない。
- without_namesは「」のnested depth、double quoteのescaped quote、backtickを扱い、未閉鎖時は残り全体を伏字化。利用者名/本文が常にquote内にある保証はないため、ログ呼出元が非quoted user contentをmessageへ埋め込むと漏えい余地が残る。現状のコメントも「」等の区切り内を伏せる設計であり、全入力secret scrubberとは称していない。event/rejectedの全message producerを横断し、本文が非quotedで渡る実例があるか継続確認する。
- window_uiのRecorderWindow.turnはopen/keepの状態変更を直列化。close_recorder_window/drag_recorder_window/WindowEvent::Destroyedはturnを取らないが、destroy eventはwindow lifecycleに伴うもの。外部closeとkeepの同時実行でshow/hide競合はあり得るため、録音中pin中のCloseRequested拒否と合わせたOS別実機検証を残す。recorder_positionは保存座標を現在利用可能monitorのwork area内に限定し、fallbackはmain monitor右下。画面より窓が大きい場合はstartへclampされても全体fitしないが、OS最小画面サイズの条件が不明なためfindingにしない。
- linux_render::prepareはcurrent_exe/exec失敗時に通常起動を続けるfail-open。環境変数が存在する場合、値が0でも尊重する。NVIDIA判定は/proc/driver/nvidia/versionの存在のみであり、コンテナ/ハイブリッドGPU/別ドライバ構成の誤検出可能性は実機環境依存。既存設計コメントに沿うためfindingにしない。
- P0/P1/P2の新規指摘なし。新規P3はRES-P3-109。

### Pass 3: cross-file / adversarial / false-positive / regression
- window_ui::on_window_eventはmain close時にCloseGuard activeかつ未confirmedの場合だけprevent_closeし、CLOSE_REQUESTED emit後hung_page::close_requestedを起動。CloseGuard inactive時は通常closeを妨げない。confirm_closeはconfirmed=true後destroy。main Destroyed時にrecorderをdestroyし、録音中だけ残る小窓を防ぐ。
- hung_page::replace_windowはLinux web process terminate、main window destroy、最大5秒の消滅待ち、CloseGuard reset、framed/pinged reset、open_main_windowの順。再生成失敗時はoffer_reopen側でlog後app.exit(1)となる。CoreHandleは破棄せず、画面再生成とCore lifetimeを分離。
- page_aliveはframed=true/pinged=false、close_request_receivedはanswer。画面側のlistener登録タイミングと初回page_aliveの遅延、reopen直後のping応答、CloseGuard再登録の実機検証は未実施。
- alarmのset_alarmはState<Alarm>のArcをworkerへcloneしており、Tauri State borrowをthreadへ持ち越さない。emit_to失敗は無視されるため、時刻到達時にmain windowが存在しない/イベント配送不能の場合の再通知保証はない。予約はUI側が保持するというmodule contractに沿う。
- applog::initは既存panic hookをtakeして破棄し、新しいhookではpanic_lineのみをlog。panic payloadがString/任意payloadの場合は固定fallback文言を使い、本文文字列を直接出力しない。panic location/thread nameは記録する。initを複数回呼ぶとhookを再設定するが、起動時一度の呼出しを想定。実際のinit回数とdata_dirの設定経路はlib側で要確認。
- applog::rejectedはCommandResult::Rejected messageをlogへ渡す。without_namesは一般的なquoted fieldを伏字化するが、ログに渡るすべてのmessageがquote delimiterで囲まれることを型レベルでは保証しない。今回のコードだけで実際の非quoted transcript leakageを立証できないため、新規findingにはせず、privacy regression testで多様なCore error textを網羅すべきテストギャップとする。
- linux_render::end_page_processはwith_webview closure内でterminate_web_processを呼び、エラーを無視。呼出し側はwindow destroy前に実行。Linux feature/target cfg、WebKitGTK version、NVIDIA driver環境でのkill/restartは静的レビューでは検証できない。
- 既存テストはalarm wait/cancel helper、applog redaction/panic/UTC、hung_page asked/answered/recording state、linux_render env decision、window_ui title/position/progressを確認。欠落はclose watcher disarm race、ping timeout/recovery、dialog中page復帰、reopen失敗、StopRecording遅延/拒否、alarm generation supersessionとwall-clock change、log rotation boundary/oversized line、init重複、recorder open/close競合、multi-monitor/DPI/OS window event。
- RES-P3-109はwatchingの解除と要求sequenceの再確認を並行させる決定的な単体テストを追加し、close requestをwatcher終了境界に注入してfallback watcherが必ず存在することを確認する。
- 3-passで新規P0/P1/P2なし。新規P3はRES-P3-109。

### Batch 98 判定
| 対象 | 判定 | 留意点 |
|---|---|---|
| alarm.rs | 3-pass | generation cancellation / wall clock / StayAwake |
| applog.rs | 3-pass | redaction / panic hook / rotation / sink |
| hung_page.rs | 3-pass | close fallback / ping / reopen lifecycle |
| linux_render.rs | 3-pass | NVIDIA detection / self exec / WebKit process |
| window_ui.rs | 3-pass | close guard / recorder window / taskbar / notification |
| 新規P0/P1/P2 | なし | 実機/OS差分は未検証 |
| 新規P3 | RES-P3-109 | watcher終了と新規close requestのlost-wakeup race |
| 実行検証 | 未実施 | cargo test/clippy、Linux NVIDIA、Windows/macOS、multi-monitor/DPI、Tauri window integration |

### 5回完了目標とcoverage管理
- 残り5回をBatch98〜102として実施する。Batch99〜102では対象pathを大きな機能群単位にまとめ、各ファイルについてPass1/Pass2/Pass3の証跡とbaseline blob SHAを記録する。関連参照pathは主対象から分離する。
- baseline recursive treeは947 blobs、tree.truncated=false。過去Batchの対象節形式が統一されていないため、本文全体のpath出現数をcoverage数として扱わない。Batch 1〜98の明示対象pathを節単位で正規化し、baseline treeと照合した重複排除済み台帳を作る。
- **Batch98時点で未検査/未証跡領域は残存。全域完了とは報告しない。** 5回目のBatch102終了時に947 baseline blobsそれぞれの3-pass証跡または明示的な除外理由を照合し、未検査が0の場合のみ完了と報告する。5回で全域に届かない場合は未検査pathを正確に残し、完了とは報告しない。
- コード修正、テスト実行、CI実行、mainマージは行っていない。

**結論:** Batch98は5ファイル・1,198行を3-pass静的レビュー。RES-P3-109を新規記録。コード修正なし、テスト/CI/実機検証なし、mainマージなし。


## Batch 99: 終了フロー・メディア取り込み判定・Partial表示バッファの3-passレビュー（2027-01-02）

### 対象（baseline 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232）
- apps/desktop/src/app/closeFlow.ts（173行、blob ad08fd5131b977aa6563262f8b2361d5e947bcfa）
- apps/desktop/src/app/closeFlow.test.ts（297行、blob 04a8c28e7d1f9414ad8a047c42bcc7ccd0345703）
- apps/desktop/src/app/importFlow.ts（67行、blob 32fa751739cca88fa2f8d6a67cb78e405e16a609）
- apps/desktop/src/app/importFlow.test.ts（51行、blob 1e120cc22d5c842d21bb0ef84dec2e495362898f）
- apps/desktop/src/app/partialDisplay.ts（53行、blob 3284341f0fa7147880f830f8ea23729b4ed0b1cd）
- apps/desktop/src/app/partialDisplay.test.ts（41行、blob f27dd5fdc1f4d95a9eb808f86e15eb995e5a9f46）
- 合計6ファイル・682行。各ファイル本文とblob SHAをbaselineから取得。useDocumentSession.ts（427行、blob a185b2564706998040c5dad5c6d7c96c40045113）、AppShell.tsx（1,043行、blob 56b4379fe46cf7446a00428fe4e8021a80e528e6）、CoreEvent生成/契約、ui-state-contractは統合境界の参照のみであり、Batch99の対象ファイル数には含めない。

### Pass 1: API契約・状態遷移・データフロー
- closeFlow.saveThenClose: 録音中ならStopRecordingを要求し、recording非activeまで待つ。最後の認識（running/cancellingかつjobIdなし）とsave.state=savingの終了を最大FINISH_LIMIT_MS待ち、Saveを実行。Save rejected/SaveLocationRequired、save failed、保存後に再認識が再開した場合の再保存を追跡。
- closeRequestHandler: commitDraftsをCOMMIT_LIMIT_MSまで待ち、拒否/例外/timeoutなら初回は終了を止めて警告。2回目は未確定入力を失う可能性を明示してblockers確認へ進む。timeout後の未完了promiseをlateに保持し、完了まで次のcommitを開始しない。inFlightで同時close requestを集約。
- closeFlow.test: StopRecording→最後のASR→Save、保存中/失敗/保存先キャンセル、再認識再開、timeout、commit拒否/例外、同時close、late promise完了と再要求を確認。
- importFlow.canImportはsupported/environmentDependentのみ許可。VERDICT_LABELはverdict全値のRecord。suggestedProjectNameは最終dotで拡張子を置換。sourceFolder/joinPathはslash/backslashの簡易処理。resolveImportFolderは元ファイル親フォルダまたはtempDirを選択。formatBytesは1024単位でB〜TB表示。
- importFlow.testはverdict全種、null、通常のWindows path、slash path、拡張子なし/先頭dot、通常byte表示を確認。
- PartialDisplayBuffer: pending Partialを保持し、同一jobId内の古いgenerationを破棄。clear(jobId)はpendingが同じjobのときだけpendingをnull化し、clearedJobIdを記録。markScheduledはrAF予約の重複を抑止、takeForPaintでflush flagを解除し、clear markerがあればnullを返す。
- useDocumentSession統合ではPartialUpdatedをpush、PartialClearedをclearし、どちらも同一schedulePartial経路でrequestAnimationFrameを1つ予約。flushPartialはtakeForPaintの結果をReact stateへ反映。cleanupは購読解除とrAF cancel。
- CoreEvent生成契約にはイベント配送順保証の記述がある。ui-state-contract v0.43では一部チャンネルFinal後も他チャンネルpartialが残る場合PartialClearedではなくPartialUpdatedが届くと規定。v0.60ではlivePartials無効化時にPartialClearedを送る契約。

### Pass 2: 並行性・異常系・リソース・境界値
- closeFlow: StopRecording rejectedは終了を中断するが、accepted後のrecording inactive待機にはこの関数内のtimeoutがない。FINISH_LIMIT_MSは最後のASR待ちに限られ、録音停止待ち/Save command/保存完了待ちには適用されない。保存の完了を確認せず閉じる危険を避ける設計とのトレードオフであり、waitForが永久に解決しない異常状態ではclose操作が停止する。状態配信停止時の回復契約はuseDocumentSession/AppShell側のstatus resyncを含む統合テストが必要。新規findingにはしない。
- saveThenCloseのfinish timerは一度expiredになった後も再認識を待たずにSaveするが、Saveそのものとsave.state遷移の確認は待つ。これは「残りの認識を待ち続けず、現在までの結果を保存して閉じる」仕様と整合。保存完了まで無期限待機することを認識timeoutの漏れとして誤検出しない。
- closeRequestHandlerのlateはtimeout後もworkの完了を監視し、finallyでlateを解除。拒否(false)で終わった場合も次のclose requestで再commitし、timeout後に遅れて成功しても自動closeしない。2回目の確認でのみ未確定テキスト喪失を許容するため、遅延完了が勝手に画面を閉じる競合は見当たらない。
- ただしdeps.commitDrafts自体が同期throwするケースはcloseRequestHandler外側catchが処理し、lateには残らない。Promise rejectionはtimeout後にcatchでログ化。inFlight解除はfinallyで保証。console.errorにerror objectを渡すが、今回の経路で利用者本文を含むエラーかはcommitDrafts producer次第であり、ログprivacyの横断確認対象。
- importFlow.sourceFolderはslash index<=0の場合にpath全体を返すためPOSIX root直下のファイル（/a.wav）では親folderが/ではなく/a.wavとなる可能性がある。Windows drive root（C:\a.wav）はslash index=2でC:を返す。今回の関数は簡易パス文字列処理で、path parserとしての完全性を約束していない。実際の利用元はAppShellであり、POSIX root pathのimport時に誤った保存先を作るかを統合確認する必要がある。既存RES-P3-068はFilePicker breadcrumb root slashであり別箇所。ここはimport path helperのテスト不足として記録し、実利用での誤動作が未立証のため新規findingにはしない。
- suggestedProjectNameはfileNameが空ならuntitledへfallbackするが、fileNameが"."の場合はstem空でuntitled。複数dot/hidden fileでは最後のdotを拡張子区切りと扱うため、".hidden"は".hidden.vdoc"、"archive.tar.gz"は"archive.tar.vdoc"。UIの意図するファイル名ルールとしてテストを追加すべき。path traversalはこの関数の入力がbasenameである前提であり、関数単体ではbasename制約なし。AppShell側fileNameOfがbasenameを渡す。
- formatBytesは負数を"-1 B"、NaNを"NaN B"、Infinityを"Infinity TB"として表示し、巨大有限値でもTBに留める。AudioInspectionView.sizeBytesの契約上の値域/producer validationに依存。実際のUI値はCore inspectionから供給されるため、今回の関数だけで危険な割当やクラッシュは起きない。境界値テスト不足として記録。
- PartialDisplayBuffer.clear(jobId)はpendingが別jobならpendingを保持する一方、clearedJobIdは常にjobIdへ更新する。したがって別jobのpendingがある状態でclear(oldJobId)を受けてtakeForPaintするとnullを返し、別jobのpendingを一度のpaintから落とす構造。ただし現行UI-state契約はイベント配送順を保証し、部分結果表示が一つの現在jobに束ねられる設計。並行する別jobのPartialUpdated/PartialClearedが同一bufferへ交差する実行があるかはCore job schedulingの全域確認が必要で、今回の証拠だけで実害を断定しない。異なるjobIdのpending保持/clear交差テストが存在しないためテストギャップとして残す。
- PartialDisplayBuffer.pushはpush時にclearedJobIdを無条件null化する。clear(jobId)後に同jobの遅延PartialUpdatedが届けば表示が再出現し得るが、CoreEventの順序保証とCore側generation検査/terminal clearの発行順が前提。transportの順序保証を無視して「遅延イベント」バグと誤判定しない。generation比較は同じjobId内のみで、job切替時のgeneration再利用を許す設計。
- PartialDisplayBufferはpendingをtake後も保持する。次のrAFが予約されていない限り同じPartialがReact stateに再設定されない。clear markerは一度消費される。pendingの参照を複製しないため、buffer自体のメモリ量は最新Partial一つに制限される。PartialView.text/othersのサイズ上限はCore契約に依存し、今回のbufferはcopy/concatしない。
- P0/P1/P2の新規指摘なし。新規P3なし。テストギャップを記録。

### Pass 3: cross-file / adversarial / false-positive / regression
- closeFlow AppShell接続ではcommitDraftsRefを通じ編集画面のdraft commitを呼び、終了要求時にcommit拒否なら閉じない。closeFlow.testの同時要求/timeoutケースはlate promiseの自動close防止を確認。saveThenCloseは別の「保存して終了」経路であり、CloseGuardの単純close requestと混同しない。
- saveThenCloseはrecordingActiveがtrueならStopRecordingを送信し、stateがstoppingなら重複送信しない。recording stateがidle/errorの場合は停止commandを出さない。asr.jobIdがある全体ASRはresumableとしてfinish待ち対象から除外。jobIdなしのrunning/cancellingのみ待機する。
- saveFailedSince(before)で今回の保存に起因する失敗を見分ける。save.stateがsavedなら成功。before statusがnullのときの失敗比較やstatus resync遅延はtrimSave.tsとStatusView revision contractに依存し、今回対象外の境界として残す。
- closeRequestHandlerの拒否後2回目は、commit失敗/timeoutならreasons先頭に入力喪失警告を追加し、blockersが空ならclose、あればconfirmへ渡す。committed=trueならrefused=falseに戻し、通常blockersだけを確認。commit後のblockers取得は最新関数を呼ぶため、古いReact closureを固定しない。
- importFlow.canImportはinspection=nullを拒否し、environmentDependentは「このPCでデコード可能」なら許可するコメントと整合。AudioInspectionViewのpath/fileName/format/sizeの整合性検証はこのhelperでは行わず、Core inspection producerの責務。path joiningはURL/path canonicalizationではなく、Windows/Unixの表示・既定保存先用文字列合成。
- importFlow testはroot path、UNC、mixed separator、empty path、"."、複数dot、負/NaN/Infinity bytes、TB上限をカバーしない。関数の契約と利用元を確認し、単独でP2/P3実害を確定できないため追加findingなし。
- PartialDisplayBuffer testsはgeneration上書きと200件pushの最新値保持のみ。clear(jobId)の同job/別job、clear後push、job切替、markScheduled/takeForPaintの予約解除/再予約を確認しない。useDocumentSessionはイベント順保証に依存するため、CoreEvent順序保証の破れを前提にした誤検出はしない。job切替・clear交差のproperty testを推奨。
- CoreEvent generated contractのコメントはdelivery order guaranteed。Core contract event.rsとrecognition.rsがPartialClearedを生成し、ui-state-contractが同時チャンネルpartialの継続動作を明記。今回のbuffer内の別job交差は、複数jobが同時にPartialを出せる場合に限って実害化するため、scheduler側の同時partial保証を確認してからfinding化する。
- Batch96 RES-P3-108（draft projection timeout/retry）は別経路でありcloseFlowのcommit timeoutとは重複しない。既存RES-P1-001のreservation draft commit failureもcloseFlowの正常系で解消されたと断定しない。予約経路のcommitDraftsは別関数であり、失敗伝播を継続監査する。
- 3-passで新規P0/P1/P2/P3なし。テストギャップ: import path root/basename/boundary、PartialDisplayBuffer clear/job interleaving、saveThenClose waitFor never-settles/timeout semantics。

### Batch 99 判定
| 対象 | 判定 | 留意点 |
|---|---|---|
| closeFlow.ts | 3-pass | close/save/late promise lifecycle |
| closeFlow.test.ts | 3-pass | timeout/concurrency/retry tests |
| importFlow.ts | 3-pass | verdict/path/name/size helpers |
| importFlow.test.ts | 3-pass | normal cases; path/boundary gaps |
| partialDisplay.ts | 3-pass | job/generation/clear/rAF buffer |
| partialDisplay.test.ts | 3-pass | generation only; clear interleaving gap |
| 新規P0/P1/P2/P3 | なし | 未証明の並行job仮説はfinding化せず |
| 実行検証 | 未実施 | Vitest/typecheck/build/Core event integration/real file paths |

### 残り4回のcoverage計画
- Batch99完了時点で残り3回（Batch100〜102）。baseline treeは947 blobs、tree.truncated=false。
- 過去Batchの対象path表記揺れがあるため、全文path mention 188件などの単純な文字列出現はcoverageに使用しない。明示対象節の正規化済み台帳は未完成であり、現時点の厳密な累積review済みpath数は未確定。
- Batch100〜102は大きな未レビュー機能群を優先し、各pathのPass1/2/3証跡とblob SHAを記録する。全947を4回で完了できる根拠はまだないため、最終回で未検査が残る場合は完了を偽らず、正確な残存領域を報告する。
- コード修正、テスト実行、CI実行、mainマージは行っていない。

**結論:** Batch99は6ファイル・682行を3-pass静的レビュー。新規findingなし。テストギャップを記録。コード修正なし、テスト/CI/実機検証なし、mainマージなし。


## Batch 100: Backend契約・MockBackend・購読/編集/バッチ操作の3-passレビュー（2027-01-02）

### 対象（baseline 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232）
- apps/desktop/src/backend/Backend.ts（177行、blob e2285ee06e6cb1e79743539315642535cdfba790）
- apps/desktop/src/backend/channelSubscription.ts（102行、blob d1b18df194f3f0a083feffe421afe93d2b9876c1）
- apps/desktop/src/backend/channelSubscription.test.ts（115行、blob 98d897530bc92cf76d44e6e0090a2d29594cde9b）
- apps/desktop/src/backend/index.ts（22行、blob 50fb839f1a25471ca87548ed3d509588543b552e）
- apps/desktop/src/backend/mock/MockBackend.ts（1,358行、blob 9c348a3e67985b51eee80f951b6593985672d04e）
- apps/desktop/src/backend/mock/batchOps.ts（440行、blob 69a4eb747d65bdda0dd628296affb2c3e224ae30）
- apps/desktop/src/backend/mock/changeLog.ts（46行、blob b4363b5aedac5503379945bfc3011ba8aca800a4）
- apps/desktop/src/backend/mock/editOps.ts（1,031行、blob 70982346de72e80991a0f63810ebf2bcdb193a9a）
- apps/desktop/src/backend/mock/importCheck.ts（60行、blob 7daba916bf0b37f595e546cc50b005872a90cc6e）
- apps/desktop/src/backend/mock/inputDevices.ts（169行、blob a8cb707c52083156449d24efc3b781df3ff14e9a）
- apps/desktop/src/backend/mock/mockFs.ts（75行、blob f8113756ee53517391e26c4d3486a03beb771a39）
- apps/desktop/src/backend/mock/projectState.ts（149行、blob 4c45c0e851078162e0f9b93b4c67315d6b333e58）
- apps/desktop/src/backend/mock/recognitionOps.ts（311行、blob 9472d3b8243da1dc5b6cdd002dfe60bb6c08dd6e）
- 合計13ファイル・4,055行。baseline refから各ファイル本文とblob SHAを取得。Backend contract、購読retry、Mock command dispatch、timer cleanup、DocumentPatch/DocumentSnapshot、batch/edit/input-device state transitionsを確認。本番Tauri backendとCore実装は境界参照であり、今回の主対象には含めない。

### Pass 1: API契約・状態遷移・データフロー
- Backend interface: invokeはaccepted/rejectedのみを返し、状態はsubscribeイベントで伝える。subscribe直後にDocumentSnapshot、順序保証あり。DocumentPatch欠番はGetDocumentSnapshotで再同期。高頻度Streamは間引き可。Optional OS dialog/file drop、file APIs、recorder window、alarm、launch filesなどのcapability contractを列挙し、Tauri/Mock差を確認。
- backend/index: isTauri()でTauri/Mockを切替、URL queryまたはhashからScenarioNameをallowlist選択し、未知scenarioはidleへfallback。
- channelSubscription: generation tokenで旧channelのhandlerを無効化。open遅延中にstopされたらopen完了後にclose。失敗は指数backoffでretries回、最終failed。stop時はretry timerをclear、active subscriptionをclose。状態遷移pending→ready/failed/closed。
- MockBackend: subscribeはhandlersへ登録後、snapshotをqueueMicrotaskで配送。invokeは状態変更後にCoreEventをqueueMicrotask配送。command handlerをproject/settings/batch/recognition/edit/input-device等へ分配し、Mock scenarioで録音/再生/partial/recognitionを疑似進行。
- Mock timer群: batch scenarioの2秒timer、recognition timer、recording/playback/input level stream timerを追跡。clearStreamTimers/clearRecognitionTimers/clearBatchTimersの利用箇所とBackend APIにdisposeがない点を確認。
- batchOps: EnqueueBatchは空配列拒否、jobをqueued追加し先頭queuedをrunning化。Pause/Resume、CancelBatch/CancelBatchJob、RetryBatchJob/RetryFailedBatch、Relocate/Removeをstate transitionとして追跡。advanceRunningBatchはrunning jobをcompletedへ、次のqueuedをrunningへ昇格。
- editOps: stale revision拒否、save中拒否、cross-segment edit、split/break paragraph、CreateChunk/ClearRange/ExtractChunk、Join/Merge segments、MoveSegmentBoundary、MergeChunks、AssignSpeaker、ReplaceInSegments、review/note、speaker delegationを追跡。DocumentPatchのbaseRevision/docRevision、undo、dirty、StatusChangedを確認。
- inputDevices: selected/default/meeting state、channel bounds、level test timer、device changeでtest stop、InputDevicesChangedとInputLevel streamを確認。
- changeLog/projectState/mockFs/importCheck: mock-only history accumulation and 1000 event cap, sample project fixtures, mock path tree/download, extension-based inspection verdictを確認。

### Pass 2: 並行性・異常系・リソース・境界値
- **新規 RES-P3-110**: Mock batchのRetryBatchJob/RetryFailedBatchはfailed/interruptedをqueuedへ戻すだけで、running jobが無い場合に最初のqueuedをrunningへ昇格しない。MockBackendはbatch scenarioで2秒ごとにadvanceRunningBatchを呼ぶが、advanceRunningBatchはrunning jobが存在しなければ即returnし、queued jobを起動しない。したがって全ジョブがfailed/interrupted/completed/cancelledでrunningが無い状態からRetryBatchJob/RetryFailedBatchを実行すると、UI上はqueuedのまま永久停止する。既存running jobがある場合のみ、そのjob完了時に次のqueuedが起動する。Mockのバッチ再試行表示/操作の不整合でP3。コード修正・再現テストなし。
- **新規 RES-P3-111**: mock editOps.ts::commitCutは新規Chunk IDと、範囲切断時の右側Chunk IDをnewSegmentId()で生成する。newSegmentIdはid("s", ...)を返すため、ChunkView.id/chunkIdsにSegment用prefixのIDが混入する。通常のsplitChunkAtはid("c", ...)を使うため生成規則が不一致。CreateChunk/ClearRange/commitRecut等のMock経路で発生するMock contract fidelity issue。IDが単なるopaque stringとして許される可能性はあるが、同一Mock内でChunk ID生成規則が不統一であり、シナリオ/テスト/デバッグ上の誤認を生む。P3。production Coreへ影響すると断定しない。コード修正・再現テストなし。
- channelSubscriptionのretry timerはdelayMs * 2**tries。retries=0なら初回失敗で即failed。openがresolve後にclose済み/世代不一致ならclose(id)を試行。close失敗は握りつぶす設計。handlerが同期throwするとchannel producerのイベント配送スレッドへ伝播する可能性はあるが、購読helperの責務外でありfindingにしない。
- channelSubscriptionはactive subscriptionIdを一つだけ保持し、attempt再試行はopen reject時のみなので、成功したidを上書きする並行attemptは作らない。古いchannel handlerはgeneration mismatchでdrop。retry timer fire直後にstopしてもattemptはclosedを確認する。試験は登録遅延完了、retry、旧channel抑止、timer clear、最終failedを確認。
- MockBackendには全体dispose/unsubscribe timer APIがない。Mock instance作成時にscenario=batch timerが開始し、recognition/input level/recording/playback timerもcommandで生成される。画面/Storybook lifetimeとinstance lifetimeが一致する想定だが、テストでinstanceを多数生成して破棄する場合にtimerが残る可能性がある。個別timer cleanup関数はあるものの、MockBackend公開APIから呼べない箇所がある。現行利用がアプリ/Storybook session singletonか不明なためP3候補のテスト/ライフサイクルギャップとして記録し、実際のリークを確定しない。
- MockBackend emit/emitStreamはqueueMicrotaskでhandlerを順に実行する。handler throw時は後続handler/eventが同一microtask内で実行されない可能性があるが、Tauri event dispatcherとの同等保証が不明。テスト用mockのイベント配送意味論としてエラー隔離テストがない。新規findingにはしない。
- batchOpsのCancelBatchはrunning/queuedを即cancelledにする。Mockでは実workerやpublish stageはなく、timerはadvanceRunningBatchがrunningなしでreturnするため、Core RES-P2-029のactive worker cancellation raceをこのMockコードに転写して指摘しない。
- batchOpsのEnqueueBatch IDはDate.now()+index。異なるEnqueueBatch commandが同一msに同じindexで実行されるとID collisionし得る。JS command invokeは同期処理だが、同一tickに連続呼出し可能。UIは通常一回のenqueueにまとめると考えられるが、同時複数enqueueはAPI上禁止されていない。Mock専用のID uniqueness riskとしてP3相当候補。ただし時刻同値を再現する試験なし、production Coreは別ID generatorのため新規確定findingにせず、test gapへ記録。
- editOps::commitCutはchunk ID prefix不整合のほか、newSegmentIdのserial counterをchunk生成でも消費するため、後続Segment IDが飛ぶ。連番欠番自体は安全性問題ではない。CreateChunkは既存Segmentの重なりを拒否するが、音声totalSamples範囲/既存chunk重なりはcommand producer/Core contractに依存し、このMock関数単独で全境界を保証しない。
- editOps::outsideOfは時間区間を文字数へ等間隔写像し、切断後のspeakerSpansを先頭speaker一つへ平坦化。コメントも時間と文字を等間隔と仮定するMock approximation。production Coreの正確なalignment動作として扱わない。範囲境界、ゼロ長segment、複数speaker、non-monotonic segment順のテストが不足。
- editOps::ExtractChunkは選択境界を後端から分割し、同じsegment内の両境界でも元IDを保持する左側を基準に後続の前側splitを行うため、indexずれの懸念を検証。extractedSegmentsは同一segment範囲をindex/countへ変換し、後端split→前端split後に選択区間がindex+1となるケースを確認し、誤検出としない。
- editOps::MergeSegmentsはdocument orderで隣接することを検証し、最早時刻のspeakerを継承。segment time orderとdocument orderが異なる場合の意味はCore contractに依存。MergeChunksもdocument chunk order隣接を確認。lockedチェックの抜けがある操作はMock fidelityの観点でテスト不足だが、Core側command validationの代替ではないためP2へ昇格しない。
- inputDevices.SetInputChannelsは負のchannel indexを拒否せず、upper boundだけを検証する。UIは0-based channel indexを送る前提で、負値が実経路から送られる証拠なし。Mock fuzz test gapとして記録。meeting ID parserは余分なseparator fieldを無視するが、IDはUI内部で生成するためfindingにしない。
- changeLogは全recordをメモリ保持し、eventは最新1000件だけ返す。omittedは常に0であり、totalは全件数。長時間Mockで編集を繰り返すとメモリが増えるが、Mock lifetime/実用範囲の上限がなく、Mock-only P3候補としてテスト/設計ギャップを記録。
- P0/P1/P2新規なし。新規P3はRES-P3-110/111。

### Pass 3: cross-file / adversarial / false-positive / regression
- Backend interfaceのsubscribe直後snapshot/ordered eventsとchannelSubscription再接続後のsnapshot再送契約を照合。channelSubscriptionはopen成功後にready通知するが、snapshot自体はCoreがsubscribe登録時に送る責務。再接続の途中で受けた旧generationイベントはhandlerでdropし、再接続snapshotで状態を再構築する設計。
- createBackendはTauri環境判定を先に行い、Mock scenarioはURLの許可リストから選ぶ。scenario文字列を任意コード/パスへ渡さない。
- MockBackendのinvokeはproject/settings/batch handlersを先に呼び、edit/recognition commandのreadonly gateを後段で適用する。各handlerは対象commandのみを処理し、nullなら次のhandlerへ進む。未知commandはNotImplemented。handler orderingとmutator closureのdocument/status参照を確認。
- Batch Retry P3-110をMockBackend timerに接続して再検証。batch scenarioのtimerはadvanceRunningBatchのみを呼び、retry command handlerはqueued化だけを行う。runningがないと永続queuedになる条件を確認。実際のUIがRetry後に別commandを送る経路は対象13ファイル内にないため、mock内部で完結する問題と判定。
- Chunk prefix P3-111をCreateChunk/ClearRange/commitRecut→commitCut→ChunkView/SegmentView.chunkIdsへ追跡。right split chunkも同じnewSegmentIdを使用する。通常のsplitAtはsplitChunkAtからc-prefixを採番するため、同じMockのchunk ID形式が操作経路で不統一。production CoreのID仕様と混同しないようMock限定と明記。
- MockRecognition timersはCancelJob後に旧timer callbackがrunning checkを見てinsertHeardを抑止する。timer arrayには完了済timerが残り、clearRecognitionTimersは配列内の全timerをclearして配列を空にする。大量再認識を続けるとtimer handleが蓄積するが、Mock session限定でありP3のmemory hygiene候補。test/long-session未実施。
- MockInputDeviceのSetInputDeviceは変更時にlevelTest timerを停止し、同一device再選択でもstopしてからstate更新。SetInputLevelTestは先に既存timerを停止し二重intervalを防ぐ。MockBackendがdestroyされても自動clearされない点は上記lifecycle gapと共通。
- MockChangeLog.recordはSegment ID単位の差分を保存し、text以外のspeaker/metadataだけ変わった場合はrecordを作るが、record payloadはbefore/after textだけなので変更内容の説明が限定的。これはmock history fidelityであり、Core historyの仕様と混同しない。
- mockFsはMapにある既知dirだけ列挙し、writeFileは親dirが既知の場合のみ一覧更新し、常にdownloadBytesを呼ぶ。path canonicalization/symlink/securityを模擬しない。実filesystem security issueへ外挿しない。
- importCheckは拡張子・ファイル名の文字列だけでverdictを決める。missing/broken substring判定がsupported extension判定より先であるため、ファイル名にmissing/brokenが含まれる正常音声をunreadable/broken扱いするが、Mock scenario fixtureとして意図的な判定用。実ファイル内容を検査するものではない。
- EditOpsのDocumentPatchはcrossSegmentEdit/MoveSegmentBoundary/MergeSegmentsなど差分patchを発行し、他の複雑操作はDocumentSnapshotを発行。revisionは各mutationで+1。save中拒否が全編集コマンドで一貫しているわけではなくMock command coverageに差がある。production Core validationへ依存するため、Mock限定で新規P2としない。
- 既存RES-P2-021/022/023（実Frontend selection/draft path）、RES-P2-024 timeline order、RES-P3-108 draft projection timeoutは本Mockの編集操作と別責務。今回のMock approximationを既存findingの解決/再発と誤認しない。
- 既存RES-P2-029 batch cancel raceはCore worker/publish lifecycleの問題。本Mock batch timerは実workerを持たないため再評価対象外。
- 3-passで新規P0/P1/P2なし。新規P3はRES-P3-110/111。その他はMock限定のテスト/長時間session改善候補。

### Batch 100 判定
| 対象 | 判定 | 留意点 |
|---|---|---|
| Backend.ts / index.ts | 3-pass | UI/Core contract boundary and backend selection |
| channelSubscription.ts / test | 3-pass | generation/retry/late-open/close |
| MockBackend.ts | 3-pass | command routing/events/timers/lifecycle |
| batchOps.ts | 3-pass | retry queue promotion gap |
| editOps.ts | 3-pass | text/time/chunk/segment mutation mock fidelity |
| changeLog.ts / projectState.ts / mockFs.ts / importCheck.ts | 3-pass | mock history/fixtures/filesystem/inspection |
| inputDevices.ts / recognitionOps.ts | 3-pass | device and recognition timers |
| 新規P0/P1/P2 | なし | production Coreへの外挿なし |
| 新規P3 | RES-P3-110/111 | Mock retry queue stall / chunk ID prefix inconsistency |
| 実行検証 | 未実施 | Vitest/typecheck/build/Storybook/Mock long-session/Core parity |

### 残り3回のcoverage計画
- Batch100完了時点で残り2回（Batch101〜102）。baseline treeは947 blobs、tree.truncated=false。
- 計画書内のbacktick付き完全path文字列は188件しかなく、過去Batchの対象節が表記揺れするため、これはreview済みpath数ではない。未検査候補数759も単純な未記載数であり、対象節に別表記で記録されたファイルを含むため、真の未検査数ではない。正規化台帳は未完成。
- Batch101/102では未レビュー候補の本番Core/契約/永続化/テストを優先し、各対象にbaseline blob SHAとPass1/2/3を記録する。残り2回で947すべての3-passを終えられるかは未確定。最終回にexact path mappingを再確認し、未検査0の場合のみ完了と報告する。
- コード修正、テスト実行、CI実行、mainマージは行っていない。

**結論:** Batch100は13ファイル・4,055行を3-pass静的レビュー。RES-P3-110/111を記録。コード修正なし、テスト/CI/実機検証なし、mainマージなし。


## Batch 101: Batch公開/復旧・編集ジャーナル・AAC/ASR FFI・Windows起動境界・契約型の3-passレビュー（2027-01-02）

### 対象（baseline 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232）
以下15ファイル・4,608行をbaseline refから取得し、各blob SHAを固定してレビューした。計画書の既存箇所に完全path表記がない候補を優先した（ただし過去の対象節の表記揺れがあるため、過去Batchで絶対に触れていないと断定する意味ではない）。
- crates/batch/src/publish.rs（455行、blob 88d091c8bcbaede43a3adee09e6fbb8551bad1b6）
- crates/batch/src/staging.rs（449行、blob a3d8b84f6db7370af7eb493fec1e864ca44f2a36）
- crates/app-core/src/actor/edit_journal.rs（751行、blob 6568c54609e5a0c816fbcc99dd17baa530e42333）
- crates/aac-encoder/src/lib.rs（130行、blob 02bacdb4cb0577986010707710b1ad1545b8f771）
- crates/aac-encoder/src/media_foundation.rs（301行、blob ce0261384b760134de9372a132bd560c65d67ace）
- crates/asr-adapter/src/engine.rs（472行、blob b0aa6c0a336275ba4f53e61ce07efcf81bc7fa74）
- crates/os-process/src/lib.rs（14行、blob d6514d3c62ed54e6bad5570ce5ccb2252a98d962）
- crates/os-process/src/win.rs（130行、blob caad421f4b8d0882407882f396e7f04ee32f3d09）
- crates/startup-splash/src/lib.rs（107行、blob 95ba49a62baccfcc7cfff1c025f3a876fe68c504）
- crates/startup-splash/src/win.rs（330行、blob 877eaebb233e5d89956561eba87e6ee09037a6a6）
- crates/contract/src/common.rs（46行、blob 1cac9e70d03c7a617ce91e8c61a018a89fde99ea）
- crates/contract/src/document.rs（301行、blob ea61d81ea7b8cd3f54a3acd0f5c8c1976b32f8c0）
- crates/contract/src/event.rs（968行、blob 7d771b0dad6bc861cee09de2795dde74c6c2c965）
- crates/contract/src/wire.rs（61行、blob b9dc198bb680291edad67126a6ec83312ff1fb37）
- crates/contract/src/lib.rs（93行、blob 8e6a454445dce4d82966ff549e462cfe96de536b）

### Pass 1: 責務・制御フロー・不変条件
- publish.rs: stagingの所有権stamp確認→VDoc open検証→SHA-256/size取得→公開予定をDBへ永続化→非上書きlink/rename/copy→親directory sync→staging片付け→DB completeの順序を確認。AlreadyExistsのみ番号繰り上げ。SyncDurability unavailableはUnconfirmedとしてstagingとDB記録を保持。Fault points AfterRecord/AfterLink/SyncFails/AfterSync/AfterUnstageを追跡。
- staging.rs: staging所有権をstampまたは公開先と同一file identityで判定。symlink_metadataでsymlink自体を扱い、専用workspaceへ移動後に再検査し、所有権を確認できるファイルだけ削除。置換・同一内容の別ファイル・途中停止・再実行・symlink・権限不可をテストで確認。
- edit_journal.rs: periodic writerをactorが一つだけ保持。writerのJoinHandleとwriting_path/keyを記録し、失敗時はjournal path単位でexponential backoff。shutdownは共通deadlineまでjoinし、timeout時はwriting/ownershipを保持。終了時に最後のsnapshotをdurableになるまで同期retryし、unfinished saveではheld project lockからvdoc_pathを補完。復旧後は保存が成功したときにapplied journalを削除。
- aac-encoder: Windows以外はunavailable stub。入力レート44.1/48kHz、1/2chを検証し、interleaved frame境界を検証。f32→PCM16変換はNaNを0、±Inf/範囲外をclamp。ブロック上限65,536 frame。
- media_foundation.rs: COM MTA init→MFStartup→SinkWriter構築→PCM input/AAC output media type→BeginWriting→block単位sample timestamp/duration→Finalize→COM/MF shutdownを追跡。write失敗後はwriterを再利用せずfinishも拒否。writer fieldがSessionより先にdropされる宣言順を確認。
- asr-adapter/engine.rs: raw engineとcallback contextの所有関係、callback event copy、panic境界、create readiness、destroy時のcallback停止、PCM push/flush/drain/reset/new_session、runtime option、JSON/string buffer、voiceprint import/exportを追跡。Engineはraw pointerを持ちSendでなく、LiveEngine側で直列化する設計。
- os-process: OpenProcess後にGetProcessIdでPID完全一致を検証し、PID切り捨て/別プロセス誤認を防止。WaitForSingleObjectで終了済みhandleを非稼働扱い。FILETIME→.NET ticksのepoch加算をchecked_add。
- startup-splash: showはbest-effort thread spawn、Dropはatomic done flag。Windows threadがwindow class/register/create/place/show/timer/message loop/paint/destroyを一貫して所有。WM_TIMERでdone/limitを検査。
- contract: SamplePos/u64をJS safe integer制約付きserdeで送受信。DocumentViewはchunks時間順、segments本文順、DocumentPatchはbase/doc revisionと連続block置換、CoreEventは順序保証・snapshot/patch/partial/final/status/command結果を表す。CONTRACT_VERSION 0.66.0とTypeScript export entryを確認。

### Pass 2: 並行性・耐久性・境界値・異常系
- **新規 RES-P2-037**: Batch publishが公開先を作成した後、DB completeまでの間に公開先pathnameを外部プロセスが置換できる。publish.rs::finishはlink_new成功後にsettleへ進むが、settleは親directory syncの後、公開先のfile identity/size/SHA-256を再検証せずdiscard_staging→db.completeを実行する。Unixではlink/rename/copy後に別プロセスが同じpathnameをunlink/renameで置換できる。staging側は元のstampが一致するためdiscard_stagingが削除し、DBは置換されたファイルのpathnameをCompletedとして記録し得る。結果として正しいstaging成果物を消した後、利用者の別ファイル/不正な成果物を完了出力として表示する可能性。初期のno-clobberは「作成時に既存ファイルを上書きしない」保証であり、公開完了までのpathname identity保持ではない。P2（公開成果物の完全性/完了状態誤表示）。OS race reproduction/testは未実施。修正しない。
- **新規 RES-P3-112**: startup-splash/src/win.rs::runはSetTimerの戻り値を検査しない。SetTimerが失敗して0を返すとWM_TIMERが来ず、GetMessageWが待ち続ける。Splash::dropはdone atomicを立てるだけでthread/window messageをwakeしないため、limit経過後もsplash thread/windowが閉じない。OS timer資源枯渇など低頻度の異常系。P3。SetTimer失敗注入テストなし。修正しない。
- publish.rsのfirst_freeはPath::existsで先行検査するが、dangling symlinkや検査後の競合はlink_newのAlreadyExistsで次番号へ進む。hard_link/rename persist_noclobber/create_newは初回の既存ファイル上書きを防ぐ。問題はその後のpathname置換を完了直前に検査しない点に限定。
- copy_newはcreate_newで排他作成し、copy/sync失敗時はsame_file Handleで自分が作ったpathnameか確かめてから削除する。失敗時の他者ファイル削除は抑止。ただしcopy成功後〜settle完了の置換競合は上記P2-037に含む。
- staging.rsのworkspaceはUnix 0700、TempDir名はJob ID prefix＋random suffix。Moved後に所有stampを再検査し、他者ファイルは元へ戻す/asideに残す。leftoversのread_dir失敗は探索を諦めるが、ファイルを消す誤動作ではなく、アクセス不可の残骸を後で再検出できない可能性にとどまる。削除失敗時は場所をnoticeに含める。
- edit_journalのshutdown retryは永久に書けない媒体でgraceful shutdownを無期限に保留する。コメントと仕様上、最後の未保存snapshotを失わないための意図的なfail-safe。ユーザー操作上の待ち時間問題だが、データ損失回避とのトレードオフとして新規findingにしない。writer timeout後にwriting ownershipを保持し、shutdown journalのgeneration/serialized writerで遅延書き込みが削除済みjournalを復活させない設計を確認。
- edit_journalのretry counterはsaturating_add、指数は最大64倍、Durationは上限5秒tickの想定。別path retryを独立管理。timer spawn失敗はlog/noticeとretry経路へ戻す。shutdown writerがpanicした場合は失敗として扱い、最後のsnapshotを再書き込み。
- AAC blocksは空入力で空block、partial channel frame拒否。PCM16のcast挙動はテストで全i16 roundtripとNaN/Infを確認。Media Foundationのsample byte lengthはu32へchecked conversion、timestampはu128計算後i64へclamp。実用の音声長でoverflowしない。OS上のCOM/MF実動作は未検証。
- Engine callback contextはEngineがBox所有しdestroyの後に解放する。on_eventはC境界へpanicを返さず、eventを同期コピーしてsinkへ渡す。destroyがcallbackを停止してから戻るという外部ASR ABI前提に依存。ライブラリのWindows/Linux実機並行callback検証は未実施。push_interleavedはchannel count>0とframe alignment、i32 frame countを検証。4096 byteのedit_final返却バッファが満杯/非終端時に空配列へfallbackする経路はAPIの出力上限契約が不明なためテストギャップとして記録し、実際の切り捨てバグとは断定しない。
- os-process: PID 0はSystem Idle Processとして常にtrue。ERROR_ACCESS_DENIEDは存在true、ERROR_INVALID_PARAMETERはfalse、その他はNone。start_ticksは取得不能時None。PID reuseを避けるためプロセス開始時刻も使う設計。権限・PID raceはOS実機検証が必要。
- startup-splash: RegisterClassW/CreateWindowExW/SetWindowPos/ShowWindow/SetTimerの戻り値のうち、window nullは早期return、SetTimer失敗だけはloop終了条件に直結するためP3-112。WM_TIMER自体は描画invalidatesとdone/limitの検査に使う。GDI allocation failuresは明示検査なしだが、描画失敗/一時的表示不良として新規findingにしない。
- contract/common+wire: u64とOption<u64> serialize/deserialize双方でMAX_SAFE_INTEGERを拒否。SamplePos/Progress/DocumentView revision/patch revision/Partial generation/Event revision等へ適用。contract型自体は範囲・ID形式を全てdeserialize時に検証しないが、Coreが生成する表示projectionとcommand validationが責務であるため、契約型単独の欠陥とはしない。
- DocumentPatchはUIがbaseRevision一致時だけ適用し、欠番はsnapshot再同期する契約。ChunkBlockPatchのat/removeはu32で、Coreが生成した本文を使う。SegmentBlockPatchはafter_idとremove_idsで本文順を維持。SampleSpanのstart<=endなど意味制約はCore domain validationに委譲。
- event.rsはCoreEvent順序保証、PartialCleared/FinalCommitted/ProjectChanged/BatchChanged/ChangeHistory等のserde tag/camelCaseを確認。JS safe integer対象u64に漏れがないか検索し、frames/discarded_bytes/size等のu64フィールドにもjs_safe適用を確認。f64はserde_json非有限値を表現できず、Core側でfinite値を生成する前提。
- P0/P1新規なし。P2新規RES-P2-037、P3新規RES-P3-112。

### Pass 3: adversarial / cross-file / false-positive / regression
- P2-037をpublish→finish→link_new/rename_new/copy_new→settle→discard_staging→JobDb.completeの全経路で再追跡。Hardlink成功でもstagingとoutputは同じinodeになるが、pathnameの置換後にstaging側だけを所有stampで消せる。rename成功時はstaging pathnameが消え、output pathが置換されても復旧元が残らない。copy成功時もstagingは別に残るが、settleがstagingを消す。いずれもsettleにtarget identity/hashの再検証がない点が共通根因。再現用のFault pointはAfterLink/AfterSync/AfterUnstageだが、外部置換を注入するテストは存在しない。既存の同時publish testは「作成時のno-clobber」を検証するもので、この後段置換raceを覆わない。
- P2-037はRES-P2-034（stage-asr output path collision destructive deletion）やRES-P2-029（CancelBatch active worker race）とは異なる公開先pathname integrity issue。対象ファイルとライフサイクルが異なるため重複扱いしない。
- P3-112をSplash::show→thread::spawn→win::run→SetTimer→GetMessageW→WM_TIMER→done/limit→DestroyWindowへ追跡。Dropはatomic storeのみで、PostThreadMessage/SetEvent等の別wake経路はない。SetTimer成功時は33ms周期で終了条件を評価できる。失敗時だけ無期限waitが成立。通常起動時の成功を前提にOS資源枯渇時の低頻度P3とする。
- edit_journalのwriter completion messageとJoinHandleを照合。workerはMessage送信後にResultを返し、actor側は受信後joinするためwriterの実終了前にstateをclearしない。shutdown timeout時はhandleをdetachするがwriting path/key ownershipを保持し、最後のjournal generationが先にwrite/removeを完了するまでproject lockを保持する設計。ここはfindingにしない。
- staging.rsの「同じ内容でもstampが異なる他者ファイルは消さない」方針をpublishのhardlink経路と照合。hardlinkされたstagingとoutputは同一file identityであるため公開済みの片側名を減らす場合だけ同一性で消せる。P2-037の外部pathname置換時はstaging自体のstampが一致するため、targetが別物になったことを検出できない。
- AACのCOM/MF lifetimeはwriter COM interfaceが先にdropされSessionが最後にMFShutdown/CoUninitializeする。Session startでMFStartup失敗時にCoUninitializeし、成功時のみDropが両方を閉じる。write失敗はfailed flagを立て、finish/write再試行を拒否。非Windows stubはAVAILABLE=falseでcreateを拒否。
- Engine Dropはasr_engine_destroyの後にCallbackContextをdropする。Engineのraw pointerを含むためSendでなく、LiveEngineのmutex actor経由で使う。callback sink panicはcatch_unwindで封じる。C ABI callbackのdestroy同期保証は外部library contract/実機で確認すべき項目。
- os-process::openのPID完全一致検査はOpenProcessが別PIDを返す誤認防止。GetProcessTimesのFILETIMEをu64へ組み立て、epoch加算overflowはNone。アクセス拒否を生存trueとするのはlock ownershipの誤解放を避けるfail-safe。
- contractのgenerated TypeScriptはRust contract exportを正本とするが、今回packages/contract-ts/src/generatedの全生成ファイルは対象外。契約exportの再生成差分・TS compile・serde golden testsは実行していない。contract version 0.66.0と既存のUI state contractは整合参照を行ったが、全イベントの実行時往復を検証したものではない。
- 3-passで新規P0/P1なし。新規P2はRES-P2-037、新規P3はRES-P3-112。その他はWindows/ASR library/COM/FFI/電源断/外部プロセス競合の実機・fault-injection検証ギャップ。

### Batch 101 判定
| 対象群 | 判定 | 留意点 |
|---|---|---|
| batch publish/staging | 3-pass | no-clobber初期作成、後段pathname置換raceを発見 |
| edit recovery journal actor | 3-pass | writer/shutdown/retry/ownershipを確認 |
| AAC encoder/Media Foundation | 3-pass | Windows COM/MF実機未検証 |
| ASR adapter Engine | 3-pass | callback destroy同期は外部ABI前提 |
| OS process | 3-pass | Windows PID/start time実機未検証 |
| startup splash | 3-pass | SetTimer失敗時のthread残留 |
| contract common/document/event/wire/lib | 3-pass | serde/TS生成・runtime roundtrip未実行 |
| 新規P0/P1 | なし | - |
| 新規P2 | RES-P2-037 | publish後の出力pathname置換を完了前に検出しない |
| 新規P3 | RES-P3-112 | SetTimer失敗時にSplash threadがwakeしない |
| 実行検証 | 未実施 | Rust tests/clippy, Windows MF/Win32, ASR ABI, fault injection, power-loss |

### 残り1回（Batch102）の完了判定条件
- baseline treeは947 blobs、tree.truncated=false。Batch101時点でもpath-to-batch正規化台帳は完成していない。計画書内のpath文字列出現数をレビュー済み件数として扱わない。
- 最終回は残る本番Core/Actor/Store/ASR/Audio/DomainとUIの未対象候補を優先し、対象節に明記したpathごとにbaseline blob SHA、行数、Pass1/2/3を記録する。
- その後、全Batchの明示対象pathを正規化・重複排除してbaseline 947 blobsと照合する。947すべてに3-pass証跡、または対象外の根拠が付いた場合のみ「未検査領域なし」と報告する。未証跡が残る場合は残数とpath群を明記し、完了とは言わない。
- コード修正、テスト実行、CI実行、mainマージは行っていない。

**結論:** Batch101は15ファイル・4,608行を3-pass静的レビュー。RES-P2-037/RES-P3-112を記録。コード修正なし、テスト/CI/実機検証なし、mainマージなし。


## Batch 102: 最終回・AppShell/DocumentSession/TS Patch/Domain Documentの3-passレビュー（2027-01-02）

### 対象（baseline 8e9ba8ea7b9f7349c73a35de3fdfe3db30af0232）
以下5ファイル・1,943行をbaseline refから取得し、blob SHAを固定して3-pass静的レビューした。過去Batchのpath言及回数は関連参照を含むため、過去に一度もレビューされていないとの断定には使わない。今回の主対象として改めて全体を確認した。
- apps/desktop/src/app/AppShell.tsx（1,043行、blob 56b4379fe46cf7446a00428fe4e8021a80e528e6）
- apps/desktop/src/app/useDocumentSession.ts（427行、blob a185b2564706998040c5dad5c6d7c96c40045113）
- packages/contract-ts/src/patch.ts（44行、blob 7eb9d1285569b31e867ef75582c2269f9ef0a740）
- packages/contract-ts/src/patch.test.ts（98行、blob 898dc1b682a43359626484a8f8a46f6dd50f02dd）
- crates/domain/src/transcript/document.rs（331行、blob 7ef29540b5c65400220129c34c4ea7248ae20e6f）

### Pass 1: 責務・状態/データフロー・不変条件
- AppShell: useDocumentSessionを唯一のsession sourceとしてwindow status、screen、recording transition、close blocker、save/trim/import/launch-file、reservation、library/editor/batch screenを束ねる。画面遷移とcommand dispatch、未保存確認、draft commit、保存完了待ち、trim保存待ちの状態所有者を追跡。
- useDocumentSession: Backend subscribeをeffectで開始し、DocumentSnapshot/DocumentPatchをdocumentRefとReact stateへ反映。Patch不整合時はcreateResyncGateでsnapshot再取得。PartialUpdated/PartialClearedはPartialDisplayBufferとRAFで集約。その他Status/Playback/Project/Batch/Recovery/Settings/Notice等を個別stateへ射影。command invoke例外はFeatureUnavailable rejectionへ変換。
- TS applyPatch: baseRevision一致を必須とし、segment blockごとにafterId anchorとremoveIdsの連続一致を確認後splice。chunkBlockはat/remove範囲を確認し置換。speakersはpatch値があれば置換、なければ既存参照維持。入力DocumentViewを直接mutateしない。
- patch tests: anchor後置換、先頭削除、chunk range置換、base revision不一致/anchor不在/removeIds不一致を確認。
- TranscriptDocument: Chunkを時間順へsortし、Chunk ID一意/非重複、Segment ID一意、各SegmentがChunkと交差することを検証。Segmentは文書順を保持し、Chunkとの関係は時間範囲から導出。indexはArc共有、Chunk summaryは時間順Chunkに対してSegmentを一回走査。

### Pass 2: 非同期競合・境界値・メモリ/性能・異常系
- AppShellのwaitForStatusは条件成立までstatusWaitersへresolverを保持し、session.status更新時にpredicateを評価して解決する。予約待ち側は120秒Promise.raceでtimeoutするが、timeout時にwaitForStatus側のresolverを取り除かない。複数回timeoutするとwaiter closureが条件成立まで蓄積する。これは既存RES-P3-067の再確認であり新規登録しない。予約成功時もtimeout timerはclearされず、満了時にsettled Promiseへrejectを試みるだけとなる。timer cleanup改善候補。
- AppShellのtrimWaitersはtrimmed/status更新時にtrimSaveResultで解決し、失敗または新しい保存状態を待つ。失敗後にtrimが残るケースとbefore=nullのケースはhelper contractに依存するため、trimSaveResult側の既存レビューと合わせて重複findingにしない。
- import placeFor/inspection/SaveAsは非同期完了順の影響を受けるため、selected pathとの一致を確認する箇所と、古い結果をstateへ反映し得る箇所を追跡。既存RES-P2-033（acceptMedia stale completion）およびRES-P3-080（SaveAs rejection前のstate clear）と責務が重なる経路は既存IDへ紐付け、新規重複を作らない。
- useDocumentSessionはbackend prop変更でeffect cleanupしsubscribeを再作成する。partialRafはcleanupでcancelAnimationFrameするがPartialDisplayBuffer内部のscheduled flagはresetしない。次backendのPartialUpdatedがmarkScheduled=falseとなりRAFが再登録されずpartial表示が止まる条件を再確認。既存RES-P3-072として再確認し新規登録しない。backend切替後のbuffer reset/世代分離テストが必要。
- DocumentPatchのapplyPatchはblock anchor/remove前提不一致をnullとしてresyncへ誘導する。chunkBlockのat/removeは生成元Rust contractでu32範囲、at+removeはJS safeな小整数のため現行生成経路ではoverflow懸念なし。patch.docRevisionの単調増加や重複insert IDをTS側で再検証しないが、Coreが生成する信頼済みpatchの契約であり、受信payloadを独立したuntrusted入力として扱う設計ではない。
- applyPatchの複数segmentBlocksは逐次反映されるため、後続blockのafterId/removeIdsは前のblock適用後の配列を基準にする必要がある。Rust projection::apply_patchと契約生成順を参照し、同じpatchの適用順を一致させる必要性を確認。TS側はanchor/remove一致を各blockで検証し、不一致時はnullへ退避。現testsは2ブロックを含むが、複数削除/挿入によるindex移動と逆順blockの境界ケースは不足。
- TranscriptDocument::newはchunks.sort_by_key後に隣接chunk overlapを検査し、各segmentについてpartition_pointで最初の交差候補を検証。Chunkは非重複であるため最初の候補のみで交差有無を判定できる。Segment順は時間順でなくてよい。chunks_intersectingはstart/end境界を半開区間として扱う。
- chunk_summaries_inはpartを直接slice indexとして使用するため、範囲外/reversed Rangeはpanicし得る。これは既存RES-P3-008として再確認し、新規登録しない。呼出元のrange clampと異常Rangeテストが必要。全Chunk×Segmentの最悪走査量はChunk/Segment数に依存するが、part内Chunkと時間重複Segmentだけを対象にし、余分な全体indexを持たない設計とのtradeoff。
- lineage_idsはsource/result IDsをHashSetへ集約し、is_id_takenで現行Chunk/Segmentと旧IDを一括判定。lineageが追記専用で増加する場合のメモリは文書履歴量に比例するが、ID再利用禁止の不変条件に必要であり、上限超過の証拠なし。
- 新規P0/P1/P2/P3 findingなし。既存P3-067/P3-072/P3-008を再確認。

### Pass 3: cross-file / adversarial / false-positive / test gaps
- AppShell close flowをcloseRequestHandler/saveThenClose/closeFlowと照合。draft commitの拒否はcloseを止める。waitForStatusのtimeout waiter残留はRES-P3-067、save/recording waitがunboundedとなる設計上の論点はBatch99で記録済みのため新規重複にしない。
- reservationはcloseState/statusWaiters/jobs/recognitionLocksをref経由で最新値参照する。waitForStatusは現在statusを先にpredicate確認するため、登録前に条件が成立していた場合のlost eventを回避。status updateはeffectでwaiterを順にresolveし、predicate throw時の隔離はないがpredicateは内部呼出元の単純な状態判定関数に限定される。
- launch file eventはonOpenFiles登録後にtakeLaunchFilesを呼ぶ契約を確認。openPathRefに最新renderの関数を格納し、複数pathでは最後を採用。backend.takeLaunchFilesが失敗した場合はcatchで握りつぶし、再試行通知はない。イベント再配信/次回起動時回収契約がBackend側にあるかは追加統合test候補。
- useDocumentSession resync gateはsnapshot受信でsettledし、pending中のpatchは破棄。patch不整合時にsnapshotを一度だけ要求し、古いpatchを適用しない。backend切替時のresync gate/RAF世代とpartial buffer stateは別々の寿命であり、RES-P3-072を再確認。
- TS patch実装とRust projectionの対応を照合。TS側のnull fallbackはsnapshot再取得を呼ぶ唯一の経路であり、部分適用したローカル配列は外へ返さない。segmentBlocks適用途中で不一致が出た場合も元viewはimmutableなので破棄可能。patch.testは基本の2 block順序を含むが、Coreが生成するすべてのblock orderingのgolden parityは未実行。
- TranscriptDocumentの非時間順Segmentと時間順Chunkの区別は既存RES-P2-024（Timeline UIのtime-order仮定）と整合。Domainが文書順を保持するのは仕様であり、Domainの欠陥としない。
- False-positive確認: Arc index共有はimmutable document cloneの設計意図。chunks_of/segments_ofの順序とChunkSummaryの順序はAPIコメントどおり。Segmentの範囲が複数Chunkにまたがる場合、chunks_ofは交差Chunkすべてを返す。代表話者は文書順の出現順で一意化し、unassignedがあると単独speakerでもUniformにしない。
- 実行検証なし。Vitest、TypeScript、Rust test/clippy、patch parity/property tests、React StrictMode/backend switching、予約timeout stress、trim/save integration、実機操作は未実施。
- 3-passで新規findingなし。既存RES-P3-008/067/072を再確認。

### Batch 102 判定
| 対象 | 判定 | 留意点 |
|---|---|---|
| AppShell.tsx | 3-pass | screen/close/save/import/reservation async orchestration。RES-P3-067再確認 |
| useDocumentSession.ts | 3-pass | event projection/resync/partial RAF。RES-P3-072再確認 |
| contract-ts patch.ts / patch.test.ts | 3-pass | immutable patch application、multi-block/property parity tests不足 |
| domain transcript/document.rs | 3-pass | document order/time order、Chunk index、summary ranges。RES-P3-008再確認 |
| 新規finding | なし | 既存IDへの重複登録なし |
| 実行検証 | 未実施 | Vitest/TS/Rust/StrictMode/backend switching/real-device |

### 最終coverage照合・完了判定（2027-01-02）
- baseline recursive tree: 947 blobs、tree.truncated=false。
- 過去Batchの主対象見出しとpath列挙形式に表記揺れがあり、関連参照pathも本文中に混在する。計画書全文のpath文字列検索は主対象と参照を区別できず、見出し「### 対象」だけの抽出は古いBatchの異なる見出しを取りこぼす。
- Batch97以降は各Batchの主対象とblob SHA/行数/Pass1/2/3を明記したが、Batch1〜96のすべてについて主対象pathを機械的に正規化・重複排除し、947 blobs全件へ対応付けた確定台帳は作成できていない。従って947件中の3-pass確認済みユニーク件数、未検査件数を確定値として提示できない。
- baseline treeには、過去Batchの記録に主対象として明確に現れたことをこの照合だけでは証明できないpath群が残る。例: packages/contract-ts/src/generated/*.tsの個別生成型、各crateのexamples/benches/fixtures、docs/design assets、各種tooling/package scripts、manifest/config files。これらを「未レビュー」と断定するのも「レビュー済み」とみなすのも現時点の証拠では不適切。明示的な対象節・blob SHA・3-pass証跡の全件台帳がないため未証跡として扱う。
- **最終判定: 未検査/未証跡領域ゼロを証明できていない。全コードレビュー完了とは判定しない。** 今回のBatch102は5ファイル・1,943行の3-pass静的レビューを完了したが、947 blobs全域の網羅レビュー完了を意味しない。
- 完了に必要な残作業: Batch1〜96を対象節単位で再解析し、各pathをbaseline treeへ正規化。重複排除後、全947 blobsそれぞれにPass1/2/3とblob SHAを紐付け、証跡のないpathを個別Batchでレビューする。除外するファイルがある場合は生成物/バイナリ等の理由と除外範囲を明示し、計画書で承認根拠を残す。
- コード修正、テスト実行、CI実行、mainマージは行っていない。

**結論:** Batch102は5ファイル・1,943行を3-pass静的レビュー。新規findingなし。既存RES-P3-008/067/072を再確認。最終回の依頼に沿ってレビューは実施したが、947 blobs全域の対象台帳が未完成のため全コードレビュー完了とは報告しない。
