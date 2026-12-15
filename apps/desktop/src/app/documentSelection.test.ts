import { describe, expect, it } from "vitest";
import {
  edgeCrossingStep,
  extendStep,
  segmentsInSpan,
  selectionSpan,
  spanEditOp,
  spanText,
  startsComposition,
  suppressesStructureEdit,
} from "./documentSelection.ts";

const segments = [
  { id: "a", text: "こんにちは" },
  { id: "b", text: "👨‍👩‍👧です" },
  { id: "c", text: "おわり" },
];

describe("selectionSpan", () => {
  it("発話をまたぐ選択を文書順の範囲にする", () => {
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

  it("空の選択・書記素の途中・不明な発話は null", () => {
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
  it("範囲内の発話を文書順に返す", () => {
    expect(segmentsInSpan(segments, range)).toEqual(["a", "b", "c"]);
  });
});

describe("spanText", () => {
  it("本文だけを発話ごとに改行でつなぐ", () => {
    expect(
      spanText(segments, {
        start: { segmentId: "a", offset: 3 },
        end: { segmentId: "c", offset: 1 },
      }),
    ).toBe("ちは\n👨‍👩‍👧です\nお");
  });
});

describe("端の左右と変換中", () => {
  it("折りたたまれたキャレットが端なら隣の発話へ動く", () => {
    expect(edgeCrossingStep("ArrowLeft", true, true, false)).toBe(-1);
    expect(edgeCrossingStep("ArrowRight", true, false, true)).toBe(1);
    expect(edgeCrossingStep("ArrowLeft", true, false, true)).toBeNull();
    expect(edgeCrossingStep("ArrowRight", false, false, true)).toBeNull();
    expect(edgeCrossingStep("ArrowUp", true, true, false)).toBeNull();
  });

  it("発話をまたぐ選択は範囲のまま", () => {
    const range = selectionSpan(
      segments,
      { segmentId: "a", codeUnit: 1 },
      { segmentId: "c", codeUnit: 1 },
    );
    expect(range).not.toBeNull();
    expect(segmentsInSpan(segments, range!)).toEqual(["a", "b", "c"]);
  });

  it("変換中は分割も結合もしない", () => {
    expect(
      suppressesStructureEdit({ composing: true, key: "Enter" }),
    ).toBe(true);
    expect(
      suppressesStructureEdit({ composing: false, key: "Process" }),
    ).toBe(true);
    expect(
      suppressesStructureEdit({ composing: false, key: "Enter", keyCode: 229 }),
    ).toBe(true);
    expect(
      suppressesStructureEdit({ composing: false, key: "Enter", keyCode: 13 }),
    ).toBe(false);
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
