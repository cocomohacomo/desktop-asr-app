//! UI → コアのコマンド（§4.4）。
//!
//! 戻り値は受理/拒否のみ。状態の変化は `CoreEvent` で届く（UIが結果データを組み立てない）。
//! 文書を変えるコマンドは `baseDocRevision` を持ち、手元の版が古ければ `StaleRevision` で拒否される。
//!
//! バッチ・復旧・設定・話者管理・Chunk境界のコマンドは、該当フェーズで追加する。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::common::{Id16, SamplePos};
use crate::document::SampleSpan;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
pub enum Command {
    // ---- 文書
    /// 再同期。`DocumentSnapshot` が届く。
    GetDocumentSnapshot,
    /// 未確定編集の確定（Enter）。`ops` を順に適用し、全体で1つのUndo単位とする。
    /// 各操作の位置は直前の操作を適用した後の文書上の位置。
    #[serde(rename_all = "camelCase")]
    CommitSegmentEdit {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        ops: Vec<TextOp>,
    },
    /// 本文内の置換（検索の「すべて置換」）。離れた発話の置き換え・削除をまとめて 1 回の Undo にする。
    /// 各操作は 1 つの発話の中の範囲（`replace` か `delete`。`insert` と発話をまたぐ範囲は
    /// `InvariantViolation`）。位置は直前の操作を適用した後の文書上の位置（発話の中では後ろから送る）。
    /// 再認識中の発話は `Locked`。
    #[serde(rename_all = "camelCase")]
    ReplaceInSegments {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        ops: Vec<TextOp>,
    },
    /// 発話の確認済みの印をまとめて付ける・外す（校正の進み具合）。本文・時刻・話者は変えない。
    /// Undo の対象。知らない発話なら `InvariantViolation`、再認識中なら `Locked`。
    #[serde(rename_all = "camelCase")]
    SetSegmentsReviewed {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        segment_ids: Vec<Id16>,
        reviewed: bool,
    },
    /// 発話の見出し（その発話の前に置く区切り）とメモを設定する。空・`null` は外す。
    /// 見出しは改行なし 120 文字まで、メモは 2000 文字まで（超えたら `InvalidSetting`）。Undo の対象。
    #[serde(rename_all = "camelCase")]
    SetSegmentNote {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        segment_id: Id16,
        heading: Option<String>,
        note: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    SplitSegment {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        at: TextPos,
    },
    /// 鳴らしている位置 `at` で分ける（ADR-0002 I-27）。発話の途中なら、時刻がいちばん近い文字の前で
    /// `SplitSegment` と同じように発話と Chunk を分ける。発話の間なら Chunk だけを分ける。
    /// 両側に文字が残らない位置なら `SplitAtEdge`。1 つの Undo 単位。
    #[serde(rename_all = "camelCase")]
    SplitAt {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        at: SamplePos,
    },
    /// キャレット位置で段落を区切る（Enter）。発話の途中なら分割し、後ろの発話から新しい段落にする。
    /// 発話の先頭（offset 0）なら分割せず、その発話から新しい段落にする。1 つの Undo 単位。
    /// 時刻が無く分割できない位置では、発話を分けずに `SegmentView.paragraphStarts` へ加える。
    /// `speakers` があれば、段落の印の代わりに前後の話者を変えて段落を分ける（Shift+Enter）。
    /// このときの分割できない位置の扱いは `SplitSegment` と同じ。
    #[serde(rename_all = "camelCase")]
    BreakParagraph {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        at: TextPos,
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        speakers: Option<BreakSpeakers>,
    },
    /// 段落（`segmentIds`、文書順）を前の段落へつなげる（段落の先頭の Backspace・末尾の Delete）。
    /// 先頭の発話の段落の印を外し、全体の話者を `speakerId` にする。つなぎ目の両側が別の Chunk なら、
    /// 両側の発話と Chunk を間の無音ごと 1 つにし、裏で再認識する（手で直した・確認済みの文字は残し、
    /// `Notice` `editedTextKept` で文書ごとに 1 回知らせる）。結果も含めて 1 つの Undo 単位。
    #[serde(rename_all = "camelCase")]
    JoinParagraph {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        segment_ids: Vec<Id16>,
        speaker_id: Option<Id16>,
    },
    /// 続く発話を 1 つに結合する。`joinChunks` なら、Chunk の境目が残るときは Chunk も間の無音ごと
    /// 1 つにし、裏で再認識する（分割で作った境目は、発話の結合だけで元に戻るので再認識しない）。
    /// 結果も含めて 1 つの Undo 単位。
    #[serde(rename_all = "camelCase")]
    MergeSegments {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        segment_ids: Vec<Id16>,
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        join_chunks: Option<bool>,
    },
    /// 発話 `segmentId` と文書順で次の発話との境界（前の終わり・後の始まり）を `to` へ動かす
    /// （W1-3）。本文・文字時刻・話者・ID は変えない。Undo の対象。
    /// 次の発話が無い・時間が重なる・別の Chunk で始まるなら `SegmentsNotAdjacent`、
    /// 範囲の外・文字時刻と矛盾する・発話ごとの時刻が無いなら `NoValidTime`、再認識中なら `Locked`。
    #[serde(rename_all = "camelCase")]
    MoveSegmentBoundary {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        segment_id: Id16,
        to: SamplePos,
    },
    #[serde(rename_all = "camelCase")]
    MergeChunks {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        chunk_ids: Vec<Id16>,
    },
    /// 話者の割り当て（`speakerId: null` は未割り当てに戻す）。
    #[serde(rename_all = "camelCase")]
    AssignSpeaker {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        target: AssignSpeakerTarget,
        speaker_id: Option<Id16>,
    },
    /// 話者を作る（UX-05）。名前は前後の空白を除いて全角の数字を半角にし、空・重複は拒否する。Undo の対象。
    #[serde(rename_all = "camelCase")]
    CreateSpeaker {
        name: String,
    },
    /// 話者の表示名を変える（UX-05）。名前の扱いは `CreateSpeaker` と同じ。参照（本文の話者 span）は変わらない。Undo の対象。
    #[serde(rename_all = "camelCase")]
    RenameSpeaker {
        speaker_id: Id16,
        name: String,
    },
    /// `source` を参照する本文の話者 span をすべて `target` に付け替え、`source` を一覧から外す（UX-05）。
    /// 付け替えと一覧の変更は 1 つの Undo 単位。声紋ストア（他プロジェクトと共有）は変えない。
    #[serde(rename_all = "camelCase")]
    MergeSpeakers {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        source_id: Id16,
        target_id: Id16,
    },
    /// 話者を一覧から外し、参照している本文の話者 span を未割り当てに戻す（UX-05）。
    /// 付け替えと一覧の変更は 1 つの Undo 単位。声紋ストアは変えない。
    #[serde(rename_all = "camelCase")]
    DeleteSpeaker {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        speaker_id: Id16,
    },
    /// 話者の役割ラベルを変える（`role: null` で外す, UX-05）。前後の空白は除く。Undo の対象。
    #[serde(rename_all = "camelCase")]
    SetSpeakerRole {
        speaker_id: Id16,
        role: Option<String>,
    },
    /// 提案（`SegmentView.suggestions`）を本文へ適用する（16.37.2）。利用者の編集として 1 Undo 単位。
    /// 同じ箇所の別の候補は消える。適用できない（本文が変わって箇所が無い）提案は `UnknownItem`。
    #[serde(rename_all = "camelCase")]
    ApplySuggestion {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        segment_id: Id16,
        suggestion_id: String,
    },
    /// 提案を取り下げる（本文は変えない。Undo の対象外）。同じ箇所の別の候補も消える。
    #[serde(rename_all = "camelCase")]
    DismissSuggestion {
        segment_id: Id16,
        suggestion_id: String,
    },
    Undo,
    Redo,

    // ---- プロジェクト（.vdoc, 4章・16.9）。状態は `ProjectChanged` と `StatusView.save`。
    // 保存していない変更があるときに文書を捨てる操作は `UnsavedChanges` で拒否する。
    // 利用者が破棄を確認したら `discardUnsaved: true` で送り直す。
    // `ImportAudio`・`StartRecording` も新しいプロジェクトを始めるため、未保存なら拒否する
    // （先に `NewProject { discardUnsaved: true }` を送る）。
    /// 空のプロジェクトを始める。
    #[serde(rename_all = "camelCase")]
    NewProject {
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        discard_unsaved: Option<bool>,
    },
    /// .vdoc を開く。安全に読めなければ `ProjectUnreadable`（ファイルは変えない）。
    #[serde(rename_all = "camelCase")]
    OpenProject {
        path: String,
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        discard_unsaved: Option<bool>,
    },
    /// 最近開いたプロジェクトの一覧から外す（ファイルは変えない）。
    ForgetRecentProject {
        path: String,
    },
    /// 最近開いたプロジェクトの状態（あるか・書けるか）を調べ直す。
    RefreshRecentProjects,
    /// 発話単位の変更履歴を求める（`segmentId` があればその発話に関わる記録だけ）。
    /// 答えは `ChangeHistory`。読み取り専用でも使える。
    #[serde(rename_all = "camelCase")]
    GetChangeHistory {
        segment_id: Option<Id16>,
    },
    /// 変更履歴の設定（アプリ共通）。変える項目だけを送る。`editorName` を空にすると
    /// OS のログイン名に戻す（100 文字まで、改行不可。超えると `InvalidSetting`）。
    #[serde(rename_all = "camelCase")]
    SetChangeHistorySettings {
        editor_name: Option<String>,
        record_changes: Option<bool>,
    },
    /// 最近開いたプロジェクトの本文を探す（保存した内容。大文字・小文字は区別しない）。
    /// 受理後、別スレッドで探して `ProjectSearchResults` で届く。空の語なら結果は空。
    #[serde(rename_all = "camelCase")]
    SearchProjects {
        query: String,
    },
    /// 開いている .vdoc へ保存する。保存先が無ければ `SaveLocationRequired`（`SaveAs` を使う）。
    /// 受理後は別スレッドで書き、結果は `StatusView.save` と `Notice` で届く。保存中の編集は `Saving`。
    Save,
    /// `path` へ保存し、以後そのファイルを開いているものとする（既にあれば置き換える）。
    SaveAs {
        path: String,
    },
    /// 開いている .vdoc のファイル名を変える（同じ場所のまま。中身と未保存の変更は変わらない）。
    /// `name` は拡張子なしでよい。まだ保存していなければ、表示と保存するときの名前だけが変わる。
    /// 同じ名前のファイルがあれば `FileAccess`、使えない名前は `InvalidSetting`、
    /// 録音中・認識中は `Locked`、保存中は `Saving`。
    RenameProject {
        name: String,
    },
    /// 閉じて空のプロジェクトにする。
    #[serde(rename_all = "camelCase")]
    CloseProject {
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        discard_unsaved: Option<bool>,
    },
    /// 入力デバイスの一覧を取り直す（UX-06）。結果は `InputDevicesChanged`。
    RequestInputDevices,
    /// 録音に使う入力（`null` は標準。PC の音を取れる環境では Web会議、取れなければ OS の既定のマイク）。
    /// 一覧の ID のほか、`mic:default`（既定のマイク）、`meeting:default`（Web会議。既定のマイクと既定の出力の
    /// 音の両方）、`meeting:<マイクの ID>|<出力の ID>`（空なら既定。出力の ID は `loopback:` を除いたもの）を
    /// 受け付ける。アプリ共通の設定として保存し、次の録音から使う。
    #[serde(rename_all = "camelCase")]
    SetInputDevice {
        device_id: Option<String>,
    },
    /// 録音に使う入力チャンネル（0 始まり、`null` はすべて, UX-06）。アプリ共通の設定として保存する。
    /// 入力デバイスを変えると、すべてに戻る。
    #[serde(rename_all = "camelCase")]
    SetInputChannels {
        channels: Option<Vec<u16>>,
    },
    /// 録音前の入力レベルの確認を始める・止める（UX-06）。レベルは `InputLevel` で届く。録音は始まらない。
    SetInputLevelTest {
        active: bool,
    },
    /// 取り込む前に音声を調べる（形式・長さ・先頭と末尾のデコード, UX-08）。結果は `AudioInspected`。
    /// 原本は読むだけ。文書・プロジェクトは変えない。
    #[serde(rename_all = "camelCase")]
    InspectAudio {
        path: String,
    },
    ImportAudio {
        path: String,
    },

    // ---- 保存履歴・バックアップ・残った一時ファイル（10.1〜10.3・16.4・16.26.4, P4-04）。
    // 一覧は `ProjectChanged.project.revisions`・`BackupsChanged`・`LeftoversChanged`。
    /// 保存履歴の Revision へ戻す（16.4）。開いている .vdoc から読み、今の文書と置き換える
    /// （未保存になる。新しい Revision は作らず、次の保存の親になる）。
    /// 文書を置き換えるので未保存の変更があれば `UnsavedChanges`。無い ID は `UnknownItem`。
    #[serde(rename_all = "camelCase")]
    RestoreRevision {
        revision_id: Id16,
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        discard_unsaved: Option<bool>,
    },
    /// 開いている .vdoc（保存済みの中身）を今すぐバックアップする。結果は `BackupsChanged` と `Notice`。
    /// 保存先が無ければ `SaveLocationRequired`、作成中なら `Locked`。
    BackupProject,
    /// バックアップを検査してから `path`（省略時はバックアップした元の場所）へ復元して開く。
    /// 置き換える前のファイルは「(復元前)」の別名で残す。
    #[serde(rename_all = "camelCase")]
    RestoreBackup {
        backup_id: String,
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        path: Option<String>,
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        discard_unsaved: Option<bool>,
    },
    /// バックアップの周期（分）。10〜60 の 10 分単位（16.19.14）。範囲外は `InvalidSetting`。
    SetBackupInterval {
        minutes: u32,
    },
    /// 自動保存の間隔（分, 10.2）。`null` で止める。10〜120 の 10 分単位。範囲外は `InvalidSetting`。
    /// 保存先のある（一度保存した・開いた）プロジェクトに変更があるとき、手動の保存と同じく保存する。
    SetAutosaveInterval {
        minutes: Option<u32>,
    },
    /// 残った保存の一時ファイルを「(復旧)」の別名にして開く（元の .vdoc は変えない）。
    #[serde(rename_all = "camelCase")]
    RecoverLeftover {
        leftover_id: String,
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        discard_unsaved: Option<bool>,
    },
    /// 利用者が確かめた残った一時ファイルを消す。
    #[serde(rename_all = "camelCase")]
    DiscardLeftover {
        leftover_id: String,
    },
    /// 異常終了で残った録音（`RecoveriesChanged`）を、新しいプロジェクトとして開く（16.26.4）。
    /// 音声は最後に永続化を確かめた位置まで。録音ファイルは保存が終わるまで残す。
    /// 未保存の変更があれば `UnsavedChanges`（確認して `discardUnsaved: true` で送り直す）。
    #[serde(rename_all = "camelCase")]
    ApplyRecovery {
        recovery_id: String,
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        discard_unsaved: Option<bool>,
    },
    /// Open and replay one exact, previously inspected project-owned ASR journal.
    /// The source journal and owner sidecar are retained; recovery is acknowledged only
    /// after a durable final snapshot has been reopened and verified.
    #[serde(rename_all = "camelCase")]
    RecoverAsrJournal {
        journal_id: String,
    },
    /// Refresh the read-only catalog of restart-recovery candidates for the open project.
    RefreshAsrRecoveryCandidates,
    /// 今回は一覧から外す（ファイルは消さない。次の起動でまた出る）。
    #[serde(rename_all = "camelCase")]
    DiscardRecoveryLater {
        recovery_id: String,
    },
    /// 利用者が確かめた残った録音を消す（自動では消さない）。
    #[serde(rename_all = "camelCase")]
    DeleteRecovery {
        recovery_id: String,
    },

    // ---- 録音・認識
    StartRecording,
    StopRecording,
    /// 録音を一時停止する（デバイスは開いたまま。一時停止中の音は録音にも認識にも入れない）。
    PauseRecording,
    /// 一時停止した録音を再開する（止めた位置の直後に続けて録る）。
    ResumeRecording,
    StartRecognition,
    #[serde(rename_all = "camelCase")]
    CancelJob {
        job_id: Id16,
    },
    /// 隣接する Chunk を再認識する（7章, 16.2）。前後の Chunk を認識コンテキストに加え、
    /// 前・対象・後の 3 つの Chunk として作り直す。結果は正常に終わったときだけ一括で反映し、
    /// 1 つの Undo 単位とする。実行中は範囲の Segment を編集・再生できない（`RecognitionLockChanged`）。
    #[serde(rename_all = "camelCase")]
    RequestReRecognition {
        chunk_ids: Vec<Id16>,
    },
    /// Chunk `chunkId` の始まりか終わりを `to` へ動かし、変わった発話を裏で再認識する
    /// （6.5, 16.23.6, ADR-0002 I-19）。隣の Chunk と接していれば共通の境界を動かす。
    /// 発話 ID は変わらず、境界を越えた文字は隣の発話へ移る。境界の仮の位置は UI が持つ。
    /// 隣の Chunk・音声の範囲の外、縮んだ Chunk が 0.5 秒より短くなる位置、発話の時間が無くなる
    /// 位置なら `NoValidTime`、再認識中の範囲なら `Locked`。
    #[serde(rename_all = "camelCase")]
    MoveChunkBoundary {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        chunk_id: Id16,
        edge: ChunkEdge,
        to: SamplePos,
    },
    /// 文書順で続く発話と、それらに掛かる Chunk をそれぞれ 1 つに結合し、裏で再認識する
    /// （ADR-0002 I-20）。Chunk が 2 つ以上でなければ拒否する。
    #[serde(rename_all = "camelCase")]
    JoinIntoChunk {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        segment_ids: Vec<Id16>,
    },
    /// 本文で選んだ `[from, to)` を 1 つの Chunk に切り出し、その範囲だけを裏で再認識する
    /// （ADR-0002 I-21）。端が発話の途中なら発話もそこで分け、段落・話者は変えない。複数の Chunk に
    /// またがれば、選んだ発話と Chunk をそれぞれ 1 つに結合する。すでに 1 つの Chunk なら
    /// `ReRecognizeSelection` と同じ。端の時刻を決められなければ拒否する。
    #[serde(rename_all = "camelCase")]
    ExtractChunk {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        from: TextPos,
        to: TextPos,
    },
    /// 発話の無い `[from, to)` に新しい Chunk を作る（ADR-0002 I-26）。`text` が無ければ、その範囲の音を
    /// 認識してできた発話を時刻順の位置に入れる。文字が出なければ何も変えず `chunkNotHeard` で知らせる。
    /// `text` があれば、認識せずにその文字の発話を入れる。発話に掛かる範囲は拒否する。
    #[serde(rename_all = "camelCase")]
    CreateChunk {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        from: SamplePos,
        to: SamplePos,
        text: Option<String>,
    },
    /// 時刻 `[from, to)` をちょうど 1 つの Chunk に切り出し、その音を認識して中の文字を差し替える
    /// （ADR-0002 I-28）。発話の無い所も、既存の Chunk に掛かる所も含められる。外の文字は残す。
    /// 文字が出なければ何も変えず `chunkNotHeard` で知らせる。
    #[serde(rename_all = "camelCase")]
    RecutChunk {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        from: SamplePos,
        to: SamplePos,
    },
    /// 時刻が `[from, to)` の中の文字を消す（音声は残す）。1 つの Undo 単位。
    #[serde(rename_all = "camelCase")]
    ClearRange {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        from: SamplePos,
        to: SamplePos,
    },
    /// 音声の前後を切り取り、`keep` だけを残す（`None` なら切り取りをやめる）。元に戻せる。
    /// 次の保存で、範囲の外の音声と本文を廃棄し、時刻を数え直す（保存履歴は新しく始める）。
    /// 録音中・認識中は拒否する。
    TrimAudio {
        keep: Option<SampleSpan>,
    },
    /// 本文の文字 `at` が鳴り始める位置を問い合わせる。答えは `TextLocated`。
    LocateText {
        at: TextPos,
    },
    /// 波形で指定した `[from, to)` を対象にした Chunk 分割（仮境界の確定）と再認識（6.5, 16.2）。
    /// 前・対象・後の 3 つの Chunk に作り直す。短い区間は隣へ広げる。
    ReRecognizeRange {
        from: SamplePos,
        to: SamplePos,
    },
    /// 本文で選んだ `[from, to)` の文字に当たる音を認識し直し、その文字だけを差し替える
    /// （ADR-0002 I-18）。発話 ID・時間・話者・Chunk と、選んでいない文字は変えない。
    #[serde(rename_all = "camelCase")]
    ReRecognizeSelection {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        base_doc_revision: u64,
        from: TextPos,
        to: TextPos,
    },

    // ---- 再生（再生・一時停止・停止と、ループ「なし・発話・A-B」は別の軸）
    /// `Playing`: 一時停止の位置・頭出しの位置（`Seek`）・キャレットの発話の先頭の順で決めた
    /// 位置から鳴らす。`Paused`: 位置を保って止める。`Stop`: 止めて位置を忘れる。
    SetPlaybackMode {
        mode: PlaybackMode,
    },
    /// ループのしかた。`Segment` はキャレットの発話、`Range` は A-B（両方の点が要る）。
    SetLoop {
        mode: LoopMode,
    },
    /// A-B ループの点（どちらも無しで消す）。A < B でなければ拒否する。
    SetLoopPoints {
        a: Option<SamplePos>,
        b: Option<SamplePos>,
    },
    #[serde(rename_all = "camelCase")]
    SetLoopSegment {
        segment_id: Id16,
    },
    /// 本文の文字の位置の音から鳴らす（Space）。ループは `loopMode` にし、`Segment` なら終わりまで
    /// 鳴らした後は発話の先頭からくり返す。その文字に時刻が無ければ、同じ発話の手前で時刻のある
    /// 文字から、発話の末尾なら発話の先頭から鳴らす。
    #[serde(rename_all = "camelCase")]
    PlayFromText {
        at: TextPos,
        loop_mode: LoopMode,
    },
    /// 再生中は位置を移し、止まっている・一時停止中は次に鳴らす位置にする（ループの中に収める）。
    Seek {
        position: SamplePos,
    },
    /// 再生速度（1.0 = 等速）。
    SetRate {
        rate: f32,
    },
    /// 音量（0.0〜1.0）。
    SetVolume {
        volume: f32,
    },

    // ---- 声紋（APP-12, 16.19.5・16.37.3）。正本は ASR ライブラリの暗号化声紋ストア。
    // 結果は `VoiceprintsChanged`（失敗は `Notice`）で届く。Undo の対象ではない。
    /// 声紋ストアを読み直す（別のプログラムが変えたとき）。
    RefreshVoiceprints,
    /// 文書の音声の `[from, to)`（サンプル位置）から登録する。`profileId` が無ければ新しい人。
    /// 同じ人なら追加登録。無音を除いて 3 秒以上の声が要る。
    #[serde(rename_all = "camelCase")]
    EnrollVoiceprint {
        profile_id: Option<String>,
        display_name: String,
        from: SamplePos,
        to: SamplePos,
    },
    #[serde(rename_all = "camelCase")]
    RenameVoiceprint {
        profile_id: String,
        display_name: String,
    },
    /// 識別に使うか（使わないだけで消さない）。
    #[serde(rename_all = "camelCase")]
    SetVoiceprintActive {
        profile_id: String,
        active: bool,
    },
    /// その人の声紋を全サンプルごと消す（取り消せない）。
    #[serde(rename_all = "camelCase")]
    DeleteVoiceprint {
        profile_id: String,
    },
    /// 声紋ストアのバックアップを今作る。`passphrase` が無ければ暗号化されたストアをそのまま
    /// 写す（この PC・この利用者だけが戻せる）。あれば、そのパスフレーズで封印した形で作る
    /// （別の PC でも同じパスフレーズで戻せる。話者識別の有効なエンジンが要る）。
    /// 置き場はアプリ管理領域だけ（任意の場所への書き出しはしない, 16.19.10）。
    BackupVoiceprints {
        passphrase: Option<String>,
    },
    /// 声紋ストアをバックアップへ戻す（置き換え。戻す前のストアは退避して残す）。
    /// `backupId`（一覧の世代）か `path`（別の PC から持ってきたパスフレーズのバックアップ）の
    /// どちらか。パスフレーズで作った世代・ファイルには `passphrase` が要る。
    #[serde(rename_all = "camelCase")]
    RestoreVoiceprints {
        backup_id: Option<String>,
        path: Option<String>,
        passphrase: Option<String>,
    },

    // ---- バッチ文字起こし（APP-10, ADR-0006）。状態は `BatchChanged` で届く。Undo の対象ではない。
    /// 入力ファイルを 1 件ずつの Job として登録する（音声 1 件につき .vdoc 1 件）。`outputDir` は
    /// 既にあるフォルダ（次回の初期値として覚える）。登録できないファイルは飛ばして `Notice` で知らせる。
    #[serde(rename_all = "camelCase")]
    EnqueueBatch {
        paths: Vec<String>,
        output_dir: String,
    },
    /// バッチ全体を一時停止する（処理中の Job は止めて中断にし、再開で先頭から処理する）。
    PauseBatch,
    ResumeBatch,
    /// 1 件を取り消す（待機・中断・処理中）。
    #[serde(rename_all = "camelCase")]
    CancelBatchJob {
        job_id: String,
    },
    /// 待機・中断・処理中の全件を取り消す。
    CancelBatch,
    /// エラー・取り消し・中断・再指定待ちの Job を待機に戻す（先頭から処理する）。完了は再処理しない。
    #[serde(rename_all = "camelCase")]
    RetryBatchJob {
        job_id: String,
    },
    /// エラーの Job をすべて待機に戻す。
    RetryFailedBatch,
    /// 入力ファイルを再指定する（同じ内容と確かめられたときだけ。違えば `InvalidSetting`）。
    #[serde(rename_all = "camelCase")]
    RelocateBatchInput {
        job_id: String,
        path: String,
    },
    /// 終わった Job を一覧から外す（成果物・入力は消さない）。
    /// `unconfirmed` の Job は、利用者が確かめて `discard_result` を付けたときだけ外す
    /// （公開の続きを行えなくなり、残してある一時成果物も消す）。
    #[serde(rename_all = "camelCase")]
    RemoveBatchJob {
        job_id: String,
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        discard_result: Option<bool>,
    },

    // ---- ASR 設定・辞書（APP-13〜15, 16.20.3・16.20.4・16.37）。アプリ共通の設定で、自動で保存する。
    // 状態は `AsrSettingsChanged`・`DictionariesChanged` で届く。Undo の対象ではない。
    /// 変える項目だけを送る。英語認識・正文化はエンジンを作り直すため、録音・認識の終わった後に
    /// 適用する（実行中の処理の条件は変えない, 16.37.5）。
    #[serde(rename_all = "camelCase")]
    SetAsrSettings {
        english: Option<bool>,
        normalize: Option<bool>,
        /// 話者識別（話者分離。声紋ストアが使えれば登録した人の識別も行う）。
        speakers: Option<bool>,
        /// 本文の修正から用語の候補を出す（登録はユーザーの操作だけ, 16.19.6）。
        #[serde(default)]
        suggest_terms: Option<bool>,
    },
    /// 認識経過表示（話している途中の文字を出すか）。アプリ共通の設定で、録音・認識の途中でもすぐ効く。
    /// 無効なら途中の文字の計算そのものをしない（録音中の CPU の使用が減る。確定する文字は同じ）。
    SetLivePartials {
        enabled: bool,
    },
    /// 認識モード・主言語（UX-07, 基本仕様 16.12）。変える項目だけを送る。アプリ共通の設定で、
    /// エンジンの生成時の設定なので録音・認識の終わった後に作り直して反映する（ライブ・ファイル共通）。
    #[serde(rename_all = "camelCase")]
    SetRecognitionOptions {
        #[serde(default)]
        mode: Option<RecognitionMode>,
        /// 主言語の言語コード（`AsrSettingsView.languages` のうち使えるもの）。
        #[serde(default)]
        primary_language: Option<String>,
    },
    /// キーボードショートカットの割り当て（UX-11）。既定から変えた操作だけを送り、今の一覧と
    /// 置き換える（空なら全部既定へ戻す）。形が正しくなければ `InvalidSetting`。操作どうしの競合は UI が確かめる。
    /// アプリ共通の設定で、状態は `KeyBindingsChanged` で届く。
    SetKeyBindings {
        bindings: Vec<KeyBinding>,
    },
    /// プロジェクトでの上書き（`value` が無ければアプリ共通の値に戻す）。プロジェクトの変更として
    /// .vdoc に保存する（Undo の対象ではない）。
    SetProjectAsrSetting {
        setting: ProjectAsrSetting,
        value: Option<bool>,
    },
    /// 認識モードのプロジェクトでの上書き（`null` でアプリ共通の値に戻す, UX-07）。.vdoc に保存し、
    /// ライブ・ファイル認識の両方で次のエンジンから使う。
    #[serde(rename_all = "camelCase")]
    SetProjectRecognitionMode {
        mode: Option<RecognitionMode>,
    },
    /// 既知話者の限定（声紋の人の ID）。`null` なら限定しない（登録済みの全員を識別に使う）。
    /// 限定中は、ほかの人と識別された発話を誰にも割り当てない。プロジェクトの変更として保存する。
    #[serde(rename_all = "camelCase")]
    SetProjectKnownSpeakers {
        profile_ids: Option<Vec<String>>,
    },
    /// プロジェクトで使う追加辞書（優先する順。共通辞書は常に使うので含めない）。
    #[serde(rename_all = "camelCase")]
    SetProjectDictionaries {
        dictionary_ids: Vec<String>,
    },
    /// プロジェクトのメタ情報（題名・説明・作成者・収録日時・場所・参加者・タグ・
    /// ユーザー定義の項目）を丸ごと置き換える。文字列の前後の空白は除き、空は無しにする。
    /// プロジェクトの変更として .vdoc に保存する（Undo の対象ではない）。不正なら `InvalidSetting`。
    SetProjectMetadata {
        metadata: crate::event::ProjectMetadataView,
    },
    /// ホットワード（1 語ずつ。前の一覧と置き換える）。認識中でも次の確定から効く。
    SetHotwords {
        terms: Vec<String>,
    },
    /// 追加辞書を作る（中身は空）。
    CreateDictionary {
        name: String,
    },
    #[serde(rename_all = "camelCase")]
    RenameDictionary {
        dictionary_id: String,
        name: String,
    },
    /// 追加辞書を語ごと消す（共通辞書は消せない）。
    #[serde(rename_all = "camelCase")]
    DeleteDictionary {
        dictionary_id: String,
    },
    /// 辞書の語を全部置き換える（1 語でも規則に合わなければ何も変えない）。
    #[serde(rename_all = "camelCase")]
    SetDictionaryTerms {
        dictionary_id: String,
        terms: Vec<DictionaryTerm>,
    },
    /// 辞書へ 1 語を足す（修正からの用語の候補の登録など）。同じ用語があれば `alias` を
    /// その別名に加える。
    #[serde(rename_all = "camelCase")]
    AddDictionaryTerm {
        dictionary_id: String,
        term: String,
        /// 誤って認識された表記（用語へ置き換える別名）。
        alias: Option<String>,
    },
    /// 1 語を書き換える（`original` の用語の語を `term` に。`original` が無ければ足す, UX-12）。
    /// 辞書の規則に合わなければ `InvalidSetting`、`original` が無ければ `UnknownItem`。
    /// 変えた後の語は `DictionaryTerms` で届く。
    #[serde(rename_all = "camelCase")]
    UpdateDictionaryTerm {
        dictionary_id: String,
        original: Option<String>,
        term: DictionaryTerm,
    },
    /// 1 語を消す。変えた後の語は `DictionaryTerms` で届く。
    #[serde(rename_all = "camelCase")]
    DeleteDictionaryTerm {
        dictionary_id: String,
        term: String,
    },
    /// アプリ共通の設定（認識・ホットワード・保存・変更履歴の記録）を JSON のファイルへ書き出す。
    /// 辞書（CSV）とキーの割り当て（`ExportKeyBindings`）は別のファイルで、声紋・プロジェクトの設定・
    /// 録音の入力機器・編集者名は入れない。`display` は UI が持つ表示の好みで、そのまま入れる。
    ExportSettings {
        path: String,
        /// 表示の好み（JSON のオブジェクトの文字列）。
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        display: Option<String>,
    },
    /// キーの割り当て（既定から変えたものだけ）を JSON のファイルへ書き出す。`ExportSettings` とは別のファイル。
    ExportKeyBindings {
        path: String,
    },
    /// 書き出したファイルのキーの割り当てに置き換える。規則に合わなければ何も変えない。
    /// 結果は `KeyBindingsChanged` と `Notice`（`keyBindingsImported`）で届く。
    ImportKeyBindings {
        path: String,
    },
    /// 開いているプロジェクトの音声を書き出す（W1-2）。原本が選んだ形式ならそのままの写し、それ以外は
    /// 変換する（WAV は 32 bit float、FLAC は 16 bit、MP3・AAC は圧縮）。別スレッドで書き、終わったら
    /// `Notice`（`audioExported` / `audioExportFailed`）で知らせる。録音中・音声が無いとき・この OS で
    /// 書けない形式は拒否する。
    ExportAudio {
        path: String,
        format: AudioExportFormat,
    },
    /// 書き出したファイルから取り込む。全体を確かめてから、消さずに合わせる（設定の値は置き換え、
    /// ホットワードと、以前の版で書き出したファイルにある辞書の語は足す）。1 つでも規則に合わなければ
    /// 何も変えない。表示の好みがあれば `DisplaySettingsImported` で UI に渡す。
    ImportSettings {
        path: String,
    },
    /// アプリ管理 DB（設定・辞書）のバックアップを今作る（暗号化。7 世代まで）。
    BackupAppDb,
    /// アプリ管理 DB をバックアップの世代へ戻す。今の DB は退避して残し、失われる辞書・語を知らせる。
    #[serde(rename_all = "camelCase")]
    RestoreAppDb {
        backup_id: String,
    },
    /// 辞書の語を `DictionaryTerms` で受け取る。
    #[serde(rename_all = "camelCase")]
    RequestDictionaryTerms {
        dictionary_id: String,
    },
    /// 辞書に登録するカテゴリ（語が無くても残す分類）を置き換える。`terms` があれば語も同時に
    /// 置き換える（カテゴリの改名・削除で語の分類も変えるとき）。どちらかが規則に合わなければ
    /// 何も変えない。変えた後は `DictionaryTerms` で届く。
    #[serde(rename_all = "camelCase")]
    SetDictionaryCategories {
        dictionary_id: String,
        categories: Vec<String>,
        #[ts(optional)]
        #[serde(default, skip_serializing_if = "Option::is_none")]
        terms: Option<Vec<DictionaryTerm>>,
    },
    /// 選んだ語をほかの辞書へ移す・写す。転記先の同じ用語は置き換える。
    /// 変えた後の元の辞書の語は `DictionaryTerms` で届く。
    #[serde(rename_all = "camelCase")]
    TransferDictionaryTerms {
        dictionary_id: String,
        target_dictionary_id: String,
        terms: Vec<String>,
        mode: TermTransferMode,
    },
    /// CSV（UTF-8。1 行目が見出しなら列の名前で読む）から語を取り込む。`replace` なら全部
    /// 置き換え、そうでなければ同じ用語は置き換えて無い語を足す。1 行でも規則に合わなければ
    /// 何も変えない。結果は `Notice`（`dictionaryCsvImported`）と `DictionaryTerms` で届く。
    #[serde(rename_all = "camelCase")]
    ImportDictionaryCsv {
        dictionary_id: String,
        source: CsvSource,
        replace: bool,
    },
}

/// 音声の書き出しの形式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum AudioExportFormat {
    Wav,
    Flac,
    Mp3,
    /// AAC（.m4a）。OS のエンコーダーを使うので Windows だけ。
    Aac,
}

/// 語の転記のしかた。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum TermTransferMode {
    /// 元の辞書から消す。
    Move,
    /// 元の辞書にも残す。
    Copy,
}

/// 取り込む CSV のありか。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CsvSource {
    /// ファイル（ドラッグ＆ドロップ・ファイルの選択）。
    Path { path: String },
    /// 読み込んだ本文（ブラウザのファイルの選択）。
    Text { text: String },
}

/// 1 つの操作のキー割り当て。`keys` は UI の表記（例 `Ctrl+Shift+R`）。空なら割り当てなし。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct KeyBinding {
    pub action: String,
    pub keys: Vec<String>,
}

/// 認識モード（基本仕様 16.12・16.36）。array は通常の選択肢にしない（auto の内部選択だけ）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum RecognitionMode {
    /// チャンネルの特性から mix / separate を選ぶ（不確実なら mix）。既定。
    #[default]
    Auto,
    /// 全チャンネルをモノラルに混ぜて認識する。
    Mix,
    /// チャンネルごとに認識し、チャンネルと話者を対応付ける（個別マイク向け）。
    Separate,
}

/// プロジェクトで上書きできる ASR 設定。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ProjectAsrSetting {
    English,
    Normalize,
    Speakers,
}

/// 用語辞書の 1 語（ASR ライブラリの用語辞書の 1 行）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct DictionaryTerm {
    /// 認識結果に出したい表記（64 文字まで）。
    pub term: String,
    /// 読み（ひらがな・カタカナ）。かなで出たときに用語へ置き換える。
    pub reading: Option<String>,
    /// よくある誤記。用語へ置き換える（16 個まで）。
    pub aliases: Vec<String>,
    /// デコーダーへの加点（0 より大きく 10 以下）。無ければ長さから決まる。
    pub boost: Option<f32>,
    /// 分類（人名・製品名など, 64 文字まで）。エンジンへは渡さない（UX-12）。
    #[serde(default)]
    pub category: Option<String>,
}

/// 本文上の論理位置（Segment と書記素オフセット）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct TextPos {
    pub segment_id: Id16,
    pub offset: u32,
}

/// 文字範囲（文書順で start ≦ end）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct TextSpan {
    pub start: TextPos,
    pub end: TextPos,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TextOp {
    /// 話者は直前文字（先頭なら直後文字）から継承する。
    /// 改行は本文に残さず、2 行目からの各行を新しい段落にする（空の行は除く）。
    Insert {
        at: TextPos,
        text: String,
    },
    Delete {
        range: TextSpan,
    },
    /// 削除と挿入を一体で行う（選択中の入力・貼り付け）。
    Replace {
        range: TextSpan,
        text: String,
    },
    /// 発話の途中の段落の始まり（書記素、0 と末尾は不可）を `starts` に差し替える。本文は変えない。
    /// 段落の境目では前の段落の終わりと次の段落の先頭が同じ位置になるため、本文の操作の後に
    /// どちら側を変えたかを伝えるのに使う。1 つ減らせば段落がつながる。
    #[serde(rename_all = "camelCase")]
    Paragraphs {
        segment_id: Id16,
        starts: Vec<u32>,
    },
}

/// 段落を区切るときに変える話者（`BreakParagraph`）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BreakSpeakers {
    /// 区切りの前に残る部分の話者（発話を分割したときだけ使う）。
    pub before: Option<Id16>,
    /// 区切りの後ろの発話の話者。
    pub after: Option<Id16>,
    /// `after` にそろえる、続きの発話（段落の残り）。
    pub following: Vec<Id16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum AssignSpeakerTarget {
    /// 指定Segmentの全文字。
    #[serde(rename_all = "camelCase")]
    Segments { segment_ids: Vec<Id16> },
    /// キャレットが属する speaker span だけ（16.22 #8）。
    SpanAt { at: TextPos },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum PlaybackMode {
    Stop,
    Playing,
    Paused,
}

/// Chunk の端。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum ChunkEdge {
    Start,
    End,
}

/// ループのしかた（再生・一時停止とは別）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum LoopMode {
    /// ループしない（音声の終わりまで続けて鳴らす）。
    Off,
    /// キャレットの発話を繰り返す。
    Segment,
    /// A-B の範囲を繰り返す。
    Range,
}

/// コマンドの受理/拒否。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum CommandResult {
    Accepted,
    /// R7: 拒否したときは理由を返す。文言は ui-state-contract §6。
    Rejected {
        code: RejectCode,
        message: String,
    },
}

impl CommandResult {
    pub fn rejected(code: RejectCode, message: impl Into<String>) -> Self {
        Self::Rejected {
            code,
            message: message.into(),
        }
    }
}

/// 拒否理由コード（ui-state-contract §6）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
pub enum RejectCode {
    Locked,
    Saving,
    StaleRevision,
    NoValidTime,
    NoTargetSegment,
    SplitAtEdge,
    SplitTimeUndetermined,
    MergeNotAdjacent,
    ChunksNotAdjacent,
    /// 境界を動かせる隣の発話がない（W1-3）。
    SegmentsNotAdjacent,
    GraphemeBoundary,
    PendingEdit,
    InvariantViolation,
    MemoryLimited,
    FeatureUnavailable,
    /// 声紋ストアにその人が居ない。
    UnknownVoiceprint,
    /// 声紋ストアの前の操作がまだ終わっていない（1 つずつ行う）。
    VoiceprintBusy,
    /// 保存していない変更がある（破棄してよいかを確かめてから `discardUnsaved` で送り直す）。
    UnsavedChanges,
    /// 保存先がまだ無い（`SaveAs` で場所を選ぶ）。
    SaveLocationRequired,
    /// .vdoc を安全に読めない（壊れている・形式が違う・新しい版・危険な中身）。ファイルは変えない。
    ProjectUnreadable,
    /// 指定した Revision・バックアップ・一時ファイルが無い（一覧が古い）。
    UnknownItem,
    /// 設定値が範囲外。
    InvalidSetting,
    /// 指定したファイルを読み書きできない（場所・権限・ディスク）。何も変えていない。
    FileAccess,
    /// まだ実装していない操作（開発中のみ）。
    NotImplemented,
}
