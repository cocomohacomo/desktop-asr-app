import { describe, expect, it } from "vitest";
import { survivingSelection } from "./useCaretKeeper.ts";

const at = (segmentId: string, codeUnit = 3) => ({ segmentId, codeUnit });
const segments = [
  { id: "a", start: 0, end: 10 },
  { id: "b", start: 10, end: 20 },
];

describe("消えた発話のキャレット", () => {
  it("残っていればそのまま、起点だけ消えたら動く端へ", () => {
    const both = { anchor: at("a"), focus: at("b") };
    expect(survivingSelection(both, 10, segments)).toBe(both);
    expect(survivingSelection({ anchor: at("x"), focus: at("b") }, 10, segments)?.anchor).toEqual(at("b"));
  });

  it("消えていれば同じ時刻の発話へ", () => {
    const gone = { anchor: at("x"), focus: at("x") };
    expect(survivingSelection(gone, 12, segments)?.focus).toEqual(at("b", 0));
    expect(survivingSelection(gone, 99, segments)?.focus).toEqual(at("b", 0));
    expect(survivingSelection(gone, 0, [])).toBeNull();
  });
});
