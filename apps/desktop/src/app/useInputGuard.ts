import { useEffect, type RefObject } from "react";
import { hostOf } from "./bodyCaret.ts";
import { singleLine } from "./bodyText.ts";

/** ブラウザ標準の書式・改行・ドロップのうち、本文に合わないものを止める。 */
export function useInputGuard(bodyRef: RefObject<HTMLElement | null>) {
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
      const text = singleLine(event.dataTransfer?.getData("text/plain") ?? "");
      const target = event.getTargetRanges()[0];
      if (target) {
        host.focus({ preventScroll: true });
        window.getSelection()?.collapse(target.startContainer, target.startOffset);
      }
      if (text) host.ownerDocument.execCommand("insertText", false, text);
    };
    body.addEventListener("beforeinput", onBeforeInput);
    return () => body.removeEventListener("beforeinput", onBeforeInput);
  }, [bodyRef]);
}
