import type { CoreEvent } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { timelineBoundaries } from "../../app/timelineView.ts";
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

  it("MoveSegmentBoundary で隣り合う発話の境界の時刻だけを動かす（W1-3）", async () => {
    const backend = createMockBackend("editing");
    const events: CoreEvent[] = [];
    backend.subscribe((e) => events.push(e));
    await nextTick();
    const snapshot = events.find((e) => e.type === "DocumentSnapshot");
    if (snapshot?.type !== "DocumentSnapshot") throw new Error("no snapshot");
    const doc = snapshot.document;
    const boundary = timelineBoundaries(doc.chunks, doc.segments).find(
      (b) => b.kind === "segment",
    );
    if (!boundary) throw new Error("動かせる発話境界がない");
    const to = Math.round((boundary.at + boundary.min) / 2) + 1;
    await expect(
      backend.invoke({
        type: "MoveSegmentBoundary",
        baseDocRevision: doc.docRevision,
        segmentId: boundary.id,
        to,
      }),
    ).resolves.toEqual({ status: "accepted" });
    await nextTick();
    const patch = [...events].reverse().find((e) => e.type === "DocumentPatch");
    if (patch?.type !== "DocumentPatch") throw new Error("no patch");
    const [left, right] = patch.patch.segmentBlocks[0]!.insert;
    expect(left!.end).toBe(to);
    expect(right!.start).toBe(to);
    await expect(
      backend.invoke({
        type: "MoveSegmentBoundary",
        baseDocRevision: patch.patch.docRevision,
        segmentId: boundary.id,
        to: boundary.max + 1,
      }),
    ).resolves.toMatchObject({ status: "rejected", code: "NoValidTime" });
  });

  it("MergeChunks で隣り合うチャンクを結合できる", async () => {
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
