import { describe, expect, it } from "vitest";
import { draftOps, minimalSegmentOps } from "./textDiff.ts";

const at = (offset: number) => ({ segmentId: "s", offset });

describe("minimalSegmentOps", () => {
  it("変化が無ければ操作しない", () => {
    expect(minimalSegmentOps("s", "あいう", "あいう")).toEqual([]);
  });

  it("途中への挿入は insert だけ", () => {
    expect(minimalSegmentOps("s", "あいう", "あXいう")).toEqual([
      { kind: "insert", at: at(1), text: "X" },
    ]);
  });

  it("削除は delete だけ", () => {
    expect(minimalSegmentOps("s", "あいうえ", "あえ")).toEqual([
      { kind: "delete", range: { start: at(1), end: at(3) } },
    ]);
  });

  it("中央の書き換えは replace で、前後の文字は残す", () => {
    expect(minimalSegmentOps("s", "会場は一階です", "会場は二階です")).toEqual([
      { kind: "replace", range: { start: at(3), end: at(4) }, text: "二" },
    ]);
  });

  it("同じ文字の繰り返しでも範囲が重ならない", () => {
    expect(minimalSegmentOps("s", "ああ", "あああ")).toEqual([
      { kind: "insert", at: at(2), text: "あ" },
    ]);
    expect(minimalSegmentOps("s", "あああ", "ああ")).toEqual([
      { kind: "delete", range: { start: at(2), end: at(3) } },
    ]);
  });

  it("結合文字・ZWJ 絵文字を書記素単位で数える", () => {
    const family = "👨‍👩‍👧";
    expect(minimalSegmentOps("s", `か${family}は`, `か${family}が`)).toEqual([
      { kind: "replace", range: { start: at(2), end: at(3) }, text: "が" },
    ]);
    // 「か」+結合濁点 → 「が」は 1 書記素の置換。
    expect(minimalSegmentOps("s", "がい", "がい")).toEqual([
      { kind: "replace", range: { start: at(0), end: at(1) }, text: "が" },
    ]);
  });

  it("改行は入れない", () => {
    expect(minimalSegmentOps("s", "あい", "あ\nい")).toEqual([]);
  });
});

describe("draftOps（発話の途中の段落の始まりを含む下書き）", () => {
  const segment = { id: "s", text: "abcd", paragraphStarts: [2] };
  const paragraphs = (...starts: number[]) => ({ kind: "paragraphs", segmentId: "s", starts });
  it("段落の終わりと次の段落の先頭に打った文字を区別する", () => {
    const insert = { kind: "insert", at: { segmentId: "s", offset: 2 }, text: "X" };
    expect(draftOps(segment, "abXcd", [3])).toEqual([insert, paragraphs(3)]);
    expect(draftOps(segment, "abXcd", [2])).toEqual([insert, paragraphs(2)]);
  });
  it("印だけの変更も送り、変わっていなければ送らない", () => {
    expect(draftOps(segment, "abcd", [])).toEqual([paragraphs()]);
    expect(draftOps(segment, "abcd", [2])).toEqual([]);
    expect(draftOps({ id: "s", text: "ab" }, "abc", [])).toHaveLength(1);
    expect(draftOps(segment, "", [])).toHaveLength(1);
  });
});
