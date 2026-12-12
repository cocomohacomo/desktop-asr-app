# プロダクトレベル追加コードレビュー: 音声保全・メモリ・並列処理・ASR速度・編集整合性

- レビュー日: 2026-12-12
- 対象リポジトリ: `cocomohacomo/desktop-asr-app`
- 対象ブランチ: `main`
- 基準コミット: `8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4`
- 対象変更: A1〜A5、B1〜B3、C1〜C6、D2/D3を含む直近UX統合実装
- レビュー方式: GitHub上の現行ソース・関連設計書・既存テスト実装の静的レビュー
- コード変更: なし（本PRはレビュー文書のみ）
- テスト/ベンチマーク: 本レビューでは実行していない。Cursor側の実機ビルド・実機テストとは別の静的レビューである。

## 1. 結論

今回の変更で、録音ジャーナル、PCM供給上限、ASR世代管理、Final配送、編集差分、話者操作Undoなどの重要な保護機構は維持・拡張されている。一方、現行mainのコードから、次の問題を確認した。

| ID | 優先度 | 判定 | 領域 | 要点 |
|---|---|---|---|---|
| APR-01 | **P0** | **実装欠陥を確認** | 音声データ保全 | 緊急退避の分割書込みがチャンネルフレーム境界に揃っていない。3/5/6ch等でサンプル欠落・チャンネル位相ずれが起きる |
| APR-02 | P1 | 未解消の構造リスク | メモリ・並列処理 | Final EventPumpとCore Actor mailboxが無界キュー。遅いconsumerでメモリが増え続け得る |
| APR-03 | P1 | 性能上の実装問題 | 認識速度 | TextStageのDocumentView投影がSegment数に対して二重線形探索となり、文書が大きくなると二次時間化する |
| APR-04 | P2 | 計測値の不整合 | ASR速度 | 多チャンネルqueued sample数をチャンネル数で補正せず秒換算し、Batch Governorが実際より長い遅延と判断する |
| APR-05 | P2 | 性能リスク | メモリ監視 | idle時のメモリ取得でSystemを毎回新規生成し、Actorメッセージごとにrefreshする |
| APR-06 | P2 | 大規模編集の性能リスク | 編集・文書整合性 | 複数Segment選択テキスト取得がSegment数に対して二次時間化する |
| APR-07 | P2 | 容量上限の保証不足 | キャッシュ | 音声キャッシュ2GiB上限の排他はAudioCacheインスタンス内に限られ、複数インスタンス/プロセス間では上限超過の可能性 |

**リリース前に必ず修正すべきものはAPR-01です。** 録音先への書込みに失敗し、さらに終了時の緊急退避へ進むという異常系で発生する問題ですが、複数チャンネル音声のサンプルを失うため、音声保全の絶対条件に反します。

APR-02は既知のR25-2残課題です。APR-03/04/05は性能劣化またはスロットリング誤判定を招くため、長時間・大規模データ試験の計測と併せて対応すべきです。

## 2. APR-01: 緊急退避時のマルチチャンネルPCM欠落（P0）

**対象**
- `crates/audio/src/recorder.rs`: `EMERGENCY_CHUNK_SAMPLES`、`UnsavedTail::persist_emergency`
- `crates/audio/src/journal.rs`: `JournalWriter::append`

**確認したコード経路**

1. `persist_emergency` は、退避対象PCMを `samples[skip..].chunks(EMERGENCY_CHUNK_SAMPLES)` で分割する。
2. `EMERGENCY_CHUNK_SAMPLES` は固定値 `262_144`。
3. 各chunkを `JournalWriter::append` に渡す。
4. `JournalWriter::append` は `interleaved.len() / channels * channels` までしか追加せず、フレーム未満の端数サンプルを切り捨てる。

参照:
- [recorder.rs:20](https://github.com/cocomohacomo/desktop-asr-app/blob/8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4/crates/audio/src/recorder.rs#L20)
- [recorder.rs:385-410](https://github.com/cocomohacomo/desktop-asr-app/blob/8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4/crates/audio/src/recorder.rs#L385-L410)
- [journal.rs:346-349](https://github.com/cocomohacomo/desktop-asr-app/blob/8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4/crates/audio/src/journal.rs#L346-L349)

**なぜ欠陥か**

固定chunk長262,144は、全てのチャンネル数の倍数ではない。例えば6chでは余り4、5chでは余り4、3chでは余り1となる。各chunkの末尾が切り捨てられ、次chunkは切り捨て前の固定位置から始まるため、欠落だけでなく以降のインターリーブのチャンネル位相もずれる。

この経路は通常の録音書込みではなく、主ジャーナルへ書けない末尾を独立した緊急ジャーナルへ退避する経路である。通常時の録音テストが成功していても検出できない。

**影響**
- 緊急退避された複数チャンネル音声のPCMサンプルが欠落する。
- チャンネル数によってはchunk境界以降のチャンネル対応が崩れる。
- 復旧時にCRC・フレーム連続性が正しくても、欠落したPCMを元に戻せない。破損ではなく、整形式の短い音声として確定する危険がある。

**修正案**
- chunk長をチャンネル数の倍数に丸める。例: `chunk_samples = (EMERGENCY_CHUNK_SAMPLES / channels) * channels`。
- `channels == 0` は既存のジャーナル形式検証で拒否されるが、分割計算前にも不変条件を明示する。
- `skip` と各chunk開始位置が常にチャンネル数の倍数であることをassertまたは検証する。
- 可能なら「サンプル数」ではなく「フレーム数」で分割し、`frames_per_chunk * channels` でスライスする。

**必須回帰テスト**
- 3ch、5ch、6ch、8chのPCMを、固定chunk境界を2回以上越える長さで作る。
- `persist_emergency` 後に全PCMを読み戻し、元PCMとサンプル単位で完全一致すること。
- 途中chunkのwrite/sync失敗後に再試行しても、欠落・重複・チャンネルずれがないこと。
- 退避先に既存partがあり、`skip` が0以外のケースも確認する。
- mono/stereoだけの既存テストでは、この不具合を検出できない。

## 3. APR-02: Final配送とActor mailboxの無界キュー（P1、既知残課題）

**対象**
- `crates/events/src/pump.rs`
- `crates/asr-adapter/src/live.rs`
- `crates/app-core/src/actor.rs`

**確認内容**

- EventPumpは `mpsc::channel` を使用し、Final等のイベントを無界で蓄積する。
- `pending` / `peak_pending` は滞留数の計測であり、上限ではない。
- EventPumpのhandlerはActorのsenderへMessageを送る。
- Core Actor側も `mpsc::channel::<Message>` の無界mailboxである。
- EventPumpのpendingが減っていても、Actor mailbox側にMessageが蓄積している可能性がある。現在のEventPump計測だけでは後段の滞留を把握できない。

参照:
- [pump.rs:76-103](https://github.com/cocomohacomo/desktop-asr-app/blob/8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4/crates/events/src/pump.rs#L76-L103)
- [pump.rs:132-169](https://github.com/cocomohacomo/desktop-asr-app/blob/8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4/crates/events/src/pump.rs#L132-L169)
- [actor.rs:955-960](https://github.com/cocomohacomo/desktop-asr-app/blob/8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4/crates/app-core/src/actor.rs#L955-L960)

**影響**
- UI/ActorがFinalを処理する速度よりASR callbackがFinalを生成する速度が上回ると、イベントpayloadを含むキューが増え続ける。
- 長時間認識、Final flood、低速PC、UIスレッド停止・遅延でRSSが上限なく増加する可能性がある。
- 終了時のdrainが大量イベント待ちとなり、終了時間も伸びる。
- Finalを捨てない設計自体は正しいが、無界RAMキューをそのままデータ保全策とみなすことはできない。

既存の `docs/r22-r30-progress.md` でもR25-2は「計測を追加、永続spillは未着手」と記録されている。今回のコードでもこの状態は変わっていない。

**推奨対応**
1. EventPump pendingだけでなく、Actor mailboxのpending数・最古Message age・Final受信からCore反映までの遅延を計測する。
2. 1h/8h/24h、Final flood、低速consumer、Actorの一時停止を含む耐久負荷でpeak RSSとqueue peakを記録する。
3. Finalを捨てず、FFI callback内で同期I/Oや長時間blockingを行わない条件を満たすspill/backpressure方式を設計する。
4. 有界化を単純なbounded channelへの置換で済ませない。callbackがブロックまたはsend失敗してFinalを失う設計は禁止。
5. spillに移る場合はsequence、stream generation、event kind、payload length、checksum、再読込後の順序・重複検証を持つ。
6. 「Final受信済み」と「Coreへ反映済み」を区別し、配送不能時は完了扱いにしない。

## 4. APR-03: TextStageのView投影が二次時間化（P1）

**対象**
- `crates/app-core/src/text_stage.rs`: `TextStage::project`
- `crates/app-core/src/core.rs`: View構築

**確認したコード**

`TextStage::project` は、View内の各Segmentについて `document.segments().iter().find(...)` で元Segmentを再検索している。ViewとDocumentのSegment数が同程度なら、1回の投影で最大O(N²)の比較になる。さらに比較ごとにSegment IDを文字列化している。

`Core` のView構築時にこのprojectが呼ばれるため、文書が成長するほどFinal後のView再構築コストが増える。

参照:
- [text_stage.rs:148-169](https://github.com/cocomohacomo/desktop-asr-app/blob/8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4/crates/app-core/src/text_stage.rs#L148-L169)
- [core.rs:260-276](https://github.com/cocomohacomo/desktop-asr-app/blob/8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4/crates/app-core/src/core.rs#L260-L276)

**影響**
- Segment数が増えるにつれてFinal反映後のView更新が遅くなる。
- ASR callbackからActorへイベントが到着してもCore反映が追いつかず、APR-02のイベント滞留を増幅する可能性がある。
- 編集や検索そのものではなく、認識結果の表示反映がボトルネックになる恐れがある。

**修正案**
- View投影の開始時にSegment ID→Segment参照のHashMapを一度作る。
- 既存のDocument indexが利用できるなら、文字列ID変換を介さずID型で参照する。
- ViewとDocumentの順序・件数が同一という不変条件を保証できる場合は、ID照合なしの同一index参照も検討する。ただし、順序一致をテストで保証する。
- 2万/5万/10万SegmentでView投影時間とFinal反映p50/p95/p99を比較する。

## 5. APR-04: 多チャンネルqueued durationの過大計上（P2）

**対象**
- `crates/asr-adapter/src/live.rs`
- `crates/app-core/src/recognition.rs`
- `crates/app-core/src/batch.rs`

**確認したコード**

- `feed_interleaved` は `samples.len()`（全チャンネル分のfloat数）をqueued counterへ予約する。
- `Worker::record` もqueued counterから全チャンネル分のsample数を減算する。
- 一方、`FeedStats::queued_sec()` は `queued_samples / 16_000` としており、チャンネル数で割っていない。
- `Recognizer::backlog_sec` はこの値を返し、Batch Governorが2秒/1秒のしきい値でバッチ処理を待たせる。

参照:
- [live.rs:100-109](https://github.com/cocomohacomo/desktop-asr-app/blob/8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4/crates/asr-adapter/src/live.rs#L100-L109)
- [live.rs:329-357](https://github.com/cocomohacomo/desktop-asr-app/blob/8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4/crates/asr-adapter/src/live.rs#L329-L357)
- [live.rs:780-810](https://github.com/cocomohacomo/desktop-asr-app/blob/8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4/crates/asr-adapter/src/live.rs#L780-L810)
- [recognition.rs:150-170](https://github.com/cocomohacomo/desktop-asr-app/blob/8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4/crates/app-core/src/recognition.rs#L150-L170)
- [batch.rs:65-86](https://github.com/cocomohacomo/desktop-asr-app/blob/8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4/crates/app-core/src/batch.rs#L65-L86)

**影響**

Nチャンネル時のqueued秒数が概ねN倍に見える。例えば6chで実際のqueued durationが0.5秒なら、現行計算では3秒相当となる。Batch Governorが実際より大きな遅延と判断し、バッチを必要以上に待たせる可能性がある。

**修正案**
- メモリ上限用のsample数と、遅延時間用のframe数を別カウンタで管理する。
- queued frame数をチャンネルあたりで予約・解放し、durationはframes/16kで算出する。
- チャンネル数が途中で変わる場合も、予約と解放が一致することを試験する。
- 1ch/2ch/3ch/6chで同じ実時間のキューを作り、queued_secが一致する回帰テストを追加する。

## 6. APR-05: メモリ測定の過剰な再生成（P2）

**対象**
- `apps/desktop/src-tauri/src/lib.rs`: `available_memory_mb`
- `crates/app-core/src/actor/engine.rs`: `maintain_engine`
- `crates/app-core/src/actor.rs`: Actor message loop

**確認内容**

Tauri側の `available_memory_mb` は呼ばれるたびに `sysinfo::System::new()` を作り、`refresh_memory()` を実行する。Actor loopは各Message処理後に `maintain_engine()` を呼ぶ。録音・ファイル認識中は測定を避けるが、idle中はUI操作や通知等のMessageごとにメモリ測定を繰り返す。

参照:
- [lib.rs:180-190](https://github.com/cocomohacomo/desktop-asr-app/blob/8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4/apps/desktop/src-tauri/src/lib.rs#L180-L190)
- [engine.rs:150-180](https://github.com/cocomohacomo/desktop-asr-app/blob/8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4/crates/app-core/src/actor/engine.rs#L150-L180)
- [actor.rs:985-995](https://github.com/cocomohacomo/desktop-asr-app/blob/8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4/crates/app-core/src/actor.rs#L985-L995)

**影響**
- OSメモリ情報のrefreshとSystem構築を必要以上に繰り返す。
- Actor処理時間を増やし、イベント処理の余裕を減らす可能性がある。
- しきい値の境界で細かく状態を再評価する必要はなく、測定頻度を制御できる。

**修正案**
- Systemインスタンスを再利用するか、メモリ取得を1〜5秒程度の最小間隔で制限する。
- 最終測定時刻と最終値を保持し、設定変更時に必要なら即時再測定する。
- 測定処理のp95時間とActor Message処理時間を記録する。

## 7. APR-06: Segment横断コピーの二次探索（P2）

**対象**
- `apps/desktop/src/app/documentSelection.ts`: `spanText`

**確認したコード**

`segmentsInSpan` で範囲内IDを列挙した後、各IDについて元のSegment配列へ `find` を実行している。選択範囲内Segment数がNに近いと、コピー用テキストの生成がO(N²)になる。

参照:
- [documentSelection.ts:49-58](https://github.com/cocomohacomo/desktop-asr-app/blob/8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4/apps/desktop/src/app/documentSelection.ts#L49-L58)
- [documentSelection.ts:103-115](https://github.com/cocomohacomo/desktop-asr-app/blob/8b3f98da19e6fc14bd5e2758ed44ba020e13e0c4/apps/desktop/src/app/documentSelection.ts#L103-L115)

**修正案**
- 開始・終了indexを1回求め、配列sliceを直接mapする。
- ID検索が必要な場合は、selection操作の間だけID→index Mapを使う。
- 2万Segmentを跨ぐ選択のコピー・切り取り・貼り付けの応答時間を測定する。

## 8. 編集データ整合性の評価

今回確認した範囲では、次の保護設計は維持されている。

- Segment編集は全文置換ではなく最小差分TextOpを使い、既存文字の時刻・話者情報を保持する経路になっている。
- 編集開始revisionを基点に確定し、編集中に到着したFinalを保持した最新文書へ差分を適用する設計。
- Segment横断の選択は書記素offsetへ変換してからTextOp化する。
- DocumentChangeは変更Segment/Chunk/系譜を差分で保持し、Undo/Redo適用時に対象の一致を検証する。
- 話者一覧操作はUndoEntry.extraへ含め、話者span変更と一覧変更を同一Undo単位にする。

ただし、次の項目は静的レビューだけでは受入済みとできない。

| ID | 確認項目 | 判定 |
|---|---|---|
| ED-01 | WebView2実IMEでSegment横断選択中の変換・確定・取消 | Cursor実機試験待ち |
| ED-02 | IME変換中にFinalが到着した場合の編集開始revision合成 | 高負荷統合試験待ち |
| ED-03 | Undo/Redoと話者統合・削除・一括割当の相互作用 | 既存単体試験に加え大規模文書で確認 |
| ED-04 | TextOpのstale revision・locked Segment拒否時に本文/話者span/時刻が不変 | 明示的な拒否経路の統合試験を追加 |
| ED-05 | Segment削除・空Segment・複数Chunk関連付けを伴う横断編集 | 端点・短区間・先頭末尾を含むproperty/fuzz試験を追加 |

特に、ED-02はIMEイベントとFinalイベントの順序が交錯するため、実機でイベント順を記録して検証すること。

## 9. 音声保全・メモリ安全性の現状評価

| 項目 | 現行評価 | 補足 |
|---|---|---|
| 録音ジャーナルのCRC/フレーム連続性 | 良好 | 壊れた末尾の検出・修復経路あり |
| 通常録音のpending PCM上限 | 良好 | 時間・bytes両方の上限、上限時に黙って捨てず停止 |
| 緊急退避 | **APR-01修正必須** | マルチチャンネルchunk境界の欠落 |
| 退避partの冪等統合 | 良好 | 重複PCM照合と再読込検証あり |
| Finalイベントのメモリ上限 | 未達 | APR-02、R25-2 |
| PCM供給キュー | 有界 | sample数予算とCommand queue容量あり |
| 多チャンネル遅延メトリクス | 要修正 | APR-04 |
| AudioCache容量上限 | 単一インスタンス内 | 複数プロセス共有時の上限保証は別途確認 |
| ASRモデル/バッチ同時実行のピークRSS | 未計測 | 低メモリ環境で計測が必要 |

## 10. 推奨対応順

1. **APR-01を最優先修正**。3/5/6/8chの緊急退避サンプル完全一致テストを追加する。
2. **APR-03を修正**。TextStageのSegment ID検索を1回のMap構築へ変更し、大規模View投影を測定する。
3. **APR-04を修正**。queued frame durationを正しく計測し、Batch Governorの多チャンネル回帰テストを追加する。
4. **APR-02の設計・計測を開始**。EventPumpとActor mailboxの両方を計測し、Finalを失わない有界化/永続spill設計をADR化する。
5. **APR-05/06を改善**。メモリ測定の間隔制御とSegment横断コピーの線形化を行い、p95を比較する。
6. **ED-01〜05をCursor実機試験と統合試験で閉じる**。CI greenと実機受入を分離して記録する。

## 11. CI・実機検証ゲート

本レビューではCIを再実行していない。前回確認したmainのCI成功を、このレビューでの新規修正の合格根拠として流用しないこと。

APR-01等を修正するPRでは、CI投入前に差分レビューを行い、次を確認する。

- Rust fmt / clippy（warningsをエラー扱い）
- Rust Linux / Windows
- Frontend typecheck / test / build
- 3/5/6/8ch緊急退避のPCM完全一致
- 多チャンネルqueued_secとBatch Governorの境界試験
- TextStage投影の2万/5万/10万Segmentベンチマーク
- 1h/8hのFinal flood・低速consumerでRSS/queue peakを計測

Cursor実機受入では次を確認する。

- 実マイクの1/2/3/5.1/8ch等、利用可能なチャンネル構成での録音とASR
- 録音先ディスクフル/アクセス拒否中のStopと緊急退避
- 緊急退避後の元PCMとのサンプル完全一致
- WebView2 IMEの変換中Final到着、Undo/Redo
- 低メモリPCでLive/Offline/Batchを組み合わせたRSS・応答性

## 12. 最終判定

- **P0の実装欠陥**: APR-01。修正とマルチチャンネル回帰テストが必要。
- **P1の残存リスク**: APR-02（既知の無界Final配送）とAPR-03（View投影の二次時間化）。
- **P2の性能課題**: APR-04〜APR-06。
- **編集データ整合性**: 静的コード上の基本設計は妥当。ただし実IMEとFinal競合の実機・統合試験は未完了。
- **リリース判定**: APR-01修正、APR-02のメモリ上限方針確定、実機受入結果を確認するまで「リリース可」とは判定しない。

この文書の指摘は、対象コミットのコードパスから確認したものと、負荷・実機での再現を要するリスクを分けて記載している。実行時に必ず発生すると断言できない項目は、修正前に再現・計測テストを追加してから対応する。


## 12. 2026-12-12 実装フォローアップ（PR #40 main統合済み）

- 基準main: `cb94e291fd0d949ecae4a73d18a979d8f86bed82`
- 実装ブランチ: `feat/apr-02-b-applied-cursor-20261212`
- PR: #40、squash merge `9b38dd2380f2c859f7c13382c2ad43671381913a`
- CI: run #482、Linux/Windows Rust fmt・Clippy・workspace tests、Frontend typecheck/test/build 全成功。
- ローカルビルドは未実施。CI結果とGitHub上の差分レビューで確認。

### APR-05: メモリ監視の再利用・間隔制御

**実装修正**
- `LiveEngines` のインスタンス内で `sysinfo::System` を1回生成し、繰り返し再利用する。
- 最終更新時刻と空きメモリ値をキャッシュし、OSメモリrefreshを3秒間隔に制限する。
- Actorからの呼び出しはMutexで保護し、同時呼び出しでもSystemを並行refreshしない。
- 間隔境界の単体テストを追加。

**残る検証**
- Windows/Linux CIはPR #40 run #482で成功済み。
- 実機でEngine maintenanceのメッセージ頻度、Actor message処理時間p95、メモリ測定p95を計測する。
- 起動直後は初回呼び出しでrefreshし、その後は最大3秒の古さを許容する設計である。メモリ不足判定に即時再測定が必要な経路が別途ある場合は、専用force-refresh APIを追加する。

### APR-07: AudioCacheの共有容量競合

**実装修正**
- 同一プロセス内のAudioCacheインスタンスは、canonicalized cache directory単位の共有Mutexを利用する。
- 各ensure処理はキャッシュpayloadディレクトリの親に置く安定した `.<directory>.audio-cache.lock` を開き、OS排他ロックを保持したまま容量確認、prune、コピー、touchまで実行する。ロックファイルは音声ファイル一覧と容量計測の対象に含めない。
- ロックファイルはprune対象から除外し、ロック中に削除されて別inodeになる競合を防ぐ。
- 別インスタンスの共有ゲート、ロックファイルの維持、スレッド間直列化、別プロセス間ロックを検証するテストを追加。
- コピー失敗時の既存テストはロック用ファイルをキャッシュpayloadとして数えないよう修正。

**残る検証**
- Linux/Windows CIでOSロック試験はPR #40 run #482で成功済み。
- 複数プロセスが同時に異なる音声をensureする負荷試験で、実ファイル総量が2GiBを超えないことを確認する。
- この保証は同じロックファイル/OSロック方式に従う現行バージョン同士の協調動作を前提とする。ロックを無視する旧バージョンや、ロック意味論を保証しない特殊ファイルシステムとの混在は保証対象外。

### APR-02-B: 適用済みカーソルの基礎実装

**実装修正**
- versioned fixed-record（20 bytes）append-only cursor、CRC32C、排他OS lock、sync_dataを追加。
- torn final recordのみ切り詰め、完全な破損はfail-closedとする。
- カーソルの連続シーケンス進行を強制し、回帰・飛び越しを拒否する。
- journal最終sequenceよりcursorが先行する場合にエラーとする。
- 既適用sequenceより後ろのjournal recordを順次読むAPIを追加。

**未解決の安全境界**
- CoreのFinal適用とcursor更新は同一トランザクションではない。Core更新後、cursor同期前のクラッシュでFinalが再送される可能性がある。
- 現行 `TextStage` のFinal対応表はプロセス内状態で、document resetで消える。Finalイベント自体の適用も同じイベントを再適用すると新しいChunk/Segmentを追加し得る。そのため、現状のCoreは再起動をまたぐ重複適用に対して冪等ではない。
- Core側へ永続イベントIDの重複排除を実装し、project save/recoveryとcursorの永続化順序を決めるまで、Exactly-once・journal replay完了とは扱わない。
- journal/cursorファイル初回作成時の親ディレクトリエントリ同期も未実装。ファイルrecordの`sync_data`だけで電源断時の新規ファイル名の永続性まで保証すると主張しない。Linux/Windows別のdirectory durability処理とfault試験を追加してからproduction recoveryへ接続する。
- session/job ownership、journal location、cursor lifetime、クラッシュ復旧責任も未確定。APR-02-CのRAM queue有界化・spill接続は、この境界が解決するまで開始しない。

### リリースゲートとして残る項目

| 項目 | 状態 | 完了条件 |
|---|---|---|
| APR-02-B Core冪等適用 | 未完了 | durable event identity、再起動後dedupe、Core state/journalとcursorの順序保証 |
| APR-02-B owner/session回復 | 未完了 | journal/cursorの所有単位と復旧/削除ポリシー |
| APR-02-C RAM queue + durable spill | 未着手 | 非損失の順序保証、disk-full時のdegraded state、RAM実測 |
| APR-02-D Actor integration/barriers | 未着手 | 全sender経路でFinal-before-JobFinished/Shutdownを保証 |
| APR-02-E fault/stress/recovery | 未着手 | append/fsync/cursor/kill/disk-full/long-session試験 |
| ED-01〜05 | 実機/統合試験待ち | `docs/ed-01-05-device-acceptance-plan.md` の全受入項目に証跡を付ける |

CI成功だけで、ED実機試験や長時間ストレス試験を代替しない。


### 既存APR指摘のmain統合状況（PR #40候補ブランチ時点）

| ID | 対応状況 | 統合先 |
|---|---|---|
| APR-01 | 修正済み。PCM退避をマルチチャンネルframe境界に合わせ、異常入力を拒否する回帰テストを追加 | PR #34、main |
| APR-03 | 修正済み。TextStage投影のSegment検索を一括lookupへ変更 | PR #34、main |
| APR-04 | 修正済み。キュー時間をinterleaved sample数ではなくframe数から算出 | PR #34、main |
| APR-05 | System再利用・3秒間隔refreshを実装。CI成功、実機性能計測待ち | PR #40、main |
| APR-06 | 修正済み。範囲選択テキスト抽出の二次探索を線形化 | PR #34、main |
| APR-07 | 共有MutexとOSロックを実装。CIの別プロセスロック試験成功、容量上限負荷試験待ち | PR #40、main |
| APR-02 | A計測・低速consumer試験済み。Bカーソル基礎実装はmain統合済み。Core冪等適用・owner/session回復・C/D/Eは未完了 | PR #37〜#40、main |

APR-01/03/04/06はPR #34でmain統合済み。APR-05/07およびAPR-02-Bのカーソル基礎実装はPR #40でmain統合済み。ただし、PRマージとCI成功は実機性能計測・複数プロセス容量負荷試験・Core replay冪等性の完了を意味しない。
