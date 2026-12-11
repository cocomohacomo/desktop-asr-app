import { describe, expect, it } from "vitest";
import { noticeGuide, rejectGuide } from "./noticeGuide.ts";

describe("noticeGuide", () => {
  it("既知のエラーは影響・データ・次の操作を持つ", () => {
    const g = noticeGuide("saveFailed", "error");
    expect(g?.impact).toBeTruthy();
    expect(g?.preserved).toMatch("保存済み");
    expect(g?.next).toMatch("別名");
  });

  it("未知のエラーは汎用の説明で、データの状態を断言しない", () => {
    const g = noticeGuide("somethingNew", "error");
    expect(g?.next).toBeTruthy();
    expect(g?.preserved).toBeUndefined();
    expect(noticeGuide("constructor", "error")?.preserved).toBeUndefined();
  });

  it("情報と未知の警告には説明を付けない", () => {
    expect(noticeGuide("saved", "info")).toBeNull();
    expect(noticeGuide("somethingNew", "warning")).toBeNull();
  });

  it("拒否コードはすべて説明を持つ", () => {
    for (const code of [
      "Locked",
      "StaleRevision",
      "InvalidSetting",
      "FileAccess",
    ] as const) {
      expect(rejectGuide(code).next).toBeTruthy();
    }
  });
});
