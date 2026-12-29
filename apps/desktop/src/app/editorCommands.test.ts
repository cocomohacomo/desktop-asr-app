import { describe, expect, it } from "vitest";
import {
  commandShown,
  EDITOR_COMMAND_PLACES,
  EDITOR_COMMANDS,
  parseCommandChoices,
} from "./editorCommands.ts";
import { SHORTCUT_ACTIONS } from "./keyboardShortcuts.ts";

describe("編集画面のボタン", () => {
  it("値を選ぶもの以外は、キーを割り当てられる操作（隠しても使える）", () => {
    const actions = new Set<string>(SHORTCUT_ACTIONS.map((a) => a.action));
    const others = EDITOR_COMMANDS.filter((c) => !actions.has(c.id)).map((c) => c.id);
    expect(others).toEqual(["loop", "rate", "volume"]);
  });

  it("同じコマンドを 2 度置かず、どれも置き場所がある", () => {
    const ids = EDITOR_COMMANDS.map((c) => c.id);
    expect(new Set(ids).size).toBe(ids.length);
    expect(EDITOR_COMMANDS.every((c) => EDITOR_COMMAND_PLACES.includes(c.place))).toBe(true);
  });

  it("既定と違うものだけを覚え、知らない名前・壊れた値は捨てる", () => {
    expect(parseCommandChoices({ undo: false, redo: true, editNote: true, nope: true, home: 1 })).toEqual({
      undo: false,
      editNote: true,
    });
    expect(parseCommandChoices("x")).toEqual({});
    expect(parseCommandChoices(null)).toEqual({});
  });

  it("選んでいなければ既定で出す", () => {
    expect(commandShown({}, "undo")).toBe(true);
    expect(commandShown({}, "home")).toBe(false);
    expect(commandShown({ undo: false, home: true }, "undo")).toBe(false);
    expect(commandShown({ undo: false, home: true }, "home")).toBe(true);
  });
});
