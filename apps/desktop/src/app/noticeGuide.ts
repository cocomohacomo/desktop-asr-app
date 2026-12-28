import type { NoticeLevel, RejectCode } from "@desktop-asr/contract";

/**
 * エラー・警告の共通説明（UX-13）。何が起きたか（見出し・本文）に加えて、
 * 影響（何ができない・何が起きた）、データの状態（何が守られているか）、次の操作を示す。
 * データの状態は確かに言えるものだけを書く（言えないコードは `preserved` を持たない）。
 */
export interface NoticeGuide {
  impact: string;
  preserved?: string;
  next: string;
  /** 次の操作へ 1 クリックで進むボタン（C1）。無ければ説明だけ。 */
  action?: NoticeAction;
}

/** 知らせから進める次の操作。画面側（AppShell）が実行する。 */
export type NoticeAction = "saveAs" | "openAsrSettings" | "openSettings";

export const NOTICE_ACTION_LABELS: Record<NoticeAction, string> = {
  saveAs: "別名で保存",
  openAsrSettings: "認識設定を開く",
  openSettings: "設定を開く",
};

const SAVED_FILE = "保存済みのプロジェクトファイルは変わりません。";
const EDITS_KEPT =
  "編集内容はこのアプリの中に残っています（閉じる前に保存してください）。";
const SETTINGS_KEPT = "設定・辞書は変わりません。";
const NOTHING_CHANGED = "この操作では何も変更していません。";

const GUIDES: Record<string, NoticeGuide> = {
  saveFailed: {
    impact: "プロジェクトを保存できませんでした。",
    preserved: `${SAVED_FILE}${EDITS_KEPT}`,
    next: "保存先の空き容量・書き込み権限を確かめて保存し直すか、別名で保存してください。",
    action: "saveAs",
  },
  saveFailedFull: {
    impact: "保存先の空き容量が足りず、保存できませんでした。",
    preserved: `${SAVED_FILE}${EDITS_KEPT}`,
    next: "不要なファイルを消して空きを作ってから保存し直すか、別のドライブへ別名で保存してください。",
    action: "saveAs",
  },
  saveFailedDenied: {
    impact: "保存先に書き込む権限がなく、保存できませんでした。",
    preserved: `${SAVED_FILE}${EDITS_KEPT}`,
    next: "ファイルの読み取り専用を外すか、書き込めるフォルダーへ別名で保存してください。",
    action: "saveAs",
  },
  saveFailedBusy: {
    impact:
      "保存先のファイルをほかのアプリが使用中のため、保存できませんでした。",
    preserved: `${SAVED_FILE}${EDITS_KEPT}`,
    next: "そのファイルを開いているアプリを閉じてから保存し直してください。",
    action: "saveAs",
  },
  saveFailedMissing: {
    impact:
      "保存先が見つからず、保存できませんでした（ドライブが外れた可能性があります）。",
    preserved: `${SAVED_FILE}${EDITS_KEPT}`,
    next: "ドライブをつなぎ直して保存し直すか、別の場所へ別名で保存してください。",
    action: "saveAs",
  },
  editJournalFailed: {
    impact:
      "異常終了に備えた編集の自動記録を書けません。このまま強制終了すると、最後の保存以降の編集を戻せません。",
    preserved: EDITS_KEPT,
    next: "空き容量・書き込み権限を確かめてください。間隔を空けて自動で再試行します。今のうちに保存しておくと確実です。",
  },
  saveConflict: {
    impact: "保存先のファイルがほかから変更されています。",
    preserved: `${SAVED_FILE}${EDITS_KEPT}`,
    next: "上書きせず、別名で保存してから内容を見比べてください。",
    action: "saveAs",
  },
  readOnly: {
    impact: "このプロジェクトは読み取り専用で開いています。",
    preserved: SAVED_FILE,
    next: "編集するには別名で保存してください。",
    action: "saveAs",
  },
  recordingDeviceLost: {
    impact: "録音デバイスが外れたため、録音を止めました。",
    preserved: "それまでに取得した音声は保持しています。",
    next: "デバイスをつなぎ直すか、設定の「録音の入力」で選び直してから録音を再開してください。",
    action: "openSettings",
  },
  recordingInputPartial: {
    impact: "Web会議の録音で、マイクか PC の音のどちらかを録れていません。",
    preserved: "もう片方の録音は続いています。録れていない間は無音になります。",
    next: "デバイスの接続と、OS の既定の入力・出力を確かめてください。使えるようになると自動で録音に戻します。",
  },
  recordingDeviceChanged: {
    impact: "録音デバイスを使えなくなったため、録音を一時停止しました。",
    preserved: "それまでに取得した音声は保持しています。",
    next: "新しいマイクを開き直し、声を検出したら自動で同じ文書に続けて録ります。録音を終えるときは停止してください。",
  },
  recordingPersistFailed: {
    impact: "録音は続けていますが、録音ファイルへ書き込めていません。",
    preserved: "取得した音声はメモリ上に保持しています（上限まで）。",
    next: "空き容量を確保してください。回復しない場合は録音を止めて保存してください。",
  },
  recordingUnsaved: {
    impact: "録音の一部がまだディスクに書き込まれていません。",
    preserved:
      "未保存分はメモリ上に保持し、書けるようになったら自動で書き足します。",
    next: "空き容量を確保してください（書き終えるまで保存できません）。",
  },
  recordingUnsavedLimit: {
    impact: "未保存の録音が上限に達したため、録音を止めました。",
    preserved: "取得した音声は保持しています。",
    next: "空き容量を確保してから録音を再開してください。",
  },
  recordingOverrun: {
    impact: "処理が追いつかず、録音の入力が一部欠けました。",
    preserved: "欠けた所は無音で埋め、時間がずれないようにしています。録音は続いています。",
    next: "ほかのアプリを閉じて負荷を下げてください。",
  },
  recordingGaps: {
    impact: "録音に欠落区間があります。",
    preserved: "欠落区間以外の音声は保存されています。",
    next: "波形で欠落区間を確かめ、必要なら録り直してください。",
  },
  asrFailed: {
    impact: "文字起こしが止まりました。",
    preserved: "ここまでに確定した本文と音声は残っています。",
    next: "認識設定を確かめてから、文字起こしをやり直してください。",
    action: "openAsrSettings",
  },
  asrStartNotSaved: {
    impact: "文字起こしは始まっていません。",
    preserved: "取り込んだ音声は変わりません。",
    next: "保存先の空き容量・書き込み権限・接続を確かめるか、この PC の中のフォルダーへ別名で保存してから、もう一度始めてください。",
    action: "saveAs",
  },
  asrUnavailable: {
    impact: "音声認識を使えません。",
    preserved: "録音・編集・保存はそのまま使えます。",
    next: "理由を確かめてください。同梱の音声認識が欠けているときは、ZIP 版は展開し直し、インストール版は入れ直してください。",
    action: "openAsrSettings",
  },
  asrInputLost: {
    impact: "認識が追いつかず、一部の区間を認識していません。",
    preserved: "音声は録音されています。",
    next: "録音の後でその区間を自動で再認識します。結果を確かめてください。",
  },
  audioDamaged: {
    impact: "壊れて読めない所の発話は、文字になっていません。",
    preserved: "音声ファイルは変えていません。それ以外の部分は文字起こししています。",
    next: "元の録音やコピーがあれば、壊れていないファイルを取り込んで文字起こしし直してください。",
  },
  engineConfigFailed: {
    impact: "認識の設定を反映できませんでした。",
    preserved: "前に動いた設定があれば、その設定で認識を続けます。",
    next: "認識設定を見直してください。",
    action: "openAsrSettings",
  },
  reRecognitionFailed: {
    impact: "再認識できませんでした。",
    preserved: "元の本文は変わりません。",
    next: "範囲を選び直して、もう一度再認識してください。",
  },
  playbackFailed: {
    impact: "音声を再生できません。",
    preserved: NOTHING_CHANGED,
    next: "出力デバイスを確かめてから再生し直してください。",
  },
  settingsNotSaved: {
    impact: "設定を保存できませんでした。",
    preserved: "変更はこの起動中だけ有効で、アプリを閉じると失われます。",
    next: "保存先の空き容量・権限を確かめてください。",
    action: "openSettings",
  },
  dictionaryNotWritten: {
    impact: "辞書を音声認識へ渡せませんでした。",
    preserved: "辞書ライブラリの内容は変わりません。",
    next: "空き容量を確かめてください。",
  },
  appDbBackupFailed: {
    impact: "設定・辞書のバックアップを作れませんでした。",
    preserved: `${SETTINGS_KEPT}以前のバックアップは残っています。`,
    next: "空き容量を確かめてください。",
  },
  appDbRestoreFailed: {
    impact: "設定・辞書を戻せませんでした。",
    preserved: SETTINGS_KEPT,
    next: "別の世代を選んで戻し直してください。",
    action: "openSettings",
  },
  backupFailed: {
    impact: "プロジェクトのバックアップを作れませんでした。",
    preserved: `${SAVED_FILE}以前のバックアップは残っています。`,
    next: "空き容量を確かめてください。",
  },
  batchJobFailed: {
    impact: "一括処理のジョブが失敗しました。",
    preserved: "入力の音声と、ほかのジョブの結果は変わりません。",
    next: "一括処理の画面で理由を確かめ、やり直してください。",
  },
  voiceprintAccessDenied: {
    impact: "声紋ストアを開けません（別の PC・別の利用者の鍵）。",
    preserved: "声紋ストアは変更していません。",
    next: "この PC で作ったバックアップから戻すか、パスフレーズ用のバックアップを取り込んでください。",
  },
  voiceprintFailed: {
    impact: "声紋の処理に失敗しました。",
    preserved: "声紋ストアは変更していません。",
    next: "時間をおいてやり直してください。",
  },
};

const REJECT_GUIDES: Record<RejectCode, NoticeGuide> = {
  Locked: {
    impact: "録音・認識中、または読み取り専用のため操作できません。",
    preserved: NOTHING_CHANGED,
    next: "録音・認識が終わってから、または別名で保存してから操作してください。",
  },
  Saving: {
    impact: "保存中のため操作できません。",
    preserved: NOTHING_CHANGED,
    next: "保存が終わってから操作してください。",
  },
  StaleRevision: {
    impact: "ほかの変更と重なったため反映しませんでした。",
    preserved: NOTHING_CHANGED,
    next: "最新の本文を確かめて、もう一度編集してください。",
  },
  NoValidTime: {
    impact: "時刻の無い位置では操作できません。",
    preserved: NOTHING_CHANGED,
    next: "時刻のある位置を選んでください。",
  },
  NoTargetSegment: {
    impact: "対象の発話がありません。",
    preserved: NOTHING_CHANGED,
    next: "発話を選んでください。",
  },
  SplitAtEdge: {
    impact: "先頭・末尾では分割できません。",
    preserved: NOTHING_CHANGED,
    next: "文の途中で分割してください。",
  },
  SplitTimeUndetermined: {
    impact: "音の長さが足りないため、チャンクを分けられません。",
    preserved: NOTHING_CHANGED,
    next: "前後の発話と結合してから分けてください。",
  },
  MergeNotAdjacent: {
    impact: "隣り合っていないため結合できません。",
    preserved: NOTHING_CHANGED,
    next: "隣り合う発話を選んでください。",
  },
  ChunksNotAdjacent: {
    impact: "隣り合っていないため結合できません。",
    preserved: NOTHING_CHANGED,
    next: "隣り合うチャンクを選んでください。",
  },
  SegmentsNotAdjacent: {
    impact: "同じチャンクで続く発話のあいだではないため、境界を動かせません。",
    preserved: NOTHING_CHANGED,
    next: "チャンクをまたぐ境界はチャンク境界として動かしてください。",
  },
  GraphemeBoundary: {
    impact: "文字の途中は指定できません。",
    preserved: NOTHING_CHANGED,
    next: "文字の区切りを選んでください。",
  },
  PendingEdit: {
    impact: "確定していない編集があります。",
    preserved: NOTHING_CHANGED,
    next: "編集を確定するか破棄してから操作してください。",
  },
  InvariantViolation: {
    impact: "文書の整合が取れないため反映しませんでした。",
    preserved: NOTHING_CHANGED,
    next: "操作を変えてやり直してください。",
  },
  MemoryLimited: {
    impact: "メモリが足りないため使えません。",
    preserved: NOTHING_CHANGED,
    next: "ほかのアプリを閉じるか、軽い設定に変えてください。",
    action: "openAsrSettings",
  },
  FeatureUnavailable: {
    impact: "この環境では使えない機能です。",
    preserved: NOTHING_CHANGED,
    next: "設定で機能の状態と理由を確かめてください。",
    action: "openAsrSettings",
  },
  UnknownVoiceprint: {
    impact: "声紋が見つかりません。",
    preserved: NOTHING_CHANGED,
    next: "話者ライブラリで声紋を確かめてください。",
  },
  VoiceprintBusy: {
    impact: "声紋の処理中です。",
    preserved: NOTHING_CHANGED,
    next: "処理が終わってから操作してください。",
  },
  UnsavedChanges: {
    impact: "保存していない変更があります。",
    preserved: EDITS_KEPT,
    next: "保存するか、変更を破棄してから操作してください。",
  },
  SaveLocationRequired: {
    impact: "保存先が決まっていません。",
    preserved: EDITS_KEPT,
    next: "別名で保存して保存先を選んでください。",
    action: "saveAs",
  },
  ProjectUnreadable: {
    impact: "プロジェクトを読めません。",
    preserved: "ファイルは変更していません。",
    next: "バックアップから開くか、別のファイルを選んでください。",
  },
  UnknownItem: {
    impact: "対象が見つかりません。",
    preserved: NOTHING_CHANGED,
    next: "一覧を開き直して選び直してください。",
  },
  InvalidSetting: {
    impact: "入力が規則に合いません。",
    preserved: NOTHING_CHANGED,
    next: "メッセージに従って入力を直してください。",
  },
  FileAccess: {
    impact: "ファイルを読み書きできません。",
    preserved: NOTHING_CHANGED,
    next: "場所・権限・空き容量を確かめてください。",
  },
  NotImplemented: {
    impact: "この操作はまだ使えません。",
    preserved: NOTHING_CHANGED,
    next: "ほかの方法で操作してください。",
  },
};

/** 影響と次の操作を持つ知らせか。 */
export function hasNoticeGuide(code: string): boolean {
  return Object.hasOwn(GUIDES, code);
}

/** 知らせの説明。情報（info）や対応表に無い警告は `null`、無いエラーは汎用の説明。 */
export function noticeGuide(
  code: string,
  level: NoticeLevel,
): NoticeGuide | null {
  if (Object.hasOwn(GUIDES, code)) return GUIDES[code] ?? null;
  if (level === "error") {
    return {
      impact: "操作を完了できませんでした。",
      next: "内容を確かめて、もう一度操作してください。続く場合は内部コードを添えて報告してください。",
    };
  }
  return null;
}

/** コマンドの拒否の説明。 */
export function rejectGuide(code: RejectCode): NoticeGuide {
  return REJECT_GUIDES[code];
}
