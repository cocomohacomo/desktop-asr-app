import type {
  Command,
  CommandResult,
  DictionaryTerm,
} from "@desktop-asr/contract";
import { useState } from "react";
import {
  filterTerms,
  termCategories,
  termFromDraft,
  type TermCategoryFilter,
} from "../app/dictionaryTerms.ts";
import { Button } from "./Button.tsx";
import styles from "./DictionaryTermList.module.css";

export interface DictionaryTermListProps {
  dictionaryId: string;
  terms: DictionaryTerm[];
  onCommand: (command: Command) => Promise<CommandResult>;
}

interface Draft {
  term: string;
  reading: string;
  aliases: string;
  category: string;
  boost: number | null;
}

const toDraft = (t: DictionaryTerm): Draft => ({
  term: t.term,
  reading: t.reading ?? "",
  aliases: t.aliases.join("、"),
  category: t.category ?? "",
  boost: t.boost,
});

const EMPTY: Draft = {
  term: "",
  reading: "",
  aliases: "",
  category: "",
  boost: null,
};

/**
 * 辞書の用語の一覧（UX-12）。検索・カテゴリで絞り込み、1 語ずつ追加・編集・削除する。
 * 規則に合わない変更はコアが拒否し、その理由を表示する（一覧は変わらない）。
 */
export function DictionaryTermList({
  dictionaryId,
  terms,
  onCommand,
}: DictionaryTermListProps) {
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<TermCategoryFilter>("all");
  /** 編集中の用語（`null` は新しい語、`undefined` は編集なし）。 */
  const [editing, setEditing] = useState<string | null | undefined>(undefined);
  const [draft, setDraft] = useState<Draft>(EMPTY);
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);

  const categories = termCategories(terms);
  const shown = filterTerms(terms, query, filter);
  const filterValue =
    typeof filter === "object" ? `cat:${filter.category}` : filter;

  const report = (result: CommandResult) => {
    setProblem(result.status === "rejected" ? result.message : null);
    return result.status === "accepted";
  };

  const save = async () => {
    const ok = report(
      await onCommand({
        type: "UpdateDictionaryTerm",
        dictionaryId,
        original: editing ?? null,
        term: termFromDraft(draft),
      }),
    );
    if (ok) setEditing(undefined);
  };

  const startNew = () => {
    setProblem(null);
    setDraft({
      ...EMPTY,
      category: typeof filter === "object" ? filter.category : "",
    });
    setEditing(null);
  };

  const form = (
    <form
      className={styles.form}
      aria-label={editing == null ? "用語を追加" : `「${editing}」を編集`}
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
      onKeyDown={(e) => {
        if (e.key === "Escape") setEditing(undefined);
      }}
    >
      <input
        className={styles.input}
        aria-label="用語"
        placeholder="用語"
        value={draft.term}
        autoFocus
        onChange={(e) => setDraft({ ...draft, term: e.target.value })}
      />
      <input
        className={styles.input}
        aria-label="読み"
        placeholder="読み（かな）"
        value={draft.reading}
        onChange={(e) => setDraft({ ...draft, reading: e.target.value })}
      />
      <input
        className={styles.input}
        aria-label="別名"
        placeholder="別名（、区切り）"
        value={draft.aliases}
        onChange={(e) => setDraft({ ...draft, aliases: e.target.value })}
      />
      <input
        className={styles.input}
        aria-label="カテゴリ"
        placeholder="カテゴリ"
        list={`term-categories-${dictionaryId}`}
        value={draft.category}
        onChange={(e) => setDraft({ ...draft, category: e.target.value })}
      />
      <Button type="submit" variant="primary" disabled={!draft.term.trim()}>
        保存
      </Button>
      <Button onClick={() => setEditing(undefined)}>取消</Button>
    </form>
  );

  return (
    <div className={styles.root}>
      <datalist id={`term-categories-${dictionaryId}`}>
        {categories.map((c) => (
          <option key={c} value={c} />
        ))}
      </datalist>
      <div className={styles.toolbar}>
        <input
          type="search"
          className={styles.search}
          aria-label="用語を検索"
          placeholder="用語・読み・別名で検索"
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <select
          className={styles.input}
          aria-label="カテゴリで絞り込む"
          value={filterValue}
          onChange={(e) => {
            const v = e.target.value;
            setFilter(
              v === "all" || v === "none" ? v : { category: v.slice(4) },
            );
          }}
        >
          <option value="all">すべてのカテゴリ</option>
          <option value="none">未分類</option>
          {categories.map((c) => (
            <option key={c} value={`cat:${c}`}>
              {c}
            </option>
          ))}
        </select>
        <Button onClick={startNew} disabled={editing === null}>
          用語を追加
        </Button>
      </div>
      <p className={styles.count}>
        {shown.length === terms.length
          ? `${terms.length} 語`
          : `${shown.length} / ${terms.length} 語`}
      </p>
      {problem && (
        <p className={styles.problem} role="alert">
          {problem}
        </p>
      )}
      {editing === null && form}
      <ul className={styles.list} aria-label="用語の一覧">
        {shown.map((term) =>
          editing === term.term ? (
            <li key={term.term} className={styles.row}>
              {form}
            </li>
          ) : (
            <li key={term.term} className={styles.row}>
              <span className={styles.term}>
                {term.term}
                {term.reading && (
                  <span className={styles.meta}>（{term.reading}）</span>
                )}
                {term.aliases.length > 0 && (
                  <span className={styles.meta}>
                    {" "}
                    · 別名 {term.aliases.join("/")}
                  </span>
                )}
              </span>
              <span className={styles.category}>
                {term.category ?? "未分類"}
              </span>
              {confirmDelete === term.term ? (
                <>
                  <Button
                    variant="primary"
                    onClick={() => {
                      setConfirmDelete(null);
                      void onCommand({
                        type: "DeleteDictionaryTerm",
                        dictionaryId,
                        term: term.term,
                      }).then(report);
                    }}
                  >
                    削除する
                  </Button>
                  <Button onClick={() => setConfirmDelete(null)}>やめる</Button>
                </>
              ) : (
                <>
                  <Button
                    aria-label={`「${term.term}」を編集`}
                    onClick={() => {
                      setProblem(null);
                      setDraft(toDraft(term));
                      setEditing(term.term);
                    }}
                  >
                    編集
                  </Button>
                  <Button
                    aria-label={`「${term.term}」を削除`}
                    onClick={() => setConfirmDelete(term.term)}
                  >
                    削除
                  </Button>
                </>
              )}
            </li>
          ),
        )}
        {shown.length === 0 && (
          <li className={styles.empty}>
            {terms.length === 0
              ? "用語はまだありません。"
              : "条件に合う用語はありません。"}
          </li>
        )}
      </ul>
    </div>
  );
}
