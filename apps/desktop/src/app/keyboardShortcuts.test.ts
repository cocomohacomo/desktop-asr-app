import { describe, expect, it } from "vitest";
import {
  isTypingTarget,
  shortcutActionFromEvent,
} from "./keyboardShortcuts.ts";

describe("keyboardShortcuts", () => {
  it("主要ショートカットを解釈する", () => {
    expect(
      shortcutActionFromEvent({
        key: "s",
        ctrlKey: true,
        metaKey: false,
        shiftKey: false,
        altKey: false,
      }),
    ).toBe("save");
    expect(
      shortcutActionFromEvent({
        key: "z",
        ctrlKey: true,
        metaKey: false,
        shiftKey: true,
        altKey: false,
      }),
    ).toBe("redo");
    expect(
      shortcutActionFromEvent({
        key: "o",
        ctrlKey: true,
        metaKey: false,
        shiftKey: false,
        altKey: false,
      }),
    ).toBe("home");
    expect(
      shortcutActionFromEvent({
        key: " ",
        ctrlKey: false,
        metaKey: false,
        shiftKey: false,
        altKey: false,
      }),
    ).toBe("togglePlayback");
    expect(
      shortcutActionFromEvent({
        key: "1",
        ctrlKey: true,
        metaKey: false,
        shiftKey: false,
        altKey: false,
      }),
    ).toBe("toggleLeft");
    expect(
      shortcutActionFromEvent({
        key: "r",
        ctrlKey: true,
        metaKey: false,
        shiftKey: true,
        altKey: false,
      }),
    ).toBe("startRecognition");
  });

  it("入力対象を判定する", () => {
    const input = {
      tagName: "INPUT",
      isContentEditable: false,
    } as unknown as HTMLElement;
    const div = {
      tagName: "DIV",
      isContentEditable: false,
    } as unknown as HTMLElement;
    expect(isTypingTarget(input)).toBe(true);
    expect(isTypingTarget(div)).toBe(false);
  });
});
