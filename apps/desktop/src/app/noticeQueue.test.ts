import { describe, expect, it } from "vitest";
import { appendNotice, fadeNotice, floatingNotices, needsAttention } from "./noticeQueue.ts";
import type { NoticeItem } from "./useDocumentSession.ts";

const notice = (id: number, level: NoticeItem["level"], code: string): NoticeItem => ({
  id,
  level,
  code,
  message: `${id}`,
});

describe("知らせの分け方", () => {
  it("失敗・警告と判断の要るものは確認が必要、結果の報告と操作の返事は知らせるだけ", () => {
    expect(needsAttention({ level: "error", code: "ui" })).toBe(true);
    expect(needsAttention({ level: "warning", code: "recordingGaps" })).toBe(true);
    expect(needsAttention({ level: "info", code: "termSuggested" })).toBe(true);
    expect(needsAttention({ level: "info", code: "saved" })).toBe(false);
    expect(needsAttention({ level: "info", code: "reRecognitionDone" })).toBe(false);
    expect(needsAttention({ level: "warning", code: "ui" })).toBe(false);
  });

  it("時間が過ぎると浮かべなくなり、確認が必要なものだけ残る", () => {
    let list = [notice(1, "info", "saved"), notice(2, "error", "saveFailed")];
    list = fadeNotice(fadeNotice(list, 1), 2);
    expect(floatingNotices(list)).toEqual([]);
    expect(list.map((n) => n.id)).toEqual([2]);
  });

  it("直ったと届いたら、その失敗を外す", () => {
    const list = appendNotice(
      [notice(1, "error", "saveFailedFull"), notice(2, "error", "asrFailed")],
      notice(3, "info", "saved"),
    );
    expect(list.map((n) => n.id)).toEqual([2, 3]);
  });
});
