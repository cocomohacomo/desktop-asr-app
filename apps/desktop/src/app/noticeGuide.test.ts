import { describe, expect, it } from "vitest";
import {
  NOTICE_ACTION_LABELS,
  noticeGuide,
  rejectGuide,
} from "./noticeGuide.ts";

describe("noticeGuide", () => {
  it("既知のエラーは影響・データ・次の操作を持つ", () => {
    const g = noticeGuide("saveFailed", "error");
    expect(g?.impact).toBeTruthy();
    expect(g?.preserved).toMatch("保存済み");
    expect(g?.next).toMatch("名前を付けて保存");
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

  it("主要なエラーは次の操作をボタンで持つ（C1）", () => {
    expect(noticeGuide("saveFailed", "error")?.action).toBe("saveAs");
    expect(noticeGuide("asrFailed", "error")?.action).toBe("openAsrSettings");
    expect(noticeGuide("asrStartNotSaved", "error")?.action).toBe("saveAs");
    expect(noticeGuide("recordingDeviceLost", "error")?.action).toBe(
      "openSettings",
    );
    expect(rejectGuide("SaveLocationRequired").action).toBe("saveAs");
    expect(rejectGuide("MemoryLimited").action).toBe("openAsrSettings");
    // 未知のエラーは押して進める先が無い。
    expect(noticeGuide("unknownCode", "error")?.action).toBeUndefined();
    for (const label of Object.values(NOTICE_ACTION_LABELS)) {
      expect(label.length).toBeGreaterThan(0);
    }
  });

  it("保存失敗の種類ごとに次の操作を案内する", () => {
    for (const code of [
      "saveFailedFull",
      "saveFailedDenied",
      "saveFailedBusy",
      "saveFailedMissing",
    ]) {
      const g = noticeGuide(code, "error");
      expect(g?.action).toBe("saveAs");
      expect(g?.next).not.toBe(noticeGuide("saveFailed", "error")?.next);
    }
  });
});
