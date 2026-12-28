# 全プロジェクト 5段階Deepコードレビュー

- 実施日: 2026-12-28
- 対象ブランチ: `claude/project-thread-939xlg`
- 対象HEAD: `723fc479c901f7631e0a23c53462fdf7b6b687f2`
- 比較基準: `main`（HEAD時点で71コミット先行）
- 変更種別: レビュー報告のみ。プロダクトコードは変更していない。
- マージ: 未実施

## 1. 結論

**総合判定: P1未解決のためマージ保留。**

今回のClaude側リファクタでは、バッチ公開の `Unconfirmed` 状態、UI上の独立表示、破棄確認、公開先の既存ファイルを削除しない回復方針が改善された。一方、回復時と破棄時の一時成果物削除は、現在のパスがアプリ自身の作成したファイルであることを十分に証明していない。

特に `recover.rs::remove_staging()` はDB記録パスを無条件に削除する。さらに `publish.rs::discard_staging()` はSHA-256一致のみで削除する。パスの差し替え・別プロセスとの競合が起きた場合、利用者が置いたファイルを消す可能性が残る。これはデータ保護上のP1であり、解消までマージしないこと。

今回のレビューは、リポジトリ全体のファイル構成・過去の全Rustソース監査記録・最新HEADの主要実装差分を5段階の観点で統合したレビューである。最新HEADの全661コードファイルを1行ずつ再読したという意味ではない。Rust 12クレート136ソースの先行全域監査（2026-12-28、基準HEAD `2907a06`）を引き継ぎ、今回の最新差分と関連する呼び出し経路を重点的に再確認した。フロントエンド全域・ネイティブ依存ライブラリ内部・実機固有挙動は別途検証が必要。

## 2. 対象とレビュー方法

HEADの再確認では、Git treeに登録された850ファイル（コード・設定・ドキュメント・アセットを含む）を棚卸しした。Rust/TypeScript/JavaScript/JSON/TOML/YAML等のコード・設定ファイルは661件。ファイル数はリポジトリ構成の規模を示すもので、661件すべてを同じ深度で行単位レビューしたとの意味ではない。

重点確認した最新HEADの実装:
- `crates/batch/src/publish.rs`
- `crates/batch/src/recover.rs`
- `crates/batch/src/db.rs`
- `crates/batch/src/identity.rs`
- `crates/batch/src/lib.rs`
- `crates/batch/tests/publish_recover.rs`
- `crates/app-core/src/actor/batch.rs`
- `crates/app-core/src/batch.rs`
- `apps/desktop/src/components/BatchScreen.tsx`
- `crates/app-core/src/actor/project_io.rs`
- `crates/app-core/src/actor.rs`
- `crates/app-core/src/audio_cache.rs`
- `crates/vdoc/src/convert.rs`
- `crates/vdoc/src/write.rs`
- `crates/vdoc/src/recovery.rs`
- `crates/asr-adapter/src/live.rs`
- `crates/audio/src/recorder.rs`
- `crates/events/src/pump.rs`
- `crates/store/src/lib.rs`

既存のRust全域5段階レビュー `docs/library-five-stage-deep-review-2026-12-28.md`、過去の全コードレビュー記録、関連回帰テストも参照した。

### Stage 1: 契約・型・不変条件

- Job状態遷移（Queued/Running/Publishing/Unconfirmed/Completed/Failed/Interrupted/Cancelled）。
- DBに保存する出力先・一時成果物・サイズ・SHA-256の関係。
- UIが提示する操作とActorが許可する操作の一致。
- 公開処理の「既存ファイルを上書きしない」契約。
- ファイル識別情報がOS間で同等の強さを持つか。
- 旧バージョンDBとの読み書き互換性。

### Stage 2: 異常系・障害注入・回復

- link/rename/copy/sync/DB更新それぞれの失敗。
- 公開前・公開直後・同期直後・一時ファイル削除直後のクラッシュ。
- 出力先の切断・アクセス拒否・ファイル差し替え。
- 起動時回復と再試行がASR再実行を避けられる条件。
- 破棄・削除に失敗した際の回復情報の残り方。

### Stage 3: 並行処理・競合・ライフサイクル

- 別プロセスが同じ出力名・staging pathを作成/置換する競合。
- ファイル識別確認とunlinkの間のTOCTOU。
- DBレコード削除と成果物削除の順序。
- Actorとworkerの所有権・終了・キャンセル。
- プロジェクトOpen要求の並列数・古い結果の保持。

### Stage 4: CPU・メモリ・I/O・スケーラビリティ

- ファイルSHA-256の再計算回数と大容量ファイルのI/O。
- stagingと公開先のハードリンク/コピー時の追加容量。
- VDoc DTO/JSON/domainの同時生存とピークメモリ。
- Segment生成・編集差分・Chunk集計の反復走査。
- 録音ジャーナルのpending容量保持。
- Open workerの同時実行によるCPU/RSS増幅。

### Stage 5: テスト・CI・実機受入れ

- 既存単体・統合・障害注入テストとの対応。
- Linux/Windows CIの同一HEAD結果。
- ネットワーク共有・FUSE・外付けドライブの公開特性。
- 電源断・プロセス強制終了・再起動を含む耐久性。
- 実機でのみ確認できる録音デバイス・ASRネイティブ依存・配布形態。

## 3. 最新HEADで確認した指摘

### P1-01: 起動時回復がstaging pathを無条件削除する

**場所:** `crates/batch/src/recover.rs`、`remove_staging()`

現在の処理:

```rust
fn remove_staging(job: &Job) {
    if let Some(staging) = &job.staging_path {
        let _ = std::fs::remove_file(staging);
    }
}
```

この関数は少なくとも次の回復経路で利用される。
- `Running` の起動時回復。
- `Publishing/Unconfirmed` で、出力先とstagingのどちらも記録SHAに一致しないと判定した経路。

DBにパスが記録されていることは、そのパスに現在存在するファイルの所有権を証明しない。異常終了後に利用者・別プロセスが同じパスへ別ファイルを置いた場合、回復処理がそのファイルを削除し得る。

**修正要件**
1. staging作成時にOSが提供する安定したファイル識別情報を取得する。
2. 識別情報をDBに永続化し、旧DBでは「所有権不明」として扱う。
3. 削除直前に現在のファイル識別情報と照合する。
4. 所有権を確認できない場合は絶対に削除せず、孤立候補として記録・通知する。
5. Running回復、Publishing回復、Unconfirmed破棄の全経路で同じ安全な削除APIを使う。

**受入れテスト**
- staging作成後に同じパスを別ファイルへ置換して再起動しても、置換後ファイルが残る。
- stagingパスがsymlinkへ置換されてもリンク先・利用者ファイルを変更しない。
- 所有権情報が欠落・破損している場合は削除しない。
- 通常の自分所有stagingは回復後に安全に削除できる。
- Windows/Unix双方で置換競合を検証する。

### P1-02: discard_stagingがSHA-256一致だけで削除を許可する

**場所:** `crates/batch/src/publish.rs`、`discard_staging()`

現状はstagingファイルのSHA-256がJob記録と一致すれば削除する。同じ内容を持つ別ファイルへパスが置き換わっていた場合も削除対象になる。内容の同一性は作成者・所有権の証明ではない。

さらに、`same_file::is_same_file()` による確認後に `remove_file()` を実行する箇所も、確認と削除の間にパスが差し替わる競合を持つ。Windowsの `identity.rs::file_id()` は作成日時ベースであり、OSが提供する安定したFile IDではない。

**修正要件**
- P1-01と共通の所有権トークン/ファイルIDを使う。
- Windowsでは開いたハンドルからVolume Serial Number/File ID等を取得する実装を採用する。
- POSIXではdevice/inodeを使い、パスを再解決する競合を避ける削除手順を設計する。
- どのOSでも識別不能・照合不能なら削除しない。
- SHA-256は内容検証に限定し、所有権判定と混同しない。

**受入れテスト**
- 同一SHAの別ファイルへ置換しても削除しない。
- 確認直後のパス差し替えを注入しても別ファイルを削除しない。
- ハードリンク公開・コピー公開の両方で、アプリが作成したstagingのみが削除される。

### P2-01: Unconfirmed破棄でDB削除後にstaging削除を行う

**場所:** `crates/app-core/src/actor/batch.rs`、`remove_batch_job()`

Job DBレコードを削除した後に `discard_staging()` を実行する。staging削除が失敗すると、回復情報を失ったまま一時ファイルが残る。削除結果は呼び出し元へ返らず、利用者に孤立ファイルを知らせられない。

**改善要件**
- 先に削除対象の所有権を検証する。
- DB上にDiscarding等の中間状態を記録し、削除後にJobを消す二段階処理を採用するか、削除失敗時に回復可能な記録を残す。
- 削除失敗は通知・ログ・次回起動時の再試行対象にする。
- ユーザー作成ファイルを誤削除しないことを優先し、削除不能時は孤立候補として残す。

### P2-02: DB状態の復元がerror列の有無に依存する

**場所:** `crates/batch/src/db.rs`

`state='publishing'` かつ `error` が存在する場合に `Unconfirmed` と読み替える。旧DB互換性のための措置としては理解できるが、状態の意味をerror文字列の有無に依存させると、将来の診断情報追加で誤分類が起きる。

**改善要件**
- DB内部状態とUI状態の変換を独立した互換レイヤーにする。
- error列は診断情報として扱い、状態識別子にしない。
- 旧版が新状態を読んだ場合の動作・再試行・downgradeを明示的にテストする。
- 旧版による再試行で回復メタデータを失う危険がある間は、downgrade非対応を明示し、バックアップ/警告を用意する。

### P2-03: 旧バージョンへのロールバック時にUnconfirmedの回復メタデータが失われ得る

DB schema versionを上げずに旧状態 `publishing` として保持する設計は読み込み互換性を保つが、旧アプリがそのJobを再試行・更新すると新しい回復情報を保持できない可能性がある。新旧バイナリの往復運用はまだ保証されていない。

**改善要件**
- アプリバージョンとDB機能レベルを照合する。
- 旧版で未対応状態を開いた際に、破壊的な再試行・更新を禁止する。
- アップグレード前バックアップと復元試験を追加する。

### P2-04: ファイルIDのプラットフォーム間強度が非対称

**場所:** `crates/batch/src/identity.rs`

Unixはdevice/inodeを使うが、Windowsを含む非Unixは作成日時を使う。作成日時は一意なファイルIDではなく、ファイルシステム・コピー・タイムスタンプ精度の影響を受ける。入力ファイルの同一性判定にも利用されるため、Windows側の誤同一/誤変更判定リスクが残る。

**改善要件**
- Windowsで実ファイルIDを取得する。
- ネットワーク共有など取得不能な環境は「不明」として扱い、誤ってSame判定しない。
- 取得不能時のfingerprintとの組み合わせを仕様化する。
- FAT/exFAT/NTFS/SMBでテストする。

### P2-05: 公開完了・破棄処理の競合テストが不足

現行テストはUnconfirmed、出力先切断、再認識せず公開を再開する経路、既存ファイル保護などの回帰を追加している。一方、今回のP1に直結する「DB記録パスの別ファイル差し替え」「同一内容の別ファイル」「検証直後の競合」「symlink差し替え」を十分に検証するテストが必要。

**追加テスト**
- stagingを同一内容・異内容の別ファイルへ差し替える。
- symlink/hardlink/renameでパスを置換する。
- unlink直前に別プロセスがパスを置換する。
- DB削除成功後にファイル削除が失敗する。
- クラッシュ点ごとに再起動し、Job state・出力・staging・既存ファイルを照合する。

## 4. 先行全域レビューから引き継ぐ未完了領域

以下は先行Rust全域レビューで確認された構造的課題。今回の最新HEADで全て再計測・再検証したものではなく、解消証跡がない限りバックログとして保持する。

### P1候補
- VDoc外部入力のSpan境界計算にchecked_addを用いない整数オーバーフロー経路。
- プロジェクトOpenのworker数・古い結果保持量の上限不足。
- ASR Engine破棄待ちのtimeout後に新規Engine作成へ進むことで、モデル同時保持数の上限が保証されない。
- Batch公開フォールバックのatomic no-replace保証。最新の `persist_noclobber/create_new` 実装で前回の単純exists→rename問題は改善しているが、ネットワーク/FUSE/Windowsの実環境保証は別途検証する。

### P2性能・メモリ
- VDoc読込でDTOとdomainモデル/索引が同時生存する。
- VDoc保存でDTO、JSON Value、JSON byte bodyが複数世代同時生存する。
- Segment生成時に本文連結の一時Stringが重複する。
- 編集ごとにDocument差分・索引を再計算する。
- Chunk集計で長いSegmentの文字走査が重複する。
- 録音ジャーナルのpending Vecが復旧後も大容量capacityを保持し得る。

これらは構造上の改善候補であり、最新HEADの性能劣化を計測で確認したものではない。変更時は10万/50万/100万 Segment、長時間録音、巨大VDoc等のfixtureでpeak RSS・割当bytes・処理時間を計測し、結果を記録すること。

## 5. 改善済みと判定した項目

- `Unconfirmed` をUI上の独立状態として表示。
- Unconfirmedからの再試行操作を提供。
- Unconfirmedの入力移動など、コアが受け付けない操作をUIから除外。
- Unconfirmedを一覧から外す際に結果破棄の確認を要求。
- 回復時に公開先ファイルを安易に削除しない。
- 公開先のファイルが存在する場合、上書きせず別名を使う方針を維持。
- 公開先同期失敗時にstaging成果物と回復メタデータを残す。
- stagingが存在しない/一致しない状況で、出力先が利用不能なだけなら即座に再認識へ移行しない。
- 前回レビューで指摘した「公開先をpartial copyと推測して削除する」動作は、通知用途に限定されている。

これらは改善の確認であり、P1のstaging所有権問題を解消するものではない。

## 6. CI・検証状況

対象HEAD: `723fc479c901f7631e0a23c53462fdf7b6b687f2`

確認時点:
- Docs workflow `52295682042`: success
- CI workflow `52295682070`:
  - frontend: success
  - rust ubuntu-latest: success
  - rust windows-latest: in_progress

したがって、この記録作成時点ではCI全体の成功を宣言できない。Windows job完了後、同一HEADの結果を再確認すること。

CIリンク: https://github.com/cocomohacomo/desktop-asr-app/actions/runs/52295682070

CIが成功しても、電源断・物理デバイス・ネットワーク共有・ファイル差し替え競合を含む実機耐久性の証明にはならない。

## 7. 実装順序・完了条件

1. **P1-01/P1-02統合:** ファイル所有権の永続化と安全な削除APIを設計し、全削除経路を統一する。
2. **P1回帰テスト:** 差し替え、同一SHA別ファイル、symlink、unlink競合、Windows File IDを検証する。
3. **P2-01:** Unconfirmed破棄を回復可能な二段階処理へ変更する。
4. **P2-02/P2-03:** DB状態互換・downgrade保護・バックアップ復元試験を追加する。
5. **先行P1再確認:** VDoc Span、Project Open worker上限、ASR Engine同時保持上限を最新HEADで再監査する。
6. **CI:** Linux/Windows Rust、frontend、Docsの全job成功を同一HEADで確認する。
7. **実機:** NTFS、外付けドライブ、SMB/ネットワーク共有、対応可能なFUSE環境で公開・切断・再接続・強制終了・再起動を試験する。
8. **性能:** ベンチマークを取り、メモリ/速度改善は測定結果に基づき別PRで実施する。

### マージ受入れゲート

- P1-01/P1-02が解消され、所有権不明のファイルを絶対に削除しない。
- ファイル差し替え競合の回帰テストがLinux/Windowsで成功。
- P2-01の孤立成果物が検出・再試行・通知できる。
- downgradeの非対応条件がUI/ドキュメントで明示され、未対応バイナリによる破壊的更新を防ぐ。
- 同一HEADでCI全job成功。
- 実機検証未実施項目はリリース受入れ台帳に残し、完了と誤表示しない。

## 8. 変更履歴

- 2026-12-28: HEAD `723fc479` のバッチ公開/回復・DB・UIの最新実装を重点再レビュー。全体の5段階レビュー台帳を再構成。コード変更・マージなし。

## 9. コードファイル全域の追加レビュー（監査基準HEAD: `b45357e11101c0f5ac586c3ab38ba40dbd780535`）

- 追加レビュー日: 2026-12-28
- 監査対象コードHEAD: `b45357e11101c0f5ac586c3ab38ba40dbd780535`（mainから73コミット先行）
- 追加作業: 全リポジトリtreeの再棚卸し、領域別レビュー、重要な変更実装の再読、既存レビュー指摘との突合。
- この節は上記HEADのコードを対象とする。後続の本ドキュメント追記コミットはドキュメントのみを変更する。

### 9.1 コードファイルの棚卸しとレビュー範囲

Git tree（recursive）で確認したファイル数は851 blob。拡張子ベースの棚卸しではソース系ファイル624件、設定系ファイル56件だった。624件にはテスト、生成されたTypeScript契約コード、補助スクリプト等も含むため、624件すべてが手書きの製品実装という意味ではない。残りはドキュメント、アセット、モデル・ライセンス等を含む。

主な実装領域:
- `apps/desktop`: React/TypeScript UI、編集操作、状態管理、Tauri Backend連携。
- `apps/desktop/src-tauri`: Tauriコマンド、Windows/Linux固有処理、ウィンドウ寿命。
- `crates/app-core`: アクター、録音/認識/保存/復旧、バッチ、音声書出し。
- `crates/audio`: 録音・再生・デバイスワーカー・会議音声・エコー抑制。
- `crates/aac-encoder`: Windows Media Foundation AACエンコーダー。
- `crates/{asr-adapter,batch,contract,domain,editing,events,os-process,startup-splash,store,vdoc}`。
- `packages/contract-ts`およびテスト・ツール群。

今回の追加読解で重点を置いたファイル/機能:
- UI終了・画面遷移: `apps/desktop/src/app/AppShell.tsx`、`MainEditor.tsx`、`closeFlow.ts`、`windowStatus.ts`。
- 本文編集/IME/選択: `bodyEditing.ts`、`bodyCaret.ts`、`bodyKeys.ts`、`documentSelection.ts`、`useCaretOperation.ts`、`useCaretKeeper.ts`、`useCrossSelection.ts`、`useDocumentUpdates.ts`。
- UI状態/通信: `useDocumentSession.ts`、`usePlaybackCommands.ts`、`useStreamVisuals.ts`、`tauriBackend.ts`、`channelSubscription.ts`。
- Tauriウィンドウ障害処理: `src-tauri/src/hung_page.rs`、`window_ui.rs`、`lib.rs`、`linux_render.rs`。
- 音声経路: `crates/audio/src/{device_worker,host,pulse,meeting,echo,capture,recorder,player}.rs`および`crates/app-core/src/actor/audio_export.rs`。
- AAC: `crates/aac-encoder/src/{lib,media_foundation}.rs`。
- 既存のバッチ/VDoc/ASR/Rust監査指摘は第3・4節および先行Rust監査文書と突合した。

**網羅性に関する重要な制約:** 全851ファイルのtree棚卸しは完了したが、624件のソース系ファイルすべてを最新HEADで一行ずつ人手再読したとは判定しない。先行のRust全域監査は基準HEAD `2907a06` のRust 136ファイルを対象としたものだが、今回の最新HEADとの差分すべてを再読した監査ではない。今回のフロントエンド/Tauri/新規AAC/音声関連は高リスク経路を選んで詳細読解し、全ソースを対象にした同一基準の逐行レビューは引き続き残課題とする。GitHub compare APIのファイル一覧も300件上限があるため、その結果だけで差分全体を確認したとは扱わない。ローカル環境でのcheckout/build/test実行はできていない。

### 9.2 Stage 1: 契約・型・不変条件

確認した不変条件:
- UIの未確定本文入力を確定できなかった場合、保存・終了・文書切替などの破壊的操作を続行しない。
- 本文位置はDOM上のUTF-16 code unit、ドメイン編集は書記素位置という境界を維持し、変換/再描画後もselectionを正しく戻す。
- Backendのイベント購読は再試行・世代・解除後の遅延完了を扱い、古いチャネルからイベントを受けない。
- 録音ジャーナルへの永続化とASR供給は独立し、デバイスworkerの上限枠はタイムアウト後の孤児workerも使用中として数える。
- 会議音声は左右2chの同一時間軸を保ち、片系統の欠落を無音で補い、録音そのものはエコー処理前の音声を保持する設計。
- AAC writerは許可されたsample rate/channel数でMedia Foundationを初期化し、同じスレッドでCOM/MFを終了する。

契約上、追加で修正が必要な点:
- `AacWriter::write()` はinterleaved sample数がchannel数の倍数であることを検証していない。2chで3 sampleを渡すと、frame durationは1 frameとして計算する一方、PCM byte列には3 sample分が入る。呼び出し側が常に整列済みデータを渡す前提をpublic APIで保証していない。
- `AacWriter::write()` の引数はsliceなので長さが不定。バイト長を検査する前に全sampleを`Vec<u8>`へ変換するため、巨大入力では拒否前に大きな一時割当が発生し得る。

### 9.3 Stage 2: 異常系・失敗経路・データ保護

#### P1-03: ウィンドウ終了処理が未確定入力の確定失敗を無視する

**場所:** `apps/desktop/src/app/AppShell.tsx`、`backend.onCloseRequested`のコールバック。

現状は`await commitDraftsRef.current?.()`の戻り値を破棄してから`closeBlockers()`を評価し、阻害条件が無ければ`backend.confirmClose()`を呼ぶ。`commitDraftsRef`の型は`Promise<boolean>`であり、falseは本文の未確定入力を文書へ確定できなかったことを表す。通常の画面遷移処理`afterDrafts()`や、編集操作`runOnText()`/`runAfterDrafts()`はfalseを確認して後続操作を中断する一方、ウィンドウ終了経路だけが結果を無視している。

`closeBlockers()`は録音・保存状態・バッチ稼働のみを判定し、UI内の未確定入力は把握しない。そのため、未確定入力のcommitが失敗し、コア側のsave stateがまだdirtyになっていない場合、阻害条件なしと判定されて画面が破棄され、入力文字列が失われる経路がある。これはデータ損失につながるP1。

**修正要件**
1. commit結果がfalseなら終了処理を中断し、`confirmClose`および終了確認ダイアログへの遷移を行わない。
2. commit Promiseがrejectした場合もfail-closedとし、終了せず利用者へエラーを通知する。
3. false/reject時に隠し入力欄・IME composition・本文selectionを維持し、利用者が再試行できるようにする。
4. 画面が完全にハングした場合の`hung_page`によるnative reload経路は別の明示的な最終手段として扱い、通常の終了成功と混同しない。

**受入れテスト**
- 未確定本文あり、commit callbackがfalseを返す場合、`backend.confirmClose`が呼ばれず、画面が維持される。
- callbackがrejectする場合も閉じず、通知/ログを出す。
- callbackがtrue、かつclose blockerなしの場合のみ通常終了する。
- callbackがtrueでも録音/dirty保存/バッチがある場合は既存の確認フローへ進む。

#### P2-06: 本文構造操作の例外経路でIME入力とselectionの復元が飛ぶ

**場所:** `apps/desktop/src/app/useCaretOperation.ts`、`withCaret()`。

`op()`およびcomposition完了待ちをtry/finallyで囲み、finallyで`holding.current`をfalseへ戻す点は適切。しかしcatchが無いため、`send()`/Backend呼び出し等が例外rejectすると、finallyの後にあるproxy.valueの退避、selection/caret復元、入力文字の挿入が実行されない。呼び出し側には`void withCaret(...)`の利用箇所があり、rejectが未処理Promiseになる可能性もある。ネットワーク/IPC断やBackend例外時に、入力中の文字がproxyに残ったまま画面の操作が中断される。

**改善要件:** 例外を境界で捕捉し、エラー通知・ログを残す。元のselectionを復元し、proxy内に残った入力文字を安全に再挿入するか、消失させず再試行可能な状態に保つ。composition待ちのresolver/refも確実にsettle/resetする。エラーを握りつぶして成功扱いにしない。

**受入れテスト:** `send()`がrejectする、composition中にopがrejectする、unmount/blurとrejectが競合する各ケースで、未処理Promiseなし・holding解除・入力文字維持・selectionの妥当性を確認する。

### 9.4 Stage 3: 並行処理・競合・ライフサイクル

確認した良い設計:
- `channelSubscription.ts`はgenerationとclosedを使い、解除後に遅れて登録完了したsubscriptionを解除する。再試行前のchannelを世代で無効化している。
- `device_worker.rs`はspawn前にCASでworker枠を予約し、タイムアウトしたJoinHandleもorphanとして保持する。orphanもactive枠を占有し続けるため、デバイスopen/closeが戻らない状況でもworker数が無制限に増えない設計で、予約競合・panic・タイムアウトの単体テストがある。
- `MeetingSource`は二つの入力キューの長さを合わせ、遅延側が許容量を越えた場合は時間軸を保つために無音補完/遅延分破棄を行う。Lost/Restored/片側継続のテストがある。
- `hung_page.rs`はclose requestのasked/answeredをatomic counterで管理し、応答待ち・native dialog・再生成の重複を抑制している。単体テストはあるがTauri window lifecycleを含む統合試験は別途必要。

追加競合テスト:
- close request受信とcommit callbackの遅延/reject、native hung-page timeoutの競合。
- backend subscriptionのopen遅延中にunsubscribe、retry timer発火とclose、close API自身の失敗。
- device workerがtimeout後に完了する前に別デバイスを開こうとした場合、上限超過しないこと。
- MeetingSourceで片側の再接続とstopが同時に起きた場合、出力フレーム数・通知・スレッド終了を検証。

### 9.5 Stage 4: CPU・メモリ・I/O・大規模データ

#### P2-07: AAC書出しで入力整列とサイズ上限を割当より前に検証する

**場所:** `crates/aac-encoder/src/media_foundation.rs`、`AacWriter::write()`。

前述のchannel境界未検証に加え、全sampleを`Vec<u8>`に変換してから`u32::try_from(bytes.len())`でMedia Foundation buffer上限を確認している。サイズ超過なら変換済みVecを作った後で失敗するため、入力の2倍のPCMバイト領域を先に確保する。さらにその後Media Foundation側のbufferにもコピーするため、ピーク時には入力sliceと変換VecとMF bufferが同時生存する。

**改善要件**
- `interleaved.len() % channels == 0`を割当より前に検証する。
- `interleaved.len().checked_mul(size_of::<i16>())`でbyte長を先に計算し、上限を超える入力を割当前に拒否する。
- 必要なら一定フレーム以下に分割して書き、1回のwriteで巨大なVec/MF bufferを作らない。
- `self.frames`はWriteSample成功後にのみ進め、失敗したsampleのtimestampを成功済みフレーム数へ混入させない。

**受入れテスト/計測:** mono/stereoの正規長、空slice、端数frame、上限直前/超過、WriteSample失敗後の再試行を確認する。長時間音声でpeak RSSと書出し時間を測り、PCM変換用Vecの最大サイズを制限する。

追加の性能計測候補:
- `crates/audio/src/echo.rs`はFFT適応フィルターと複数の履歴/作業bufferを使う長い実装（約669行）。アルゴリズムの遅延・音質に加え、1秒当たり割当回数、CPU、peak RSSを実機で測定し、録音スレッドをブロックしないことを確認する。
- `MeetingSource`は各入力のVecDequeを整列・drainし、遅延に応じた埋め/破棄を行う。長時間の片側欠落・復帰を含む最大queue長を測り、メモリ上限が仕様化されていることを確認する。
- VDoc read/write、Segment編集、長時間録音の旧P2候補は引き続き計測ゲート付きで扱う。測定前に索引やキャッシュを増やさない。

### 9.6 Stage 5: テスト・CI・実機受入れ

今回コード上で確認できた回帰テスト:
- `device_worker.rs`: worker枠競合、Drop/panic時の枠返却、timeout orphanの上限維持。
- `meeting.rs`: 2ch整列、遅延補完、片側停止/復帰、loss通知、両側失敗、stop時の残りframe。
- `hung_page.rs`: page応答、複数close requestの集約、録音状態のnative側保持。
- `actor/audio_export.rs`: 書出し成功、途中失敗時に元ファイルを残すテスト。

今回追加が必要なテスト:
- AppShellのclose requestとpending draft commitの結合テスト（P1-03）。
- `useCaretOperation`のBackend reject時にIME文字/selectionを保持するテスト（P2-06）。
- AAC writerのframe alignment、事前サイズ検査、timestamp更新、Media Foundationの失敗注入テスト（P2-07）。
- `hung_page`/`window_ui`の実ウィンドウ破棄・再生成・録音stop統合テスト。
- 会議音声の長時間負荷・ドライバー切断/復帰・OS既定デバイス変更の実機試験。

ローカルでRust/TypeScriptのtest・typecheck・buildは実行していない。ドキュメント追記コミットのCI結果もcommit SHAに紐づくWorkflow runsを確認してから記録する。静的レビューだけでCI通過・Windows Media Foundation挙動・デバイス実機品質を保証しない。

### 9.7 優先順位と次のリファクタ順

1. **P1-03終了時データ損失を最優先で修正:** commitDrafts false/rejectなら終了禁止、統合テスト追加。
2. **既存P1-01/P1-02:** staging所有権の永続化・削除直前照合・不明時は削除禁止。P1-03とは別に修正し、マージ受入れ条件に残す。
3. **先行P1再確認:** VDoc Span checked_add、Project Open worker上限/キャンセル、ASR Engineの最大同時保持数を最新HEADでコードとテストから再確認する。
4. **P2-06本文編集例外整備:** withCaretの例外境界で入力・composition・caretを復旧。
5. **P2-07 AAC境界とメモリ:** frame validation、サイズ事前検査、分割書込み、MF失敗テスト。
6. **P2 batch/DB互換:** Unconfirmed staging所有権、discard二段階、旧版downgrade保護。
7. **性能計測:** echo/meeting/VDoc/編集/長時間録音に代表fixtureを用意し、peak RSS/CPU/alloc/timeのbaselineを記録。
8. **CI/実機:** Linux/Windows workflow全job、Windows Media Foundation、Linux PulseAudio/PipeWire、各種入力/出力デバイスで検証。

### 9.8 既存指摘の扱い

- 第3節P1-01/P1-02およびP2-01〜P2-05は本監査HEADでも解消証跡が無いため維持する。
- 先行Rust監査のSpan overflow、Project Open worker上限、EngineTurn timeout、VDoc/Segment/編集/Journalの性能項目は、古い基準HEADの所見として維持し、最新HEADの再読・再試験完了とは扱わない。
- AACは今回新規に追加されたRust crateとして実装を読んだ。Windows Media Foundationの実機実行は未実施。
- `device_worker`/`meeting`/`hung_page`のユニットテスト実装は確認したが、今回この環境では実行していない。

## 10. 追記履歴

- 2026-12-28: 監査基準HEAD `b45357e` のコードtreeを851ファイル棚卸し。UI終了時の未確定入力commit失敗無視（P1-03）、本文編集の例外復旧（P2-06）、AAC入力frame/割当境界（P2-07）を追加。Tauri/音声/デバイスworker/AACの領域別レビューと受入れテストを追記。コード変更・マージなし。

## 11. 対応（2026-12-28、Claude）

| 指摘 | 判定 | 対応 |
|---|---|---|
| P1-01・P1-02 一時成果物の所有権 | 正しい | 書き終えたときに、OS のファイルの番号・大きさ・更新日時を DB（`staging_id`）へ記録する。消す処理は `batch::discard_staging` 1 つにまとめ、印が合うか、公開先と同じファイル（ハードリンク）のときだけ消す。中身の一致では消さない。確かめた後の置き換えに備え、乱数の名前へ移してからもう一度確かめ、違えば元へ戻す。確かめられないファイルは残して場所を知らせ、やり直すときは別の名前に書く |
| P1-03 終了時に入力の確定の失敗を無視 | 正しい | 断られた・例外のときは閉じずに知らせる。続けてもう一度閉じたときだけ、入力が失われることを示して確かめる（入れられない状態が続くと終了できなくなるため） |
| P2-01 破棄の順序 | 正しい | 一時成果物を先に消し、消せなければ記録を残して断る。中間の状態は作らない（途中で落ちても記録が残り、次の起動の照合で片付く） |
| P2-02 状態が `error` の有無による | 事実だが変えない | `publishing` に説明を書くのは `mark_unconfirmed` だけで、公開を始める・再開する処理は必ず消す。前の版がそのまま扱える利点を優先する |
| P2-03 前の版へ戻したとき | 一部正しい | 前の版は `publishing` の「再試行」を断るので、記録は消えない。列を足しただけで版は上げず、0.2.0 の版（dbdf354）で開いて続きを行えることを確かめた。起動時に出力先につながっていないと認識からやり直す点は、15 章の限界のまま |
| P2-04 Windows の入力のファイル ID | 変えない | 入力の照合では「変わった」と断る理由を増やすだけで、同じと認める根拠にはしていない（大きさ・日時・内容の指紋と、処理のときの全体の SHA-256 を必ず比べる）。一時成果物の所有権には実際のファイルの番号を使う |
| P2-05 競合の試験 | 正しい | 同じ中身・違う中身への置き換え、確かめた直後の置き換え、シンボリックリンク、印の欠落・破損、各地点での強制終了の後の置き換えを追加 |
| P2-06 本文操作の例外 | 正しい | コアへ送れなかったときは、断られたのと同じ結果にする（`useDocumentSession.run`）。操作が例外で終わっても、キャレットと溜めた文字を戻す（`heldOperation`） |
| P2-07 AAC | 正しい（今の呼び出し元は、そろった短いまとまりだけを渡す） | 組の欠けた音を断り、65,536 フレームごとに分けて渡す。時刻は渡せた分だけ進める |
| 4 章の先行 P1 | 対応済み | 桁あふれ・「開く」の上限・エンジンの上限・上書きしない公開は、先行文書の 12・13 章のとおり、コードと試験がこのブランチにある。4 章の P2 も同じ（見送った編集の再計算を除く） |

行っていないこと: 追加の性能計測（echo・meeting）と実機の試験。Media Foundation の失敗の注入は、差し替えの仕組みが無いので行っていない。


## 12. 追加リファクタ（2026-12-28、レビュー P1/P2）

監査基準: `79fd7d7ba63b2532a6711947a7535c4d54a68401`。以下は本追記と同じコミットに含めた実装・回帰テスト。

| 指摘 | 対応 | 回帰確認 |
|---|---|---|
| P1-04 終了要求の再入・競合 | `closeRequestHandler` に in-flight guard を追加。同じ処理中の close event は無視し、commit を重複実行しない。終了失敗後の次の独立した要求は従来どおり再試行・破棄確認へ進む | commit Promise を遅延させた同時要求テスト |
| P1-01/P1-02 staging 削除の aside 競合 | aside を出力先と同じボリューム上の専用 TempDir に隔離し、Unix は 0700 で作成。既存 staging の移動は `persist_noclobber` を使い、aside の名前を上書きしない。所有権を再確認できない場合は元へ戻し、戻せなければ隔離場所を保持して通知 | Unix の作業ディレクトリ権限、置換・symlink・所有権不一致テスト |
| P2-08 staging path 探索 | `new_stage_path` を `Result` に変更。空きと扱うのは `NotFound` のみ。権限等の検査エラーは伝播し、10,000 候補が埋まっていれば失敗する。app-core 呼び出し元も失敗を伝播 | NotFound・PermissionDenied・全候補使用済みの注入テスト |
| P2-09 IME wait lifecycle | compositionend 待機に 5 秒の上限を設定。blur/unmount でも待機を settle し、timeout 時は未完了 composition ref を解放。完了待ち Promise の reject も holding を解除し入力復元処理へ戻す | 通知欠落・正常通知・完了待ち reject のテスト |
| P2-10 AAC 部分書込み | ブロック書込みの成功済みフレーム数を追跡。いずれかのブロックで失敗した writer は poisoned 状態になり、後続 write と finish を拒否。部分出力を全量再送して二重化する経路を防止し、破棄・先頭からの再作成を API 契約に明記 | 2 ブロック目失敗時に成功済みフレーム数を返す共通ロジックのテスト |

### 12.1 残る検証境界

- この環境では GitHub への直接接続を通じたローカル checkout ができず、Rust/TypeScript のローカル test・fmt・clippy・build は実行していない。コミット後の GitHub Actions の結果を別途確認する。
- Unix の aside 専用ディレクトリは 0700 で保護する。Windows は出力先フォルダの ACL を継承するため、共有フォルダに対する別ユーザーからの保護はその ACL に依存する。
- 同一ユーザー権限で実行される悪意ある別プロセスまで、通常のパスベース削除で完全に排除できるとは主張しない。そうした脅威モデルには OS 固有の handle-based delete が別途必要。
- Media Foundation の失敗注入・実機エンコード、長時間音声の peak RSS/CPU、IME の各 WebView/OS 実機試験は未実施。Windows CI と実機受入れを完了条件として残す。

### 12.2 次の検証項目

1. GitHub Actions の Linux/Windows 全 job が成功すること（特に Windows Media Foundation のコンパイル）。
2. Windows 上で複数ブロックの途中失敗時に出力が正常完了扱いにならず、呼び出し側が部分ファイルを破棄すること。
3. Linux/Windows の共有出力先・権限拒否・同時置換を実機で検証すること。
4. compositionend 欠落、blur、unmount、タイムアウト後の遅延 compositionend を実 WebView で検証し、本文・選択・IME の入力が失われないこと。

## 13. P2-01 破棄時の所有権不明ファイルで Job 記録を保持する

- 対象: `crates/app-core/src/actor/batch.rs` の `remove_batch_job`。
- 問題: `discard_staging` が `Discarded::Kept`（所有権不明のため残置）を返した場合も、警告を付けたまま Job DB レコードを削除していた。ファイル自体は保護されるが、再試行・追跡に必要な Job と staging path の記録が失われる。これは第11節の「消せなければ記録を残して断る」という対応方針と不一致。
- 修正: `Discarded::Gone` の場合だけ Job 削除へ進む。`Kept` と `Failed` はどちらも拒否結果を返し、Job レコードを保持する。所有権不明ファイルを削除したり、記録だけを先に消したりしない。
- 検証境界: 既存の `crates/batch/src/staging.rs` に同一内容の別ファイル・異内容ファイル・symlink・所有権印欠落の残置テストがある。今回の actor 層の「Kept 時に DB レコードが残る」統合テストは未追加であり、次のテスト追加対象とする。ローカル実行は行っていない。
