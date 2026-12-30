import { t } from "../locales/index.ts";
import { LIST_SEPARATOR } from "./dictionaryTerms.ts";
import type { DictionaryTerm } from "@desktop-asr/contract";
import { dictionaryTermProblem } from "./dictionaryCsv.ts";

/**
 * まとめて編集のグリッド（1 行 1 語。列は用語・読み・カテゴリ・表示ゆらぎ）。
 * 表示ゆらぎ（別名）は 1 つのセルに「、」区切りで複数書く。重みはグリッドに出さず、同じ用語の今の値を保つ。
 */

export const GRID_COLUMNS = ["term", "reading", "category", "aliases"] as const;
export type GridColumn = (typeof GRID_COLUMNS)[number];

export interface GridRow {
  /** React の key（行を足し消ししても入力欄が入れ替わらないように）。 */
  key: number;
  term: string;
  reading: string;
  category: string;
  aliases: string;
}

let serial = 0;
export function blankRow(): GridRow {
  serial += 1;
  return { key: serial, term: "", reading: "", category: "", aliases: "" };
}

export function rowsFromTerms(terms: readonly DictionaryTerm[]): GridRow[] {
  return [
    ...terms.map((term) => {
      serial += 1;
      return {
        key: serial,
        term: term.term,
        reading: term.reading ?? "",
        category: term.category ?? "",
        aliases: term.aliases.join(LIST_SEPARATOR),
      };
    }),
    blankRow(),
  ];
}

export function isBlank(row: GridRow): boolean {
  return GRID_COLUMNS.every((c) => !row[c].trim());
}

/** 表示ゆらぎのセルを分ける（「、」「,」「|」区切り。同じ表記は 1 つ）。 */
export function splitAliases(text: string): string[] {
  const out: string[] = [];
  for (const a of text.split(/[、,|]/).map((x) => x.trim())) {
    if (a && !out.includes(a)) out.push(a);
  }
  return out;
}

/** 末尾にいつも空の行を 1 つ置く（そこへ打てば語が増える）。 */
export function withTrailingBlank(rows: GridRow[]): GridRow[] {
  const last = rows.at(-1);
  return last && isBlank(last) ? rows : [...rows, blankRow()];
}

/**
 * セル `(row, column)` に貼った文字を広げる。タブで右の列へ、改行で下の行へ。足りない行は足す。
 * 1 つのセルに収まる文字（タブも改行も無い）なら `null`（普通の貼り付けに任せる）。
 */
export function pasteIntoGrid(
  rows: readonly GridRow[],
  row: number,
  column: GridColumn,
  text: string,
): GridRow[] | null {
  if (!/[\t\n]/.test(text)) return null;
  const lines = text.replace(/\r/g, "").replace(/\n$/, "").split("\n");
  const start = GRID_COLUMNS.indexOf(column);
  const next = [...rows];
  lines.forEach((line, i) => {
    const at = row + i;
    while (next.length <= at) next.push(blankRow());
    const cells = line.split("\t");
    const updated = { ...next[at]! };
    cells.forEach((cell, j) => {
      const col = GRID_COLUMNS[start + j];
      if (col) updated[col] = cell.trim();
    });
    next[at] = updated;
  });
  return withTrailingBlank(next);
}

/** 行の問題（保存できない理由）。無ければ空。行番号は 0 始まり。 */
export function rowProblems(rows: readonly GridRow[]): Map<number, string> {
  const problems = new Map<number, string>();
  const first = new Map<string, number>();
  rows.forEach((row, i) => {
    if (isBlank(row)) return;
    const term = row.term.trim();
    if (!term) {
      problems.set(i, t("dictionaryGrid.termEmpty"));
      return;
    }
    const validationProblem = dictionaryTermProblem({
      term,
      reading: row.reading.trim() || null,
      aliases: splitAliases(row.aliases),
      category: row.category.trim() || null,
      boost: null,
    });
    if (validationProblem) {
      problems.set(i, validationProblem);
      return;
    }
    const seen = first.get(term);
    if (seen !== undefined) problems.set(i, t("dictionaryGrid.sameTermAsRow", { row: seen + 1 }));
    else first.set(term, i);
    if (splitAliases(row.aliases).includes(term)) problems.set(i, t("dictionaryGrid.aliasSameAsTerm"));
  });
  return problems;
}

/** 行を語にする（空の行は飛ばす）。重みは同じ用語の今の値を保つ。 */
export function termsFromRows(
  rows: readonly GridRow[],
  current: readonly DictionaryTerm[],
): DictionaryTerm[] {
  const boosts = new Map(current.map((t) => [t.term, t.boost]));
  return rows
    .filter((r) => !isBlank(r))
    .map((r) => {
      const term = r.term.trim();
      return {
        term,
        reading: r.reading.trim() || null,
        category: r.category.trim() || null,
        aliases: splitAliases(r.aliases),
        boost: boosts.get(term) ?? null,
      };
    });
}

/** 今の語との違い（追加・削除・変更の数）。 */
export function gridDiff(
  current: readonly DictionaryTerm[],
  next: readonly DictionaryTerm[],
): { added: number; removed: number; changed: number } {
  const before = new Map(current.map((t) => [t.term, t]));
  const after = new Set(next.map((t) => t.term));
  let added = 0;
  let changed = 0;
  for (const t of next) {
    const old = before.get(t.term);
    if (!old) added += 1;
    else if (
      (old.reading ?? null) !== t.reading ||
      (old.category ?? null) !== t.category ||
      old.aliases.join("\u0000") !== t.aliases.join("\u0000")
    )
      changed += 1;
  }
  const removed = current.filter((t) => !after.has(t.term)).length;
  return { added, removed, changed };
}
