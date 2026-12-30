import type {
  Command,
  CommandResult,
  DictionaryTerm,
  DictionaryView,
} from "@desktop-asr/contract";
import { useState } from "react";
import { allCategories } from "../app/dictionaryCsv.ts";
import {
  filterTerms,
  renameCategory,
  termFromDraft,
  visibleRange,
  withCategory,
  type TermCategoryFilter,
} from "../app/dictionaryTerms.ts";
import { AliasInput } from "./AliasInput.tsx";
import { Button } from "./Button.tsx";
import styles from "./DictionaryTermList.module.css";
import { tr } from "../i18n.ts";

export interface DictionaryTermListProps {
  dictionaryId: string;
  terms: DictionaryTerm[];
  /** 登録したカテゴリ（語が無くても残す分類）。 */
  categories?: readonly string[];
  /** 選んだ語の移動・コピー先（この辞書は含めない）。 */
  otherDictionaries?: readonly DictionaryView[];
  onCommand: (command: Command) => Promise<CommandResult>;
}

/** 選んだ語に対する操作（確認の段階）。 */
type SelectionAction = "delete" | null;

/** カテゴリの操作（改名の入力・削除の確認）。 */
type CategoryEdit = { kind: "rename"; from: string; to: string } | { kind: "delete"; name: string } | null;

interface Draft {
  term: string;
  reading: string;
  aliases: string[];
  category: string;
  boost: number | null;
}

const toDraft = (t: DictionaryTerm): Draft => ({
  term: t.term,
  reading: t.reading ?? "",
  aliases: [...t.aliases],
  category: t.category ?? "",
  boost: t.boost,
});

const EMPTY: Draft = {
  term: "",
  reading: "",
  aliases: [],
  category: "",
  boost: null,
};

/** この語数を超えたら、見えている行だけを描く（2 万語でも操作が遅れない）。 */
export const VIRTUALIZE_OVER = 200;
/** 仮想化した一覧の 1 行の高さ（px。CSS の `.fixedRow` と合わせる）。 */
const ROW_HEIGHT = 40;
const VIEWPORT = 480;

/**
 * 辞書の用語の一覧（UX-12）。検索・カテゴリで絞り込み、1 語ずつ追加・編集・削除する。
 * 規則に合わない変更はコアが拒否し、その理由を表示する（一覧は変わらない）。
 */
export function DictionaryTermList({
  dictionaryId,
  terms,
  categories: registered = [],
  otherDictionaries = [],
  onCommand,
}: DictionaryTermListProps) {
  const [query, setQuery] = useState("");
  const [filter, setFilter] = useState<TermCategoryFilter>("all");
  /** 編集中の用語（`null` は新しい語、`undefined` は編集なし）。 */
  const [editing, setEditing] = useState<string | null | undefined>(undefined);
  const [draft, setDraft] = useState<Draft>(EMPTY);
  const [confirmDelete, setConfirmDelete] = useState<string | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  /** 選んだ用語（カテゴリの一括変更用）。 */
  const [selected, setSelected] = useState<ReadonlySet<string>>(new Set());
  const [bulkCategory, setBulkCategory] = useState("");
  const [selectionAction, setSelectionAction] = useState<SelectionAction>(null);
  const [target, setTarget] = useState("");
  const [showCategories, setShowCategories] = useState(false);
  const [newCategory, setNewCategory] = useState("");
  const [categoryEdit, setCategoryEdit] = useState<CategoryEdit>(null);
  const [scrollTop, setScrollTop] = useState(0);

  const categories = allCategories(registered, terms);
  const countIn = (name: string) => terms.filter((t) => t.category === name).length;
  const targetId = otherDictionaries.some((d) => d.id === target)
    ? target
    : (otherDictionaries.find((d) => !d.common)?.id ?? otherDictionaries[0]?.id ?? "");
  const shown = filterTerms(terms, query, filter);
  const filterValue =
    typeof filter === "object" ? `cat:${filter.category}` : filter;

  const report = (result: CommandResult) => {
    setProblem(result.status === "rejected" ? result.message : null);
    return result.status === "accepted";
  };

  const replaceAll = async (next: DictionaryTerm[]) =>
    report(
      await onCommand({
        type: "SetDictionaryTerms",
        dictionaryId,
        terms: next,
      }),
    );

  /** 登録カテゴリと語を同時に置き換える（カテゴリの増減を伴う変更）。 */
  const setCategories = async (next: string[], nextTerms?: DictionaryTerm[]) =>
    report(
      await onCommand({
        type: "SetDictionaryCategories",
        dictionaryId,
        categories: next,
        ...(nextTerms ? { terms: nextTerms } : {}),
      }),
    );

  const selectedNames = () =>
    [...selected].filter((n) => terms.some((t) => t.term === n));

  const applyBulk = async () => {
    const names = new Set(selectedNames());
    if (names.size === 0) return;
    const name = bulkCategory.trim();
    const next = name && !registered.includes(name) ? [...registered, name] : [...registered];
    if (await setCategories(next, withCategory(terms, names, name))) {
      setSelected(new Set());
      setBulkCategory("");
    }
  };

  const deleteSelected = async () => {
    const names = new Set(selectedNames());
    if (await replaceAll(terms.filter((t) => !names.has(t.term)))) {
      setSelected(new Set());
      setSelectionAction(null);
    }
  };

  const transfer = async (mode: "move" | "copy") => {
    const names = selectedNames();
    if (names.length === 0 || !targetId) return;
    const ok = report(
      await onCommand({
        type: "TransferDictionaryTerms",
        dictionaryId,
        targetDictionaryId: targetId,
        terms: names,
        mode,
      }),
    );
    if (ok && mode === "move") setSelected(new Set());
  };

  const addCategory = async () => {
    const name = newCategory.trim();
    if (!name) return;
    if (categories.includes(name)) {
      setProblem(tr("dictionaryTermList.addCategorySetProblem", { name }));
      return;
    }
    if (await setCategories([...registered, name])) setNewCategory("");
  };

  const applyCategoryEdit = async () => {
    if (!categoryEdit) return;
    if (categoryEdit.kind === "delete") {
      const { name } = categoryEdit;
      const ok = await setCategories(
        registered.filter((c) => c !== name),
        renameCategory(terms, name, ""),
      );
      if (ok) {
        setCategoryEdit(null);
        if (typeof filter === "object" && filter.category === name) setFilter("all");
      }
      return;
    }
    const { from } = categoryEdit;
    const to = categoryEdit.to.trim();
    if (!to) {
      setProblem(tr("dictionaryTermList.applyCategoryEditSetProblem"));
      return;
    }
    // 既にある名前ならまとめる。登録の位置は元の名前の位置を引き継ぐ。
    const base = registered.includes(from) ? registered : [...registered, from];
    const next = base
      .map((c) => (c === from ? to : c))
      .filter((c, i, all) => all.indexOf(c) === i);
    if (await setCategories(next, renameCategory(terms, from, to))) {
      setCategoryEdit(null);
      if (typeof filter === "object" && filter.category === from) setFilter({ category: to });
    }
  };

  const toggle = (name: string) => {
    const next = new Set(selected);
    if (next.has(name)) next.delete(name);
    else next.add(name);
    setSelected(next);
  };
  const allShownSelected =
    shown.length > 0 && shown.every((t) => selected.has(t.term));

  const virtual = shown.length > VIRTUALIZE_OVER;
  const range = virtual
    ? visibleRange(scrollTop, VIEWPORT, ROW_HEIGHT, shown.length)
    : { start: 0, end: shown.length };

  const save = async () => {
    const ok = report(
      await onCommand({
        type: "UpdateDictionaryTerm",
        dictionaryId,
        original: editing ?? null,
        term: termFromDraft({ ...draft, aliases: draft.aliases.join("、") }),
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
      aria-label={editing == null ? tr("dictionaryTermList.formLabel") : tr("dictionaryTermList.formLabel2", { editing })}
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
      onKeyDown={(e) => {
        if (e.key !== "Escape" || editing === undefined) return;
        // 編集の取消だけにする（辞書のウィンドウは閉じない）。
        e.preventDefault();
        setEditing(undefined);
      }}
    >
      <input
        className={styles.input}
        aria-label={tr("common.term")}
        placeholder={tr("common.term")}
        value={draft.term}
        autoFocus
        onChange={(e) => setDraft({ ...draft, term: e.target.value })}
      />
      <input
        className={styles.input}
        aria-label={tr("dictionaryTermList.formLabel3")}
        placeholder={tr("dictionaryTermList.formPlaceholder")}
        value={draft.reading}
        onChange={(e) => setDraft({ ...draft, reading: e.target.value })}
      />
      <AliasInput
        value={draft.aliases}
        term={draft.term}
        onChange={(aliases) => setDraft({ ...draft, aliases })}
      />
      <input
        className={styles.input}
        aria-label={tr("common.category")}
        placeholder={tr("common.category")}
        list={`term-categories-${dictionaryId}`}
        value={draft.category}
        onChange={(e) => setDraft({ ...draft, category: e.target.value })}
      />
      <Button type="submit" variant="primary" disabled={!draft.term.trim()}>
        {tr("common.save")}
      </Button>
      <Button onClick={() => setEditing(undefined)}>{tr("common.cancelShort")}</Button>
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
          aria-label={tr("dictionaryTermList.searchLabel")}
          placeholder={tr("dictionaryTermList.searchPlaceholder")}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <select
          className={styles.input}
          aria-label={tr("dictionaryTermList.label")}
          value={filterValue}
          onChange={(e) => {
            const v = e.target.value;
            setFilter(
              v === "all" || v === "none" ? v : { category: v.slice(4) },
            );
          }}
        >
          <option value="all">{tr("dictionaryTermList.text")}</option>
          <option value="none">{tr("dictionaryTermList.text2")}</option>
          {categories.map((c) => (
            <option key={c} value={`cat:${c}`}>
              {c}
            </option>
          ))}
        </select>
        <Button
          aria-expanded={showCategories}
          onClick={() => setShowCategories(!showCategories)}
        >
          {tr("dictionaryTermList.text3")}
        </Button>
        <Button onClick={startNew} disabled={editing === null}>
          {tr("dictionaryTermList.formLabel")}
        </Button>
      </div>
      {showCategories && (
        <section className={styles.categories} aria-label={tr("dictionaryTermList.label2")}>
          <form
            className={styles.inline}
            onSubmit={(e) => {
              e.preventDefault();
              void addCategory();
            }}
          >
            <input
              className={styles.input}
              aria-label={tr("dictionaryTermList.label3")}
              placeholder={tr("dictionaryTermList.placeholder")}
              value={newCategory}
              onChange={(e) => setNewCategory(e.target.value)}
            />
            <Button type="submit" disabled={!newCategory.trim()}>
              {tr("dictionaryTermList.text4")}
            </Button>
          </form>
          <ul className={styles.categoryList}>
            {categories.length === 0 && <li className={styles.empty}>{tr("dictionaryTermList.text5")}</li>}
            {categories.map((name) => (
              <li key={name} className={styles.categoryRow}>
                {categoryEdit?.kind === "rename" && categoryEdit.from === name ? (
                  <form
                    className={styles.inline}
                    aria-label={tr("dictionaryTermList.label4", { name })}
                    onSubmit={(e) => {
                      e.preventDefault();
                      void applyCategoryEdit();
                    }}
                    onKeyDown={(e) => {
                      if (e.key !== "Escape") return;
                      e.preventDefault();
                      setCategoryEdit(null);
                    }}
                  >
                    <input
                      className={styles.input}
                      aria-label={tr("dictionaryTermList.label5")}
                      list={`term-categories-${dictionaryId}`}
                      value={categoryEdit.to}
                      autoFocus
                      onChange={(e) => setCategoryEdit({ ...categoryEdit, to: e.target.value })}
                    />
                    <Button type="submit" variant="primary">
                      {tr("common.change")}
                    </Button>
                    <Button onClick={() => setCategoryEdit(null)}>{tr("common.cancelShort")}</Button>
                  </form>
                ) : categoryEdit?.kind === "delete" && categoryEdit.name === name ? (
                  <span className={styles.inline}>
                    {tr("dictionaryTermList.text6", { name, countIn: countIn(name) })}
                    <Button variant="primary" onClick={() => void applyCategoryEdit()}>
                      {tr("common.doDelete")}
                    </Button>
                    <Button onClick={() => setCategoryEdit(null)}>{tr("common.quit")}</Button>
                  </span>
                ) : (
                  <>
                    <button
                      type="button"
                      className={styles.categoryName}
                      title={tr("dictionaryTermList.buttonTitle")}
                      onClick={() => setFilter({ category: name })}
                    >
                      {name}
                    </button>
                    <span className={styles.meta}>{tr("dictionaryTermList.text7", { countIn: countIn(name) })}</span>
                    <span className={styles.spacer} />
                    <Button
                      aria-label={tr("dictionaryTermList.label4", { name })}
                      onClick={() => setCategoryEdit({ kind: "rename", from: name, to: name })}
                    >
                      {tr("dictionaryTermList.text8")}
                    </Button>
                    <Button
                      aria-label={tr("dictionaryTermList.label6", { name })}
                      onClick={() => setCategoryEdit({ kind: "delete", name })}
                    >
                      {tr("common.delete")}
                    </Button>
                  </>
                )}
              </li>
            ))}
          </ul>
        </section>
      )}
      {selected.size > 0 && (
        <section className={styles.form} aria-label={tr("dictionaryTermList.label7")}>
          <strong>{tr("dictionaryTermList.text9", { count: selected.size })}</strong>
          <form
            className={styles.inline}
            onSubmit={(e) => {
              e.preventDefault();
              void applyBulk();
            }}
          >
            <span>{tr("dictionaryTermList.text10")}</span>
            <input
              className={styles.input}
              aria-label={tr("dictionaryTermList.label8")}
              placeholder={tr("dictionaryTermList.placeholder2")}
              list={`term-categories-${dictionaryId}`}
              value={bulkCategory}
              onChange={(e) => setBulkCategory(e.target.value)}
            />
            <Button type="submit">{tr("dictionaryTermList.text11")}</Button>
          </form>
          {otherDictionaries.length > 0 && (
            <span className={styles.inline}>
              <select
                className={styles.input}
                aria-label={tr("dictionaryTermList.label9")}
                value={targetId}
                onChange={(e) => setTarget(e.target.value)}
              >
                {otherDictionaries.map((d) => (
                  <option key={d.id} value={d.id}>
                    {d.name}
                    {d.common ? tr("common.sharedMark") : ""}
                  </option>
                ))}
              </select>
              <span>{tr("dictionaryTermList.text12")}</span>
              <Button onClick={() => void transfer("move")}>{tr("dictionaryTermList.text13")}</Button>
              <Button onClick={() => void transfer("copy")}>{tr("common.copy")}</Button>
            </span>
          )}
          {selectionAction === "delete" ? (
            <span className={styles.inline}>
              {tr("dictionaryTermList.text14", { count: selected.size })}
              <Button variant="primary" onClick={() => void deleteSelected()}>
                {tr("common.doDelete")}
              </Button>
              <Button onClick={() => setSelectionAction(null)}>{tr("common.quit")}</Button>
            </span>
          ) : (
            <Button onClick={() => setSelectionAction("delete")}>{tr("dictionaryTermList.text15")}</Button>
          )}
          <span className={styles.spacer} />
          <Button onClick={() => setSelected(new Set())}>{tr("dictionaryTermList.text16")}</Button>
        </section>
      )}
      <p className={styles.count}>
        <label className={styles.selectAll}>
          <input
            type="checkbox"
            checked={allShownSelected}
            disabled={shown.length === 0}
            onChange={() => {
              const next = new Set(selected);
              for (const t of shown) {
                if (allShownSelected) next.delete(t.term);
                else next.add(t.term);
              }
              setSelected(next);
            }}
          />
          {tr("dictionaryTermList.text17")}
        </label>
        {shown.length === terms.length
          ? tr("dictionaryTermList.text18", { count: terms.length })
          : tr("dictionaryTermList.text19", { count: shown.length, count2: terms.length })}
      </p>
      {problem && (
        <p className={styles.problem} role="alert">
          {problem}
        </p>
      )}
      {editing !== undefined && form}
      <ul
        className={`${styles.list} ${virtual ? styles.virtual : ""}`}
        aria-label={tr("dictionaryTermList.label10")}
        style={virtual ? { maxHeight: VIEWPORT } : undefined}
        onScroll={
          virtual ? (e) => setScrollTop(e.currentTarget.scrollTop) : undefined
        }
      >
        {range.start > 0 && (
          <li aria-hidden style={{ height: range.start * ROW_HEIGHT }} />
        )}
        {shown.slice(range.start, range.end).map((term) => (
          <li
            key={term.term}
            className={`${styles.row} ${virtual ? styles.fixedRow : ""} ${
              editing === term.term ? styles.editingRow : ""
            }`}
          >
            <input
              type="checkbox"
              aria-label={tr("dictionaryTermList.checkboxLabel", { term: term.term })}
              checked={selected.has(term.term)}
              onChange={() => toggle(term.term)}
            />
            <span className={styles.term}>
              {term.term}
              {term.reading && (
                <span className={styles.meta}>（{term.reading}）</span>
              )}
              {term.aliases.length > 0 && (
                <span className={styles.meta}>
                  {tr("dictionaryTermList.text20", { list: term.aliases.join("、") })}
                </span>
              )}
            </span>
            <span className={styles.category}>{term.category ?? tr("dictionaryTermList.text2")}</span>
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
                  {tr("common.doDelete")}
                </Button>
                <Button onClick={() => setConfirmDelete(null)}>{tr("common.quit")}</Button>
              </>
            ) : (
              <>
                <Button
                  aria-label={tr("dictionaryTermList.label11", { term: term.term })}
                  onClick={() => {
                    setProblem(null);
                    setDraft(toDraft(term));
                    setEditing(term.term);
                  }}
                >
                  {tr("common.edit")}
                </Button>
                <Button
                  aria-label={tr("dictionaryTermList.label12", { term: term.term })}
                  onClick={() => setConfirmDelete(term.term)}
                >
                  {tr("common.delete")}
                </Button>
              </>
            )}
          </li>
        ))}
        {range.end < shown.length && (
          <li
            aria-hidden
            style={{ height: (shown.length - range.end) * ROW_HEIGHT }}
          />
        )}
        {shown.length === 0 && (
          <li className={styles.empty}>
            {terms.length === 0
              ? tr("dictionaryTermList.text21")
              : tr("dictionaryTermList.text22")}
          </li>
        )}
      </ul>
    </div>
  );
}
