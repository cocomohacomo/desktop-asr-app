import { useEffect, useRef, type ReactNode } from "react";
import styles from "./SettingsPanel.module.css";

/**
 * 右上の歯車から開く設定のパネル（認識設定・エンジンの状態・表示）。
 * 本文の上に重ねて出し、外を押す・Esc で閉じる。
 */
export function SettingsPanel({
  onClose,
  children,
}: {
  onClose: () => void;
  children: ReactNode;
}) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape" && !event.defaultPrevented) onClose();
    };
    window.addEventListener("keydown", onKey);
    ref.current?.focus();
    return () => window.removeEventListener("keydown", onKey);
  }, [onClose]);
  return (
    <>
      <div className={styles.backdrop} onClick={onClose} aria-hidden="true" />
      <div
        ref={ref}
        className={styles.panel}
        role="dialog"
        aria-label="設定"
        tabIndex={-1}
      >
        {children}
      </div>
    </>
  );
}
