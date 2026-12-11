import { describe, expect, it } from "vitest";
import {
  extendStep,
  segmentsInSpan,
  selectionSpan,
  spanEditOp,
  spanText,
  startsComposition,
} from "./documentSelection.ts";

const segments = [
  { id: "a", text: "こんにちは" },
  { id: "b", text: "👨‍👩‍👧です" },
  { id: "c", text: "おわり" },
];

describe("selectionSpan", () => {
  it("Segment をまたぐ選択を文書順の範囲にする", () => {
    expect(
      selectionSpan(
        segments,
        { segmentId: "c", codeUnit: 1 },
        { segmentId: "a", codeUnit: 3 },
      ),
    ).toEqual({
      start: { segmentId: "a", offset: 3 },
      end: { segmentId: "c", offset: 1 },
    });
  });

  it("UTF-16 位置を書記素オフセットに変える", () => {
    expect(
      selectionSpan(
        segments,
        { segmentId: "b", codeUnit: "👨‍👩‍👧".length },
        { segmentId: "b", codeUnit: "👨‍👩‍👧で".length },
      ),
    ).toEqual({
      start: { segmentId: "b", offset: 1 },
      end: { segmentId: "b", offset: 2 },
    });
  });

  it("空の選択・書記素の途中・不明な Segment は null", () => {
    const p = { segmentId: "a", codeUnit: 2 };
    expect(selectionSpan(segments, p, p)).toBeNull();
    expect(
      selectionSpan(segments, { segmentId: "b", codeUnit: 2 }, p),
    ).toBeNull();
    expect(
      selectionSpan(segments, { segmentId: "x", codeUnit: 0 }, p),
    ).toBeNull();
  });
});

describe("spanEditOp / segmentsInSpan", () => {
  const range = {
    start: { segmentId: "a", offset: 3 },
    end: { segmentId: "c", offset: 1 },
  };
  it("空文字は delete、文字は replace の 1 操作", () => {
    expect(spanEditOp(range, "")).toEqual({ kind: "delete", range });
    expect(spanEditOp(range, "X\nY")).toEqual({
      kind: "replace",
      range,
      text: "XY",
    });
  });
  it("範囲内の Segment を文書順に返す", () => {
    expect(segmentsInSpan(segments, range)).toEqual(["a", "b", "c"]);
  });
});

describe("spanText", () => {
  it("本文だけを Segment ごとに改行でつなぐ", () => {
    expect(
      spanText(segments, {
        start: { segmentId: "a", offset: 3 },
        end: { segmentId: "c", offset: 1 },
      }),
    ).toBe("ちは\n👨‍👩‍👧です\nお");
  });
});

describe("Shift+矢印と IME の判定", () => {
  it("矢印を選択の伸ばし方に変える", () => {
    expect(extendStep("ArrowLeft")).toEqual({
      direction: "backward",
      granularity: "character",
    });
    expect(extendStep("ArrowDown")).toEqual({
      direction: "forward",
      granularity: "line",
    });
    expect(extendStep("a")).toBeNull();
  });

  it("変換の始まりを見分ける", () => {
    expect(startsComposition({ key: "Process" })).toBe(true);
    expect(startsComposition({ key: "a", keyCode: 229 })).toBe(true);
    expect(startsComposition({ key: "a", keyCode: 65 })).toBe(false);
  });
});
