import { describe, expect, it } from "vitest";
import { resolveBindings } from "./keyboardShortcuts.ts";
import { withShortcut } from "./shortcutHints.tsx";

describe("withShortcut", () => {
  it("保存した割り当てでツールチップのキーが変わる", () => {
    expect(withShortcut("保存", resolveBindings(), "save")).toBe(
      "保存（Ctrl+S）",
    );
    const changed = resolveBindings([
      { action: "toggleRight", keys: ["Alt+3", "F9"] },
    ]);
    expect(withShortcut("右ペインを閉じる", changed, "toggleRight")).toBe(
      "右ペインを閉じる（Alt+3 / F9）",
    );
    const none = resolveBindings([{ action: "toggleLeft", keys: [] }]);
    expect(withShortcut("左ペインを閉じる", none, "toggleLeft")).toBe(
      "左ペインを閉じる",
    );
  });
});
