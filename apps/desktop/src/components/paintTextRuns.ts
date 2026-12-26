import type { SegmentView } from "@desktop-asr/contract";
import { editablePlainText } from "../app/bodyCaret.ts";
import { NON_TEXT_ATTR, domPointIn, pointFromDom } from "../app/documentSelection.ts";
import type { markedTextRuns } from "../app/suggestionMarks.ts";
import styles from "./Transcript.module.css";

/** 候補の印にポインターを置いた・離れたときの処理。 */
export interface SuggestionUi {
  show: (segmentId: string, element: HTMLElement) => void;
  hide: () => void;
}

/** 描いてある要素の並びが runs と同じか（打った文字を含めて中身が合っていれば、作り直さない）。 */
function matchesRuns(host: HTMLElement, expected: readonly HTMLElement[]): boolean {
  return (
    host.childNodes.length === expected.length &&
    expected.every((el, i) => host.childNodes[i]!.isEqualNode(el))
  );
}

/** 発話の文字（話者名・候補の印を含む）を本文要素に描く。 */
export function paintTextRuns(
  host: HTMLElement,
  segment: SegmentView,
  runs: ReturnType<typeof markedTextRuns>,
  suggestions: SuggestionUi,
) {
  // 同じ内容なら描き直さない（テキストノードを作り直すと選択・キャレットが外れる）。
  const key = JSON.stringify([
    segment.id,
    segment.speakerSpans.length > 1,
    runs.map((run) => [
      run.text,
      run.speaker,
      run.suggestions.map((item) => item.id),
    ]),
  ]);
  if (host.dataset.painted === key && editablePlainText(host) === segment.text) {
    return;
  }
  host.dataset.painted = key;
  const doc = host.ownerDocument;
  const next: HTMLElement[] = [];
  runs.forEach((run, index) => {
    const wrap = doc.createElement("span");
    if (
      run.speaker &&
      segment.speakerSpans.length > 1 &&
      runs[index - 1]?.speaker !== run.speaker
    ) {
      const label = doc.createElement("span");
      label.className = styles.inlineSpeaker ?? "";
      label.setAttribute(NON_TEXT_ATTR, "");
      label.contentEditable = "false";
      label.textContent = run.speaker;
      wrap.append(label);
    }
    if (run.suggestions.length > 0) {
      const mark = doc.createElement("span");
      mark.className = styles.suggestionMark ?? "";
      mark.textContent = run.text;
      mark.addEventListener("mouseenter", () =>
        suggestions.show(segment.id, mark),
      );
      mark.addEventListener("mouseleave", () => suggestions.hide());
      wrap.append(mark);
    } else {
      wrap.append(run.text);
    }
    next.push(wrap);
  });
  // 確定した直後は、画面の文字がそのまま文書の文字になる。
  if (matchesRuns(host, next)) return;
  // 作り直すときは、中にあった選択・キャレットを同じ文字の位置へ戻す。
  const selection = doc.getSelection();
  const edge = (node: Node | null, offset: number) =>
    node && host.contains(node) ? pointFromDom(node, offset) : null;
  const anchor = edge(selection?.anchorNode ?? null, selection?.anchorOffset ?? 0);
  const focus = edge(selection?.focusNode ?? null, selection?.focusOffset ?? 0);
  const outer = selection && {
    anchor: { node: selection.anchorNode, offset: selection.anchorOffset },
    focus: { node: selection.focusNode, offset: selection.focusOffset },
  };
  host.replaceChildren(...next);
  if (!selection || !outer || (!anchor && !focus)) return;
  const a = anchor ? domPointIn(host, anchor.codeUnit) : outer.anchor;
  const f = focus ? domPointIn(host, focus.codeUnit) : outer.focus;
  if (a.node && f.node) selection.setBaseAndExtent(a.node, a.offset, f.node, f.offset);
}
