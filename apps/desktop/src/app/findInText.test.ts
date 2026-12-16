import { describe, expect, it } from "vitest";
import { findMatches, stepMatch } from "./findInText.ts";

const segs = [
  { id: "a", text: "ＡＢＣとabcの会議" },
  { id: "b", text: "会議は会議室で" },
  { id: "c", text: "なし" },
];

describe("本文内の検索", () => {
  it("全角・半角と大文字・小文字を区別せず、発話ごとの位置を返す", () => {
    expect(findMatches(segs, "abc")).toEqual([
      { segmentId: "a", from: 0, to: 3 },
      { segmentId: "a", from: 4, to: 7 },
    ]);
    expect(findMatches(segs, "会議").map((m) => `${m.segmentId}${m.from}`)).toEqual([
      "a8",
      "b0",
      "b3",
    ]);
    expect(findMatches(segs, "")).toEqual([]);
    expect(findMatches(segs, "会議", 2)).toHaveLength(2);
  });
  it("次・前は端で回り、無いときはキャレットの発話から数える", () => {
    const m = findMatches(segs, "会議");
    expect(stepMatch(m, 2, 1)).toBe(0);
    expect(stepMatch(m, 0, -1)).toBe(2);
    expect(stepMatch(m, -1, 1, ["a", "b", "c"], "b")).toBe(1);
    expect(stepMatch(m, -1, -1, ["a", "b", "c"], "a")).toBe(0);
    expect(stepMatch(m, -1, 1, ["a", "b", "c"], "c")).toBe(0);
    expect(stepMatch([], 0, 1)).toBe(-1);
  });
});
