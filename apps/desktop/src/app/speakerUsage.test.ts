import { describe, expect, it } from "vitest";
import { speakerUsage } from "./speakerUsage.ts";

describe("speakerUsage", () => {
  it("Segment 単位で話者の参照を数え、未割当は空文字", () => {
    const usage = speakerUsage([
      {
        speakerSpans: [
          { from: 0, to: 2, speakerId: "a" },
          { from: 2, to: 4, speakerId: "b" },
          { from: 4, to: 5, speakerId: "a" },
        ],
      },
      { speakerSpans: [{ from: 0, to: 3, speakerId: null }] },
      { speakerSpans: [{ from: 0, to: 3, speakerId: "a" }] },
    ]);
    expect(usage.get("a")).toBe(2);
    expect(usage.get("b")).toBe(1);
    expect(usage.get("")).toBe(1);
  });
});
