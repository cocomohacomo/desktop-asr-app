import { t } from "../locales/index.ts";
import type { DictionaryTerm } from "@desktop-asr/contract";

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
        ? t("dictionaryBulkSave.saveFailedWith", { message: error.message })
        : t("dictionaryBulkSave.saveFailedRetry"),
    );
  } finally {
    setSaving(false);
  }
  if (shouldClose) onClose();
}
