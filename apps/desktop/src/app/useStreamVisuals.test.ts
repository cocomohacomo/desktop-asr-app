import { afterEach, describe, expect, it, vi } from "vitest";
import { createStreamStore } from "./useStreamVisuals.ts";

describe("createStreamStore", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("retains every peak lane and its request identity", () => {
    const frames: FrameRequestCallback[] = [];
    vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => {
      frames.push(cb);
      return frames.length;
    });
    vi.stubGlobal("cancelAnimationFrame", () => {});
    const store = createStreamStore();
    const firstLane = { min: [-0.2], max: [0.4] };
    const secondLane = { min: [-0.5], max: [0.7] };
    store.apply({
      type: "WaveformPeaks",
      requestId: 42,
      from: 0,
      to: 16_000,
      lanes: [firstLane, secondLane],
    });
    frames[0]!(0);
    expect(store.get().peaks).toEqual([firstLane, secondLane]);
    expect(store.get().peaksRequestId).toBe(42);
  });

  it("溜めた更新を rAF ごとに 1 回だけ知らせ、未発火の間は前の値を返す", () => {
    const frames: FrameRequestCallback[] = [];
    vi.stubGlobal("requestAnimationFrame", (cb: FrameRequestCallback) => {
      frames.push(cb);
      return frames.length;
    });
    vi.stubGlobal("cancelAnimationFrame", () => {});
    const store = createStreamStore();
    const listener = vi.fn();
    store.subscribe(listener);
    store.apply({ type: "PlaybackPosition", position: 100 });
    store.apply({ type: "PlaybackPosition", position: 200 });
    expect(frames).toHaveLength(1);
    expect(store.get().playbackPosition).toBe(0);
    frames[0]!(0);
    expect(listener).toHaveBeenCalledTimes(1);
    const first = store.get();
    expect(first.playbackPosition).toBe(200);
    // 次の更新はまとめ直すまで前の値（同じ参照）を返す。
    store.apply({ type: "PlaybackPosition", position: 300 });
    expect(store.get()).toBe(first);
    frames[1]!(0);
    expect(store.get().playbackPosition).toBe(300);
    expect(first.playbackPosition).toBe(200);
  });
});
