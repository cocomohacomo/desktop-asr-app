import type { SegmentView } from "@desktop-asr/contract";
import { editablePlainText, sameBody } from "../app/bodyCaret.ts";
import { BREAK_ATTR, NON_TEXT_ATTR, domPointIn, pointFromDom } from "../app/documentSelection.ts";
import { movedOffset } from "../app/movedOffset.ts";
import type { markedTextRuns } from "../app/suggestionMarks.ts";
import styles from "./Transcript.module.css";

/** 発話の途中の段落の話者名（押すと、その段落の話者を選べる）。 */
export const BREAK_SPEAKER_ATTR = "data-break-speaker";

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

/** 発話の途中の段落の境目（余白と、新しい段落の話者名）。 */
function paragraphBreak(doc: Document, speaker: string | null): HTMLElement {
  const gap = doc.createElement("span");
  gap.className = styles.paragraphBreak ?? "";
  gap.setAttribute(BREAK_ATTR, "");
  gap.setAttribute(NON_TEXT_ATTR, "");
  gap.contentEditable = "false";
  if (speaker) {
    const label = doc.createElement("span");
    label.className = styles.breakSpeaker ?? "";
    label.setAttribute(BREAK_SPEAKER_ATTR, "");
    label.textContent = `${speaker} : `;
    gap.append(label);
  }
  return gap;
}

/** 発話の文字（話者名・候補の印・段落の境目を含む）を本文要素に描く。 */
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
      run.start,
      run.suggestions.map((item) => item.id),
    ]),
  ]);
  if (host.dataset.painted === key && sameBody(host, segment)) {
    return;
  }
  host.dataset.painted = key;
  const doc = host.ownerDocument;
  const next: HTMLElement[] = [];
  const mixed = segment.speakerSpans.length > 1;
  runs.forEach((run, index) => {
    if (run.start) next.push(paragraphBreak(doc, mixed ? null : run.speaker));
    const wrap = doc.createElement("span");
    if (
      run.speaker &&
      mixed &&
      (run.start || runs[index - 1]?.speaker !== run.speaker)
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
  // 作り直すときは、中にあった選択・キャレットを同じ文字の位置へ戻す（文字数が変わっていれば合わせる）。
  // タイムラインや入力欄を使っている間は戻さない（選択を置くと、フォーカスが本文へ移ってしまう）。
  const using = !doc.activeElement || doc.activeElement.contains(host);
  const selection = using ? doc.getSelection() : null;
  const edge = (node: Node | null, offset: number) =>
    node && host.contains(node) ? pointFromDom(node, offset) : null;
  const anchor = edge(selection?.anchorNode ?? null, selection?.anchorOffset ?? 0);
  const focus = edge(selection?.focusNode ?? null, selection?.focusOffset ?? 0);
  const outer = selection && {
    anchor: { node: selection.anchorNode, offset: selection.anchorOffset },
    focus: { node: selection.focusNode, offset: selection.focusOffset },
  };
  const before = editablePlainText(host);
  const range = selection?.rangeCount && !selection.isCollapsed ? selection.getRangeAt(0) : null;
  const endsAt = (node: Node | null, offset: number) =>
    range !== null && node === range.endContainer && offset === range.endOffset;
  const anchorEnds = endsAt(outer?.anchor.node ?? null, outer?.anchor.offset ?? 0);
  const focusEnds = endsAt(outer?.focus.node ?? null, outer?.focus.offset ?? 0);
  host.replaceChildren(...next);
  if (!selection || !outer || (!anchor && !focus)) return;
  const a = anchor ? domPointIn(host, movedOffset(before, segment.text, anchor.codeUnit, anchorEnds), anchor.after) : outer.anchor;
  const f = focus ? domPointIn(host, movedOffset(before, segment.text, focus.codeUnit, focusEnds), focus.after) : outer.focus;
  if (a.node && f.node) selection.setBaseAndExtent(a.node, a.offset, f.node, f.offset);
}
