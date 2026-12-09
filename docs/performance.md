# 性能測定の記録（P9, AT-001・リリース判定 5）

## 2026-12-07 長時間音声（60 分）

- 環境: Linux（クラウドのコンテナ）、4 vCPU・メモリ 15 GB、GPU なし。リリースビルド、WebKitGTK（Xvfb）。
- ASR: sherpa-embed-asr（日本語 zipformer reazonspeech、正文化・話者識別オン）。ONNX Runtime 1.23 のため話者埋め込みの一部（trunk embed）は無効の状態。
- 音声: 16 kHz mono 16 bit WAV、60 分 05 秒（115 MB。試験用の 5 発話を繰り返したもの）。
- 手順: `tools/e2e/perf.mjs`（取り込み → 文字起こし → 別名保存 → 末尾までスクロール）。

| 項目 | 結果 |
|---|---|
| 取り込み | 0.1 秒（全体を読み込まない。RSS の増加 7 MB） |
| 認識 | 765 Segment、122 秒（RTF 0.034） |
| CPU 時間 | コア 413 秒（認識中ほぼ 4 コア）、ウェブビュー 62 秒 |
| メモリ（RSS 最大） | コア 1.22 GB（起動直後 0.56 GB、認識開始で増えて以後ほぼ一定）、ウェブビュー 0.31 GB |
| 保存（音声込み .vdoc 116 MB） | 1.1 秒 |
| .vdoc 内の音声 | 原本と SHA-256 一致（AT-001） |
| 本文の末尾までスクロール | 0.2 秒 |

所見:
- 認識中の RSS 増加（約 0.65 GB）はエンジン（モデル・推論の作業領域）で、Segment 数に比例して増え続けない。
- 実機（Windows・ノート PC）では CPU が少ないことが多いので、リリース判定では対象機で取り直す。
- 録音と同時の認識・バッチの縮退（AT-021）は単体テストで確認済み。実機での同時負荷は未測定。


## 録音ジャーナルの100ms永続化ベンチマーク（R07）

録音ジャーナルの実ストレージ同期性能は、ASRのE2E測定とは分けて測る。
次のコマンドは実ファイルに対して100ms相当（16kHz monoなら1,600 frames）のPCMを追記し、
各回で sync_data を実行する。既定は1時間分（36,000回）で、実行環境の一時ディレクトリを使う。

```bash
cargo run --release -p audio --example journal_bench
# ストレージを指定して60分試験
JOURNAL_BENCH_DIR=/path/to/test-volume JOURNAL_BENCH_SECONDS=3600 \
  cargo run --release -p audio --example journal_bench
```

結果には全体時間、実効スループット、persist処理遅延のp50/p95/p99/max、最大未保存PCM容量、
ジャーナルサイズを出す。SSD・HDD・USBストレージ等で個別に実行し、結果とOS/FS/デバイスを
記録すること。CIでは実機依存のため実行せず、ビルド・テスト対象としてコンパイルする。

このベンチマークは実測ツールであり、まだ対象WindowsノートPC・USBストレージ等の測定結果を
代替しない。リリース判定では実機結果を別途記録する。
