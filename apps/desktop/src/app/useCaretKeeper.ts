import type { DocumentView } from "@desktop-asr/contract";
import { useEffect, useRef, type RefObject } from "react";
import { hostOf } from "./bodyCaret.ts";
import { selectionPoints, type BodySelection } from "./documentSelection.ts";

/** 開いている間は、本文へフォーカスを戻さないもの。 */
export const POPUPS =
  '[role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"], dialog';

/** 押しても文字を打つ所にならない部品。 */
const CONTROLS =
  'button, label, [role="button"], [role="radio"], [role="switch"], [role="tab"], a, summary';
const FIELDS = 'input, textarea, select, [contenteditable="true"], [data-boundary-id]';

/** 発話が無くなっていたら、同じ時刻の発話の先頭（後ろに無ければ最後の発話）にする。 */
export function survivingSelection(
  selection: BodySelection,
  start: number,
  segments: readonly { id: string; start: number; end: number }[],
): BodySelection | null {
  const ids = new Set(segments.map((s) => s.id));
  if (ids.has(selection.focus.segmentId)) {
    return ids.has(selection.anchor.segmentId)
      ? selection
      : { anchor: selection.focus, focus: selection.focus };
  }
  const near = segments.find((s) => s.end > start) ?? segments.at(-1);
  if (!near) return null;
  const point = { segmentId: near.id, codeUnit: 0 };
  return { anchor: point, focus: point };
}

/**
 * 本文のキャレットを消さない（テキストエディターと同じく、ボタンやメニューを使っても残る）。
 *
 * - ボタンを押しても、フォーカスを本文から移さない。
 * - マウスで選択欄・つまみを変えたら、本文へ戻す。
 * - ダイアログを閉じた・部品が消えた・余白を押したなどでフォーカスがどこにも無くなったら、
 *   最後の選択を画面を動かさずに戻す。編集できない間（再認識中など）は、できるようになってから戻す。
 */
export function useCaretKeeper({
  bodyRef,
  document: doc,
  holding,
  restore,
}: {
  bodyRef: RefObject<HTMLElement | null>;
  document: DocumentView | null;
  /** 文書の操作の結果を待っている（終わったら操作がキャレットを置く）。 */
  holding: RefObject<boolean>;
  restore: (selection: BodySelection) => void;
}) {
  const latest = useRef({ doc, restore });
  latest.current = { doc, restore };

  useEffect(() => {
    const page = window.document;
    let last: { selection: BodySelection; start: number } | null = null;
    let pointerDown = false;
    let byPointer = false;
    let timer = 0;

    const bring = () => {
      if (!last || holding.current || page.querySelector(POPUPS)) return;
      const selection = survivingSelection(
        last.selection,
        last.start,
        latest.current.doc?.segments ?? [],
      );
      if (selection) latest.current.restore(selection);
    };
    const check = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        if (pointerDown || page.activeElement !== page.body) return;
        // 本文でない所の文字を選んでいる間は、選択を消さない。
        const now = page.getSelection();
        if (now && !now.isCollapsed && !hostOf(now.focusNode)) return;
        bring();
      }, 0);
    };

    const onSelection = () => {
      if (!bodyRef.current?.contains(page.activeElement)) return;
      const selection = selectionPoints();
      const segment =
        selection && latest.current.doc?.segments.find((s) => s.id === selection.focus.segmentId);
      if (selection && segment) last = { selection, start: segment.start };
    };
    const onMouseDown = (event: MouseEvent) => {
      const { target } = event;
      if (!(target instanceof Element) || !bodyRef.current?.contains(page.activeElement)) return;
      if (target.closest(FIELDS) || target.closest(POPUPS)) return;
      if (target.closest(CONTROLS)) event.preventDefault();
    };
    const onPointerDown = () => {
      pointerDown = true;
      byPointer = true;
    };
    const onPointerUp = () => {
      pointerDown = false;
      check();
    };
    const onKeyDown = () => {
      byPointer = false;
    };
    const onChange = (event: Event) => {
      const { target } = event;
      if (!byPointer || !(target instanceof HTMLElement) || target.closest(POPUPS)) return;
      const picks =
        target instanceof HTMLSelectElement ||
        (target instanceof HTMLInputElement && /^(range|checkbox|radio)$/.test(target.type));
      if (picks) window.setTimeout(bring, 0);
    };

    // フォーカスのある要素が消えたことは、イベントでは分からない。
    const removed = new MutationObserver(() => {
      if (page.activeElement === page.body) check();
    });
    removed.observe(page.body, { childList: true, subtree: true });
    page.addEventListener("selectionchange", onSelection);
    page.addEventListener("mousedown", onMouseDown, true);
    page.addEventListener("pointerdown", onPointerDown, true);
    page.addEventListener("pointerup", onPointerUp, true);
    page.addEventListener("pointercancel", onPointerUp, true);
    page.addEventListener("keydown", onKeyDown, true);
    page.addEventListener("focusout", check);
    page.addEventListener("change", onChange);
    return () => {
      window.clearTimeout(timer);
      removed.disconnect();
      page.removeEventListener("selectionchange", onSelection);
      page.removeEventListener("mousedown", onMouseDown, true);
      page.removeEventListener("pointerdown", onPointerDown, true);
      page.removeEventListener("pointerup", onPointerUp, true);
      page.removeEventListener("pointercancel", onPointerUp, true);
      page.removeEventListener("keydown", onKeyDown, true);
      page.removeEventListener("focusout", check);
      page.removeEventListener("change", onChange);
    };
  }, [bodyRef, holding]);
}
