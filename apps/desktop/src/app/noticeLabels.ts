/** Notice / 拒否コードの利用者向け見出し（内部コードは詳細にだけ）。 */

const NOTICE_TITLES: Record<string, string> = {
  saved: "保存しました",
  saveFailed: "保存に失敗しました",
  saveFailedFull: "保存に失敗しました（空き容量不足）",
  saveFailedDenied: "保存に失敗しました（権限なし）",
  saveFailedBusy: "保存に失敗しました（使用中）",
  saveFailedMissing: "保存に失敗しました（保存先なし）",
  saveConflict: "保存の競合",
  editJournalFailed: "自動記録を書けません",
  editJournalRecovered: "自動記録を再開しました",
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
  batchEnqueued: "一括処理に登録しました",
  batchFinished: "一括処理が完了しました",
  batchJobFailed: "一括処理に失敗しました",
  batchJobNeedsInput: "一括処理に入力が必要です",
  batchRecoveryFailed: "一括処理を再開できません",
  batchRestored: "一括処理の状態を復元しました",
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
  dictionaryCsvImported: "CSV から辞書に取り込みました",
  dictionaryTermsTransferred: "辞書の語を移動・コピーしました",
  recordingDeviceChanged: "マイクが変わったため一時停止しました",
  recordingDeviceRestored: "入力デバイスを開き直しました",
  recordingAutoResumed: "録音を自動で再開しました",
  inputLevelTestStopped: "入力レベルの確認を止めました",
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
  audioExported: "音声を書き出しました",
  audioExportFailed: "音声を書き出せませんでした",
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
  voiceprintQualityLow: "声紋の登録に使う音声の品質が足りません",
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
