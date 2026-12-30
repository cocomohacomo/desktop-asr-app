import { t } from "../locales/index.ts";
import type { DictionaryView } from "@desktop-asr/contract";

/**
 * 辞書ライブラリ（v3.0）の決まりごと。
 * - 共通辞書はいつも有効（外せない）。追加辞書はチェックで選び「辞書を有効化」でプロジェクトに使う。
 */

/** 辞書名の問題（無ければ null）。空・重複は作れない。 */
export function dictionaryNameProblem(
  name: string,
  dictionaries: readonly Pick<DictionaryView, "id" | "name">[],
  exceptId?: string,
): string | null {
  const trimmed = name.trim();
  if (!trimmed) return t("dictionaryLibrary.nameEmpty");
  if (trimmed.length > 64) return t("dictionaryLibrary.nameTooLong");
  const taken = dictionaries.some(
    (d) => d.id !== exceptId && d.name.trim().toLowerCase() === trimmed.toLowerCase(),
  );
  return taken ? t("dictionaryLibrary.nameTaken") : null;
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
