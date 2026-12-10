import { describe, expect, it } from "vitest";
import { noticeGuidance, noticeTitle, shouldShowNoticeMessage } from "./noticeLabels.ts";

describe("noticeTitle", () => {
  it("既知コードは利用者向け見出しにする", () => {
    expect(noticeTitle("saved")).toBe("保存しました");
    expect(noticeTitle("asrInitWarnings")).toBe(
      "認識の準備で警告があります",
    );
  });

  it("未知コードは汎用見出しにする", () => {
    expect(noticeTitle("unknownCode")).toBe("お知らせ");
  });
});

describe("shouldShowNoticeMessage", () => {
  it("見出しと本文が同じなら出さない", () => {
    expect(shouldShowNoticeMessage("保存しました", "保存しました。")).toBe(
      false,
    );
  });

  it("違う本文なら出す", () => {
    expect(
      shouldShowNoticeMessage("読み取り専用", "ほかの PC が編集中です。"),
    ).toBe(true);
  });
});


describe("noticeGuidance", () => {
  it("provides four-part recovery guidance for critical data errors", () => {
    const recording = noticeGuidance("recordingPersistFailed");
    expect(recording).not.toBeNull();
    expect(recording?.impact).toContain("永続化");
    expect(recording?.preserved).toContain("保存済み");
    expect(recording?.nextAction).toContain("録音を安全停止");

    const save = noticeGuidance("saveConflict");
    expect(save?.impact).toContain("自動上書き");
    expect(save?.preserved).toContain("別々に保持");
    expect(save?.nextAction).toContain("別名");
  });

  it("does not invent recovery steps for unknown notice codes", () => {
    expect(noticeGuidance("futureUnknownNotice")).toBeNull();
  });
});
