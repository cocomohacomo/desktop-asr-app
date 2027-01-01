import { useEffect, useRef, type ReactNode } from "react";
import { nextTrapIndex } from "../app/focusTrap.ts";
import { isTab } from "../app/keyboardShortcuts.ts";
import styles from "./SettingsPanel.module.css";
import { tr } from "../i18n.ts";

const FOCUSABLE =
  'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/**
 * 上部の「設定」から開くパネル（認識・話者と辞書・エンジン・表示）。
 * 本文の上に重ねて出し、外を押す・Esc で閉じる。開いている間は Tab をパネルの中で回し、
 * 閉じたら開く前にフォーカスがあったところ（設定のボタン）へ戻す（R7）。
 */
export function SettingsPanel({
  onClose,
  label = tr("common.settings"),
  children,
}: {
  onClose: () => void;
  /** ダイアログの名前。 */
  label?: string;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  // 親の再描画のたびに作り直される onClose で、フォーカスを奪い直さない。
  const closeRef = useRef(onClose);
  closeRef.current = onClose;
  useEffect(() => {
    const opener =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented && !event.isComposing) {
        closeRef.current();
      }
      if (!isTab(event) || !ref.current) return;
      const items = [
        ...ref.current.querySelectorAll<HTMLElement>(FOCUSABLE),
      ].filter((el) => el.offsetParent !== null);
      const next = nextTrapIndex(
        items.indexOf(document.activeElement as HTMLElement),
        items.length,
        event.shiftKey,
      );
      if (next == null) return;
      event.preventDefault();
      items[next]?.focus();
    };
    window.addEventListener("keydown", onKey);
    (ref.current?.querySelector<HTMLElement>("[data-autofocus]") ?? ref.current)?.focus();
    return () => {
      window.removeEventListener("keydown", onKey);
      opener?.focus?.();
    };
  }, []);
  return (
    <>
      <div className={styles.backdrop} onClick={onClose} aria-hidden="true" />
      <div
        ref={ref}
        className={styles.panel}
        role="dialog"
        aria-modal="true"
        aria-label={label}
        tabIndex={-1}
      >
        {children}
      </div>
    </>
  );
}
