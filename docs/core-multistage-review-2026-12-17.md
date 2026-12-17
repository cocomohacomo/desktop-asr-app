# コア多段コードレビュー結果と残課題（2026-12-17）

## 目的・レビュー範囲

PR #98 マージ後の main を基準に、主要なRustコア実装を正常系・異常系・性能/メモリ・並行処理・型安全性の観点で再確認した。今回の確認は重点対象のレビューであり、全Rustファイルの全関数を網羅した監査や実機検証ではない。未確認の項目は合格扱いにしない。

確認した主要箇所:
- `crates/domain/src/transcript/document.rs`
- `crates/app-core/src/core.rs`
- `crates/editing/src/undo.rs`
- `crates/editing/src/session.rs`
- `crates/events/src/pump.rs`
- `crates/asr-adapter/src/live.rs`
- `crates/contract` のRecovery/TS契約関連

## レビュー所見

### 1. 文書revisionとindexのメモリ複製（P1）

`TranscriptDocument` は `Clone` をderiveし、Segment/Lineage本体はArc共有する一方、次のindexは通常の所有コンテナである。
- SegmentId -> position の HashMap
- ChunkId -> position の HashMap
- lineage IDのHashSet

Coreは直近64 revisionを保持し、revision追加時に文書をcloneする。このため文書本体のArc共有が効いても、index群はrevisionごとに複製される。大規模文書でメモリ増加要因になり得る。

**次のコード改善:** 不変indexをArcで共有し、Document clone時のindex複製を避ける。編集後の新しいDocument構築時だけindexを再構築する。HashMapのArc化が公開APIや編集時の可変性を壊さないこと、Cloneと変更後の独立性をテストする。

**必要な計測:** 10k/100k/500k SegmentおよびChunk数の異なる文書で、初期構築、clone 64回、編集後再構築、RSS/割当量を比較する。測定値なしに改善率を主張しない。

### 2. Undo/Redoの保持量に上限がない（P1）

`UndoHistory` はundo/redoをVecで保持し、総バイト予算やエントリ数上限を持たない。変更差分やextra payloadの大きさは一様ではないため、件数だけの制限では不十分。

**次の設計:** entryごとの保持量推定、総予算、古いundoの破棄、redoクリア時の解放、単一巨大entryの扱いを定義する。推定量と実RSSは区別する。Undo/Redoの意味論を維持する。

### 3. EventPumpの無界キュー（P1）

`EventPump` は `std::sync::mpsc::channel` を使用し、pending件数・推定payload bytes・滞留時間を計測する。ただし推定payload bytesは実メモリ量ではなく、無界キュー自体は残る。

**安全条件:** Finalイベントを黙ってdropしない。bounded channelへの単純置換は不可。producer backpressure、永続化スプール、イベント分類（coalescibleなPartialとlosslessなFinal等）、shutdown/drain時の順序を含めて設計する。障害注入でFinal欠落ゼロを検証する。

### 4. EditSession scope再計算（P1）

`EditSession::scope()` は変更時に `DocumentChange::compute(base, working)` を再実行する。`can_move_caret_to()` からも呼ばれ、編集状態によっては操作ごとに差分計算が繰り返される。

**改善方針:** working更新時にscopeを計算・更新するか、revision付きキャッシュを導入する。キャレット移動と編集の既存ロック境界を維持し、変更の追加/取消/commit後のscopeをテストする。

### 5. ASR worker起動時のpanic（P2）

`crates/asr-adapter/src/live.rs` のworker thread spawnで `expect` を使用している。OSスレッド作成失敗がpanicとして伝播する。

**改善方針:** 起動APIをResult化し、spawn失敗を既存AsrErrorへ変換する。worker/pump等の部分初期化時のdrop・join・sender closeを検証する。呼び出し元のAPI変更範囲を調査してから実施する。

### 6. Recovery lifecycleのString型（P2）

Recovery viewのlifecycleはコメントで許容値を列挙したStringである。typoや未知値を型で排除できない。

**改善方針:** serde/TS生成と既存UI契約を調査し、enumへ移行する。wire formatは互換性を維持し、未知値の扱いを明示する。

### 7. u64とTypeScript numberの精度契約（P2）

一部u64値はTS側でnumberとして公開される。JavaScriptの安全整数上限を超える値は正確に表現できない。

**改善方針:** revision/generation等の到達可能範囲を確認し、安全整数以内の制約または文字列wire形式を採用する。変更時はUI契約とテストを更新する。

### 8. 保存・ABI・音声データ経路（P2）

- .vdoc外部更新検知がsize/mtime依存なら、同一size・mtime粒度の競合を見逃す可能性がある。fingerprint/lockの必要性を検討する。
- Windowsの.gaps親ディレクトリ同期はOS依存の実機検証が必要。
- AsrConfigのABIサイズ検証はヘッダー/ABI versionと組み合わせて検討する。
- PCM投入時のコピー、NativeSamples mono変換時の一時メモリはプロファイル後に最適化する。

## 優先度付き残課題

| ID | 優先度 | 課題 | 次の処置 |
|---|---|---|---|
| MEM-001 | P1 | 64 revisionでindexが複製される | 不変indexのArc共有、計測 |
| MEM-002 | P1 | Finalを含むEventPump無界キュー | lossless backpressure/spool設計 |
| MEM-003 | P1 | Undo/Redo総メモリ予算なし | byte budgetとeviction設計 |
| PERF-003 | P1 | EditSession scopeの再計算 | キャッシュ/増分更新 |
| PERF-002 | P1 | Segment検索は文書順線形走査 | 実プロファイル後に判断 |
| ROBUST-003 | P2 | ASR worker spawn panic | Result化 |
| TYPE-001 | P2 | Recovery lifecycle String | enum化 |
| TYPE-002 | P2 | u64/TS number精度 | wire契約を明確化 |
| ROBUST-001 | P2 | .vdoc外部更新検知 | fingerprint/lock検討 |
| ROBUST-004 | P2 | Windows directory durability | 実機・障害注入 |
| ABI-001 | P2 | ABI size/version検査 | ABI contract検証 |
| PERF-004 | P2 | PCMコピー | 計測後に所有権API改善 |
| PERF-005 | P2 | mono変換一時メモリ | 計測後にブロック処理 |

## 実機検証専用（コードのみで完了判定しない）

1. 10k/100k/500k SegmentでのRSS、clone 64回、編集後再構築。
2. 大量Undo/RedoのピークRSSと履歴破棄後の解放。
3. UI handlerを遅延させたFinalイベント滞留・欠落ゼロ。
4. 長時間録音、ディスク満杯、強制終了、復旧。
5. Windowsでのrename/flush/directory sync。
6. 実配布ASR DLLでのABI、thread lifecycle、NativeSamples解放。
7. 複数プロセスによる.vdoc同時更新。

## 実装順序

1. PR #99 WAV header overflow修正をCI・レビュー完了後に統合。
2. MEM-001: TranscriptDocumentの不変indexをArc共有し、cloneコストを削減。
3. MEM-003: Undo/Redo byte budget。
4. PERF-003: EditSession scopeキャッシュ。
5. MEM-002: lossless EventPump backpressure/spool設計・実装。
6. ROBUST-003、TYPE-001/002、ABI-001。
7. 保存競合・Windows durability・PCM経路。
8. 実機検証と全体再レビュー。

## 制約

- UIファイルは変更しない。Cursor側UI作業と競合する場合はUI側を優先。
- 実機依存項目はCursor向け検証リストに残し、コード上の成功と混同しない。
- CI未実行/未完了の変更を成功扱いしない。
- 性能改善値はベンチマーク実測前に記載しない。
