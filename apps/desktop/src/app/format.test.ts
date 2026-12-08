import { describe, expect, it } from "vitest";
import { formatClock, formatDuration, formatShort } from "./format.ts";

describe("format", () => {
  it("時:分:秒.ミリ秒", () => {
    expect(formatClock(16_000 * 61.2, 16_000)).toBe("00:01:01.200");
    expect(formatClock(16_000 * 3723.5, 16_000)).toBe("01:02:03.500");
  });
  it("分:秒と長さ", () => {
    expect(formatShort(16_000 * 76, 16_000)).toBe("01:16");
    expect(formatShort(16_000 * 3676, 16_000)).toBe("1:01:16");
    expect(formatDuration(16_000 * 132, 16_000)).toBe("02:12.000");
  });
});
