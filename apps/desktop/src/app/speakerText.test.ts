import { describe, expect, it } from "vitest";
import { primarySpeakerLabel, speakerTextParts } from "./speakerText.ts";

describe("speaker span text projection", () => {
  const names = new Map([
    ["speaker-a", "話者A"],
    ["speaker-b", "話者B"],
  ]);

  it("renders every speaker span while preserving the original text", () => {
    const segment = {
      text: "こんにちは世界",
      speakerSpans: [
        { from: 0, to: 5, speakerId: "speaker-a" },
        { from: 5, to: 7, speakerId: "speaker-b" },
      ],
    };
    const parts = speakerTextParts(segment, names);
    expect(parts).toEqual([
      { text: "こんにちは", speaker: "話者A" },
      { text: "世界", speaker: "話者B" },
    ]);
    expect(parts.map((part) => part.text).join("")).toBe(segment.text);
    expect(primarySpeakerLabel(segment, names)).toBe("複数（2人）");
  });

  it("marks mixed assigned and unassigned spans as mixed", () => {
    const segment = {
      text: "abcd",
      speakerSpans: [
        { from: 0, to: 2, speakerId: "speaker-a" },
        { from: 2, to: 4, speakerId: null },
      ],
    };
    expect(primarySpeakerLabel(segment, names)).toBe(
      "複数（1人・未割当を含む）",
    );
    expect(speakerTextParts(segment, names)).toEqual([
      { text: "ab", speaker: "話者A" },
      { text: "cd", speaker: "未割当" },
    ]);
  });

  it("preserves unannotated gaps and safely clamps invalid span ranges", () => {
    const segment = {
      text: "abcdef",
      speakerSpans: [
        { from: 1, to: 3, speakerId: "speaker-a" },
        { from: 8, to: 10, speakerId: "speaker-b" },
      ],
    };
    expect(speakerTextParts(segment, names)).toEqual([
      { text: "a", speaker: null },
      { text: "bc", speaker: "話者A" },
      { text: "def", speaker: null },
    ]);
  });
});
