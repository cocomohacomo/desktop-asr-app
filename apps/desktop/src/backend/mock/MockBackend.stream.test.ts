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
    // 認識経過表示は既定で無効。録音の途中でも切り替わる。
    expect(events.some((e) => e.type === "PartialUpdated")).toBe(false);
    await backend.invoke({ type: "SetLivePartials", enabled: true });
    await wait(250);
    expect(events.some((e) => e.type === "PartialUpdated")).toBe(true);

    await expect(
      backend.invoke({ type: "StopRecording" }),
    ).resolves.toEqual({ status: "accepted" });
    await nextTick();
    expect(events.some((e) => e.type === "PartialCleared")).toBe(true);
    expect(events.some((e) => e.type === "FinalCommitted")).toBe(false);
    expect(events.some((e) => e.type === "DocumentPatch")).toBe(false);
  });

  it("録音を一時停止すると時間が止まり、再開すると続きから進む", async () => {
    const backend = createMockBackend("idle");
    const events: CoreEvent[] = [];
    const stream: StreamEvent[] = [];
    backend.subscribe((e) => events.push(e));
    backend.subscribeStream((e) => stream.push(e));
    await nextTick();
    await backend.invoke({ type: "StartRecording" });
    await wait(250);
    await expect(backend.invoke({ type: "PauseRecording" })).resolves.toEqual({
      status: "accepted",
    });
    const lastState = () => {
      const last = [...events].reverse().find((e) => e.type === "StatusChanged");
      return last?.type === "StatusChanged" ? last.status.recording.state : null;
    };
    expect(lastState()).toBe("paused");
    const heads = () => stream.filter((e) => e.type === "RecordingHead").length;
    const before = heads();
    await wait(250);
    expect(heads()).toBe(before);
    await backend.invoke({ type: "ResumeRecording" });
    expect(lastState()).toBe("recording");
    await wait(250);
    expect(heads()).toBeGreaterThan(before);
    await expect(backend.invoke({ type: "StopRecording" })).resolves.toEqual({
      status: "accepted",
    });
    await expect(backend.invoke({ type: "ResumeRecording" })).resolves.toMatchObject({
      status: "rejected",
    });
  });

  it("再生で PlaybackPosition を返す", async () => {
    const backend = createMockBackend("playback");
    const events: CoreEvent[] = [];
    const stream: StreamEvent[] = [];
    backend.subscribe((e) => events.push(e));
    backend.subscribeStream((e) => stream.push(e));
    await backend.invoke({ type: "SetLoop", mode: "off" });
    await nextTick();

    await expect(
      backend.invoke({ type: "SetPlaybackMode", mode: "playing" }),
    ).resolves.toEqual({ status: "accepted" });
    await nextTick();
    expect(
      events.some(
        (e) =>
          e.type === "PlaybackStateChanged" && e.playback.mode === "playing",
      ),
    ).toBe(true);

    await wait(250);
    expect(stream.some((e) => e.type === "PlaybackPosition")).toBe(true);

    await backend.invoke({ type: "SetPlaybackMode", mode: "stop" });
  });

  it("ループなしは音声の終わりで止まる", async () => {
    vi.useFakeTimers();
    const backend = createMockBackend("editing");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await backend.invoke({ type: "SetLoop", mode: "off" });
    await backend.invoke({ type: "Seek", position: 0 });
    await backend.invoke({ type: "SetPlaybackMode", mode: "playing" });
    await backend.invoke({ type: "SetPlaybackMode", mode: "paused" });
    const paused = events.findLast((e) => e.type === "PlaybackStateChanged");
    expect(paused?.type === "PlaybackStateChanged" && paused.playback.mode).toBe("paused");
    await backend.invoke({ type: "SetPlaybackMode", mode: "playing" });
    await vi.advanceTimersByTimeAsync(3_600_000);
    const last = events.findLast((e) => e.type === "PlaybackStateChanged");
    expect(last?.type === "PlaybackStateChanged" && last.playback.mode).toBe("stop");
    vi.useRealTimers();
  });

  it("セグメントループは終端でその発話の先頭へ戻る", async () => {
    vi.useFakeTimers();
    const backend = createMockBackend("editing");
    const stream: StreamEvent[] = [];
    backend.subscribeStream((event) => stream.push(event));
    await backend.invoke({ type: "SetLoopSegment", segmentId: "s000000000000001" });
    await backend.invoke({ type: "SetLoop", mode: "segment" });
    await backend.invoke({ type: "SetPlaybackMode", mode: "playing" });
    stream.length = 0;

    const end = 20 * 16_000;
    const step = 1_600;
    await vi.advanceTimersByTimeAsync(20_000);
    const positions = stream.flatMap((event) =>
      event.type === "PlaybackPosition" ? [event.position] : [],
    );
    expect(positions.length).toBe(200);
    expect(Math.max(...positions)).toBe(end - step);
    expect(positions.at(-1)).toBe(0);
    expect(positions.every((position) => position >= 0 && position < end)).toBe(
      true,
    );

    stream.length = 0;
    await backend.invoke({
      type: "SetLoopSegment",
      segmentId: "s000000000000002",
    });
    await vi.advanceTimersByTimeAsync(20_000);
    const second = stream.flatMap((event) =>
      event.type === "PlaybackPosition" ? [event.position] : [],
    );
    const secondStart = 20 * 16_000;
    expect(second.at(-1)).toBe(secondStart);
    expect(
      second.every(
        (position) => position >= secondStart && position < secondStart * 2,
      ),
    ).toBe(true);

    await backend.invoke({ type: "SetPlaybackMode", mode: "stop" });
  });
});
