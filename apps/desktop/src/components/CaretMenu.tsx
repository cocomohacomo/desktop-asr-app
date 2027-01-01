import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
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
 * Esc・外側のクリックで閉じる。画面からはみ出す分は内側へ寄せる。
 */
export function CaretMenu({ x, y, label, onClose, children }: CaretMenuProps) {
  const ref = useRef<HTMLDivElement>(null);
  const [place, setPlace] = useState({ left: x, top: y + 4 });
  const closeRef = useRef(onClose);
  closeRef.current = onClose;

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return undefined;
    const rect = el.getBoundingClientRect();
    const left = Math.max(8, Math.min(x, window.innerWidth - rect.width - 8));
    const below = y + 4;
    const top =
      below + rect.height > window.innerHeight - 8
        ? Math.max(8, y - rect.height - 24)
        : below;
    setPlace({ left, top });
    // 絞り込みで一覧が伸びて下へはみ出したら、その分だけ上へ寄せる。
    const observer = new ResizeObserver(() => {
      const over = el.getBoundingClientRect().bottom - (window.innerHeight - 8);
      if (over > 0) setPlace((was) => ({ ...was, top: Math.max(8, was.top - over) }));
    });
    observer.observe(el);
    return () => observer.disconnect();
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
      if (event.key !== "Escape" || event.defaultPrevented) return;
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

  return (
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
    </div>
  );
}
