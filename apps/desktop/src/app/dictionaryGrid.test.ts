// まとめて編集のグリッド（見出し付きの列、貼り付けの広げ方、行の問題）。
import type { DictionaryTerm } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import {
  gridDiff,
  pasteIntoGrid,
  rowProblems,
  rowsFromTerms,
  splitAliases,
  termsFromRows,
} from "./dictionaryGrid.ts";

const t = (term: string, extra: Partial<DictionaryTerm> = {}): DictionaryTerm => ({
  term,
  reading: null,
  aliases: [],
  boost: null,
  category: null,
  ...extra,
});

describe("まとめて編集のグリッド", () => {
  it("今の語を行にし、末尾に空の行を置く。戻すと重みを保つ", () => {
    const terms = [t("サーバー", { reading: "さーばー", aliases: ["サーバ", "鯖"], category: "IT", boost: 3 })];
    const rows = rowsFromTerms(terms);
    expect(rows).toHaveLength(2);
    expect(rows[0]).toMatchObject({ term: "サーバー", aliases: "サーバ、鯖", category: "IT" });
    expect(termsFromRows(rows, terms)).toEqual(terms);
  });

  it("複数行・複数列の貼り付けは右と下へ広げ、行を足す", () => {
    const rows = rowsFromTerms([t("A")]);
    const pasted = pasteIntoGrid(rows, 1, "term", "B\tびー\nC\tしー\tカテ\tゆ1、ゆ2\n")!;
    expect(pasted.map((r) => r.term)).toEqual(["A", "B", "C", ""]);
    expect(pasted[2]).toMatchObject({ reading: "しー", category: "カテ", aliases: "ゆ1、ゆ2" });
    expect(pasteIntoGrid(rows, 0, "term", "ひとつ")).toBeNull();
  });

  it("用語が空・重複・ゆらぎが用語と同じ行を知らせる", () => {
    const rows = rowsFromTerms([t("A"), t("B"), t("A")]);
    rows[1] = { ...rows[1]!, term: "", reading: "よみ" };
    const problems = rowProblems(rows);
    expect(problems.get(1)).toContain("空");
    expect(problems.get(2)).toContain("1 行目");
    expect(rowProblems([{ ...rows[0]!, aliases: "A、a" }]).get(0)).toContain("同じ");
  });

  it("読み・カテゴリのCore制約違反を保存前に知らせる", () => {
    const rows = rowsFromTerms([t("用語", { reading: "ABC" })]);
    expect(rowProblems(rows).get(0)).toContain("ひらがなかカタカナ");
    rows[0] = { ...rows[0]!, reading: "よみ", category: "あ".repeat(65) };
    expect(rowProblems(rows).get(0)).toContain("64");
  });

  it("表示ゆらぎは区切りで分けて、同じ表記は 1 つにする", () => {
    expect(splitAliases("サーバ、鯖, サーバ|server")).toEqual(["サーバ", "鯖", "server"]);
  });

  it("追加・削除・変更を数える", () => {
    const before = [t("A"), t("B")];
    const after = [t("A", { reading: "えー" }), t("C")];
    expect(gridDiff(before, after)).toEqual({ added: 1, removed: 1, changed: 1 });
  });
});
