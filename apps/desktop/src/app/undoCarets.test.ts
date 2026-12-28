import { describe, expect, it } from "vitest";
import { rememberCaret, takeCaret, type UndoCaret } from "./undoCarets.ts";

const seg = (id: string, text: string, start: number, end: number) => ({ id, text, start, end });
const at = (segmentId: string, codeUnit: number) => {
  const point = { segmentId, codeUnit };
  return { anchor: point, focus: point };
};

describe("元に戻した後の選択", () => {
  const before = [seg("a", "あいう", 0, 10), seg("b", "えお", 10, 20)];

  it("操作の前と同じ文書に戻ったときだけ、1 回だけ返す", () => {
    const carets: UndoCaret[] = [];
    rememberCaret(carets, { segments: before, selection: at("a", 2) });
    // 文字が同じでも、境界が違えばまだ戻っていない。
    expect(takeCaret(carets, [seg("a", "あいう", 0, 8), seg("b", "えお", 8, 20)])).toBeNull();
    expect(takeCaret(carets, before.map((s) => ({ ...s })))).toEqual(at("a", 2));
    expect(takeCaret(carets, before)).toBeNull();
  });

  it("続けて戻すと、それぞれの操作の前の選択を返す", () => {
    const moved = [seg("a", "あい", 0, 8), seg("b", "うえお", 8, 20)];
    const carets: UndoCaret[] = [];
    rememberCaret(carets, { segments: before, selection: at("a", 1) });
    rememberCaret(carets, { segments: moved, selection: at("b", 1) });
    expect(takeCaret(carets, moved)).toEqual(at("b", 1));
    expect(takeCaret(carets, before)).toEqual(at("a", 1));
  });
});
