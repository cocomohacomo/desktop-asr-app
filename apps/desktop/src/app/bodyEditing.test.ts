import type { SegmentView } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { extractedSegments, rightOf, sharesChunkWithPrevious } from "./bodyEditing.ts";
import { areAdjacent, chunkIdsOf } from "./paragraphJoin.ts";

const doc = (...segments: [id: string, text: string][]) => ({
  segments: segments.map(([id, text]) => ({ id, text }) as SegmentView),
});

describe("rightOf（分けた後ろ側の発話）", () => {
  it("新しい ID で、後ろ側の文字を持つ発話を返す", () => {
    const before = doc(["a", "はい"], ["b", "今日は晴れ"]);
    const after = doc(["a", "はい"], ["n1", "今日は"], ["n2", "晴れ"]);
    expect(rightOf(before, after, "晴れ", 1)?.id).toBe("n2");
  });

  it("左右の文字が同じでも、元からある発話は選ばない", () => {
    const before = doc(["a", "はい"], ["b", "ええはい"]);
    const after = doc(["a", "はい"], ["n1", "ええ"], ["n2", "はい"]);
    expect(rightOf(before, after, "はい", 1)?.id).toBe("n2");
  });

  it("文字で見つからなければ元の次の位置、文書が無ければ undefined", () => {
    const before = doc(["b", "今日は晴れ"]);
    const after = doc(["n1", "今日は"], ["n2", "晴れ。"]);
    expect(rightOf(before, after, "晴れ", 0)?.id).toBe("n2");
    expect(rightOf(before, null, "晴れ", 0)).toBeUndefined();
  });
});

describe("chunkIdsOf（発話が掛かるチャンク）", () => {
  it("掛かるチャンクだけを時間順に返す", () => {
    const chunk = (id: string, start: number) => ({ id, start, end: start + 10 });
    const chunks = [chunk("c2", 10), chunk("c1", 0), chunk("c3", 20)];
    const segments = [{ chunkIds: ["c1", "c2"] }, { chunkIds: ["c2"] }];
    expect(chunkIdsOf({ chunks } as Parameters<typeof chunkIdsOf>[0], segments)).toEqual([
      "c1",
      "c2",
    ]);
  });
});

describe("areAdjacent（結合できる選び方か）", () => {
  it("続いている発話だけを結合できる", () => {
    const { segments } = doc(["a", ""], ["b", ""], ["c", ""]);
    expect(areAdjacent(segments, new Set(["c", "b"]))).toBe(true);
    expect(areAdjacent(segments, new Set(["a", "c"]))).toBe(false);
    expect(areAdjacent(segments, new Set())).toBe(false);
  });
});

describe("extractedSegments（選択を切り出した後の発話）", () => {
  const body = {
    segments: [
      { id: "a", text: "はいはい", chunkIds: ["c1"] },
      { id: "b", text: "今日は晴れ", chunkIds: ["c1"] },
      { id: "c", text: "明日は雨", chunkIds: ["c2"] },
    ] as unknown as SegmentView[],
  };
  const span = (from: [string, number], to: [string, number]) => ({
    start: { segmentId: from[0], offset: from[1] },
    end: { segmentId: to[0], offset: to[1] },
  });

  it("発話の途中なら分けた後ろ側、発話の境目なら同じ発話から数える", () => {
    expect(extractedSegments(body, span(["b", 2], ["b", 4]))).toEqual({ index: 2, count: 1 });
    expect(extractedSegments(body, span(["b", 0], ["b", 5]))).toEqual({ index: 1, count: 1 });
    expect(extractedSegments(body, span(["b", 2], ["c", 2]))).toEqual({ index: 2, count: 2 });
    // 1 文字も入っていない両端の発話は数えない。
    expect(extractedSegments(body, span(["a", 4], ["c", 0]))).toEqual({ index: 1, count: 1 });
  });

  it("すでに 1 つのチャンクなら null", () => {
    expect(extractedSegments(body, span(["c", 0], ["c", 4]))).toBeNull();
    expect(extractedSegments(body, span(["a", 0], ["b", 5]))).toBeNull();
    expect(extractedSegments(body, span(["a", 0], ["c", 4]))).toEqual({ index: 0, count: 3 });
  });
});

describe("sharesChunkWithPrevious（段落の境目でもチャンクを分けられるか）", () => {
  it("前の発話と同じチャンクに掛かるときだけ true", () => {
    const segments = [["c1"], ["c1", "c2"], ["c2"], ["c3"]].map((chunkIds) => ({ chunkIds }));
    expect(segments.map((_, i) => sharesChunkWithPrevious(segments, i))).toEqual([
      false, true, true, false,
    ]);
  });
});
