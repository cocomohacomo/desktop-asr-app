import { describe, expect, it } from "vitest";
import {
  anchoredScroll,
  bandColor,
  bandLanes,
  formatClockTick,
  clampZoom,
  loadTimelineZoom,
  pxPerSecond,
  saveTimelineZoom,
  speakerColorIndex,
  tickStepSeconds,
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
  boundaryKeyAction,
  fineBoundaryStep,
  chunkEdgeRange,
  chunkIndexAt,
  nudgeBoundary,
  timelineBoundaries,
  visibleRange,
} from "./timelineView.ts";
import { resolveBindings } from "./keyboardShortcuts.ts";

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
    // 1 秒目（16000）が上端から 100px に来る: y=18+4=22 → scrollTop 0 に丸める
    expect(timelineScrollFor({ start: 0, end: 32_000 }, 0.5, 100, 16_000, 4)).toBe(0);
    expect(timelineScrollFor({ start: 160_000, end: 160_000 }, 0, 10, 16_000, 4)).toBe(48);
  });
  it("引出線は両端で水平", () => {
    expect(leaderPath(10, 30, 32)).toBe("M0 10.0L32 30.0");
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
  const bs = timelineBoundaries(chunks, []);
  it("いちばん近い境界（最後のチャンクの終わりは境界ではない）", () => {
    expect(nearestBoundary(bs, 120)).toBe("chunk:a");
    expect(nearestBoundary(bs, 390)).toBe("chunk:b");
    expect(nearestBoundary(timelineBoundaries(chunks.slice(0, 1), []), 0)).toBeNull();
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
    expect(boundaryLockedBy(bs[0]!, [lock(350, 400)])).toBe(false);
    expect(boundaryLockedBy(bs[1]!, [lock(350, 400)])).toBe(true);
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

  const bs = timelineBoundaries(chunks, []);
  const keyOf = (id: string) => `chunk:${id}`;

  it("仮境界は隣のチャンクの中に収める", () => {
    const a = bs[0]!;
    expect(nudgeBoundary(a, 30 * 16_000, 16_000, 16_000)).toBe(31 * 16_000);
    expect(nudgeBoundary(a, 30 * 16_000, -1e9, 16_000)).toBe(16_000);
    expect(nudgeBoundary(a, 30 * 16_000, 1e9, 16_000)).toBe(59 * 16_000);
  });

  it("←→ で前後の境界へ（無ければ再生位置の前後）", () => {
    expect(adjacentBoundary(bs, null, 40 * 16_000, "next")).toBe(keyOf("b"));
    expect(adjacentBoundary(bs, null, 40 * 16_000, "prev")).toBe(keyOf("a"));
    expect(adjacentBoundary(bs, keyOf("a"), 0, "next")).toBe(keyOf("b"));
    expect(adjacentBoundary(bs, keyOf("b"), 0, "next")).toBe(keyOf("b"));
    expect(adjacentBoundary(bs, keyOf("a"), 0, "prev")).toBe(keyOf("a"));
    expect(adjacentBoundary([], null, 0, "next")).toBeNull();
  });
});

describe("発話境界（W1-3）", () => {
  const rate = 16_000;
  const chunks = [
    { id: "a", start: 0, end: 30 * rate },
    { id: "b", start: 30 * rate, end: 60 * rate },
  ];
  const seg = (id: string, start: number, end: number, timePrecision = "segment") => ({
    id,
    start: start * rate,
    end: end * rate,
    timePrecision,
  });

  it("同じチャンクで時間順に続く発話のあいだだけを境界にし、時刻順に並べる", () => {
    const bs = timelineBoundaries(chunks, [
      seg("s1", 0, 10),
      seg("s2", 12, 25),
      seg("s3", 31, 40),
      seg("s4", 35, 45), // s3 と重なる
      seg("s5", 46, 50, "chunk"),
      seg("s6", 51, 55),
    ]);
    expect(bs.map((b) => b.key)).toEqual(["segment:s1", "chunk:a"]);
    expect(bs[0]).toMatchObject({ kind: "segment", id: "s1", at: 10 * rate, min: 0, max: 25 * rate });
  });

  it("動かせる範囲は前の始まり〜後の終わり（チャンクの中）", () => {
    const [b] = timelineBoundaries([chunks[0]!], [seg("s1", 0, 10), seg("s2", 10, 20)]);
    expect(nudgeBoundary(b!, 10 * rate, -1e9, 1_600)).toBe(1_600);
    expect(nudgeBoundary(b!, 10 * rate, 1e9, 1_600)).toBe(20 * rate - 1_600);
  });
});

describe("境界のキー操作の割り当て", () => {
  const rate = 16_000;
  const chunks = [
    { id: "a", start: 0, end: 30 * rate },
    { id: "b", start: 30 * rate, end: 60 * rate },
    { id: "c", start: 60 * rate, end: 90 * rate },
  ];
  const seg = (id: string, start: number, end: number) => ({
    id,
    start: start * rate,
    end: end * rate,
    timePrecision: "segment",
  });
  // 発話境界: s1|s2 (10 秒)、s3|s4 (40 秒)。チャンク境界: 30 秒・60 秒。
  const bs = timelineBoundaries(chunks, [
    seg("s1", 0, 10),
    seg("s2", 10, 20),
    seg("s3", 31, 40),
    seg("s4", 40, 50),
  ]);
  const k = (e: Partial<Parameters<typeof boundaryKeyAction>[0]>) =>
    boundaryKeyAction({ key: "", shiftKey: false, altKey: false, ctrlKey: false, metaKey: false, ...e }, bindings);
  const bindings = resolveBindings();

  it("↑↓ で動かし、Shift なら細かく（10 ms）", () => {
    expect(k({ key: "ArrowDown" })).toEqual({ type: "move", direction: 1, fine: false });
    expect(k({ key: "ArrowUp", shiftKey: true })).toEqual({ type: "move", direction: -1, fine: true });
    expect(fineBoundaryStep(rate)).toBe(160);
  });

  it("←→・Tab で隣の境界、Shift+←→ で隣のチャンク境界。修飾キー付きは扱わない", () => {
    expect(k({ key: "ArrowRight" })).toEqual({ type: "go", direction: "next", chunkOnly: false });
    expect(k({ key: "ArrowLeft", shiftKey: true })).toEqual({ type: "go", direction: "prev", chunkOnly: true });
    expect(k({ key: "Tab", shiftKey: true })).toEqual({ type: "go", direction: "prev", chunkOnly: false });
    expect(k({ key: "Enter" })).toEqual({ type: "commit" });
    expect(k({ key: "Escape" })).toEqual({ type: "cancel" });
    expect(k({ key: "ArrowDown", altKey: true })).toBeNull();
    expect(k({ key: "a" })).toBeNull();
    const changed = resolveBindings([{ action: "boundaryEarlier", keys: ["K"] }]);
    const press = { shiftKey: false, altKey: false, ctrlKey: false, metaKey: false };
    expect(boundaryKeyAction({ key: "k", ...press }, changed)).toMatchObject({ type: "move" });
    expect(boundaryKeyAction({ key: "ArrowUp", ...press }, changed)).toBeNull();
  });

  it("チャンク境界だけをたどる（発話境界からでもその時刻の前後のチャンク境界へ）", () => {
    expect(bs.map((b) => b.key)).toEqual(["segment:s1", "chunk:a", "segment:s3", "chunk:b"]);
    expect(adjacentBoundary(bs, "segment:s1", 0, "next")).toBe("chunk:a");
    expect(adjacentBoundary(bs, "chunk:a", 0, "next", "chunk")).toBe("chunk:b");
    expect(adjacentBoundary(bs, "segment:s3", 0, "prev", "chunk")).toBe("chunk:a");
    expect(adjacentBoundary(bs, "segment:s3", 0, "next", "chunk")).toBe("chunk:b");
  });

  it("近くの境界はチャンク境界を優先できる（無ければ全部から）", () => {
    expect(nearestBoundary(bs, 11 * rate)).toBe("segment:s1");
    expect(nearestBoundary(bs, 11 * rate, "chunk")).toBe("chunk:a");
    const onlySegments = timelineBoundaries([chunks[0]!], [seg("s1", 0, 10), seg("s2", 10, 20)]);
    expect(nearestBoundary(onlySegments, 0, "chunk")).toBe("segment:s1");
  });
});

describe("目盛り", () => {
  it("拡大するほど数字が細かくなる", () => {
    expect(tickStepSeconds(128)).toBe(0.5);
    expect(tickStepSeconds(4)).toBe(15);
  });
  it("1 秒より細かい間隔は小数で出す", () => {
    expect(formatTick(12.5, 0.5)).toBe("00:12.5");
    expect(formatTick(75, 15)).toBe("01:15");
    expect(formatTick(3661, 60)).toBe("1:01:01");
  });
});

describe("発話境界のあるチャンク", () => {
  const chunks = [
    { id: "a", start: 0, end: 100 },
    { id: "b", start: 100, end: 200 },
    { id: "c", start: 250, end: 300 },
  ];
  const keys = (segments: { id: string; start: number; end: number }[]) =>
    timelineBoundaries(chunks, segments)
      .filter((b) => b.kind === "segment")
      .map((b) => [b.id, b.max]);

  it("同じチャンクで続く発話のあいだだけを境界にする", () => {
    expect(
      keys([
        { id: "1", start: 0, end: 40 },
        { id: "2", start: 50, end: 100 },
        { id: "3", start: 100, end: 150 },
        { id: "4", start: 160, end: 200 },
        { id: "5", start: 260, end: 270 },
        { id: "6", start: 280, end: 310 },
      ]),
    ).toEqual([
      ["1", 100],
      ["3", 200],
      ["5", 300],
    ]);
  });

  it("チャンクの隙間と範囲の外にある発話は境界にしない", () => {
    expect(
      keys([
        { id: "1", start: 210, end: 220 },
        { id: "2", start: 230, end: 240 },
        { id: "3", start: 310, end: 320 },
        { id: "4", start: 330, end: 340 },
      ]),
    ).toEqual([]);
  });
});

describe("キーで動かすチャンクの端", () => {
  const rate = 10;
  const span = (id: string, start: number, end: number) => ({ id, start, end });
  // a と b は接し、c は離れている。
  const chunks = [span("a", 0, 100), span("b", 100, 200), span("c", 250, 300)];
  const segments = [span("s1", 10, 100), span("s2", 110, 190), span("s3", 250, 300)];
  const limits = (index: number, edge: "start" | "end") =>
    chunkEdgeRange(chunks, segments, index, edge, rate, 400)?.limits;

  it("接していれば共通の境界、離れていれば隣か音声の端まで動かせる", () => {
    expect(limits(0, "end")).toEqual([11, 189]);
    expect(limits(1, "start")).toEqual(limits(0, "end"));
    expect(limits(1, "end")).toEqual([111, 250]);
    expect(limits(2, "start")).toEqual([200, 295]);
    expect(limits(2, "end")).toEqual([255, 400]);
    expect(limits(0, "start")).toEqual([0, 95]);
  });

  it("位置を含む、無ければ近いチャンクを選ぶ", () => {
    expect(chunkIndexAt(chunks, 100)).toBe(1);
    expect(chunkIndexAt(chunks, 240)).toBe(2);
    expect(chunkIndexAt([], 0)).toBe(-1);
  });
});

describe("録音時刻と帯の列", () => {
  it("時刻の目盛りは日をまたぐと 0 時から数える", () => {
    expect(formatClockTick(36_000, 15)).toBe("10:00:00");
    expect(formatClockTick(86_400 + 61, 1)).toBe("00:01:01");
    expect(formatClockTick(36_000.5, 0.5)).toBe("10:00:00.5");
  });
  it("同じ時間に話している発話だけを左右に分ける", () => {
    const at = (id: string, start: number, end: number) => ({ id, start, end });
    const lanes = bandLanes(
      [at("a", 0, 100), at("b", 50, 120), at("c", 119, 200), at("d", 200, 300), at("e", 310, 400)],
      100,
    );
    // b と c の重なりは 0.1 秒に満たないので、分けない。
    expect(Object.fromEntries(lanes)).toEqual({ a: 0, b: 1 });
  });
  it("長い発話の間の短い発話は、すべて反対の列に置く", () => {
    const list = [["a", 0, 1000], ["b", 100, 200], ["c", 300, 400]] as const;
    const lanes = bandLanes(list.map(([id, start, end]) => ({ id, start, end })), 100);
    expect(Object.fromEntries(lanes)).toEqual({ a: 0, b: 1, c: 1 });
  });
});
