import { describe, expect, it } from "vitest";
import { nearestSuggestion } from "./segmentCommands.ts";

const suggestion = (id: string, from: number, to: number) => ({
  id,
  from,
  to,
  replacement: "",
  kind: "correction" as const,
});

describe("nearestSuggestion", () => {
  it("キャレットを含むか、いちばん近い提案を選ぶ", () => {
    const segment = {
      text: "👨‍👩‍👧と今日は会議です",
      suggestions: [suggestion("a", 0, 1), suggestion("b", 5, 7)],
    };
    // 絵文字は 1 文字として数える。
    expect(nearestSuggestion(segment, "👨‍👩‍👧と今日".length)?.id).toBe("b");
    expect(nearestSuggestion(segment, "👨‍👩‍👧と".length)?.id).toBe("a");
    expect(nearestSuggestion({ text: "あ", suggestions: [] }, 0)).toBeUndefined();
  });
});
