import type { NoticeLevel } from "@desktop-asr/contract";
import { hasNoticeGuide } from "./noticeGuide.ts";
import type { NoticeItem } from "./useDocumentSession.ts";

/** 画面に同時に浮かべる知らせの上限。 */
export const MAX_NOTICES = 5;
/** ステータスバーに残す知らせの上限。古いものから消える。 */
export const MAX_ATTENTION = 50;

/** 浮かべておく時間。読む量の多い「確認が必要」は長くする。 */
export const FADE_AFTER_MS = 5_000;
export const ATTENTION_FADE_AFTER_MS = 12_000;

/** IPC で届いた Notice（`CoreEvent` の `Notice`）。 */
export interface NoticePayload {
  level: NoticeLevel;
  code: string;
  message: string;
}

/** 失敗ではないが、利用者の判断が要る知らせ。 */
const ASKS = new Set(["termSuggested", "leftoversFound", "batchJobNeedsInput"]);

/** 後から届くと、済んだことになる知らせ。 */
const RESOLVES: Record<string, readonly string[]> = {
  saved: [
    "saveFailed",
    "saveFailedFull",
    "saveFailedDenied",
    "saveFailedBusy",
    "saveFailedMissing",
    "saveConflict",
  ],
  editJournalRecovered: ["editJournalFailed"],
  recordingPersistRecovered: ["recordingPersistFailed", "recordingUnsaved"],
  recordingInputRestored: ["recordingInputPartial"],
  recordingAutoResumed: ["recordingDeviceChanged"],
};

/**
 * 確認が必要な知らせか。浮かんだ表示が消えた後も、ステータスバーの件数に残す。
 * 失敗・警告と、判断の要るもの。操作のその場の返事（code "ui" の警告）は知らせるだけ。
 */
export function needsAttention(notice: Pick<NoticeItem, "code" | "level">): boolean {
  return (
    notice.level === "error" ||
    (notice.level === "warning" && notice.code !== "ui") ||
    ASKS.has(notice.code) ||
    hasNoticeGuide(notice.code)
  );
}

/**
 * 知らせを末尾に足す。同じコード・本文の知らせが既にあれば、それを外して末尾に
 * 1 件だけ出す（重なって届いても重複表示しない）。知らせるだけのものは上限を超えた
 * 古いものから外し、確認が必要なものは残す。
 */
export function appendNotice(
  current: readonly NoticeItem[],
  notice: NoticeItem,
): NoticeItem[] {
  const resolved = Object.hasOwn(RESOLVES, notice.code) ? RESOLVES[notice.code]! : [];
  const all = [
    ...current.filter(
      (n) =>
        !resolved.includes(n.code) &&
        (n.code !== notice.code || n.message !== notice.message),
    ),
    notice,
  ];
  const newest = (limit: number, attention: boolean) =>
    all.filter((n) => needsAttention(n) === attention).slice(-limit);
  const kept = new Set([...newest(MAX_NOTICES, false), ...newest(MAX_ATTENTION, true)]);
  return all.filter((n) => kept.has(n));
}

/** 浮かべる知らせ（新しいものから上限まで、届いた順）。 */
export function floatingNotices(current: readonly NoticeItem[]): NoticeItem[] {
  return current.filter((n) => !n.faded).slice(-MAX_NOTICES);
}

/** 浮かべる時間が過ぎた: 確認が必要なものは件数に残し、ほかは外す。 */
export function fadeNotice(current: readonly NoticeItem[], id: number): NoticeItem[] {
  return current.flatMap((n) =>
    n.id !== id ? [n] : needsAttention(n) ? [{ ...n, faded: true }] : [],
  );
}

/** IPC の Notice を画面の知らせにする（未知の水準は「お知らせ」扱いの info）。 */
export function noticeFromPayload(id: number, payload: NoticePayload): NoticeItem {
  const level: NoticeLevel =
    payload.level === "error" || payload.level === "warning"
      ? payload.level
      : "info";
  return {
    id,
    level,
    code: typeof payload.code === "string" ? payload.code : "",
    message: typeof payload.message === "string" ? payload.message : "",
  };
}

/** 閉じた知らせを外す（他の知らせはそのまま）。 */
export function removeNotice(
  current: readonly NoticeItem[],
  id: number,
): NoticeItem[] {
  return current.filter((item) => item.id !== id);
}
