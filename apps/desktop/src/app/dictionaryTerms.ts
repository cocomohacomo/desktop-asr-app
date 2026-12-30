import type { DictionaryTerm } from "@desktop-asr/contract";

/** 1 つの欄に並べた値の区切り。読み直すときの区切りでもあるので、言語ファイルに置かない。 */
export const LIST_SEPARATOR = "、";

/** カテゴリの絞り込み（`all` はすべて、`none` は未分類）。 */
export type TermCategoryFilter = "all" | "none" | { category: string };

/** 用語に付いたカテゴリ（重複なし・五十音順）。 */
export function termCategories(terms: readonly DictionaryTerm[]): string[] {
  return [
    ...new Set(
      terms.map((t) => t.category).filter((c): c is string => Boolean(c)),
    ),
  ].sort((a, b) => a.localeCompare(b, "ja"));
}

/** 検索（用語・読み・別名・カテゴリの部分一致、大文字小文字を区別しない）とカテゴリで絞る。 */
export function filterTerms(
  terms: readonly DictionaryTerm[],
  query: string,
  filter: TermCategoryFilter,
): DictionaryTerm[] {
  const q = query.trim().toLowerCase();
  return terms.filter((t) => {
    if (filter === "none" && t.category) return false;
    if (typeof filter === "object" && t.category !== filter.category)
      return false;
    if (!q) return true;
    return [t.term, t.reading ?? "", t.category ?? "", ...t.aliases].some((v) =>
      v.toLowerCase().includes(q),
    );
  });
}

/** 編集欄の値から用語を作る（別名は「、」「,」区切り。空欄は無し）。 */
export function termFromDraft(draft: {
  term: string;
  reading: string;
  aliases: string;
  category: string;
  boost: number | null;
}): DictionaryTerm {
  return {
    term: draft.term.trim(),
    reading: draft.reading.trim() || null,
    aliases: draft.aliases
      .split(/[,、]/)
      .map((a) => a.trim())
      .filter(Boolean),
    boost: draft.boost,
    category: draft.category.trim() || null,
  };
}

/** 選んだ用語のカテゴリをまとめて変える（`null` で未分類に戻す）。 */
export function withCategory(
  terms: readonly DictionaryTerm[],
  names: ReadonlySet<string>,
  category: string | null,
): DictionaryTerm[] {
  const next = category?.trim() || null;
  return terms.map((t) => (names.has(t.term) ? { ...t, category: next } : t));
}

/** カテゴリの名前を変える（同じ名前のカテゴリがあればまとまる。空欄は未分類）。 */
export function renameCategory(
  terms: readonly DictionaryTerm[],
  from: string,
  to: string,
): DictionaryTerm[] {
  const next = to.trim() || null;
  return terms.map((t) => (t.category === from ? { ...t, category: next } : t));
}

/** 一覧の表示範囲（行の高さが一定の仮想化）。前後に `overscan` 行ずつ余分に描く。 */
export function visibleRange(
  scrollTop: number,
  viewport: number,
  rowHeight: number,
  count: number,
  overscan = 10,
): { start: number; end: number } {
  const first = Math.floor(Math.max(0, scrollTop) / rowHeight);
  const start = Math.min(count, Math.max(0, first - overscan));
  const end = Math.min(
    count,
    first + Math.ceil(viewport / rowHeight) + overscan,
  );
  return { start, end: Math.max(start, end) };
}
