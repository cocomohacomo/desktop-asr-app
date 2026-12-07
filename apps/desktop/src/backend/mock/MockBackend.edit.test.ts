import type { CoreEvent } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { createMockBackend } from "./MockBackend.ts";

function nextTick(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

describe("MockBackend APP-04 split/merge/assign", () => {
  it("SplitSegment と MergeSegments ができる", async () => {
    const backend = createMockBackend("editing");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    const snapshot = events.find((e) => e.type === "DocumentSnapshot");
    if (snapshot?.type !== "DocumentSnapshot") throw new Error("no snapshot");
    const segment = snapshot.document.segments[0]!;
    const offset = Math.floor([...segment.text].length / 2);
    await expect(
      backend.invoke({
        type: "SplitSegment",
        baseDocRevision: snapshot.document.docRevision,
        at: { segmentId: segment.id, offset },
      }),
    ).resolves.toEqual({ status: "accepted" });
    await nextTick();
    const afterSplit = [...events]
      .reverse()
      .find((e) => e.type === "DocumentPatch");
    expect(afterSplit?.type).toBe("DocumentPatch");

    const latest = await new Promise<{
      type: "DocumentSnapshot";
      document: (typeof snapshot)["document"];
    }>((resolve) => {
      backend.subscribe((e) => {
        if (e.type === "DocumentSnapshot") resolve(e);
      });
      void backend.invoke({ type: "GetDocumentSnapshot" });
    });
    const ids = latest.document.segments.slice(0, 2).map((s) => s.id);
    await expect(
      backend.invoke({
        type: "MergeSegments",
        baseDocRevision: latest.document.docRevision,
        segmentIds: ids,
      }),
    ).resolves.toEqual({ status: "accepted" });
  });

  it("MergeChunks で隣り合う Chunk を結合できる", async () => {
    const backend = createMockBackend("suggestions");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    const snapshot = events.find((e) => e.type === "DocumentSnapshot");
    if (snapshot?.type !== "DocumentSnapshot") throw new Error("no snapshot");
    const [a, b] = snapshot.document.chunks;
    expect(a && b).toBeTruthy();
    await expect(
      backend.invoke({
        type: "MergeChunks",
        baseDocRevision: snapshot.document.docRevision,
        chunkIds: [a!.id, b!.id],
      }),
    ).resolves.toEqual({ status: "accepted" });
    await nextTick();
    const after = [...events]
      .reverse()
      .find((e) => e.type === "DocumentSnapshot");
    expect(
      after?.type === "DocumentSnapshot" && after.document.chunks.length,
    ).toBe(1);
  });
});
