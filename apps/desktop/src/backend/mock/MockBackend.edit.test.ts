import type { CoreEvent, DocumentView, TextOp } from "@desktop-asr/contract";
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

  it("BreakParagraph と JoinParagraph は 1 回の元に戻すで戻る", async () => {
    const backend = createMockBackend("editing");
    let document: DocumentView | undefined;
    backend.subscribe((e) => {
      if (e.type === "DocumentSnapshot") document = e.document;
    });
    const latest = async () => {
      await backend.invoke({ type: "GetDocumentSnapshot" });
      await nextTick();
      return document!;
    };
    const before = await latest();
    const first = before.segments[0]!;
    await backend.invoke({
      type: "BreakParagraph",
      baseDocRevision: before.docRevision,
      at: { segmentId: first.id, offset: 2 },
    });
    const broken = await latest();
    const [left, right] = broken.segments;
    expect(left!.text + right!.text).toBe(first.text);
    expect([left!.id, right!.id]).not.toContain(first.id);
    expect([left!.paragraph, right!.paragraph]).toEqual([undefined, true]);
    await backend.invoke({
      type: "JoinParagraph",
      baseDocRevision: broken.docRevision,
      segmentIds: [right!.id],
      speakerId: null,
    });
    const joined = await latest();
    // 段落と話者だけが変わり、発話とチャンクは分かれたまま。
    expect(joined.segments[0]!.text + joined.segments[1]!.text).toBe(first.text);
    expect(joined.segments[1]!.paragraph).toBeFalsy();
    expect(joined.segments[1]!.speakerSpans[0]!.speakerId).toBeNull();
    expect(joined.segments[1]!.chunkIds).not.toEqual(joined.segments[0]!.chunkIds);
    await backend.invoke({ type: "Undo" });
    expect((await latest()).segments[1]!.paragraph).toBe(true);
    await backend.invoke({ type: "Undo" });
    expect((await latest()).segments[0]!.text).toBe(first.text);
  });

  it("発話の途中の段落の始まりは、発話をまたぐ削除・分割・結合に付いて動く", async () => {
    const backend = createMockBackend("editing");
    let document: DocumentView | undefined;
    backend.subscribe((e) => {
      if (e.type === "DocumentSnapshot") document = e.document;
    });
    const latest = async () => {
      await backend.invoke({ type: "GetDocumentSnapshot" });
      await nextTick();
      return document!;
    };
    const [first, second] = (await latest()).segments;
    const commit = async (ops: TextOp[]) =>
      expect(
        await backend.invoke({
          type: "CommitSegmentEdit",
          baseDocRevision: (await latest()).docRevision,
          ops,
        }),
      ).toEqual({ status: "accepted" });
    const at = (segmentId: string, offset: number) => ({ segmentId, offset });
    await commit([{ kind: "insert", at: at(first!.id, 1), text: "一\n二\n三" }]);
    expect((await latest()).segments[0]!.paragraphStarts).toEqual([2, 3]);
    // 段落の頭から次の発話の途中まで消す: 残りが頭を継ぐ。
    await commit([
      { kind: "delete", range: { start: at(first!.id, 3), end: at(second!.id, 1) } },
    ]);
    const cut = await latest();
    expect(cut.segments[0]!.paragraphStarts).toEqual([2]);
    expect(cut.segments[1]!.paragraph).toBe(true);
    await backend.invoke({
      type: "MergeSegments",
      baseDocRevision: cut.docRevision,
      segmentIds: cut.segments.slice(0, 2).map((s) => s.id),
    });
    const merged = await latest();
    expect(merged.segments[0]!.paragraphStarts).toEqual([2]);
    await backend.invoke({
      type: "SplitSegment",
      baseDocRevision: merged.docRevision,
      at: at(merged.segments[0]!.id, 2),
    });
    const split = await latest();
    expect(split.segments[0]!.paragraphStarts).toBeUndefined();
    expect(split.segments[1]!.paragraph).toBe(true);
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

  it("チャンクをまたぐ発話の結合は、チャンクも含めて 1 回の元に戻すで戻る", async () => {
    const backend = createMockBackend("editing");
    let doc: DocumentView | null = null;
    backend.subscribe((e) => {
      if (e.type === "DocumentSnapshot") doc = e.document;
    });
    const latest = async () => {
      await backend.invoke({ type: "GetDocumentSnapshot" });
      await nextTick();
      return structuredClone(doc!);
    };
    await nextTick();
    const before = await latest();
    const at = before.segments.findIndex(
      (s, i) => s.chunkIds[0] !== before.segments[i + 1]?.chunkIds[0],
    );
    const pair = before.segments.slice(at, at + 2);
    expect(pair).toHaveLength(2);
    await expect(
      backend.invoke({
        type: "MergeSegments",
        baseDocRevision: before.docRevision,
        segmentIds: pair.map((s) => s.id),
        joinChunks: true,
      }),
    ).resolves.toEqual({ status: "accepted" });
    const merged = await latest();
    expect(merged.segments[at]!.text).toBe(pair.map((s) => s.text).join(""));
    expect(merged.chunks).toHaveLength(before.chunks.length - 1);
    await backend.invoke({ type: "Undo" });
    const undone = await latest();
    expect(undone.segments.map((s) => s.text)).toEqual(before.segments.map((s) => s.text));
    expect(undone.chunks).toEqual(before.chunks);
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
