import { describe, expect, it } from "vitest";
import { planSpeakerRename, newSpeakerName, speakerCandidates } from "./speakerRename.ts";

const speakers = [
  { id: "a", name: "田中" },
  { id: "b", name: "佐藤" },
];
const seg = (id: string, speakerId: string | null) => ({
  id,
  speakerSpans: [{ from: 0, to: 1, speakerId }],
});
const segments = [seg("1", "a"), seg("2", "a"), seg("3", "b"), seg("4", "a"), seg("5", null)];
const plan = (paragraphIds: string[], original: string | null | "mixed", name: string) =>
  planSpeakerRename({ speakers, segments, paragraphIds, original, name });

describe("名前欄での話者変更", () => {
  it("ほかにも同じ話者の発話があれば確認する（既存なら結合、新しい名前なら改名）", () => {
    expect(plan(["1", "2"], "a", "佐藤")).toEqual({
      kind: "ask",
      from: "田中",
      to: "佐藤",
      others: 1,
      paragraph: { type: "assign", speakerId: "b" },
      all: { type: "merge", sourceId: "a", targetId: "b" },
    });
    expect(plan(["1", "2"], "a", " 鈴木 ")).toMatchObject({
      kind: "ask",
      paragraph: { type: "createAssign", name: "鈴木" },
      all: { type: "rename", speakerId: "a", name: "鈴木" },
    });
  });
  it("ほかに無ければ確認しない", () => {
    expect(plan(["3"], "b", "高橋")).toEqual({
      kind: "apply",
      change: { type: "rename", speakerId: "b", name: "高橋" },
    });
    expect(plan(["3"], "b", "田中")).toEqual({
      kind: "apply",
      change: { type: "assign", speakerId: "a" },
    });
  });
  it("空欄は未割当、元が未割当・複数は段落だけ、同じ名前は何もしない", () => {
    expect(plan(["1", "2"], "a", "")).toEqual({
      kind: "apply",
      change: { type: "assign", speakerId: null },
    });
    expect(plan(["5"], null, "鈴木")).toEqual({
      kind: "apply",
      change: { type: "createAssign", name: "鈴木" },
    });
    expect(plan(["5"], null, "")).toEqual({ kind: "none" });
    expect(plan(["1"], "mixed", "佐藤")).toEqual({
      kind: "apply",
      change: { type: "assign", speakerId: "b" },
    });
    expect(plan(["1", "2"], "a", "田中")).toEqual({ kind: "none" });
  });
  it("候補は前方一致が先", () => {
    const list = [
      { id: "1", name: "山田" },
      { id: "2", name: "田中" },
      { id: "3", name: "田村" },
    ];
    expect(speakerCandidates(list, "田").map((s) => s.name)).toEqual(["田中", "田村", "山田"]);
    expect(speakerCandidates(list, "").length).toBe(3);
  });
});

describe("newSpeakerName", () => {
  it("使っていない番号の名前を出す", () => {
    expect(newSpeakerName([])).toBe("話者 1");
    expect(newSpeakerName([{ name: "話者1" }, { name: "話者 2" }, { name: "佐藤" }])).toBe("話者 3");
  });
});
