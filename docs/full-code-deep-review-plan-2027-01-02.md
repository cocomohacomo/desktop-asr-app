# 全コード多角的 Deep レビュー計画（2027-01-02）

## 目的

現行 `main` を起点に、アプリケーションの全追跡コードを対象として、単一ファイルや直近差分に偏らない多角的・多段階レビューを行う。潜在バグ、データ消失、破損、ハング、クラッシュ、メモリ増大、性能劣化、セキュリティ境界の欠陥、保守性・拡張性の問題を根本原因まで洗い出し、証拠と再現条件を伴うレビュー結果にまとめる。

本書はレビュー実施計画であり、このコミットではコード変更・指摘修正・main へのマージを行わない。レビュー結果と修正計画は別文書に記録する。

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

1. `docs/full-code-deep-review-results-2027-01-02.md`
   - 対象 SHA、棚卸し統計、アーキテクチャ/データフロー、レビュー範囲
   - Phase 別レビュー済み範囲と未確認範囲
   - P0〜P3 の指摘一覧、証拠、影響、修正案、回帰テスト
   - 検証コマンド/CI/測定値と環境、実機検証待ち項目
   - 既存レビュー項目の再判定
   - リファクタ実施順と依存関係
2. 必要に応じて、領域ごとの詳細補足資料。重複した指摘一覧を複数文書に散らさず、結果文書を正本とする。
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

## 今回のコミット範囲

- 追加: 本レビュー計画書のみ
- コード変更: なし
- テスト実行: なし（計画書追加のみ）
- main へのマージ: なし
