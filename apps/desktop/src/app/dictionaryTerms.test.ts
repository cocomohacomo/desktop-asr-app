import type { DictionaryTerm } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import {
  filterTerms,
  termCategories,
  termFromDraft,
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
