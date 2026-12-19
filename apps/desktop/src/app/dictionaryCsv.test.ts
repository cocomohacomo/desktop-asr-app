// 辞書の CSV・まとめて編集の行（UX-12 の拡張）。
import type { DictionaryTerm } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import {
  allCategories,
  csvBytes,
  csvFileName,
  decodeCsvBytes,
  linesToTerms,
  mergeTerms,
  parseCsvTerms,
  termsToCsv,
  termsToLines,
} from "./dictionaryCsv.ts";

const t = (term: string, extra: Partial<DictionaryTerm> = {}): DictionaryTerm => ({
  term,
  reading: null,
  aliases: [],
  boost: null,
  category: null,
  ...extra,
});

describe("辞書の CSV", () => {
  it("書き出した CSV を読み戻すと同じ語になる（引用符・カンマ・別名・重み）", () => {
    const terms = [
      t("山田, 太郎", { reading: "やまだたろう", aliases: ["山田太朗", "山田太良"], category: "人名", boost: 2.5 }),
      t("議事録"),
      t('引用"符'),
    ];
    const csv = termsToCsv(terms);
    expect(csv.split("\r\n")[0]).toBe("用語,読み,別名,カテゴリ,重み");
    expect(parseCsvTerms(csv)).toEqual(terms);
  });

  it("ファイルは UTF-8 BOM 付きで、Excel で開ける", () => {
    const bytes = csvBytes([t("議事録")]);
    expect([...bytes.slice(0, 3)]).toEqual([0xef, 0xbb, 0xbf]);
    expect(decodeCsvBytes(bytes)).toBe(termsToCsv([t("議事録")]));
  });

  it("見出しが無ければ列の順で読み、タブ区切りも読む", () => {
    expect(parseCsvTerms("音声認識\tおんせいにんしき\n議事録\n")).toEqual([
      t("音声認識", { reading: "おんせいにんしき" }),
      t("議事録"),
    ]);
  });

  it("UTF-8 でなければ理由を出す", () => {
    expect(() => decodeCsvBytes(new Uint8Array([0x8b, 0x63]))).toThrow(/UTF-8/);
  });

  it("ファイル名に使えない文字を除く", () => {
    expect(csvFileName("医療/用語:2026")).toBe("医療_用語_2026.csv");
  });

  it("同じ用語は置き換え、無ければ足す", () => {
    const merged = mergeTerms([t("A"), t("B")], [t("B", { reading: "びー" }), t("C")]);
    expect(merged.terms.map((x) => x.term)).toEqual(["A", "B", "C"]);
    expect(merged.terms[1]!.reading).toBe("びー");
    expect([merged.added, merged.replaced]).toEqual([1, 1]);
  });
});

describe("まとめて編集の行", () => {
  it("今の語を行にし、読み戻すと重みを保つ", () => {
    const terms = [t("山田太郎", { reading: "やまだたろう", category: "人名", aliases: ["山田太朗"], boost: 3 }), t("議事録")];
    const lines = termsToLines(terms);
    expect(lines).toBe("山田太郎\tやまだたろう\t人名\t山田太朗\n議事録");
    expect(linesToTerms(lines, terms)).toEqual({ terms, duplicate: null });
  });

  it("同じ用語が 2 回あれば知らせる", () => {
    expect(linesToTerms("A\nB\nA\n", []).duplicate).toBe("A");
  });
});

it("カテゴリは登録順のあと、語にだけあるものを五十音順で並べる", () => {
  expect(allCategories(["製品", "人名"], [t("x", { category: "あ行" }), t("y", { category: "人名" })])).toEqual([
    "製品",
    "人名",
    "あ行",
  ]);
});
