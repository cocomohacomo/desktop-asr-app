import { describe, expect, it } from "vitest";
import { movedOffset } from "./movedOffset.ts";

describe("movedOffset（差し替えの後の選択）", () => {
  it("差し替わった範囲を選んだまま、長さの変化に合わせる", () => {
    // 「今日は[会議]です」→「今日は[懐疑論]です」
    expect(movedOffset("今日は会議です", "今日は懐疑論です", 3, false)).toBe(3);
    expect(movedOffset("今日は会議です", "今日は懐疑論です", 5, true)).toBe(6);
    // 終わりに足された・端が削られた
    expect(movedOffset("今日は会議です", "今日は会議室です", 5, true)).toBe(6);
    expect(movedOffset("今日は会議室です", "今日は会議です", 6, true)).toBe(5);
  });
  it("前にあれば動かず、後ろにあれば同じ文字に付いて動く", () => {
    expect(movedOffset("今日は会議です", "今日は懐疑論です", 1, false)).toBe(1);
    expect(movedOffset("今日は会議です", "今日は懐疑論です", 6, false)).toBe(7);
  });
  it("差し替わった中のキャレットは、本文の外へ出ない", () => {
    expect(movedOffset("あいうえお", "か", 4, false)).toBeLessThanOrEqual(1);
  });
});

describe("文字の途中", () => {
  it("濁点や絵文字の途中には置かない", () => {
    const after = "か\u3099く";
    expect(movedOffset("かく", after, 1, false)).not.toBe(1);
    for (let at = 0; at <= 2; at += 1) {
      for (const end of [true, false]) expect([0, 2, 3]).toContain(movedOffset("かく", after, at, end));
    }
  });
});
