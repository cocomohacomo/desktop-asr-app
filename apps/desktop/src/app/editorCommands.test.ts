import { describe, expect, it } from "vitest";
import {
  commandShown,
  DEFAULT_QUICK,
  DEFAULT_SIDE,
  MENU_COMMANDS,
  parseCommandChoices,
  parseQuickLayout,
  parseSideItems,
  PLAYER_COMMANDS,
  SIDE_ITEMS,
} from "./editorCommands.ts";
import { SHORTCUT_ACTIONS } from "./keyboardShortcuts.ts";

describe("編集画面のメニュー", () => {
  it("表示・OS 標準の操作・値を選ぶもの以外は、キーを割り当てられる操作（隠しても使える）", () => {
    const actions = new Set<string>(SHORTCUT_ACTIONS.map((a) => a.action));
    const others = [...PLAYER_COMMANDS, ...MENU_COMMANDS].filter((c) => !actions.has(c.id));
    expect(others.map((c) => c.id)).toEqual([
      "loop", "rate", "volume", "documentName", "saveState", "copySelection", "pasteText",
    ]);
  });

  it("同じコマンドを 2 度置かず、既定は置けるものだけ", () => {
    for (const list of [MENU_COMMANDS, SIDE_ITEMS, PLAYER_COMMANDS]) {
      const ids = list.map((c) => c.id);
      expect(new Set(ids).size).toBe(ids.length);
    }
    expect(parseQuickLayout(structuredClone(DEFAULT_QUICK))).toEqual(DEFAULT_QUICK);
    expect(parseSideItems([...DEFAULT_SIDE])).toEqual(DEFAULT_SIDE);
  });

  it("割り付けは順序を保ち、知らない名前と 2 度目を捨て、壊れた値は既定にする", () => {
    expect(
      parseQuickLayout({ left: ["undo", "home", "nope", 3], center: [], right: ["home", "zoomIn"] }),
    ).toEqual({ left: ["undo", "home"], center: [], right: ["zoomIn"] });
    expect(parseQuickLayout({ left: ["home"] })).toBe(DEFAULT_QUICK);
    expect(parseQuickLayout(null)).toBe(DEFAULT_QUICK);
    expect(parseSideItems(["history", "home", "saveState", "history"])).toEqual(["history", "home"]);
    expect(parseSideItems([])).toEqual([]);
    expect(parseSideItems("x")).toBe(DEFAULT_SIDE);
  });

  it("再生ツールバーは、既定と違うものだけを覚える", () => {
    expect(parseCommandChoices({ loop: false, rate: true, stopPlayback: true, undo: false, volume: 1 })).toEqual({
      stopPlayback: true,
      loop: false,
    });
    expect(parseCommandChoices("x")).toEqual({});
    expect(commandShown({}, "loop")).toBe(true);
    expect(commandShown({}, "stopPlayback")).toBe(false);
    expect(commandShown({ loop: false }, "loop")).toBe(false);
  });
});
