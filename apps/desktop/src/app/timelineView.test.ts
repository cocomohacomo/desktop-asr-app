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
  minorTickStepSeconds,
  formatTick,
  TIMELINE_DEFAULT_ZOOM,
  TIMELINE_PAD,
  leaderPath,
  samplesAtY,
  segmentAtTime,
  timelineScrollFor,
  timelineY,
  timelineBoundaryStep,
  nearestBoundary,
  boundaryLockedBy,
  formatPrecise,
  formatDelta,
  adjacentBoundary,
  nudgeBoundary,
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

describe("境界の修正", () => {
  const chunks = [
    { id: "a", start: 0, end: 100 },
    { id: "b", start: 100, end: 300 },
    { id: "c", start: 300, end: 400 },
  ];
  it("動かす量は拡大率の 2px 分（10ms 以上）で、押し続けると加速する", () => {
    expect(timelineBoundaryStep(16_000, 4, 0)).toBe(8_000);
    expect(timelineBoundaryStep(16_000, 128, 0)).toBe(250);
    expect(timelineBoundaryStep(16_000, 128, 10)).toBe(500);
    expect(timelineBoundaryStep(16_000, 128, 40)).toBe(2_000);
  });
  it("いちばん近い境界（最後のチャンクの終わりは境界ではない）", () => {
    expect(nearestBoundary(chunks, 120)).toBe("a");
    expect(nearestBoundary(chunks, 390)).toBe("b");
    expect(nearestBoundary(chunks.slice(0, 1), 0)).toBeNull();
  });
  it("再認識中の区間に接する境界はロック", () => {
    const lock = (start: number, end: number) =>
      ({
        window: {
          before: { kind: "none" },
          target: { kind: "audio", start, end },
          after: { kind: "none" },
        },
      }) as never;
    expect(boundaryLockedBy(chunks, "a", [lock(350, 400)])).toBe(false);
    expect(boundaryLockedBy(chunks, "b", [lock(350, 400)])).toBe(true);
    expect(boundaryLockedBy(chunks, "c", [])).toBe(true);
  });
  it("時刻と差の表示", () => {
    expect(formatPrecise(16_000 * 61.5, 16_000)).toBe("01:01.500");
    expect(formatDelta(-1_920, 16_000)).toBe("−0.120秒");
    expect(formatDelta(800, 16_000)).toBe("+0.050秒");
  });
});

describe("チャンク境界のキー操作（§16.20.2）", () => {
  const chunks = [
    { id: "a", start: 0, end: 30 * 16_000 },
    { id: "b", start: 30 * 16_000, end: 60 * 16_000 },
    { id: "c", start: 60 * 16_000, end: 90 * 16_000 },
  ];

  it("仮境界は隣のチャンクの中に収める", () => {
    expect(nudgeBoundary(chunks, "a", 30 * 16_000, 16_000, 16_000)).toBe(
      31 * 16_000,
    );
    expect(nudgeBoundary(chunks, "a", 30 * 16_000, -1e9, 16_000)).toBe(16_000);
    expect(nudgeBoundary(chunks, "a", 30 * 16_000, 1e9, 16_000)).toBe(
      59 * 16_000,
    );
    expect(nudgeBoundary(chunks, "c", 0, 1, 1)).toBeNull();
  });

  it("Shift+←→ で前後の境界へ（無ければ再生位置の前後）", () => {
    expect(adjacentBoundary(chunks, null, 40 * 16_000, "next")).toBe("b");
    expect(adjacentBoundary(chunks, null, 40 * 16_000, "prev")).toBe("a");
    expect(adjacentBoundary(chunks, "a", 0, "next")).toBe("b");
    expect(adjacentBoundary(chunks, "b", 0, "next")).toBe("b");
    expect(adjacentBoundary(chunks, "a", 0, "prev")).toBe("a");
    expect(adjacentBoundary([chunks[0]!], null, 0, "next")).toBeNull();
  });
});

describe("目盛りの細分化", () => {
  it("拡大するほど数字と細かい目盛りが細かくなる", () => {
    expect(tickStepSeconds(128)).toBe(0.5);
    expect(minorTickStepSeconds(128)).toBe(0.1);
    expect(minorTickStepSeconds(4)).toBe(5);
    expect(minorTickStepSeconds(1)).toBe(10);
  });
  it("1 秒より細かい間隔は小数で出す", () => {
    expect(formatTick(12.5, 0.5)).toBe("00:12.5");
    expect(formatTick(75, 15)).toBe("01:15");
    expect(formatTick(3661, 60)).toBe("1:01:01");
  });
});
