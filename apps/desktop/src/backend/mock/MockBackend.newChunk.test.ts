import type { CoreEvent, DocumentView } from "@desktop-asr/contract";
import { describe, expect, it, vi } from "vitest";
import { emptyGaps } from "../../app/newChunk.ts";
import { createMockBackend } from "./MockBackend.ts";

async function opened() {
  const backend = createMockBackend("gaps");
  const events: CoreEvent[] = [];
  backend.subscribe((e) => events.push(e));
  await new Promise((resolve) => setTimeout(resolve, 0));
  const document = async (): Promise<DocumentView> => {
    events.length = 0;
    await backend.invoke({ type: "GetDocumentSnapshot" });
    const snapshot = events.find((e) => e.type === "DocumentSnapshot");
    if (snapshot?.type !== "DocumentSnapshot") throw new Error("no snapshot");
    return snapshot.document;
  };
  return { backend, events, document };
}

const gapsOf = (d: DocumentView) =>
  emptyGaps(d.segments, { start: 0, end: d.audio!.totalSamples }, d.audio!.sampleRate);

describe("文字の無い所に新しいチャンク（Mock）", () => {
  it("打った文字を時刻順の位置に入れ、1 回で戻せる", async () => {
    const { backend, document } = await opened();
    const before = await document();
    const gap = gapsOf(before)[0]!;
    const command = {
      type: "CreateChunk",
      baseDocRevision: before.docRevision,
      from: gap.start,
      to: gap.end,
      text: " 拍手 ",
    } as const;
    expect(await backend.invoke(command)).toEqual({ status: "accepted" });
    const after = await document();
    const index = after.segments.findIndex((s) => s.text === "拍手");
    expect(after.segments[index]).toMatchObject({ start: gap.start, end: gap.end });
    expect(after.segments.every((s, i, all) => i === 0 || all[i - 1]!.start <= s.start)).toBe(true);
    expect(after.chunks.every((c, i, all) => i === 0 || all[i - 1]!.end <= c.start)).toBe(true);
    // 同じ所には、もう作れない。
    const again = await backend.invoke({ ...command, baseDocRevision: after.docRevision });
    expect(again.status).toBe("rejected");
    await backend.invoke({ type: "Undo" });
    expect((await document()).segments).toHaveLength(before.segments.length);
  });

  it("認識して作る。文字が出なければ知らせるだけ", async () => {
    const { backend, document, events } = await opened();
    const before = await document();
    const gap = gapsOf(before)[0]!;
    const rate = before.audio!.sampleRate;
    vi.useFakeTimers();
    try {
      const create = async (to: number) => {
        await backend.invoke({
          type: "CreateChunk",
          baseDocRevision: before.docRevision,
          from: gap.start,
          to,
          text: null,
        });
        await vi.advanceTimersByTimeAsync(1600);
      };
      await create(gap.start + rate / 2);
      expect(events.some((e) => e.type === "Notice" && e.code === "chunkNotHeard")).toBe(true);
      await create(gap.end);
    } finally {
      vi.useRealTimers();
    }
    expect((await document()).segments).toHaveLength(before.segments.length + 1);
  });
});

describe("範囲をチャンクに切り出す（Mock）", () => {
  it("既にある文字に掛かる範囲も、ちょうど 1 つのチャンクになり、外の文字は残る", async () => {
    const { backend, document } = await opened();
    const before = await document();
    const [first, second] = [before.segments[0]!, before.segments[1]!];
    const from = Math.round((first.start + first.end) / 2);
    const to = Math.round((second.start + second.end) / 2);
    vi.useFakeTimers();
    try {
      const command = { type: "RecutChunk", baseDocRevision: before.docRevision, from, to } as const;
      expect(await backend.invoke(command)).toEqual({ status: "accepted" });
      await vi.advanceTimersByTimeAsync(1600);
    } finally {
      vi.useRealTimers();
    }
    const after = await document();
    expect(after.chunks.filter((c) => c.start < to && from < c.end)).toMatchObject([{ start: from, end: to }]);
    const inside = after.segments.filter((s) => s.start < to && from < s.end);
    expect(inside).toMatchObject([{ start: from, end: to }]);
    expect(first.text.startsWith(after.segments[0]!.text)).toBe(true);
    expect(after.segments[0]!.id).toBe(first.id);
    await backend.invoke({ type: "Undo" });
    expect((await document()).segments.map((s) => s.text)).toEqual(before.segments.map((s) => s.text));
  });

  it("範囲の文字だけを消し、文字の無い範囲では断る", async () => {
    const { backend, document } = await opened();
    const before = await document();
    const first = before.segments[0]!;
    const from = Math.round((first.start + first.end) / 2);
    const command = { type: "ClearRange", baseDocRevision: before.docRevision, from, to: first.end } as const;
    expect(await backend.invoke(command)).toEqual({ status: "accepted" });
    const after = await document();
    expect(after.segments[0]).toMatchObject({ id: first.id, start: first.start, end: from });
    const again = await backend.invoke({ ...command, baseDocRevision: after.docRevision });
    expect(again.status).toBe("rejected");
  });
});

describe("録音の開始・終了時刻（Mock）", () => {
  it("入っていない時刻だけを入れる", async () => {
    const { backend, events } = await opened();
    const last = () => events.filter((e) => e.type === "ProjectChanged").at(-1);
    const metadata = () => {
      const event = last();
      return event?.type === "ProjectChanged" ? event.project.metadata : undefined;
    };
    await backend.invoke({
      type: "SetProjectMetadata",
      metadata: { ...metadata()!, recordedAt: null, recordedEndAt: "2020-01-01T10:00:00" },
    });
    await backend.invoke({ type: "StartRecording", withAsr: true } as never);
    expect(metadata()?.recordedAt).toMatch(/^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\d$/);
    await backend.invoke({ type: "StopRecording" });
    expect(metadata()?.recordedEndAt).toBe("2020-01-01T10:00:00");
  });

  it("再生している位置で分け、文字の無い所では断る", async () => {
    const { backend, document } = await opened();
    const before = await document();
    const first = before.segments[0]!;
    const at = Math.round((first.start + first.end) / 2);
    const split = { type: "SplitAt", baseDocRevision: before.docRevision, at } as const;
    expect(await backend.invoke(split)).toMatchObject({ status: "accepted" });
    const after = await document();
    expect(after.segments).toHaveLength(before.segments.length + 1);
    expect(after.segments[0]!.text + after.segments[1]!.text).toBe(first.text);
    const empty = { ...split, baseDocRevision: after.docRevision, at: gapsOf(before)[0]!.start + 1 };
    expect(await backend.invoke(empty)).toMatchObject({ status: "rejected", code: "SplitAtEdge" });
  });
});
