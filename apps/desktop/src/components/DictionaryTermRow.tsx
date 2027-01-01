import type { DictionaryTerm } from "@desktop-asr/contract";
import { ChevronDown, ChevronRight, Trash2 } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { DICTIONARY_TEXT_MAX } from "../app/limits.ts";
import { AliasInput } from "./AliasInput.tsx";
import { IconButton } from "./IconButton.tsx";
import rows from "./PersonRow.module.css";
import styles from "./DictionaryPanel.module.css";
import { tr } from "../i18n.ts";

const same = (a: DictionaryTerm, b: DictionaryTerm) =>
  a.term === b.term && (a.reading ?? "") === (b.reading ?? "") && a.aliases.join("\n") === b.aliases.join("\n");

/**
 * 辞書の 1 語を、その場で直す欄。欄を離れる・Enter・表示ゆらぎの増減のたびに反映する（保存のボタンは無い）。
 * カテゴリなど、ここに出さない項目は元のまま残す。
 */
export function DictionaryTermEditor({
  term,
  onSave,
  onClose,
}: {
  term: DictionaryTerm;
  /** `original` の語を `next` に替える。できなければ false。 */
  onSave: (original: string, next: DictionaryTerm) => Promise<boolean>;
  onClose: () => void;
}) {
  const [draft, setDraft] = useState(term);
  const typed = useRef(term);
  const saved = useRef(term);
  /** 続けて直しても、前の変更が済んでから送る。 */
  const queue = useRef(Promise.resolve());
  const change = (next: DictionaryTerm) => {
    typed.current = next;
    setDraft(next);
  };
  const commit = () => {
    queue.current = queue.current.then(async () => {
      const now = typed.current;
      const next = { ...now, term: now.term.trim(), reading: now.reading?.trim() || null };
      if (!next.term || same(next, saved.current)) return;
      if (await onSave(saved.current.term, next)) saved.current = next;
    });
  };
  const latest = useRef(commit);
  latest.current = commit;
  // 本文を押すとパネルごと消え、欄から離れた知らせが来ない。消えるときにも反映する。
  useEffect(() => () => latest.current(), []);
  return (
    <div
      className={rows.details}
      role="group"
      aria-label={tr("dictionaryPanel.edit", { term: term.term })}
      onBlur={commit}
      onKeyDown={(event) => {
        if (event.nativeEvent.isComposing || event.defaultPrevented) return;
        if (event.key === "Enter" && event.target instanceof HTMLInputElement) {
          event.preventDefault();
          commit();
        } else if (event.key === "Escape") {
          // 反映していない文字だけを戻して閉じる。
          event.preventDefault();
          event.stopPropagation();
          change(saved.current);
          onClose();
        }
      }}
    >
      <label className={rows.line}>
        <span>{tr("dictionaryPanel.text3")}</span>
        <input
          className={`${rows.field} ${rows.framed}`}
          value={draft.term}
          maxLength={DICTIONARY_TEXT_MAX}
          autoFocus
          onChange={(event) => change({ ...typed.current, term: event.target.value })}
        />
      </label>
      <label className={rows.line}>
        <span>{tr("dictionaryPanel.reading")}</span>
        <input
          className={`${rows.field} ${rows.framed}`}
          value={draft.reading ?? ""}
          maxLength={DICTIONARY_TEXT_MAX}
          onChange={(event) => change({ ...typed.current, reading: event.target.value })}
        />
      </label>
      <div className={rows.line}>
        <span>{tr("dictionaryPanel.mistakes")}</span>
        <AliasInput
          value={draft.aliases}
          term={draft.term}
          label={tr("dictionaryPanel.mistakes")}
          placeholder={tr("dictionaryPanel.mistakesPlaceholder")}
          onChange={(aliases) => {
            change({ ...typed.current, aliases });
            commit();
          }}
        />
      </div>
    </div>
  );
}

/** 辞書の 1 語の行。押すと、行の下で直せる。 */
export function DictionaryTermRow({
  term,
  open,
  onToggle,
  onDelete,
  onSave,
}: {
  term: DictionaryTerm;
  open: boolean;
  onToggle: () => void;
  onDelete: () => void;
  onSave: (original: string, next: DictionaryTerm) => Promise<boolean>;
}) {
  const sub = [
    term.reading,
    term.aliases.length > 0 ? tr("dictionaryPanel.text6", { list: term.aliases.join("、") }) : null,
  ]
    .filter(Boolean)
    .join(" · ");
  return (
    <li className={rows.item}>
      <div className={rows.row}>
        <button
          type="button"
          className={styles.term}
          aria-expanded={open}
          aria-label={tr("dictionaryPanel.edit", { term: term.term })}
          title={sub ? `${term.term}\n${sub}` : term.term}
          onClick={onToggle}
        >
          {open ? <ChevronDown size={14} aria-hidden="true" /> : <ChevronRight size={14} aria-hidden="true" />}
          <span>{term.term}</span>
          {sub && <small>{sub}</small>}
        </button>
        <IconButton
          icon={Trash2}
          label={tr("dictionaryPanel.remove", { term: term.term })}
          tip={tr("dictionaryPanel.removeTip")}
          onClick={onDelete}
        />
      </div>
      {open && <DictionaryTermEditor term={term} onSave={onSave} onClose={onToggle} />}
    </li>
  );
}
