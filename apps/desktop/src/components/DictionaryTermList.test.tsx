// UX-12: 2 万語の辞書でも、描くのは見えている行だけ。
import type { DictionaryTerm } from "@desktop-asr/contract";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import { DictionaryTermList, VIRTUALIZE_OVER } from "./DictionaryTermList.tsx";

const terms = (n: number): DictionaryTerm[] =>
  Array.from({ length: n }, (_, i) => ({
    term: `用語${i}`,
    reading: null,
    aliases: [],
    boost: null,
    category: i % 2 ? "人名" : null,
  }));

const render = (list: DictionaryTerm[]) =>
  renderToStaticMarkup(
    <DictionaryTermList
      dictionaryId="dict-common"
      terms={list}
      onCommand={async () => ({ status: "accepted" })}
    />,
  );

describe("DictionaryTermList の仮想化", () => {
  it("2 万語でも描く行は一部だけで、件数は全体を示す", () => {
    const start = performance.now();
    const html = render(terms(20_000));
    const elapsed = performance.now() - start;
    const rows = html.match(/を選ぶ"/g) ?? [];
    expect(rows.length).toBeGreaterThan(0);
    expect(rows.length).toBeLessThan(60);
    expect(html).toContain("20000 語");
    expect(elapsed).toBeLessThan(2000);
  });

  it("少ない語はすべて描く", () => {
    const html = render(terms(VIRTUALIZE_OVER));
    expect(html.match(/を選ぶ"/g)?.length).toBe(VIRTUALIZE_OVER);
  });
});
