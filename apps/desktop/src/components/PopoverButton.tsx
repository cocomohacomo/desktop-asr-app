import type { LucideIcon } from "lucide-react";
import { useEffect, useLayoutEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { isTab } from "../app/keyboardShortcuts.ts";
import { IconButton, type IconButtonProps } from "./IconButton.tsx";
import styles from "./PopoverButton.module.css";

export interface MenuItem {
  key: string;
  label: string;
  /** 項目の下に出す短い説明。 */
  note?: string;
  /** 載せたときの説明。 */
  tip?: string;
  /** 右に出す値（A・B の時刻など）かキー。 */
  hint?: string;
  icon?: LucideIcon;
  /** 選択肢なら、今それを選んでいるか。 */
  checked?: boolean;
  disabled?: boolean;
  /** この項目の前に区切りの線を引く。 */
  divided?: boolean;
  /** 押しても閉じない（A・B を続けて置くなど）。 */
  stay?: boolean;
  onSelect: () => void;
}

export interface PopoverButtonProps extends Omit<IconButtonProps, "onClick" | "children"> {
  /** 開いたときの中身。`close` で閉じ、ボタンへフォーカスを戻す。 */
  children: (close: () => void) => ReactNode;
  /** 面を出す側。画面の下のバーでは上に出す。 */
  side?: "below" | "above";
  /** 開く直前に呼ぶ。 */
  onOpen?: () => void;
}

/**
 * 押すと下か上に小さな面を開くボタン。
 * 外を押す・Esc・幅が変わると閉じる。
 */
export function PopoverButton({ children, side = "below", onOpen, ...button }: PopoverButtonProps) {
  const [open, setOpen] = useState(false);
  const anchorRef = useRef<HTMLSpanElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);

  const close = () => {
    setOpen(false);
    anchorRef.current?.querySelector("button")?.focus({ preventScroll: true });
  };

  useLayoutEffect(() => {
    const panel = panelRef.current;
    const anchor = anchorRef.current;
    if (!open || !panel || !anchor) return;
    const at = anchor.getBoundingClientRect();
    const left = Math.min(at.left, window.innerWidth - panel.offsetWidth - 8);
    panel.style.left = `${Math.max(8, left)}px`;
    const below = window.innerHeight - at.bottom;
    // 上に出すときは、タイトルバーの窓のボタンに重ねない。
    if (side === "above" || (below < 240 && at.top > below)) {
      panel.style.bottom = `${window.innerHeight - at.top + 4}px`;
      panel.style.maxHeight = `${Math.max(120, at.top - 64)}px`;
    } else {
      panel.style.top = `${at.bottom + 4}px`;
      panel.style.maxHeight = `${Math.max(120, window.innerHeight - at.bottom - 16)}px`;
    }
    const first =
      panel.querySelector<HTMLElement>('[aria-checked="true"]:not(:disabled)') ??
      panel.querySelector<HTMLElement>("button:not(:disabled), input:not(:disabled)");
    first?.focus({ preventScroll: true });
    first?.scrollIntoView({ block: "center" });
  }, [open, side]);

  useEffect(() => {
    if (!open) return;
    const outside = (event: PointerEvent) => {
      const target = event.target as Node;
      if (panelRef.current?.contains(target) || anchorRef.current?.contains(target)) return;
      setOpen(false);
    };
    const shut = () => setOpen(false);
    window.addEventListener("pointerdown", outside, true);
    window.addEventListener("resize", shut);
    return () => {
      window.removeEventListener("pointerdown", outside, true);
      window.removeEventListener("resize", shut);
    };
  }, [open]);

  return (
    <span ref={anchorRef} className={styles.anchor}>
      <IconButton
        {...button}
        aria-haspopup="true"
        aria-expanded={open}
        onClick={() => {
          if (!open) onOpen?.();
          setOpen(!open);
        }}
      />
      {open &&
        createPortal(
          <div
            ref={panelRef}
            className={styles.panel}
            role="group"
            aria-label={button.label}
            data-nontext=""
            data-popover=""
            onKeyDown={(event) => {
              if (event.key === "Escape" && !event.nativeEvent.isComposing) {
                event.preventDefault();
                event.stopPropagation();
                close();
              }
              // ボタンへ戻してから閉じる（フォーカスのある項目ごと消えると、Tab の行き先が分からなくなる）。
              if (isTab(event.nativeEvent)) close();
            }}
          >
            {children(close)}
          </div>,
          document.body,
        )}
    </span>
  );
}

/** 上下キーで選べる項目の一覧。 */
export function MenuItems({ items, close }: { items: readonly MenuItem[]; close: () => void }) {
  return (
    <div
      role="menu"
      className={styles.menu}
      onKeyDown={(event) => {
        const step = event.key === "ArrowDown" ? 1 : event.key === "ArrowUp" ? -1 : 0;
        if (step === 0) return;
        event.preventDefault();
        event.stopPropagation();
        const all = [...event.currentTarget.querySelectorAll<HTMLElement>("button:not(:disabled)")];
        const at = all.indexOf(document.activeElement as HTMLElement);
        all[(at + step + all.length) % all.length]?.focus();
      }}
    >
      {items.map((item) => {
        const Icon = item.icon;
        return (
          <button
            key={item.key}
            type="button"
            role={item.checked === undefined ? "menuitem" : "menuitemradio"}
            aria-checked={item.checked}
            className={`${styles.item} ${item.divided ? styles.divided : ""}`}
            disabled={item.disabled}
            title={item.tip}
            onClick={() => {
              if (!item.stay) close();
              item.onSelect();
            }}
          >
            {item.checked !== undefined && (
              <span className={styles.check} aria-hidden="true">
                {item.checked ? "✓" : ""}
              </span>
            )}
            {Icon && <Icon size={16} aria-hidden="true" />}
            <span className={styles.body}>
              {item.label}
              {item.note && <span className={styles.note}>{item.note}</span>}
            </span>
            {item.hint && <span className={styles.hint}>{item.hint}</span>}
          </button>
        );
      })}
    </div>
  );
}
