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
};

export function noticeTitle(code: string): string {
  return NOTICE_TITLES[code] ?? "お知らせ";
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
