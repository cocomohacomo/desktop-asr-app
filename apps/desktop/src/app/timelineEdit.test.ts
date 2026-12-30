import { describe, expect, it } from "vitest";
import {
  boundaryKeyOf,
  gripRange,
  movedIndex,
  refOf,
  timelineUnits,
  unitIndex,
  unitIndexAt,
} from "./timelineEdit.ts";
import { timelineBoundaries } from "./timelineView.ts";

const RATE = 100;
const span = (id: string, start: number, end: number) => ({ id, start, end });
const chunks = [span("a", 0, 1000), span("b", 1000, 2000), span("c", 3000, 4000), span("d", 4000, 5000)];
// d には文字が無い（文字を消したチャンク）。
const segments = [span("s1", 0, 400), span("s2", 400, 900), span("s3", 1100, 2000), span("s4", 3000, 4000)];
const units = timelineUnits(chunks, segments, { start: 0, end: 6000 }, RATE);

describe("タイムラインで選ぶもの", () => {
  it("文字のあるチャンクと、文字の無い所を時刻順に並べる", () => {
    expect(units.map((u) => [u.chunkId, u.start, u.end, u.segmentIds])).toEqual([
      ["a", 0, 1000, ["s1", "s2"]],
      ["b", 1000, 2000, ["s3"]],
      [null, 2000, 3000, []],
      ["c", 3000, 4000, ["s4"]],
      [null, 4000, 6000, []],
    ]);
  });
  it("何も認識していない音声は、全体を 1 つの文字の無い所にする", () => {
    const only = timelineUnits([], [], { start: 0, end: 6000 }, RATE);
    expect(only.map((u) => [u.chunkId, u.start, u.end])).toEqual([[null, 0, 6000]]);
    expect(timelineUnits([], [], null, RATE)).toEqual([]);
  });
  it("前後・文字の無い所・最初と最後へ移り、端では止まる", () => {
    expect(movedIndex(units, 0, "prev")).toBe(0);
    expect(movedIndex(units, 0, "next")).toBe(1);
    expect(movedIndex(units, 0, "nextGap")).toBe(2);
    expect(movedIndex(units, 2, "nextGap")).toBe(4);
    expect(movedIndex(units, 4, "nextGap")).toBe(4);
    expect(movedIndex(units, 4, "prevGap")).toBe(2);
    expect(movedIndex(units, 1, "prevGap")).toBe(1);
    expect(movedIndex(units, 3, "first")).toBe(0);
    expect(movedIndex(units, 1, "last")).toBe(4);
  });
  it("作り直されて名前が変わっても、同じ時刻のものを選ぶ", () => {
    const ref = refOf(units[1]!);
    expect(unitIndex(units, ref)).toBe(1);
    expect(unitIndex(units, { ...ref, key: "無い" })).toBe(1);
    expect(unitIndexAt(units, 1000)).toBe(1);
    expect(unitIndexAt([], 0)).toBe(-1);
  });
});

describe("つかんだ端", () => {
  const boundaries = timelineBoundaries(chunks, segments);
  const range = (grip: Parameters<typeof gripRange>[0]) =>
    gripRange(grip, { chunks, segments }, boundaries, RATE, 6000);
  it("チャンクの端と、中の発話の境目を動かせる範囲", () => {
    expect(range({ kind: "edge", chunkId: "b", edge: "start" })).toEqual({ at: 1000, min: 401, max: 1950 });
    // 隣と離れた端は、隣のチャンクまで。
    expect(range({ kind: "edge", chunkId: "c", edge: "start" })).toMatchObject({ at: 3000, min: 2000 });
    expect(range({ kind: "inner", segmentId: "s1" })).toEqual({ at: 400, min: 10, max: 890 });
    expect(range({ kind: "inner", segmentId: "無い" })).toBeNull();
    expect(range({ kind: "edge", chunkId: "無い", edge: "end" })).toBeNull();
  });
  it("接したチャンクの始まりは、前のチャンクの終わりと同じ境界", () => {
    expect(boundaryKeyOf({ kind: "edge", chunkId: "b", edge: "start" }, chunks)).toBe("chunk:a");
    expect(boundaryKeyOf({ kind: "edge", chunkId: "c", edge: "start" }, chunks)).toBeNull();
    expect(boundaryKeyOf({ kind: "edge", chunkId: "d", edge: "end" }, chunks)).toBeNull();
  });
});
