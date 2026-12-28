import { describe, expect, it } from "vitest";
import { findMatches } from "./findInText.ts";
import { emptiedSegments, replaceOps } from "./replaceText.ts";

const segments = [
  { id: "a", text: "えー議事録、えーと議事" },
  { id: "b", text: "👨‍👩‍👧議事録" },
];

describe("replaceOps", () => {
  it("発話の中では後ろから並べ、書記素の位置にする", () => {
    const matches = findMatches([{ segments: [segments].flat() }], "議事");
    const ops = replaceOps(segments, matches, "会議");
    expect(ops).toEqual([
      { kind: "replace", range: { start: { segmentId: "a", offset: 9 }, end: { segmentId: "a", offset: 11 } }, text: "会議" },
      { kind: "replace", range: { start: { segmentId: "a", offset: 2 }, end: { segmentId: "a", offset: 4 } }, text: "会議" },
      // 絵文字の家族は 1 書記素（UTF-16 では 8 単位）。
      { kind: "replace", range: { start: { segmentId: "b", offset: 1 }, end: { segmentId: "b", offset: 3 } }, text: "会議" },
    ]);
  });

  it("空の置換は削除にする", () => {
    const ops = replaceOps(segments, findMatches([{ segments: [segments].flat() }], "えー"), "");
    expect(ops.every((op) => op.kind === "delete")).toBe(true);
    expect(ops).toHaveLength(2);
  });

  it("本文が空になる発話を見つける", () => {
    const one = [{ id: "x", text: "はい" }, { id: "y", text: "はい、どうも" }];
    expect(emptiedSegments(one, findMatches([{ segments: [one].flat() }], "はい"), "")).toEqual(["x"]);
    expect(emptiedSegments(one, findMatches([{ segments: [one].flat() }], "はい"), "ええ")).toEqual([]);
  });
});

describe("発話をまたぐ一致の置換", () => {
  const segments = [{ id: "a", text: "会議を始" }, { id: "b", text: "めます。" }, { id: "c", text: "す" }];
  it("最初の部分を置き換え、続きを消す", () => {
    expect(replaceOps(segments, findMatches([{ segments }], "始めます"), "終わります")).toEqual([
      {
        kind: "replace",
        range: { start: { segmentId: "a", offset: 3 }, end: { segmentId: "a", offset: 4 } },
        text: "終わります",
      },
      {
        kind: "delete",
        range: { start: { segmentId: "b", offset: 0 }, end: { segmentId: "b", offset: 3 } },
      },
    ]);
  });
  it("続きの発話が空になるなら知らせる", () => {
    expect(emptiedSegments(segments, findMatches([{ segments }], "。す"), "！")).toEqual(["c"]);
  });
});
