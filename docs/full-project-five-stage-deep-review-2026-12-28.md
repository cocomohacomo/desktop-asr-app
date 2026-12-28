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
