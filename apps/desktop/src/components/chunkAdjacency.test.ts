import { describe, expect, it } from "vitest";
import { areAdjacent } from "./ChunkList.tsx";

/** CODE-14: ID→位置の Map を使った結合可否の境界。 */
const order = (...ids: string[]) => new Map(ids.map((id, index) => [id, index] as const));

describe("areAdjacent", () => {
  const map = order("a", "b", "c", "d");

  it("2 つ未満は結合できない", () => {
    expect(areAdjacent(map, [])).toBe(false);
    expect(areAdjacent(map, ["b"])).toBe(false);
  });

  it("隣り合う選択は選んだ順によらず結合できる", () => {
    expect(areAdjacent(map, ["b", "c"])).toBe(true);
    expect(areAdjacent(map, ["d", "b", "c"])).toBe(true);
  });

  it("飛び飛びは結合できない", () => {
    expect(areAdjacent(map, ["a", "c"])).toBe(false);
  });

  it("重複した ID は 1 つとして数える", () => {
    expect(areAdjacent(map, ["a", "a"])).toBe(false);
    expect(areAdjacent(map, ["a", "a", "b"])).toBe(true);
  });

  it("消えた ID は数えない", () => {
    expect(areAdjacent(map, ["gone", "b"])).toBe(false);
    expect(areAdjacent(map, ["gone", "b", "c"])).toBe(true);
  });

  it("並べ替え後の位置で判定する", () => {
    expect(areAdjacent(order("c", "a", "b"), ["c", "a"])).toBe(true);
    expect(areAdjacent(order("c", "a", "b"), ["c", "b"])).toBe(false);
  });
});
