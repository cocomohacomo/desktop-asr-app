import { describe, expect, it } from "vitest";
import { proofPercent } from "./useProofreading.ts";

describe("proofPercent（校正の進み具合）", () => {
  it("1 件でも済めば 1% 以上、全部済むまで 100% にしない", () => {
    expect(proofPercent(0, 1000)).toBe(0);
    expect(proofPercent(1, 1000)).toBe(1);
    expect(proofPercent(999, 1000)).toBe(99);
    expect(proofPercent(1000, 1000)).toBe(100);
    expect(proofPercent(0, 0)).toBe(0);
  });
});
