import { describe, expect, it } from "vitest";
import { SHORTCUT_ACTIONS } from "./keyboardShortcuts.ts";
import {
  SIDEBAR_COMMANDS,
  SIDEBAR_GROUPS,
  parseSidebarChoices,
  sidebarShows,
} from "./sidebarCommands.ts";

describe("サイドバーのコマンド", () => {
  it("値を選ぶもの以外は、キーを割り当てられる操作（隠しても使える）", () => {
    const actions = new Set<string>(SHORTCUT_ACTIONS.map((a) => a.action));
    const others = SIDEBAR_COMMANDS.filter((c) => !actions.has(c.id)).map((c) => c.id);
    expect(others).toEqual(["loop", "rate", "volume"]);
  });

  it("同じコマンドを 2 度置かず、どれも分類に入る", () => {
    const ids = SIDEBAR_COMMANDS.map((c) => c.id);
    expect(new Set(ids).size).toBe(ids.length);
    expect(SIDEBAR_COMMANDS.every((c) => SIDEBAR_GROUPS.includes(c.group))).toBe(true);
  });

  it("既定と違うものだけを覚え、知らない名前・壊れた値は捨てる", () => {
    expect(parseSidebarChoices({ home: false, undo: true, editNote: true, nope: true, redo: 1 })).toEqual({
      home: false,
      editNote: true,
    });
    expect(parseSidebarChoices("x")).toEqual({});
    expect(parseSidebarChoices(null)).toEqual({});
  });

  it("選んでいなければ既定で出す", () => {
    expect(sidebarShows({}, "home")).toBe(true);
    expect(sidebarShows({}, "editNote")).toBe(false);
    expect(sidebarShows({ home: false, editNote: true }, "home")).toBe(false);
    expect(sidebarShows({ home: false, editNote: true }, "editNote")).toBe(true);
  });
});
