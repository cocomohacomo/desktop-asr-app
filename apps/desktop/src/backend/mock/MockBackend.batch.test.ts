import type { CoreEvent } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { createMockBackend } from "./MockBackend.ts";

function nextTick(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

describe("MockBackend APP-05/10", () => {
  it("EnqueueBatch で BatchChanged が届く", async () => {
    const backend = createMockBackend("idle");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    await expect(
      backend.invoke({
        type: "EnqueueBatch",
        paths: ["C:/a.wav", "C:/b.wav"],
        outputDir: "C:/out",
      }),
    ).resolves.toEqual({ status: "accepted" });
    await nextTick();
    const batch = [...events].reverse().find((e) => e.type === "BatchChanged");
    expect(batch?.type === "BatchChanged" && batch.batch.jobs.length).toBe(2);
  });

  it("RequestReRecognition で Segment が locked になる", async () => {
    const backend = createMockBackend("editing");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    const snapshot = events.find((e) => e.type === "DocumentSnapshot");
    const chunkId =
      snapshot?.type === "DocumentSnapshot"
        ? snapshot.document.chunks[0]?.id
        : null;
    expect(chunkId).toBeTruthy();
    await expect(
      backend.invoke({
        type: "RequestReRecognition",
        chunkIds: [chunkId!],
      }),
    ).resolves.toEqual({ status: "accepted" });
    await nextTick();
    const locks = [...events]
      .reverse()
      .find((e) => e.type === "RecognitionLockChanged");
    expect(
      locks?.type === "RecognitionLockChanged" && locks.locks.length > 0,
    ).toBe(true);
    const doc = [...events]
      .reverse()
      .find((e) => e.type === "DocumentSnapshot");
    expect(
      doc?.type === "DocumentSnapshot" &&
        doc.document.segments.some((s) => s.locked),
    ).toBe(true);
  });
});
