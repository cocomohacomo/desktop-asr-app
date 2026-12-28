import type { DocumentView } from "@desktop-asr/contract";
import type { KeyboardEvent, MouseEvent, RefObject } from "react";
import {
  hostOf,
  hostTexts,
  moveCaret,
  placeCaret,
  segmentHosts,
  textPointNear,
  type CaretMove,
} from "./bodyCaret.ts";
import {
  SEGMENT_TEXT_ATTR,
  extendStep,
  paragraphTexts,
  selectionPoints,
  selectionSpan,
  startsComposition,
} from "./documentSelection.ts";
import { decideEditKey, keyInput } from "./editKeyPolicy.ts";
import { shortcutActionFromEvent, type Bindings } from "./keyboardShortcuts.ts";
import type { StartedSpan } from "./useCaretOperation.ts";
import type { CrossSelection } from "./useCrossSelection.ts";
import type { CaretGoal } from "./verticalCaret.ts";

export function isFormField(target: EventTarget | null): boolean {
  return (
    target instanceof HTMLTextAreaElement ||
    target instanceof HTMLInputElement ||
    target instanceof HTMLSelectElement
  );
}

/** 本文以外にあるフォーカスを、方向の側の本文へ移す。 */
function moveFocusToText(
  root: HTMLElement,
  target: EventTarget | null,
  direction: -1 | 1,
) {
  const nodes = segmentHosts(root).filter((node) => node.isContentEditable);
  const first = nodes[0];
  if (!first) return;
  const article =
    target instanceof Element ? target.closest("[data-segment]") : null;
  const own = article?.querySelector<HTMLElement>(`[${SEGMENT_TEXT_ATTR}]`);
  const index = own ? nodes.indexOf(own) : -1;
  if (index < 0) {
    placeCaret(first, "start");
    return;
  }
  if (direction < 0) {
    const previous = nodes[index - 1];
    placeCaret(previous ?? own ?? first, previous ? "end" : "start");
    return;
  }
  placeCaret(own ?? first, "start");
}

function commandKey(event: KeyboardEvent): boolean {
  return event.ctrlKey || event.metaKey || event.altKey;
}

function inSegmentText(target: EventTarget | null): boolean {
  return target instanceof HTMLElement && Boolean(target.closest(`[${SEGMENT_TEXT_ATTR}]`));
}

/** 本文（発話の外側）のキーとマウスの操作。描画ごとに作り直す。 */
export function bodyKeys({
  document,
  bindings,
  readOnly,
  bodyRef,
  crossSelection,
  caretGoal,
  startComposition,
  editSelection,
  breakAtCaret,
  splitAtCaret,
  mergeSelection,
}: {
  document: DocumentView | null;
  bindings: Bindings;
  readOnly: boolean;
  bodyRef: RefObject<HTMLElement | null>;
  crossSelection: CrossSelection;
  caretGoal: CaretGoal;
  startComposition: (started: StartedSpan) => void;
  editSelection: (text: string) => void;
  breakAtCaret: () => void;
  splitAtCaret: () => void;
  mergeSelection: () => void;
}) {
  /** 表示中の本文で選んでいる範囲（Segment をまたいでよい, UX-04）。 */
  const currentSelectionSpan = () => {
    const points = selectionPoints();
    return document && points
      ? selectionSpan(document.segments, points.anchor, points.focus)
      : null;
  };

  /** 段落・文書を 1 つの文章としてキャレットを動かす。 */
  const moveInBody = (move: CaretMove, extend: boolean) => {
    const body = bodyRef.current;
    const selection = window.getSelection();
    if (!body || !selection?.anchorNode) return;
    const anchor = { node: selection.anchorNode, offset: selection.anchorOffset };
    moveCaret(body, move, caretGoal);
    if (extend && selection.focusNode) {
      crossSelection.select(anchor, {
        node: selection.focusNode,
        offset: selection.focusOffset,
      });
    }
  };

  const onStructureKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    // 操作の結果を待つ間の隠し欄・名前欄のキーは、本文の操作にしない。
    if (isFormField(event.target)) return;
    const selection = window.getSelection();
    const hasRange = Boolean(selection && !selection.isCollapsed);
    const action = decideEditKey({
      surface: "transcript-capture",
      ...keyInput(event, event.nativeEvent.isComposing),
      hasRange,
      inSegmentText: inSegmentText(event.target),
      inField: isFormField(event.target),
      typing: inSegmentText(event.target),
      readOnly,
      shortcut: shortcutActionFromEvent(event, bindings, ["text", hasRange ? "range" : "caret"]),
      atStart: false,
      atEnd: false,
      keyCode: event.keyCode,
    });
    if (action.type !== "break" && action.type !== "split" && action.type !== "merge") return;
    // 改段落は、直せる発話の中か、発話をまたいで選んでいるときだけ。
    const editable = event.target instanceof HTMLElement && event.target.isContentEditable;
    if (action.type === "break" && !editable && !crossSelection.isCross()) return;
    event.preventDefault();
    event.stopPropagation();
    if (action.type === "break") breakAtCaret();
    else if (action.type === "merge") mergeSelection();
    else splitAtCaret();
  };

  /** 本文の全文を選ぶ。本文が無ければ false。 */
  const selectAll = (): boolean => {
    const texts = bodyRef.current ? segmentHosts(bodyRef.current).flatMap(hostTexts) : [];
    const first = texts[0];
    const last = texts.at(-1);
    if (!first || !last) return false;
    crossSelection.select({ node: first, offset: 0 }, { node: last, offset: last.length });
    return true;
  };

  /** Ctrl+A（⌘A）: ページ全体ではなく本文の全文を選ぶ（発話をまたぐ選択になる）。 */
  const selectAllOnKey = (event: KeyboardEvent<HTMLDivElement>): boolean => {
    if (
      event.key.toLowerCase() !== "a" ||
      !(event.ctrlKey || event.metaKey) ||
      event.altKey ||
      event.shiftKey ||
      event.nativeEvent.isComposing ||
      isFormField(event.target)
    ) {
      return false;
    }
    if (!selectAll()) return false;
    event.preventDefault();
    event.stopPropagation();
    return true;
  };

  const onBodyKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
    if (selectAllOnKey(event)) return;
    if (crossSelection.collapseOnKey(event)) return;
    if (crossSelection.extendOnKey(event)) return;
    if (crossSelection.moveOnKey(event)) return;
    const action = decideEditKey({
      surface: "transcript-body",
      ...keyInput(event, event.nativeEvent.isComposing),
      hasRange: false,
      inSegmentText: inSegmentText(event.target),
      inField: isFormField(event.target),
      typing: inSegmentText(event.target),
      readOnly,
      shortcut: "none",
      atStart: false,
      atEnd: false,
      keyCode: event.keyCode,
    });
    if (action.type === "focus-text") {
      event.preventDefault();
      moveFocusToText(event.currentTarget, event.target, action.direction);
      return;
    }
    if (readOnly || inSegmentText(event.target)) return;
    if (isFormField(event.target)) return;
    const step = event.shiftKey ? extendStep(event.key) : null;
    const selection = window.getSelection();
    if (
      step &&
      selection &&
      selection.rangeCount > 0 &&
      currentSelectionSpan()
    ) {
      // 表示中の本文の選択を Segment をまたいで伸ばす。
      event.preventDefault();
      selection.modify("extend", step.direction, step.granularity);
      return;
    }
    if (startsComposition(event.nativeEvent)) {
      // 変換の入力は隠し欄で受け、確定した文字で選択を 1 操作で置き換える。
      const span = currentSelectionSpan();
      if (!span || !document) return;
      // 打っている途中の発話を含むときは、確定してから今の位置で範囲を取り直す。
      startComposition({ span, revision: document.docRevision });
      return;
    }
    if (event.nativeEvent.isComposing) return;
    const printable = event.key.length === 1 && !commandKey(event);
    // Shift+Delete は切り取り（ブラウザが cut を送る）。
    const erase = event.key === "Backspace" || (event.key === "Delete" && !event.shiftKey);
    if (!erase && !printable) return;
    if (!currentSelectionSpan()) return;
    event.preventDefault();
    editSelection(printable ? event.key : "");
  };

  /** トリプルクリック: 段落（同じ話者が続く範囲）を選ぶ。 */
  const onBodyMouseUp = (event: MouseEvent) => {
    if (event.button !== 0 || event.detail !== 3) return;
    const paragraph = hostOf(event.target as Node)?.closest("[data-paragraph]");
    const groups = paragraph ? paragraphTexts(segmentHosts(paragraph)) : [];
    // 発話の途中から始まる段落があれば、押した所の段落だけにする。
    const body = bodyRef.current;
    const pressed = body && textPointNear(body, event.clientX, event.clientY);
    const texts = groups.find((group) => group.some((n) => n === pressed?.node)) ?? groups.flat();
    const first = texts[0];
    const last = texts.at(-1);
    if (first && last) {
      crossSelection.select({ node: first, offset: 0 }, { node: last, offset: last.length });
    }
  };

  return { currentSelectionSpan, moveInBody, selectAll, onStructureKeyDown, onBodyKeyDown, onBodyMouseUp };
}
