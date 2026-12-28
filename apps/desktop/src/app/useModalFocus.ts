import { useEffect } from "react";

const MODAL = '[aria-modal="true"]';

/** いちばん手前に開いているモーダル。無ければ null。 */
export function openModal(page: Document = window.document): HTMLElement | null {
  return [...page.querySelectorAll<HTMLElement>(MODAL)].at(-1) ?? null;
}

/**
 * モーダルの外側や説明文を押してもフォーカスをモーダルに残す。
 * フォーカスがどこにも無くなると、Esc で閉じられず、キーが後ろの本文に届いてしまう。
 */
export function useModalFocus() {
  useEffect(() => {
    const page = window.document;
    let timer = 0;
    const check = () => {
      window.clearTimeout(timer);
      timer = window.setTimeout(() => {
        const modal = openModal(page);
        if (!modal || page.activeElement !== page.body) return;
        if (!modal.hasAttribute("tabindex")) modal.tabIndex = -1;
        // 枠は受け皿なので、フォーカスの輪は出さない。
        modal.style.outline = "none";
        modal.focus({ preventScroll: true });
      }, 0);
    };
    page.addEventListener("focusout", check);
    page.addEventListener("pointerup", check, true);
    return () => {
      window.clearTimeout(timer);
      page.removeEventListener("focusout", check);
      page.removeEventListener("pointerup", check, true);
    };
  }, []);
}
