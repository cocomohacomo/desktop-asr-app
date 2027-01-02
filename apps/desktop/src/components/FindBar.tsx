import { ChevronDown, ChevronUp, List, Replace, ReplaceAll, X } from "lucide-react";
import { useContext, useEffect, type RefObject } from "react";
import { domPointIn, SEGMENT_TEXT_ATTR } from "../app/documentSelection.ts";
import { matchParts, type TextMatch } from "../app/findInText.ts";
import { ShortcutBindingsContext, useShortcutHint, useShortcutKeys } from "../app/shortcutHints.tsx";
import { IconButton } from "./IconButton.tsx";
import styles from "./FindBar.module.css";
import { SHORTCUT_NOTES } from "../app/shortcutNotes.ts";
import { tr } from "../i18n.ts";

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
  const prevHint = useShortcutHint(tr("findBar.prevHintUseShortcutHint"), "findPrev");
  const listHint = useShortcutHint(tr("findBar.label2"), "searchHistory");
  const nextHint = useShortcutHint(tr("findBar.nextHintUseShortcutHint"), "findNext");
  const replaceHint = useShortcutHint(tr("findBar.replaceHintUseShortcutHint"), "replaceInText");
  const bindings = useContext(ShortcutBindingsContext);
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
      aria-label={tr("common.findInText")}
      data-shortcut-context="find"
    >
    <div className={styles.bar}>
      <input
        ref={inputRef}
        className={styles.input}
        data-find-input
        value={query}
        placeholder={tr("common.findInText")}
        aria-label={tr("findBar.label")}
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
            ? tr("common.none")
            : `${index >= 0 ? index + 1 : "-"} / ${matches.length}`}
      </span>
      <IconButton
        icon={ChevronUp}
        label={prevHint}
        tip={SHORTCUT_NOTES.findPrev}
        disabled={matches.length === 0}
        onClick={() => onStep(-1)}
      />
      <IconButton
        icon={ChevronDown}
        label={nextHint}
        tip={SHORTCUT_NOTES.findNext}
        disabled={matches.length === 0}
        onClick={() => onStep(1)}
      />
      <IconButton
        icon={List}
        label={listHint}
        tip={SHORTCUT_NOTES.searchHistory}
        pressed={listOpen}
        aria-expanded={listOpen}
        onClick={onToggleList}
      />
      {onToggleReplace && (
        <IconButton
          icon={Replace}
          label={replaceHint}
          tip={SHORTCUT_NOTES.replaceInText}
          pressed={replaceOpen}
          aria-expanded={replaceOpen}
          onClick={onToggleReplace}
        />
      )}
      <IconButton icon={X} label={tr("findBar.label3")} onClick={() => onClose(false)} />
    </div>
    {replaceOpen && (
      <div className={styles.bar} aria-label={tr("findBar.replaceHintUseShortcutHint")}>
        <input
          className={styles.input}
          value={replacement}
          placeholder={tr("findBar.placeholder")}
          aria-label={tr("findBar.label4")}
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
          label={tr("findBar.label5", { keys: ["Enter", ...bindings.replaceOne].join(" / ") })}
          tip={SHORTCUT_NOTES.replaceOne}
          disabled={matches.length === 0 || Boolean(replaceBlocked)}
          onClick={() => onReplaceOne?.()}
        />
        <IconButton
          icon={ReplaceAll}
          label={tr("findBar.label6", { keys: ["Ctrl+Enter", ...bindings.replaceAll].join(" / "), count: matches.length })}
          tip={SHORTCUT_NOTES.replaceAll}
          disabled={matches.length === 0 || Boolean(replaceBlocked)}
          onClick={() => onReplaceAll?.()}
        />
        <label className={styles.register} title={tr("findBar.title")}>
          <input
            type="checkbox"
            checked={registerTerm}
            disabled={Boolean(replaceBlocked) || replacement.trim() === ""}
            onChange={(event) => onRegisterTerm?.(event.target.checked)}
          />
          {tr("findBar.text")}
        </label>
        {replaceBlocked && <span className={styles.count}>{replaceBlocked}</span>}
      </div>
    )}
    {listOpen && query !== "" && (
      <ol className={styles.list} aria-label={tr("findBar.label2")}>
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
        {results.length === 0 && <li className={styles.empty}>{tr("findBar.text2")}</li>}
        {results.length > MAX_LIST && (
          <li className={styles.empty}>{tr("findBar.text3", { count: results.length - MAX_LIST, nextKey })}</li>
        )}
      </ol>
    )}
    </div>
  );
}
