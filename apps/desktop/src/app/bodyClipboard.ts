import type { DocumentView, TextSpan } from "@desktop-asr/contract";
import type { ClipboardEvent } from "react";
import { BODY_TEXT_TYPE, pastedLines, selectedText } from "./bodyText.ts";
import { speakerBlocks, toSpeakerText } from "./transcriptExport.ts";
import { getUiPrefs } from "./uiPrefs.ts";
import type { CrossSelection } from "./useCrossSelection.ts";

/** 最後に写した文字と、話者名の付かない本文だけの写し。 */
let lastCopy: { shared: string; plain: string } | null = null;

/** メニューの「貼り付け」: クリップボードの文字を、Ctrl+V と同じ貼り付けとして `target` へ渡す。 */
export function pasteInto(target: HTMLElement, text: string): void {
  const data = new DataTransfer();
  data.setData("text/plain", text);
  // このアプリの本文から写したものなら、話者名を本文に混ぜない。
  const own = lastCopy && lastCopy.shared === text.replace(/\r\n/g, "\n") ? lastCopy.plain : null;
  if (own !== null) data.setData(BODY_TEXT_TYPE, own);
  target.dispatchEvent(
    new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }),
  );
}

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
    const shared = same
      ? plain
      : toSpeakerText(speakerBlocks(document.segments, names, range), rate, {
          speakers: true,
          timestamps: false,
          blankLine: getUiPrefs().copy.paragraphGap,
        });
    event.clipboardData.setData("text/plain", shared);
    lastCopy = { shared, plain };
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
