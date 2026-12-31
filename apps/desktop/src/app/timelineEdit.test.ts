import { describe, expect, it } from "vitest";
import {
  boundaryKeyOf,
  caretRange,
  edgesOf,
  gripRange,
  movedCaret,
  nextGap,
  nextPoint,
  spanAt,
} from "./timelineEdit.ts";
import { timelineBoundaries } from "./timelineView.ts";

const RATE = 100;
const span = (id: string, start: number, end: number) => ({ id, start, end });
const chunks = [span("a", 0, 1000), span("b", 1000, 2000), span("c", 3000, 4000), span("d", 4000, 5000)];
// d には文字が無い（文字を消したチャンク）。
const segments = [span("s1", 0, 400), span("s2", 400, 900), span("s3", 1100, 2000), span("s4", 3000, 4000)];
const all = { start: 0, end: 6000 };

describe("タイムラインのカーソル", () => {
  it("Shift で起点から選び、離すと選択が消える", () => {
    let caret = movedCaret({ at: 100, anchor: null }, 110, true);
    caret = movedCaret(caret, 120, true);
    expect(caretRange(caret)).toEqual({ start: 100, end: 120 });
    // 起点をまたいで戻れる。
    expect(caretRange(movedCaret(caret, 80, true))).toEqual({ start: 80, end: 100 });
    expect(caretRange(movedCaret(caret, 100, true))).toBeNull();
    expect(movedCaret(caret, 130, false)).toEqual({ at: 130, anchor: null });
  });
  it("始まりと終わりを順にたどり、端では止まる", () => {
    const points = edgesOf(segments);
    expect(points).toEqual([0, 400, 900, 1100, 2000, 3000, 4000]);
    expect(nextPoint(points, 0, 1, all)).toBe(400);
    expect(nextPoint(points, 950, 1, all)).toBe(1100);
    expect(nextPoint(points, 950, -1, all)).toBe(900);
    expect(nextPoint(points, 4000, 1, all)).toBe(6000);
    expect(nextPoint(points, 0, -1, all)).toBe(0);
    // 切り取って残す範囲から出ない。
    expect(nextPoint(points, 1200, -1, { start: 1150, end: 6000 })).toBe(1150);
  });
  it("その時刻のチャンク。間なら無し、終わりちょうどなら前のもの", () => {
    expect(spanAt(chunks, 1000)?.id).toBe("b");
    expect(spanAt(chunks, 2000)?.id).toBe("b");
    expect(spanAt(chunks, 2500)).toBeNull();
  });
  it("文字の無い所を順に選ぶ", () => {
    const gaps = [{ start: 900, end: 1100 }, { start: 2000, end: 3000 }, { start: 4000, end: 6000 }];
    expect(nextGap(gaps, 0, null, 1)).toBe(gaps[0]);
    expect(nextGap(gaps, 1100, gaps[0]!, 1)).toBe(gaps[1]);
    expect(nextGap(gaps, 3000, gaps[1]!, -1)).toBe(gaps[0]);
    expect(nextGap(gaps, 6000, gaps[2]!, 1)).toBeNull();
    // 中にカーソルがあれば、その所から。
    expect(nextGap(gaps, 2500, null, 1)).toBe(gaps[1]);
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
