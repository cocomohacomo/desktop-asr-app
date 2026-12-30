import { t } from "../locales/index.ts";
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
  LIST_SEPARATOR,
} from "../app/dictionaryTerms.ts";
import { AliasInput } from "./AliasInput.tsx";
import { Button } from "./Button.tsx";
import styles from "./DictionaryTermList.module.css";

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
      setProblem(t("dictionaryTermList.categoryExists", { name }));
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
      setProblem(t("dictionaryTermList.applyCategoryEdit"));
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
        term: termFromDraft({ ...draft, aliases: draft.aliases.join(LIST_SEPARATOR) }),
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
      aria-label={editing == null ? t("dictionaryTermList.addTerm") : t("dictionaryTermList.editTerm", { editing })}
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
        aria-label={t("common.term")}
        placeholder={t("common.term")}
        value={draft.term}
        autoFocus
        onChange={(e) => setDraft({ ...draft, term: e.target.value })}
      />
      <input
        className={styles.input}
        aria-label={t("dictionaryTermList.reading")}
        placeholder={t("dictionaryTermList.formPlaceholder")}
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
        aria-label={t("common.category")}
        placeholder={t("common.category")}
        list={`term-categories-${dictionaryId}`}
        value={draft.category}
        onChange={(e) => setDraft({ ...draft, category: e.target.value })}
      />
      <Button type="submit" variant="primary" disabled={!draft.term.trim()}>
        {t("common.save")}
      </Button>
      <Button onClick={() => setEditing(undefined)}>{t("common.undoCancel")}</Button>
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
          aria-label={t("dictionaryTermList.search")}
          placeholder={t("dictionaryTermList.searchPlaceholder")}
          value={query}
          onChange={(e) => setQuery(e.target.value)}
        />
        <select
          className={styles.input}
          aria-label={t("dictionaryTermList.filterCategory")}
          value={filterValue}
          onChange={(e) => {
            const v = e.target.value;
            setFilter(
              v === "all" || v === "none" ? v : { category: v.slice(4) },
            );
          }}
        >
          <option value="all">{t("dictionaryTermList.allCategories")}</option>
          <option value="none">{t("dictionaryTermList.uncategorized")}</option>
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
          {t("dictionaryTermList.manageCategories")}
        </Button>
        <Button onClick={startNew} disabled={editing === null}>
          {t("dictionaryTermList.addTerm")}
        </Button>
      </div>
      {showCategories && (
        <section className={styles.categories} aria-label={t("dictionaryTermList.categoryManager")}>
          <form
            className={styles.inline}
            onSubmit={(e) => {
              e.preventDefault();
              void addCategory();
            }}
          >
            <input
              className={styles.input}
              aria-label={t("dictionaryTermList.newCategory")}
              placeholder={t("dictionaryTermList.newCategoryPlaceholder")}
              value={newCategory}
              onChange={(e) => setNewCategory(e.target.value)}
            />
            <Button type="submit" disabled={!newCategory.trim()}>
              {t("dictionaryTermList.addCategory")}
            </Button>
          </form>
          <ul className={styles.categoryList}>
            {categories.length === 0 && <li className={styles.empty}>{t("dictionaryTermList.noCategories")}</li>}
            {categories.map((name) => (
              <li key={name} className={styles.categoryRow}>
                {categoryEdit?.kind === "rename" && categoryEdit.from === name ? (
                  <form
                    className={styles.inline}
                    aria-label={t("dictionaryTermList.renameCategory", { name })}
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
                      aria-label={t("dictionaryTermList.newCategoryName")}
                      list={`term-categories-${dictionaryId}`}
                      value={categoryEdit.to}
                      autoFocus
                      onChange={(e) => setCategoryEdit({ ...categoryEdit, to: e.target.value })}
                    />
                    <Button type="submit" variant="primary">
                      {t("dictionaryTermList.change")}
                    </Button>
                    <Button onClick={() => setCategoryEdit(null)}>{t("common.undoCancel")}</Button>
                  </form>
                ) : categoryEdit?.kind === "delete" && categoryEdit.name === name ? (
                  <span className={styles.inline}>
                    {t("dictionaryTermList.deleteCategoryConfirm", { name, count: countIn(name) })}
                    <Button variant="primary" onClick={() => void applyCategoryEdit()}>
                      {t("common.deleteConfirm")}
                    </Button>
                    <Button onClick={() => setCategoryEdit(null)}>{t("common.stop")}</Button>
                  </span>
                ) : (
                  <>
                    <button
                      type="button"
                      className={styles.categoryName}
                      title={t("dictionaryTermList.title")}
                      onClick={() => setFilter({ category: name })}
                    >
                      {name}
                    </button>
                    <span className={styles.meta}>{t("dictionaryTermList.termCount", { name: countIn(name) })}</span>
                    <span className={styles.spacer} />
                    <Button
                      aria-label={t("dictionaryTermList.renameCategory", { name })}
                      onClick={() => setCategoryEdit({ kind: "rename", from: name, to: name })}
                    >
                      {t("dictionaryTermList.rename")}
                    </Button>
                    <Button
                      aria-label={t("dictionaryTermList.deleteNamed", { name })}
                      onClick={() => setCategoryEdit({ kind: "delete", name })}
                    >
                      {t("common.delete")}
                    </Button>
                  </>
                )}
              </li>
            ))}
          </ul>
        </section>
      )}
      {selected.size > 0 && (
        <section className={styles.form} aria-label={t("dictionaryTermList.bulkActions")}>
          <strong>{t("dictionaryTermList.selectedCount", { count: selected.size })}</strong>
          <form
            className={styles.inline}
            onSubmit={(e) => {
              e.preventDefault();
              void applyBulk();
            }}
          >
            <span>{t("dictionaryTermList.categoryPrefix")}</span>
            <input
              className={styles.input}
              aria-label={t("dictionaryTermList.bulkCategory")}
              placeholder={t("dictionaryTermList.emptyIsUncategorized")}
              list={`term-categories-${dictionaryId}`}
              value={bulkCategory}
              onChange={(e) => setBulkCategory(e.target.value)}
            />
            <Button type="submit">{t("dictionaryTermList.changeSuffix")}</Button>
          </form>
          {otherDictionaries.length > 0 && (
            <span className={styles.inline}>
              <select
                className={styles.input}
                aria-label={t("dictionaryTermList.targetDictionary")}
                value={targetId}
                onChange={(e) => setTarget(e.target.value)}
              >
                {otherDictionaries.map((d) => (
                  <option key={d.id} value={d.id}>
                    {d.name}
                    {d.common ? t("dictionaryTermList.commonSuffix") : ""}
                  </option>
                ))}
              </select>
              <span>{t("dictionaryTermList.toSuffix")}</span>
              <Button onClick={() => void transfer("move")}>{t("dictionaryTermList.move")}</Button>
              <Button onClick={() => void transfer("copy")}>{t("dictionaryTermList.copy")}</Button>
            </span>
          )}
          {selectionAction === "delete" ? (
            <span className={styles.inline}>
              {t("dictionaryTermList.bulkDeleteConfirm", { count: selected.size })}
              <Button variant="primary" onClick={() => void deleteSelected()}>
                {t("common.deleteConfirm")}
              </Button>
              <Button onClick={() => setSelectionAction(null)}>{t("common.stop")}</Button>
            </span>
          ) : (
            <Button onClick={() => setSelectionAction("delete")}>{t("dictionaryTermList.deleteMore")}</Button>
          )}
          <span className={styles.spacer} />
          <Button onClick={() => setSelected(new Set())}>{t("dictionaryTermList.clearSelection")}</Button>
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
          {t("dictionaryTermList.selectShown")}
        </label>
        {shown.length === terms.length
          ? t("dictionaryTermList.countAll", { count: terms.length })
          : t("dictionaryTermList.countFiltered", { shown: shown.length, total: terms.length })}
      </p>
      {problem && (
        <p className={styles.problem} role="alert">
          {problem}
        </p>
      )}
      {editing !== undefined && form}
      <ul
        className={`${styles.list} ${virtual ? styles.virtual : ""}`}
        aria-label={t("dictionaryTermList.list")}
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
              aria-label={t("dictionaryTermList.selectTerm", { term: term.term })}
              checked={selected.has(term.term)}
              onChange={() => toggle(term.term)}
            />
            <span className={styles.term}>
              {term.term}
              {term.reading && (
                <span className={styles.meta}>{t("dictionaryTermList.readingInParens", { reading: term.reading })}</span>
              )}
              {term.aliases.length > 0 && (
                <span className={styles.meta}>
                  {t("dictionaryTermList.aliasesSuffix", { aliases: term.aliases.join(t("common.listSeparator")) })}
                </span>
              )}
            </span>
            <span className={styles.category}>{term.category ?? t("dictionaryTermList.uncategorized")}</span>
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
                  {t("common.deleteConfirm")}
                </Button>
                <Button onClick={() => setConfirmDelete(null)}>{t("common.stop")}</Button>
              </>
            ) : (
              <>
                <Button
                  aria-label={t("dictionaryTermList.editNamed", { term: term.term })}
                  onClick={() => {
                    setProblem(null);
                    setDraft(toDraft(term));
                    setEditing(term.term);
                  }}
                >
                  {t("dictionaryTermList.edit")}
                </Button>
                <Button
                  aria-label={t("dictionaryTermList.deleteTerm", { term: term.term })}
                  onClick={() => setConfirmDelete(term.term)}
                >
                  {t("common.delete")}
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
              ? t("dictionaryTermList.empty")
              : t("dictionaryTermList.noMatch")}
          </li>
        )}
      </ul>
    </div>
  );
}
