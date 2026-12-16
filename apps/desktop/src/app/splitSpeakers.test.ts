import { describe, expect, it } from "vitest";
import {
  dominantSpeaker,
  otherSpeakerGuess,
  paragraphTail,
  planParagraphBreak,
  planSplitSpeakers,
} from "./splitSpeakers.ts";

const seg = (id: string, ...spans: [number, number, string | null][]) => ({
  id,
  speakerSpans: spans.map(([from, to, speakerId]) => ({ from, to, speakerId })),
});

describe("分割したときの話者", () => {
  it("区間で一番長く話している話者", () => {
    const spans = seg("x", [0, 4, "a"], [4, 10, "b"]).speakerSpans;
    expect(dominantSpeaker(spans, 0, 4)).toBe("a");
    expect(dominantSpeaker(spans, 3, 10)).toBe("b");
    expect(dominantSpeaker(spans, 2, 6)).toBe("a");
    expect(dominantSpeaker([], 0, 3)).toBeNull();
  });
  it("複数話者の発話は左右の話者に分ける", () => {
    const segs = [seg("1", [0, 4, "a"], [4, 10, "b"])];
    expect(planSplitSpeakers(segs, 0, 4, 10, ["a", "b"])).toEqual({
      left: "a",
      right: "b",
      guessed: false,
    });
  });
  it("同じ話者なら後ろ側を別の話者に（前の段落 → 次の段落 → 一覧）", () => {
    const segs = [
      seg("0", [0, 3, "b"]),
      seg("1", [0, 5, "a"]),
      seg("2", [0, 5, "a"]),
      seg("3", [0, 5, "c"]),
    ];
    expect(planSplitSpeakers(segs, 2, 2, 5, ["a", "b", "c"])).toEqual({
      left: "a",
      right: "b",
      guessed: true,
    });
    expect(otherSpeakerGuess(segs.slice(1), 0, "a", ["a", "b", "c"])).toBe("c");
    expect(otherSpeakerGuess([seg("1", [0, 5, "a"])], 0, "a", ["a", "d"])).toBe("d");
    expect(otherSpeakerGuess([seg("1", [0, 5, "a"])], 0, "a", ["a"])).toBeNull();
    expect(otherSpeakerGuess([seg("1", [0, 5, null])], 0, null, [])).toBeUndefined();
  });
});

describe("発話の先頭・末尾で段落を区切る", () => {
  const segs = [
    seg("0", [0, 3, "b"]),
    seg("1", [0, 5, "a"]),
    seg("2", [0, 5, "a"]),
    seg("3", [0, 5, "a"]),
    seg("4", [0, 5, "c"]),
  ];
  it("境目から段落の終わりまでを別の話者に", () => {
    expect(planParagraphBreak(segs, 2, ["a", "b", "c"])).toEqual({
      targets: ["2", "3"],
      speaker: "b",
    });
    expect(paragraphTail(segs, 1)).toEqual(["2", "3"]);
  });
  it("もう段落の境目なら何もしない", () => {
    expect(planParagraphBreak(segs, 1, ["a", "b", "c"])).toBeNull();
    expect(planParagraphBreak(segs, 0, ["a", "b", "c"])).toBeNull();
    expect(planParagraphBreak(segs, 5, ["a", "b", "c"])).toBeNull();
  });
});
