import { useEffect, useRef, type RefObject } from "react";
import { hostOf } from "./bodyCaret.ts";
import type { BodySelection } from "./documentSelection.ts";

/** 開いている間は、本文へフォーカスを戻さないもの。 */
export const POPUPS =
  '[role="dialog"], [role="alertdialog"], [role="menu"], [role="listbox"], dialog';

/** 押しても文字を打つ所にならない部品。 */
const CONTROLS =
  'button, label, [role="button"], [role="radio"], [role="switch"], [role="tab"], a, summary';
const FIELDS = 'input, textarea, select, [contenteditable="true"], [data-timeline-cursor], [data-timeline-edge]';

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
  holding,
  lastSelection,
  carry,
  restore,
}: {
  bodyRef: RefObject<HTMLElement | null>;
  /** 文書の操作の結果を待っている（終わったら操作がキャレットを置く）。 */
  holding: RefObject<boolean>;
  /** 本文で最後に選んでいた所。 */
  lastSelection: RefObject<BodySelection | null>;
  /** 発話が差し替わっていたら、同じ文字の所にする。 */
  carry: (selection: BodySelection) => BodySelection | null;
  restore: (selection: BodySelection) => void;
}) {
  const latest = useRef({ carry, restore });
  latest.current = { carry, restore };

  useEffect(() => {
    const page = window.document;
    let pointerDown = false;
    let byPointer = false;
    let timer = 0;

    const bring = () => {
      // タイムライン編集の間は、本文でなくタイムラインのカーソルへ戻す。
      const cursor = page.querySelector<HTMLElement>("[data-timeline-cursor]");
      if (cursor) {
        if (!page.querySelector(POPUPS)) cursor.focus({ preventScroll: true });
        return;
      }
      const last = lastSelection.current;
      if (!last || holding.current || page.querySelector(POPUPS)) return;
      const selection = latest.current.carry(last);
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

    const onMouseDown = (event: MouseEvent) => {
      const { target } = event;
      if (!(target instanceof Element)) return;
      const active = page.activeElement;
      if (!bodyRef.current?.contains(active) && !active?.closest("[data-timeline-cursor]")) return;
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
      page.removeEventListener("mousedown", onMouseDown, true);
      page.removeEventListener("pointerdown", onPointerDown, true);
      page.removeEventListener("pointerup", onPointerUp, true);
      page.removeEventListener("pointercancel", onPointerUp, true);
      page.removeEventListener("keydown", onKeyDown, true);
      page.removeEventListener("focusout", check);
      page.removeEventListener("change", onChange);
    };
  }, [bodyRef, holding, lastSelection]);
}
