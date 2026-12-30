import { describe, expect, it } from "vitest";
import { draggedSpan, emptyGaps, firstSpan, gapAt, movedEdge, nearestGap } from "./newChunk.ts";

const RATE = 1000;
const span = (start: number, end: number) => ({ start: start * RATE, end: end * RATE });

describe("文字の無い所", () => {
  // 2〜5 秒と 4〜6 秒は同時に話している。6.2 秒までの隙間は短すぎる。
  const segments = [span(2, 5), span(4, 6), span(6.2, 8), span(3, 4)];
  const gaps = emptyGaps(segments, span(0, 60), RATE);

  it("発話の間と前後だけを数え、短すぎる隙間は除く", () => {
    expect(gaps).toEqual([span(0, 2), span(8, 60)]);
    expect(emptyGaps([], span(0, 60), RATE)).toEqual([span(0, 60)]);
    expect(emptyGaps([span(0, 60)], span(0, 60), RATE)).toEqual([]);
  });

  it("切り取る所には作らない", () => {
    expect(emptyGaps(segments, span(1, 9), RATE)).toEqual([span(1, 2), span(8, 9)]);
  });

  it("その時刻の所か、いちばん近い所を選ぶ", () => {
    expect(gapAt(gaps, 1 * RATE)).toEqual(span(0, 2));
    expect(gapAt(gaps, 5 * RATE)).toBeNull();
    expect(nearestGap(gaps, 3 * RATE)).toEqual(span(0, 2));
    expect(nearestGap(gaps, 7 * RATE)).toEqual(span(8, 60));
    expect(nearestGap([], 0)).toBeNull();
  });
});

describe("作る範囲", () => {
  it("短い所は全体、長い所は押した所の周りを選ぶ", () => {
    expect(firstSpan(span(0, 20), 3 * RATE, RATE)).toEqual(span(0, 20));
    expect(firstSpan(span(0, 100), 50 * RATE, RATE)).toEqual(span(35, 65));
    expect(firstSpan(span(0, 100), 0, RATE)).toEqual(span(0, 30));
    expect(firstSpan(span(0, 100), 99 * RATE, RATE)).toEqual(span(70, 100));
  });

  it("端は空いた所から出さず、短くしすぎない", () => {
    const gap = span(10, 20);
    const now = span(12, 15);
    expect(movedEdge(now, gap, "start", 0, RATE)).toEqual(span(10, 15));
    expect(movedEdge(now, gap, "start", 18 * RATE, RATE)).toEqual(span(14.5, 15));
    expect(movedEdge(now, gap, "end", 99 * RATE, RATE)).toEqual(span(12, 20));
    expect(movedEdge(now, gap, "end", 0, RATE)).toEqual(span(12, 12.5));
  });

  it("ドラッグは上下どちらへ引いてもよい", () => {
    const gap = span(10, 20);
    expect(draggedSpan(gap, 15 * RATE, 12 * RATE, RATE)).toEqual(span(12, 15));
    expect(draggedSpan(gap, 15 * RATE, 40 * RATE, RATE)).toEqual(span(15, 20));
    expect(draggedSpan(gap, 15 * RATE, 15.1 * RATE, RATE)).toEqual(gap);
  });
});
