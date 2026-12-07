import { describe, expect, it, vi } from "vitest";
import { runSaveFlow } from "./saveFlow.ts";

describe("runSaveFlow", () => {
  it("保存先が必要なら SaveAs に進む", async () => {
    const runSave = vi.fn(async () => ({
      status: "rejected" as const,
      code: "SaveLocationRequired" as const,
      message: "path",
    }));
    const runSaveAs = vi.fn(async () => ({ status: "accepted" as const }));
    const result = await runSaveFlow({
      runSave,
      askPath: async () => "C:/tmp/a.vdoc",
      runSaveAs,
    });
    expect(result).toEqual({ status: "accepted" });
    expect(runSaveAs).toHaveBeenCalledWith("C:/tmp/a.vdoc");
  });
});
