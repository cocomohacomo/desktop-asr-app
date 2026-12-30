import type { ChangeRecordView } from "@desktop-asr/contract";
import { Download } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { ChangeHistoryState } from "../app/useDocumentSession.ts";
import { diffMiddle, formatChangeTime } from "../app/changeHistory.ts";
import { Button } from "./Button.tsx";
import { CommandCard, CommandCards } from "./CommandCard.tsx";
import styles from "./ChangeHistoryDialog.module.css";
import { tr } from "../i18n.ts";

export interface ChangeHistoryDialogProps {
  segmentId: string;
  /** 届いた履歴（未着なら null）。対象が違う古い結果は読み込み中として扱う。 */
  history: ChangeHistoryState | null;
  /** 発話の先頭の抜き出し（見出し用）。 */
  excerpt?: string;
  onExportCsv: (records: ChangeRecordView[]) => void;
  onJump: (segmentId: string) => void;
  onClose: () => void;
}

/** 1 つの発話の変更と編集者の履歴を新しい順に見る（編集者で絞り込み・CSV 書き出し）。 */
export function ChangeHistoryDialog({
  segmentId,
  history,
  excerpt,
  onExportCsv,
  onJump,
  onClose,
}: ChangeHistoryDialogProps) {
  const ref = useRef<HTMLDivElement>(null);
  useEffect(() => {
    ref.current?.querySelector<HTMLElement>("[data-autofocus]")?.focus({ preventScroll: true });
  }, []);
  return (
    <div className={styles.backdrop} role="presentation">
      <div
        ref={ref}
        className={styles.dialog}
        role="dialog"
        aria-modal="true"
        aria-labelledby="history-title"
        data-testid="change-history"
        onKeyDown={(event) => {
          if (event.key !== "Escape") return;
          event.preventDefault();
          event.stopPropagation();
          onClose();
        }}
      >
        <h2 id="history-title" className={styles.title}>
          {tr("changeHistoryDialog.text")}
        </h2>
        {excerpt && <p className={styles.excerpt}>{tr("changeHistoryDialog.text2", { excerpt })}</p>}
        <ChangeHistoryList
          segmentId={segmentId}
          history={history}
          onExportCsv={onExportCsv}
          onJump={onJump}
          actions={<Button onClick={onClose}>{tr("common.close")}</Button>}
        />
      </div>
    </div>
  );
}

/** 変更の一覧（ダイアログと、サイドメニューで使う）。 */
export function ChangeHistoryList({
  segmentId,
  history,
  onExportCsv,
  onJump,
  actions,
}: Pick<ChangeHistoryDialogProps, "history" | "onExportCsv" | "onJump"> & {
  /** 対象の発話（null は全体）。 */
  segmentId: string | null;
  /** 書き出しの横に並べるボタン。 */
  actions?: ReactNode;
}) {
  const [author, setAuthor] = useState("");
  const loaded = history && history.segmentId === segmentId ? history : null;
  const authors = useMemo(
    () => [...new Set((loaded?.records ?? []).map((r) => r.author))].sort(),
    [loaded],
  );
  const records = (loaded?.records ?? []).filter((r) => !author || r.author === author);
  const empty = !loaded || records.length === 0;
  return (
    <>
      {segmentId === null && (
        <CommandCards>
          <CommandCard
            icon={Download}
            text={tr("changeHistoryDialog.changeHistoryListText")}
            label={tr("changeHistoryDialog.changeHistoryListLabel")}
            tip={tr("changeHistoryDialog.changeHistoryListTip")}
            disabled={empty}
            onClick={() => onExportCsv(records)}
          />
        </CommandCards>
      )}
      <div className={styles.toolbar}>
        <label className={styles.filter}>
          <span>{tr("changeHistoryDialog.changeHistoryListText2")}</span>
          <select data-autofocus value={author} onChange={(e) => setAuthor(e.target.value)}>
            <option value="">{tr("common.all")}</option>
            {authors.map((a) => (
              <option key={a} value={a}>
                {a}
              </option>
            ))}
          </select>
        </label>
        {loaded && (
          <span
            className={loaded.verified ? styles.ok : styles.warn}
            title={tr("changeHistoryDialog.changeHistoryListTitle")}
          >
            {loaded.verified ? tr("changeHistoryDialog.changeHistoryListText3") : tr("changeHistoryDialog.changeHistoryListText4")}
          </span>
        )}
        <span className={styles.count}>
          {loaded
            ? loaded.total > loaded.records.length
              ? tr("changeHistoryDialog.changeHistoryListText5", { count: loaded.records.length, total: loaded.total })
              : tr("common.countItems", { count: records.length })
            : ""}
        </span>
      </div>
      <ol className={styles.list}>
        {!loaded && <li className={styles.empty}>{tr("common.loading")}</li>}
        {loaded && records.length === 0 && (
          <li className={styles.empty}>
            {loaded.records.length === 0 ? tr("changeHistoryDialog.changeHistoryListText6") : tr("changeHistoryDialog.changeHistoryListText7")}
          </li>
        )}
        {records.map((r, i) => (
          <li key={`${r.at}-${i}`} className={styles.record}>
            <div className={styles.meta}>
              <time dateTime={r.at}>{formatChangeTime(r.at)}</time>
              <span className={styles.author}>{r.author}</span>
              <span className={styles.label}>{r.label}</span>
            </div>
            {r.segments.map((s) => (
              <div key={s.segmentId} className={styles.change}>
                <SegmentDiff before={s.before} after={s.after} />
                {!segmentId && s.after !== undefined && (
                  <button type="button" className={styles.jump} onClick={() => onJump(s.segmentId)}>
                    {tr("changeHistoryDialog.changeHistoryListText8")}
                  </button>
                )}
              </div>
            ))}
            {r.omitted > 0 && <p className={styles.omitted}>{tr("changeHistoryDialog.changeHistoryListText9", { omitted: r.omitted })}</p>}
          </li>
        ))}
      </ol>
      <p className={styles.hint}>
        {tr("changeHistoryDialog.changeHistoryListText10")}
      </p>
      {segmentId !== null && (
        <div className={styles.actions}>
          <Button disabled={empty} onClick={() => onExportCsv(records)}>
            {tr("changeHistoryDialog.changeHistoryListLabel")}
          </Button>
          {actions}
        </div>
      )}
    </>
  );
}

function SegmentDiff({ before, after }: { before?: string; after?: string }) {
  if (before === undefined) {
    return (
      <p className={styles.diff}>
        <span className={styles.tag}>{tr("common.add")}</span>
        <ins>{after ?? ""}</ins>
      </p>
    );
  }
  if (after === undefined) {
    return (
      <p className={styles.diff}>
        <span className={styles.tag}>{tr("common.delete")}</span>
        <del>{before}</del>
      </p>
    );
  }
  if (before === after) {
    return (
      <p className={`${styles.diff} ${styles.same}`}>
        <span className={styles.tag}>{tr("changeHistoryDialog.segmentDiffText")}</span>
        {after}
      </p>
    );
  }
  const d = diffMiddle(before, after);
  return (
    <p className={styles.diff}>
      {d.prefix}
      {d.removed && <del>{d.removed}</del>}
      {d.added && <ins>{d.added}</ins>}
      {d.suffix}
    </p>
  );
}
