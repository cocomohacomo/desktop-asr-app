# ASR ライブラリ（sherpa-embed-asr 0.20.0）の機能とアプリでの使い方

- 日付: 2026-12-26（ライブラリ `c81f5b2` を取り込み。§1 は 2026-12-08 の `0b1f308`、§1.1 は `49881dc`、§1.2 は `47653a6`、§1.3 は `b7a9768`、§1.4 が今回）
- 正本はライブラリの `include/sherpa_embed_asr/asr_c_api.h` と `docs/LIBRARY.md`。アプリはこの C の窓口を
  `crates/asr-adapter/src/sys.rs` で実行時に読み込む（107 関数のうち 56 を使う）。

## 1. 前回の更新（2026-12-08、`0b1f308`）でアプリに関係するもの

| 変更 | 内容 | アプリの対応 |
|---|---|---|
| `AsrEvent.lost_head_sec`（末尾に追加） | 確定（FINAL）で、発話の始めのうちエンジンが持てなかった秒数。通常 0。本文はその後ろだけ | 写しに追加（256 バイト）。0.05 秒以上なら警告の知らせ `asrLostHead`（範囲を指定した再認識を勧める） |
| `asr_audio_reader_open/read/status/close` | 音声ファイルをブロックごとに読む（PCM 全体を持たない。1 時間 48 kHz ステレオで RSS 1357 MB → 40 MB）。WAV/FLAC/MP3/CAF は直接、Ogg は圧縮データから、M4A/AAC/WMA は Windows の OS デコーダ | 未使用。アプリの取り込みは自前（`crates/audio`, symphonia: WAV・MP3・AAC/M4A・ALAC）でブロックごとに読んでいる。WMA・Ogg が要るならこれに替える候補 |
| `asr_audio_decode_file` | 中身が上のリーダーで最後まで読む実装に。壊れた・途中で切れたファイルは末尾で `ASR_ERR_FORMAT`（それまでのフレームは返る） | 試験（`asr-adapter/tests`）だけで使う |
| 統計（`asr_engine_stats_json`） | `pool_asr_threads`、`session_audio_dropped`、`span_head_lost`、`mix_cancelled`、`vad_zero_padded`、話者の付け直しの上限超え（`relabel_*_forced`・`relabel_consensus_skipped`） | 新しい項目は画面に出さない（§3 の 3） |
| 入力の検査 | 1〜64 チャンネル、1 kHz〜768 kHz。範囲外は拒否 | アプリの録音・取り込みは範囲内 |
| 設定 `storage.session_audio_max_hours`（既定 12 時間） | セッション音声の上限 | アプリはセッション音声を使わない（音声の正本は .vdoc） |
| 声紋ストア | ラベル・拒否・解除をストアのロックの中で読み直して適用（他の保持者の変更を上書きしない） | そのまま恩恵（API は同じ） |
| Windows の修正（実機 PC21T0075） | モデル取得・numpy のパック・テストの停止。ORT の版の衝突（API 28 と 1.24.1）は sherpa-onnx の wheel 側の問題 | アプリは ASR の DLL を `asr\` から先に探す（`LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR`）ので、同梱の ORT を使う |

構造体の互換: 欄は末尾にだけ足される。アプリはネイティブの `asr_event_struct_size()` が写し（256）以上であることを
読み込み時に確かめ、古いライブラリ（248）は「互換でない」として使わない（配布物は必ず組で作り直す）。

## 1.1 2026-12-24 の 1 回目の更新（`49881dc`）でアプリに関係するもの

版は 0.20.0 のまま、C の窓口と構造体は変わらない。

| 変更 | 内容 | アプリの対応 |
|---|---|---|
| `input_mode` をストリームの間で替えられる（`asr_engine_set_options`） | 自動判定は話し声が約 1 秒に満たないと mix になる | 認識モードが自動のとき、再認識には同じ音声の全体で決まった扱い（`input_mode_used`）を使う。次の認識では自動へ戻す |
| `relabel_changed_only=1` | 話者の付け直しを、変わった区間だけ送る（既定は約 30 秒ごとにセッションの全区間） | 有効にする。アプリの絞り込み（`RelabelFilter`）は残す（声紋の名前だけが変わった区間などを除く） |
| CORRECTION・NORMALIZED の `channel` | 別チャンネルの確定が同じ時刻でも区別できる | 正文・補正候補を確定に結びつけるキーにチャンネルを含める |
| 話者分離 | 3 人の会議が 2 人になる・1 人が何人にも割れるのを減らした（ライブラリの `docs/DIAR_OVERCOUNT.md`） | そのまま恩恵 |
| Windows | 日本語名のフォルダで起動しない（sherpa-onnx 1.13.3 以前）、System32 の古い `onnxruntime.dll` を読む、メディア機能の無い Windows で DLL を読めない、を直した | 同梱するファイルは同じ。日本語名のフォルダの修正は、同梱する sherpa-onnx 1.13.8 では逆に起動しなくしていた（`1fd1a05`、実機で発見）ので、1.13.4 以降には UTF-8 のパスを渡す版にした |

## 1.2 2026-12-24 の 2 回目の更新（`47653a6`）でアプリに関係するもの

版・C の窓口・構造体・同梱するファイルは変わらない。アプリのコードの変更も要らない。

| 変更 | 内容 | アプリへの影響 |
|---|---|---|
| 認識モデルを onnxruntime で直接動かす（`asr_native_decode`、既定で有効） | 演算をまとめ、予測を使い回す。結果の違いは丸めの範囲。動かせないモデルでは元の認識器に戻る | 速さ・CPU・メモリ（下の表）。問題が出たら `asr_native_decode=0` で元に戻せる |
| 候補の選び方（`asr_length_norm`、既定 0） | 長い文を有利にしない。聞こえていない言葉が付きにくくなり、脱落は少し増える | 確定の文が一部変わる |
| 壊れた標本（NaN / Inf） | 多チャンネルの入力で、後の言葉が抜け続けていたのを直した | そのまま恩恵 |
| 欠落を補った確定の文字時刻 | 継ぎ目で重なった文字の時刻がずれていたのを直した | そのまま恩恵（文字の時刻を使う） |

計測（Linux、4 コア、アプリの設定。日本語の短い発話をつないだ 30 分の音声。`49881dc` → `47653a6`）:

| | 処理時間 | CPU 時間 | 最大メモリ |
|---|---|---|---|
| 話者識別なし | 41.2 → 22.5 秒 | 150 → 80 秒 | 641 → 561 MB |
| 話者識別あり（2 回） | 46.8・45.9 → 41.4・39.3 秒 | 171・167 → 151・141 秒 | 744・739 → 649・630 MB |

## 1.3 前回の更新（2026-12-25、`b7a9768` = `f41152c` ＋ 文字起こし後のメモリの返却 ＋ Windows の m4a の読み取りの修正）でアプリに関係するもの

版・C の窓口・構造体・同梱するファイルは変わらない。アプリのコードの変更も要らない。

| 変更 | 内容 | アプリへの影響 |
|---|---|---|
| 文字起こしの終わりに、使っていないメモリを返す（`flush` の最後） | onnxruntime が、いちばん長い発話に要ったメモリを持ち続けていた | 常駐するエンジンの、待っている間のメモリが減る（下の表） |
| 話者の付け直しの計算 | 計算の順を替えて速くした。結果は同じ（ライブラリの記録で、別々の声 2,000 発話が 0.76 → 0.25 秒） | 長い会議の付け直しが速くなる |
| 声紋ストア | 保存に失敗した変更を「保存済み」と記録しない。開くときに例外が起きてもメモリを漏らさない | そのまま恩恵（形式は同じ） |
| 設定の書き出し・取り込み | 途中で失敗しても、声紋の平文をメモリから消す | そのまま恩恵 |
| 同音異義の候補 | 文か根拠が変わった所だけ計算し直す。結果は同じ | 長い会議で、確定ごとの計算が増え続けない |
| 句読点 | 半角の小数点を、全角にせずそのまま残す（3.5）。壊れた句読点モデルは初期化の警告に出す | 数字の表記が一部変わる |
| 音声ファイルの読み取り | つないだ MP3・Ogg を最後まで読む、壊れた Ogg で範囲外を読み書きしない、など | 影響なし（取り込みは `crates/audio` で読む） |
| 特徴量の計算を認識と話者モデルで共通にした | 表を使い回す。値はビット単位で同じ | わずかに CPU が減る |

計測（Linux、4 コア。`47653a6` → ライブラリ `c7a3788`。30 分の音声、アプリの設定。話者識別ありは各 2 回の平均、なしは各 2〜3 回の平均）:

| | 処理時間 | CPU 時間 | 最大メモリ |
|---|---|---|---|
| 話者識別なし | 31.9 → 31.1 秒 | 113 → 107 秒 | 573 → 601 MB |
| 話者識別あり | 55.5 → 54.7 秒 | 200 → 195 秒 | 619 → 620 MB |

`c7a3788` → `7339af9`（226 秒の音声、エンジンだけ、`MALLOC_ARENA_MAX=1`、3 回の平均）で、終わった後に残るメモリ:
話者識別あり 484 → 422 MB、続けて話者識別なしで作り直した後 421 → 348 MB。

確定の文は、短い音声 5 種で `47653a6` と `f019c45`（`b7a9768` との差は Windows の m4a の読み取りと配布物の検査だけ）が同じ。30 分の音声では 1 文だけ違うことがあるが、同じ版を 2 回動かしても同じ所が違う
（並列の実行順で変わる）。

## 1.4 今回の更新（2026-12-26、`c81f5b2`）でアプリに関係するもの

版・C の窓口・構造体・同梱するファイルは変わらない。

| 変更 | 内容 | アプリへの影響 |
|---|---|---|
| 認識のメモリ | onnxruntime が発話の長さごとの割り当て計画を持たない。読み込みで空いたメモリを返す | 認識中の最大メモリが約 25〜40 MB 減る（docs/performance.md） |
| 計算の使い回し | 予測と joiner の計算を発話の間で共有する | 結果は同じ |
| 自信のない短い確定（`short_text_min_logprob`、−0.35） | 誤って出た短い語を少し早めに捨てる | 「うわ。」のような誤りが減る。自信の低い短い相づちも消えることがある |
| 声紋と話者モデルの照合（`251939d`） | 声紋のファイルに、作ったときの話者モデルの印を付ける。別のモデルの声紋とは比べず、登録も断る | 別人の名前が付くのを防ぐ。印のない今までの声紋は同梱のモデルのものとして使える（`b7a9768` で登録したものを読み、追加できることを確認） |
| 句点の重なり | フィラーだけの文を消した後に「なります。。」と句点が残っていたのを直した | 正文化した本文の「。。」がなくなる |

## 2. 機能の一覧（C の窓口）

| 分野 | 関数 | アプリ |
|---|---|---|
| 版・構造体 | `asr_version`・`asr_event_struct_size`・`asr_config_struct_size`・`asr_error_name`・`asr_engine_last_error(_code)` | 使う（読み込み時の照合・エラー） |
| エンジンの作成 | `asr_config_init_sized`・`asr_engine_create_sized`・`asr_engine_is_ready`・`asr_engine_init_warnings`・`asr_options_dump`・`asr_bundle_check` | 使う（`_sized` 系）。`create`/`create_ex`/`init_defaults`/`init_low_mem` は旧形 |
| 音声の供給 | `asr_engine_push_pcm`・`flush`・`drain`・`pending_sec`・`reset`・`reset_diarization`・`set_options`・`rtf`・`stats_json` | 使う。複数チャンネルの録音・ファイルは混ぜずに `push_pcm_interleaved` で渡す（待ち行列の上限は 8 チャンネルまで時間の長さで同じ）。`push_pcm_channels` は同じ機能の別の形なので未使用 |
| イベント | PARTIAL・FINAL・SPEAKER・TURN・OVERLAP・RELABEL・CORRECTION・NORMALIZED・METRICS・ERROR・LLM_CONTEXT | 部分（チャンネルごと）・確定・話者・付け直し（RELABEL）・補正候補・正文化を使う。RELABEL は話者の変わった分だけを受け取り（`relabel_changed_only=1`）、記録・反映する |
| 話者 | `rename_speaker`・`speakers_json`・`diarization_available` | 使う。`relabel(_speakers)`・`label/reject/unlabel/merge_speaker`・`move_segment`・`label_requests_json`・`set_soft_cap`・`speaker_count` は未使用（話者の付け替えはアプリの文書側で行う） |
| 声紋（エンジン） | `voiceprint_available`・`voiceprint_reload`・`voiceprint_profiles` | 使う。`suggest/save/delete`・`enroll_speaker` は未使用（登録は下のストアで行う） |
| 声紋ストア | `asr_voiceprint_db_*`（開く・一覧・登録・ファイルから登録・削除・名前・有効/無効・状態） | 使う（話者ライブラリの画面） |
| ホットワード・辞書 | `set_hotwords`・`hotwords_json` | 使う。`asr_dictionary_apply` は未使用（辞書はアプリ管理 DB → ホットワード） |
| 確定の編集 | `asr_engine_edit_final` | 使う（ライブラリの学習に返す） |
| 同音異義 | `homophones_json`・`choose_homophone`・`homophone_evidence`・`add_homophone_evidence` | 未使用（候補はイベントの補正候補で受ける） |
| 文章の処理（エンジン外） | `asr_text_*`（正文化・選択・保留・確定・マスク確率） | 未使用（正文化はエンジンのイベント） |
| 文書の外部連携 | `export`・`transcript_clear`・`segment_count`・`llm_session_json`・`polish_*` | `export`・`transcript_clear` を使う。LLM 系は使わない（外部送信なし） |
| 設定・セッション | `export/import_settings(_ex)`・`export/import_session`・`save_session_audio` | 設定の書き出し・取り込みを使う。セッションは使わない |
| 暗号化 | `asr_seal_available`・`asr_file_seal`・`asr_file_unseal` | 使う（声紋の保護の有無の確認）。`asr_user_dir` は未使用 |
| 音声ファイル | `asr_audio_decode_file/_memory`・`asr_audio_reader_*` | 試験だけ（上の §1） |
| モデル | `asr_optimize_model` | 使う（モデルの最適化） |

## 3. 今後の候補（必要になったら）

1. Windows で WMA・Ogg を取り込むなら、取り込みを `asr_audio_reader_*` に替える（OS のデコーダを使えて、ブロックごとに読む）。
2. 1 本のマイクを 2 人で使うチャンネルを分けるなら `channel_diarization` を設定に出す（今は `separate` のとき 1 チャンネル＝1 話者）。
3. `stats_json` の `span_head_lost`・`vad_zero_padded` を診断ログに出す（取りこぼしの調査用）。
