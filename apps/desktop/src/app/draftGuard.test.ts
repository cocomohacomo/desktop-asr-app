import { describe, expect, it } from "vitest";
import { keepEditingDraft } from "./draftGuard.ts";

describe("draftGuard AT-005", () => {
  it("DocumentPatch 相当の更新後も未確定下書きを保持する", () => {
    const before = {
      editingId: "s0000000000000001",
      draft: "編集中の文字",
    };
    const after = keepEditingDraft(
      before.editingId,
      before.draft,
      true,
    );
    expect(after.editingId).toBe(before.editingId);
    expect(after.draft).toBe("編集中の文字");
  });
});
