import { describe, expect, it } from "vitest";
import type { DocumentView, SegmentView } from "./generated/index.ts";
import { applyPatch } from "./patch.ts";

function segment(id: string, text: string): SegmentView {
  return {
    id,
    text,
    start: 0,
    end: 100,
    timePrecision: "segment",
    chunkIds: ["c000000000000001"],
    speakerSpans: [{ from: 0, to: [...text].length, speakerId: null }],
    language: null,
    editProtected: false,
    locked: false,
    suggestions: [],
  };
}

const base: DocumentView = {
  docRevision: 5,
  audio: null,
  chunks: [],
  segments: [segment("a", "あ"), segment("b", "い"), segment("c", "う")],
  speakers: [],
  locks: [],
};

describe("applyPatch", () => {
  it("アンカーの直後のSegment群を置き換える", () => {
    const next = applyPatch(base, {
      baseRevision: 5,
      docRevision: 6,
      segmentBlocks: [
        { afterId: "a", removeIds: ["b"], insert: [segment("b", "いい")] },
        { afterId: "c", removeIds: [], insert: [segment("d", "え")] },
      ],
    });
    expect(next?.docRevision).toBe(6);
    expect(next?.segments.map((s) => s.text)).toEqual(["あ", "いい", "う", "え"]);
    expect(base.segments).toHaveLength(3); // 元の文書は変えない
  });

  it("先頭への挿入と削除", () => {
    const next = applyPatch(base, {
      baseRevision: 5,
      docRevision: 6,
      segmentBlocks: [{ afterId: null, removeIds: ["a", "b"], insert: [] }],
    });
    expect(next?.segments.map((s) => s.id)).toEqual(["c"]);
  });

  it("変わったChunkの範囲だけを置き換える", () => {
    const chunk = (id: string, start: number) => ({
      id,
      start,
      end: start + 10,
      state: "recognized" as const,
      representativeSpeaker: { kind: "unknown" as const },
    });
    const chunks = [chunk("c1", 0), chunk("c2", 10), chunk("c3", 20)];
    const patch = {
      baseRevision: 5,
      docRevision: 6,
      segmentBlocks: [],
      chunkBlock: { at: 1, remove: 1, insert: [chunk("x", 10), chunk("y", 15)] },
    };
    const next = applyPatch({ ...base, chunks }, patch);
    expect(next?.chunks.map((c) => c.id)).toEqual(["c1", "x", "y", "c3"]);
    // 送られてこなければ手元のものを使い続ける。範囲が合わなければ再同期する。
    expect(
      applyPatch({ ...base, chunks }, { ...patch, chunkBlock: undefined })?.chunks,
    ).toBe(chunks);
    expect(applyPatch(base, patch)).toBeNull();
  });

  it("版が連続しない・前提が合わない場合は null（再同期する）", () => {
    expect(
      applyPatch(base, { baseRevision: 4, docRevision: 6, segmentBlocks: [] }),
    ).toBeNull();
    expect(
      applyPatch(base, {
        baseRevision: 5,
        docRevision: 6,
        segmentBlocks: [{ afterId: "a", removeIds: ["c"], insert: [] }],
      }),
    ).toBeNull();
    expect(
      applyPatch(base, {
        baseRevision: 5,
        docRevision: 6,
        segmentBlocks: [{ afterId: "zz", removeIds: [], insert: [] }],
      }),
    ).toBeNull();
  });
});
