# メモリ・実行速度 多段階コードレビュー（2026-12-29）

## 対象・方法

- 対象ブランチ: `claude/project-thread-939xlg`
- 対象 HEAD: `f690a2f2ddf1b45afb9b6cbeda19d203e8dcea41`
- Git tree 858 ファイルを棚卸しし、Rust の音声入出力・録音・ASR・イベント配送・文書ドメイン・VDoc、Tauri 境界、React の文字起こし表示と差分更新を優先して多段階確認。
- 第1段階: 全体構成・データ量の上限・所有権/スレッド境界を確認。
- 第2段階: PCM/イベント/文書の主要ホットパスで割当、コピー、走査量、ロック範囲を確認。
- 第3段階: 長時間録音・大規模文書・遅い消費側・キャンセル時のメモリ保持と計算量を確認。
- 第4段階: 既存テスト・ベンチマーク・CI 結果と照合。実機ベンチマークは本レビューでは未実行。

## 結論

- P0 は確認できず。メモリ上限・バックプレッシャー・差分更新など、既存の安全策は概ね良好。
- 速度/割当の改善候補は **P1: 1件、P2: 5件**。いずれも直ちにデータ破損や無制限メモリ増加を示すものではない。
- 今回はレビューと既存実装の検証のみ。コード変更・性能値の改善実測は行っていない。

## 指摘事項

| 優先度 | 箇所 | 確認内容・推奨 |
|---|---|---|
| P1 | `crates/audio/src/playback.rs` Renderer::render_stretched / ensure | 非等速再生の render 呼び出しごとに scratch Vec、読込ごとに raw Vec を新規確保。音声コールバック経路の割当・解放と遅延の揺れを避けるため、Renderer 所有の再利用バッファへ変更する。上限容量を明示し、異常な入力で無制限に保持しない。 |
| P2 | `crates/app-core/src/audio_cache.rs` ensure / hash_matches | キャッシュ再利用のたびに最大 2 GiB の全量 SHA-256 読み直し。さらに prune・cache_bytes のディレクトリ走査が重複し、ハッシュ/コピー中もプロセス間ロックを保持。整合性を弱めず、検証済み状態の安全な再利用と quota 情報の更新を設計する。サイズ/mtime だけでハッシュ検証を省略しない。 |
| P2 | `crates/domain/src/transcript/segment.rs` with_paragraph_starts | 全書記素に対し starts.contains() を実行しており O(N×M)。昇順 starts を二ポインタでマージし O(N+M) にする。 |
| P2 | `crates/vdoc/src/encode.rs` Shape::convert | 3ch 以上の PCM 混合でチャンクごとに新しい Vec を作成。再利用 scratch Vec にして割当回数を抑える。 |
| P2 | `crates/audio/src/resample.rs` Inner::process_chunk | finish 時の無音チャンク処理で毎回 vec![0.0; need] を確保。Inner 内に再利用可能な無音バッファを持たせる。finish の反復回数・最大容量をテストする。 |
| P2 | `crates/audio/src/resample.rs` ChannelResampler::interleave | 各出力チャネルの先頭を drain(..frames) で詰め直す。長い滞留時はコピーが発生するため、読み取りカーソル方式またはチャンク単位のバッファ交換を検討する。通常チャンクでの実測後に採否を決める。 |

## 既存実装で確認できた良い点

- ASR 入力 PCM の待ち行列は 60 秒上限、ASR エンジン数は最大 2。
- Partial イベントの集約、Final のジャーナル退避、Actor 側の一回あたり処理件数/時間制限があり、遅い消費側への対策がある。
- 未保存録音 PCM に 512 MiB 上限がある。録音ジャーナルはチャンク単位で永続化する。
- VDoc の読み出し・変換はストリーム処理を基本とし、文字起こし UI は Paragraph/Segment の memo 化・参照再利用を行う。
- 大規模文書の差分更新、検索の二分探索など、全件再計算を避ける実装が既に入っている。

## 検証・受け入れ条件

現 HEAD の GitHub Actions は CI #1580、Docs #473 とも成功。これはビルド/テストの通過であり、今回の性能指摘が解消済みであることや実機での性能改善を証明するものではない。

リファクタ時は次を必須とする。

1. playback: 48 kHz stereo、速度 2x/0.5x、長時間連続再生で warm-up 後の割当回数、p50/p95/p99/max render latency を比較。
2. audio cache: 500 MiB/2 GiB の再利用時間・読み込みバイト数・同時アクセス・キャンセル・破損キャッシュ検出を検証。SHA-256 の正当性は維持。
3. paragraph starts: 10k/100k 書記素・境界で旧実装と結果一致、計算量が線形であることを確認。
4. VDoc/resampler: 96 kHz 4ch・長時間音声で peak RSS、割当回数、変換時間、出力サンプル一致を比較。
5. 全体: 長時間録音/ASR、遅いイベント消費側、停止/キャンセルを含む回帰テストと Windows/Linux CI を通す。

## 次の実装順

1. P1 playback の再利用バッファ化。
2. P2 paragraph starts、VDoc PCM、resampler の一時バッファ再利用。
3. audio cache の検証コスト削減設計。整合性・マルチプロセス排他を先に仕様化してから実装。
4. ChannelResampler はベンチマークで有意差が出た場合に限り変更。

