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
  TIMELINE_PAD,
  leaderPath,
  samplesAtY,
  segmentAtTime,
  timelineScrollFor,
  timelineY,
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

describe("タイムラインと本文の対応", () => {
  const segs = [
    { start: 0, end: 10 },
    { start: 20, end: 30 },
    { start: 30, end: 50 },
  ];
  it("時刻からセグメントと位置を引く（すき間は次、末尾より後は最後）", () => {
    expect(segmentAtTime(segs, 5)).toEqual({ index: 0, fraction: 0.5 });
    expect(segmentAtTime(segs, 15)).toEqual({ index: 1, fraction: 0 });
    expect(segmentAtTime(segs, 40)).toEqual({ index: 2, fraction: 0.5 });
    expect(segmentAtTime(segs, 99)).toEqual({ index: 2, fraction: 1 });
    expect(segmentAtTime([], 5)).toBeNull();
  });
  it("y と時刻を行き来できる", () => {
    const y = timelineY(32_000, 16_000, 4);
    expect(y).toBe(TIMELINE_PAD + 8);
    expect(samplesAtY(y, 16_000, 4)).toBe(32_000);
    expect(samplesAtY(0, 16_000, 4)).toBe(0);
  });
  it("本文の基準の時刻がタイムラインの同じ高さに来る", () => {
    // 1 秒目（16000）が上端から 100px に来る: y=12+4=16 → scrollTop 0 に丸める
    expect(timelineScrollFor({ start: 0, end: 32_000 }, 0.5, 100, 16_000, 4)).toBe(0);
    expect(timelineScrollFor({ start: 160_000, end: 160_000 }, 0, 10, 16_000, 4)).toBe(42);
  });
  it("引出線は両端で水平", () => {
    expect(leaderPath(10, 30, 32)).toBe("M0 10.0C16 10.0 16 30.0 32 30.0");
  });
});
