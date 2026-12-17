# コア全域プロダクトレベルコードレビュー（2026-12-17）

## 1. レビュー概要

- 対象リポジトリ: `cocomohacomo/desktop-asr-app`
- 対象ブランチ: `main`
- レビュー基準コミット: `c4f751dd08243424ec6d1a9ef480b84a40835b1a`
- 実施日: 2026-12-17
- 観点: 速度・性能、メモリセーフティ、バグ・データ整合性、エラーリスク、型安全性、拡張性・保守性、堅牢性
- UI: Cursor作業との競合を避けるため、UIソースの変更・リファクタは対象外。Rust/TypeScript契約とTauri境界を確認対象とした。
- 変更: このレビュー文書のみ。製品コードは変更していない。

### レビュー範囲

コアの主要責務を横断して確認した。

- `crates/domain`: TranscriptDocument、Chunk/Segment、時間・ID・テキストモデル
- `crates/editing`: 編集セッション、差分、Undo/Redo
- `crates/app-core`: Core、Actor、録音・認識・プロジェクト保存・復旧の統合
- `crates/audio`: 録音、ジャーナル、リサンプル、再生、PCM退避
- `crates/asr-adapter`: ネイティブライブラリ境界、LiveEngine、イベント・PCM供給
- `crates/events`: 順序付きイベント配送、drain/shutdown
- `crates/vdoc`: ZIP/JSON検証、保存、置換、復旧、履歴
- `crates/batch` / `crates/store`: バッチJob、SQLite、辞書・設定
- `crates/contract` / `apps/desktop/src-tauri`: IPC型、生成契約、Tauriコマンド境界

主要ホットパス・データ保全パスの実装を重点的に読み、周辺クレートのAPI・状態モデル・既存テストも照合した。149個のRustソース全関数を一行ずつ形式検証したものではなく、未読の補助モジュール・OS固有経路・実機依存挙動は「未検証」として残す。性能値・メモリ量・実機耐久性は計測していないため、コードから分かる計算量と実測が必要な仮説を区別する。

## 2. 総合評価

コアの設計上の強み:
- Rust workspaceで `unsafe_code = "forbid"` を基本方針とし、ネイティブ境界を `asr-adapter` に隔離している。
- Core/Actorの単一書込者モデル、世代・revision検査、編集差分、Finalイベントを捨てない方針が明確。
- 録音ジャーナルのCRC・完全ブロック境界、永続化境界、退避ジャーナルの重複照合を実装している。
- .vdocはZIPエントリ検査、展開上限、SHA-256、書き込み後の再読込検証、temp→renameの手順を持つ。
- CIは基準コミットで成功している（GitHub Actions push runs: 49932205290, 49932200164）。これはCI環境の検証結果であり、実機・電源断・長時間負荷の合格を意味しない。

**リリース前に優先して潰すべきコア課題は、(1) 大規模文書の計算量と履歴メモリ、(2) Final配送キューの無界滞留、(3) 外部更新検知の限界、(4) 録音・OS耐久性の実測、(5) UI契約の状態型の厳格化である。**

## 3. 指摘一覧

重大度:
- P0: データ消失・破損につながる可能性があり、リリース阻害
- P1: 大規模データ・長時間運転・並列負荷で顕在化し得る。リリース前に対策または計測根拠が必要
- P2: 境界条件・保守性・型契約上の改善。対象範囲と影響を確認して対応
- P3: 低リスクの改善

確度:
- 「コード上確認」: 実装から直接確認できる性質
- 「リスク/要検証」: 現状コードに設計上の限界があり、実測・追加テストで影響度を確定するもの

### P1: PERF-001 文書生成時のChunk×Segment全件走査

- 対象: `crates/domain/src/transcript/document.rs:43-70`
- 観察: `TranscriptDocument::new` は各Segmentについて `chunks.iter().any(...)` で交差Chunkを検索する。Chunk数C、Segment数Sに対して最悪O(S×C)。
- 影響: 大規模な文字起こしのロード、編集後の文書再構築、Undo/RedoでCPU時間が増える可能性。
- 対応案: Chunkは開始位置順・非重複という不変条件があるため、二ポインタ走査または二分探索で交差判定を行う。複数Chunkと交差するSegmentを正しく扱う。
- 受入条件: 10k/100k/500k Segmentの合成データで構築時間・割当量を測定し、既存テストと同一の不変条件を維持。

### P1: PERF-002 Chunk/Segment検索が線形走査

- 対象: `crates/domain/src/transcript/document.rs:124-165`
- 観察: `chunk()`、`chunks_intersecting()`、`segments_of()`、`is_id_taken()` はそれぞれVecを走査する。
- 影響: 表示射影・話者集計・編集・ID生成が大規模文書で繰り返されると、操作ごとの遅延が増える。
- 対応案: 実測プロファイルで頻出箇所を特定し、Chunk ID index、区間index、ID集合などを導入する。更新コストとメモリ増加も計測し、無条件に全indexを増やさない。
- 受入条件: 10k/100k Segmentで代表操作（表示更新、話者変更、分割・結合、ID採番）のp50/p95を計測。

### P1: MEM-001 直近64版の文書スナップショット保持

- 対象: `crates/app-core/src/core.rs:38`、`publish()`（同ファイル末尾付近）
- 観察: `recent` は最大64個の `TranscriptDocument` を保持する。Segment/Lineageの要素はArc共有される一方、Vecのポインタ配列、Chunk Vec、Segment index HashMapなどのコンテナは版ごとに複製される。
- 影響: Segment数・Chunk数が大きいほど、revision保持だけでメモリと編集時コピーコストが増える。64版という個数上限は総バイト数上限ではない。
- 対応案: まず100k/500kデータでRSSと1編集あたりの割当量を計測。必要ならrevision→差分履歴方式、共有index、保持版のメモリ予算を検討する。
- 注意: 古いrevisionの編集互換性を壊さず、StaleRevision判定の意味を維持すること。

### P1: MEM-002 Final配送キューが無界

- 対象: `crates/events/src/pump.rs:225`、`crates/asr-adapter/src/live.rs`
- 観察: EventPumpは `mpsc::channel` を使う無界キュー。Final等を落とさない方針とpending/peak/payload-byte/ageのメトリクスはあるが、メモリ量に対するハード上限はない。メトリクスはpayload概算で、HashMap・チャネルノード等の実メモリを含まない。
- 影響: UI/イベントハンドラが長時間遅延・停止した場合、Finalイベントと本文が蓄積してRSSが増え続ける可能性。
- 対応案: Finalを捨てる単純な上限設定は禁止。まず滞留時間・payload・RSSを長時間実測。必要なら永続化スプール、producer側の安全な背圧、イベント種別ごとのcoalescing（Partialのみ）を設計する。
- 受入条件: 連続録音中にUIを意図的に遅延させ、Final欠落ゼロ、最大RSS、最大pending age、停止時drain時間を確認。

### P1: MEM-003 Undo/Redo履歴の総量上限がない

- 対象: `crates/editing/src/undo.rs:19-20, 66-73`
- 観察: undo/redoはVecで、履歴件数・保持バイト数の上限がない。各DocumentChangeが保持する変更前後の要素量に依存する。
- 影響: 長時間の大量編集や大きな一括置換を繰り返すと、セッション中のメモリが増加する可能性。
- 対応案: 変更差分の推定バイト数を計測し、件数だけでなくバイト予算を設ける。古いUndoを破棄する場合はUIへ明示し、データ本体の保存・復旧とは独立させる。
- 受入条件: 大きな貼り付け・置換を連続実行した場合のUndoメモリ、Undo/Redo正当性を測定。

### P1: PERF-003 編集セッションのscope再計算

- 対象: `crates/editing/src/session.rs:58-72`
- 観察: `can_move_caret_to` が `scope()` を呼び、`scope()` は毎回 `DocumentChange::compute(base, working)` を再実行する。
- 影響: 入力・キャレット移動のたびに文書差分計算が走る設計になり得る。大規模文書や長い未確定編集でUI応答性に影響する可能性。
- 対応案: 編集適用時にscopeを更新・キャッシュするか、変更対象IDを差分から増分管理する。正しさを優先し、キャッシュ無効化条件を明示。
- 受入条件: IME入力、キャレット移動、Undo/Redo、ASR Final並行到着時の応答時間と編集範囲制限を実測。

### P2: PERF-004 PCMの所有権コピー

- 対象: `crates/asr-adapter/src/live.rs:386-388`
- 観察: `feed(&[f32])` は `samples.to_vec()` で全PCMを複製してから所有権付きキューへ渡す。
- 影響: 呼び出し元が既に所有するPCMを渡す経路では不要なコピーとなり、長いバッチ音声や高負荷時にCPU/メモリ帯域を消費する。
- 対応案: 所有Vecを渡せるAPIを呼び出し元で優先し、借用APIは利便性用に残す。録音経路で同じバッファが二重保持されないかを計測。
- 受入条件: 同一音声・同一設定でコピー量、CPU時間、peak RSSを比較。PCM欠落ゼロ。

### P2: TYPE-001 Recovery lifecycleがString

- 対象: `crates/contract/src/event.rs` の `AsrRecoveryCandidateView.lifecycle`
- 観察: コメントでは `active` / `interrupted` / `completed` の3値だが、フィールド型はString。
- 影響: Rust内部・MockBackend・TypeScript UIで未知値や綴り間違いが通り、分岐漏れをコンパイル時に検出できない。
- 対応案: serde rename付きenumへ変更し、Contract生成物とMockBackendを同時更新。後方互換性が必要なら未知値の扱いを明示。
- 受入条件: 3状態のシリアライズ契約テスト、生成TS型検査、未知値テスト。

### P2: TYPE-002 64bitカウンタをTypeScript numberへ写像

- 対象: `crates/contract/src/command.rs`、`event.rs` の `#[ts(type = "number")]` が付いたu64
- 観察: Rust u64をTS numberとして公開する契約がある。JavaScript numberは2^53を超える整数を厳密に表現できない。
- 影響: revision、generation、サンプル位置等が上限を超えた場合、UI側で値が丸められ、比較・再送・位置計算が誤る可能性。
- 対応案: 値ごとに到達可能な最大値を仕様化。厳密性が必要なカウンタは文字列/BigInt互換の表現へ移行するか、上限検査を追加。
- 受入条件: 2^53-1、2^53、2^53+1の契約テスト。既存UI互換性を確認。

### P2: ROBUST-001 .vdoc外部更新検知はsize+mtimeに依存

- 対象: `crates/vdoc/src/read.rs` の `FileStamp::of`、`crates/vdoc/src/write.rs:529-610`
- 観察: FileStampはファイル長と更新時刻を比較する。保存開始前と置換直前に再確認する点は良いが、同サイズかつmtimeを維持した外部変更は識別できない。また最終checkとrenameの間に別プロセスが書き換える競合窓が残る。
- 影響: 特殊な外部ツール・同期ソフト・同時プロセスで、外部更新を見逃して上書きする可能性。
- 対応案: OSファイル識別子と内容fingerprintの導入可否を検討。TOCTOUを完全に閉じるには排他ロックまたはOS固有の条件付き置換が必要。既存の保存互換性とネットワークFS挙動を確認。
- 受入条件: 同サイズ更新、mtime維持、置換直前の外部更新、Windows/NTFS・ネットワークFSで競合試験。

### P2: ROBUST-002 WAVヘッダーのbyte-rate計算がcheckedでない

- 対象: `crates/vdoc/src/write.rs:245`
- 観察: `rate * block` をu32のまま計算している。rateはu32、blockはchannels×4であり、極端な入力形式ではdebug panicまたはrelease wrapの可能性。
- 影響: 異常なサンプルレートを持つ音源の保存で不正なWAVヘッダーになる可能性。
- 対応案: checked_mulで検証し、WAV仕様の上限を超える場合は保存を明示的に拒否する。サンプルレート/チャンネルの上限を入口で統一。
- 受入条件: byte-rate境界値、最大チャンネル数、異常レートのテスト。

### P2: ROBUST-003 ASRスレッド生成失敗がpanicになる

- 対象: `crates/asr-adapter/src/live.rs:365`
- 観察: `thread::Builder::spawn(...).expect(...)` を使用。
- 影響: OSのスレッド上限・リソース枯渇時に機能エラーではなくpanicへ進む。上位Actorのpanic境界で捕捉されても機能状態・利用者通知が複雑になる。
- 対応案: `spawn` のio::ErrorをAsrErrorへ変換し、LiveEngine::spawnをResult化する。全呼び出し元とEngineAvailability遷移を更新。
- 受入条件: thread spawn失敗注入時にプロセスpanicせず、機能Unavailableとして通知し、録音PCM保全を継続。

### P2: ROBUST-004 Windowsの.gaps親ディレクトリ同期がno-op

- 対象: `crates/audio/src/recorder.rs` の `sync_gap_parent`
- 観察: Unixでは親ディレクトリsync_allを行う一方、非Unix実装は成功扱いのno-op。
- 影響: .gapsの新規作成時、Windowsで電源断相当が起きるとディレクトリエントリ耐久性を保証できない可能性。PCM本体は無音で時間軸を保持するが、欠落区間の注釈が失われる可能性。
- 対応案: Windowsでのファイル/ディレクトリエントリ耐久性の保証範囲を明記し、可能なOS APIで実装するか、注釈の再構成可能性を検証。
- 受入条件: Windows実機で新規.gaps作成、追記、同期中の強制終了・再起動試験。

### P2: ABI-001 AsrConfigサイズ互換性チェックが非ゼロ判定のみ

- 対象: `crates/asr-adapter/src/library.rs:140-153`
- 観察: AsrEventはRust側の期待サイズ未満を拒否するが、AsrConfigはサイズ0だけを拒否している。コメントは構造体サイズを照合すると説明している。
- 影響: 古い/不整合なネイティブDLLで、想定していないABI組み合わせを受け入れる可能性。実際に安全かはCヘッダのappend-only保証とネイティブ関数の読み取り範囲に依存する。
- 対応案: サポートするABIバージョンごとの最小必須サイズを定義し、構造体サイズ・バージョン・必須関数の整合性を一括検証する。
- 受入条件: 最小サポート版、古い版、未知の新しい版、破損DLLの互換性試験。

### P2: PERF-005 NativeSamples::to_monoは全音声分のVecを生成

- 対象: `crates/asr-adapter/src/library.rs:98-108`
- 観察: mono以外では全フレームを新しいVecへ平均化する。
- 影響: デコード済みNativeSamplesとmono Vecが同時に存在し、長時間音声で一時的に大きなメモリ増加。
- 対応案: 呼び出し経路でストリーミング変換できるか確認。NativeSamplesの寿命・ネイティブバッファ所有権を保ったままブロック単位に変換。
- 受入条件: 24時間相当音声のピークRSS・変換時間・ネイティブ解放確認。

## 4. 追加の重点検証項目（現時点で欠陥確定ではない）

1. 録音Worker: `max_unsaved` / `max_unsaved_bytes` 到達、spill失敗、fallback emergency persist失敗、停止・shutdown競合を実機とfault injectionで確認。
2. PCM/ASR: `try_feed_interleaved` がBacklogを返した範囲のLostRangesと再認識の一致、Partial coalescing中のFinal順序、cancel epoch境界を検証。
3. EventPump: handler panic、on_panic panic、post/close競合、drain中の新規post、キュー巨大化時のRSSを検証。
4. Actor: 保存中のプロジェクト切替、古いSaveDone/OpenDone、shutdown中のJob/Recorder/Voiceprint/Backup完了通知の破棄・回収を全て検証。
5. .vdoc: ZIP圧縮爆弾、manifest/unknown entry/Revision history、外部音声ソースの変更、ディスク満杯、rename後sync失敗をOS別に検証。
6. FFI: null pointer、異常len/count、NUL終端なし文字列、イベント構造体サイズ、DLL unloadとNativeSamples Drop順序、ネイティブpanic/クラッシュ。
7. SQLite: migration前backupの再試行、DB破損/満杯、複数プロセスアクセス、辞書上限・大規模辞書の応答。
8. Contract: generated TS、手書きMockBackend、Tauri command/event payload、契約バージョンの差分を自動検査。

## 5. 実機・負荷試験マトリクス

| ID | 試験 | 測定/合格条件 |
|---|---|---|
| CORE-PERF-01 | 10k/100k/500k Segmentの生成・編集 | 構築時間、編集p50/p95、割当量 |
| CORE-PERF-02 | 10k/100k/500k Segmentの表示射影 | Actor応答時間、CPU、RSS |
| CORE-MEM-01 | 64 revision保持＋大量編集 | RSS、1 revisionあたり増分、GC/解放後の推移 |
| CORE-MEM-02 | Undoを大量蓄積 | Undoメモリ、Undo/Redo時間、履歴上限挙動 |
| CORE-MEM-03 | UIイベントハンドラ遅延 | Final欠落ゼロ、pending peak、RSS、drain時間 |
| AUDIO-01 | 1/4/8chの長時間録音 | PCM欠落・重複ゼロ、persist境界、RSS |
| AUDIO-02 | ディスク満杯/媒体切断/復帰 | unsaved上限、spill、retry、原本保持 |
| AUDIO-03 | 録音中プロセスkill | 再起動後のPCM・gap・markerの整合性 |
| ASR-01 | Live/Offline/Batch同時実行 | CPU、RSS、queued samples、Final遅延 |
| VDOC-01 | 大容量音声を含むsave/open | peak RSS、時間、ハッシュ・再読込一致 |
| VDOC-02 | 外部更新との競合 | 競合検出率、上書き事故ゼロ |
| VDOC-03 | Windows rename/FlushFileBuffers | Confirmed/Unconfirmed分類、再起動後の有効ファイル |
| ABI-01 | 実配布DLL/モデルのロード・破棄 | ABI一致、NativeSamples解放、worker終了 |
| STORE-01 | DB migration/満杯/破損/複数プロセス | 元DB保全、backup、エラー表示 |

すべての試験でOS、CPU、RAM、ASR DLL/モデル版、音源形式、データ規模、試験結果、ログを記録する。

## 6. 推奨対応順

1. **P1の性能・メモリ計測を追加**: PERF-001/002、MEM-001/002/003、PERF-003。数値なしでデータ構造を大改造しない。
2. **イベント配送の安全設計**: Finalを失わずに無界滞留を防ぐ方式をADR化。現状の無界キューを単純なbounded channelへ置換しない。
3. **大規模文書の検索・履歴改善**: 二ポインタ走査、必要なindex、revision保持予算を個別に実装・ベンチ。
4. **保存競合とWAV境界修正**: ROBUST-001/002をテスト追加後に修正。
5. **ABIとスレッド生成エラーの明示化**: ABI-001/ROBUST-003を実装し、実DLLで検証。
6. **Contract lifecycle型を厳格化**: Rust/TS/MockBackendを同時更新し、Cursor UI側へ変更を共有。
7. **Windows実機耐久性・録音kill試験**: ROBUST-004とAUDIO-01〜03を実施。
8. **全体再レビューとCI**: 修正ごとに2回以上のdeep review、format/Clippy/workspace tests/Frontend typecheck-tests-build/Windows CIを実行。

## 7. 今回の結論・未完了事項

- コード上の設計リスクを列挙したが、今回製品コードは変更していない。
- CIは基準コミットで成功しているが、実機・長時間・電源断・大容量負荷の検証は未実施。
- 上記P1は計測または対策が必要。P2は境界試験・型契約・OS固有検証が必要。
- Cursor UIのJ5統合完了はこのレビューだけでは判定していない。
- 「コア全域」の主要サブシステムを横断レビューしたが、149 Rustファイル全関数の形式的な完全監査ではない。未読補助モジュールのレビューを別パスで継続すること。
