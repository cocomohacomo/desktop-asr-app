import type { CoreEvent, DocumentView } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { createMockBackend } from "./MockBackend.ts";

function nextTick(): Promise<void> {
  return new Promise((resolve) => setTimeout(resolve, 0));
}

async function snapshot(
  backend: ReturnType<typeof createMockBackend>,
): Promise<DocumentView> {
  return new Promise((resolve) => {
    const off = backend.subscribe((e: CoreEvent) => {
      if (e.type === "DocumentSnapshot") {
        off?.();
        resolve(e.document);
      }
    });
    void backend.invoke({ type: "GetDocumentSnapshot" });
  });
}

describe("MockBackend UX-04 Segment をまたぐ編集", () => {
  it("1 つの置換で先頭の残り＋入力と末尾の残りを残し、間を消す", async () => {
    const backend = createMockBackend("editing");
    await nextTick();
    const before = await snapshot(backend);
    const [a, b, c] = before.segments;
    if (!a || !b || !c) throw new Error("need 3 segments");
    await expect(
      backend.invoke({
        type: "CommitSegmentEdit",
        baseDocRevision: before.docRevision,
        ops: [
          {
            kind: "replace",
            range: {
              start: { segmentId: a.id, offset: 1 },
              end: { segmentId: c.id, offset: 1 },
            },
            text: "X",
          },
        ],
      }),
    ).resolves.toEqual({ status: "accepted" });
    const after = await snapshot(backend);
    expect(after.segments.length).toBe(before.segments.length - 1);
    expect(after.segments[0]!.text).toBe(`${[...a.text][0]}X`);
    expect(after.segments[1]!.text).toBe([...c.text].slice(1).join(""));
    expect(after.segments.some((s) => s.id === b.id)).toBe(false);

    await backend.invoke({ type: "Undo" });
    const undone = await snapshot(backend);
    expect(undone.segments.map((s) => s.text)).toEqual(
      before.segments.map((s) => s.text),
    );
  });

  it("複数の操作に分けた Segment 横断は拒否する", async () => {
    const backend = createMockBackend("editing");
    await nextTick();
    const doc = await snapshot(backend);
    const [a, b] = doc.segments;
    const result = await backend.invoke({
      type: "CommitSegmentEdit",
      baseDocRevision: doc.docRevision,
      ops: [
        { kind: "insert", at: { segmentId: a!.id, offset: 0 }, text: "X" },
        { kind: "insert", at: { segmentId: b!.id, offset: 0 }, text: "Y" },
      ],
    });
    expect(result.status).toBe("rejected");
  });
});
