import { describe, expect, it } from "vitest";
import { noticeTitle } from "./noticeLabels.ts";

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
