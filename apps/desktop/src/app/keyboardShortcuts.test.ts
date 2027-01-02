import { describe, expect, it } from "vitest";
import {
  bindingProblem,
  comboFromEvent,
  isCommandCombo,
  isTypingTarget,
  assignKey,
  clashingKeys,
  SHORTCUT_ACTIONS,
  shortcutActionOf,
  speakerKeysLabel,
  overridesFrom,
  resolveBindings,
  shortcutActionFromEvent,
} from "./keyboardShortcuts.ts";

const key = (
  k: string,
  mods: Partial<
    Record<"ctrlKey" | "metaKey" | "shiftKey" | "altKey", boolean>
  > = {},
) => ({
  key: k,
  ctrlKey: false,
  metaKey: false,
  shiftKey: false,
  altKey: false,
  ...mods,
});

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
    ).toBe("loopFromCaret");
    expect(
      shortcutActionFromEvent({
        key: "1",
        ctrlKey: true,
        metaKey: false,
        shiftKey: false,
        altKey: false,
      }),
    ).toBe("none");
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

  it("キーの表記を作る（⌘ は Ctrl、修飾だけは無し）", () => {
    expect(comboFromEvent(key("r", { ctrlKey: true, shiftKey: true }))).toBe(
      "Ctrl+Shift+R",
    );
    expect(comboFromEvent(key("k", { metaKey: true }))).toBe("Ctrl+K");
    expect(comboFromEvent(key(" "))).toBe("Space");
    expect(comboFromEvent(key("Shift", { shiftKey: true }))).toBeNull();
    // Linux の WebKit の Shift+Tab。
    expect(comboFromEvent({ ...key("Unidentified", { shiftKey: true }), code: "Tab" })).toBe("Shift+Tab");
  });

  it("変更を重ね、既定と違う操作だけを保存する", () => {
    const bindings = resolveBindings([
      { action: "save", keys: ["Ctrl+K"] },
      { action: "unknown", keys: ["Ctrl+J"] },
    ]);
    expect(shortcutActionFromEvent(key("k", { ctrlKey: true }), bindings)).toBe(
      "save",
    );
    expect(shortcutActionFromEvent(key("s", { ctrlKey: true }), bindings)).toBe(
      "none",
    );
    expect(overridesFrom(bindings)).toEqual([
      { action: "save", keys: ["Ctrl+K"] },
    ]);
    expect(overridesFrom(resolveBindings())).toEqual([]);
  });

  it("取り込んだファイルの固定のキーと知らない操作は使わない", () => {
    const bindings = resolveBindings([
      { action: "save", keys: ["Ctrl+C", "Ctrl+K"] },
      { action: "unknownAction", keys: ["Alt+Q"] },
    ]);
    expect(bindings.save).toEqual(["Ctrl+K"]);
    expect(overridesFrom(bindings)).toEqual([{ action: "save", keys: ["Ctrl+K"] }]);
  });

  it("既定の割り当てに、同時に効く操作どうしの重なりが無い", () => {
    const bindings = resolveBindings();
    for (const def of SHORTCUT_ACTIONS) {
      expect([def.action, clashingKeys(bindings, def.action)]).toEqual([def.action, []]);
    }
    expect(new Set(SHORTCUT_ACTIONS.map((d) => d.action)).size).toBe(SHORTCUT_ACTIONS.length);
  });

  it("本文の Enter・Shift+Enter は、文字を選んでいるかで操作が変わる", () => {
    const bindings = resolveBindings();
    expect(shortcutActionOf("Enter", bindings, ["text", "caret"])).toBe("breakParagraph");
    expect(shortcutActionOf("Enter", bindings, ["text", "range"])).toBe("breakParagraph");
    expect(shortcutActionOf("Shift+Enter", bindings, ["text", "caret"])).toBe("splitSpeaker");
    expect(shortcutActionOf("Shift+Enter", bindings, ["text", "range"])).toBe("mergeSelection");
    expect(shortcutActionOf("Enter", bindings)).toBe("none");
  });

  it("OS 標準・文字入力・編集のキーを断る", () => {
    const bindings = resolveBindings();
    const why = (...args: [Parameters<typeof bindingProblem>[1], string]) =>
      bindingProblem(bindings, ...args)?.message;
    expect(why("save", "Ctrl+C")).toMatch("コピー");
    expect(why("save", "K")).toMatch("文字の入力");
    expect(why("save", "Shift+K")).toMatch("文字の入力");
    expect(why("save", "Home")).toMatch("カーソルの移動");
    expect(why("save", "Ctrl+Shift+←")).toMatch("カーソルの移動");
    expect(why("save", "Enter")).toMatch("改段落");
    expect(why("splitSpeaker", "Space+K")).toMatch("Space");
    expect(why("save", "Ctrl+S")).toBeUndefined();
    expect(why("save", "Ctrl+K")).toBeUndefined();
    expect(why("save", "F5")).toBeUndefined();
    expect(why("saveAs", "Space+K")).toBeUndefined();
    expect(why("saveAs", "Ctrl+Shift++")).toMatch("拡大");
    // 境界を選んでいる間は、文字だけのキーも使える。
    expect(why("boundaryEarlier", "J")).toBeUndefined();
    expect(why("boundaryNext", "Tab")).toBeUndefined();
  });

  it("使われているキーは相手を示し、付け替えられる", () => {
    const bindings = resolveBindings();
    const problem = bindingProblem(bindings, "saveAs", "ctrl+z");
    expect(problem?.message).toMatch("元に戻す");
    expect(problem?.taken).toEqual(["undo"]);
    const next = assignKey(bindings, "saveAs", "Ctrl+Z", false, problem?.taken);
    expect(next.undo).toEqual([]);
    expect(shortcutActionOf("Ctrl+Z", next)).toBe("saveAs");
    expect(bindings.undo).toEqual(["Ctrl+Z"]);
    // Enter と Shift+Enter の入れ替え。
    const enter = bindingProblem(bindings, "splitSpeaker", "Enter");
    expect(enter?.taken).toEqual(["breakParagraph"]);
    const swapped = assignKey(
      assignKey(bindings, "splitSpeaker", "Enter", false, enter?.taken),
      "breakParagraph",
      "Shift+Enter",
      false,
      ["mergeSelection"],
    );
    expect(shortcutActionOf("Enter", swapped, ["text", "caret"])).toBe("splitSpeaker");
    expect(shortcutActionOf("Shift+Enter", swapped, ["text", "caret"])).toBe("breakParagraph");
  });

  it("同時に効かない場所なら、同じキーを使える", () => {
    const bindings = assignKey(resolveBindings(), "splitSpeaker", "Alt+Enter", false);
    expect(bindingProblem(bindings, "mergeSelection", "Alt+Enter")).toBeNull();
    expect(bindingProblem(bindings, "breakParagraph", "Alt+Enter")?.taken).toEqual(["splitSpeaker"]);
    expect(bindingProblem(bindings, "save", "Alt+Enter")?.taken).toEqual(["splitSpeaker"]);
  });

  it("話者の割り当てのキーをまとめて表す", () => {
    expect(speakerKeysLabel(resolveBindings())).toBe("Alt+1〜9 / Alt+0");
    const changed = resolveBindings([{ action: "assignSpeaker1", keys: ["Space+1"] }]);
    expect(speakerKeysLabel(changed)).toMatch(/^Space\+1 \/ Alt\+2/);
  });
});

describe("段階 7 のキー", () => {
  it("Alt+文字・数字は物理キーで読む（Mac の Option で別の文字になっても）", () => {
    expect(
      comboFromEvent({ key: "ß", code: "KeyS", altKey: true, ctrlKey: false, metaKey: false, shiftKey: false }),
    ).toBe("Alt+S");
    const alt = { altKey: true, ctrlKey: false, metaKey: false, shiftKey: false };
    expect(shortcutActionFromEvent({ key: "¡", code: "Digit1", ...alt })).toBe("assignSpeaker1");
    expect(shortcutActionFromEvent({ key: "0", code: "Digit0", ...alt })).toBe("unassignSpeaker");
  });
  it("既定のキーで操作が引ける", () => {
    const ev = (key: string, mods: Partial<Record<"ctrlKey" | "altKey" | "shiftKey", boolean>> = {}, code?: string) => ({
      key, code, ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, ...mods,
    });
    expect(shortcutActionFromEvent(ev(" ", { ctrlKey: true }))).toBe("commandMenu");
    expect(shortcutActionFromEvent(ev("p", { altKey: true }, "KeyP"))).toBe("togglePlayback");
    expect(shortcutActionFromEvent(ev("l", { altKey: true }, "KeyL"))).toBe("cyclePlaybackMode");
    expect(shortcutActionFromEvent(ev("[", { ctrlKey: true }))).toBe("seekBack");
    expect(shortcutActionFromEvent(ev("ArrowDown", { altKey: true }))).toBe("nextSegmentPlay");
    expect(shortcutActionFromEvent(ev("F8", { shiftKey: true }))).toBe("prevReview");
    expect(shortcutActionFromEvent(ev("f", { ctrlKey: true }))).toBe("findInText");
    expect(shortcutActionFromEvent(ev("F", { ctrlKey: true, shiftKey: true }))).toBe("searchHistory");
    expect(shortcutActionFromEvent(ev(",", { ctrlKey: true }))).toBe("openSettings");
    expect(shortcutActionFromEvent(ev("/", { ctrlKey: true }))).toBe("shortcutList");
    expect(shortcutActionFromEvent(ev("F2"))).toBe("renameSpeaker");
    expect(isCommandCombo(ev("F3"))).toBe(true);
    expect(isCommandCombo(ev(" "))).toBe(false);
  });
});

describe("後から増えた既定のキー（Alt+R）", () => {
  const altR = { key: "r", code: "KeyR", altKey: true, ctrlKey: false, metaKey: false, shiftKey: false };
  const action = (overrides: Parameters<typeof resolveBindings>[0]) =>
    shortcutActionFromEvent(altR, resolveBindings(overrides));

  it("既定では選択範囲をチャンクに切り出し、選んだ文字の再認識にはキーが無い", () => {
    expect(action([])).toBe("recognizeAsChunk");
    expect(resolveBindings().reRecognizeSelection).toEqual([]);
    // 選んだ文字の再認識を別のキーにしていた・外していた人にも、新しい既定が入る。
    expect(action([{ action: "reRecognizeSelection", keys: ["Alt+E"] }])).toBe("recognizeAsChunk");
    expect(action([{ action: "reRecognizeSelection", keys: [] }])).toBe("recognizeAsChunk");
  });

  it("利用者が Alt+R を割り当てた操作があれば、それを残して重ねない", () => {
    for (const other of ["reRecognizeSelection", "nextReview"] as const) {
      const bindings = resolveBindings([{ action: other, keys: ["Alt+R", "Alt+E"] }]);
      expect(shortcutActionFromEvent(altR, bindings)).toBe(other);
      expect(bindings.recognizeAsChunk).toEqual(["Space+R"]);
      expect(clashingKeys(bindings, other)).toEqual([]);
    }
  });
});
