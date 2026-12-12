> **2026-12-13 更新: 実装状況**
>
> 本文は2026-12-12時点の設計調査・着手記録であり、以下の「現状」「未実装」「次に着手する」記述は当時のスナップショットです。後続PRで実装が進んだため、現在の状態は次のとおりです。
>
> - PR #45/#46: Journal instance IDとIDに束縛したAppliedCursorを実装。
> - PR #48: Coreのジャーナルイベント適用とProjectSnapshot内の適用カーソル保存を実装。
> - PR #49: stale generationの再生拒否を実装。
> - PR #51: Actor配送前の意味イベントの耐久ジャーナル追記を実装。
> - PR #52: Actorのジャーナルreceipt連携、Core適用、適用済みカーソル連動、認識終了・キャンセル時のdrain、保存中スナップショットとのカーソル巻き戻り防止を実装。Linux/Windows/Frontend CI成功。
>
> **依然として未完了:** プロセス再起動後の所有Project/Job特定と未適用レコードの自動復旧、Core状態の耐久保存とジャーナルカーソル間のクラッシュ境界を通したExactly-once保証、APR-02-CのRAM上限・耐久オーバーフロー、クラッシュ/ディスク障害注入試験。したがって、本書やPR #52をもってAPR-02全体の完了・Exactly-once保証済みとは扱いません。
>
> 以下の本文は当時の設計根拠を残すために保存し、実装済み事項と未完了事項の判定は上記更新および最新の docs/apr-02-lossless-event-queue-implementation-plan.md を優先します。
>
> ---
>
# APR-02-B Core適用冪等性 実装設計・着手記録

作成日: 2026-12-12
基準 main: `6ed5f0b5b6bc87c4b71e0498a452b63ba1a8f594`

## 1. 目的

耐久イベントジャーナルと適用カーソルを、Coreの文書変更に安全に接続する前提を確立する。クラッシュ後に同じFinalを再生しても、Chunk/Segmentの二重生成、話者の二重作成、本文の重複追加を発生させない。

この作業は、単にメモリ上のHashSetでイベントを重複排除することでは完了しない。再起動をまたぐ永続的な識別と、文書状態との整合が必要である。

## 2. 現状コードから確認した事実

- `asr_adapter::DurableEventJournal` はジャーナル内連番、engine generation、stream identity、AsrEvent DTO、CRC32Cを保持する。
- `AppliedCursor` は別ファイルに連番を追記し、連続更新・CRC・OSロック・sync_dataを実装済み。
- ジャーナルの `next_record_after` はカーソル位置までの記録も検証しながら読み飛ばす。
- `Core::apply_delivery` のFinal経路は `apply_final` で新しいChunkId/SegmentIdを生成して文書末尾へ追加する。イベント同一性による重複判定は存在しない。
- Actorは `Message::Asr` を受け取ると `engine_delivery` を呼び、戻り値のCoreEventを配信する。現状のASR配送はメモリ上のActor mailbox経路であり、耐久ジャーナルを通らない。
- プロジェクト保存は `ProjectSnapshot` を作成して別スレッドで `vdoc::save` し、原子的に置き換える。保存中に届いたFinalは保存スナップショットに含まれず、次回保存対象となる。
- 編集復旧ジャーナルは定期的なProjectSnapshotであり、ASRイベント適用カーソルとの同一トランザクションではない。

## 3. 必須のイベント識別子

将来の適用APIでは、イベントを少なくとも次の組で一意に識別する。

`EventIdentity = (journal_instance_id, journal_sequence)`

ジャーナルのファイルパスだけを識別子にしてはならない。ファイルの置換・再作成・コピー・別セッションとの混同があるためである。journal_instance_idはジャーナル作成時に一度生成し、ヘッダーまたはmanifestに耐久化し、全レコードとカーソルが同じIDを参照する形式を検討する。

既存の `(generation, stream, AsrEvent.seq)` は診断・順序検証用に保持するが、エンジン再生成やstream再利用をまたぐ唯一の永続IDとしては扱わない。

## 4. トランザクション境界の要件

以下の順序ではExactly-onceにならない。

1. Coreの文書を更新
2. Coreの文書を永続化
3. AppliedCursorを進める

2と3の間でクラッシュすると再生時に同じFinalが再適用される。

逆順も不可。カーソルを先に進めてから文書を永続化すると、間のクラッシュでイベントを失う。

従って、次のいずれかを実装する必要がある。

### 案A: 文書状態と適用済みイベントIDを同じProjectSnapshot/Revisionへ格納

- 文書更新と適用済みイベントID集合または連続適用位置を、同じ `.vdoc` 保存トランザクションに含める。
- 起動時に読み込んだProjectSnapshotから適用済みIDを復元する。
- 再生イベントのIDが保存済みならCore変更を行わず、未保存なら文書とIDを同じSnapshotへ反映する。
- IDメタデータはプロジェクト・ジャーナルインスタンスを検証し、他プロジェクトへの誤適用を拒否する。
- 保存前のクラッシュでは、未保存Finalをジャーナルから再生する。保存後のクラッシュでは、Snapshot内のIDで二重適用を防ぐ。

### 案B: ASRイベント適用専用のTransactional Inbox

- 文書状態とInboxを単一DBトランザクションで更新できる場合のみ採用する。
- 現在の `.vdoc` ファイル置換と別ファイルのcursor追記は単一トランザクションではないため、単にファイルを2つ増やすだけでは解決しない。
- Inboxと文書が同じ原子的な保存単位に入ることを証明する。

## 5. 実装順序

1. `vdoc` のProjectSnapshot/ProjectMeta/Revisionの拡張方法、未知フィールド互換性、保存・復旧・履歴復元の意味を調査する。
2. journal_instance_idとEventIdentityの生成・永続化・検証契約を確定する。
3. ProjectSnapshotへ適用済み位置を含める場合の後方互換性と既存プロジェクト互換性テストを追加する。
4. Coreに `apply_journal_record(identity, record)` 相当の単一入口を設け、同一ID再適用を無変更で返す。
5. Core変更とidentity更新が同じProjectSnapshotとして永続化されることを確認する。
6. cursorはSnapshotの耐久化確認後に進める。cursor更新失敗時は再起動後のidentity照合で安全に再試行できることを確認する。
7. crash pointを各境界に設け、再起動後に文書が0回または1回だけ適用された状態へ収束することを確認する。
8. その後に限りEventPump/Actor接続とAPR-02-Cのdurable overflowへ進む。

## 6. 禁止事項

- Core内だけのHashSet/HashMapを永続冪等性の代替として扱わない。
- `AsrEvent.seq` 単独をプロジェクトをまたぐ一意IDにしない。
- cursorをCore永続化より先に進めない。
- ジャーナルをActorへ接続する前に、既存のメモリ経路を落とす・bounded化する・Finalを破棄する変更をしない。
- `ProjectSnapshot` と適用済みIDを別々に保存して、Exactly-onceと主張しない。
- 現行のASR通常経路はまだdurable journalを通っていない。今回の設計調査だけで耐久キュー統合済みと報告しない。

## 7. 完了条件

- ジャーナルIDとイベントIDが再起動後も一意で検証可能。
- 同じFinalを何度再生してもChunk/Segment/話者/本文の変更が1回を超えない。
- 文書Snapshotと適用済みIDが同じ耐久コミットに含まれる。
- Core保存後・cursor更新前のクラッシュで二重適用されない。
- cursor更新後に文書状態が欠けるクラッシュ順序が存在しない。
- 既存 `.vdoc` の読み書き互換性が維持される。
- Linux/Windows CIが通過する。
- 実機・IME・音声デバイス検証は別紙 `docs/cursor-real-device-verification-plan.md` に従い、Cursor側で後日実施する。

## 8. 現時点の着手判定

ソース確認により、CoreのFinal適用は新規IDを生成して末尾追加するため、現在のままジャーナル再生へ接続すると重複適用することが分かった。また、ProjectSnapshotとAppliedCursorの間にはトランザクションがない。

したがって、次のコード変更は `vdoc` の永続Snapshotに適用済みイベントIDを含める設計の調査・実装から開始する。EventPump/Actorへの接続はこの契約が成立するまで行わない。
