import type { DictionaryTerm } from "@desktop-asr/contract";

/**
 * 辞書の語の CSV とまとめて編集の行（UX-12 の拡張）。
 * - 書き出し: 見出し「用語,読み,表示ゆらぎ,カテゴリ,重み」、表示ゆらぎは「、」区切り、UTF-8 BOM 付き（Excel で開ける）。
 * - 取り込みはコア（`ImportDictionaryCsv`）が読む。ここの `parseCsvTerms` は Mock 用の同じ規則の写し。
 */

export const CSV_HEADER = ["用語", "読み", "表示ゆらぎ", "カテゴリ", "重み"] as const;

const MAX_CSV_BYTES = 16 * 1024 * 1024;
const MAX_TEXT_CHARS = 64;
const MAX_ALIASES = 16;
const MAX_BOOST = 10;
const KANA = /^[\u3041-\u3096\u309D-\u309F\u30A1-\u30FA\u30FC-\u30FF]+$/u;

/** Rust store::check_term と同じ入力境界を Mock/UI 側でも検査する。 */
export function dictionaryTermProblem(term: DictionaryTerm): string | null {
  const checkText = (value: string, label: string): string | null => {
    if (!value.trim()) return `${label}は空にできません。`;
    if (Array.from(value).length > MAX_TEXT_CHARS) return `${label}は ${MAX_TEXT_CHARS} 文字までです。`;
    if (/\p{Cc}/u.test(value)) return `${label}に改行・タブなどの制御文字は使えません。`;
    return null;
  };
  const termProblem = checkText(term.term, "用語");
  if (termProblem) return termProblem;
  if (term.reading !== null) {
    const readingProblem = checkText(term.reading, "読み");
    if (readingProblem) return readingProblem;
    if (!KANA.test(term.reading)) return "読みはひらがなかカタカナで書きます。";
  }
  if (term.aliases.length > MAX_ALIASES) return `別名は 1 語に ${MAX_ALIASES} 個までです。`;
  for (const alias of term.aliases) {
    const aliasProblem = checkText(alias, "別名");
    if (aliasProblem) return aliasProblem;
    if (alias === term.term) return "別名が用語と同じです。";
  }
  if (term.category !== null) {
    const categoryProblem = checkText(term.category, "カテゴリ");
    if (categoryProblem) return categoryProblem;
  }
  if (term.boost !== null && !(Number.isFinite(term.boost) && term.boost > 0 && term.boost <= MAX_BOOST)) {
    return `重みは 0 より大きく ${MAX_BOOST} 以下です。`;
  }
  return null;
}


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
  別名: "aliases", 誤記: "aliases", 表示ゆらぎ: "aliases", ゆらぎ: "aliases", 表記ゆれ: "aliases",
  aliases: "aliases", alias: "aliases", variants: "aliases",
  カテゴリ: "category", カテゴリー: "category", 分類: "category", category: "category",
  重み: "boost", boost: "boost", weight: "boost",
};

/** CSV の本文を語にする（コアと同じ規則。Mock・試験用）。規則に合わなければ例外。 */
export function parseCsvTerms(text: string): DictionaryTerm[] {
  if (new TextEncoder().encode(text).byteLength > MAX_CSV_BYTES) {
    throw new Error("CSV が大きすぎます（16 MB まで）。");
  }
  const body = text.replace(/^\ufeff/, "");
  const first = body.split("\n")[0] ?? "";
  const delimiter = !first.includes(",") && first.includes("\t") ? "\t" : ",";
  const rows = csvRecords(body, delimiter).filter((r) => r.some((c) => c.trim()));
  let columns: (Column | undefined)[] = ORDER;
  const headerName = (c: string) => c.trim().replace(/[0-9０-９ ]+$/, "");
  const head = rows[0]?.map((c) => HEADERS[headerName(c).toLowerCase()] ?? HEADERS[headerName(c)]);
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
      else if (column === "aliases") {
        for (const alias of value.split(/[、|]/).map((a) => a.trim())) {
          if (alias && !term.aliases.includes(alias)) term.aliases.push(alias);
        }
      }
      else {
        if (!/^[+-]?(?:\d+(?:\.\d*)?|\.\d+)(?:[eE][+-]?\d+)?$/.test(value)) {
          throw new Error(`${index + 1} 件目: 重み「${value}」が数ではありません。`);
        }
        const boost = Math.fround(Number(value));
        if (!Number.isFinite(boost)) throw new Error(`${index + 1} 件目: 重み「${value}」が数ではありません。`);
        term.boost = boost;
      }
    });
    if (!term.term) throw new Error(`${index + 1} 件目: 用語が空です。`);
    const validationProblem = dictionaryTermProblem(term);
    if (validationProblem) throw new Error(`${index + 1} 件目: ${validationProblem}`);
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
  if (bytes.byteLength > MAX_CSV_BYTES) throw new Error("CSV が大きすぎます（16 MB まで）。");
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
