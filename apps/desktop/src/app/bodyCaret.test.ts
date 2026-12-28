import { describe, expect, it } from "vitest";
import { wordBoundary, wordStep } from "./bodyCaret.ts";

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

describe("wordStep（段落の境目のある Ctrl+←→）", () => {
  const step = (at: number, after: boolean, direction: -1 | 1) =>
    wordStep("one twothree", [7], { at, after }, direction);
  it("境目では、段落の終わりと次の段落の先頭で 1 度ずつ止まる", () => {
    expect(step(4, false, 1)).toEqual({ at: 7, after: false });
    expect(step(7, false, 1)).toEqual({ at: 7, after: true });
    expect(step(7, true, 1)).toEqual({ at: 12, after: false });
    expect(step(12, false, -1)).toEqual({ at: 7, after: true });
    expect(step(7, true, -1)).toEqual({ at: 7, after: false });
    expect(step(7, false, -1)).toEqual({ at: 4, after: false });
  });
});
