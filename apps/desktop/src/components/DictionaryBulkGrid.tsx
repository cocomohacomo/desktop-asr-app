import { t } from "../locales/index.ts";
import type { DictionaryTerm } from "@desktop-asr/contract";
import { Trash2 } from "lucide-react";
import { useId, useRef, useState } from "react";
import {
  GRID_COLUMNS,
  gridDiff,
  isBlank,
  pasteIntoGrid,
  rowProblems,
  rowsFromTerms,
  termsFromRows,
  withTrailingBlank,
  type GridColumn,
  type GridRow,
} from "../app/dictionaryGrid.ts";
import { visibleRange } from "../app/dictionaryTerms.ts";
import { saveDictionaryGrid } from "../app/dictionaryBulkSave.ts";
import { Button } from "./Button.tsx";
import styles from "./DictionaryBulkGrid.module.css";

const HEADINGS: Record<GridColumn, { label: string; placeholder: string }> = {
  term: { label: t("common.term"), placeholder: t("dictionaryBulkGrid.termPlaceholder") },
  reading: { label: t("dictionaryBulkGrid.readingLabel"), placeholder: t("dictionaryBulkGrid.readingPlaceholder") },
  category: { label: t("common.category"), placeholder: t("dictionaryBulkGrid.categoryPlaceholder") },
  aliases: { label: t("dictionaryBulkGrid.aliasesLabel"), placeholder: t("dictionaryBulkGrid.aliasesPlaceholder") },
};

/** この行数を超えたら、見えている行だけを描く。 */
const VIRTUALIZE_OVER = 150;
const ROW_HEIGHT = 34;
const VIEWPORT = 420;

export interface DictionaryBulkGridProps {
  terms: readonly DictionaryTerm[];
  /** カテゴリの候補。 */
  categories: readonly string[];
  /** 保存する（拒否されたら理由を返す）。 */
  onSave: (terms: DictionaryTerm[]) => Promise<string | null>;
  onClose: () => void;
}

export interface TermGridProps {
  rows: GridRow[];
  onRowsChange: (rows: GridRow[]) => void;
  /** カテゴリの候補。 */
  categories: readonly string[];
  /** 表の高さの上限（px）。 */
  maxHeight?: number;
  /** 見出しの読み上げ名。 */
  label?: string;
}

/**
 * 語のグリッド（見出し付きの列に 1 行 1 語）。Enter・↑↓ で上下の行、Excel などからの
 * 複数行・複数列の貼り付けはセルに広げる。末尾の空の行に打つと行が増える。
 */
export function TermGrid({
  rows,
  onRowsChange,
  categories,
  maxHeight = VIEWPORT,
  label = t("dictionaryBulkGrid.termGridLabel"),
}: TermGridProps) {
  const [scrollTop, setScrollTop] = useState(0);
  const body = useRef<HTMLDivElement>(null);
  const listId = useId();
  const problems = rowProblems(rows);
  const virtual = rows.length > VIRTUALIZE_OVER;
  const range = virtual
    ? visibleRange(scrollTop, maxHeight, ROW_HEIGHT, rows.length)
    : { start: 0, end: rows.length };

  const update = (index: number, column: GridColumn, value: string) => {
    onRowsChange(
      withTrailingBlank(rows.map((r, i) => (i === index ? { ...r, [column]: value } : r))),
    );
  };
  const remove = (index: number) => {
    onRowsChange(withTrailingBlank(rows.filter((_, i) => i !== index)));
  };
  const focusCell = (index: number, column: GridColumn) => {
    const root = body.current;
    if (!root) return;
    if (virtual) {
      const top = index * ROW_HEIGHT;
      if (top < root.scrollTop || top + ROW_HEIGHT > root.scrollTop + maxHeight) {
        root.scrollTop = Math.max(0, top - maxHeight / 2);
      }
    }
    requestAnimationFrame(() =>
      root
        .querySelector<HTMLInputElement>(`[data-row="${index}"][data-col="${column}"]`)
        ?.focus(),
    );
  };

  return (
    <>
      <datalist id={listId}>
        {categories.map((c) => (
          <option key={c} value={c} />
        ))}
      </datalist>
      <div className={styles.grid} role="grid" aria-label={label} aria-rowcount={rows.length + 1} aria-colcount={GRID_COLUMNS.length + 2}>
        <div className={`${styles.row} ${styles.head}`} role="row" aria-rowindex={1}>
          <span className={styles.number} role="columnheader" aria-colindex={1}>
            #
          </span>
          {GRID_COLUMNS.map((c, columnIndex) => (
            <span key={c} className={styles.cellHead} role="columnheader" aria-colindex={columnIndex + 2}>
              {HEADINGS[c].label}
            </span>
          ))}
          <span className={styles.action} role="columnheader" aria-label={t("common.delete")} aria-colindex={GRID_COLUMNS.length + 2} />
        </div>
        <div
          ref={body}
          className={styles.body}
          role="rowgroup"
          style={{ maxHeight }}
          onScroll={(e) => setScrollTop(e.currentTarget.scrollTop)}
        >
          {range.start > 0 && <div role="presentation" aria-hidden="true" style={{ height: range.start * ROW_HEIGHT }} />}
          {rows.slice(range.start, range.end).map((row, offset) => {
            const index = range.start + offset;
            const rowProblem = problems.get(index);
            const blank = isBlank(row) && index === rows.length - 1;
            return (
              <div
                key={row.key}
                role="row"
                aria-rowindex={index + 2}
                className={[styles.row, rowProblem ? styles.bad : "", blank ? styles.blank : ""]
                  .filter(Boolean)
                  .join(" ")}
                title={rowProblem}
              >
                <span className={styles.number} role="rowheader" aria-colindex={1}>{blank ? "+" : index + 1}</span>
                {GRID_COLUMNS.map((column, columnIndex) => (
                  <div key={column} className={styles.gridCell} role="gridcell" aria-colindex={columnIndex + 2}>
                  <input
                    role="textbox"
                    className={styles.cell}
                    data-row={index}
                    data-col={column}
                    aria-label={t("dictionaryBulkGrid.cellLabel", { row: index + 1, label: HEADINGS[column].label })}
                    placeholder={blank ? HEADINGS[column].placeholder : undefined}
                    list={column === "category" ? listId : undefined}
                    value={row[column]}
                    spellCheck={false}
                    onChange={(e) => update(index, column, e.target.value)}
                    onPaste={(e) => {
                      const pasted = pasteIntoGrid(rows, index, column, e.clipboardData.getData("text"));
                      if (!pasted) return;
                      e.preventDefault();
                      onRowsChange(pasted);
                    }}
                    onKeyDown={(e) => {
                      if (e.nativeEvent.isComposing) return;
                      if (e.key === "Enter" || (e.key === "ArrowDown" && !e.altKey)) {
                        e.preventDefault();
                        focusCell(Math.min(rows.length - 1, index + 1), column);
                      } else if (e.key === "ArrowUp" && !e.altKey) {
                        e.preventDefault();
                        focusCell(Math.max(0, index - 1), column);
                      } else if (e.key === "Escape") {
                        // 入力中の Esc でウィンドウを閉じない（打った内容を失わない）。
                        e.stopPropagation();
                      }
                    }}
                  />
                  </div>
                ))}
                <span className={styles.action} role="gridcell" aria-colindex={GRID_COLUMNS.length + 2}>
                  {!blank && (
                    <button
                      type="button"
                      className={styles.remove}
                      aria-label={t("dictionaryBulkGrid.deleteRow", { row: index + 1 })}
                      title={t("dictionaryBulkGrid.termGridTitle")}
                      onClick={() => remove(index)}
                    >
                      <Trash2 size={14} aria-hidden="true" />
                    </button>
                  )}
                </span>
              </div>
            );
          })}
          {range.end < rows.length && (
            <div role="presentation" aria-hidden="true" style={{ height: (rows.length - range.end) * ROW_HEIGHT }} />
          )}
        </div>
      </div>
      <p className={styles.hint}>
        {t("dictionaryBulkGrid.termGrid")}
      </p>
    </>
  );
}

/** まとめて編集: 今の語をグリッドで直して保存する。重みは同じ用語の今の値を保つ。 */
export function DictionaryBulkGrid({ terms, categories, onSave, onClose }: DictionaryBulkGridProps) {
  const [rows, setRows] = useState<GridRow[]>(() => rowsFromTerms(terms));
  const [problem, setProblem] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  const problems = rowProblems(rows);
  const next = termsFromRows(rows, terms);
  const diff = gridDiff(terms, next);
  const dirty = diff.added + diff.removed + diff.changed > 0;

  const save = async () => {
    const first = [...problems.entries()][0];
    if (first) {
      setProblem(t("dictionaryBulkGrid.rowProblem", { row: first[0] + 1, problem: first[1] }));
      return;
    }
    await saveDictionaryGrid(next, onSave, setSaving, setProblem, onClose);
  };

  return (
    <div className={styles.root}>
      <TermGrid rows={rows} onRowsChange={setRows} categories={categories} label={t("dictionaryBulkGrid.label")} />
      {problem && (
        <p className={styles.problem} role="alert">
          {problem}
        </p>
      )}
      <div className={styles.foot}>
        <span className={styles.summary}>
          {t("dictionaryBulkGrid.counts", { before: terms.length, after: next.length })}
          {dirty && t("dictionaryBulkGrid.changes", { added: diff.added, removed: diff.removed, changed: diff.changed })}
          {problems.size > 0 && t("dictionaryBulkGrid.rowsToFix", { count: problems.size })}
          {t("dictionaryBulkGrid.weightsKept")}
        </span>
        <span className={styles.spacer} />
        <Button onClick={() => setRows(rowsFromTerms(terms))} disabled={!dirty || saving}>
          {t("dictionaryBulkGrid.reset")}
        </Button>
        <Button onClick={onClose} disabled={saving}>
          {t("common.close")}
        </Button>
        <Button variant="primary" onClick={() => void save()} disabled={!dirty || saving}>
          {t("common.save")}
        </Button>
      </div>
    </div>
  );
}
