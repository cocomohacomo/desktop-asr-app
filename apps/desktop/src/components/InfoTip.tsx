import { CircleAlert, Info } from "lucide-react";
import {
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
} from "react";
import type React from "react";
import styles from "./InfoTip.module.css";

export interface InfoTipProps {
  /** 読み上げ・ツールチップの名前（例「認識モードの説明」）。 */
  label: string;
  /** `warn` は注意（橙のアイコン）。 */
  tone?: "info" | "warn";
  children: ReactNode;
}

const WIDTH = 280;

/** マウスを乗せてから出すまで・離れてから消すまでの間（ms）。 */
const HOVER_OPEN_MS = 150;
const HOVER_CLOSE_MS = 120;

/**
 * 説明書きをアイコンにしまう。設定の画面を説明文で埋めない。
 * マウスを乗せると吹き出しで出し、離れると消す（吹き出しの上に移っても消えない）。
 * 押すと出したままにする（キーボード・タッチもこちら）。外を押す・Esc・スクロールで閉じる。
 * 吹き出しは画面に固定して置くので、スクロールする欄の端で切れない。
 */
export function InfoTip({ label, tone = "info", children }: InfoTipProps) {
  const [open, setOpen] = useState(false);
  /** 押して出したか（マウスが離れても消さない）。 */
  const pinned = useRef(false);
  const hoverTimer = useRef(0);
  const clearHover = () => {
    window.clearTimeout(hoverTimer.current);
    hoverTimer.current = 0;
  };
  const hoverIn = (event: React.PointerEvent) => {
    if (event.pointerType !== "mouse") return;
    clearHover();
    if (open) return;
    hoverTimer.current = window.setTimeout(() => setOpen(true), HOVER_OPEN_MS);
  };
  const hoverOut = (event: React.PointerEvent) => {
    if (event.pointerType !== "mouse") return;
    clearHover();
    if (pinned.current) return;
    hoverTimer.current = window.setTimeout(() => setOpen(false), HOVER_CLOSE_MS);
  };
  useEffect(() => clearHover, []);
  useEffect(() => {
    if (!open) pinned.current = false;
  }, [open]);
  const [place, setPlace] = useState<{ left: number; top: number } | null>(
    null,
  );
  const buttonRef = useRef<HTMLButtonElement>(null);
  const bubbleRef = useRef<HTMLDivElement>(null);
  const id = useId();

  useLayoutEffect(() => {
    if (!open || !buttonRef.current) return;
    const rect = buttonRef.current.getBoundingClientRect();
    const width = Math.min(WIDTH, window.innerWidth - 16);
    const left = Math.max(
      8,
      Math.min(rect.left - 12, window.innerWidth - width - 8),
    );
    setPlace({ left, top: rect.bottom + 6 });
  }, [open]);

  useEffect(() => {
    if (!open) return undefined;
    const close = () => setOpen(false);
    const onDown = (event: PointerEvent) => {
      const target = event.target as Node;
      if (
        !buttonRef.current?.contains(target) &&
        !bubbleRef.current?.contains(target)
      ) {
        close();
      }
    };
    const onKey = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.stopPropagation();
        close();
        buttonRef.current?.focus();
      }
    };
    document.addEventListener("pointerdown", onDown, true);
    document.addEventListener("keydown", onKey, true);
    window.addEventListener("scroll", close, true);
    window.addEventListener("resize", close);
    return () => {
      document.removeEventListener("pointerdown", onDown, true);
      document.removeEventListener("keydown", onKey, true);
      window.removeEventListener("scroll", close, true);
      window.removeEventListener("resize", close);
    };
  }, [open]);

  const Icon = tone === "warn" ? CircleAlert : Info;
  return (
    <>
      <button
        ref={buttonRef}
        type="button"
        className={`${styles.button} ${tone === "warn" ? styles.warn : ""}`}
        aria-label={label}
        title={label}
        aria-expanded={open}
        aria-controls={open ? id : undefined}
        onPointerEnter={hoverIn}
        onPointerLeave={hoverOut}
        onClick={() => {
          clearHover();
          // マウスで出ているだけなら押して固定する。固定していれば閉じる。
          if (open && !pinned.current) {
            pinned.current = true;
            return;
          }
          pinned.current = !open;
          setOpen(!open);
        }}
      >
        <Icon size={14} aria-hidden="true" />
      </button>
      {open && (
        <div
          ref={bubbleRef}
          id={id}
          role="note"
          className={styles.bubble}
          onPointerEnter={hoverIn}
          onPointerLeave={hoverOut}
          style={
            place
              ? {
                  left: place.left,
                  top: place.top,
                  width: Math.min(WIDTH, window.innerWidth - 16),
                }
              : { visibility: "hidden" }
          }
        >
          {children}
        </div>
      )}
    </>
  );
}
