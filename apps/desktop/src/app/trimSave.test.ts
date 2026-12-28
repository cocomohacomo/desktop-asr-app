import { describe, expect, it, vi } from "vitest";
import { idleStatus } from "../backend/mock/scenarios.ts";
import { chooseSaveAsPath, samePath, trimSaveResult } from "./trimSave.ts";

const withSave = (state: "dirty" | "saving" | "failed") => ({ ...idleStatus(), save: { state } });

describe("切り取った文書の保存先", () => {
  const choose = (path: string | null, answers: boolean[]) => {
    const confirmTrim = vi.fn(async () => answers.shift() ?? false);
    const chosen = chooseSaveAsPath({
      currentPath: "C:\\文書\\会議.vdoc",
      confirmTrim,
      askPath: async () => path,
    });
    return { chosen, confirmTrim };
  };

  it("別のファイルなら、確認は 1 回だけ", async () => {
    const { chosen, confirmTrim } = choose("C:\\文書\\別.vdoc", [true]);
    await expect(chosen).resolves.toBe("C:\\文書\\別.vdoc");
    expect(confirmTrim.mock.calls).toEqual([["saveAs"]]);
  });

  it("開いているファイルを選んだら、上書きとして確かめ直す", async () => {
    const again = choose("c:/文書/会議.VDOC", [true, true]);
    await expect(again.chosen).resolves.toBe("c:/文書/会議.VDOC");
    expect(again.confirmTrim.mock.calls).toEqual([["saveAs"], ["save"]]);
    await expect(choose("C:\\文書\\会議.vdoc", [true, false]).chosen).resolves.toBeNull();
  });

  it("途中でやめたら保存しない", async () => {
    await expect(choose("C:\\a.vdoc", [false]).chosen).resolves.toBeNull();
    await expect(choose(null, [true]).chosen).resolves.toBeNull();
  });

  it("Ubuntu のパスは大文字と小文字を区別する", () => {
    expect(samePath("/a/x.vdoc", "/a/X.vdoc")).toBe(false);
    expect(samePath("/a/x.vdoc", "/a/x.vdoc")).toBe(true);
    expect(samePath("\\\\?\\C:\\a.vdoc", "C:\\a.vdoc")).toBe(true);
    expect(samePath("\\\\?\\UNC\\pc\\共有\\a.vdoc", "\\\\PC\\共有\\a.vdoc")).toBe(true);
  });
});

describe("切り取りの保存の結果", () => {
  it("前回の失敗が残っていても、今回の結果を待つ", () => {
    const before = withSave("failed");
    expect(trimSaveResult(true, before, before)).toBeNull();
    expect(trimSaveResult(true, withSave("saving"), before)).toBeNull();
    expect(trimSaveResult(true, withSave("failed"), before)).toBe(false);
    expect(trimSaveResult(false, before, before)).toBe(true);
  });
});
