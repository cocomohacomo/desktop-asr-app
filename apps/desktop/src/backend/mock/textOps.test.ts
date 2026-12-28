import { describe, expect, it } from "vitest";
import { applyMarkedOps, applyTextOps, graphemes } from "./textOps.ts";

describe("textOps", () => {
  it("書記素オフセットで置換できる", () => {
    const text = "本日はですね";
    const next = applyTextOps(text, "s1", [
      {
        kind: "replace",
        range: {
          start: { segmentId: "s1", offset: 3 },
          end: { segmentId: "s1", offset: 6 },
        },
        text: "です",
      },
    ]);
    expect(next).toBe("本日はです");
    expect(graphemes(text)).toHaveLength(6);
  });
});

describe("発話の途中の段落の始まり（コアの text_edit と同じ規則）", () => {
  const at = (offset: number) => ({ segmentId: "s", offset });
  /** ab¶cd に操作した結果。 */
  const edit = (...ops: Parameters<typeof applyMarkedOps>[3]) => {
    const next = applyMarkedOps("abcd", [2], "s", ops)!;
    return [...next.text]
      .map((c, i) => (next.starts.includes(i) || (i === 0 && next.head) ? `¶${c}` : c))
      .join("");
  };
  const remove = (from: number, to: number) =>
    ({ kind: "delete", range: { start: at(from), end: at(to) } }) as const;
  const replace = (from: number, to: number, text: string) =>
    ({ kind: "replace", range: { start: at(from), end: at(to) }, text }) as const;

  it("挿入・削除・置換に付いて動く", () => {
    expect(edit({ kind: "insert", at: at(1), text: "X" })).toBe("aXb¶cd");
    expect(edit({ kind: "insert", at: at(2), text: "XY" })).toBe("ab¶XYcd");
    expect(edit({ kind: "insert", at: at(1), text: "X\r\n\r\nY\n" })).toBe("aX¶Yb¶cd");
    expect(edit(remove(0, 1))).toBe("b¶cd");
    expect(edit(remove(1, 2))).toBe("a¶cd");
    expect(edit(remove(2, 3))).toBe("ab¶d");
    expect(edit(remove(1, 3))).toBe("ad");
    expect(edit(replace(2, 3, "X"))).toBe("ab¶Xd");
    expect(edit(replace(1, 2, "X"))).toBe("aX¶cd");
    expect(edit(replace(0, 4, "X\nY"))).toBe("X¶Y");
  });

  it("段落の始まりだけを差し替えられる", () => {
    expect(edit({ kind: "paragraphs", segmentId: "s", starts: [] })).toBe("abcd");
    expect(edit({ kind: "insert", at: at(2), text: "X" }, { kind: "paragraphs", segmentId: "s", starts: [3] })).toBe(
      "abX¶cd",
    );
    expect(applyMarkedOps("ab", [], "s", [{ kind: "paragraphs", segmentId: "s", starts: [2] }])).toBeNull();
  });
});
