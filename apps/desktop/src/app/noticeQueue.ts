import type { NoticeLevel } from "@desktop-asr/contract";
import type { NoticeItem } from "./useDocumentSession.ts";

/** 画面に同時に出す知らせの上限。古いものから消える。 */
export const MAX_NOTICES = 5;

/** IPC で届いた Notice（`CoreEvent` の `Notice`）。 */
export interface NoticePayload {
  level: NoticeLevel;
  code: string;
  message: string;
}

/**
 * 知らせを末尾に足す。同じコード・本文の知らせが既にあれば、それを外して末尾に
 * 1 件だけ出す（重なって届いても重複表示しない）。上限を超えた古いものは外す。
 */
export function appendNotice(
  current: readonly NoticeItem[],
  notice: NoticeItem,
): NoticeItem[] {
  return [
    ...current
      .filter((n) => n.code !== notice.code || n.message !== notice.message)
      .slice(-(MAX_NOTICES - 1)),
    notice,
  ];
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
