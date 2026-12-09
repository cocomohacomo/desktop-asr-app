# GPT指摘事項 R22〜R30 修正実装記録

- 対象基準: `main` / `187edaabeadc6c1a4ecf0a77a1b61a76b39af055`
- 実装ブランチ: `refactor/gpt-r22-r30-hardening`
- 状態: R22/R23/R24の確認済みP0項目を実装。その他の領域は未完了項目として維持する。
- 関連する全体検証計画: PR #15 `docs/gpt-review-verification-r22-r30.md`

## 1. 今回実装した修正

### R22: 編集ジャーナルのファイル置換

対象: `crates/app-core/src/edit_journal.rs`

- 一時ファイルを保存先と同じディレクトリに `create_new` で確保し、同時実行や異常終了後の残存tempとの衝突を避ける。
- コピー完了後に一時ファイルを `sync_all` してから置換する。
- 既存のバックアップ/メタデータを先に削除する処理を廃止し、プラットフォームのrename置換プリミティブを使用する。
- Unixの親ディレクトリsync失敗を無視せず、保存エラーとして返す。
- コピー失敗時に既存ターゲットが維持される回帰テストを追加。

注意: Windowsのディレクトリsyncは標準ライブラリの移植可能なAPIでは提供されないため、同OSではファイルsyncとrenameの保証範囲を使用する。Windows CIで既存ターゲット置換テストを確認する。

### R23: 録音退避ジャーナルの重複区間照合

対象: `crates/audio/src/journal.rs`

- 退避ジャーナルを再統合する際、既にmainに存在する重複フレームを位置・フレーム数だけでskipしない。
- mainジャーナルをブロック単位で読み、重複PCMの各f32ビット表現を照合する。
- 一致しない重複区間は統合を拒否し、退避元ファイルを保持する。
- 比較カーソルは既存の永続化境界までしか進めず、同一merge内で追加したデータを誤って既存データと見なさない。
- 不一致ケースと、既存prefix + 複数ブロックのsuffixを持つケースのテストを追加。

メモリ使用は既存ジャーナルの1ブロック分に限定し、録音全体をVecへ読み込まない。

### R24: EventPumpのpanic隔離

対象: `crates/events/src/pump.rs`

- イベントhandlerのpanicだけでなく、panic通知callback `on_panic` 自身のpanicも `catch_unwind` で隔離する。
- 診断callbackがpanicしても配送Workerを継続し、後続イベントを処理する。
- handlerと通知callbackが両方panicした場合もpending件数が0へ戻るテストを追加。

## 2. CI投入前レビュー結果

- [x] 変更対象をR22/R23/R24の確認済みP0に限定
- [x] 一時ファイルは同一ディレクトリ・排他的作成
- [x] 既存ターゲットを置換前に削除しない
- [x] 録音重複照合はブロック単位で実施
- [x] 重複不一致時にmain/退避元を破壊しない
- [x] panic callbackのpanicを配送ループ外へ漏らさない
- [x] 追加テストの所有権・終了後pending確認をレビュー
- [ ] Rustfmt/Clippy/テスト実行（PR CIで確認）
- [ ] Windowsのrename置換動作をCIで確認
- [ ] CI成功後の最終差分レビューとmainマージ

## 3. 未完了項目

以下は今回のP0修正に含めていない。別作業単位で実装・検証する。

- R22: DBバックアップ復元のrename/sidecar/rollback故障注入、世代prune境界テスト。
- R23: `.gaps` と復旧済み音声のSample Position相互整合性、複数退避ファイル競合、破損prefix診断。
- R24: 複数プロセスlock競合、Actor Shutdown/Recorder停止、Player Drop/send、unsubscribe配送競合、Worker panic後のjoin/resource release。
- R25: Engine Call command滞留上限、Final配送キューの有限メモリ化と非ブロッキングFFI callbackの両立。Final欠落を許す単純なbounded queue化は禁止。
- R26: DBバックアップのストリーミングSealer設計、ASR buffer先頭drainのベンチマーク、vdoc履歴blobとピークRSS計測。
- R27: Actor上の同期I/O棚卸し、project/audio openのWorker化、Job/Generationによる古い結果破棄。
- R28: ChunkList派生データmemo化、大規模Transcript/IME/選択/Undo回帰試験、仮想化の適否計測。
- R29: 既存DomainErrorを維持したcrate横断エラー分類、ログ相関情報、機微情報非記録テスト。
- R30: Fake Storage/Clock/Sealer/Recorder/ASR/EventSinkとproperty-based/fault-injection統合基盤。

## 4. 合格条件

今回のPRは、Linux Rust、Windows Rust、FrontendのCI成功、追加回帰テスト成功、差分再レビュー完了を確認した場合のみマージする。CI未実行・実機未確認の事項は成功扱いしない。
