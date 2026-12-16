import { ChevronDown, ChevronUp, X } from "lucide-react";
import { useEffect, type RefObject } from "react";
import { domPointIn, SEGMENT_TEXT_ATTR } from "../app/documentSelection.ts";
import type { TextMatch } from "../app/findInText.ts";
import { IconButton } from "./IconButton.tsx";
import styles from "./FindBar.module.css";

export interface FindBarProps {
  query: string;
  matches: readonly TextMatch[];
  /** いまの一致（無ければ -1）。 */
  index: number;
  inputRef: RefObject<HTMLInputElement | null>;
  onQuery: (query: string) => void;
  onStep: (direction: 1 | -1) => void;
  /** 閉じる。`select` なら、いまの一致を本文で選んだ状態にする。 */
  onClose: (select: boolean) => void;
}

/** 本文要素の中の一致の Range。 */
export function matchRange(match: TextMatch): Range | null {
  const host = window.document.querySelector(
    `[${SEGMENT_TEXT_ATTR}="${CSS.escape(match.segmentId)}"]`,
  );
  if (!host) return null;
  const start = domPointIn(host, match.from);
  const end = domPointIn(host, match.to);
  const range = window.document.createRange();
  range.setStart(start.node, start.offset);
  range.setEnd(end.node, end.offset);
  return range;
}

type HighlightRegistry = Map<string, unknown> & {
  set(name: string, value: unknown): void;
  delete(name: string): boolean;
};
type HighlightCtor = new (...ranges: Range[]) => unknown;

function registry(): { highlights: HighlightRegistry; Highlight: HighlightCtor } | null {
  const css = (globalThis as { CSS?: { highlights?: HighlightRegistry } }).CSS;
  const Highlight = (globalThis as { Highlight?: HighlightCtor }).Highlight;
  if (!css?.highlights || !Highlight) return null;
  return { highlights: css.highlights, Highlight };
}

/** 表示する一致の数の上限（Highlight に渡す Range）。 */
const MAX_HIGHLIGHTS = 2000;

/**
 * 本文内の検索バー（v3.0 §5.6）。Enter / F3 で次、Shift+Enter / Shift+F3 で前、Esc で閉じて一致を選ぶ。
 * 一致は CSS Custom Highlight で塗る（本文の DOM は変えない）。
 */
export function FindBar({
  query,
  matches,
  index,
  inputRef,
  onQuery,
  onStep,
  onClose,
}: FindBarProps) {
  useEffect(() => {
    const reg = registry();
    if (!reg) return;
    const all: Range[] = [];
    for (const match of matches.slice(0, MAX_HIGHLIGHTS)) {
      const range = matchRange(match);
      if (range) all.push(range);
    }
    reg.highlights.set("find-all", new reg.Highlight(...all));
    const current = index >= 0 ? matches[index] : undefined;
    const range = current ? matchRange(current) : null;
    if (range) reg.highlights.set("find-current", new reg.Highlight(range));
    else reg.highlights.delete("find-current");
    return () => {
      reg.highlights.delete("find-all");
      reg.highlights.delete("find-current");
    };
  }, [matches, index]);

  return (
    <div
      className={styles.bar}
      role="search"
      aria-label="本文内を検索"
      data-shortcut-context="find"
    >
      <input
        ref={inputRef}
        className={styles.input}
        value={query}
        placeholder="本文内を検索"
        aria-label="検索する文字"
        onChange={(event) => onQuery(event.target.value)}
        onKeyDown={(event) => {
          if (event.nativeEvent.isComposing) return;
          if (event.key === "Enter") {
            event.preventDefault();
            onStep(event.shiftKey ? -1 : 1);
          } else if (event.key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            onClose(true);
          }
        }}
      />
      <span className={styles.count} aria-live="polite">
        {query === ""
          ? ""
          : matches.length === 0
            ? "なし"
            : `${index >= 0 ? index + 1 : "-"} / ${matches.length}`}
      </span>
      <IconButton
        icon={ChevronUp}
        label="前を検索（Shift+F3）"
        disabled={matches.length === 0}
        onClick={() => onStep(-1)}
      />
      <IconButton
        icon={ChevronDown}
        label="次を検索（F3）"
        disabled={matches.length === 0}
        onClick={() => onStep(1)}
      />
      <IconButton icon={X} label="閉じる（Esc）" onClick={() => onClose(false)} />
    </div>
  );
}
