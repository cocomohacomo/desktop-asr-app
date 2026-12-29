import { createContext, useContext, useEffect, useState } from "react";
import type { WindowFrame } from "../backend/Backend.ts";

/** タイトルバーを画面が描くウィンドウ。OS の枠があるとき（ブラウザなど）は null。 */
export const WindowFrameContext = createContext<WindowFrame | null>(null);

/** 主のウィンドウを最大化しているか。 */
export function useMaximized(): boolean {
  const frame = useContext(WindowFrameContext);
  const [maximized, setMaximized] = useState(false);
  useEffect(() => frame?.onMaximized(setMaximized), [frame]);
  return maximized;
}

/** 押すと何かをする所・文字を選ぶ所。ここではウィンドウを動かさない。 */
const HANDLED =
  'button, a, input, select, textarea, label, [contenteditable="true"], [role="dialog"], [role="alertdialog"], [data-nontext]';

/** 上の段（`data-titlebar`）の、操作の無い所か。重ねた確認の後ろの幕の上でも、上の段の高さなら動かせる。 */
export function onTitlebar(target: Element, y: number, titlebarBottom: number): boolean {
  return y < titlebarBottom && target.closest(HANDLED) === null;
}

/** 上の段をつかむとウィンドウを動かし、2 回続けて押すと最大化・元に戻す。 */
export function useWindowFrame(frame: WindowFrame | null | undefined) {
  useEffect(() => {
    if (!frame) return undefined;
    window.document.documentElement.dataset.windowFrame = frame.system;
    const onMouseDown = (event: MouseEvent) => {
      if (event.button !== 0 || !(event.target instanceof Element)) return;
      const bar = window.document.querySelector("[data-titlebar]");
      if (!bar || !onTitlebar(event.target, event.clientY, bar.getBoundingClientRect().bottom)) return;
      // 本文のカーソルを残す。名前の欄などに打っている途中なら、いつもどおり確定させる。
      if (!(window.document.activeElement instanceof HTMLInputElement)) event.preventDefault();
      if (event.detail === 2) frame.toggleMaximize();
      else if (event.detail === 1) frame.drag();
    };
    window.addEventListener("mousedown", onMouseDown);
    return () => {
      window.removeEventListener("mousedown", onMouseDown);
      delete window.document.documentElement.dataset.windowFrame;
    };
  }, [frame]);
}
