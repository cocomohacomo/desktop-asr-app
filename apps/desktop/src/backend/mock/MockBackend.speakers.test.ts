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
        off();
        resolve(e.document);
      }
    });
    void backend.invoke({ type: "GetDocumentSnapshot" });
  });
}

describe("MockBackend UX-05 話者の管理", () => {
  it("作成・改名・統合を Undo で戻せる", async () => {
    const backend = createMockBackend("editing");
    await nextTick();
    const before = await snapshot(backend);
    expect(
      await backend.invoke({ type: "CreateSpeaker", name: " 佐藤 " }),
    ).toEqual({ status: "accepted" });
    const created = await snapshot(backend);
    const sato = created.speakers.at(-1)!;
    expect(sato.name).toBe("佐藤");

    expect(
      (await backend.invoke({ type: "CreateSpeaker", name: "佐藤" })).status,
    ).toBe("rejected");

    await backend.invoke({
      type: "RenameSpeaker",
      speakerId: sato.id,
      name: "佐藤 蓮",
    });
    const renamed = await snapshot(backend);
    expect(renamed.speakers.at(-1)!.name).toBe("佐藤 蓮");

    const source = renamed.speakers[0]!;
    expect(
      await backend.invoke({
        type: "MergeSpeakers",
        baseDocRevision: renamed.docRevision,
        sourceId: source.id,
        targetId: sato.id,
      }),
    ).toEqual({ status: "accepted" });
    const merged = await snapshot(backend);
    expect(merged.speakers.some((s) => s.id === source.id)).toBe(false);
    expect(
      merged.segments.some((s) =>
        s.speakerSpans.some((span) => span.speakerId === source.id),
      ),
    ).toBe(false);

    await backend.invoke({ type: "Undo" });
    await backend.invoke({ type: "Undo" });
    await backend.invoke({ type: "Undo" });
    const undone = await snapshot(backend);
    expect(undone.speakers).toEqual(before.speakers);
    expect(undone.segments).toEqual(before.segments);
  });

  it("削除で参照を未割当に戻し、役割を付けられ、どちらも Undo で戻る", async () => {
    const backend = createMockBackend("editing");
    await nextTick();
    const before = await snapshot(backend);
    const target = before.speakers[1]!;
    await backend.invoke({
      type: "SetSpeakerRole",
      speakerId: target.id,
      role: " 記録 ",
    });
    expect((await snapshot(backend)).speakers[1]!.role).toBe("記録");
    const withRole = await snapshot(backend);
    expect(
      await backend.invoke({
        type: "DeleteSpeaker",
        baseDocRevision: withRole.docRevision,
        speakerId: target.id,
      }),
    ).toEqual({ status: "accepted" });
    const deleted = await snapshot(backend);
    expect(deleted.speakers.some((s) => s.id === target.id)).toBe(false);
    expect(
      deleted.segments.some((s) =>
        s.speakerSpans.some((span) => span.speakerId === target.id),
      ),
    ).toBe(false);
    await backend.invoke({ type: "Undo" });
    await backend.invoke({ type: "Undo" });
    const undone = await snapshot(backend);
    expect(undone.speakers).toEqual(before.speakers);
    expect(undone.segments).toEqual(before.segments);
  });
});
