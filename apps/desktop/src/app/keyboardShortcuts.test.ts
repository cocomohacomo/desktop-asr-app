import { describe, expect, it } from "vitest";
import { shortcutActionFromEvent } from "./keyboardShortcuts.ts";

describe("keyboardShortcuts", () => {
  it("主要ショートカットを解釈する", () => {
    expect(
      shortcutActionFromEvent({
        key: "s",
        ctrlKey: true,
        metaKey: false,
        shiftKey: false,
      }),
    ).toBe("save");
    expect(
      shortcutActionFromEvent({
        key: "z",
        ctrlKey: true,
        metaKey: false,
        shiftKey: true,
      }),
    ).toBe("redo");
    expect(
      shortcutActionFromEvent({
        key: "o",
        ctrlKey: true,
        metaKey: false,
        shiftKey: false,
      }),
    ).toBe("home");
  });
});
