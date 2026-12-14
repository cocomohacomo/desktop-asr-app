import type { CoreEvent, StreamEvent } from "@desktop-asr/contract";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createMockBackend } from "./MockBackend.ts";

function nextTick(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

function wait(ms: number): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, ms));
}

describe("MockBackend APP-02/03 Stream", () => {
  afterEach(() => {
    vi.useRealTimers();
  });

  it("StartRecording で Status と Stream を流す", async () => {
    const backend = createMockBackend("idle");
    const events: CoreEvent[] = [];
    const stream: StreamEvent[] = [];
    backend.subscribe((e) => events.push(e));
    backend.subscribeStream((e) => stream.push(e));
    await nextTick();

    await expect(
      backend.invoke({ type: "StartRecording" }),
    ).resolves.toEqual({ status: "accepted" });
    await nextTick();
    const status = [...events]
      .reverse()
      .find((e) => e.type === "StatusChanged");
    expect(
      status?.type === "StatusChanged" && status.status.recording.state,
    ).toBe("recording");

    await wait(250);
    expect(stream.some((e) => e.type === "InputLevel")).toBe(true);
    expect(stream.some((e) => e.type === "RecordingHead")).toBe(true);
    expect(events.some((e) => e.type === "PartialUpdated")).toBe(true);

    await expect(
      backend.invoke({ type: "StopRecording" }),
    ).resolves.toEqual({ status: "accepted" });
    await nextTick();
    expect(events.some((e) => e.type === "PartialCleared")).toBe(true);
    expect(events.some((e) => e.type === "FinalCommitted")).toBe(false);
    expect(events.some((e) => e.type === "DocumentPatch")).toBe(false);
  });

  it("再生と RequestWaveform で PlaybackPosition / Peaks を返す", async () => {
    const backend = createMockBackend("playback");
    const events: CoreEvent[] = [];
    const stream: StreamEvent[] = [];
    backend.subscribe((e) => events.push(e));
    backend.subscribeStream((e) => stream.push(e));
    await nextTick();

    await expect(
      backend.invoke({ type: "SetPlaybackMode", mode: "segmentLoop" }),
    ).resolves.toEqual({ status: "accepted" });
    await nextTick();
    expect(
      events.some(
        (e) =>
          e.type === "PlaybackStateChanged" && e.playback.mode === "segmentLoop",
      ),
    ).toBe(true);

    await wait(250);
    expect(stream.some((e) => e.type === "PlaybackPosition")).toBe(true);

    await expect(
      backend.invoke({
        type: "RequestWaveform",
        requestId: 7,
        from: 0,
        to: 16_000,
        buckets: 32,
        perChannel: false,
      }),
    ).resolves.toEqual({ status: "accepted" });
    await nextTick();
    const peaks = stream.find((e) => e.type === "WaveformPeaks");
    expect(peaks?.type === "WaveformPeaks" && peaks.requestId).toBe(7);
    expect(
      peaks?.type === "WaveformPeaks" && peaks.lanes[0]?.max.length,
    ).toBe(32);

    await backend.invoke({ type: "SetPlaybackMode", mode: "stop" });
  });
});
