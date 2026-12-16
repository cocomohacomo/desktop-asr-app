import { describe, expect, it } from "vitest";
import { recognitionWindowPreview } from "./recognitionWindow.ts";

describe("再認識の前・指定・後", () => {
  it("pads the recognition window with null at the file edges", () => {
    const edges = [0, 30, 60];
    expect(recognitionWindowPreview(10, 20, 60, edges)).toEqual({
      before: { kind: "audio", start: 0, end: 10 },
      target: { start: 10, end: 20 },
      after: { kind: "audio", start: 20, end: 30 },
    });
    expect(recognitionWindowPreview(0, 12, 60, edges)).toEqual({
      before: { kind: "null" },
      target: { start: 0, end: 12 },
      after: { kind: "audio", start: 12, end: 30 },
    });
    expect(recognitionWindowPreview(40, 60, 60, edges)).toEqual({
      before: { kind: "audio", start: 30, end: 40 },
      target: { start: 40, end: 60 },
      after: { kind: "null" },
    });
    expect(recognitionWindowPreview(4, 4, 60, edges)).toBeNull();
  });
});
