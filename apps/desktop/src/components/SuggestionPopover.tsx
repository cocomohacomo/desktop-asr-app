import { t } from "../locales/index.ts";
import type { SegmentView, SuggestionView } from "@desktop-asr/contract";
import { useEffect, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { SuggestionUi } from "./paintTextRuns.ts";
import styles from "./Transcript.module.css";

const SUGGESTION_KIND: Record<SuggestionView["kind"], string> = {
  normalized: t("common.textNormalization"),
  correction: t("suggestionPopover.suggestionKindCorrection"),
  homophone: t("suggestionPopover.suggestionKindHomophone"),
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

/** 候補の行（採用・取り下げ）。 */
export function SuggestionRows({
  suggestions,
  disabledReason,
  onApply,
  onDismiss,
}: {
  suggestions: readonly SuggestionView[];
  /** 採用も取り下げもできない理由。 */
  disabledReason: string | undefined;
  onApply: (suggestionId: string) => void;
  onDismiss: (suggestionId: string) => void;
}) {
  const disabled = disabledReason !== undefined;
  return suggestions.map((suggestion) => (
    <span key={suggestion.id} className={styles.suggestionRow} title={disabledReason}>
      <button
        type="button"
        className={styles.suggestionChoice}
        disabled={disabled}
        onClick={() => onApply(suggestion.id)}
      >
        <span className={styles.suggestionKind}>{SUGGESTION_KIND[suggestion.kind]}</span>
        {suggestion.replacement}
      </button>
      <button
        type="button"
        className={styles.suggestionDismiss}
        disabled={disabled}
        aria-label={t("suggestionPopover.suggestionRowsAriaLabel", { suggestionKind: SUGGESTION_KIND[suggestion.kind] })}
        onClick={() => onDismiss(suggestion.id)}
      >
        {t("suggestionPopover.suggestionRows")}
      </button>
    </span>
  ));
}

/** 候補の小窓。 */
export function SuggestionPopover({
  popover,
  segments,
  silentGone,
  readOnly,
  onApply,
  onDismiss,
}: {
  popover: SuggestionPopoverState;
  segments: readonly SegmentView[];
  /** もう無いと分かった候補。 */
  silentGone: ReadonlySet<string>;
  readOnly: boolean;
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
      aria-label={t("suggestionPopover.ariaLabel")}
      style={{ top: popover.open.top, left: popover.open.left }}
      onMouseEnter={() => popover.cancelHide()}
      onMouseLeave={() => popover.hide()}
    >
      <SuggestionRows
        suggestions={suggestions}
        disabledReason={
          readOnly
            ? t("common.notEditableNow")
            : segment.locked
              ? t("suggestionPopover.disabledReason")
              : undefined
        }
        onApply={(id) => onApply(segment.id, id)}
        onDismiss={(id) => onDismiss(segment.id, id)}
      />
    </div>,
    window.document.body,
  );
}
