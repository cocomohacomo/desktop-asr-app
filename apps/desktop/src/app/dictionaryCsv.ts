import type { DictionaryTerm } from "@desktop-asr/contract";
import { CSV_MAX_MB, DICTIONARY_TEXT_MAX } from "./limits.ts";
import { tr } from "../i18n.ts";

/**
 * 辞書の語の CSV とまとめて編集の行（UX-12 の拡張）。
 * - 書き出し: 見出し「用語,読み,表示ゆらぎ,カテゴリ,重み」、表示ゆらぎは「、」区切り、UTF-8 BOM 付き（Excel で開ける）。
 * - 取り込みはコア（`ImportDictionaryCsv`）が読む。ここの `parseCsvTerms` は Mock 用の同じ規則の写し。
 */

export const CSV_HEADER = [tr("common.term"), tr("dictionaryCsv.csvHeader"), tr("common.aliases"), tr("common.category"), tr("dictionaryCsv.csvHeader2")] as const;

const MAX_CSV_BYTES = CSV_MAX_MB * 1024 * 1024;
const MAX_ALIASES = 16;
const MAX_BOOST = 10;
const KANA = /^[\u3041-\u3096\u309D-\u309F\u30A1-\u30FA\u30FC-\u30FF]+$/u;

/** Rust store::check_term と同じ入力境界を Mock/UI 側でも検査する。 */
export function dictionaryTermProblem(term: DictionaryTerm): string | null {
  const checkText = (value: string, label: string): string | null => {
    if (!value.trim()) return tr("dictionaryCsv.dictionaryTermProblemCheckText", { label });
    if (Array.from(value).length > DICTIONARY_TEXT_MAX) return tr("dictionaryCsv.dictionaryTermProblemCheckText2", { label, maxTextChars: DICTIONARY_TEXT_MAX });
    if (/\p{Cc}/u.test(value)) return tr("dictionaryCsv.dictionaryTermProblemCheckText3", { label });
    return null;
  };
  const termProblem = checkText(term.term, tr("common.term"));
  if (termProblem) return termProblem;
  if (term.reading !== null) {
    const readingProblem = checkText(term.reading, tr("dictionaryCsv.csvHeader"));
    if (readingProblem) return readingProblem;
    if (!KANA.test(term.reading)) return tr("dictionaryCsv.dictionaryTermProblem");
  }
  if (term.aliases.length > MAX_ALIASES) return tr("dictionaryCsv.dictionaryTermProblem2", { maxAliases: MAX_ALIASES });
  for (const alias of term.aliases) {
    const aliasProblem = checkText(alias, tr("dictionaryCsv.aliasProblemCheckText"));
    if (aliasProblem) return aliasProblem;
    if (alias === term.term) return tr("dictionaryCsv.dictionaryTermProblem3");
  }
  if (term.category !== null) {
    const categoryProblem = checkText(term.category, tr("common.category"));
    if (categoryProblem) return categoryProblem;
  }
  if (term.boost !== null && !(Number.isFinite(term.boost) && term.boost > 0 && term.boost <= MAX_BOOST)) {
    return tr("dictionaryCsv.dictionaryTermProblem4", { maxBoost: MAX_BOOST });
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
  const safe = dictionaryName.replace(/[\\/:*?"<>|]/g, "_").trim() || tr("common.dictionary");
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
  if (quoted) throw new Error(tr("dictionaryCsv.csvRecordsError"));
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
    throw new Error(tr("dictionaryCsv.parseCsvTermsError", { max: CSV_MAX_MB }));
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
          throw new Error(tr("dictionaryCsv.parseCsvTermsError2", { index: index + 1, value }));
        }
        const boost = Math.fround(Number(value));
        if (!Number.isFinite(boost)) throw new Error(tr("dictionaryCsv.parseCsvTermsError2", { index: index + 1, value }));
        term.boost = boost;
      }
    });
    if (!term.term) throw new Error(tr("dictionaryCsv.parseCsvTermsError3", { index: index + 1 }));
    const validationProblem = dictionaryTermProblem(term);
    if (validationProblem) throw new Error(tr("dictionaryCsv.parseCsvTermsError4", { index: index + 1, validationProblem }));
    if (terms.some((t) => t.term === term.term))
      throw new Error(tr("dictionaryCsv.parseCsvTermsError5", { index: index + 1, term: term.term }));
    terms.push(term);
  });
  if (terms.length === 0) throw new Error(tr("dictionaryCsv.parseCsvTermsError6"));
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
  if (bytes.byteLength > MAX_CSV_BYTES) throw new Error(tr("dictionaryCsv.parseCsvTermsError", { max: CSV_MAX_MB }));
  try {
    // 壊れた文字を「\ufffd」に替えて取り込まない（コアの読み取りと同じ）。
    if (bytes[0] === 0xff && bytes[1] === 0xfe) return new TextDecoder("utf-16le", { fatal: true }).decode(bytes.subarray(2));
    if (bytes[0] === 0xfe && bytes[1] === 0xff) return new TextDecoder("utf-16be", { fatal: true }).decode(bytes.subarray(2));
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes).replace(/^\ufeff/, "");
  } catch {
    throw new Error(
      tr("dictionaryCsv.decodeCsvBytesError"),
    );
  }
}
