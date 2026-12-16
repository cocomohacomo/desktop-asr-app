import { describe, expect, it } from "vitest";
import {
  CHUNK_ROW_HEIGHT,
  groupHeight,
  groupOffsets,
  groupWindow,
  SEGMENT_ROW_HEIGHT,
  SEGMENTS_PADDING,
} from "./chunkWindow.ts";

describe("chunkWindow", () => {
  it("開いたチャンクは発話の数だけ高い（0 件でも 1 行）", () => {
    expect(groupHeight(false, 5)).toBe(CHUNK_ROW_HEIGHT);
    expect(groupHeight(true, 0)).toBe(
      CHUNK_ROW_HEIGHT + SEGMENTS_PADDING + SEGMENT_ROW_HEIGHT,
    );
    expect(groupHeight(true, 3)).toBe(
      CHUNK_ROW_HEIGHT + SEGMENTS_PADDING + 3 * SEGMENT_ROW_HEIGHT,
    );
  });

  it("見える範囲を累積の高さから選ぶ", () => {
    const offsets = groupOffsets(Array(1000).fill(44));
    expect(offsets.at(-1)).toBe(44_000);
    expect(groupWindow(offsets, 0, 440, 2)).toEqual({ start: 0, end: 13 });
    expect(groupWindow(offsets, 4400, 440, 2)).toEqual({ start: 98, end: 113 });
    expect(groupWindow(offsets, 1e9, 440, 2)).toEqual({ start: 998, end: 1000 });
  });

  it("高さが違う行でも範囲がずれない", () => {
    const offsets = groupOffsets([44, 500, 44, 44]);
    expect(groupWindow(offsets, 100, 50, 0)).toEqual({ start: 1, end: 2 });
    expect(groupWindow(offsets, 0, 0, 0)).toEqual({ start: 0, end: 1 });
    expect(groupWindow([0], 0, 100)).toEqual({ start: 0, end: 0 });
  });
});
