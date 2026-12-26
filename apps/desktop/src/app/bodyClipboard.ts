import type { DocumentView, TextSpan } from "@desktop-asr/contract";
import type { ClipboardEvent } from "react";
import { BODY_TEXT_TYPE, pastedLines, selectedText } from "./bodyText.ts";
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
    editSelection(pastedLines(event).join("\n"));
  };

  /**
   * 発話か段落をまたぐ選択の文字。同じ段落の中なら選んだ文字だけ、
   * 段落をまたぐなら話者ごとの段落にする（「話者: 本文」）。
   */
  const writeSelection = (event: ClipboardEvent<HTMLDivElement>): boolean => {
    const range = currentSelectionSpan();
    if (!range || !document) return false;
    const plain = selectedText(document.segments, range);
    const same = !plain.includes("\n");
    // 1 つの発話の、1 つの段落の中ならブラウザに任せる。
    if (same && range.start.segmentId === range.end.segmentId) return false;
    event.preventDefault();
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
    if (readOnly || !writeSelection(event)) return;
    if (crossSelection.isCross()) editSelection("");
    else window.document.execCommand("delete");
  };

  return { onBodyPaste, onBodyCopy, onBodyCut };
}
