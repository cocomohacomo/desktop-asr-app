import { describe, expect, it } from "vitest";
import {
  graphemeCaretOffset,
  graphemeLength,
  graphemeOffsetFromCodeUnit,
  graphemeSlice,
  graphemes,
  textLines,
} from "./textOffsets.ts";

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
