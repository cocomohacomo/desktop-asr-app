import { describe, expect, it } from "vitest";
import {
  DEFAULT_SEGMENT_GAP,
  MAX_SEGMENT_GAP,
  MIN_SEGMENT_GAP,
  clampSegmentGap,
  loadSegmentGap,
  saveSegmentGap,
} from "./segmentGap.ts";

describe("セグメントの間隔", () => {
  it("既定は 0px で、範囲外は端に収める", () => {
    expect(DEFAULT_SEGMENT_GAP).toBe(0);
    expect(clampSegmentGap(5.4)).toBe(5);
    expect(clampSegmentGap(-3)).toBe(MIN_SEGMENT_GAP);
    expect(clampSegmentGap(99)).toBe(MAX_SEGMENT_GAP);
    expect(clampSegmentGap(Number.NaN)).toBe(DEFAULT_SEGMENT_GAP);
  });

  it("保存した値を読み、空や壊れは既定", () => {
    expect(loadSegmentGap({ getItem: () => "12" })).toBe(12);
    expect(loadSegmentGap({ getItem: () => "80" })).toBe(MAX_SEGMENT_GAP);
    expect(loadSegmentGap({ getItem: () => null })).toBe(DEFAULT_SEGMENT_GAP);
    expect(loadSegmentGap({ getItem: () => "x" })).toBe(DEFAULT_SEGMENT_GAP);
    const saved: string[] = [];
    saveSegmentGap(7.2, { setItem: (_key, value) => saved.push(value) });
    expect(saved).toEqual(["7"]);
  });
});
