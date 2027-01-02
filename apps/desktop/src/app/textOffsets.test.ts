import { describe, expect, it } from "vitest";
import {
  graphemeCaretOffset,
  graphemeLength,
  graphemeOffsetFromCodeUnit,
  graphemeSlice,
  graphemes,
  nextBoundary,
  previousBoundary,
  textLines,
} from "./textOffsets.ts";
import { stepPoint } from "./useCrossSelection.ts";

describe("grapheme-safe text offsets", () => {
  it("keeps combining marks, emoji modifiers, and ZWJ sequences intact", () => {
    const text = "Aか\u3099👩‍💻🇯🇵B";
    expect(graphemes(text)).toEqual(["A", "か\u3099", "👩‍💻", "🇯🇵", "B"]);
    expect(graphemeLength(text)).toBe(5);
    expect(graphemeSlice(text, 1, 4)).toBe("か\u3099👩‍💻🇯🇵");
  });

  it("converts only exact UTF-16 grapheme boundaries", () => {
    const text = "Aか\u3099👩‍💻B";
    expect(graphemeOffsetFromCodeUnit(text, 0)).toBe(0);
    expect(graphemeOffsetFromCodeUnit(text, 1)).toBe(1);
    expect(graphemeOffsetFromCodeUnit(text, 3)).toBe(2);
    expect(graphemeOffsetFromCodeUnit(text, 8)).toBe(3);
    expect(graphemeOffsetFromCodeUnit(text, 9)).toBe(4);
    expect(graphemeOffsetFromCodeUnit(text, 2)).toBeNull();
    expect(graphemeOffsetFromCodeUnit(text, 4)).toBeNull();
    expect(graphemeOffsetFromCodeUnit(text, 99)).toBe(4);
  });

  it("accepts only a collapsed selection on an exact grapheme boundary", () => {
    const text = "Aか\u3099👩‍💻B";
    expect(graphemeCaretOffset(text, 3, 3)).toBe(2);
    expect(graphemeCaretOffset(text, 2, 2)).toBeNull();
    expect(graphemeCaretOffset(text, 3, 8)).toBeNull();
    expect(graphemeCaretOffset(text, 8, 8)).toBe(3);
  });

  it("clamps invalid negative offsets safely", () => {
    expect(graphemeOffsetFromCodeUnit("abc", -1)).toBe(0);
  });
});

describe("textLines（複数行の貼り付け）", () => {
  it("CRLF・空の行・空白だけの行を除いて行に分ける", () => {
    expect(textLines("一\r\n\r\n　\n二\n")).toEqual(["一", "二"]);
    expect(textLines(" ")).toEqual([" "]);
    expect(textLines("\r\n")).toEqual([]);
  });
});

describe("文字の境目", () => {
  const text = "か\u3099👨‍👩‍👧x"; // か＋濁点、家族の絵文字、x
  it("結合文字と絵文字の途中で止まらない", () => {
    const stops = [0];
    while (stops.at(-1)! < text.length) stops.push(nextBoundary(text, stops.at(-1)!));
    expect(stops).toEqual([0, 2, text.length - 1, text.length]);
    const back = [text.length];
    while (back.at(-1)! > 0) back.push(previousBoundary(text, back.at(-1)!));
    expect(back.reverse()).toEqual(stops);
    expect(nextBoundary(text, 1)).toBe(2);
    expect(previousBoundary(text, 1)).toBe(0);
  });
  it("発話の中と、隣の発話へ 1 文字ずつ動く", () => {
    const nodes = ["あか\u3099", "👨‍👩‍👧い"].map((data) => ({ data, length: data.length })) as unknown as Text[];
    const [a, b] = nodes as [Text, Text];
    expect(stepPoint(nodes, { node: a, offset: 1 }, 1)).toEqual({ node: a, offset: 3 });
    expect(stepPoint(nodes, { node: a, offset: 3 }, 1)).toEqual({ node: b, offset: b.length - 1 });
    expect(stepPoint(nodes, { node: b, offset: 0 }, -1)).toEqual({ node: a, offset: 1 });
    expect(stepPoint(nodes, { node: a, offset: 0 }, -1)).toBeNull();
  });
});
