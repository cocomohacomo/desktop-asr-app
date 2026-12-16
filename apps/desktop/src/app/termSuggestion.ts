import type { Command, CommandResult, DictionaryView } from "@desktop-asr/contract";
import type { NoticeItem } from "./useDocumentSession.ts";

/**
 * 辞書への追加候補（TermSuggested）を受け入れる。追加辞書があれば最初の追加辞書へ、
 * 無ければ共通辞書へ足す。誤記は別名にする（次から置き換わる）。終わったら知らせを消す。
 */
export function acceptTermSuggestion(
  notice: NoticeItem,
  dictionaries: readonly DictionaryView[],
  run: (command: Command) => Promise<CommandResult>,
  dismiss: (id: number) => void,
): void {
  const dictionaryId =
    dictionaries.find((d) => !d.common)?.id ?? dictionaries[0]?.id;
  if (!dictionaryId || !notice.term) {
    dismiss(notice.id);
    return;
  }
  void run({
    type: "AddDictionaryTerm",
    dictionaryId,
    term: notice.term,
    alias: notice.wrong ?? null,
  }).then(() => dismiss(notice.id));
}
