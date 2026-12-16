import { describe, expect, it } from "vitest";
import { resolveBindings } from "./keyboardShortcuts.ts";
import { withShortcut } from "./shortcutHints.tsx";

describe("withShortcut", () => {
  it("保存した割り当てでツールチップのキーが変わる", () => {
    expect(withShortcut("保存", resolveBindings(), "save")).toBe(
      "保存（Ctrl+S）",
    );
    const changed = resolveBindings([
      { action: "save", keys: ["Alt+3", "F9"] },
    ]);
    expect(withShortcut("保存", changed, "save")).toBe(
      "保存（Alt+3 / F9）",
    );
    const none = resolveBindings([{ action: "home", keys: [] }]);
    expect(withShortcut("ワークスペース", none, "home")).toBe(
      "ワークスペース",
    );
  });
});
