import { describe, expect, it } from "vitest";
import {
  caretOnLine,
  lineIndexAt,
  mergeLineRects,
  type LineRect,
} from "./verticalCaret.ts";

function box(
  top: number,
  left: number,
  width: number,
  height: number,
): {
  top: number;
  right: number;
  bottom: number;
  left: number;
  width: number;
  height: number;
} {
  return {
    top,
    left,
    width,
    height,
    right: left + width,
    bottom: top + height,
  };
}

describe("上下キーの行", () => {
  it("同じ行の断片は1行にまとめ、次の行は分ける", () => {
    const lines = mergeLineRects([
      box(10, 20, 40, 20),
      box(11, 70, 30, 18),
      box(40, 20, 80, 20),
    ]);
    expect(lines).toEqual<LineRect[]>([
      { top: 10, left: 20, right: 100, bottom: 30 },
      { top: 40, left: 20, right: 100, bottom: 60 },
    ]);
  });

  it("短い行を越えても覚えた桁へ戻る", () => {
    const longLine = [
      { offset: 0, left: 0, right: 10, top: 0, bottom: 16 },
      { offset: 1, left: 10, right: 20, top: 0, bottom: 16 },
      { offset: 2, left: 20, right: 30, top: 0, bottom: 16 },
      { offset: 3, left: 30, right: 40, top: 0, bottom: 16 },
      { offset: 4, left: 40, right: 50, top: 0, bottom: 16 },
    ];
    const shortLine = [
      { offset: 0, left: 0, right: 10, top: 20, bottom: 36 },
      { offset: 1, left: 10, right: 20, top: 20, bottom: 36 },
    ];
    const column = 45;
    expect(caretOnLine(longLine, column)?.offset).toBe(4);
    expect(caretOnLine(shortLine, column)?.offset).toBe(2);
    expect(caretOnLine(longLine, column)?.offset).toBe(4);
  });

  it("横位置は同じ桁、短い行は端に寄る", () => {
    const glyphs = [
      { offset: 0, left: 10, right: 20, top: 0, bottom: 16 },
      { offset: 1, left: 20, right: 30, top: 0, bottom: 16 },
      { offset: 2, left: 30, right: 40, top: 0, bottom: 16 },
    ];
    expect(caretOnLine(glyphs, 24)?.offset).toBe(1);
    expect(caretOnLine(glyphs, 0)?.offset).toBe(0);
    expect(caretOnLine(glyphs, 80)?.offset).toBe(3);
  });

  it("キャレットに近い行を選ぶ", () => {
    const lines: LineRect[] = [
      { top: 10, left: 0, right: 40, bottom: 30 },
      { top: 40, left: 0, right: 40, bottom: 60 },
    ];
    expect(lineIndexAt(lines, 12)).toBe(0);
    expect(lineIndexAt(lines, 38)).toBe(1);
  });
});
