import type { DocumentView, TextSpan } from "@desktop-asr/contract";
import type { ClipboardEvent } from "react";
import { BODY_TEXT_TYPE, pastedText, selectedText } from "./bodyText.ts";
import { paragraphOf } from "./paragraphs.ts";
import { speakerBlocks, toSpeakerText } from "./transcriptExport.ts";
import type { CrossSelection } from "./useCrossSelection.ts";

/** 発話をまたぐ選択への貼り付け・切り取り・コピー。描画ごとに作り直す。 */
export function bodyClipboard({
  document,
  names,
  readOnly,
  crossSelection,
  currentSelectionSpan,
  editSelection,
}: {
  document: DocumentView | null;
  names: ReadonlyMap<string, string>;
  readOnly: boolean;
  crossSelection: CrossSelection;
  currentSelectionSpan: () => TextSpan | null;
  /** 選択を文字に置き換える（空なら消す）。1 回の元に戻すで戻る。 */
  editSelection: (text: string) => void;
}) {
  const onBodyPaste = (event: ClipboardEvent<HTMLDivElement>) => {
    if (readOnly || !crossSelection.isCross()) return;
    event.preventDefault();
    editSelection(pastedText(event));
  };

  /**
   * 発話をまたぐ選択の文字。同じ段落の中なら選んだ文字だけ、
   * 段落をまたぐなら話者ごとの段落にする（「話者: 本文」）。
   */
  const writeSelection = (event: ClipboardEvent<HTMLDivElement>): boolean => {
    const range = currentSelectionSpan();
    if (!range || !document || range.start.segmentId === range.end.segmentId) return false;
    event.preventDefault();
    const { paragraph } = paragraphOf(document, range.start.segmentId, names);
    const plain = selectedText(document.segments, range);
    const same = paragraph?.segments.some((s) => s.id === range.end.segmentId);
    const rate = document.audio?.sampleRate ?? 16_000;
    event.clipboardData.setData(
      "text/plain",
      same ? plain : toSpeakerText(speakerBlocks(document.segments, names, range), rate),
    );
    // このアプリの本文へ貼るときは、話者名を本文に混ぜない。
    event.clipboardData.setData(BODY_TEXT_TYPE, plain);
    return true;
  };
  const onBodyCopy = (event: ClipboardEvent<HTMLDivElement>) => {
    writeSelection(event);
  };
  const onBodyCut = (event: ClipboardEvent<HTMLDivElement>) => {
    if (!crossSelection.isCross() || readOnly) return;
    if (writeSelection(event)) editSelection("");
  };

  return { onBodyPaste, onBodyCopy, onBodyCut };
}
