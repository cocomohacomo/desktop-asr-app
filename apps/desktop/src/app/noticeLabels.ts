/** Notice / 拒否コードの利用者向け見出し（内部コードは詳細にだけ）。 */

const NOTICE_TITLES: Record<string, string> = {
  saved: "保存しました",
  saveFailed: "保存に失敗しました",
  saveConflict: "保存の競合",
  readOnly: "読み取り専用",
  recoveryApplied: "録音を復旧しました",
  editsRecovered: "編集を復旧しました",
  recoveryDeferred: "後で確認します",
  recognitionStarted: "文字起こしを開始しました",
  termSuggested: "辞書への追加候補",
  asrInitWarnings: "認識の準備で警告があります",
  autosaveUpdated: "自動保存の設定を更新しました",
  backupRestored: "バックアップから復元しました",
  appDbBackedUp: "設定・辞書をバックアップしました",
  appDbBackupFailed: "設定・辞書のバックアップに失敗しました",
  appDbRecovered: "設定・辞書をバックアップから復元しました",
  appDbRecoveryFailed: "設定・辞書を復元できません",
  appDbRestored: "設定・辞書を戻しました",
  appDbRestoreFailed: "設定・辞書を戻せません",
  appDbRestoreFinished: "設定・辞書の復元を完了しました",
  appDbRestoreRolledBack: "設定・辞書を復元前に戻しました",
  appDbRestoreStuck: "設定・辞書のデータベースを開けません",
  asrCatchUp: "取りこぼした区間を認識し直しました",
  asrFailed: "認識に失敗しました",
  asrFinalNoTime: "時刻のない認識結果",
  asrFinalRejected: "認識結果を反映できません",
  asrInputLost: "認識が追いつかず区間を取りこぼしました",
  asrLostHead: "認識の先頭を取りこぼしました",
  asrUnavailable: "認識を使えません",
  audioCacheFailed: "音声の準備に失敗しました",
  backupCreated: "バックアップを作りました",
  backupFailed: "バックアップに失敗しました",
  backupMadeRoom: "古いバックアップを消しました",
  backupUnavailable: "バックアップを使えません",
  backupUnchanged: "変更がないためバックアップを作りませんでした",
  batchJobFailed: "一括処理に失敗しました",
  batchJobNeedsInput: "一括処理に入力が必要です",
  batchRecoveryFailed: "一括処理を再開できません",
  batchStateNotSaved: "一括処理の状態を保存できません",
  dictionaryNotWritten: "辞書を保存できません",
  engineConfigFailed: "認識の設定に失敗しました",
  leftoverRecovered: "一時ファイルから回収しました",
  leftoversFound: "残った一時ファイルがあります",
  playbackFailed: "再生できません",
  playbackStopped: "再生を止めました",
  playbackTargetRemoved: "再生していた区間がなくなりました",
  reRecognitionCancelled: "再認識を取り消しました",
  reRecognitionDone: "再認識が終わりました",
  reRecognitionFailed: "再認識に失敗しました",
  reRecognitionRejected: "再認識できません",
  recordingDeviceLost: "録音デバイスが外れました",
  recordingGapMetadataUnreadable: "録音の欠落情報を読めません",
  recordingGaps: "録音に欠落区間があります",
  recordingOverrun: "録音の入力が一部欠落しました",
  recordingPersistFailed: "録音を保存できません",
  recordingPersistRecovered: "録音の保存が回復しました",
  recordingSpilled: "録音を退避先へ保存しています",
  recordingTailWritten: "録音の末尾を書き込みました",
  recordingUnsaved: "録音の一部が未保存です",
  recordingUnsavedLimit: "未保存の録音が上限に達しました",
  recoveryOpened: "復旧したプロジェクトを開きました",
  revisionRestored: "以前の版に戻しました",
  settingsExported: "設定を書き出しました",
  settingsImported: "設定を読み込みました",
  settingsNotSaved: "設定を保存できません",
  settingsUnavailable: "設定を使えません",
  voiceprintAccessDenied: "声紋を使う許可がありません",
  voiceprintBackedUp: "声紋をバックアップしました",
  voiceprintBackupFailed: "声紋のバックアップに失敗しました",
  voiceprintBusy: "声紋の処理中です",
  voiceprintEnrolled: "声紋を登録しました",
  voiceprintFailed: "声紋の処理に失敗しました",
  voiceprintModelMissing: "声紋のモデルがありません",
  voiceprintNotFound: "声紋が見つかりません",
  voiceprintReadFailed: "声紋を読めません",
  voiceprintRestored: "声紋を戻しました",
  voiceprintTooShort: "声紋の登録には音声が短すぎます",
};

export function noticeTitle(code: string): string {
  // 未知のコード（新しい版の知らせ・"constructor" のような名前）は汎用の見出しにする。
  // 継承したプロパティを見出しとして使わない。
  return Object.hasOwn(NOTICE_TITLES, code)
    ? (NOTICE_TITLES[code] ?? "お知らせ")
    : "お知らせ";
}

/** 見出しと本文が実質同じなら本文を出さない（§15.3）。 */
export function shouldShowNoticeMessage(
  title: string,
  message: string,
): boolean {
  const normalize = (value: string) =>
    value.replace(/[。．.！!？?\s]/g, "").toLowerCase();
  const a = normalize(title);
  const b = normalize(message);
  if (!b) return false;
  return a !== b;
}

export interface NoticeGuidance {
  impact: string;
  preserved: string;
  nextAction: string;
}

/** APP-17: Explain consequence, preservation status, and the next safe action. */
const NOTICE_GUIDANCE: Record<string, NoticeGuidance> = {
  saveFailed: {
    impact: "今回の変更は保存先へ反映されていません。",
    preserved: "保存前のプロジェクトファイルを上書きしない状態で保持します。",
    nextAction: "保存先の空き容量・アクセス権を確認し、別名保存または再保存してください。",
  },
  saveConflict: {
    impact: "保存先が外部で変更されています。自動上書きは行いません。",
    preserved: "現在の編集内容と保存先の既存ファイルを別々に保持します。",
    nextAction: "保存先の状態を確認し、必要なら別名で保存してください。",
  },
  recordingPersistFailed: {
    impact: "録音音声の永続化に失敗しています。録音の継続は安全ではありません。",
    preserved: "最後に永続化が確認された位置より後ろを、保存済みと見なさないでください。",
    nextAction: "録音を安全停止し、ステータスバーの永続化位置とホームの復旧一覧を確認してください。",
  },
  recordingUnsaved: {
    impact: "録音の一部がまだ永続化されていません。",
    preserved: "永続化済みの音声範囲は保全対象です。未永続化分は保存済みではありません。",
    nextAction: "録音を停止し、永続化位置を確認してください。異常終了後は復旧一覧を確認してください。",
  },
  recordingUnsavedLimit: {
    impact: "未永続化データが上限に達しました。録音継続を制限します。",
    preserved: "最後に永続化が確認された音声範囲を保全対象とします。",
    nextAction: "録音を停止し、ディスク容量と保存先へのアクセスを確認してください。",
  },
  recordingDeviceLost: {
    impact: "入力デバイスが切断され、録音入力が止まりました。",
    preserved: "切断前に永続化された音声範囲を保持します。",
    nextAction: "デバイスを再接続し、入力レベルを確認してから録音を再開してください。",
  },
  asrInputLost: {
    impact: "認識処理が音声入力に追いつかず、一部区間を取りこぼしました。",
    preserved: "録音音声と既に確定した文字起こしデータは別に保持します。",
    nextAction: "録音音声を確認し、対象区間を再認識してください。",
  },
  batchJobFailed: {
    impact: "このファイルのジョブが失敗しました。他のジョブとは独立しています。",
    preserved: "完了済みの成果物と入力ファイルは変更しません。",
    nextAction: "エラー内容を確認し、このジョブだけ再試行するか入力ファイルを再指定してください。",
  },
  appDbRecoveryFailed: {
    impact: "設定・辞書のバックアップから復元できませんでした。",
    preserved: "壊れたデータベースとバックアップ世代は自動削除しません。",
    nextAction: "表示された保存先とエラーを記録し、別のバックアップ世代の状態を確認してください。",
  },
  asrUnavailable: {
    impact: "文字起こしエンジンを利用できません。編集・保存機能とは分離されています。",
    preserved: "既存のプロジェクトと音声原本は認識エンジンの失敗によって変更しません。",
    nextAction: "診断ログでモデル・DLL・実行環境の状態を確認してください。",
  },
};

export function noticeGuidance(code: string): NoticeGuidance | null {
  return Object.hasOwn(NOTICE_GUIDANCE, code)
    ? (NOTICE_GUIDANCE[code] ?? null)
    : null;
}
