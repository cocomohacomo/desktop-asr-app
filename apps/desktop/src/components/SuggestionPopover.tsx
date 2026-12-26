import type { SegmentView, SuggestionView } from "@desktop-asr/contract";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { SuggestionUi } from "./paintTextRuns.ts";
import styles from "./Transcript.module.css";

const SUGGESTION_KIND: Record<SuggestionView["kind"], string> = {
  normalized: "正文化",
  correction: "補正",
  homophone: "同音異義",
};

export interface SuggestionPopoverState {
  /** 開いている発話と、小窓の位置。 */
  open: { segmentId: string; top: number; left: number } | null;
  /** 本文の候補の印から呼ぶ処理（変わらない）。 */
  ui: SuggestionUi;
  hide: () => void;
  cancelHide: () => void;
  close: () => void;
}

/** 候補の小窓の開け閉め（印から離れても、少しの間は残す）。 */
export function useSuggestionPopover(): SuggestionPopoverState {
  const [open, setOpen] = useState<{
    segmentId: string;
    top: number;
    left: number;
  } | null>(null);
  const hideTimer = useRef<number | null>(null);
  const cancelHide = () => {
    if (hideTimer.current !== null) {
      window.clearTimeout(hideTimer.current);
      hideTimer.current = null;
    }
  };
  const show = (segmentId: string, element: HTMLElement) => {
    cancelHide();
    const rect = element.getBoundingClientRect();
    const width = 220;
    const left = Math.max(
      8,
      Math.min(rect.left, window.innerWidth - width - 8),
    );
    const estimated = 80;
    const below = rect.bottom + 4;
    const top =
      below + estimated > window.innerHeight && rect.top > estimated
        ? Math.max(8, rect.top - estimated)
        : below;
    setOpen({ segmentId, top, left });
  };
  const hide = () => {
    cancelHide();
    hideTimer.current = window.setTimeout(() => {
      setOpen(null);
    }, 160);
  };
  const [ui] = useState<SuggestionUi>(() => ({ show, hide }));
  useEffect(() => {
    if (!open) return;
    const close = () => setOpen(null);
    window.addEventListener("scroll", close, true);
    window.addEventListener("resize", close);
    return () => {
      window.removeEventListener("scroll", close, true);
      window.removeEventListener("resize", close);
    };
  }, [open]);

  return { open, ui, hide, cancelHide, close: () => setOpen(null) };
}

/** 候補の小窓（採用・取り下げ）。 */
export function SuggestionPopover({
  popover,
  segments,
  silentGone,
  onApply,
  onDismiss,
}: {
  popover: SuggestionPopoverState;
  segments: readonly SegmentView[];
  /** もう無いと分かった候補。 */
  silentGone: ReadonlySet<string>;
  onApply: (segmentId: string, suggestionId: string) => void;
  onDismiss: (segmentId: string, suggestionId: string) => void;
}) {
  const segment = segments.find((s) => s.id === popover.open?.segmentId);
  const suggestions = segment?.suggestions.filter((item) => !silentGone.has(item.id)) ?? [];
  if (!popover.open || !segment || suggestions.length === 0) return null;
  return createPortal(
    <div
      className={styles.suggestionPopover}
      role="group"
      aria-label="候補"
      style={{ top: popover.open.top, left: popover.open.left }}
      onMouseEnter={() => popover.cancelHide()}
      onMouseLeave={() => popover.hide()}
    >
      {suggestions.map((suggestion) => (
        <span key={suggestion.id} className={styles.suggestionRow}>
          <button
            type="button"
            className={styles.suggestionChoice}
            disabled={segment.locked}
            onClick={() => onApply(segment.id, suggestion.id)}
          >
            <span className={styles.suggestionKind}>
              {SUGGESTION_KIND[suggestion.kind]}
            </span>
            {suggestion.replacement}
          </button>
          <button
            type="button"
            className={styles.suggestionDismiss}
            disabled={segment.locked}
            aria-label={`${SUGGESTION_KIND[suggestion.kind]}を取り下げ`}
            onClick={() => onDismiss(segment.id, suggestion.id)}
          >
            取り下げ
          </button>
        </span>
      ))}
    </div>,
    window.document.body,
  );
}
