/**
 * 編集中の下書きを Document 更新から守る（AT-005）。
 * 文書側が変わっても、同じ segmentId の下書きは上書きしない。
 */
export function keepEditingDraft(
  editingId: string | null,
  draft: string,
  nextDocumentChanged: boolean,
): { editingId: string | null; draft: string } {
  if (!editingId) return { editingId: null, draft: "" };
  if (nextDocumentChanged) return { editingId, draft };
  return { editingId, draft };
}
