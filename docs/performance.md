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

## 編集操作の応答（W2-7, 2026-12-17）

`cargo run --release -p app-core --example edit_bench [発話数...]`（既定 10000 100000）。
音声・ASR なしで、Core に発話数ぶんの文書を持たせ、文書の中ほどの発話に各操作を 20 回行った
1 回あたりの時間（Core の `execute` の中、イベント作成まで。UI 側の差分適用・描画は含まない）。
環境は上と同じ Linux コンテナ（4 vCPU）。

| 操作 | 1 万発話（中央値 / 最大） | 10 万発話（中央値 / 最大） | 10 万発話・REV-005 前 |
|---|---|---|---|
| 本文の編集（確定） | 9.2 ms / 13.7 ms | 120 ms / 143 ms | 227 ms |
| Undo | 6.3 ms / 7.5 ms | 82 ms / 104 ms | 170 ms |
| Redo | 6.3 ms / 9.2 ms | 82 ms / 107 ms | 175 ms |
| 発話の分割 | 7.6 ms / 12.1 ms | 98 ms / 107 ms | 217 ms |
| 発話の結合 | 7.5 ms / 11.3 ms | 98 ms / 118 ms | 209 ms |
| 話者の割り当て | 5.3 ms / 5.5 ms | 96 ms / 122 ms | 212 ms |
| 文書全体の取得 | 0.8 ms / 0.8 ms | 15.7 ms / 16.6 ms | 9.5 ms |
| Core の作成（開く） | 7.6 ms | 68 ms | 85 ms |

規模の目安: 60 分の音声で 765 発話（上の測定）。1 万発話はおよそ 13 時間、10 万発話は 130 時間を超える。

内訳（callgrind、2 万発話）: 操作ごとの `Core::publish` が 78%。画面向けの射影を文書全体について作り直し（27%）、
前の射影と比べて差分を作る（26%）。ほかに文字の段の射影（13%）、前の射影の解放（12%）、文書の検証（9%）、
変更の計算（9%）。どれも発話数に比例する。

GPT-REV-005/006（2026-12-18）で次を変え、どの操作も約半分になった（表の 3 列目が変更前）。
- 射影の差分（`projection::diff`）は、前後で同じ発話が並ぶ先頭と末尾を等値比較で先に除き、残りだけを照合する。
- 変更の計算（`DocumentChange::compute`）も先頭と末尾を `Arc` の同一性で除く。
- 変更の適用（`DocumentChange::apply`）は、ブロックを前から順に一度の走査で差し込む。順序が合わないときだけ従来の探索に戻る。
- 文字の段の射影は、発話の対応表（HashMap）を作らずに並びどおりに対応させる。
新旧の差分・適用が同じ結果になることは、乱数で作った変更による比較試験（`projection::diff_tests`・`change::splice_tests`）で確かめている。

残りの内訳（callgrind）: 画面向けの射影を文書全体について作り直す処理 35%、前の射影の解放 15%、文書の検証（`TranscriptDocument::new`）12%。

判断: 想定する長さ（数時間〜十数時間）では 1 回 5〜10 ms で、操作の応答に影響しない。10 万発話でも 0.1 秒前後。
さらに縮めるなら次の段は、変わった発話だけ射影し直す（`Arc<Segment>` が同じ発話は前の射影を使う）こと。
ただし射影にはロック・文字の段など文書外の情報が重なるため、作り直さない範囲を誤ると表示がずれる。必要になってから行う。

### PERF-004・PERF-005（音声経路のコピー）

- PERF-004（PCM を渡すときの `to_vec`）: ファイルの認識は 1 秒（16,000 サンプル、64 KB）ごとに 1 回写す。
  音声 1 秒あたり 64 KB の写しは、認識にかかる CPU 時間（RTF 0.034 = 音声 1 秒に 34 ms）に比べて
  数マイクロ秒で、0.1% に届かない。所有権を移す API に変える複雑さに見合わないため変えない。
- PERF-005（`NativeSamples::to_mono` の一時メモリ）: 製品のコードからは呼ばれていない（試験と PoC のみ。
  製品の取り込みは読み出したブロックごとに `recognition.rs` の `mix_down` で mono にする）。対応なし。


## ASR 長時間負荷・メモリ/バックプレッシャー計測（R2-002）

`asr-bench` の realtime モードは、音声を実時間で供給しながら次を JSON 出力する。

- Linux のサンプル済み peak RSS（約1秒間隔）とプロセス生存期間の VmHWM
- ASR 未供給キューの peak samples / seconds と engine pending seconds
- EventPump の pending 件数、payload bytes、最古イベント年齢の peak
- skipped/failed samples、blocked posts/time、handler panic の累積値
- push 回数・最大時間・50ms超過回数、Final 件数と baseline 一致

例: 5秒程度の試験音声を12回連結し、約60秒の実時間負荷を行う場合:

```bash
cargo run --release -p asr-host --bin asr-bench -- \
  --lib <native-library> --root <asr-model-root> --audio <test.wav> \
  --mode realtime --repeat 12 --gap-sec 0 --out asr-pressure-60s.json
```

`--repeat` は試験音声の長さに応じて設定し、目標時間に合わせる。60分試験なら合計音声長を約3600秒にする。CIではネイティブモデル/実時間待ちに依存する長時間測定を実行せず、対象機で JSON と Final 完全一致を保存する。VmHWM は同一プロセス内の全variantを通した最大値なので、variant間の厳密比較には各variantを別プロセスで実行する。

## 性能の目標値（SLO、2026-12-21 暫定）

R2-002・R3-003・P1-02 の判定に使う目標値。上の実測（Linux 4 vCPU）に余裕を見て決めた**暫定値**で、Windows の対象機（P0-07 の実機）で同じ道具で測り直して確定する。確定前は「計測済み・目標内」を PASS と書かない（台帳の決まりに従う）。

| 項目 | 規模・条件 | 目標（p95 / 上限） | 測る道具 | 現在の実測（Linux 4 vCPU、release、ウォームアップ 10 回の後 1 万発話 1000 回・5 万／10 万発話 200 回、2026-12-21） | 判定 |
|---|---|---|---|---|---|
| 本文の編集・Undo・Redo・分割・結合・話者（Core） | 1 万発話 | p95 ≤ 50 ms | `edit_bench` | p95 最悪 12.7 ms（話者）/ p99 13.9 ms（n=1000） | 目標内（Linux） |
| 同上 | 5 万発話 | p95 ≤ 120 ms | `edit_bench` | p95 最悪 66.3 ms（本文の編集）/ p99 69.6 ms（n=200） | 目標内（Linux） |
| 同上 | 10 万発話 | p95 ≤ 250 ms | `edit_bench` | p95 最悪 151.7 ms（話者）/ p99 159.0 ms（n=200） | 目標内（Linux） |
| 文書を開く（Core の作成） | 10 万発話 | ≤ 500 ms | `edit_bench` | 75 ms | 目標内（Linux） |
| 1 画面ぶんのスクロール（UI） | 1 万発話 | p95 ≤ 100 ms | 未整備（`tools/e2e/perf.mjs` は 765 発話で末尾まで 0.2 秒を測るだけで条件が違う） | **未測定** | 判定不可 |
| 認識中のコアの RSS | 60 分音声 | ≤ 1.5 GB、増加が Segment 数に比例しない | `asr-bench`（RSS/VmHWM） | 1.22 GB（2026-12-07） | 目標内（Linux） |
| 長時間録音中の RSS の増加率 | 60 分録音 | 10 分以降 ≤ 20 MB / 10 分 | タスク マネージャー（P0-07 L-01） | **未測定**（実機） | 判定不可 |
| EventPump の滞留 | 認識中 | 滞留 bytes ≤ 上限の 50%、最古の滞留 ≤ 2 秒 | `asr-bench` | **未測定**（固定環境） | 判定不可 |
| 起動時の復旧の検査 | 正常 200 件 + 壊れた 20 件（scan 単体）／ 200・500 件（実起動経路: 起動 → 候補の通知） | 200 件 ≤ 1 秒、500 件 ≤ 3 秒、止める合図で残りを調べず終了後に候補を出さない | `startup_scan_of_200_journals…`・`startup_path_delivers_hundreds_of_recovery_candidates_within_the_slo`（CI で毎回） | scan 162 ms、実起動経路 200 件 208 ms・500 件 512 ms（いずれも debug ビルド） | 目標内（CI で常時確認） |
| 起動・終了の繰り返し | 200 周期 | スレッド数が増えない、RSS 増加 ≤ 32 MiB + 64 KiB/周期 | `repeated_start_edit_shutdown_does_not_leak_threads`（`VDOC_STRESS_CYCLES=200`） | 通過 | 目標内（Linux のみ。Windows は P0-07 L-03） |

p95・p99 は最近順位法。最初の 10 回を捨て、1 万発話は 1000 回・それ以上は 200 回測る（`EDIT_BENCH_REPEAT` で変更）。測定環境: Intel Xeon 2.10 GHz 4 vCPU のクラウドコンテナ、release ビルド、1 プロセス 1 回の実行（2026-12-21）。複数プロセス・複数回の集約と CPU 周波数の記録は Windows 対象機での確定時に行う。Windows 対象機で同じ道具を回して確定するまで、表の「目標内」は Linux での参考であり受け入れの PASS ではない。