import { describe, expect, it } from "vitest";
import { movedSpan, trimSummary, trimTarget } from "./trim.ts";

const audio = { sampleRate: 16_000, channels: 1, totalSamples: 160_000 };
const untrimmed = { audio };
const trimmed = { audio, trim: { keep: { start: 16_000, end: 128_000 }, discarded: [] } };

describe("音声の前後の切り取り", () => {
  it("動かした端だけが変わり、もう一方の切り取りは残る", () => {
    expect(movedSpan(trimmed, "start", 32_000)).toEqual({ start: 32_000, end: 128_000 });
    expect(movedSpan(trimmed, "end", 100_000.4)).toEqual({ start: 16_000, end: 100_000 });
  });

  it("音声の外へは出ず、反対の端との間に 0.5 秒を残す", () => {
    expect(movedSpan(untrimmed, "start", -5)).toEqual({ start: 0, end: 160_000 });
    expect(movedSpan(untrimmed, "end", 999_999)).toEqual({ start: 0, end: 160_000 });
    expect(movedSpan(trimmed, "start", 160_000)).toEqual({ start: 120_000, end: 128_000 });
    expect(movedSpan(trimmed, "end", 0)).toEqual({ start: 16_000, end: 24_000 });
  });

  it("全体を残すなら切り取りをやめる", () => {
    expect(trimTarget(untrimmed, { start: 0, end: 160_000 })).toBeNull();
    expect(trimTarget(untrimmed, { start: 0, end: 159_999 })).toEqual({ start: 0, end: 159_999 });
  });

  it("切り取る長さを先頭と末尾に分けて示す", () => {
    expect(trimSummary(untrimmed)).toBeNull();
    expect(trimSummary(trimmed)).toBe("先頭 00:01.000と末尾 00:02.000");
    expect(trimSummary({ audio, trim: { keep: { start: 8_000, end: 160_000 }, discarded: [] } })).toBe(
      "先頭 00:00.500",
    );
  });
});
