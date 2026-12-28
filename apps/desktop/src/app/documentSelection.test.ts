import { describe, expect, it } from "vitest";
import { applyMarkedOps } from "../backend/mock/textOps.ts";
import {
  edgeCrossingStep,
  extendStep,
  segmentsInSpan,
  selectionSpan,
  spanEditOp,
  spanEditOps,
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
      text: "X\nY",
    });
  });
  it("範囲内の発話を文書順に返す", () => {
    expect(segmentsInSpan(segments, range)).toEqual(["a", "b", "c"]);
  });
});

describe("spanEditOps（発話の途中の段落の境目を含む編集）", () => {
  // ab¶cd と ef¶gh。
  const marked = [
    { id: "s", text: "abcd", paragraphStarts: [2] },
    { id: "t", text: "efgh", paragraphStarts: [2] },
  ];
  type P = [segmentId: string, codeUnit: number, after?: boolean];
  const point = ([segmentId, codeUnit, after]: P) => ({ segmentId, codeUnit, after });
  /** 選択して text に替えた結果（段落の先頭は ¶、発話の境目は |）。 */
  const edit = (from: P, to: P, text: string) => {
    const range = selectionSpan(marked, point(from), point(to)) ?? {
      start: { segmentId: from[0], offset: from[1] },
      end: { segmentId: from[0], offset: from[1] },
      startAfter: from[2],
      endAfter: from[2],
    };
    const ops = spanEditOps(marked, range, text);
    expect(range.start.segmentId).toBe(range.end.segmentId);
    const next = applyMarkedOps("abcd", [2], "s", ops)!;
    return [...next.text].map((c, i) => (next.starts.includes(i) ? `¶${c}` : c)).join("");
  };

  it("前の段落の終わりから・後ろの段落の先頭まで選んだら、境目も消える", () => {
    expect(edit(["s", 2], ["s", 3], "")).toBe("abd");
    expect(edit(["s", 1], ["s", 2, true], "")).toBe("acd");
    expect(edit(["s", 2], ["s", 2, true], "")).toBe("abcd");
    expect(edit(["s", 2], ["s", 2, true], "X")).toBe("abXcd");
    expect(edit(["s", 3], ["s", 1], "X")).toBe("aXd");
  });

  it("段落の中だけを選んだら、境目は残る", () => {
    expect(edit(["s", 1], ["s", 2], "")).toBe("a¶cd");
    expect(edit(["s", 2, true], ["s", 3], "")).toBe("ab¶d");
    expect(edit(["s", 2, true], ["s", 3], "X")).toBe("ab¶Xd");
  });

  it("キャレットへの複数行は行ごとの段落になり、境目は元の側に残る", () => {
    expect(edit(["s", 1], ["s", 1], "X\r\n\r\nY\n")).toBe("aX¶Yb¶cd");
    expect(edit(["s", 2], ["s", 2], "X\nYZ")).toBe("abX¶YZ¶cd");
    expect(edit(["s", 2, true], ["s", 2, true], "X\nY")).toBe("ab¶X¶Ycd");
    expect(edit(["s", 2], ["s", 2], "\n")).toBe("ab¶cd");
  });

  it("発話をまたぐ範囲でも、印を先に外して 1 回で送る", () => {
    const range = selectionSpan(marked, point(["s", 2]), point(["t", 2, true]))!;
    expect(spanEditOps(marked, range, "")).toEqual([
      { kind: "paragraphs", segmentId: "s", starts: [] },
      { kind: "paragraphs", segmentId: "t", starts: [] },
      { kind: "delete", range: { start: range.start, end: range.end } },
    ]);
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
