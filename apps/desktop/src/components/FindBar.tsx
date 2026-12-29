import { ChevronDown, ChevronUp, List, Replace, ReplaceAll, X } from "lucide-react";
import { useEffect, type RefObject } from "react";
import { domPointIn, SEGMENT_TEXT_ATTR } from "../app/documentSelection.ts";
import { matchParts, type TextMatch } from "../app/findInText.ts";
import { useShortcutHint, useShortcutKeys } from "../app/shortcutHints.tsx";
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
  /** 一致の一覧（時刻と前後の文字）。開いているときだけ出す。 */
  listOpen: boolean;
  onToggleList: () => void;
  results: readonly FindResult[];
  /** 一覧から一致を選ぶ（本文をそこへ）。 */
  onPick: (index: number) => void;
  /** 置換の行を出す（Ctrl+H・置換のボタン）。 */
  replaceOpen?: boolean;
  onToggleReplace?: () => void;
  replacement?: string;
  onReplacement?: (text: string) => void;
  /** 置換した語を辞書にも登録する（誤記 → 置換後の語）。 */
  registerTerm?: boolean;
  onRegisterTerm?: (value: boolean) => void;
  /** いまの一致を置き換えて次へ。 */
  onReplaceOne?: () => void;
  /** すべて置き換える（1 回の元に戻す）。 */
  onReplaceAll?: () => void;
  /** 置換できない理由（読み取り専用など）。 */
  replaceBlocked?: string | null;
}

export interface FindResult {
  time: string;
  before: string;
  hit: string;
  after: string;
}

/** 一覧に出す一致の数の上限。 */
const MAX_LIST = 200;

/** 本文要素の中の一致の Range。 */
export function matchRange(match: TextMatch): Range | null {
  const parts = matchParts(match);
  const last = parts.at(-1)!;
  const hostOf = (segmentId: string) =>
    window.document.querySelector(`[${SEGMENT_TEXT_ATTR}="${CSS.escape(segmentId)}"]`);
  const from = hostOf(match.segmentId);
  const to = hostOf(last.segmentId);
  if (!from || !to) return null;
  const start = domPointIn(from, match.from, true);
  const end = domPointIn(to, last.to);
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

export function highlightRegistry(): { highlights: HighlightRegistry; Highlight: HighlightCtor } | null {
  const css = (globalThis as { CSS?: { highlights?: HighlightRegistry } }).CSS;
  const Highlight = (globalThis as { Highlight?: HighlightCtor }).Highlight;
  if (!css?.highlights || !Highlight) return null;
  return { highlights: css.highlights, Highlight };
}

/** 表示する一致の数の上限（Highlight に渡す Range）。 */
const MAX_HIGHLIGHTS = 2000;

/**
 * 本文内の検索（v3.0 §5.6）。Ctrl+F とクイックメニューの検索ボタンの両方から開く。
 * Enter / F3 で次、Shift+Enter / Shift+F3 で前、Esc で閉じて一致を選ぶ。一覧ボタンで一致を時刻つきで並べる。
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
  listOpen,
  onToggleList,
  results,
  onPick,
  replaceOpen = false,
  onToggleReplace,
  replacement = "",
  onReplacement,
  registerTerm = false,
  onRegisterTerm,
  onReplaceOne,
  onReplaceAll,
  replaceBlocked = null,
}: FindBarProps) {
  const prevHint = useShortcutHint("前を検索", "findPrev");
  const nextHint = useShortcutHint("次を検索", "findNext");
  const replaceHint = useShortcutHint("置換", "replaceInText");
  const nextKey = useShortcutKeys("findNext");
  useEffect(() => {
    const reg = highlightRegistry();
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
      className={styles.wrap}
      role="search"
      aria-label="本文内を検索"
      data-shortcut-context="find"
    >
    <div className={styles.bar}>
      <input
        ref={inputRef}
        className={styles.input}
        data-find-input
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
        label={prevHint}
        disabled={matches.length === 0}
        onClick={() => onStep(-1)}
      />
      <IconButton
        icon={ChevronDown}
        label={nextHint}
        disabled={matches.length === 0}
        onClick={() => onStep(1)}
      />
      <IconButton
        icon={List}
        label="一致の一覧"
        pressed={listOpen}
        aria-expanded={listOpen}
        onClick={onToggleList}
      />
      {onToggleReplace && (
        <IconButton
          icon={Replace}
          label={replaceHint}
          pressed={replaceOpen}
          aria-expanded={replaceOpen}
          onClick={onToggleReplace}
        />
      )}
      <IconButton icon={X} label="閉じる（Esc）" onClick={() => onClose(false)} />
    </div>
    {replaceOpen && (
      <div className={styles.bar} aria-label="置換">
        <input
          className={styles.input}
          value={replacement}
          placeholder="置換後（空で削除）"
          aria-label="置き換える文字"
          data-replace-input
          disabled={Boolean(replaceBlocked)}
          onChange={(event) => onReplacement?.(event.target.value)}
          onKeyDown={(event) => {
            if (event.nativeEvent.isComposing) return;
            if (event.key === "Enter") {
              event.preventDefault();
              if (event.ctrlKey || event.metaKey) onReplaceAll?.();
              else onReplaceOne?.();
            } else if (event.key === "Escape") {
              event.preventDefault();
              event.stopPropagation();
              onClose(true);
            }
          }}
        />
        <IconButton
          icon={Replace}
          label="置換して次へ（Enter）"
          disabled={matches.length === 0 || Boolean(replaceBlocked)}
          onClick={() => onReplaceOne?.()}
        />
        <IconButton
          icon={ReplaceAll}
          label={`すべて置換（Ctrl+Enter・${matches.length} 件を 1 回で元に戻せます）`}
          disabled={matches.length === 0 || Boolean(replaceBlocked)}
          onClick={() => onReplaceAll?.()}
        />
        <label className={styles.register} title="誤って認識された表記として辞書に足し、次の認識から置き換わるようにします">
          <input
            type="checkbox"
            checked={registerTerm}
            disabled={Boolean(replaceBlocked) || replacement.trim() === ""}
            onChange={(event) => onRegisterTerm?.(event.target.checked)}
          />
          辞書にも登録
        </label>
        {replaceBlocked && <span className={styles.count}>{replaceBlocked}</span>}
      </div>
    )}
    {listOpen && query !== "" && (
      <ol className={styles.list} aria-label="一致の一覧">
        {results.slice(0, MAX_LIST).map((r, i) => (
          <li key={i}>
            <button
              type="button"
              className={[styles.result, i === index ? styles.current : ""]
                .filter(Boolean)
                .join(" ")}
              onClick={() => onPick(i)}
            >
              <span className={styles.time}>{r.time}</span>
              <span className={styles.snippet}>
                {r.before}
                <mark>{r.hit}</mark>
                {r.after}
              </span>
            </button>
          </li>
        ))}
        {results.length === 0 && <li className={styles.empty}>一致なし</li>}
        {results.length > MAX_LIST && (
          <li className={styles.empty}>ほか {results.length - MAX_LIST} 件（「次を検索」{nextKey}で順に移れます）</li>
        )}
      </ol>
    )}
    </div>
  );
}
