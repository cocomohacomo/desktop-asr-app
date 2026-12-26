import { useEffect, useRef, useState, type RefObject } from "react";
import { placeCaret, placeCaretAt } from "./bodyCaret.ts";
import type { SegmentPoint } from "./documentSelection.ts";
import type { OpResult } from "./useCaretOperation.ts";
import type { DocumentUpdates } from "./useDocumentUpdates.ts";

/** 段落頭の名前欄の開け閉め。 */
export function useNameEditing({
  readOnly,
  showSpeakers,
  request,
  updates: { docRef },
  textHost,
  lastCaret,
  onClose,
  onRevert,
}: {
  readOnly: boolean;
  showSpeakers: boolean;
  /** その発話の段落の名前欄を開く依頼（F2）。 */
  request: { segmentId: string; nonce: number } | null | undefined;
  updates: DocumentUpdates;
  textHost: (segmentId: string) => HTMLElement | null;
  lastCaret: RefObject<SegmentPoint | null>;
  /** 名前欄を閉じた。 */
  onClose: () => void;
  /** 区切ったばかりの段落の区切りを取り消し、元のキャレットへ戻す。 */
  onRevert: (back: SegmentPoint) => void;
}) {
  /** 名前欄を編集中の段落。 */
  const [editingParagraph, setEditingParagraph] = useState<string | null>(null);
  const showSpeakersRef = useRef(showSpeakers);
  showSpeakersRef.current = showSpeakers;

  /** Shift+Enter で区切ったばかりの段落。名前欄の Esc で区切りごと取り消す。 */
  const justBroken = useRef<{ paragraphId: string; revision: number; back: SegmentPoint } | null>(
    null,
  );

  /** 見当で決めた話者は、名前欄を開いてすぐ直せるようにする（Enter でそのまま、打てば変更）。 */
  const openNameEditorFor = (edit: NonNullable<OpResult["nameEdit"]>, caret: SegmentPoint) => {
    const paragraphId = textHost(edit.segmentId)?.closest<HTMLElement>("[data-paragraph]")
      ?.dataset.paragraph;
    if (showSpeakersRef.current && paragraphId) {
      justBroken.current = { paragraphId, revision: edit.revision, back: edit.back };
      setEditingParagraph(paragraphId);
      return;
    }
    const host = textHost(caret.segmentId);
    if (host) placeCaretAt(host, caret.codeUnit, caret.after);
  };

  useEffect(() => {
    if (!request || readOnly) return;
    const el = window.document.getElementById(`segment-${request.segmentId}`);
    const paragraphId = el?.closest<HTMLElement>("[data-paragraph]")?.dataset.paragraph;
    if (paragraphId) setEditingParagraph(paragraphId);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [request]);

  /** 名前欄を閉じて、その段落の元のキャレット（無ければ段落の先頭）へ戻す。 */
  const finishNameEdit = (firstSegmentId: string | undefined, revert = false) => {
    const broken = justBroken.current;
    justBroken.current = null;
    setEditingParagraph(null);
    onClose();
    if (
      revert &&
      broken &&
      broken.paragraphId === editingParagraph &&
      broken.revision === docRef.current?.docRevision
    ) {
      onRevert(broken.back);
      return;
    }
    if (!firstSegmentId) return;
    const caret = lastCaret.current;
    requestAnimationFrame(() => {
      if (window.document.activeElement !== window.document.body) return;
      const first = textHost(firstSegmentId);
      const back = caret && textHost(caret.segmentId);
      if (back && back.closest("[data-paragraph]") === first?.closest("[data-paragraph]")) {
        placeCaretAt(back, caret.codeUnit, caret.after);
      } else if (first) placeCaret(first, "start");
    });
  };

  return {
    editingParagraph,
    startNameEdit: setEditingParagraph,
    openNameEditorFor,
    finishNameEdit,
    /** 開いている名前欄の話者が、区切ったときの見当か。 */
    isGuessed: () => justBroken.current !== null,
  };
}
