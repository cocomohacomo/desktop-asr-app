import type { DictionaryTerm } from "@desktop-asr/contract";
import { tr } from "../i18n.ts";

/** 保存の成功・拒否・例外で UI 状態を一貫して閉じる。 */
export async function saveDictionaryGrid(
  terms: DictionaryTerm[],
  onSave: (terms: DictionaryTerm[]) => Promise<string | null>,
  setSaving: (saving: boolean) => void,
  setProblem: (problem: string | null) => void,
  onClose: () => void,
): Promise<void> {
  setSaving(true);
  let shouldClose = false;
  try {
    const message = await onSave(terms);
    setProblem(message);
    shouldClose = !message;
  } catch (error) {
    setProblem(
      error instanceof Error
        ? tr("dictionaryBulkSave.saveDictionaryGridSetProblem", { message: error.message })
        : tr("dictionaryBulkSave.saveDictionaryGridSetProblem2"),
    );
  } finally {
    setSaving(false);
  }
  if (shouldClose) onClose();
}
