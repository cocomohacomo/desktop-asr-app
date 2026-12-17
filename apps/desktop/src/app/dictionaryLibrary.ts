import type { DictionaryTerm, DictionaryView } from "@desktop-asr/contract";

/**
 * 辞書ライブラリ（v3.0）の決まりごと。
 * - 共通辞書はいつも有効（外せない）。追加辞書はチェックで選び「辞書を有効化」でプロジェクトに使う。
 * - 用語のまとめ入力は 1 行に 1 語。読みがあればタブで続ける。
 */

/** まとめ入力（1 行に 1 語、タブで読み）を用語にする。空行は飛ばす。 */
export function parseTermLines(text: string): DictionaryTerm[] {
  return text
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean)
    .map((line) => {
      const [term, reading] = line.split(/\t/);
      return {
        term: (term ?? "").trim(),
        reading: reading?.trim() || null,
        aliases: [],
        boost: null,
        category: null,
      };
    })
    .filter((t) => t.term.length > 0);
}

/** 辞書名の問題（無ければ null）。空・重複は作れない。 */
export function dictionaryNameProblem(
  name: string,
  dictionaries: readonly Pick<DictionaryView, "id" | "name">[],
  exceptId?: string,
): string | null {
  const trimmed = name.trim();
  if (!trimmed) return "辞書名を入れてください";
  if (trimmed.length > 64) return "辞書名は 64 文字までです";
  const taken = dictionaries.some(
    (d) => d.id !== exceptId && d.name.trim().toLowerCase() === trimmed.toLowerCase(),
  );
  return taken ? "同じ名前の辞書があります" : null;
}

/** 有効にする追加辞書の id（一覧の並び順。共通辞書は含めない）。 */
export function orderedSelection(
  dictionaries: readonly Pick<DictionaryView, "id" | "common">[],
  checked: ReadonlySet<string>,
): string[] {
  return dictionaries.filter((d) => !d.common && checked.has(d.id)).map((d) => d.id);
}

/** いまの有効と同じ選択か（並びは問わない）。 */
export function sameSelection(a: readonly string[], b: readonly string[]): boolean {
  if (a.length !== b.length) return false;
  const set = new Set(a);
  return b.every((id) => set.has(id));
}
