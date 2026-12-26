import { describe, expect, it } from "vitest";
import { changedPoint } from "./changedPoint.ts";

const seg = (id: string, text: string) => ({ id, text });

describe("changedPoint（元に戻した後のキャレット）", () => {
  const a = seg("a", "本日の会議");
  const b = seg("b", "はじめます");

  it("変わった文字の終わりへ置く", () => {
    expect(changedPoint([a, b], [seg("a", "本日の長い会議"), b])).toEqual({
      segmentId: "a",
      codeUnit: 5,
      textChanged: true,
    });
    expect(changedPoint([a, b], [a, seg("b", "はじす")])).toEqual({
      segmentId: "b",
      codeUnit: 2,
      textChanged: true,
    });
  });
  it("分割・結合を戻したら、つなぎ目へ置く", () => {
    expect(changedPoint([seg("l", "本日の"), seg("r", "会議"), b], [a, b])).toEqual({
      segmentId: "a",
      codeUnit: 3,
      textChanged: true,
    });
    expect(changedPoint([a, b], [seg("l", "本日の"), seg("r", "会議"), b])).toEqual({
      segmentId: "r",
      codeUnit: 0,
      textChanged: true,
    });
  });
  it("話者や印だけの変更は本文の変更にしない。同じなら null", () => {
    expect(changedPoint([a, b], [a, { ...b, paragraph: true }])).toEqual({
      segmentId: "b",
      codeUnit: 0,
      textChanged: false,
    });
    expect(changedPoint([a, b], [a, b])).toBeNull();
  });
  it("同じチャンクの前の発話が差し替わっていても、つなぎ目へ置く", () => {
    const split = [a, seg("l", "はじ"), seg("r", "めます")];
    expect(changedPoint(split, [{ ...a }, b])).toEqual({
      segmentId: "b",
      codeUnit: 2,
      textChanged: true,
    });
    expect(changedPoint([a, b], [{ ...a }, b])).toBeNull();
  });
  it("再認識で前半の文字が変わった後でも、分けた所へ置く", () => {
    const splits = new Map([["b", 2]]);
    const split = [a, seg("l", "ハジ。"), seg("r", "メます")];
    expect(changedPoint(split, [a, b], splits)).toMatchObject({ segmentId: "b", codeUnit: 2 });
    expect(changedPoint([a, b], split, splits)).toMatchObject({ segmentId: "r", codeUnit: 0 });
  });
});
