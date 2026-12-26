import { useEffect, useRef, type RefObject } from "react";
import { hostOf } from "./bodyCaret.ts";
import { textLines } from "./textOffsets.ts";

/** ブラウザ標準の書式・改行・ドロップのうち、本文に合わないものを止める。 */
export function useInputGuard(
  bodyRef: RefObject<HTMLElement | null>,
  /** 複数行のドロップ: キャレットの所へ行ごとの段落として入れる。 */
  onLines: (text: string) => void,
) {
  const onLinesRef = useRef(onLines);
  onLinesRef.current = onLines;
  useEffect(() => {
    const body = bodyRef.current;
    if (!body) return undefined;
    const onBeforeInput = (event: InputEvent) => {
      const host = hostOf(event.target as Node);
      if (!host) return;
      const type = event.inputType;
      if (type.startsWith("format") || type === "insertParagraph" || type === "insertLineBreak") {
        event.preventDefault();
        return;
      }
      if (type !== "insertFromDrop") return;
      event.preventDefault();
      const lines = textLines(event.dataTransfer?.getData("text/plain") ?? "");
      const target = event.getTargetRanges()[0];
      if (target) {
        host.focus({ preventScroll: true });
        window.getSelection()?.collapse(target.startContainer, target.startOffset);
      }
      if (lines.length > 1) onLinesRef.current(lines.join("\n"));
      else if (lines[0]) host.ownerDocument.execCommand("insertText", false, lines[0]);
    };
    body.addEventListener("beforeinput", onBeforeInput);
    return () => body.removeEventListener("beforeinput", onBeforeInput);
  }, [bodyRef]);
}
