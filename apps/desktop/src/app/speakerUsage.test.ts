import { describe, expect, it } from "vitest";
import { speakerUsage } from "./speakerUsage.ts";

describe("speakerUsage", () => {
  it("発話単位で話者の参照を数え、未割当は空文字", () => {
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

describe("speakerTalkTime", () => {
  it("発話の長さを話者の文字数の割合で分け、未割当は空文字", async () => {
    const { speakerTalkTime, formatTalkTime } = await import("./speakerUsage.ts");
    const time = speakerTalkTime([
      { start: 0, end: 400, text: "abcd", speakerSpans: [{ from: 0, to: 1, speakerId: "a" }, { from: 1, to: 4, speakerId: "b" }] },
      { start: 400, end: 600, text: "xy", speakerSpans: [] },
    ]);
    expect(time.get("a")).toBe(100);
    expect(time.get("b")).toBe(300);
    expect(time.get("")).toBe(200);
    expect(formatTalkTime(16_000 * 192, 16_000)).toBe("3分12秒");
    expect(formatTalkTime(16_000 * 3720, 16_000)).toBe("1時間2分");
    expect(formatTalkTime(16_000 * 45, 16_000)).toBe("45秒");
  });
});
