import { describe, expect, it } from "vitest";
import { firstNot, rowGroupAt } from "./rowGroups.ts";

/** 高さ 20 のまとまりを縦に並べた本文（段落の間は 5 あける）。 */
function body(groups: string[][]) {
  const elements = groups.map((ids, i) => ({
    getBoundingClientRect: () => ({ bottom: i * 25 + 20 }),
    querySelector: () => ({ dataset: { segment: ids[0] } }),
    querySelectorAll: () => [],
  }));
  return { querySelectorAll: () => elements } as unknown as ParentNode;
}
const indexOf = new Map(["a", "b", "c", "d", "e", "f"].map((id, i) => [id, i] as const));
const root = body([["a", "b"], ["c"], ["d", "e", "f"]]);

describe("rowGroupAt", () => {
  it("高さの所のまとまりの、発話の範囲を返す", () => {
    expect(rowGroupAt(root, indexOf, 0)).toEqual({ start: 0, end: 2 });
    expect(rowGroupAt(root, indexOf, 30)).toEqual({ start: 2, end: 3 });
    expect(rowGroupAt(root, indexOf, 60)).toEqual({ start: 3, end: 6 });
  });

  it("まとまりの間ならすぐ下、すべてより下なら最後の次", () => {
    expect(rowGroupAt(root, indexOf, 22)).toEqual({ start: 2, end: 3 });
    expect(rowGroupAt(root, indexOf, 500)).toEqual({ start: 6, end: 6 });
  });
});

it("firstNot は境目の番号を返す", () => {
  expect(firstNot(0, 10, (i) => i < 7)).toBe(7);
  expect(firstNot(0, 0, () => true)).toBe(0);
});
