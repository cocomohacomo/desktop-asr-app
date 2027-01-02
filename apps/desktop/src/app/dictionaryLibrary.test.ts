import { describe, expect, it } from "vitest";
import {
  dictionaryNameProblem,
  orderedSelection,
  sameSelection,
} from "./dictionaryLibrary.ts";
import { DICTIONARY_TEXT_MAX } from "./limits.ts";

describe("辞書ライブラリ", () => {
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
  it("絵文字の多い名前も、コアと同じ数え方で決める", () => {
    expect(dictionaryNameProblem("😀".repeat(DICTIONARY_TEXT_MAX), [])).toBeNull();
    expect(dictionaryNameProblem("😀".repeat(DICTIONARY_TEXT_MAX + 1), [])).not.toBeNull();
  });
});
