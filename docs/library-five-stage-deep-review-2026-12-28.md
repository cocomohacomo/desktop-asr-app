# Rustライブラリ全域 5段階Deepレビュー

- 実施日: 2026-12-28
- 対象リポジトリ: cocomohacomo/desktop-asr-app
- レビュー基準コミット: 2907a06ed0b101a5b7ea55451d8b3dacd98a0164
- 対象範囲: crates/*/src 配下のRustソース 12クレート・136ファイル
- 変更種別: レビュー報告のみ。プロダクトコードは変更していない。

## 1. 結論

Rustソース136ファイルを棚卸しし、データモデル・入力検証・永続化・スレッド境界・メモリ所有権・ホットパスを5段階で確認した。優先して対応すべき課題は次の4領域である。

1. 外部ファイル由来の話者範囲を検証する際の整数オーバーフローによるpanic。
2. バッチ出力のハードリンク失敗時フォールバックにある、既存ファイルを上書きし得る競合窓。
3. プロジェクトOpen処理が世代番号で結果を無効化するだけで、古い読み込み作業自体を抑制しないことによるスレッド・ピークメモリの増幅。
4. ASRエンジンの直列化待ちが30秒でfail-openとなり、前のエンジンが破棄されていなくても次のモデル読み込みへ進めること。

加えて、.vdocの読込・保存、発話編集、録音ジャーナル、欠落メタデータには、大規模・長時間利用時のピークメモリと処理時間を改善できる余地がある。これらはコード構造上のコストを確認したものであり、今回新たにベンチマークを実行して性能劣化量を測定したものではない。

**総合判定:** P1項目を先に修正・検証し、その後にP2のメモリ・速度改善を段階的に進める。計測前にデータ構造や索引を増やす最適化は避ける。

## 2. 対象範囲

| クレート | Rustソース数 | 主な確認領域 |
|---|---:|---|
| app-core | 56 | アクター、保存・復旧、認識、録音、編集、プロジェクトロック |
| asr-adapter | 11 | FFI境界、エンジン、イベント、音声供給、声紋 |
| audio | 12 | Capture、Recorder、Journal、Resampler、Reader、Playback、Output |
| batch | 5 | Job DB、識別、成果物公開、再開・回復 |
| contract | 8 | コマンド・イベント・wire契約 |
| domain | 13 | ID、時間軸、Segment、Document、テキスト |
| editing | 5 | 編集セッション、差分、Undo/Redo |
| events | 3 | イベント配送、世代管理 |
| os-process | 2 | Windowsプロセス照会 |
| startup-splash | 2 | Windows起動スプラッシュ |
| store | 1 | 辞書・用語ストア |
| vdoc | 18 | ZIPコンテナ、DTO変換、読込・保存、履歴、復旧 |
| **合計** | **136** | **12クレート** |

Rustソースの全ファイルを取得し、panic/unwrap/expect、read_to_string/read_to_end/fs::read、スレッド生成・JoinHandle、clone/to_vec/collect/Vec確保、数値castのパターンを全域走査した。全域パターンスキャンは危険箇所の候補抽出であり、ヒット数だけで不具合とは判定していない。テストコード内のヒットも含む。

深掘りでは特に次のモジュールを複数の観点から読み合わせた。

- vdoc: read.rs、convert.rs、write.rs、model.rs、limits.rs
- domain/editing: transcript/document.rs、transcript/segment.rs、text.rs、editing/session.rs、editing/change.rs
- audio: journal.rs、recorder.rs、capture.rs、output.rs、resample.rs
- ASR/events: engine.rs、live.rs、voiceprint.rs、events/pump.rs、events/generation.rs
- app-core/batch: actor/project_io.rs、actor/shutdown.rs、actor/recognition.rs、batch/publish.rs、batch/db.rs

Rust以外のフロントエンド全域、tools配下、外部ASRネイティブライブラリ本体、OSドライバー内部は本レビューのソース範囲外である。

## 3. 5段階レビューの進め方

### Stage 1: 契約・不変条件・境界
- public APIの入力前提、型で保証される条件、呼び出し側だけが保証している条件を照合。
- DTOからdomainへの変換、Chunk/Segment/話者/文字時刻の相互参照を確認。
- RustからC ABIへのポインタ・長さ・コールバック所有期間を確認。
- 永続化境界、ファイル公開、世代番号、ロック所有者の不変条件を確認。

### Stage 2: 異常系・不正入力・回復経路
- 不正JSON、巨大値、範囲外値、壊れたZIP、途中で切れたジャーナルを検証する処理を追跡。
- Resultで返すべきエラーがpanic、空値、既定値に化けないか確認。
- 書込み・同期・名前変更の途中で失敗した場合に原本と未保存データが残るか確認。

### Stage 3: 並行処理・順序・終了
- worker生成、キャンセル、世代切替、古い結果の破棄、キュー上限を確認。
- JoinHandleの保持とdetach、終了期限、プロジェクトロックの解放条件を確認。
- 複数workerの同時実行がメモリ予算・デバイス予算を超えないか確認。

### Stage 4: CPU・割当・ピークメモリ
- 全体走査、二重変換、重複文字列、DTO/JSON/domain同時生存、Vec容量保持を確認。
- O(N)、O(N×M)、繰り返し確保やコピーのホットパスを抽出。
- 既存の計測済み最適化と衝突しないよう、索引追加等は計測ゲート付きの改善案とした。

### Stage 5: テスト・CI・実機受入れ
- 既存の回帰テストとベンチマーク計画を照合。
- 前回CIの実行結果とログを確認。
- 静的レビューで確認できること、追加の自動テストが要ること、Windows実機・音声デバイスでしか確認できないことを分離。

## 4. 優先度別の指摘

優先度の意味:
- **P1:** データ破損・既存ファイル上書き・不正入力によるpanic・資源枯渇につながるため、次のリリース候補より前に修正・検証する。
- **P2:** 大規模データや特定の障害条件で、ピークメモリ・応答性・復旧品質を悪化させ得る。計測と回帰テストを付けて対応する。
- **P3:** 長時間稼働時の保持量、診断性、保守性の改善候補。発生条件と影響を測ってから変更する。

### P1-01: 話者Span検証の加算オーバーフローで不正.vdocがpanicし得る

**場所:** crates/vdoc/src/convert.rs、segment_of()。SpanDtoはfrom/lenともusize。

現在は範囲検証とslice境界生成で span.from + span.len を複数回、checked_addなしで計算している。先行spanでnextが1になった後、次のspanをfrom=1、len=usize::MAXとすると、64bit環境では加算がオーバーフローする。debugでは加算時panic、releaseではwrap後にslice境界が逆転し、スライス生成でpanicする経路が成立する。外部ファイルの読込エラーとして返すべきであり、プロセスや読込workerをpanicさせてはならない。

**対策:**
1. span.from.checked_add(span.len)を1回だけ計算し、NoneならReference/Schemaエラーを返す。
2. そのendがchars.len()以下であることを確認した後だけsliceに使用する。
3. next=endとして、検証と実使用の境界値を同一にする。
4. 32bit/64bit双方でusize::MAX、境界値、連続Span、空Spanを試験する。

**受入れ:** 不正spanを含む.vdocがpanicせずエラーで拒否される。validなspanの変換結果は既存fixtureと一致する。

### P1-02: バッチ出力のrenameフォールバックにno-clobber競合がある

**場所:** crates/batch/src/publish.rs、link_new()。

ハードリンクに失敗した場合、to.exists()で公開先の不存在を確認し、その後std::fs::rename(from, to)している。確認とrenameの間に別プロセスが同じ名前を作る競合が残る。Unix系のrenameは既存の宛先ファイルを置き換えるため、この窓でユーザーの既存ファイルを上書きし得る。コメントの「上書きしない」というAPI契約を保証できていない。

**対策:**
1. プラットフォームごとにatomic no-replace renameを利用する（例: renameat2(RENAME_NOREPLACE)相当、Windows側の同等機構）。
2. 対応できないファイルシステムでは、create_newを使った排他的な宛先確保と、同一ボリューム上の安全なコピー・flush・完了処理へフォールバックする。単なるexists→renameに戻さない。
3. 公開先競合を人工的に差し込むマルチプロセス試験を追加する。
4. 公開ファイル、staging、DB stateのクラッシュポイントを確認する。

**受入れ:** 競合する既存ファイルは一切変更されず、Jobは別番号へ再試行する。途中終了後も回復で重複公開・誤完了しない。

### P1-03: 非同期プロジェクトOpenが実行数・古い結果の保持量を制限していない

**場所:** crates/app-core/src/actor/project_io.rs、begin_open_project()/finish_open_project()。

Open要求ごとにproject-openスレッドを生成し、JoinHandleを保持せずにdetachしている。open_generationは完了後の結果を採用するかどうかを判定するだけで、古い要求のZIP検査・JSON parse・音声Track構築を止めない。要求を短時間に繰り返すと、大きなプロジェクトの解析が同時並行し、完了した古いOpenDone（Document/AudioTrackを含む）がactor mailboxに滞留し得る。世代判定だけではCPU・スレッド数・ピークメモリの上限にならない。

**対策:**
1. Open workerを単一化するか、明示的な並列数上限（通常1、必要なら最大2）を設ける。
2. 最新要求のgeneration/cancel tokenをworkerへ渡し、ZIP entry読込・audio cache・DTO parseの節目でキャンセルを確認する。
3. 古い結果を送信する前に破棄する。Mailbox側にもOpenDoneの最大滞留数を設ける。
4. UI応答性を保ちつつ、要求連打・巨大ファイル連続Open・読込途中の別Openを試験する。

**受入れ:** Open要求を連続100回送っても、worker同時数・保留済みDocument数・ピークRSSが設定上限を超えず、最後の要求だけが反映される。

### P1-04: EngineTurnの待機期限超過が直列化を解除し、モデル同時保持数の上限を保証しない

**場所:** crates/asr-adapter/src/live.rs、TURN_LIMIT / Turn::wait() / LiveEngine::spawn()。

同一EngineTurnでモデルの重複ロードを避ける設計だが、前のエンジン解放を30秒待ってtimeoutすると、警告を出してそのまま新しいエンジンを作る。前のエンジンが本当に破棄済みとは限らない。さらに後続のTurnはtimeoutしたTurnの完了通知を待つため、前の先行workerが長時間残り続けた場合、複数モデルの重複保持が連鎖し得る。コメントにある「モデル同時ロードによる約300MB増加」を上限で抑えられていない。

**対策:**
1. モデル同時保持数をハード上限にする。timeout時は新しいロードを拒否/遅延するか、メモリ上限を持つ専用ASRプロセスへ分離する。
2. timeout後の状態を診断値として公開し、後続ロードの許可条件を明確化する。
3. 旧workerの解放完了を確認せずに順番だけを進めない。
4. モデル破棄が意図的に遅れる試験用EngineFactoryで、複数回再起動し最大同時モデル数とRSSを測る。

**受入れ:** 設定された最大同時エンジン数を超えない。期限超過時のUI/認識開始失敗が利用者に識別可能で、旧エンジンの生存がログ・メトリクスに残る。

### P1-05: 現在確認できるRust CIがClippyで失敗している

**場所:** 前回main向けCI #1545（run id 52273245559）。

Frontend jobは成功したが、Linux/Windows Rust jobはClippy段階で失敗。ログ上の指摘は次の2点。
- crates/audio/src/player.rsのmailbox_tests内、未使用のcrate::AudioError import。
- crates/app-core/src/text_match.rsの日本語テスト関数名がnon_snake_case違反。

これは機能バグとは別だが、workspace全体の品質ゲートを通っていない状態である。今回のレビューではプロダクトコードは変更していないため未解決として残す。

**対策:** import削除、テスト関数名のsnake_case化、fmt/clippy/testをLinux/Windowsで再実行。新しいhead SHAに対する実行結果を受入れ台帳へ記録する。

**受入れ:** Linux/WindowsのRust workflowが全job成功。Frontend/docs workflowも同じheadで成功すること。

## 5. P2: 正確性・エラー処理・境界の改善

### P2-01: Engine::push_interleaved()が端数フレームを黙って捨てる

**場所:** crates/asr-adapter/src/engine.rs、push_interleaved()。

LiveEngine側はsamples.len() % channelsを検査するが、Engineのpublic APIは長さをchannelsで割った商だけをnative APIへ渡し、余りを無視する。直接Engineを使う呼び出し側は入力を完全に渡したと誤認し得る。

**対策:** channels==0またはsamples.len()%channels!=0をInvalidOptionsで拒否する。1チャンネルも同じ検査ルールに揃え、フレーム途中の入力をテストする。

### P2-02: .vdoc読込でDTOとdomain表現・索引が同時生存する

**場所:** crates/vdoc/src/read.rs、read_document_files()/open_with_limits(); crates/vdoc/src/convert.rs、from_files()。

JSONバイトはentryごとに検証・parseされるが、5つのDocumentFiles DTO（chunks/transcript/alignment/speakers/lineage）は全て保持される。その後from_filesがDTOを参照してdomain Segment/TranscriptChar/String、Chunk、Lineage、HashMap/HashSet索引を新規構築するため、変換中にDTO側とdomain側が同時生存する。既定の非音声展開合計上限は2GiB、単一entryは512MiB、配列item上限は500万であり、上限近くのファイルではピークメモリが入力サイズを大きく上回り得る。

**対策:** DTO所有権を消費する変換APIにして、変換済み配列を早期解放する。さらにJSON entryごとの段階変換・参照検証が可能か設計する。未知フィールド保持とcross-file参照検証を壊さないよう、変更前後のシリアライズ往復比較を行う。

**計測ゲート:** 10万/50万/100万 Segment、最大文字長、履歴entry多めのfixtureでpeak RSS、割当bytes、Open時間を測定。最大2GiB相当の入力は専用の負荷環境で確認する。

### P2-03: .vdoc保存時にDTO・JSON Value・byte bodyを複数世代保持する

**場所:** crates/vdoc/src/write.rs、write_container()。

to_files()で5つのDTO群をまとめて作り、各entryに対してwith_extra()がserde_json::Valueを生成し、to_json()がVec<u8>を生成する。さらに履歴の重複排除用bodies HashMapが各JSON byte bodyを保持する。ZIPへ逐次書いていても、DTO本体と複数のJSON byte列が保存完了まで重なる。大規模なtranscript/lineageを保存する際、ピークメモリとコピー量が大きい。

**対策:** DTO生成もentry単位に行い、byte bodyを全件HashMapへ保持しない構成にする。Revisionのhash dedupeは既存ファイルのblob再利用または一時spoolで行い、必要なentryだけメモリ保持する。with_extra()のserialize→Value→serialize経路を、flatten用のカスタムSerializer/Map拡張などで削減できるか検討する。

**計測ゲート:** 10万/50万/100万 Segmentで保存時間・peak RSS・総割当を記録。保存後のRevision blob SHAと再open後の全データ一致を必須にする。

### P2-04: Segment生成時に本文を2回連結し、文字列を重複保持する

**場所:** crates/domain/src/transcript/segment.rs、Segment::new(); crates/domain/src/text.rs、is_stable_sequence()。

Segmentは書記素ごとのTranscriptChar.textを保持しつつ、連結済みtextも保持する。new()はis_stable_sequence()で一時Stringを全連結した後、texts.concat()で同じ全文字列をもう一度作る。1回の生成につき全文字列の中間コピーが余計に発生する。最終保持もcharごとのString群＋Segment.textの二重表現になる。

**対策:** まず安定性検証と最終text生成を1回の連結で共有し、余分な一時Stringをなくす。長期案として、本文を共有String 1本＋書記素byte range＋文字ごとの話者/時刻metadataにする構造を比較する。ただし公開API・編集ロジックへの影響が大きいため、別ベンチマークと段階移行にする。

### P2-05: 文字編集ごとに文書差分とDocument索引を再計算する

**場所:** crates/editing/src/session.rs、apply(); crates/editing/src/change.rs、DocumentChange::compute(); crates/domain/src/transcript/document.rs、with_segments()/new()。

EditSession::apply()は現在のworkingと編集後Documentの差分を計算する。未確定編集が既にある場合にはbase→新Documentの差分も再計算する。DocumentChange::compute()は共通prefix/suffixの比較後に変更範囲をHashSetで照合するが、prefix/suffix探索は文書全体の長さに依存する。加えてwith_segments()はchunks/lineageが不変でもSelf::new()へ進み、Chunk/Segment/lineageの索引を構築し直す。大きな文書で連続入力の処理コストと一時HashMap/HashSetが増える。

既存のREV-005/006で大きく短縮済みであり、さらに全面的な索引追加を急ぐ必要はない。既存docs/performance.mdでは10万発話の編集が中央値約100ms規模となっているため、次の改善は実測後に限定する。

**対策:** 編集対象範囲が分かるtext_edit側から差分範囲を伝え、毎回の全体prefix/suffix比較を避けられるAPIを検討する。with_segments()ではChunk/lineageの不変検証を維持しながら、再利用可能な索引の部分更新を比較する。既存のランダム化差分比較テストを必ず継続する。

### P2-06: chunk_summaries_in()が重なるChunk数ぶん文字列を再走査する

**場所:** crates/domain/src/transcript/document.rs、chunk_summaries_in()。

Segmentと交差するChunkごとにsegment.chars()全体を走査し、speaker IDの重複確認をVec::containsで行う。長いSegmentが複数Chunkをまたぐと、文字数×重複Chunk数の繰り返し処理になる。話者数が多いとspeaker重複判定も線形探索になる。

**対策:** Segmentごとに一度だけspeaker集合・未割当有無を集計し、その結果を交差Chunkへ反映する。文書順での代表話者の意味を保持する。Chunk範囲の境界・重複・話者順に関する差分比較テストを追加する。

### P2-07: 録音ジャーナルのpending Vecが復旧後も大きなcapacityを保持する

**場所:** crates/audio/src/journal.rs、JournalWriter::persist()。

persist()は成功済みPCMをdrain()で削除するが、Vecの確保capacityは保持される。I/O障害中にRecorderが最大未保存bytes（既定512MiB）近くまでため、その後ストレージが復旧してpendingが空になっても、大きな確保領域が録音終了まで残り得る。pending_bytes()もcapacityを報告しているため、実際の常駐メモリと一致する観測点になっている。

**対策:** persist成功後にpendingが空、または通常運用の保持目標を大きく超える場合だけ、標準ブロック相当のcapacityへ縮小する。毎回shrink_to_fitして小刻みな再確保を発生させないよう、縮小閾値・ヒステリシスを設ける。

**受入れ:** 512MiB相当の書込失敗を注入し、その後復旧させたとき、pending bytesとRSSが通常録音水準へ戻る。未保存末尾の完全性とretry冪等性は不変。

### P2-08: 録音欠落sidecarのread_gaps()がファイル全体を無制限に読む

**場所:** crates/audio/src/recorder.rs、read_gaps()/Worker.gaps。

.gapsをstd::fs::read_to_stringで全て読み込み、その後全行をVec<(u64,u64)>に変換する。サイズ・行数の上限がない。Worker側も非連続のoverrunごとにgaps Vecへ追記するため、長時間のデバイス不安定や異常に大きなsidecarでメモリ量が増える。連続範囲は一部で統合しているが、ディスクsidecar自体は各欠落ごとに追記される。

**対策:** sidecar最大bytes/entry数を定義し、上限超過を明示的な復旧エラーまたは要確認状態として扱う。行単位のbuffered streaming parseへ変更し、合併可能な隣接gapを追記前に統合する。音声タイムラインとgap注釈の信頼性を保つ。

### P2-09: 声紋JSONの型不正・欠落値を正常値へ置き換える

**場所:** crates/asr-adapter/src/voiceprint.rs、string()/profile()。

id/nameの型が違うと空文字、samplesが不正だと0、secondsが不正だと0.0に置き換える。statusが"inactive"以外ならactive=trueなので、status欠落や未知値もactiveとして扱われる。native APIの壊れた応答やschema driftを正常なprofileとして表示し、誤った状態で声紋操作を続ける可能性がある。

**対策:** profile()をResult化し、必須id/name、samples範囲、secondsの有限・非負、statusの既知enumを検証する。未知状態をactive扱いしない。ライブラリ側version差がある場合はschema adapterで明示的に吸収する。

### P2-10: Batch DBのu64/i64変換が範囲外・負値を黙って丸める

**場所:** crates/batch/src/db.rs、to_i64()/to_u64()。

u64→i64はas castで、i64::MAXより大きい値をwrapさせる。i64→u64は負値を0に変換する。DB値に不整合があっても、入力サイズや進捗が0などのもっともらしい値に化けて診断できなくなる。コメントでは入力がi64に収まる前提だが、関数境界では保証していない。

**対策:** u64::try_from/i64::try_fromで変換し、範囲外をBatchErrorまたはrusqlite conversion failureとして返す。DB schemaのCHECK制約も検討する。負値・最大値・最大値+1のfixtureを用意する。

### P2-11: 出力デバイスのopen/Dropがdriver待ちで無期限に止まり得る

**場所:** crates/audio/src/output.rs、DeviceOutput::open_default()/Drop。

open_default()はworkerのready_rx.recv()を期限なしで待つ。worker内のCPAL device/config/stream openがdriver側で戻らなければUI側openも止まる。Dropもworker.join()を期限なしで待つ。Capture側には稼働worker数の上限・orphan管理・期限付きjoinがあるが、Output側には同等の封じ込めがない。

**対策:** ready待ちに期限を設け、timeout時のworker所有・停止通知・orphan追跡を安全に設計する。Dropで無期限joinしない。終了後に遅れて返るdriver resultがstream/deviceを正しく破棄することを確認する。仮想SinkだけでなくWindows実デバイスで抜線・sleep/resume・driver停止を試す。

### P2-12: EventPumpのbyte budgetはRSSのハード上限ではない

**場所:** crates/events/src/pump.rs、EventPumpLimits/is_full()/queued_at。

現在の上限はpayloadサイズの概算であり、queued_at HashMap、channel節点、allocator管理領域等は数えない。またpending==0なら単一イベントがmax_pending_bytesを超えていても受理する仕様である。これはFinalを捨てないための意図的な設計だが、「32MiBが厳密なピークメモリ上限」と解釈してはならない。ASR側item_payload_bytesもString長やchar_times長の見積りで、capacity等は含まない。

**対策:** 現在の概算値であることを診断表示とdocsで明示する。極端に大きい単一イベントにはmax_single_event_bytesまたはイベント種別別上限を設け、Finalを破棄する代わりに入力側を停止/エラーにする方針を決める。payload推定値と実RSSを長時間試験で比較する。

## 6. P3: 長時間稼働・診断性・保守性

### P3-01: JobGenerationTrackerが完了Jobのgeneration map entryを保持し続ける

**場所:** crates/events/src/generation.rs、State.latest/invalidate()。

invalidate()はactiveからJobを外すだけでlatest HashMapは残す。JobIdが長時間プロセス内で多数生成され続けると、完了Jobごとに小さなentryが残る。一方、即時削除すると古いイベントが遅れて届いた場合に同じJobIdの再利用で世代が復活する危険があるため、単純削除は禁止。

**対策:** JobIdが再利用されない契約を明確にするか、イベントproducer/pumpのdrain完了を受けてretireするAPIを追加する。100k unique jobsの生成・終了・遅延イベント試験後に保持量を測る。

### P3-02: with_extra()がserialize失敗を空JSONへ置き換える

**場所:** crates/vdoc/src/write.rs、with_extra()。

serde_json::to_value(value).unwrap_or_default()はSerialize失敗時にNull相当の既定Valueを返し、失敗を呼び出し側に伝えない。現在のDTO構成で通常失敗する可能性は低いが、将来の型追加でデータentryが静かに変わる危険がある。

**対策:** with_extra()をVdocResult<Value>に変更し、serialize errorをSchema/Io errorとして上位へ返す。Serialize失敗fixtureを差し込めるgeneric helper testを追加する。

### P3-03: Undoのestimated_heap_bytesは共有Arcを履歴ごとに数える近似値

**場所:** crates/editing/src/change.rs、estimated_heap_bytes()。

Arc共有Segmentの中身を履歴差分ごとに見積もるため、実際のheapより大きく数える場合がある。一方でallocator/HashMap等は含まない。厳密RSSではなく安全側の履歴予算推定として使うべきであり、予算超過でUndo履歴を早く捨てる可能性と過少評価の両方を実測で確認する。

**対策:** 名前・コメント・UI診断をestimatedで統一する。履歴の共有Arcを識別した概算と、実測heapの差をUndo大量操作ベンチで記録する。予算計算方式を変える場合はUndo履歴の保持/削除意味を回帰する。

## 7. 維持すべき設計・変更時に壊してはいけない点

今回のレビューで次の実装はリスク対策として意味があり、単純化・速度改善を理由に削除してはならない。

1. **録音の永続化優先:** Audio Journalは未保存PCMを保持し、emergency partへの退避と冪等mergeを提供する。失敗時にPCMを捨ててメモリを下げる変更は禁止。
2. **終了時のproject lock保持:** recording/save/journal writerが残るとき、別プロセスが同じProjectを開いて競合しないようロックを保持する。cleanup_active_markers()とpersist_recording_tail_before_shutdown()の再試行は、終了期限内に完了しない場合の復旧マーカー維持と一体で扱う。
3. **EventPumpのFinal保持:** backlog時にFinalを捨てず、背圧でproducerを止める現在の基本契約を維持。上限を強化する場合も欠落データを黙って成功扱いしない。
4. **Capture workerの上限とorphan追跡:** 起動・稼働・片付け中のworkerを含めて最大数を制御するモデルはOutput側の設計にも参考にする。
5. **ASR Partial coalescingと世代gate:** Partialの最新値集約、stream世代、Relabel差分フィルタは長時間のイベント増加を抑える既存策。順序保証を保ったうえでのみ変更する。
6. **Document差分Undo/Redo:** 共有Arcを利用し、変更範囲だけをUndoする設計を維持。10万発話での既存ベンチ改善を損なわないよう差分の意味的同値性を乱数テストで検証する。
7. **VDocの安全検査:** ZIP Slip、重複entry、暗号化entry、圧縮率、entry/aggregate size、JSON深度、checksum検査は残す。ピークメモリ削減のために安全検査を弱めない。
8. **出力Sinkのreopen fail-closed:** 未対応Sinkの再openを成功扱いしない既存修正を維持する。

## 8. 実装順序の提案

### Step A: P1安全修正
1. SpanDtoのchecked_addと不正.vdoc回帰試験。
2. バッチ公開のatomic no-replace実装と競合試験。
3. Open worker数上限、キャンセル、stale result早期破棄。
4. EngineTurnの最大同時モデル数保証。timeout fail-openの撤廃または明示的な制限付き代替。
5. Clippyの2件修正後、fmt/clippy/testをLinux/Windowsで実行。

### Step B: P2 correctness/resource containment
1. Engine::push_interleaved()の入力長検証。
2. .gaps sidecarのbyte/entry上限。
3. 声紋profileのResult型schema検証。
4. Batch DB数値変換のchecked化。
5. DeviceOutputのopen/Drop timeoutとorphan管理。
6. EventPumpの単一巨大イベントと実メモリ境界を明文化・試験。

### Step C: P2 performance/memory
1. JournalWriter pending capacityの回復時縮小。
2. Segment生成の二重連結を1回にする。
3. vdoc読み込みをDTO消費型・entry単位変換に変更。
4. vdoc保存のDTO/JSON bodies同時保持を削減。
5. EditSession差分計算とDocument index再構築のベンチマーク後の部分更新。
6. chunk_summaries_in()のSegmentごとの話者集計を1回にする。

### Step D: P3 long-run maintenance
1. JobGenerationTrackerのretire lifecycle。
2. with_extra()のserialize失敗をResultで伝える。
3. Undo memory estimateとRSS実測の乖離を記録する。

## 9. 検証計画と受入れ基準

| 領域 | 追加する試験・計測 | 合格条件 |
|---|---|---|
| VDoc不正入力 | Span.from/lenのusize境界値、破損ZIP、JSON fuzz | panicなし。無効データは明確なErr |
| バッチ公開 | 複数プロセス同名出力競合、link不可FS、クラッシュ注入 | 既存ファイルを上書きしない。回復後も二重公開しない |
| Project Open | 巨大ファイルを連続Open、古いgenerationの遅延完了 | worker数/保留結果数が上限内。最後の要求のみ採用 |
| ASRモデル | 旧Engine destroy遅延、複数回再起動 | 同時モデル数がハード上限内。timeout状態を可観測 |
| Live API | channels=0/1/2/8、端数サンプル | 端数を拒否し、黙って切り捨てない |
| VDoc Open/Save | 10万/50万/100万 Segment、長いtext、履歴多め | peak RSS/割当bytes/Open/Save時間を基準版より悪化させない。round-trip完全一致 |
| 編集 | 1万/5万/10万 Segment、連続編集、Undo/Redo | 既存edit_benchのSLOを維持し、変更前後のProjection/Documentが一致 |
| 録音Journal | 512MiB近い未保存PCMを作り、後から同期回復 | durable data一致。空pendingのcapacityが通常水準へ戻る |
| Gap sidecar | 巨大行数、破損行、範囲overflow | 上限超過を制御されたエラーとして返す。誤ったgapを採用しない |
| Output Device | 抜線、既定device切替、sleep/resume、driver応答停止 | open/Dropが無期限にUIを止めない。復旧・再open状態が正しい |
| 長時間運転 | 60分/複数時間録音・ASR・保存 | RSS/private bytes、thread count、queue peak、未保存PCM、Final完全一致を記録 |

推奨コマンド（今回実行したという意味ではない）:

- cargo fmt --all --check
- cargo clippy --workspace --all-targets --all-features --locked
- cargo test --workspace --all-features
- cargo run --release -p audio --example journal_bench
- cargo run --release -p app-core --example edit_bench -- 10000 50000 100000
- tools/e2e/perf.mjs と既存のasr-benchを使った対象Windows機のRSS/VmHWM/Final一致計測

性能を比較するときは、release build、同一fixture、warm-up、複数回測定、中央値とp95/p99、peak RSS/private bytes、割当bytesを併記する。OS・FS・CPU・RAM・ASRモデル版も記録する。

## 10. CI・既存測定・今回の実施限界

### CI

前回確認できたmain向けworkflow #1545（run id 52273245559）はFrontend job成功、Linux/Windows Rust job失敗。Rust jobはClippyで未使用importとnon_snake_caseの2件を報告している。今回のレビューコミットは文書のみであり、このRust CI結果を成功へ変えるコード修正は含まない。新しいコミットに対してCIを実行し、実際のjob結果で再判定すること。

### 既存性能測定

docs/performance.mdには、2026-12-17〜26の編集、投影、ASR、長時間負荷、起動等の測定結果がある。たとえば10万発話編集の中央値や10分音声のpeak memoryなどは既存記録として参照した。これらは今回新たに測った値ではなく、本レビュー指摘の修正効果を示すものでもない。今回のP2性能課題は、ベンチマークで改善量を確認するまでは「構造上の改善候補」として扱う。

### 実施していないこと

- 今回のターンでcargo fmt/clippy/testを新規実行していない。
- 今回新規のrelease benchmark、heap profiler、RSS/VmHWM計測を実行していない。
- Windows実機、USB/Bluetooth音声デバイス、各種ファイルシステムの競合試験を行っていない。
- 外部ASRネイティブライブラリの内部実装はレビュー対象外。

よって、本書はソースレビュー結果と検証計画であり、実機受入れPASSや性能改善完了を宣言するものではない。

## 11. まとめ

最初にP1-01〜P1-05を解消し、P1-02（ファイル上書き）・P1-03（大量Open）・P1-04（モデル重複ロード）を再現性のある回帰試験にする。その後、P2はデータ完全性の契約を固定してからメモリ・CPU測定とともに進める。特にVDocの読込/保存とSegment表現は効果が大きい可能性がある一方、互換性と履歴データに影響するため、単純な一括変更ではなく計測・round-trip比較を伴う段階的リファクタが必要である。

## 12. 対応（2026-12-28、Claude）

各指摘をコードで確かめ、正しいものを直した。Windows 実機では未確認。

| 指摘 | 判定 | 対応 |
|---|---|---|
| P1-01 話者の範囲の桁あふれ | 正しい | 終わりの位置を `checked_add` で 1 か所で求める。境界値の試験を追加 |
| P1-02 一括処理の上書きの隙間 | 正しい | 既にあれば失敗する名前の変更（Linux `renameat2`・Windows `MoveFileEx`）、それも使えない場所では `create_new` で写す。8 スレッドの競合の試験を追加 |
| P1-03 「開く」の連打 | 正しい | 古い読み込みは途中でやめ、結果はすぐ手放す。スレッドは 4 本まで、待つのは最後の要求だけ。上限を 1 本にしないのは、応答しない共有フォルダーで止まった読み込みがあっても、ほかのファイルを開けるようにするため |
| P1-04 モデルの同時読み込み | 正しい | 同時に持つエンジンを 2 つまでにし、超えるときは読み込まずに知らせる。1 つだけ終わらない場合は、これまでどおり待った後に読み込む（認識できないよりよい） |
| P1-05 Clippy の失敗 2 件 | 正しい | 未使用の use と関数名を直した |
| P2-01 端数のフレーム | 正しい（今の呼び出し元では起きない） | 長さが割り切れなければ断る |
| P2-02 読み込みのメモリ | 正しい | 変換した発話から JSON の形を手放す |
| P2-03 保存のメモリ | 正しい。影響は指摘より大きい | ファイルごとに作って書き、すぐ手放す。保存後の検証も発話ごとに比べる。項目の並びは前の版と同じバイト列を保つ |
| P2-04 本文の連結が 2 回 | 正しい | 1 回にした。文字ごとの `String` をやめる案は、編集全体の作り直しになるため見送り |
| P2-05 編集ごとの差分と索引 | コストは事実だが見送り | 10 万発話の編集は中央値 0.15 秒。数時間の録音（数千発話）では十数ミリ秒の規模で、作り直しの危険に見合わない |
| P2-06 Chunk ごとの話者の数え直し | 正しい | 発話ごとに 1 回だけ数える |
| P2-07 録音の未保存領域 | 正しい | 書けたら普段の大きさまで縮める |
| P2-08 欠落の記録の読み込み | 正しい | 1 行ずつ読み、行の長さと数に上限を付けた |
| P2-09 声紋の JSON | 正しい | 足りない・型の違う・知らない状態はエラーにする |
| P2-10 一括処理の DB の数値 | 正しい | 書けない大きさは断る。壊れた値の Job だけをエラーにし、一覧と残りの Job は続ける |
| P2-11 再生デバイスの待ち | 正しい | 開くのを 10 秒、片付けを 3 秒で打ち切り、録音と同じ仕組みで本数を数える |
| P2-12 配送待ちの上限は概算 | 対応済み | 概算であること、1 件だけなら上限より大きくても受け付けることは `events::pump` に明記済み。Final を捨てない決めごとを優先し、1 件の上限は設けない |
| P3-01 `JobGenerationTracker` の記録 | 影響なし | 製品のコードからは使っていない（`events` の中だけ） |
| P3-02 JSON にできない値 | 正しい | エラーにする |
| P3-03 Undo のメモリの見積もり | 対応不要 | 概算で、安全側（多め）に数えることはコードに明記済み |

保存・読み込みの計測（`cargo run --release -p vdoc --example container_bench`、開発用コンテナ、1 発話 30 文字、3 回の中央値と最大）:

| | 対応前 | 対応後 |
|---|---:|---:|
| 10 万発話の保存（時間） | 9.8 秒 | 7.0 秒 |
| 10 万発話の保存（最大メモリの増分） | 2,461 MB | 370 MB |
| 10 万発話を開く（最大メモリの増分） | 498 MB | 371 MB |
| 1 万発話の保存（最大メモリの増分） | 247 MB | 39 MB |

## 13. 2 回目のレビュー（57ce288 に対する指摘）への対応（2026-12-28、Claude）

| 指摘 | 判定 | 対応 |
|---|---|---|
| P1-01 公開後のフォルダの同期 | 正しい。ただし失われた場合も、次の起動の照合で「成果物が見つからない」エラーになり、完了のままにはならない | 公開、フォルダの同期、一時成果物の削除、完了の記録の順にした。同期の要求を受け付けない保存先（共有フォルダーなど）では続ける。入出力の失敗なら完了にせず、成果物の場所を付けてエラーにする。同期の前後で止める試験と、同期が失敗する試験を追加 |
| P1-02 「開く」の取りやめ | 半分正しい | JSON の解析の前後と、発話・文字時刻・チャンク・系譜の変換に確認を入れた。`AudioCache::ensure()` の写しと検証には前回から確認があり、順番待ちの後の確認だけを足した。すべての確認点でやめられることを試験で確かめる。1 ファイルの JSON の解析そのものは途中で止めない。10 万発話を開く途中（全体 3.2 秒）でやめる計測では、最大 0.4 秒で終わる。4 本が同時に最後まで読んだ場合の最大メモリの増分は約 1.3 GB（途中でやめるので、普段は起きない） |
| P2-01 DB の値の検証 | 2 つは正しい、1 つは見送り | 範囲外の `attempts` と、知らない `stage`・`state` は、その Job だけをエラーにして理由を付ける。`done > total` は誤りとしない。`total` は見積もりで、進捗は表示にしか使わず、表示側で抑えている。エラーにすると、正しい Job まで止める |
| P2-02 写しかけの残骸 | 正しい | 回復のとき、公開先の中身が一時成果物の先頭部分と完全に同じなら消して、同じ名前で公開し直す。空のファイルと、違うところのあるファイル（電源断で末尾が化けた場合を含む）は、利用者のものと見分けられないので残す |
| P2-03 スレッドを作れないとき | 正しい | アクターでは読まず、理由を付けて断る。枠と進み具合の表示は、読めなかったときと同じ経路で片付く |

電源断そのものは試験していない（順序と、各地点での強制終了だけを確かめた）。Windows の実機では未確認。

## 14. 3 回目のレビュー（d7f0221 に対する指摘）への対応（2026-12-28、Claude）

3 件とも正しい。13 章の P1-01 と P2-02 の扱いは、この章で置き換える。

| 指摘 | 対応 |
|---|---|
| P1-01 同期の失敗で一時成果物を消す | 同期できたとき（と、同期の要求を受け付けない保存先）だけ消す。確かめられないときは一時成果物を残す |
| P1-02 回復で利用者のファイルを消し得る | 公開先にあるファイルは、中身にかかわらず消さない。別の番号で公開し、途中まで写したものとみられるときは場所を知らせる。写す途中の失敗の後片付けも、自分が作ったファイルのままかを確かめてから消す |
| P2-01 回復の情報が消える | 状態 `unconfirmed` を加え、公開先・大きさ・SHA-256・一時成果物の場所を残す。次の起動と「再試行」で、認識し直さずに公開の続きを行う。画面と DB での表し方は 15 章で変えた |

同じ原因で、次の 2 つも結果を失っていたので合わせて直した。

- 公開の記録の後にほかの理由（容量不足など）で公開できないと、検証済みの一時成果物の記録を消していた。
- 起動時に出力先のフォルダ（外付け・共有）につながっていないと、成果物が無いとみなして認識し直していた。

電源断そのものと Windows の実機は未確認。

## 15. 4 回目のレビュー（2f2555d に対する指摘）への対応（2026-12-28、Claude）

| 指摘 | 判定 | 対応 |
|---|---|---|
| P1 一時成果物の削除の競合 | 正しい（名前に Job ごとの乱数が入るので、実際に重なる見込みはごく低い） | 公開先と同じファイル（OS のファイル番号で比べる）か、中身が記録の SHA-256 と同じときだけ消す。写す途中の失敗の後片付けも、作成日時ではなくファイル番号で確かめる（`same-file`、Windows も同じ） |
| P2 確かめられない Job を外すと回復できない | 正しい | 確認なしでは外せない。画面で「結果を捨てる」と確かめたときだけ外し、一時成果物も消す |
| P2 使えない「入力を変更」が出る | 正しい | 契約に `unconfirmed` を加え、画面は「要確認」と見せる。待機・中断の行に出ていた、必ず断られる「削除」も「取消」にそろえた |
| P2 前の版に戻したとき | 正しい | DB には、説明を付けた `publishing` として記録する。前の版は公開の途中とみなし、起動時に続きを行う。DB の版を上げて前の版で開けなくするより害が小さい |

残る限界: 確かめてから消すまでの一瞬の置き換えは、OS にその操作が無いので防げない。前の版は、起動時に出力先につながっていないと認識からやり直す。「再試行」を押して順番を待つ間に前の版へ戻した場合も同じ。
