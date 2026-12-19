import type { DictionaryTerm } from "@desktop-asr/contract";

/**
 * 辞書の語の CSV とまとめて編集の行（UX-12 の拡張）。
 * - 書き出し: 見出し「用語,読み,別名,カテゴリ,重み」、別名は「、」区切り、UTF-8 BOM 付き（Excel で開ける）。
 * - 取り込みはコア（`ImportDictionaryCsv`）が読む。ここの `parseCsvTerms` は Mock 用の同じ規則の写し。
 * - まとめて編集: 1 行に 1 語「用語⇥読み⇥カテゴリ⇥別名（、区切り）」。重みは同じ用語の今の値を保つ。
 */

export const CSV_HEADER = ["用語", "読み", "別名", "カテゴリ", "重み"] as const;

function csvCell(value: string): string {
  return /[",\r\n]/.test(value) ? `"${value.replace(/"/g, '""')}"` : value;
}

/** 語を CSV の本文にする（BOM は付けない。書くときに付ける）。 */
export function termsToCsv(terms: readonly DictionaryTerm[]): string {
  const rows = terms.map((t) =>
    [t.term, t.reading ?? "", t.aliases.join("、"), t.category ?? "", t.boost == null ? "" : String(t.boost)]
      .map(csvCell)
      .join(","),
  );
  return `${[CSV_HEADER.join(","), ...rows].join("\r\n")}\r\n`;
}

/** CSV のファイルの中身（UTF-8 BOM 付き）。 */
export function csvBytes(terms: readonly DictionaryTerm[]): Uint8Array {
  return new TextEncoder().encode(`\ufeff${termsToCsv(terms)}`);
}

/** 書き出すファイル名（辞書名から、ファイル名に使えない文字を除く）。 */
export function csvFileName(dictionaryName: string): string {
  const safe = dictionaryName.replace(/[\\/:*?"<>|]/g, "_").trim() || "辞書";
  return `${safe}.csv`;
}

function csvRecords(text: string, delimiter: string): string[][] {
  const rows: string[][] = [];
  let row: string[] = [];
  let cell = "";
  let quoted = false;
  for (let i = 0; i < text.length; i += 1) {
    const c = text[i]!;
    if (quoted) {
      if (c === '"' && text[i + 1] === '"') {
        cell += '"';
        i += 1;
      } else if (c === '"') quoted = false;
      else cell += c;
      continue;
    }
    if (c === '"' && cell === "") quoted = true;
    else if (c === delimiter) {
      row.push(cell);
      cell = "";
    } else if (c === "\n") {
      row.push(cell);
      rows.push(row);
      row = [];
      cell = "";
    } else if (c !== "\r") cell += c;
  }
  if (quoted) throw new Error("引用符（\"）が閉じていません。");
  if (cell || row.length > 0) {
    row.push(cell);
    rows.push(row);
  }
  return rows;
}

type Column = "term" | "reading" | "aliases" | "category" | "boost";
const ORDER: Column[] = ["term", "reading", "aliases", "category", "boost"];
const HEADERS: Record<string, Column> = {
  用語: "term", 表記: "term", term: "term", word: "term",
  読み: "reading", よみ: "reading", reading: "reading", yomi: "reading",
  別名: "aliases", 誤記: "aliases", aliases: "aliases", alias: "aliases",
  カテゴリ: "category", カテゴリー: "category", 分類: "category", category: "category",
  重み: "boost", boost: "boost", weight: "boost",
};

/** CSV の本文を語にする（コアと同じ規則。Mock・試験用）。規則に合わなければ例外。 */
export function parseCsvTerms(text: string): DictionaryTerm[] {
  const body = text.replace(/^\ufeff/, "");
  const first = body.split("\n")[0] ?? "";
  const delimiter = !first.includes(",") && first.includes("\t") ? "\t" : ",";
  const rows = csvRecords(body, delimiter).filter((r) => r.some((c) => c.trim()));
  let columns: (Column | undefined)[] = ORDER;
  const head = rows[0]?.map((c) => HEADERS[c.trim().toLowerCase()] ?? HEADERS[c.trim()]);
  if (head?.includes("term")) {
    columns = head;
    rows.shift();
  }
  const terms: DictionaryTerm[] = [];
  rows.forEach((cells, index) => {
    const term: DictionaryTerm = { term: "", reading: null, aliases: [], boost: null, category: null };
    cells.forEach((raw, i) => {
      const value = raw.trim();
      const column = columns[i];
      if (!value || !column) return;
      if (column === "term") term.term = value;
      else if (column === "reading") term.reading = value;
      else if (column === "category") term.category = value;
      else if (column === "aliases")
        term.aliases = value.split(/[、|]/).map((a) => a.trim()).filter(Boolean);
      else {
        const boost = Number(value);
        if (!Number.isFinite(boost)) throw new Error(`${index + 1} 件目: 重み「${value}」が数ではありません。`);
        term.boost = boost;
      }
    });
    if (!term.term) throw new Error(`${index + 1} 件目: 用語が空です。`);
    if (terms.some((t) => t.term === term.term))
      throw new Error(`${index + 1} 件目: 用語「${term.term}」が重なっています。`);
    terms.push(term);
  });
  if (terms.length === 0) throw new Error("CSV に取り込める語がありません。");
  return terms;
}

/** 同じ用語は置き換え（位置はそのまま）、無ければ後ろへ足す（コアの `merge_terms` と同じ）。 */
export function mergeTerms(
  current: readonly DictionaryTerm[],
  incoming: readonly DictionaryTerm[],
): { terms: DictionaryTerm[]; added: number; replaced: number } {
  const terms = [...current];
  let added = 0;
  let replaced = 0;
  for (const term of incoming) {
    const at = terms.findIndex((t) => t.term === term.term);
    if (at >= 0) {
      terms[at] = term;
      replaced += 1;
    } else {
      terms.push(term);
      added += 1;
    }
  }
  return { terms, added, replaced };
}

/** まとめて編集の行（1 行に 1 語「用語⇥読み⇥カテゴリ⇥別名」。空の列は末尾から省く）。 */
export function termsToLines(terms: readonly DictionaryTerm[]): string {
  return terms
    .map((t) =>
      [t.term, t.reading ?? "", t.category ?? "", t.aliases.join("、")]
        .join("\t")
        .replace(/\t+$/, ""),
    )
    .join("\n");
}

/**
 * まとめて編集の行を語にする。空行は飛ばす。重み（行に書かない値）は、同じ用語の今の値を保つ。
 * 同じ用語が 2 回あれば、その用語を返す（保存しない）。
 */
export function linesToTerms(
  text: string,
  current: readonly DictionaryTerm[],
): { terms: DictionaryTerm[]; duplicate: string | null } {
  const boosts = new Map(current.map((t) => [t.term, t.boost]));
  const seen = new Set<string>();
  let duplicate: string | null = null;
  const terms: DictionaryTerm[] = [];
  for (const line of text.split(/\r?\n/)) {
    if (!line.trim()) continue;
    const [term = "", reading = "", category = "", aliases = ""] = line.split("\t").map((c) => c.trim());
    if (!term) continue;
    if (seen.has(term)) duplicate ??= term;
    seen.add(term);
    terms.push({
      term,
      reading: reading || null,
      category: category || null,
      aliases: aliases.split(/[、,]/).map((a) => a.trim()).filter(Boolean),
      boost: boosts.get(term) ?? null,
    });
  }
  return { terms, duplicate };
}

/** 登録カテゴリと語に付いたカテゴリを合わせた一覧（登録順のあと、語にだけあるものを五十音順で）。 */
export function allCategories(
  registered: readonly string[],
  terms: readonly DictionaryTerm[],
): string[] {
  const used = [...new Set(terms.map((t) => t.category).filter((c): c is string => Boolean(c)))]
    .filter((c) => !registered.includes(c))
    .sort((a, b) => a.localeCompare(b, "ja"));
  return [...registered, ...used];
}

/** CSV のファイルの中身を文字列にする（UTF-8・BOM 付き UTF-16）。読めなければ例外。 */
export function decodeCsvBytes(bytes: Uint8Array): string {
  if (bytes[0] === 0xff && bytes[1] === 0xfe) return new TextDecoder("utf-16le").decode(bytes.subarray(2));
  if (bytes[0] === 0xfe && bytes[1] === 0xff) return new TextDecoder("utf-16be").decode(bytes.subarray(2));
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes).replace(/^\ufeff/, "");
  } catch {
    throw new Error(
      "CSV の文字コードが UTF-8 ではありません。Excel なら「CSV UTF-8（コンマ区切り）」で保存し直してください。",
    );
  }
}
