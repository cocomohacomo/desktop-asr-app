import { describe, expect, it } from "vitest";
import { decideEditKey, type EditKeyInput } from "./editKeyPolicy.ts";

function input(patch: Partial<EditKeyInput>): EditKeyInput {
  return {
    surface: "segment",
    key: "Enter",
    shiftKey: false,
    altKey: false,
    ctrlKey: false,
    metaKey: false,
    composing: false,
    hasRange: false,
    inSegmentText: true,
    inField: false,
    typing: true,
    readOnly: false,
    shortcut: "none",
    atStart: false,
    atEnd: false,
    ...patch,
  };
}

describe("decideEditKey", () => {
  it("範囲がなければ分割、あれば結合する", () => {
    expect(
      decideEditKey(
        input({
          surface: "transcript-capture",
          shiftKey: true,
          hasRange: false,
        }),
      ),
    ).toEqual({ type: "split" });
    expect(
      decideEditKey(
        input({
          surface: "transcript-capture",
          shiftKey: true,
          hasRange: true,
        }),
      ),
    ).toEqual({ type: "merge" });
  });

  it("変換中の Shift+Enter は無視する", () => {
    expect(
      decideEditKey(
        input({
          surface: "transcript-capture",
          shiftKey: true,
          composing: true,
        }),
      ),
    ).toEqual({ type: "ignore" });
    expect(
      decideEditKey(
        input({
          surface: "transcript-capture",
          shiftKey: true,
          keyCode: 229,
        }),
      ),
    ).toEqual({ type: "ignore" });
  });

  it("Shift+方向キーは選択を伸ばすだけで分割しない", () => {
    expect(
      decideEditKey(
        input({
          surface: "segment",
          key: "ArrowDown",
          shiftKey: true,
        }),
      ),
    ).toEqual({ type: "vertical", direction: 1, extend: true });
    expect(
      decideEditKey(
        input({
          surface: "segment",
          key: "ArrowRight",
          shiftKey: true,
          atEnd: true,
        }),
      ),
    ).toEqual({ type: "ignore" });
    expect(
      decideEditKey(
        input({
          surface: "transcript-capture",
          key: "ArrowRight",
          shiftKey: true,
        }),
      ),
    ).toEqual({ type: "ignore" });
  });

  it("本文の端では隣の発話へ移る", () => {
    expect(
      decideEditKey(input({ key: "ArrowLeft", atStart: true })),
    ).toEqual({ type: "cross-segment", step: -1 });
    expect(
      decideEditKey(input({ key: "ArrowRight", atEnd: true })),
    ).toEqual({ type: "cross-segment", step: 1 });
    expect(
      decideEditKey(
        input({ key: "ArrowRight", atEnd: true, hasRange: true }),
      ),
    ).toEqual({ type: "ignore" });
  });

  it("本文以外の方向キーは本文へ戻す", () => {
    expect(
      decideEditKey(
        input({
          surface: "transcript-body",
          key: "ArrowRight",
          inSegmentText: false,
          typing: false,
        }),
      ),
    ).toEqual({ type: "focus-text", direction: 1 });
    expect(
      decideEditKey(
        input({
          surface: "transcript-body",
          key: "ArrowLeft",
          inSegmentText: true,
        }),
      ),
    ).toEqual({ type: "ignore" });
    expect(
      decideEditKey(
        input({
          surface: "transcript-body",
          key: "ArrowDown",
          inField: true,
          inSegmentText: false,
        }),
      ),
    ).toEqual({ type: "ignore" });
  });

  it("本文にいるあいだ保存以外のウィンドウショートカットは奪わない", () => {
    expect(
      decideEditKey(
        input({
          surface: "window",
          key: "z",
          ctrlKey: true,
          typing: true,
          shortcut: "undo",
        }),
      ),
    ).toEqual({ type: "ignore" });
    expect(
      decideEditKey(
        input({
          surface: "window",
          key: "s",
          ctrlKey: true,
          typing: true,
          shortcut: "save",
        }),
      ),
    ).toEqual({ type: "shortcut", action: "save" });
    expect(
      decideEditKey(
        input({
          surface: "window",
          key: "z",
          ctrlKey: true,
          typing: true,
          cleanSegment: true,
          shortcut: "undo",
        }),
      ),
    ).toEqual({ type: "shortcut", action: "undo" });
    expect(
      decideEditKey(
        input({
          surface: "window",
          key: " ",
          typing: true,
          cleanSegment: true,
          shortcut: "togglePlayback",
        }),
      ),
    ).toEqual({ type: "ignore" });
    expect(
      decideEditKey(
        input({
          surface: "window",
          key: "o",
          ctrlKey: true,
          typing: false,
          shortcut: "home",
        }),
      ),
    ).toEqual({ type: "shortcut", action: "home" });
  });
});
