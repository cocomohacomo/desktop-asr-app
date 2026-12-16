import type { SegmentView } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import {
  nextInOrder,
  reviewQueues,
  segmentSpeakerIds,
  speakerGroups,
} from "./editAssist.ts";

const seg = (
  id: string,
  text: string,
  spans: [number, number, string | null][],
  extra: Partial<SegmentView> = {},
): SegmentView => ({
  id,
  text,
  start: 0,
  end: 1000,
  timePrecision: "exact" as SegmentView["timePrecision"],
  chunkIds: ["c1"],
  speakerSpans: spans.map(([from, to, speakerId]) => ({ from, to, speakerId })),
  language: null,
  editProtected: false,
  locked: false,
  suggestions: [],
  ...extra,
});

const speakers = [
  { id: "a", name: "話者A", role: null },
  { id: "b", name: "話者B", role: "司会" },
  { id: "c", name: "話者C", role: null },
];

describe("editAssist", () => {
  it("発話の話者（範囲が無ければ未割当）", () => {
    expect(segmentSpeakerIds(seg("s", "x", []))).toEqual([null]);
    expect(
      segmentSpeakerIds(seg("s", "abcd", [[0, 2, "a"], [2, 4, "b"], [4, 4, "a"]])),
    ).toEqual(["a", "b"]);
  });

  it("話者別に発話をまとめ、長さを文字数で按分する", () => {
    const groups = speakerGroups(
      [
        seg("s1", "abcd", [[0, 2, "a"], [2, 4, "b"]]),
        seg("s2", "xy", [[0, 2, "a"]]),
        seg("s3", "zz", []),
      ],
      speakers,
    );
    expect(groups.map((g) => [g.name, g.segmentIds, g.samples])).toEqual([
      ["話者A", ["s1", "s2"], 1500],
      ["話者B", ["s1"], 500],
      ["話者C", [], 0],
      ["未割当", ["s3"], 1000],
    ]);
    expect(groups[1]!.role).toBe("司会");
  });

  it("確認が要る発話を種類ごとに集める", () => {
    const q = reviewQueues([
      seg("s1", "a", [[0, 1, "a"]], {
        suggestions: [
          { id: "g", kind: "term" as never, from: 0, to: 1, replacement: "b" },
        ],
      }),
      seg("s2", "a", [], { locked: true }),
      seg("s3", "a", [[0, 1, "a"]], {
        autoReplaced: { kind: "hotword" } as never,
      }),
    ]);
    expect(q).toEqual({
      suggestion: ["s1"],
      autoReplaced: ["s3"],
      unassigned: ["s2"],
      locked: ["s2"],
    });
  });

  it("今の発話の次の対象へ（最後なら先頭へ）", () => {
    const order = ["s1", "s2", "s3", "s4"];
    expect(nextInOrder(order, ["s2", "s4"], null)).toBe("s2");
    expect(nextInOrder(order, ["s2", "s4"], "s2")).toBe("s4");
    expect(nextInOrder(order, ["s2", "s4"], "s3")).toBe("s4");
    expect(nextInOrder(order, ["s2", "s4"], "s4")).toBe("s2");
    expect(nextInOrder(order, [], "s1")).toBeNull();
  });
});
