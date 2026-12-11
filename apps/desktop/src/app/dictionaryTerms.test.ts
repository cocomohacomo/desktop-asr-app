import type { DictionaryTerm } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import {
  filterTerms,
  renameCategory,
  termCategories,
  termFromDraft,
  visibleRange,
  withCategory,
} from "./dictionaryTerms.ts";

const t = (
  term: string,
  category: string | null,
  extra: Partial<DictionaryTerm> = {},
) => ({
  term,
  reading: null,
  aliases: [],
  boost: null,
  category,
  ...extra,
});

describe("dictionaryTerms", () => {
  const terms = [
    t("株式会社", "組織", { reading: "かぶしきがいしゃ", aliases: ["(株)"] }),
    t("御中", "敬称"),
    t("見積書", null, { aliases: ["見積り書"] }),
  ];

  it("カテゴリを重複なしで並べる", () => {
    expect(termCategories(terms)).toEqual(
      ["敬称", "組織"].sort((a, b) => a.localeCompare(b, "ja")),
    );
  });

  it("用語・読み・別名で検索し、カテゴリで絞る", () => {
    expect(filterTerms(terms, "かぶ", "all").map((x) => x.term)).toEqual([
      "株式会社",
    ]);
    expect(filterTerms(terms, "見積り", "all").map((x) => x.term)).toEqual([
      "見積書",
    ]);
    expect(filterTerms(terms, "", "none").map((x) => x.term)).toEqual([
      "見積書",
    ]);
    expect(
      filterTerms(terms, "", { category: "敬称" }).map((x) => x.term),
    ).toEqual(["御中"]);
    expect(filterTerms(terms, "株", { category: "敬称" })).toEqual([]);
  });

  it("編集欄から用語を作る", () => {
    expect(
      termFromDraft({
        term: " 落石 ",
        reading: "",
        aliases: "らく石、 落ち石,",
        category: " ",
        boost: 2,
      }),
    ).toEqual({
      term: "落石",
      reading: null,
      aliases: ["らく石", "落ち石"],
      boost: 2,
      category: null,
    });
  });
});

describe("カテゴリの一括変更と一覧の仮想化", () => {
  const terms = [t("甲", "人名"), t("乙", "人名"), t("丙", null)];

  it("選んだ語だけカテゴリを変え、空欄は未分類にする", () => {
    expect(
      withCategory(terms, new Set(["甲", "丙"]), " 社名 ").map(
        (x) => x.category,
      ),
    ).toEqual(["社名", "人名", "社名"]);
    expect(withCategory(terms, new Set(["甲"]), "")[0]!.category).toBeNull();
  });

  it("カテゴリの改名は同じカテゴリの語すべてに効く", () => {
    expect(
      renameCategory(terms, "人名", "氏名").map((x) => x.category),
    ).toEqual(["氏名", "氏名", null]);
  });

  it("表示範囲はスクロール位置と前後の余白で決まる", () => {
    expect(visibleRange(0, 360, 36, 20000, 5)).toEqual({ start: 0, end: 15 });
    expect(visibleRange(36000, 360, 36, 20000, 5)).toEqual({
      start: 995,
      end: 1015,
    });
    expect(visibleRange(1e9, 360, 36, 3, 5)).toEqual({ start: 3, end: 3 });
  });
});
