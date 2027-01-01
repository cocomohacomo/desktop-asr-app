import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { menuPlace } from "../app/menuPlace.ts";
import styles from "./CaretMenu.module.css";

export interface CaretMenuProps {
  /** 出す位置（画面の座標、キャレットの下端）。 */
  x: number;
  y: number;
  label: string;
  onClose: () => void;
  children: ReactNode;
}

/**
 * キャレットの位置に出す小さなメニュー（Ctrl+Space のコマンドメニュー, v3.0 §5）。
 * Esc・外側のクリックで閉じる。下に入らなければ上へ、どちらにも入らなければ窓の中へ寄せる。
 * 開いた所の列が切り抜き・位置の基準にならないように、`body` の直下に描く。
 */
export function CaretMenu({ x, y, label, onClose, children }: CaretMenuProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState({ left: x, top: y + 4 });
  const closeRef = useRef(onClose);
  closeRef.current = onClose;

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return undefined;
    const fit = () =>
      setPlace((was) => {
        const next = menuPlace({ x, y }, { width: el.offsetWidth, height: el.offsetHeight }, {
          width: window.innerWidth,
          height: window.innerHeight,
        });
        return next.left === was.left && next.top === was.top ? was : next;
      });
    fit();
    // 絞り込みで高さが変わった・窓の大きさが変わったら、置き直す。
    const observer = new ResizeObserver(fit);
    observer.observe(el);
    window.addEventListener("resize", fit);
    return () => {
      observer.disconnect();
      window.removeEventListener("resize", fit);
    };
  }, [x, y]);

  useEffect(() => {
    const el = ref.current;
    const first =
      el?.querySelector<HTMLElement>("[data-autofocus]") ??
      el?.querySelector<HTMLElement>(
        "input, button:not([disabled]), select, [tabindex='0']",
      );
    first?.focus();
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== "Escape" || event.defaultPrevented || event.isComposing) return;
      event.preventDefault();
      closeRef.current();
    };
    const onDown = (event: MouseEvent) => {
      if (el && event.target instanceof Node && el.contains(event.target)) return;
      closeRef.current();
    };
    window.addEventListener("keydown", onKey);
    window.addEventListener("mousedown", onDown, true);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener("mousedown", onDown, true);
    };
  }, []);

  return createPortal(
    <div
      ref={ref}
      className={styles.menu}
      data-shortcut-context="menu"
      role="dialog"
      aria-label={label}
      style={{ left: place.left, top: place.top }}
    >
      <div className={styles.title}>{label}</div>
      {children}
    </div>,
    window.document.body,
  );
}
