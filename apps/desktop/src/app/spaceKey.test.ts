import { describe, expect, it } from "vitest";
import { bindingProblem, resolveBindings, shortcutActionOf } from "./keyboardShortcuts.ts";
import { SpaceKey, TAP_MS, spaceCombo, usesSpace, type SpaceKeyEvent } from "./spaceKey.ts";

const ev = (key: string, code: string, at = 0, more: Partial<SpaceKeyEvent> = {}): SpaceKeyEvent => ({
  key,
  code,
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  shiftKey: false,
  repeat: false,
  isComposing: false,
  timeStamp: at,
  ...more,
});
const space = (at = 0, more: Partial<SpaceKeyEvent> = {}) => ev(" ", "Space", at, more);
const left = (at = 0, more: Partial<SpaceKeyEvent> = {}) => ev("ArrowLeft", "ArrowLeft", at, more);

describe("Space の単押しと組み合わせ", () => {
  it("短く押して離すと単押し", () => {
    const keys = new SpaceKey();
    expect(keys.keyDown(space(0), true).type).toBe("hold");
    expect(keys.keyUp(space(80))).toEqual({ type: "combo", combo: "Space", repeat: false });
    expect(keys.active).toBe(false);
  });

  it("長押しとそのくり返しでは何もしない", () => {
    const keys = new SpaceKey();
    keys.keyDown(space(0), true);
    expect(keys.keyDown(space(TAP_MS, { repeat: true }), true).type).toBe("swallow");
    expect(keys.keyUp(space(TAP_MS + 1)).type).toBe("swallow");
  });

  it("日本語入力が受けた Space（キー名なし）も、空白が入る所で Space とみなす", () => {
    const unknown = (at: number) => ev("Unidentified", "Unidentified", at);
    const keys = new SpaceKey();
    expect(keys.keyDown(unknown(0), true).type).toBe("pass");
    expect(keys.imeBlank(0).type).toBe("hold");
    expect(keys.keyUp(space(80))).toEqual({ type: "combo", combo: "Space", repeat: false });
    // 押したままのくり返しは、キー名なしでも repeat の無い Space でも、単押しに数えない。
    keys.imeBlank(1000);
    expect(keys.keyDown(unknown(1500), true).type).toBe("swallow");
    expect(keys.keyDown(space(1530), true).type).toBe("swallow");
    expect(keys.keyUp(space(1600)).type).toBe("swallow");
    // 組み合わせ。
    keys.imeBlank(2000);
    expect(keys.keyDown(ev("l", "KeyL", 2050), true)).toMatchObject({ combo: "Space+L" });
    expect(keys.keyUp(space(2100)).type).toBe("swallow");
  });

  it("組み合わせたら、離すときに単押しにしない", () => {
    const keys = new SpaceKey();
    keys.keyDown(space(0), true);
    expect(keys.keyDown(left(50), true)).toEqual({ type: "combo", combo: "Space+←", repeat: false });
    expect(keys.keyDown(left(90, { repeat: true }), true)).toMatchObject({ repeat: true });
    expect(keys.keyUp(left(100)).type).toBe("swallow");
    expect(keys.keyUp(space(120)).type).toBe("swallow");
    expect(keys.active).toBe(false);
  });

  it("Space を先に離しても、残ったキーのくり返しを入力しない", () => {
    const keys = new SpaceKey();
    keys.keyDown(space(0), true);
    keys.keyDown(ev("l", "KeyL", 50), true);
    expect(keys.keyUp(space(100)).type).toBe("swallow");
    expect(keys.active).toBe(true);
    expect(keys.keyDown(ev("l", "KeyL", 600, { repeat: true }), true).type).toBe("swallow");
    // 新しく押したキーは普通に入る。
    expect(keys.keyDown(ev("a", "KeyA", 650), true).type).toBe("pass");
    expect(keys.active).toBe(false);
  });

  it("変換中・入力欄・修飾キー付きの Space には触れない", () => {
    const keys = new SpaceKey();
    expect(keys.keyDown(space(0, { isComposing: true }), true).type).toBe("pass");
    expect(keys.keyDown(space(0), false).type).toBe("pass");
    expect(keys.keyDown(space(0, { ctrlKey: true }), true).type).toBe("pass");
    expect(keys.keyUp(space(50)).type).toBe("pass");
  });

  it("Shift+Space は離したとき・次の文字の前に空白になり、↑↓ と組み合わせたら入らない", () => {
    const shift = { shiftKey: true };
    const up = (at: number, more = {}) => ev("ArrowUp", "ArrowUp", at, more);
    const keys = new SpaceKey();
    expect(keys.keyDown(space(0, shift), true)).toEqual({ type: "hold", shifted: true });
    expect(keys.keyUp(space(900, shift))).toEqual({ type: "blank", pass: false });

    keys.keyDown(space(1000, shift), true);
    expect(keys.keyDown(ev("a", "KeyA", 1050), true)).toEqual({ type: "blank", pass: true });
    expect(keys.keyUp(space(1080)).type).toBe("pass");

    keys.keyDown(space(2000, shift), true);
    // Shift を先に離しても、始まりの操作のまま。
    expect(keys.keyDown(up(2050), true)).toMatchObject({ combo: "Shift+Space+↑" });
    keys.keyUp(up(2100));
    expect(keys.keyUp(space(2150)).type).toBe("swallow");

    // Space を先に押して、後から Shift を足してもよい。
    keys.keyDown(space(3000), true);
    expect(keys.keyDown(up(3050, shift), true)).toMatchObject({ combo: "Shift+Space+↑" });
    keys.keyUp(up(3100));
    expect(keys.keyDown(up(3150), true)).toMatchObject({ combo: "Space+↑" });
  });

  it("別の窓へ移ったら忘れ、戻った後のくり返しで始めない", () => {
    const keys = new SpaceKey();
    keys.keyDown(space(0), true);
    keys.reset();
    expect(keys.keyDown(space(100, { repeat: true }), true).type).toBe("swallow");
    expect(keys.keyUp(space(120)).type).toBe("pass");
  });

  it("日本語入力がオンでも Space と文字のキーが読める", () => {
    const keys = new SpaceKey();
    expect(keys.keyDown(ev("Process", "Space"), true).type).toBe("hold");
    expect(spaceCombo(ev("Process", "KeyL"))).toBe("Space+L");
    expect(spaceCombo(ev("Process", "Comma"))).toBe("Space+,");
    expect(spaceCombo(ev("［", "BracketRight"))).toBe("Space+[");
    expect(spaceCombo(ev("Process", "IntlRo"))).toBeNull();
  });
});

describe("Space の割り当て", () => {
  it("既定で再生の操作が引ける", () => {
    const bindings = resolveBindings();
    const of = (combo: string) => shortcutActionOf(combo, bindings);
    expect(of("Space")).toBe("loopFromCaret");
    expect(of("Space+Enter")).toBe("playFromCaret");
    expect(of("Space+P")).toBe("togglePlayback");
    expect(of("Space+←")).toBe("seekBack");
    expect(of("Space+↓")).toBe("chunkEndLater");
    expect(of("Shift+Space+↑")).toBe("chunkStartEarlier");
    expect(of("Space+.")).toBe("faster");
    expect(of("Space+K")).toBe("none");
    expect(bindingProblem(bindings, "save", "Space+K")).toBeNull();
    expect(bindingProblem(bindings, "save", "Space+L")).toMatch("ループ");
  });

  it("既定のキーはどれも重ならない", () => {
    const keys = Object.values(resolveBindings()).flat();
    expect(new Set(keys).size).toBe(keys.length);
  });

  it("Space の割り当てをすべて外すと、空白として入る", () => {
    const bindings = resolveBindings();
    expect(usesSpace(bindings)).toBe(true);
    const without = Object.fromEntries(
      Object.entries(bindings).map(([a, keys]) => [a, keys.filter((k) => !/^(Shift\+)?Space/.test(k))]),
    ) as typeof bindings;
    expect(usesSpace(without)).toBe(false);
  });
});
