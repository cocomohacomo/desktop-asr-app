import type { DocumentView, SegmentView } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import {
  addedSegments,
  advance,
  alreadyShown,
  FADE_LENGTH,
  revealSpans,
  type RevealItem,
} from "./textReveal.ts";

const seg = (id: string, text = id) => ({ id, text }) as SegmentView;
const doc = (...segments: SegmentView[]) => ({ segments }) as DocumentView;

describe("addedSegments", () => {
  const [a, b] = [seg("a"), seg("b")];
  it("前の発話を残したまま増えた発話だけを返す（別のチャンネルの分は途中に入る）", () => {
    const [c, d] = [seg("c"), seg("d")];
    expect(addedSegments(doc(a, b), doc(a, c, b, d))).toEqual([c, d]);
    expect(addedSegments(doc(), doc(a))).toEqual([a]);
  });
  it("分割・本文の変更・減ったとき・別の文書・最初の文書では空", () => {
    expect(addedSegments(doc(a, b), doc(seg("a", "x"), seg("a2"), b))).toEqual([]);
    expect(addedSegments(doc(a, b), doc(a, seg("b", "直した")))).toEqual([]);
    expect(addedSegments(doc(a, b), doc(a))).toEqual([]);
    expect(addedSegments(doc(a), doc(seg("x"), seg("y")))).toEqual([]);
    expect(addedSegments(null, doc(a))).toEqual([]);
  });
});

describe("advance", () => {
  const item = (id: string, total: number, shown = 0): RevealItem => ({ id, total, shown });
  it("届いた順に出し、出し終えたものを除く", () => {
    const next = advance([item("a", 4, 4 + FADE_LENGTH - 1), item("b", 10)], 100, 20);
    expect(next).toEqual([item("b", 10, 1)]);
  });
  it("溜まっても、だいたい数秒で追いつく", () => {
    let items = [item("a", 500)];
    let ms = 0;
    while (items.length > 0 && ms < 60_000) {
      items = advance(items, 30, 20);
      ms += 30;
    }
    expect(ms).toBeLessThan(7000);
    expect(ms).toBeGreaterThan(1500);
  });
});

describe("revealSpans", () => {
  it("先端より後ろを隠し、直前を薄い順に分ける", () => {
    expect(revealSpans({ id: "a", total: 10, shown: 5.5 })).toEqual([
      { name: "reveal-hidden", from: 5, to: 10 },
      { name: "reveal-1", from: 3, to: 5 },
      { name: "reveal-2", from: 1, to: 3 },
      { name: "reveal-3", from: 0, to: 1 },
    ]);
  });
  it("終わりでは何も残さない", () => {
    expect(revealSpans({ id: "a", total: 10, shown: 10 + FADE_LENGTH })).toEqual([]);
  });
});

describe("alreadyShown", () => {
  it("途中の文字として出ていた長さは、もう一度流さない", () => {
    expect(alreadyShown("今日は晴れです。", ["今日は晴れ"])).toBe(5);
    expect(alreadyShown("はい。", ["今日は晴れ", "はい"])).toBe(2);
    expect(alreadyShown("はい。", ["はいそうですね"])).toBe(3);
    expect(alreadyShown("はい。", [])).toBe(0);
  });
});
