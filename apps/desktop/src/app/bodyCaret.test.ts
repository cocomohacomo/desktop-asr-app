import { describe, expect, it } from "vitest";
import { wordBoundary } from "./bodyCaret.ts";

describe("wordBoundary（Ctrl+←→）", () => {
  it("語ごとに進み、空白を飛ばし、端では null", () => {
    const text = "hello  world";
    expect(wordBoundary(text, 0, 1)).toBe(7);
    expect(wordBoundary(text, 7, 1)).toBe(text.length);
    expect(wordBoundary(text, text.length, 1)).toBeNull();
    expect(wordBoundary(text, text.length, -1)).toBe(7);
    expect(wordBoundary(text, 7, -1)).toBe(0);
    expect(wordBoundary(text, 0, -1)).toBeNull();
  });
});
