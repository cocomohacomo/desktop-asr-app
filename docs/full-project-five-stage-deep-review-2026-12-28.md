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


## 14. 残課題台帳（2026-12-28、HEAD `864fd3fc31153b329b06f9d91269db5d498635d1`）

### 14.1 状態と完了判定のルール

- 監査・実装基準 HEAD: `864fd3fc31153b329b06f9d91269db5d498635d1`。
- 直近 CI #1559: Rust Ubuntu / Rust Windows / Frontend / Docs の全 job が success。これは CI 上のビルド・テスト成功を示すが、実機受入れ・性能目標達成・未追加の回帰テスト完了を意味しない。
- この台帳では「実装済み」「CI確認済み」「実機未確認」を分ける。古い監査記録の未解決指摘は、現 HEAD のコードを再確認するまで解消扱いにしない。
- このコミットでは残課題の文書化のみを行う。コード変更・マージは行わない。

### 14.2 P1: 次の実装で先に閉じる項目

| ID | 領域 | 残課題・リスク | 必要な作業 | 完了条件 |
|---|---|---|---|---|
| P1-BATCH-01 | Batch / app-core | 第13節で `Discarded::Kept` 時に Job 削除を拒否する修正を入れたが、Actor 層で Job DB レコードが残ることを直接検証する回帰テストがない | `remove_batch_job` を通すテストを追加。所有権不明 staging を作り、RemoveBatchJob を実行して rejected、Job が DB に残る、staging ファイルが残ることを確認。Gone は削除成功、Failed は DB保持も確認 | 3状態（Gone / Kept / Failed）の actor 層テストが追加され、Linux/Windows CI 成功 |
| P1-BATCH-02 | Batch / recovery | aside への移動・再照合・復元の途中でプロセスが終了した場合の回復境界が、単体テストの範囲で網羅されていない | rename 前後、aside 退避後、所有権再照合前後、復元失敗の各地点で障害注入可能な seam を検討。再起動後に Job と staging の関係を回復できるか検証 | 各クラッシュ地点でファイル消失・別ファイル削除がなく、再試行可能な状態または明示的な保護済み残置になる |
| P1-AAC-01 | AAC / Media Foundation | Windows の複数ブロック書き込み途中失敗時に、呼び出し元の一時ファイルが最終公開されず破棄されることを実機で確認していない | Windows 実機で 65,536 フレーム境界をまたぐ入力を用意。後続ブロック失敗を注入できるテスト seam を設け、`write` failure 後に `finish` が拒否され、`write_replacing` が一時ファイルを消し既存出力を維持することを確認 | 成功済みブロック数・writer poison・一時ファイル破棄・既存出力保持が一連で検証される |
| P1-CORE-01 | VDoc / Span | 過去監査で指摘した Span の加算・範囲計算の overflow 保護について、最新 HEAD での全呼び出し経路と境界テストを再確認する | Span offset/length/end の演算を検索し、checked arithmetic とエラー伝播を確認。最大値、加算 overflow、範囲外をテスト | unchecked overflow がなく、異常入力は panic でなく型付きエラーとして拒否 |
| P1-CORE-02 | Project Open | 過去監査で指摘した Open worker の同時実行上限・キャンセル・完了後の状態反映を最新 HEAD で再検証する | worker spawn 箇所、キュー上限、キャンセル伝播、ウィンドウ終了時の join/detach を監査し、連続要求・キャンセル競合テストを追加 | worker 数が規定上限を超えず、キャンセル済み結果が現状態を上書きしない |
| P1-CORE-03 | ASR Engine | Engine の最大同時保持数・解放タイミング・timeout 後の遅延応答の扱いを最新 HEAD で再検証する | EngineTurn/actor の保持数、timeout、drop、再利用経路を確認。遅延応答が新しい要求へ混入しないテストを追加 | 保持数上限と timeout 後の応答分離がコード・テストで証明される |

### 14.3 P2: 堅牢性・互換性・UX

| ID | 領域 | 残課題・リスク | 必要な作業 | 完了条件 |
|---|---|---|---|---|
| P2-BATCH-01 | Batch / DB migration | 旧版DBを新旧アプリで往復したときの downgrade/forward 互換性と、列追加後の古いバイナリの挙動が限定的 | 現行・旧版（0.2.0 を含む）のDB fixtureを用意し、旧版起動、新版起動、再度旧版起動を検証。未知列・未知状態・途中 migration も確認 | DB破損・Job消失・誤った状態遷移がなく、互換性の限界がユーザー向けに明示される |
| P2-BATCH-02 | Batch / staging | Windows の aside TempDir は親ディレクトリ ACL を継承する。共有出力先で他ユーザーから保護されるかは ACL 設定依存 | 標準ユーザー・別ユーザー・共有フォルダ・ACL拒否の組合せで検証。必要なら Windows 固有 ACL 設定または安全な保存先制約を設計 | 想定する脅威モデルと保護境界が明記され、共有先で安全性が確認される |
| P2-BATCH-03 | Batch / staging | 同一ユーザー権限の悪意ある別プロセスに対し、パスベース操作だけでは完全な競合耐性を主張できない | 脅威モデルを決定。必要な場合は OS 固有 handle-based rename/delete を検討し、パス差し替え競合を検証 | 対象脅威モデルに対する保証を設計文書・テストで明示。対象外なら対象外と明記 |
| P2-UI-01 | IME / caret | compositionend 欠落・blur・unmount・5秒 timeout 後の遅延 compositionend はユニットテストだけでは実 WebView のイベント順を保証しない | Windows WebView2 と macOS/Linux 対象環境で日本語IMEを用い、変換中の構造編集、Enter、フォーカス移動、タイムアウト、遅延イベントを手動・自動 E2E で検証 | 文字欠落・二重入力・キャレット飛び・holding 固着がなく、対応WebViewと手順が記録される |
| P2-AAC-02 | AAC / audio conversion | 16-bit PCM への変換で NaN/Infinity をどう扱うか、サンプル値のクリップ・丸めが全形式で一貫するかの境界仕様を明確にする | NaN、±Infinity、±1超、±0、最小ブロック、空入力の扱いを決め、変換ヘルパーを分離してテスト | 入力値ごとの仕様が定義され、異常値で未定義変換やpanicが起きない |
| P2-EXPORT-01 | Audio export | 一時ファイル名がプロセスIDベースで、同一プロセス内の再入・前回異常終了後の残骸・同名ターゲット競合の扱いが限定的 | 一意な create_new 一時ファイルを使う設計へ変更。symlink/既存ファイル/同時書き出し/rename 失敗のテストを追加 | 既存ファイルを誤って開いたり上書きしたりせず、失敗時に自分が作成した一時ファイルだけを除去 |
| P2-EDIT-01 | Document editing | `withCaret` の操作例外・composition待機失敗・アンマウント競合時に、入力・選択・キャレットが必ず復元されるかは実WebViewで未確認 | 例外発生地点を網羅したテストを追加し、復元処理を finally ベースで整理。IME timeout と遅延イベントの競合を検証 | 操作成功・拒否・例外・unmount の全経路で入力を失わず、focus を不当に奪わない |
| P2-OBS-01 | Error handling | 失敗時の通知コード・ユーザー表示・ログの情報量が機能ごとに一貫しているかを再確認する | storage/Batch/AAC/export/IME のエラーを分類し、ユーザー向け説明と内部診断情報を分離。パス・個人情報のログ漏えいも確認 | エラーが復旧可能な操作を案内し、秘密情報を過剰に記録しない |

### 14.4 P2: 性能・メモリの定量化

| ID | 対象 | 測定内容 | 必要な成果物 |
|---|---|---|---|
| PERF-01 | 長時間音声の読み込み・VDoc | 30分/2時間/8時間相当の fixture で peak RSS、allocation、読み込み時間、検索・編集時間を測る | fixture生成手順、baseline JSON/CSV、測定環境、許容閾値 |
| PERF-02 | Echo / Meeting | 長時間・多話者・高密度発話のCPU、peak RSS、queue滞留、キャンセル応答時間 | 代表fixtureとベンチマーク、スループット・遅延分布 |
| PERF-03 | AAC / WAV / FLAC / MP3 export | 変換時のpeak RSS、コピー回数、スループット、長時間処理中のUI応答 | 形式・サンプルレート・チャンネル別の比較表 |
| PERF-04 | Document editing | 大規模文書での再描画、選択範囲計算、Undo/Redo、分割・結合操作の遅延 | 操作別 p50/p95、長文fixture、回帰閾値 |
| PERF-05 | Batch | 多数 Job 登録・並列実行・停止/再開・再起動回復時のDB負荷とメモリ | Job 数別の処理時間、DBサイズ、peak RSS、キャンセル遅延 |

### 14.5 P2: テスト・CI・実機受入れ

| ID | 対象 | 残課題 | 完了条件 |
|---|---|---|---|
| QA-01 | Actor Batch | 第13節の Kept/Failed/Gone のDB保持・削除統合テスト | Linux/Windows CI success |
| QA-02 | Windows AAC | Media Foundation の実機エンコード、複数ブロック、Finalize失敗、既存ファイル保護 | 実機ログ・生成ファイルの再生確認 |
| QA-03 | Audio devices | PulseAudio/PipeWire、Windows audio device、デバイス切断・再接続 | 対象OS・デバイス別の結果表 |
| QA-04 | File system | 権限拒否、共有フォルダ、同時置換、容量不足、rename失敗 | 失敗時の既存ファイル・staging・DBの不変条件を確認 |
| QA-05 | IME | WebViewごとの日本語IMEイベント順・フォーカス遷移 | OS/WebView/IME別の受入れ結果 |
| QA-06 | Full regression | CI のみでは担保できない録音・文字起こし・保存・再起動・バッチ再開のE2E | クリーン環境で一連のシナリオを完走し、ログとfixtureを保存 |

### 14.6 推奨実装順

1. **P1-BATCH-01**: 今回のコード修正に対するActor回帰テスト。小さく、直近の変更を直接保護する。
2. **P1-BATCH-02 / P1-AAC-01**: stagingクラッシュ回復とAAC失敗経路。データ保護に直結する。
3. **P1-CORE-01〜03**: 旧監査で指摘されたコア上限・overflow・キャンセルを最新HEADで再監査し、実在する欠陥だけ修正する。
4. **P2-BATCH-01〜03 / P2-EXPORT-01**: 互換性・ファイルシステム競合・出力一時ファイルの安全性。
5. **P2-UI-01 / P2-EDIT-01 / P2-AAC-02**: IMEと変換境界を自動テスト・実機テストで閉じる。
6. **PERF-01〜05**: fixtureとbaselineを先に作り、最適化前後の数値を比較する。
7. **QA-02〜06**: 実機受入れと全体E2Eを完了し、リリース判定資料にまとめる。

### 14.7 現時点で完了扱いにしない項目

- CI成功は、Windows Media Foundation の実機エンコード成功を意味しない。
- staging の既存単体テスト成功は、Actor 層の DB保持テストを代替しない。
- 5秒 timeout の実装は、各 WebView の遅延 compositionend の安全性を証明しない。
- ブロック分割は、長時間音声の peak RSS が目標内であることを証明しない。
- 旧版DBの一部確認は、すべての downgrade/upgrade 経路の互換性を保証しない。
- 同一ユーザー権限の競合プロセスに対する完全な耐性は保証しない。

## 15. 12〜14 章の検証と残課題への対応（2026-12-28、Claude）

基準は `29d533cb`。12・13 章の変更を読み直して試験と実際のブラウザで確かめ、14 章の残課題を順に閉じた。
12〜14 章の記述と違うところは、この章が新しい。

### 15.1 12・13 章の変更に見つかった問題

| 変更 | 問題 | 直した内容 |
|---|---|---|
| P2-09 変換の待ちに 5 秒の上限 | 上限の後に変換を確定すると二重に入る。Chromium の IME の操作で再現（Enter の後に 7 秒かけて「会議」と打つと「かい会議」）。終わりの通知が届かないまま普通のキーを打つと、文字が隠し欄に残った | 時間では打ち切らない。変換の終わりは、終わりの通知・変換でないキー・フォーカスの移動・画面の破棄で判断する（`heldOperation.ts` の `Composition`）。画面から外れた欄からは何も入れない |
| P1-04 終了要求の再入を無視 | 入力の確定が返らないと、その後の終了の要求がすべて無視され、ウィンドウを閉じられない | 確定を待つのは 5 秒まで。過ぎたら入れられなかったと知らせ、次の要求で破棄を確認する |
| P1-01・P1-02 退避に `persist_noclobber` | 上書きしない名前の変更に対応しない保存先では、片付けが必ず失敗する。退避の途中で強制終了すると、退避したファイルを次に見つけられない | 自分だけが作った空のフォルダへの移動なので、普通の名前の変更にした。退避先の名前に Job の番号を入れ、次の片付けで続きを行う。フォルダは空のときだけ消す |
| P2-10 AAC の途中の失敗 | 「既に N フレーム書き込みました」という文が利用者に出る | 続き・仕上げを断る動きは残し、文は元の理由だけにした |
| 13 章 残ったら一覧から外さない | 断る理由だけで、次に何をすればよいか分からない。呼ばれない通知の処理が残った | 残ったファイルの場所と「そのファイルを消すか移すと、この処理を一覧から外せます。」を示す。不要な処理は消した |

### 15.2 残課題の結果

| ID | 結果 | 根拠 |
|---|---|---|
| P1-BATCH-01・QA-01 | 完了 | `app-core/tests/batch.rs`「一時成果物が残る間は確かめられない_job_を一覧から外さない」（Gone・Kept・Failed） |
| P1-BATCH-02 | 完了 | `batch/src/staging.rs` の各地点での中断の試験。自分のもの・ほかのファイル・元の名前が再び埋まった場合とも、失わず、次の片付けで続く |
| P1-AAC-01 | 自動試験まで完了 | Windows の CI で本物の Media Foundation を使い、2 つ目のまとまりの失敗を注入する。書き出し側は、失敗したら一時ファイルを消し、前のファイルを残すことを試す |
| P1-CORE-01 | 不具合 2 件を修正 | 2^53 を超える時刻の .vdoc は開けても画面へ正しく渡せなかったので、理由を付けて断る。保存履歴の番号が最大値だと異常終了したので、上限で止める。文書の数の項目すべてと、21 種の操作の位置に極端な値を入れる試験を追加 |
| P1-CORE-02 | 問題なし | 同時に開く数の上限・取り消し・遅れた結果の破棄は既存の試験で確認。返らない「開く」があっても終了できる試験を追加 |
| P1-CORE-03 | 問題なし | 保持数・時間切れは既存の試験で確認。前のエンジンの遅れた報告が今の認識に入らない試験を追加 |
| P2-BATCH-01 | 完了 | 0.2.0（`dbdf354`）のコードで作った 12 状態の DB を、旧・新・旧・新と新・旧・新・旧の両方で往復し、Job の消失・誤った状態が無いことを確認。表の形を固定した試験を追加。限界: 0.2.0 が残した印の無い一時ファイルは、自動では消さずに知らせる |
| P2-BATCH-02・03 | 守る範囲を明記（15.3） | |
| P2-UI-01・P2-EDIT-01 | Chromium では完了 | 7 秒の変換・変換中の移動・終わりの通知の欠落・全文を選んだ変換の 4 場面。WebView2・WebKitGTK と実際の日本語入力は未確認 |
| P2-AAC-02 | 完了 | 1.0 を 32,768 として丸め、範囲の外と ±∞ は端の値、NaN は 0（`pcm16`） |
| P2-EXPORT-01 | 完了 | 毎回違う名前で新しく作り、自分のものだけ消す（`app-core/src/replacing.rs`）。設定と声紋のバックアップも `<名前>.tmp` という固定の名前で、同じ名前の利用者のファイルを上書きし得たため、同じ処理にそろえた |
| P2-OBS-01 | 不具合 1 件を修正 | 診断ログは「辞書の中身は書かない」と決めていたのに、断った理由の文から用語・読みが入った。「」の中を伏せる（用語・話者名・文書名）。失敗を調べるのに要るファイルの場所は残る。ログは PC の外へ送らない |
| PERF-01〜05 | Linux での基準を記録 | `docs/performance.md`。測っていない条件もそこに書いた |
| QA-02〜06 | 実機が要る（15.4） | |

### 15.3 一括処理の片付けで守る範囲

- 守る: 一時成果物と同じ名前に、利用者やほかのアプリが別のファイルを置いた場合。確かめた直後の置き換えと、途中の強制終了を含む。
- Unix の退避フォルダは本人だけが入れる（0700）。Windows は出力先のフォルダのアクセス権を引き継ぐので、共有フォルダに書ける人は退避フォルダにも書ける。
- 守らない: 同じ利用者の権限で、わざと妨げるプログラム。そのプログラムは出力先のファイルを直接消せるので、ここだけ守っても意味が無い。
- 書き出しの途中で強制終了すると、書き出し先に `.vdoc-write-<乱数>.tmp` が残ることがある。利用者のフォルダを自動で探して消すことはしない。

### 15.4 残るもの

実機が要る: 日本語入力（WebView2・WebKitGTK）、Windows での AAC の再生、共有フォルダ・空き容量不足・別の利用者のアクセス権、機器の抜き差し、録音から一括処理の再開までの通し、Windows での性能。

変えないと判断したもの（再検討した結果）:

- P2-02（状態を `error` の有無で表す）: 列を分けると 0.2.0 が知らない状態になる。今の形は往復の試験で正しく扱えている。
- P2-04（Windows の入力のファイル番号）: 入力は大きさ・日時・内容で確かめており、番号を足しても誤りは減らない。
- 編集ごとの再計算: 1 万発話で p95 6 ms。作り直すと表示がずれる危険のほうが大きい。
- 先行文書の P2-12（配送待ちの上限が概算）・P3-01（製品のコードで使っていない記録）・P3-03（Undo のメモリの見積もりが多め）: 先行文書の 12 章の判断のまま。
- `done > total`: `total` は見積もりなので、超えても誤りではない。

## 16. `af61571` へのレビューの対応（2026-12-28、Claude）

| 指摘 | 判定 | 対応 |
|---|---|---|
| P1-01 終了処理の上限の後に確定処理が残る | 正しい | 上限を過ぎた処理が終わるまで、次の処理を始めない。終わったら、その後に打った文字のためにもう一度入れてから閉じる。終わらないままなら、始めずに破棄を確かめる。遅れて終わっても、知らせや終了は起きない。途中で止めることはしない（文書に入るのは打った文字そのもので、入って困らない） |
| P1-02 変換の出来事の順序 | 正しい。文字が失われる不具合を確認 | フォーカスの移動が終わりの通知より先に届くか、通知が届かないと、発話をまたぐ選択へ打った文字が捨てられた（Chromium で順序を作って再現）。移動のときも、そのときの文字を入れる。出来事の扱いを `proxyEvents` に分け、9 通りの順序で 1 度だけ入ることを試す。Chromium で 5 場面も確認 |
| P2-01 一時ファイルを開き直す | 正しい | 作ったときに開いたファイルへそのまま書く。Windows の AAC は場所にしか書けないため、全形式とも、書き終えた後に同じファイルかを番号で確かめ、違えば置き換えず、消しもしない。確かめてから名前を変えるまでのごく短い間は残る（15.3 の守らない範囲） |
| P2-02 片付けの後の知らせ | 一部正しい | 退避したファイルと元の名前のファイルの両方が残ると、片方しか知らせていなかったので、すべての場所を示す。成果物の検証に失敗したときの残りも知らせる。読めない退避フォルダは以前から知らせており、試験を足した。空のフォルダだけ消せなかったときは、失うものが無いので知らせない |
| P2-03 異常終了のログ | 正しい | 組み立てた文面は書かない（文字列の区切りの誤りでは、標準ライブラリの文面に本文が入る）。場所・スレッド・コードに書かれた固定の文面だけを残す。伏せる処理は、ログへ書くすべての経路が通る所へ移し、「」に加えて `"` と `` ` `` の中も伏せる |

極端な値の .vdoc は、開けたものを保存し、もう一度開いて同じ文書になるところまで試験に含めた。その後の編集は、極端な位置の操作の試験（15 章）で確かめている。
実機でしか確かめられない項目は 15.4 のまま。


## 17. P0〜P2 残課題の再投入（2026-12-29、GPT）

基準 HEAD: `d31e1a42e13c85160fed6d0b9fcc3e5c6a39a9ad`。

### 17.1 今回修正した項目

| 優先度 | 項目 | 修正 | 検証 |
|---|---|---|---|
| P0 | Rust CI の fmt 停止 | `crates/app-core/src/replacing.rs` の `Temp::beside` の戻り値を rustfmt 形式に整形 | CI #1569 で Windows / Ubuntu の fmt を再実行中。完了結果待ち |
| P1 | 終了処理のタイムアウトが待ち時間で減る | `closeFlow.ts` で先行する未完了 commit の完了後に新しい commit のタイムアウトを開始するよう修正 | `closeFlow.test.ts` に、先行処理の完了待ちが 4.5 秒かかっても次の処理に全 5 秒を与える回帰テストを追加。CI 結果待ち |

### 17.2 CI の状態

- 直前の CI #1566 は Windows / Ubuntu とも `cargo fmt --all --check` のみで失敗。Clippy と Rust workspace tests は未実行。
- 修正後の CI #1569: https://github.com/cocomohacomo/desktop-asr-app/actions/runs/52321194538
- 2026-12-29 の確認時点では frontend の typecheck は成功、frontend test は実行中、Rust 両ジョブは toolchain/cache 準備中。fmt・Clippy・Rust tests の結果はまだ確定していない。
- CI が完了するまでは P0 の完了、P1 の回帰テスト通過を宣言しない。

### 17.3 P0〜P2 の未完了境界

以下は実装だけで完了扱いにできない。実機・対象環境での証跡が必要であり、未実施のまま PASS にしない。

- Windows WebView2 と対象 IME の composition event 順序、遅延 compositionend、blur/unmount の実機受入れ。
- macOS/Linux の対象 WebView（WebKitGTK を含む）と日本語 IME の実機受入れ。
- Windows Media Foundation の AAC 複数ブロック実エンコード、生成ファイルの再生、Finalize 失敗時の既存出力保持。
- PulseAudio/PipeWire と Windows の録音デバイス切断・再接続・既定デバイス変更。
- NTFS、外部ドライブ、SMB、アクセス権拒否、容量不足、切断時の保存・退避・回復。
- クリーン環境での録音 → ASR → 保存 → 再起動 → Batch 回復の通し試験。
- 対象 Windows PC での長時間録音・ASR・文書編集・一括処理の RSS、CPU、遅延測定。Linux の既存ベンチマーク値を Windows の受入れ値に読み替えない。

上記の実機検証はこのリポジトリの CI ランナーだけでは代替できない。実施環境・OS/WebView/IME/デバイス・入力 fixture・ログ・結果を記録してから完了に変更する。

### 17.4 マージ判定

今回の変更は作業ブランチにコミット済み。マージは行っていない。CI #1569 の全ジョブが成功し、さらに 17.3 の実機項目が実施されるまでは、P0〜P2 全完了またはリリース可能とは判定しない。

## 18. 実機検証以外の P0〜P2 残課題の再監査（2026-12-29）

対象ブランチ: `claude/project-thread-939xlg`  
監査基準: 前回記録の `9846c2294aeffdf3233921a8414fb562e5c80374` と現行ブランチの実装ファイル。  
この節は旧節の未更新な記述より新しい。旧節は監査履歴として残し、現状判定は本節を正とする。

### 18.1 非実機項目の再判定

| 項目 | 現行コードでの確認 | 判定 |
|---|---|---|
| P0 Rust fmt / Frontend typecheck・test・build | CI #1569 で Ubuntu/Windows fmt、Ubuntu Clippy/Rust tests、Frontend 全工程成功 | 完了 |
| P0 Windows Clippy | CI #1569 Windows Clippy 成功 | 完了 |
| P0 Windows Rust workspace tests | CI #1569 で実行中。終了結果未取得 | CI待ち |
| P1 staging の所有権不明ファイル保護 | `crates/batch/src/staging.rs` は `staging_id` と現在のファイル印を照合し、不一致・不明なら保持。専用workspaceへ退避し、再照合してから削除。Actor の Unconfirmed 破棄も削除結果を確認してからDBレコードを削除 | コード・自動テスト完了 |
| P1/P2 staging 同名差替え・同一内容・symlink・中断回復 | `crates/batch/src/staging.rs` の差替え・回復テスト群でカバー | 自動テスト完了 |
| P1 VDoc Span の整数境界 | `crates/vdoc/src/convert.rs` の `checked_add` と範囲検査でオーバーフローを拒否 | コード・自動テスト完了 |
| P1 Project Open worker 上限・古い結果 | `project_io.rs` の `MAX_OPEN_WORKERS = 4`、世代番号、キャンセル、待機要求の管理を確認 | コード・自動テスト完了 |
| P1 ASR Engine 同時保持上限 | `asr-adapter/src/live.rs` の前エンジン待機期限と上限超過時の新規生成拒否を確認 | コード・自動テスト完了 |
| P1 close commit timeout | 先行commit完了後に新しい期限を開始する実装と、4.5秒先行待ち後も5秒を与える回帰テストを確認 | コード・Frontend CI完了 |
| P1 IMEイベント順序の自動検証 | `heldOperation.ts` の Composition/proxyEvents とイベント順序回帰テストを確認 | 自動テスト完了。WebView実機のみ別管理 |
| P1 AAC分割・PCM境界 | `aac-encoder/src/lib.rs` のフレーム分割・端数拒否・NaN/無限値/整数全域テストを確認 | 共通ロジック自動テスト完了。Media Foundation実機は別管理 |
| P2 DB旧版互換 | `batch/db.rs` は新しいDB版を拒否し、旧DBへの nullable staging_id 追加をトランザクションで実施。旧DB列欠落テストあり。旧版との往復試験は15.2に記録 | 自動検証済み |
| P2 Unconfirmed破棄の順序 | Actor は staging を先に安全に片付け、残存・失敗時はJob記録を保持。削除成功後のみDBから削除 | コード・自動テスト完了 |
| P2 Windows入力ファイルID | 入力同一性はサイズ・更新日時・内容指紋を照合。Windowsの入力file_idは作成日時で補助的に扱い、単独の所有権証明には使わない。staging所有権stampはWindowsのVolume Serial/File Indexを使用 | 設計上の判断を維持。旧15.4の説明を参照 |
| P2 Export atomic replacement | `app-core/src/replacing.rs` で開いた一時ファイルの識別を保持し、置換差替え時は既存ファイルを保護 | コード・自動テスト完了 |
| P2 ログ機微情報 | panic hookを含むログ経路で生のpanic payloadを出さず、サニタイズ済みの固定情報を記録する変更を確認 | コード対応済み。実運用ログの実機監査は別管理 |
| P2 性能・メモリ | Linuxベンチマークと測定条件・未測定条件を `docs/performance.md` に記録。対象Windows端末の性能値を推定で補わない | 文書・測定可能なCI側は完了。対象端末測定は実機ゲート |

### 18.2 実機以外の残作業

コード・単体/統合テスト・設計判断・既知の非実機ドキュメント項目について、現行HEADで確認できる未着手P0/P1/P2項目は見つからなかった。旧節のP1/P2候補のうち、現行コードで既に解消された項目、またはテストと根拠を伴って採用しない判断をした項目を上表に反映した。

唯一の未確定項目は **CI #1569 Windows Rust workspace tests の終了結果** であり、コード残課題ではなくCI完了待ちである。Windows job全体が成功するまで「非実機項目すべてのCI検証完了」とは宣言しない。

CI #1569: https://github.com/cocomohacomo/desktop-asr-app/actions/runs/52321194538

### 18.3 完了境界

- 非実機のコード修正・自動テスト・設計判断・レビュー台帳更新: 現行コードで完了を確認。
- CI: Frontend、Ubuntu Rust、Windows fmt/Clippy は成功。Windows Rust tests は実行中のため最終確認待ち。
- 実機検証: 17.3および15.4に記載した項目を引き続き未完了として管理する。
- マージ: 実施していない。

## 19. Windows CI失敗の原因修正（2026-12-29）

CI #1569 の Windows Rust tests は 229 passed / 1 failed。失敗は `actor::audio_export::tests::書けたら置き換え一時ファイルを残さない` で、Media Foundation が一時ファイルを開く際に HRESULT `0x80070020`（共有違反）を返していた。

原因箇所は `crates/app-core/src/replacing.rs` の Windows `observe()`。一時ファイルの識別用ハンドルを `FILE_READ_ATTRIBUTES` で開く際、共有モードを明示していなかったため、AAC (Media Foundation) の同一ファイル再オープンを妨げる可能性があった。

修正コミット: `b8a4f2dccc995b4c3e65a713e19a18d7775545e9`

- 識別用ハンドルは `FILE_READ_ATTRIBUTES` のみを要求する。
- `FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE` を明示し、Media Foundation の書き込みハンドルと共存させる。
- 一時ファイルの識別ハンドルは保持し、既存の所有権検証・安全な片付けの仕組みは維持する。

**検証状態:** 修正コミットのGitHub Actions run/statusは確認時点でまだ返っていない。したがって修正後のWindowsテスト成功は未確認。修正後の同一HEADでWindows/Ubuntu Rust tests、Clippy、fmt、Frontend CIの再実行が必要。CIが成功するまで非実機項目のCI完了とはしない。

## 20. 17〜19 章の変更の検証と、残っていた軽い所見 2 件（2026-12-29、Claude）

### 20.1 `26c9d8a0` より後の変更（`1721a0aa` まで）

| 変更 | 判定 | 対応 |
|---|---|---|
| 新しい確定に全 5 秒を与える | 正しい | そのまま |
| 確定の処理が返るまで終了確認を出さない | 後戻り | 返らないとウィンドウを閉じられなくなる（15.1 で直した不具合と同じ）。2 度目の要求で、失うことを示して確かめる動きに戻した。遅れて入っても、失う文字は増えない |
| 書き込み用のハンドルを持ち続ける | 後戻り | これが Windows の AAC の書き出しの失敗（0x80070020）の原因。書き込みで開いている相手がいると Media Foundation は開けない。19 章の共有モードの指定は Rust の既定と同じで効果が無く、`b8a4f2dc` の CI も同じ所で失敗した。残すのは属性を読むだけのハンドルにし、大きさもそこから読む |
| 番号を確かめられない保存先では自分のものとみなさない | 一部採用 | 消さないのは正しい。同じ条件で保存も断っていたため、その保存先では設定も書き出しも保存できなくなる。保存は通す |
| 標準の異常終了の処理を呼ばない | 正しい | そのまま（標準エラーにも本文を出さない） |

### 20.2 軽い所見

| 所見 | 対応 |
|---|---|
| 裏の再認識の結果が届くと「やり直す」が消えることがある | 結果は利用者の操作ではないので、やり直しを残す。同じ発話を変えるやり直しは、新しい結果から始まるように付け替える。やり直した後の姿は変わらない |
| 範囲を選んだ Shift+Enter の結合を戻すのに 2 回かかることがある | 発話とチャンクの結合を 1 つの操作にした（契約 0.59.0 の `joinChunks`）。再認識の結果も含めて 1 回で戻る。再認識するのは結合した発話だけで、同じチャンクのほかの発話の文字は変えない |

## 21. `daab8620` より後の変更の引き継ぎ（2026-12-29、Claude）

### 21.1 変更の判定

20 章の `daab8620` の CI は、Windows の AAC の書き出しも含めてすべて合格していた。その後の 8 コミット（`95172ea5` まで）は、CI #1572〜#1579 がすべて失敗している。

| 変更 | 判定 | 対応 |
|---|---|---|
| 一時ファイルを、ハンドルを持たずに作成日時（Windows）で見分ける | 後戻り | Windows は、消してすぐ同じ名前で作ったファイルに前の作成日時を引き継ぐ。このため、置き換わったファイルを自分のものとみなし、公開したり消したりする。20 章の方式（属性を読むだけのハンドルを残し、ファイルの番号で見分ける）に戻した |
| ハンドルを残すと Media Foundation が開けない | 当たらない | 妨げるのは書き込みで開いたハンドルで、属性を読むだけのものは共有の検査を受けない。ハンドルを残したまま、ほかを締め出して（共有なしで）開いて書ける試験を Windows に足した。置換の検知と AAC の書き出しが、同じ仕組みで両立する |
| `identity()` の Clippy の警告 | 解消 | 上の方式に戻したので、この関数は無い |
| 話者の重複排除を `HashSet` にする | 後戻り | 発話ごとに数え直すため、同じ話者の発話が 2 つあるチャンクを「複数の話者」とした（既存の試験も失敗）。話者は数人なので速くもならず、1 万発話の要約は 1.0 から 2.4 ミリ秒に遅くなった。元に戻した |
| .vdoc を開くときの変換で、読んだデータを順に手放す | 正しい | 残した。断る条件と順序は同じ。10 万発話の最大メモリは前後とも 370 MB、時間も同じで、効果は測れなかった |

### 21.2 残課題

コードと自動試験で閉じられる P0〜P2 は残っていない。20.2 の軽い所見 2 件も直してある。残るのは 15.4・17.3 の実機の項目だけ。
