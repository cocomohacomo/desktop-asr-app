import type { ChangeRecordView } from "@desktop-asr/contract";
import { Download } from "lucide-react";
import { useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import type { ChangeHistoryState } from "../app/useDocumentSession.ts";
import { diffMiddle, formatChangeTime } from "../app/changeHistory.ts";
import { Button } from "./Button.tsx";
import { CommandCard, CommandCards } from "./CommandCard.tsx";
import styles from "./ChangeHistoryDialog.module.css";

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
          この発話の変更履歴
        </h2>
        {excerpt && <p className={styles.excerpt}>対象: {excerpt}</p>}
        <ChangeHistoryList
          segmentId={segmentId}
          history={history}
          onExportCsv={onExportCsv}
          onJump={onJump}
          actions={<Button onClick={onClose}>閉じる</Button>}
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
            text="CSV 出力"
            label="CSV に書き出す"
            tip="一覧に出している記録を、表計算ソフトで開けるファイルにします。"
            disabled={empty}
            onClick={() => onExportCsv(records)}
          />
        </CommandCards>
      )}
      <div className={styles.toolbar}>
        <label className={styles.filter}>
          <span>編集者</span>
          <select data-autofocus value={author} onChange={(e) => setAuthor(e.target.value)}>
            <option value="">すべて</option>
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
            title="各記録は前の記録のハッシュを含みます。ファイルの外で書き換えられると、つながりが切れます。"
          >
            {loaded.verified ? "記録のつながり: 正常" : "書き換えの跡があります"}
          </span>
        )}
        <span className={styles.count}>
          {loaded
            ? loaded.total > loaded.records.length
              ? `新しい ${loaded.records.length} 件を表示（全 ${loaded.total} 件）`
              : `${records.length} 件`
            : ""}
        </span>
      </div>
      <ol className={styles.list}>
        {!loaded && <li className={styles.empty}>読み込み中…</li>}
        {loaded && records.length === 0 && (
          <li className={styles.empty}>
            {loaded.records.length === 0 ? "まだ変更の記録はありません。" : "この編集者の記録はありません。"}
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
                    移動
                  </button>
                )}
              </div>
            ))}
            {r.omitted > 0 && <p className={styles.omitted}>ほか {r.omitted} 件の発話は省略</p>}
          </li>
        ))}
      </ol>
      <p className={styles.hint}>
        編集者名は名乗りで、本人確認ではありません。認識し直しによる変更は記録しません。記録は新しい 5000 件まで残します。
      </p>
      {segmentId !== null && (
        <div className={styles.actions}>
          <Button disabled={empty} onClick={() => onExportCsv(records)}>
            CSV に書き出す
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
        <span className={styles.tag}>追加</span>
        <ins>{after ?? ""}</ins>
      </p>
    );
  }
  if (after === undefined) {
    return (
      <p className={styles.diff}>
        <span className={styles.tag}>削除</span>
        <del>{before}</del>
      </p>
    );
  }
  if (before === after) {
    return (
      <p className={`${styles.diff} ${styles.same}`}>
        <span className={styles.tag}>本文は同じ</span>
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
