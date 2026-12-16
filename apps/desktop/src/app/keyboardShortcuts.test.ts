import { describe, expect, it } from "vitest";
import {
  bindingProblem,
  comboFromEvent,
  FIXED_SHORTCUTS,
  isCommandCombo,
  isTypingTarget,
  speakerDigitFromEvent,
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
    ).toBe("togglePlayback");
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

  it("本文の Shift+Enter の説明が分割と結合に一致する", () => {
    expect(FIXED_SHORTCUTS).toEqual(
      expect.arrayContaining([
        expect.objectContaining({
          keys: "Shift+Enter（本文・範囲なし）",
          label: "キャレット位置で区切って改段落（後ろは別の話者。発話の先頭・末尾ではその境目で）",
        }),
        expect.objectContaining({
          keys: "Shift+Enter（範囲選択）",
          label: "選択範囲のチャンクと発話を結合",
        }),
      ]),
    );
  });

  it("OS 標準・文字入力・競合を拒否する", () => {
    const bindings = resolveBindings();
    expect(bindingProblem(bindings, "save", "Ctrl+C")).toMatch("OS 標準");
    expect(bindingProblem(bindings, "save", "K")).toMatch("文字の入力");
    expect(bindingProblem(bindings, "save", "Ctrl+Z")).toMatch("元に戻す");
    expect(bindingProblem(bindings, "save", "Ctrl+S")).toBeNull();
    expect(bindingProblem(bindings, "save", "Ctrl+K")).toBeNull();
    expect(bindingProblem(bindings, "save", "F5")).toBeNull();
  });
});

describe("段階 7 のキー", () => {
  it("Alt+文字・数字は物理キーで読む（Mac の Option で別の文字になっても）", () => {
    expect(
      comboFromEvent({ key: "ß", code: "KeyS", altKey: true, ctrlKey: false, metaKey: false, shiftKey: false }),
    ).toBe("Alt+S");
    expect(
      speakerDigitFromEvent({ key: "¡", code: "Digit1", altKey: true, ctrlKey: false, metaKey: false, shiftKey: false }),
    ).toBe(1);
    expect(
      speakerDigitFromEvent({ key: "0", code: "Digit0", altKey: true, ctrlKey: false, metaKey: false, shiftKey: false }),
    ).toBe(0);
    expect(
      speakerDigitFromEvent({ key: "1", code: "Digit1", altKey: false, ctrlKey: true, metaKey: false, shiftKey: false }),
    ).toBeNull();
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
