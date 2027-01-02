import { describe, expect, it } from "vitest";
import { DEFAULT_QUICK } from "./editorCommands.ts";
import { moveItem, placeCommand } from "./menuLayout.ts";

describe("メニューの割り付けの変更", () => {
  it("1 つずつ動かし、端では変えない", () => {
    expect(moveItem(["a", "b", "c"], "b", -1)).toEqual(["b", "a", "c"]);
    expect(moveItem(["a", "b", "c"], "b", 1)).toEqual(["a", "c", "b"]);
    expect(moveItem(["a", "b"], "a", -1)).toEqual(["a", "b"]);
    expect(moveItem(["a", "b"], "z", 1)).toEqual(["a", "b"]);
  });
  it("ほかの場所へ移すと元の場所から外れ、外すとどこにも残らない", () => {
    const moved = placeCommand(DEFAULT_QUICK, "undo", "right");
    expect(moved.left).toEqual(["home", "save", "redo", "copyAll"]);
    expect(moved.right.at(-1)).toBe("undo");
    expect(Object.values(placeCommand(moved, "undo", null)).flat()).not.toContain("undo");
  });
});
