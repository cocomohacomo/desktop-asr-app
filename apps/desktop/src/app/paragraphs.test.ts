import type { SegmentView } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import {
  buildParagraphs,
  lineBlockStarts,
  needsSpaceBetween,
  paragraphBlocks,
  reuseParagraphs,
  segmentSpeakerKey,
} from "./paragraphs.ts";

const seg = (
  id: string,
  text: string,
  spans: [number, number, string | null][],
  chunk = "c1",
): SegmentView => ({
  id,
  text,
  start: 0,
  end: 1000,
  timePrecision: "exact" as SegmentView["timePrecision"],
  chunkIds: [chunk],
  speakerSpans: spans.map(([from, to, speakerId]) => ({ from, to, speakerId })),
  language: null,
  editProtected: false,
  locked: false,
  suggestions: [],
});

const names = new Map([
  ["a", "田中"],
  ["b", "佐藤"],
]);

describe("paragraphs", () => {
  it("セグメントの話者キー", () => {
    expect(segmentSpeakerKey(seg("s", "x", []))).toBeNull();
    expect(segmentSpeakerKey(seg("s", "x", [[0, 1, "a"]]))).toBe("a");
    expect(segmentSpeakerKey(seg("s", "xy", [[0, 1, "a"], [1, 2, "b"]]))).toBe(
      "mixed",
    );
  });

  it("同じ話者はチャンクをまたいでつなげ、話者が変わると分ける", () => {
    const list = buildParagraphs(
      [
        seg("1", "こんにちは。", [[0, 6, "a"]], "c1"),
        seg("2", "本日は。", [[0, 4, "a"]], "c2"),
        seg("3", "はい。", [[0, 3, "b"]], "c2"),
        seg("4", "続けます。", [[0, 5, "a"]], "c3"),
      ],
      names,
    );
    expect(list.map((p) => [p.id, p.label, p.segments.map((s) => s.id)])).toEqual([
      ["1", "田中", ["1", "2"]],
      ["3", "佐藤", ["3"]],
      ["4", "田中", ["4"]],
    ]);
  });

  it("見出しのある発話から新しい段落にする", () => {
    const list = buildParagraphs(
      [
        seg("1", "こんにちは。", [[0, 6, "a"]]),
        { ...seg("2", "議題です。", [[0, 5, "a"]]), heading: "議題 1" },
        seg("3", "続けます。", [[0, 5, "a"]]),
      ],
      names,
    );
    expect(list.map((p) => [p.segments.map((s) => s.id), p.heading ?? null])).toEqual([
      [["1"], null],
      [["2", "3"], "議題 1"],
    ]);
  });

  it("改段落の印のある発話から、同じ話者でも新しい段落にする", () => {
    const list = buildParagraphs(
      [
        seg("1", "あ", [[0, 1, "a"]]),
        { ...seg("2", "い", [[0, 1, "a"]]), paragraph: true },
        seg("3", "う", [[0, 1, "a"]]),
      ],
      names,
    );
    expect(list.map((p) => p.segments.map((s) => s.id))).toEqual([["1"], ["2", "3"]]);
  });

  it("未割当どうしはつなげ、複数話者のセグメントは単独の段落にする", () => {
    const list = buildParagraphs(
      [
        seg("1", "あ", []),
        seg("2", "い", []),
        seg("3", "うえ", [[0, 1, "a"], [1, 2, "b"]]),
        seg("4", "お", [[0, 1, "a"], [1, 1, "b"]]),
      ],
      names,
    );
    expect(list.map((p) => [p.speakerId, p.label, p.segments.length])).toEqual([
      [null, "未割当", 2],
      ["mixed", "複数（2人）", 1],
      ["mixed", "複数（2人）", 1],
    ]);
  });

  it("欧文どうしだけ空白を入れる", () => {
    expect(needsSpaceBetween("Hello.", "World")).toBe(true);
    expect(needsSpaceBetween("はい。", "World")).toBe(false);
    expect(needsSpaceBetween("OK", "はい")).toBe(false);
    const [p] = buildParagraphs(
      [seg("1", "Hello.", []), seg("2", "World", []), seg("3", "です", [])],
      names,
    );
    expect(p!.spaceBefore).toEqual([false, true, false]);
  });
});

describe("reuseParagraphs（変わらない段落は同じものを使い続ける）", () => {
  const a1 = seg("s1", "おはよう", [[0, 4, "a"]]);
  const a2 = seg("s2", "ございます", [[0, 5, "a"]]);
  const b1 = seg("s3", "はい", [[0, 2, "b"]]);

  it("変わった発話を含む段落だけが新しくなる", () => {
    const before = buildParagraphs([a1, a2, b1], names);
    const edited = { ...a2, text: "ございます。" };
    const after = reuseParagraphs(before, buildParagraphs([a1, edited, b1], names));
    expect(after[0]).not.toBe(before[0]);
    expect(after[0]!.segments[1]).toBe(edited);
    expect(after[1]).toBe(before[1]);
  });

  it("発話が増えた段落・名前が変わった段落は使い回さない", () => {
    const before = buildParagraphs([a1, b1], names);
    const grown = reuseParagraphs(before, buildParagraphs([a1, a2, b1], names));
    expect(grown[0]).not.toBe(before[0]);
    expect(grown[1]).toBe(before[1]);
    const renamed = reuseParagraphs(
      before,
      buildParagraphs([a1, b1], new Map([["a", "田中"], ["b", "鈴木"]])),
    );
    expect(renamed[0]).toBe(before[0]);
    expect(renamed[1]!.label).toBe("鈴木");
  });
});

describe("lineBlockStarts", () => {
  const ids = (n: number) => Array.from({ length: n }, (_, i) => ({ id: `seg-${i}` }));
  const heads = (list: { id: string }[]) => lineBlockStarts(list).map((at) => list[at]!.id);

  it("ふつうの長さの段落は分けない", () => {
    expect(lineBlockStarts(ids(40))).toEqual([0]);
  });

  it("長い段落は、発話が後ろに増えても前のまとまりを変えない", () => {
    const long = heads(ids(3000));
    expect(long.length).toBeGreaterThan(80);
    expect(long.length).toBeLessThan(180);
    const longer = heads(ids(3100));
    expect(longer.slice(0, long.length)).toEqual(long);
  });

  it("途中で発話が増減しても、ほかのまとまりはそのまま", () => {
    const list = ids(1000);
    const before = heads(list);
    const added = [...list.slice(0, 500), { id: "new" }, ...list.slice(500)];
    expect(heads(added).filter((id) => id !== "new")).toEqual(before);
  });
});

describe("paragraphBlocks", () => {
  const paragraph = (i: number) => ({
    id: `p-${i}`,
    speakerId: null,
    label: "",
    segments: [seg(`p-${i}`, "あ", [])],
    spaceBefore: [false],
  });
  const list = Array.from({ length: 1700 }, (_, i) => paragraph(i));

  it("すべての段落を、順番どおりに小さなまとまりへ分ける", () => {
    const blocks = paragraphBlocks([], list);
    expect(blocks.flat()).toEqual(list);
    expect(blocks.length).toBeGreaterThan(60);
    expect(blocks.length).toBeLessThan(180);
  });

  it("段落が増えたまとまりだけが新しくなる", () => {
    const before = paragraphBlocks([], list);
    const after = paragraphBlocks(before, [...list.slice(0, 800), paragraph(9999), ...list.slice(800)]);
    expect(before.filter((block) => !after.includes(block)).length).toBe(1);
  });
});
