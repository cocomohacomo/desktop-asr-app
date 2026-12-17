import { describe, expect, it } from "vitest";
import {
  dictionaryNameProblem,
  orderedSelection,
  parseTermLines,
  sameSelection,
} from "./dictionaryLibrary.ts";

describe("辞書ライブラリ", () => {
  it("まとめ入力を用語にする（タブで読み、空行は飛ばす）", () => {
    expect(parseTermLines("音声認識\tおんせいにんしき\n\n  話者分離 ")).toEqual([
      { term: "音声認識", reading: "おんせいにんしき", aliases: [], boost: null, category: null },
      { term: "話者分離", reading: null, aliases: [], boost: null, category: null },
    ]);
  });
  it("辞書名は空・重複・長すぎを断る（自分の名前は除く）", () => {
    const dicts = [{ id: "a", name: "医療" }];
    expect(dictionaryNameProblem(" ", dicts)).toBe("辞書名を入れてください");
    expect(dictionaryNameProblem("医療", dicts)).toBe("同じ名前の辞書があります");
    expect(dictionaryNameProblem("医療", dicts, "a")).toBeNull();
    expect(dictionaryNameProblem("x".repeat(65), dicts)).toBe("辞書名は 64 文字までです");
  });
  it("有効にする追加辞書は一覧の順で、共通辞書は含めない", () => {
    const dicts = [
      { id: "c", common: true },
      { id: "b", common: false },
      { id: "a", common: false },
    ];
    expect(orderedSelection(dicts, new Set(["a", "c", "b"]))).toEqual(["b", "a"]);
    expect(sameSelection(["a", "b"], ["b", "a"])).toBe(true);
    expect(sameSelection(["a"], ["a", "b"])).toBe(false);
  });
});
