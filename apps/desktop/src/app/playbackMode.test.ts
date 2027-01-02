import { describe, expect, it } from "vitest";
import { hasLoopPoints, nextLoopMode, segmentAt } from "./playbackMode.ts";

describe("ループの切り替え", () => {
  it("なし ⇔ くり返し（A-B の点が揃っていれば A-B、なければ発話）", () => {
    expect(nextLoopMode("off", true)).toBe("range");
    expect(nextLoopMode("off", false)).toBe("segment");
    expect(nextLoopMode("segment", true)).toBe("off");
    expect(nextLoopMode("range", true)).toBe("off");
    expect(nextLoopMode("segment", false)).toBe("off");
  });

  it("A-B の点は両方あり A < B のときだけ揃う", () => {
    const base = {
      mode: "stop",
      loopMode: "off",
      cue: null,
      segmentId: null,
      rate: 1,
      volume: 1,
    } as const;
    expect(hasLoopPoints({ ...base, loopA: 10, loopB: 20 })).toBe(true);
    expect(hasLoopPoints({ ...base, loopA: 10, loopB: null })).toBe(false);
    expect(hasLoopPoints({ ...base, loopA: 30, loopB: 20 })).toBe(false);
  });
});

describe("再生位置の発話", () => {
  const segs = [
    { id: "a", start: 0, end: 100 },
    { id: "b", start: 150, end: 300 },
    { id: "c", start: 300, end: 400 },
  ];
  it("位置を含む発話を返し、隙間では null", () => {
    expect(segmentAt(segs, 0)).toBe("a");
    expect(segmentAt(segs, 120)).toBeNull();
    expect(segmentAt(segs, 300)).toBe("c");
    expect(segmentAt(segs, 999)).toBeNull();
  });
  it("重なって話している所は後から始まったほう、それが終われば長いほう", () => {
    const over = [
      { id: "long", start: 0, end: 500 },
      { id: "x", start: 100, end: 200 },
      { id: "y", start: 250, end: 300 },
    ];
    expect([50, 150, 220, 260, 400, 500].map((p) => segmentAt(over, p))).toEqual([
      "long", "x", "long", "y", "long", null,
    ]);
  });
});
