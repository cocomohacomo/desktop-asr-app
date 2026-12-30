import { t } from "../locales/index.ts";
import { Copy, Minus, Square, X } from "lucide-react";
import { useContext, useEffect } from "react";
import { useMaximized, WindowFrameContext } from "../app/windowFrame.ts";
import styles from "./WindowControls.module.css";

/** 画面が描くタイトルバーの右端: 最小化・最大化・閉じる。OS の枠があるときは出さない。 */
export function WindowControls() {
  const frame = useContext(WindowFrameContext);
  const maximized = useMaximized();
  useEffect(() => {
    if (!frame) return undefined;
    // 最大化しているあいだは、窓の縁の線を消す。
    window.document.documentElement.toggleAttribute("data-maximized", maximized);
    return () => window.document.documentElement.removeAttribute("data-maximized");
  }, [frame, maximized]);
  if (!frame) return null;
  const button = (label: string, Icon: typeof X, size: number, run: () => void, close = false) => (
    <button
      type="button"
      className={`${styles.button} ${close ? styles.close : ""}`}
      aria-label={label}
      title={label}
      // OS のボタンと同じく Tab では止まらず、本文のカーソルも奪わない（キーは Alt+F4 など）。
      tabIndex={-1}
      onMouseDown={(event) => event.preventDefault()}
      onClick={run}
    >
      <Icon size={size} strokeWidth={1.5} aria-hidden />
    </button>
  );
  return (
    <div className={styles.controls} role="group" aria-label={t("windowControls.ariaLabel")}>
      {button(t("windowControls.minimize"), Minus, 16, frame.minimize)}
      {maximized
        ? button(t("windowControls.restore"), Copy, 14, frame.toggleMaximize)
        : button(t("windowControls.maximize"), Square, 13, frame.toggleMaximize)}
      {button(t("common.close"), X, 18, frame.close, true)}
    </div>
  );
}
