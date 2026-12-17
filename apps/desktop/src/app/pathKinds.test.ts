import { describe, expect, it } from "vitest";
import { mockListDirectory, MOCK_FILE_ROOTS } from "../backend/mock/mockFs.ts";
import { PICKER_META, pickerInitialPath } from "./pathKinds.ts";

describe("ファイル選択ウィンドウの種類", () => {
  it("提案された名前だけならその種類の既定フォルダに置く", () => {
    expect(pickerInitialPath("saveAs", "週次定例.vdoc")).toBe("C:/Users/mock/Documents/週次定例.vdoc");
    expect(pickerInitialPath("exportFile", "a.srt")).toBe("C:/Users/mock/Documents/a.srt");
    expect(pickerInitialPath("open")).toBe(PICKER_META.open.initialPath);
    expect(pickerInitialPath("saveAs", "D:\\work\\x.vdoc")).toBe("D:/work/x.vdoc");
  });

  it("取り込みは複数選べ、出力先はフォルダを選ぶ", () => {
    expect(PICKER_META.import.mode).toBe("openMany");
    expect(PICKER_META.batchPaths.mode).toBe("openMany");
    expect(PICKER_META.batchOutput.mode).toBe("folder");
    expect(PICKER_META.saveAs.filter?.extensions).toEqual(["vdoc"]);
  });

  it("Mock の既定のパスはすべて Mock のファイルシステムにある", async () => {
    expect(MOCK_FILE_ROOTS.length).toBeGreaterThan(0);
    for (const meta of Object.values(PICKER_META)) {
      const first = meta.initialPath.split(",")[0]!.trim();
      const dir = meta.mode === "folder" ? first : first.slice(0, first.lastIndexOf("/"));
      expect(await mockListDirectory(dir), dir).not.toBeNull();
    }
  });
});
