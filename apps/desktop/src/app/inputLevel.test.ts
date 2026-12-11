import { describe, expect, it } from "vitest";
import { amplitudeDbfs, levelFraction, toggleChannel } from "./inputLevel.ts";

describe("inputLevel", () => {
  it("dBFS をメーターの割合にする", () => {
    expect(levelFraction(0)).toBe(1);
    expect(levelFraction(-30)).toBeCloseTo(0.5);
    expect(levelFraction(-120)).toBe(0);
    expect(amplitudeDbfs(1)).toBe(0);
    expect(amplitudeDbfs(0)).toBe(-120);
  });

  it("チャンネルを切り替え、全部なら null、最後の 1 つは外さない", () => {
    expect(toggleChannel(null, 2, 1)).toEqual([0]);
    expect(toggleChannel([0], 2, 1)).toBeNull();
    expect(toggleChannel([0], 2, 0)).toEqual([0]);
    expect(toggleChannel([2], 4, 0)).toEqual([0, 2]);
  });
});
