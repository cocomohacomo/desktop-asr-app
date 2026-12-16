import { describe, expect, it } from "vitest";
import {
  anchoredScroll,
  bandColor,
  clampZoom,
  loadTimelineZoom,
  pxPerSecond,
  saveTimelineZoom,
  speakerColorIndex,
  tickStepSeconds,
  TIMELINE_DEFAULT_ZOOM,
  visibleRange,
} from "./timelineView.ts";

const memory = () => {
  const map = new Map<string, string>();
  return {
    getItem: (k: string) => map.get(k) ?? null,
    setItem: (k: string, v: string) => void map.set(k, v),
  };
};

describe("timelineView", () => {
  it("拡大率は範囲内に収めて保存する", () => {
    expect(clampZoom(-3)).toBe(0);
    expect(clampZoom(99)).toBe(7);
    expect(clampZoom(Number.NaN)).toBe(TIMELINE_DEFAULT_ZOOM);
    const store = memory();
    expect(loadTimelineZoom(store)).toBe(TIMELINE_DEFAULT_ZOOM);
    saveTimelineZoom(5, store);
    expect(loadTimelineZoom(store)).toBe(5);
    expect(pxPerSecond(0)).toBe(1);
  });

  it("目盛りは 48px 以上あける", () => {
    expect(tickStepSeconds(4)).toBe(15);
    expect(tickStepSeconds(64)).toBe(1);
    expect(tickStepSeconds(1)).toBe(60);
  });

  it("話者の色番号と帯の色", () => {
    const colors = speakerColorIndex(
      Array.from({ length: 11 }, (_, i) => ({ id: `s${i}` })),
    );
    expect(colors.get("s0")).toBe(1);
    expect(colors.get("s9")).toBe(1);
    const span = (speakerId: string | null) => ({ from: 0, to: 1, speakerId });
    expect(bandColor({ speakerSpans: [span("s1")] }, colors)).toBe(
      "var(--speaker-2)",
    );
    expect(bandColor({ speakerSpans: [] }, colors)).toBe("var(--speaker-none)");
    expect(
      bandColor({ speakerSpans: [span(null), span("s2")] }, colors),
    ).toBe("var(--speaker-3)");
  });

  it("表示範囲にかかるセグメントだけを選ぶ", () => {
    const segs = [0, 10, 20, 30, 40].map((s) => ({ start: s, end: s + 8 }));
    expect(visibleRange(segs, 9, 21)).toEqual([1, 3]);
    expect(visibleRange(segs, 19, 19)).toEqual([2, 2]);
    expect(visibleRange(segs, 5, 31)).toEqual([0, 4]);
    expect(visibleRange(segs, 100, 200)).toEqual([5, 5]);
  });

  it("拡大の基準位置の時刻を保つ", () => {
    // 4px/s でスクロール 400、基準 100px → 125 秒。8px/s では 1000-100=900。
    expect(anchoredScroll(400, 100, 4, 8)).toBe(900);
    expect(anchoredScroll(0, 0, 4, 1)).toBe(0);
  });
});
