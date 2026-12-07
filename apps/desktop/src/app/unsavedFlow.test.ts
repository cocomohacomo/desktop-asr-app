import { describe, expect, it, vi } from "vitest";
import { runWithUnsavedConfirm } from "./unsavedFlow.ts";

describe("runWithUnsavedConfirm", () => {
  it("未保存が無ければ確認しない", async () => {
    const run = vi.fn(async () => ({ status: "accepted" as const }));
    const confirm = vi.fn(async () => "discard" as const);
    const result = await runWithUnsavedConfirm(
      { type: "CloseProject" },
      run,
      confirm,
    );
    expect(result).toEqual({ status: "accepted" });
    expect(confirm).not.toHaveBeenCalled();
  });

  it("破棄を選ぶと discardUnsaved で再送する", async () => {
    const run = vi
      .fn()
      .mockResolvedValueOnce({
        status: "rejected",
        code: "UnsavedChanges",
        message: "dirty",
      })
      .mockResolvedValueOnce({ status: "accepted" });
    const result = await runWithUnsavedConfirm(
      { type: "NewProject" },
      run,
      async () => "discard",
    );
    expect(result).toEqual({ status: "accepted" });
    expect(run).toHaveBeenNthCalledWith(2, {
      type: "NewProject",
      discardUnsaved: true,
    });
  });
});
