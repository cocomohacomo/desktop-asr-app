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
          shortcut: "splitSpeaker",
        }),
      ),
    ).toEqual({ type: "split" });
    expect(
      decideEditKey(
        input({
          surface: "transcript-capture",
          shiftKey: true,
          hasRange: true,
          shortcut: "mergeSelection",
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
          shortcut: "splitSpeaker",
          composing: true,
        }),
      ),
    ).toEqual({ type: "ignore" });
    expect(
      decideEditKey(
        input({
          surface: "transcript-capture",
          shiftKey: true,
          shortcut: "splitSpeaker",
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
    // 本文側の選択中の Shift+↑↓ は選択を伸ばす（編集欄へ移らない）。
    expect(
      decideEditKey(
        input({
          surface: "transcript-body",
          key: "ArrowUp",
          shiftKey: true,
          inSegmentText: false,
          typing: false,
        }),
      ),
    ).toEqual({ type: "ignore" });
  });

  it("本文にいるあいだは Ctrl・Alt 付きとファンクションキーだけ効かせ、取り消しは未確定が無いときだけ", () => {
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
          commandCombo: true,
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
          key: "p",
          altKey: true,
          typing: true,
          commandCombo: true,
          shortcut: "togglePlayback",
        }),
      ),
    ).toEqual({ type: "shortcut", action: "togglePlayback" });
    expect(
      decideEditKey(
        input({
          surface: "window",
          key: " ",
          ctrlKey: true,
          typing: true,
          commandCombo: true,
          composing: true,
          shortcut: "commandMenu",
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

describe("先頭の Backspace・末尾の Delete", () => {
  const base = {
    surface: "segment" as const,
    key: "Backspace",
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
    shortcut: "none" as const,
    atStart: true,
    atEnd: false,
  };
  it("境目の向こうを消す（Ctrl なら 1 語）", () => {
    expect(decideEditKey(base)).toEqual({ type: "join", direction: -1, word: false });
    expect(decideEditKey({ ...base, ctrlKey: true })).toEqual({
      type: "join",
      direction: -1,
      word: true,
    });
    expect(
      decideEditKey({ ...base, key: "Delete", atStart: false, atEnd: true }),
    ).toEqual({ type: "join", direction: 1, word: false });
  });
  it("途中・範囲あり・変換中・読み取り専用では結合しない", () => {
    expect(decideEditKey({ ...base, atStart: false })).toEqual({ type: "ignore" });
    expect(decideEditKey({ ...base, hasRange: true })).toEqual({ type: "ignore" });
    expect(decideEditKey({ ...base, composing: true })).toEqual({ type: "ignore" });
    expect(decideEditKey({ ...base, readOnly: true })).toEqual({ type: "ignore" });
  });
});

describe("改段落とキャレットの移動", () => {
  it("改段落に割り当てたキーで改段落、Esc は入力を消さない", () => {
    expect(decideEditKey(input({ surface: "transcript-capture", shortcut: "breakParagraph" }))).toEqual({
      type: "break",
    });
    expect(
      decideEditKey(input({ surface: "transcript-capture", shortcut: "breakParagraph", composing: true })),
    ).toEqual({ type: "ignore" });
    expect(decideEditKey(input({ key: "Enter", ctrlKey: true }))).toEqual({ type: "ignore" });
    expect(decideEditKey(input({ key: "Escape" }))).toEqual({ type: "ignore" });
  });
  it("Home/End・Ctrl+矢印・PageUp/Down は Shift で選択を伸ばす", () => {
    const move = (key: string, patch: Partial<EditKeyInput> = {}) =>
      decideEditKey(input({ key, ...patch }));
    expect(move("Home")).toEqual({ type: "move", move: "lineStart", extend: false });
    expect(move("End", { shiftKey: true })).toEqual({ type: "move", move: "lineEnd", extend: true });
    expect(move("End", { ctrlKey: true })).toEqual({ type: "move", move: "docEnd", extend: false });
    expect(move("ArrowRight", { ctrlKey: true, atEnd: true })).toEqual({
      type: "move",
      move: "wordRight",
      extend: false,
    });
    expect(move("PageDown")).toEqual({ type: "move", move: "pageDown", extend: false });
    expect(move("Home", { altKey: true })).toEqual({ type: "ignore" });
  });
});

describe("元に戻す・やり直しの渡し先", () => {
  const key = (shortcut: "undo" | "redo", patch: Partial<EditKeyInput>) =>
    decideEditKey(
      input({ surface: "window", typing: true, commandCombo: true, shortcut, ...patch }),
    ).type;
  it("打っている途中はブラウザ、文書に入った後は文書の履歴", () => {
    expect(key("undo", { cleanSegment: false })).toBe("ignore");
    expect(key("undo", { cleanSegment: true })).toBe("shortcut");
    expect(key("redo", { cleanSegment: true })).toBe("shortcut");
    expect(key("redo", { cleanSegment: true, redoable: true })).toBe("ignore");
    expect(key("undo", { cleanSegment: true, redoable: true })).toBe("shortcut");
  });
});
