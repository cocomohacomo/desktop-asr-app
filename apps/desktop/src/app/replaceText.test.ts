import { describe, expect, it } from "vitest";
import { findMatches } from "./findInText.ts";
import { emptiedSegments, replaceOps } from "./replaceText.ts";

const segments = [
  { id: "a", text: "えー議事録、えーと議事" },
  { id: "b", text: "👨‍👩‍👧議事録" },
];

describe("replaceOps", () => {
  it("発話の中では後ろから並べ、書記素の位置にする", () => {
    const matches = findMatches(segments, "議事");
    const ops = replaceOps(segments, matches, "会議");
    expect(ops).toEqual([
      { kind: "replace", range: { start: { segmentId: "a", offset: 9 }, end: { segmentId: "a", offset: 11 } }, text: "会議" },
      { kind: "replace", range: { start: { segmentId: "a", offset: 2 }, end: { segmentId: "a", offset: 4 } }, text: "会議" },
      // 絵文字の家族は 1 書記素（UTF-16 では 8 単位）。
      { kind: "replace", range: { start: { segmentId: "b", offset: 1 }, end: { segmentId: "b", offset: 3 } }, text: "会議" },
    ]);
  });

  it("空の置換は削除にする", () => {
    const ops = replaceOps(segments, findMatches(segments, "えー"), "");
    expect(ops.every((op) => op.kind === "delete")).toBe(true);
    expect(ops).toHaveLength(2);
  });

  it("本文が空になる発話を見つける", () => {
    const one = [{ id: "x", text: "はい" }, { id: "y", text: "はい、どうも" }];
    expect(emptiedSegments(one, findMatches(one, "はい"), "")).toEqual(["x"]);
    expect(emptiedSegments(one, findMatches(one, "はい"), "ええ")).toEqual([]);
  });
});
