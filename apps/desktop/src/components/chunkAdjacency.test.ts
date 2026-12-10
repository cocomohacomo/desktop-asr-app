import type { RecognitionLock } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { areAdjacent, chunkLockLabel } from "./ChunkList.tsx";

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

describe("chunkLockLabel（pen.dev APP-05）", () => {
  const lock = {
    window: {
      before: { kind: "audio", start: 100, end: 200 },
      target: { start: 200, end: 300 },
      after: { kind: "audio", start: 300, end: 400 },
    },
  } as unknown as RecognitionLock;

  it("前・指定区間・後の役割を出し、指定区間を優先する", () => {
    expect(chunkLockLabel({ start: 100, end: 200 }, [lock])).toBe("前・ロック");
    expect(chunkLockLabel({ start: 200, end: 300 }, [lock])).toBe("指定区間・ロック");
    expect(chunkLockLabel({ start: 150, end: 250 }, [lock])).toBe("指定区間・ロック");
    expect(chunkLockLabel({ start: 300, end: 400 }, [lock])).toBe("後・ロック");
    expect(chunkLockLabel({ start: 400, end: 500 }, [lock])).toBeNull();
    expect(chunkLockLabel({ start: 0, end: 100 }, [])).toBeNull();
  });

  it("前後が無い（null）ロックでは指定区間だけ", () => {
    const bare = {
      window: {
        before: { kind: "null" },
        target: { start: 200, end: 300 },
        after: { kind: "null" },
      },
    } as unknown as RecognitionLock;
    expect(chunkLockLabel({ start: 100, end: 200 }, [bare])).toBeNull();
    expect(chunkLockLabel({ start: 250, end: 260 }, [bare])).toBe("指定区間・ロック");
  });
});
