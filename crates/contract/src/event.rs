//! コア → UI のイベント（§4.3）。

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::TextPos;
use crate::command::{LoopMode, PlaybackMode};
use crate::common::{Id16, SamplePos};
use crate::document::{DocumentPatch, DocumentView, PartialView, RecognitionLock};
use crate::status::StatusView;

/// Safe, user-reviewable metadata for one project-owned ASR restart-recovery candidate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AsrRecoveryCandidateView {
    pub journal_id: String,
    pub job_id: String,
    #[ts(type = "number")]
    #[serde(with = "crate::wire::js_safe")]
    pub generation: u64,
    pub lifecycle: RecoveryLifecycleView,
}

/// 再起動復旧の候補の状態（TYPE-001）。wire では camelCase の文字列。
/// 契約は同じ版の Core と UI のあいだだけで使うので、未知の値は読み込みで拒否する
/// （値を足すときは契約の版を上げる）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum RecoveryLifecycleView {
    /// 認識中のまま終わっていない（前回のプロセスが動いていた）。
    Active,
    /// 中断された（再開・取り込みの候補）。
    Interrupted,
    Completed,
    Cancelled,
}

/// 文書・状態イベント。配送順は保証される。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
pub enum CoreEvent {
    /// 文書全体（オープン時・再同期時・購読開始時）。
    DocumentSnapshot {
        document: DocumentView,
    },
    /// 1 Undo単位 = 1 Patch。
    DocumentPatch {
        patch: DocumentPatch,
    },
    /// 世代検査済みのPartialだけを送る。
    PartialUpdated {
        partial: PartialView,
    },
    #[serde(rename_all = "camelCase")]
    PartialCleared {
        job_id: Id16,
    },
    /// 新規確定Segment。直前の `DocumentPatch` と同じ版。
    #[serde(rename_all = "camelCase")]
    FinalCommitted {
        #[ts(type = "number")]
        #[serde(with = "crate::wire::js_safe")]
        doc_revision: u64,
        segment_ids: Vec<Id16>,
    },
    StatusChanged {
        status: StatusView,
    },
    RecognitionLockChanged {
        locks: Vec<RecognitionLock>,
    },
    /// 再生モード・対象Segment・速度・音量（16.21.6）。位置は Stream の `PlaybackPosition`。
    PlaybackStateChanged {
        playback: PlaybackView,
    },
    /// 声紋ストアの状態と登録されている人（APP-12）。
    VoiceprintsChanged {
        voiceprints: VoiceprintLibraryView,
    },
    #[serde(rename_all = "camelCase")]
    UndoStateChanged {
        can_undo: bool,
        can_redo: bool,
        undo_label: Option<String>,
        redo_label: Option<String>,
    },
    FeatureStates {
        features: Vec<FeatureEntry>,
    },
    /// Exact, validated restart-recovery candidates. Empty means no replayable candidates.
    #[serde(rename_all = "camelCase")]
    AsrRecoveryCandidatesChanged {
        candidates: Vec<AsrRecoveryCandidateView>,
    },
    Notice {
        level: NoticeLevel,
        code: String,
        message: String,
    },
    /// 開いているプロジェクト（新規・開く・保存・閉じる）。
    ProjectChanged {
        project: ProjectView,
    },
    /// 入力デバイスの一覧と選択（`RequestInputDevices`・`SetInputDevice` の後）。
    InputDevicesChanged {
        devices: InputDevicesView,
    },
    /// `InspectAudio` の結果（APP-09, UX-08）。
    AudioInspected {
        inspection: AudioInspectionView,
    },
    /// 最近開いたプロジェクト（APP-08。新しい順。購読開始時・開く・保存・外す・調べ直しで届く）。
    RecentProjectsChanged {
        projects: Vec<RecentProjectView>,
    },
    /// 最近のプロジェクトの本文を探した結果（`SearchProjects` への答え。保存した内容を探す）。
    ProjectSearchResults {
        query: String,
        results: Vec<ProjectSearchResult>,
    },
    /// 本文の文字が鳴り始める位置（`LocateText` への答え）。文字に時刻が無ければ、手前で時刻のある
    /// 文字の位置（無ければ発話の始まり）。発話の末尾なら次の発話の始まり、最後の発話なら終わり。
    TextLocated {
        at: TextPos,
        position: SamplePos,
    },
    /// 発話単位の変更履歴（`GetChangeHistory` への答え。新しい順）。
    #[serde(rename_all = "camelCase")]
    ChangeHistory {
        /// 絞った発話（無ければ全体）。
        segment_id: Option<Id16>,
        records: Vec<ChangeRecordView>,
        /// 条件に合う記録の総数（`records` は新しいものから最大 1000 件）。
        total: u32,
        /// 記録のハッシュのつながりが正しい（途中の書き換え・削除が無い）。
        verified: bool,
    },
    /// プロジェクトのバックアップ（置き場の状態・周期・世代）。
    BackupsChanged {
        backups: BackupsView,
    },
    /// 起動時に見つかった、強制終了などで残った保存の一時ファイル（16.26.4）。
    LeftoversChanged {
        leftovers: Vec<LeftoverView>,
    },
    /// 異常終了で残った録音（起動時に検査する, 16.26.4）。
    RecoveriesChanged {
        recoveries: Vec<RecoveryView>,
    },
    /// ASR 設定（英語認識・正文化・ホットワード）とその適用の状態。
    AsrSettingsChanged {
        settings: AsrSettingsView,
    },
    /// キーボードショートカットの割り当て（既定から変えた操作だけ, UX-11）。購読開始時にも届く。
    KeyBindingsChanged {
        bindings: Vec<crate::KeyBinding>,
    },
    /// 取り込んだ設定のファイルにあった表示の好み（`ExportSettings` の `display`。UI が確かめて使う）。
    DisplaySettingsImported {
        display: String,
    },
    /// 辞書の一覧（共通辞書が先）。
    DictionariesChanged {
        dictionaries: Vec<DictionaryView>,
    },
    /// `RequestDictionaryTerms` の答え。
    #[serde(rename_all = "camelCase")]
    DictionaryTerms {
        dictionary_id: String,
        terms: Vec<crate::DictionaryTerm>,
        /// 登録したカテゴリ（語が無くても残す分類。登録順）。語に付いたカテゴリは別に数える。
        #[serde(default)]
        categories: Vec<String>,
    },
    /// バッチ文字起こしの Job 一覧と状態（購読開始時にも届く）。
    BatchChanged {
        batch: BatchView,
    },
    /// 利用者の「開く」「保存」の進み具合。終わったら（失敗・中止も）`progress` は `null`。
    /// 結果は `CommandResult`・`StatusView.save`・`Notice` で届く。
    FileProgressChanged {
        operation: FileOperation,
        progress: Option<FileProgressView>,
    },
    /// アプリ管理 DB のバックアップ（置き場の状態・作成中・世代）。
    AppDbBackupsChanged {
        backups: AppDbBackupsView,
    },
    /// 本文の修正から見つけた用語の候補（16.19.6）。登録はユーザーが `AddDictionaryTerm` で行う
    /// （自動では登録しない）。`wrong` は修正前の表記（空なら書き足した語）。
    #[serde(rename_all = "camelCase")]
    TermSuggested {
        segment_id: Id16,
        term: String,
        wrong: String,
    },
}

/// プロジェクト横断の検索で見つかったプロジェクト 1 件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSearchResult {
    /// .vdoc のパス（`OpenProject` に渡す）。
    pub path: String,
    /// ファイル名。
    pub name: String,
    /// 見つかった発話（先頭から最大 20 件）。
    pub hits: Vec<ProjectSearchHit>,
    /// 見つかった発話の数（`hits` より多いことがある）。
    pub total: u32,
}

/// 変更履歴の 1 件（元に戻せる操作 1 回か、元に戻す・やり直し）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ChangeRecordView {
    /// UTC の ISO 8601。
    pub at: String,
    /// 編集者名（利用者の名乗り。認証ではない）。
    pub author: String,
    /// 操作の名前（例「本文編集」「置換」「元に戻す: 結合」）。
    pub label: String,
    pub segments: Vec<SegmentChangeView>,
    /// `segments` に入りきらなかった発話の数。
    pub omitted: u32,
}

/// 発話 1 つの変化。新しくできた発話は `before` が無く、消えた発話は `after` が無い。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SegmentChangeView {
    pub segment_id: Id16,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<String>,
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// 見つかった発話 1 件。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSearchHit {
    pub segment_id: Id16,
    /// 発話の時刻（秒）。
    pub at_sec: f64,
    /// 見つかった語の前後を含む抜き出し。
    pub snippet: String,
}

/// 最近開いたプロジェクトの 1 件（APP-08 の表の 1 行）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecentProjectView {
    /// .vdoc のパス（`OpenProject` に渡す）。
    pub path: String,
    /// ファイル名（例: `会議.vdoc`）。
    pub name: String,
    /// 置き場のフォルダ。
    pub folder: String,
    /// 最後に開いた・保存した時刻（UTC, ISO 8601）。
    pub opened_at: String,
    /// ファイルの更新時刻（UTC, ISO 8601。調べられなければ無し）。
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_at: Option<String>,
    pub state: RecentProjectState,
    /// 使えない・読み取り専用の理由（表示用）。
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// 録音の入力デバイス（UX-06）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct InputDeviceView {
    /// `SetInputDevice` に渡す ID（OS が付けるもの。次回も同じデバイスを選ぶ）。
    pub id: String,
    pub name: String,
    /// OS の既定の入力デバイス。
    pub is_default: bool,
    /// 既定の録音形式（取得できなければ無し）。
    pub channels: Option<u16>,
    pub sample_rate: Option<u32>,
    /// PC の出力音を取る入力（ループバック）。マイクと分けて並べる。
    #[serde(default)]
    pub loopback: bool,
}

/// 入力デバイスの一覧と選択（UX-06）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct InputDevicesView {
    pub devices: Vec<InputDeviceView>,
    /// 選んだ入力（`SetInputDevice` の ID）。無しなら標準（`loopback_supported` なら Web会議、
    /// そうでなければ OS の既定のマイク）。
    pub selected: Option<String>,
    /// 選んだデバイスが今の一覧に無い（外れた・名前が変わった）。録音の開始は失敗する。
    pub selected_missing: bool,
    /// 一覧を取得できなかった理由。
    pub error: Option<String>,
    /// 録音に使う入力チャンネル（0 始まり）。無しならすべて。
    pub selected_channels: Option<Vec<u16>>,
    /// 入力レベルの確認中（録音はしていない）。
    pub level_test: bool,
    /// PC の出力音（ループバック）を取れるか。取れなければ一覧にループバックは無く、Web会議も選べない。
    #[serde(default)]
    pub loopback_supported: bool,
}

/// 取り込む音声を事前に調べた結果（APP-09, UX-08）。原本は読むだけで変えない。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AudioInspectionView {
    /// 調べたファイル（`ImportAudio` に渡す）。
    pub path: String,
    /// ファイル名。
    pub file_name: String,
    pub verdict: AudioVerdict,
    /// 形式の表示（例: `WAV`）。判別できなければ無し。
    pub format: Option<String>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u16>,
    /// 長さ（フレーム数）。
    #[ts(type = "number | null")]
    #[serde(with = "crate::wire::js_safe_opt", default)]
    pub frames: Option<u64>,
    #[ts(type = "number | null")]
    #[serde(with = "crate::wire::js_safe_opt", default)]
    pub size_bytes: Option<u64>,
    /// 判定の理由・注意（日本語）。
    pub message: Option<String>,
}

/// 事前検査の判定。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum AudioVerdict {
    /// 形式を判別し、先頭と末尾をデコードできた。
    Supported,
    /// デコードできたが、OS・環境のデコーダーに依る形式（M4A/AAC など）。
    EnvironmentDependent,
    /// 形式を判別できない・この形式のデコーダーが無い。
    Unsupported,
    /// 形式は分かるが、途中でデコードに失敗した（壊れている・途中で切れている）。
    Broken,
    /// ファイルを開けない（見つからない・権限が無い）。
    Unreadable,
}

/// 最近開いたプロジェクトの状態（ファイルを調べた結果。開いてみるまで確かではない）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum RecentProjectState {
    /// 開いて保存できる。
    Available,
    /// 開けるが書けない（ファイル・フォルダが読み取り専用、別の PC・アプリが編集中）。
    ReadOnly,
    /// 見つからない・読めない（消えた・移動した・ドライブや共有先に届かない）。
    Unavailable,
}

/// 開いているプロジェクト。保存の状態は `StatusView.save`。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectView {
    /// 保存先の .vdoc（まだ保存していなければ無し）。
    pub path: Option<String>,
    /// 表示名（ファイル名、無ければ取り込んだ音声の名前、どちらも無ければ「無題」）。
    pub name: String,
    /// 保存していない変更がある。
    pub dirty: bool,
    /// 保存履歴（古い順、最大 10 件）。開いた・保存した .vdoc のもの。
    pub revisions: Vec<RevisionView>,
    /// 今の文書の元の Revision（次の保存の親）。過去の Revision へ戻したらその Revision。
    pub base_revision: Option<Id16>,
    /// 読み取り専用で開いている理由（ほかの PC が編集中・ロックを確かめられない, 16.17.7）。
    /// あれば文書を変える操作と、この .vdoc への保存は `Locked`。別名で保存すると編集できる。
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub read_only: Option<String>,
    /// 題名・説明などのメタ情報（.vdoc に保存する。`SetProjectMetadata` で変える）。
    #[serde(default)]
    pub metadata: ProjectMetadataView,
    /// 変えられない情報（ID・作成日時・作成したアプリ・最後に保存した日時）。
    #[serde(default)]
    pub info: ProjectInfoView,
}

/// プロジェクトのメタ情報（.vdoc の `project.json`）。基本メタ情報とユーザー定義の項目。
/// 文字列は空なら `null`。1 行の項目は改行無しで 200 文字まで、説明と値は 4000 文字まで、
/// 参加者・タグ・ユーザー定義の項目はそれぞれ 100 件まで（重複不可）。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectMetadataView {
    /// 題名（ファイル名とは別に付ける）。
    #[serde(default)]
    pub title: Option<String>,
    /// 説明・概要（複数行）。
    #[serde(default)]
    pub description: Option<String>,
    /// 作成者・担当者。
    #[serde(default)]
    pub author: Option<String>,
    /// 録音開始時刻（自由な書き方。画面は `YYYY-MM-DDTHH:MM` で入れる）。録音を始めると本体が入れる。
    #[serde(default)]
    pub recorded_at: Option<String>,
    /// 録音終了時刻（書き方は `recordedAt` と同じ）。録音を終えると本体が入れる。
    #[serde(default)]
    pub recorded_end_at: Option<String>,
    /// 収録場所。
    #[serde(default)]
    pub location: Option<String>,
    /// 参加者。
    #[serde(default)]
    pub participants: Vec<String>,
    /// タグ。
    #[serde(default)]
    pub tags: Vec<String>,
    /// ユーザー定義の項目（並び順を保つ）。
    #[serde(default)]
    pub custom: Vec<MetadataFieldView>,
}

/// ユーザー定義のメタ情報 1 件。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct MetadataFieldView {
    pub key: String,
    pub value: String,
}

/// プロジェクトの変えられない情報。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectInfoView {
    pub project_id: String,
    /// 作成した時刻（UTC, ISO 8601）。
    pub created_at: String,
    /// 作成したアプリと版（例: `desktop-asr 0.9.0`）。
    pub created_by: String,
    /// 最後に保存した時刻（まだ保存していなければ無し）。
    #[serde(default)]
    pub updated_at: Option<String>,
}

/// 保存履歴の 1 件（16.34.7）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RevisionView {
    pub id: Id16,
    /// 元にした Revision（枝刈りで消えていれば無し）。
    pub parent: Option<Id16>,
    /// 保存した時刻（UTC, ISO 8601）。
    pub created_at: String,
    /// 保存世代（1 から）。
    #[ts(type = "number")]
    #[serde(with = "crate::wire::js_safe")]
    pub generation: u64,
    /// 親から変わった部分。
    pub changed: Vec<RevisionPart>,
    /// 注記（復旧したものを保存したときの復旧元など, 16.26.4）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub note: Option<String>,
}

/// Revision で変わった部分。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum RevisionPart {
    Chunks,
    Transcript,
    Alignment,
    Speakers,
    Lineage,
}

/// バックアップの状態（10.3・16.19.14）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BackupsView {
    /// 置き場を使える。
    pub available: bool,
    /// 使えない理由。
    pub reason: Option<String>,
    /// 自動バックアップの周期（分）。
    pub interval_minutes: u32,
    /// 自動保存の間隔（分, 10.2）。無ければ自動保存しない（既定）。保存先のあるプロジェクトだけが対象。
    #[ts(optional)]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autosave_minutes: Option<u32>,
    /// 作成中。
    pub running: bool,
    /// 開いているプロジェクトの有効な世代（古い順、最大 10 件）。
    pub items: Vec<BackupView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BackupView {
    pub id: String,
    pub created_at: String,
    /// バックアップした時点の保存世代（履歴が無ければ 0）。
    #[ts(type = "number")]
    #[serde(with = "crate::wire::js_safe")]
    pub generation: u64,
    #[ts(type = "number")]
    #[serde(with = "crate::wire::js_safe")]
    pub size: u64,
    /// バックアップした .vdoc の場所（復元先の既定）。
    pub source: String,
}

/// 残った保存の一時ファイル。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LeftoverView {
    pub id: String,
    /// 一時ファイルの場所。
    pub path: String,
    /// 保存しようとしていた .vdoc。
    pub target: String,
    /// .vdoc として検査に通った（回収できる）。
    pub verified: bool,
    /// 検査に通らなかった理由。
    pub problem: Option<String>,
    /// 中身の更新時刻（検査に通ったときだけ）。
    pub updated_at: Option<String>,
}

/// 復旧できるものの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum RecoveryKind {
    /// 録音ファイル（音声）。
    Recording,
    /// 未保存の編集（本文・話者・構造, 16.26.3）。
    Edits,
    /// 同じ録音から来た音声と未保存の編集。1 つの文書として戻す（v0.47.0）。
    RecordingWithEdits,
}

/// 異常終了で残った録音・未保存の編集。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryView {
    pub id: String,
    /// 種類（無ければ録音, v0.20.0 より前と同じ）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub kind: Option<RecoveryKind>,
    /// 録音ファイル・編集の記録の場所。
    pub path: String,
    /// 編集の元の .vdoc（保存したことのあるプロジェクトのとき）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub project_path: Option<String>,
    /// プロジェクトの題名（編集のとき）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[ts(optional)]
    pub title: Option<String>,
    /// 録音を始めた・編集を最後に記録した日時（ISO 8601）。
    pub created_at: Option<String>,
    pub sample_rate: u32,
    pub channels: u16,
    /// 音声の有効な範囲（最後に永続化を確かめた位置までのフレーム数）。
    #[ts(type = "number")]
    #[serde(with = "crate::wire::js_safe")]
    pub frames: u64,
    /// 捨てた末尾（書きかけ・破損）のバイト数。
    #[ts(type = "number")]
    #[serde(with = "crate::wire::js_safe")]
    pub discarded_bytes: u64,
    /// 開けない理由（あれば復旧できない。削除だけできる）。
    pub problem: Option<String>,
}

/// 再生状態。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackView {
    pub mode: PlaybackMode,
    pub loop_mode: LoopMode,
    /// A-B ループの点。
    pub loop_a: Option<SamplePos>,
    pub loop_b: Option<SamplePos>,
    /// 一時停止・頭出しの位置（次に鳴らす位置。再生中は無し: 位置はストリームで届く）。
    pub cue: Option<SamplePos>,
    /// 本文のキャレットが属する Segment（発話ループの対象・再生の始まり）。
    pub segment_id: Option<Id16>,
    /// 再生速度（0.5〜5.0）。
    pub rate: f32,
    /// 音量（0.0〜1.0、0 はミュート）。
    pub volume: f32,
}

/// 声紋ストア（正本は ASR ライブラリの暗号化声紋ストア, 16.37.3）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct VoiceprintLibraryView {
    pub state: VoiceprintStoreState,
    pub profiles: Vec<VoiceprintProfileView>,
    /// 書き込み・読み込みの途中（終わると次の `VoiceprintsChanged` が届く）。
    pub working: bool,
    /// 声紋ストアのバックアップ（新しい順）。
    pub backups: Vec<VoiceprintBackupView>,
}

/// 声紋ストアのバックアップの 1 世代。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct VoiceprintBackupView {
    pub id: String,
    /// 作成日時（UTC, ISO 8601）。
    pub created_at: String,
    pub kind: VoiceprintBackupKind,
    /// その時点の人数。
    pub profiles: u32,
}

/// 声紋ストアのバックアップの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum VoiceprintBackupKind {
    /// 暗号化されたストアの写し（この PC・この利用者の鍵でだけ戻せる）。
    Device,
    /// パスフレーズで封印（別の PC でも同じパスフレーズで戻せる）。
    Passphrase,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum VoiceprintStoreState {
    /// 読み込み中。
    Loading,
    Ready,
    /// 機能ごと使えない（ASR ライブラリが無い、暗号化できない環境）。平文に退避しない。
    Unavailable {
        reason: String,
    },
    /// ファイルを開けない（別のユーザー・PC、鍵が無い、改ざん）。上書きしない。
    AccessDenied {
        reason: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct VoiceprintProfileView {
    pub id: String,
    pub display_name: String,
    /// 声紋のサンプル数（約 3 秒ごとに 1 つ）。
    pub samples: u32,
    pub seconds: f64,
    /// 識別に使うか。
    pub active: bool,
}

/// 高頻度ストリーム。間引いてよい。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(tag = "type")]
pub enum StreamEvent {
    PlaybackPosition {
        position: SamplePos,
    },
    /// チャンネル別の入力レベル（dBFS）。
    InputLevel {
        channels: Vec<f32>,
    },
    /// 未永続化区間を保存済みと表示しないため、両方の境界を送る。
    #[serde(rename_all = "camelCase")]
    RecordingHead {
        captured_until: SamplePos,
        persisted_until: SamplePos,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum NoticeLevel {
    Info,
    Warning,
    Error,
}

/// 成熟度を表示する機能（ui-state-contract §3.5）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum FeatureKey {
    Normalization,
    ContextCorrection,
    Diarization,
    Voiceprint,
    EnglishModel,
    ArrayMode,
    HotwordsLive,
    DictionaryLive,
}

/// 機能の成熟度（R3: 未検証・実験的な機能を標準機能と見せない）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FeatureState {
    Available,
    Experimental,
    ModelDependent,
    Unverified,
    Unavailable { reason: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
pub struct FeatureEntry {
    pub key: FeatureKey,
    pub state: FeatureState,
}

/// ASR 設定（アプリ共通, 16.20.3）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[allow(clippy::struct_excessive_bools)] // 共通の値・上書き・実際の値をそのまま UI へ渡す
pub struct AsrSettingsView {
    /// 英語認識（既定は無効, 16.37.5）。有効なら英語モデルを読み込み、無効なら解放する。
    pub english: bool,
    /// 英語認識を使えない理由（英語モデルが無いなど）。あれば有効にできない。
    pub english_unavailable: Option<String>,
    /// 正文化（既定は有効, 16.37.1）。
    pub normalize: bool,
    /// 開いているプロジェクトでの上書き（無ければアプリ共通の値）。
    pub project_english: Option<bool>,
    pub project_normalize: Option<bool>,
    /// 実際に使う値（上書き、無ければアプリ共通の値）。英語モデルが無ければ英語認識は使われない。
    pub effective_english: bool,
    pub effective_normalize: bool,
    /// プロジェクトで使う追加辞書（優先する順）。
    pub project_dictionaries: Vec<ProjectDictionaryView>,
    /// 話者識別（アプリ共通・上書き・実際の値）。
    pub speakers: bool,
    pub project_speakers: Option<bool>,
    pub effective_speakers: bool,
    /// 既知話者の限定（無ければ限定しない）。`available` はこの PC の声紋ストアに居るか。
    pub known_speakers: Option<Vec<ProjectDictionaryView>>,
    /// 本文の修正から用語の候補（`TermSuggested`）を出すか（既定は有効）。
    pub suggest_terms: bool,
    /// 認識経過表示（既定は無効）。無効なら `PartialUpdated` は届かない。
    pub live_partials: bool,
    /// 認識モード（アプリ共通, UX-07）。
    pub recognition_mode: crate::RecognitionMode,
    /// 選んだモードがそのまま働かない理由（1 チャンネルの音声では mix と同じ、など）。
    pub recognition_mode_note: Option<String>,
    /// 直近の認識でライブラリが選んだ入力の扱い（`mix` / `separate` / `array`。auto の判定結果）。
    /// まだ認識していない、またはライブラリが報告しなければ無し。
    pub input_mode_used: Option<String>,
    /// 認識モードのプロジェクトでの上書き（無ければアプリ共通の値, A5）。
    pub project_recognition_mode: Option<crate::RecognitionMode>,
    /// 実際に使う認識モード（上書き、無ければアプリ共通）。
    pub effective_recognition_mode: crate::RecognitionMode,
    /// 主言語（言語識別が不確実なときに使う言語）。
    pub primary_language: String,
    /// 主言語に選べる言語（使えないものは理由つき）。
    pub languages: Vec<LanguageOption>,
    pub hotwords: Vec<String>,
    /// モデルが書けない文字を含むため使われないホットワード。
    pub rejected_hotwords: Vec<String>,
    /// 英語認識・正文化・辞書のエンジンへの適用。
    pub engine: SettingsApply,
    /// ホットワードのエンジンへの適用。
    pub hotwords_apply: SettingsApply,
    /// 設定・辞書を保存できない理由（あれば変更はアプリを閉じると失われる）。
    pub storage_problem: Option<String>,
    /// 設定で決めた編集者名（決めていなければ空。実際に残る名前はこれ、空なら `default_editor_name`）。
    pub editor_name: String,
    /// 設定で名前を決めていないときの名前（OS のログイン名）。
    pub default_editor_name: String,
    /// 発話単位の変更履歴を .vdoc に残すか（既定は有効）。
    pub record_changes: bool,
}

/// 主言語の選択肢。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct LanguageOption {
    /// 言語コード（`ja`・`en`）。
    pub code: String,
    /// 表示名（日本語）。
    pub label: String,
    /// 主言語にできない理由（無ければ選べる）。
    pub unavailable: Option<String>,
}

/// 設定のエンジンへの適用の状態。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SettingsApply {
    /// エンジンに反映済み（または反映するエンジンが無い）。
    Applied,
    /// 録音・認識が終わってから反映する。
    WaitingForIdle,
    /// 反映中（エンジンの作り直し・モデルの読み込み）。
    Applying,
    /// 反映できなかった（前の設定のまま）。
    Failed { reason: String },
}

/// アプリ管理 DB のバックアップ（16.19.14）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AppDbBackupsView {
    /// 作れない理由（暗号化できない環境・置き場が無いなど）。あれば作らない。
    pub unavailable: Option<String>,
    /// 作成中。
    pub working: bool,
    /// 有効な世代（新しい順）。
    pub items: Vec<AppDbBackupView>,
}

/// バッチ文字起こし（APP-10, ADR-0006）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BatchView {
    /// 使えない理由（アプリ管理領域・認識エンジンが無い、記録を開けない）。あれば操作を受けない。
    pub unavailable: Option<String>,
    /// バッチ全体の一時停止。
    pub paused: bool,
    /// リアルタイム処理を優先するための制限。
    pub throttle: BatchThrottle,
    /// 前回の出力先（次の登録の初期値）。
    pub last_output_dir: Option<String>,
    /// 投入順。
    pub jobs: Vec<BatchJobView>,
    /// 完了した数と、取り消しを除いた総数（全体進捗, 16.32）。
    pub completed: u32,
    pub total: u32,
}

/// リアルタイム処理を優先するためのバッチの制限（16.15）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum BatchThrottle {
    /// 制限なし。
    Full,
    /// 縮退（録音・画面の認識中。実時間の速さまで）。
    Reduced,
    /// 待機（画面の認識が遅れている）。
    Waiting,
}

/// バッチの 1 件。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct BatchJobView {
    pub id: String,
    pub input_path: String,
    pub input_name: String,
    pub output_dir: String,
    /// 公開した成果物（完了のとき）。
    pub output_path: Option<String>,
    pub state: BatchJobState,
    /// 処理中の段階。
    pub stage: Option<BatchStage>,
    /// 実測した進捗だけ（測れない段階は不定）。完了は公開後に限る。
    pub progress: crate::common::Progress,
    pub error: Option<String>,
    /// 実行した回数。
    pub attempts: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum BatchJobState {
    Queued,
    Running,
    /// 成果物の公開中（処理中として見せてよい）。
    Publishing,
    /// 認識は終わったが、成果物を公開し終えたことを確かめられない（説明は `error`）。`RetryBatchJob` は
    /// 認識し直さずに続きを行う。入力の再指定はできない。
    Unconfirmed,
    Completed,
    Failed,
    /// 中断（再開時に先頭から処理する）。
    Interrupted,
    Cancelled,
    /// 入力ファイルが無い・変わった（再指定待ち）。
    NeedsInput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum BatchStage {
    /// 入力の確認。
    Checking,
    /// 音声の読み込み・前処理・認識。
    Recognizing,
    /// 保存・検証・公開。
    Saving,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum FileOperation {
    Open,
    Save,
}

/// .vdoc の読み書きの進み具合。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct FileProgressView {
    /// ファイル名（フォルダーは含まない）。
    pub name: String,
    pub stage: FileStage,
    /// 実測した分だけ（測れない段階は不定）。
    pub progress: crate::common::Progress,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub enum FileStage {
    /// 先に動いている処理（自動バックアップ）が終わるのを待っている。
    Waiting,
    Reading,
    Writing,
    /// ディスクへの書き出しを待っている。
    Syncing,
    /// 書いた内容を読み直して確かめている。
    Verifying,
    /// 音声の手元の写しを用意している。
    Caching,
    /// 読み終えた内容を画面に出す準備をしている。
    Preparing,
}

/// アプリ管理 DB のバックアップの 1 世代。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AppDbBackupView {
    pub id: String,
    /// 作成日時（UTC, ISO 8601）。
    pub created_at: String,
    /// その時点の辞書の数と語の数。
    pub dictionaries: u32,
    pub terms: u32,
}

/// プロジェクトが使う追加辞書。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct ProjectDictionaryView {
    pub id: String,
    /// この PC の辞書の名前（無ければプロジェクトに記録した名前）。
    pub name: String,
    /// この PC に辞書がある（無ければ使わない。別の PC で作ったプロジェクトなど）。
    pub available: bool,
}

/// 辞書の一覧の 1 行。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct DictionaryView {
    pub id: String,
    pub name: String,
    /// 共通辞書（全プロジェクトで常に使う。消せない）。
    pub common: bool,
    pub term_count: u32,
}
