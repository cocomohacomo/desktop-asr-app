import { describe, expect, it } from "vitest";
import { carriedPoint, carriedSegment, carriedSelection, rememberReplacement, type Replacement } from "./carriedCaret.ts";

const seg = (id: string, text: string, start = 0) => ({ id, text, start, end: start + 10 });
const at = (segmentId: string, codeUnit: number) => ({ segmentId, codeUnit });

describe("発話ごと差し替わった後のカーソル", () => {
  const change: Replacement = {
    before: [seg("a", "前の話", 0), seg("b", "今日は会議をします", 10), seg("c", "次の話", 20)],
    after: [seg("a", "前の話", 0), seg("n", "今日は、会議をします。", 10), seg("c", "次の話", 20)],
  };
  it("再認識で文字が少し変わっても、同じ文字の所に残る", () => {
    expect(carriedPoint(change, at("b", 0))).toEqual(at("n", 0));
    expect(carriedPoint(change, at("b", 5))).toEqual(at("n", 6));
    expect(carriedPoint(change, at("b", 9))).toEqual(at("n", 11));
    expect(carriedPoint(change, at("c", 2))).toEqual(at("c", 2));
  });
  it("2 つに分かれたら、その文字のある方へ", () => {
    const split = { before: change.before, after: [change.before[0]!, seg("x", "今日は", 10), seg("y", "会議をします", 13), change.before[2]!] };
    expect(carriedPoint(split, at("b", 2))).toEqual(at("x", 2));
    expect(carriedPoint(split, at("b", 5))).toEqual(at("y", 2));
  });
  it("つながったら、つながった中の同じ文字へ", () => {
    const join = { before: change.before, after: [change.before[0]!, seg("z", "今日は会議をします次の話", 10)] };
    expect(carriedPoint(join, at("c", 1))).toEqual(at("z", 10));
    expect(carriedPoint(join, at("c", 0))).toEqual(at("z", 9));
  });
  it("離れた発話が一緒に差し替わっても見つける", () => {
    const apart = {
      before: [seg("p", "はい", 0), seg("k", "うん", 5), seg("q", "そうです", 10)],
      after: [seg("n", "はいそうです", 0), seg("k", "うん", 5)],
    };
    expect(carriedPoint(apart, at("q", 2))).toEqual(at("n", 4));
  });
  it("消えただけなら、次の発話の先頭", () => {
    expect(carriedPoint({ before: change.before, after: [change.before[0]!, change.before[2]!] }, at("b", 4))).toEqual(at("c", 0));
  });
  it("続けて差し替わっても、順にたどる", () => {
    const list: Replacement[] = [];
    rememberReplacement(list, change.before, change.after);
    rememberReplacement(list, change.after, change.after);
    const last = [change.after[0]!, seg("m", "今日は、会議をしました。", 10), change.after[2]!];
    rememberReplacement(list, change.after, last);
    expect(list).toHaveLength(2);
    expect(carriedSelection(list, { anchor: at("b", 3), focus: at("b", 5) }, last)).toEqual({
      anchor: at("m", 3),
      focus: at("m", 6),
    });
    expect(carriedSegment(list, "b", last)).toBe("m");
    expect(carriedSegment(list, "zz", last)).toBeNull();
  });
});
