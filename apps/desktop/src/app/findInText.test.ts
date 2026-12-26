import { describe, expect, it } from "vitest";
import { findMatches, matchFrom, stepMatch } from "./findInText.ts";

const segs = [
  { id: "a", text: "ＡＢＣとabcの会議" },
  { id: "b", text: "会議は会議室で" },
  { id: "c", text: "なし" },
];

describe("本文内の検索", () => {
  it("全角・半角と大文字・小文字を区別せず、発話ごとの位置を返す", () => {
    expect(findMatches([{ segments: [segs].flat() }], "abc")).toEqual([
      { segmentId: "a", from: 0, to: 3 },
      { segmentId: "a", from: 4, to: 7 },
    ]);
    expect(findMatches([{ segments: [segs].flat() }], "会議").map((m) => `${m.segmentId}${m.from}`)).toEqual([
      "a8",
      "b0",
      "b3",
    ]);
    expect(findMatches([{ segments: [segs].flat() }], "")).toEqual([]);
    expect(findMatches([{ segments: [segs].flat() }], "会議", 2)).toHaveLength(2);
  });
  it("次・前は端で回り、無いときはキャレットの発話から数える", () => {
    const m = findMatches([{ segments: [segs].flat() }], "会議");
    expect(stepMatch(m, 2, 1)).toBe(0);
    expect(stepMatch(m, 0, -1)).toBe(2);
    expect(stepMatch(m, -1, 1, ["a", "b", "c"], "b")).toBe(1);
    expect(stepMatch(m, -1, -1, ["a", "b", "c"], "a")).toBe(0);
    expect(stepMatch(m, -1, 1, ["a", "b", "c"], "c")).toBe(0);
    expect(stepMatch([], 0, 1)).toBe(-1);
  });
});

describe("段落の中で発話をまたぐ一致", () => {
  const paragraphs = [
    { segments: [{ id: "a", text: "会議を始" }, { id: "b", text: "めます" }] },
    { segments: [{ id: "c", text: "めます" }] },
    { segments: [{ id: "d", text: "good" }, { id: "e", text: "morning" }] },
  ];
  it("画面で続いて見える文字を見つけ、段落はまたがない", () => {
    expect(findMatches(paragraphs, "始めます")).toEqual([
      { segmentId: "a", from: 3, to: 4, rest: [{ segmentId: "b", from: 0, to: 3 }] },
    ]);
    expect(findMatches(paragraphs, "すめ")).toEqual([]);
    expect(findMatches(paragraphs, "od mo")).toEqual([
      { segmentId: "d", from: 2, to: 4, rest: [{ segmentId: "e", from: 0, to: 2 }] },
    ]);
  });
  it("キャレットの位置から次・前を選ぶ", () => {
    const m = findMatches(paragraphs, "めます");
    const order = ["a", "b", "c", "d", "e"];
    expect(matchFrom(m, order, { segmentId: "b", codeUnit: 0 })).toBe(0);
    expect(matchFrom(m, order, { segmentId: "b", codeUnit: 1 })).toBe(1);
    expect(matchFrom(m, order, { segmentId: "d", codeUnit: 0 })).toBe(0);
    expect(matchFrom(m, order, { segmentId: "c", codeUnit: 0 }, -1)).toBe(0);
    expect(matchFrom(m, order, { segmentId: "a", codeUnit: 0 }, -1)).toBe(1);
  });
});

describe("発話の途中から始まる段落", () => {
  it("段落の境目はまたがず、位置は発話の中の位置で返す", () => {
    const paragraphs = [
      { segments: [{ id: "a", text: "👨‍👩‍👧会議会議", paragraphStarts: [3] }, { id: "b", text: "会" }] },
    ];
    const at = "👨‍👩‍👧".length;
    expect(findMatches(paragraphs, "会議")).toEqual([
      { segmentId: "a", from: at, to: at + 2 },
      { segmentId: "a", from: at + 2, to: at + 4 },
    ]);
    expect(findMatches(paragraphs, "議会")).toEqual([
      { segmentId: "a", from: at + 3, to: at + 4, rest: [{ segmentId: "b", from: 0, to: 1 }] },
    ]);
  });
});
