import { describe, expect, it } from "vitest";
import { markedTextRuns } from "./suggestionMarks.ts";

describe("suggestion marks", () => {
  const names = new Map([
    ["speaker-a", "話者A"],
    ["speaker-b", "話者B"],
  ]);

  it("keeps the original text and groups candidates on the same range", () => {
    const text = "本日はですね、よろしくお願いします。";
    const normalized = {
      id: "sug-norm",
      kind: "normalized" as const,
      from: 4,
      to: 7,
      replacement: "です",
    };
    const homophone = {
      id: "sug-homo",
      kind: "homophone" as const,
      from: 4,
      to: 7,
      replacement: "でス",
    };
    const runs = markedTextRuns(
      {
        text,
        speakerSpans: [{ from: 0, to: 18, speakerId: "speaker-a" }],
      },
      names,
      [normalized, homophone],
    );
    expect(runs.map((run) => run.text).join("")).toBe(text);
    expect(runs.map((run) => run.text)).toEqual([
      "本日はで",
      "すね、",
      "よろしくお願いします。",
    ]);
    expect(runs[1]?.suggestions).toEqual([normalized, homophone]);
    expect(runs[0]?.suggestions).toEqual([]);
    expect(runs[1]?.speaker).toBe("話者A");
  });

  it("splits a speaker change inside a marked range", () => {
    const runs = markedTextRuns(
      {
        text: "abcd",
        speakerSpans: [
          { from: 0, to: 2, speakerId: "speaker-a" },
          { from: 2, to: 4, speakerId: "speaker-b" },
        ],
      },
      names,
      [
        {
          id: "sug-1",
          kind: "correction",
          from: 1,
          to: 3,
          replacement: "XY",
        },
      ],
    );
    expect(runs).toEqual([
      { text: "a", speaker: "話者A", suggestions: [] },
      {
        text: "b",
        speaker: "話者A",
        suggestions: [
          {
            id: "sug-1",
            kind: "correction",
            from: 1,
            to: 3,
            replacement: "XY",
          },
        ],
      },
      {
        text: "c",
        speaker: "話者B",
        suggestions: [
          {
            id: "sug-1",
            kind: "correction",
            from: 1,
            to: 3,
            replacement: "XY",
          },
        ],
      },
      { text: "d", speaker: "話者B", suggestions: [] },
    ]);
  });
});

describe("発話の途中から始まる段落", () => {
  it("段落の始まりで断片を分ける（先頭の印は無視する）", () => {
    const runs = markedTextRuns(
      { text: "abcd", speakerSpans: [], paragraphStarts: [2] },
      new Map(),
      [],
    );
    expect(runs).toEqual([
      { text: "ab", speaker: null, suggestions: [] },
      { text: "cd", speaker: null, suggestions: [], start: true },
    ]);
  });
});
