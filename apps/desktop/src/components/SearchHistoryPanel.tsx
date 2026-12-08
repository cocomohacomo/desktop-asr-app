import type { CommandResult, Command, DocumentView, ProjectView } from "@desktop-asr/contract";
import { useMemo, useState } from "react";
import { Button } from "./Button.tsx";
import styles from "./SearchHistoryPanel.module.css";

export interface SearchHistoryPanelProps {
  document: DocumentView | null;
  project: ProjectView | null;
  onCommand: (command: Command) => Promise<CommandResult>;
  onJumpToSegment: (segmentId: string) => void;
}

/** APP-11: 本文検索と Revision 履歴。 */
export function SearchHistoryPanel({
  document,
  project,
  onCommand,
  onJumpToSegment,
}: SearchHistoryPanelProps) {
  const [query, setQuery] = useState("");
  const results = useMemo(() => {
    const q = query.trim();
    if (!q || !document) return [];
    return document.segments
      .filter((s) => s.text.includes(q))
      .slice(0, 50)
      .map((s) => ({
        id: s.id,
        text: s.text,
        start: s.start,
      }));
  }, [document, query]);

  return (
    <section className={styles.panel} aria-label="検索と履歴">
      <h2 className={styles.title}>検索・履歴</h2>
      <label className={styles.field}>
        本文検索
        <input
          className={styles.input}
          value={query}
          placeholder="語句を入力"
          onChange={(e) => setQuery(e.target.value)}
        />
      </label>
      <ul className={styles.list}>
        {results.map((hit) => (
          <li key={hit.id} className={styles.row}>
            <button
              type="button"
              className={styles.hit}
              onClick={() => onJumpToSegment(hit.id)}
            >
              {hit.text}
            </button>
          </li>
        ))}
        {query.trim() && results.length === 0 && (
          <li className={styles.empty}>一致なし</li>
        )}
      </ul>

      <h3 className={styles.subtitle}>保存履歴</h3>
      <p className={styles.note}>
        Undo/Redo とは別の永続 Revision。復元は基点の変更で、新規 Revision は作りません。
      </p>
      <ul className={styles.list}>
        {(project?.revisions ?? []).map((rev) => (
          <li key={rev.id} className={styles.row}>
            <span>
              世代 {rev.generation} · {rev.createdAt}
              {rev.note ? ` · ${rev.note}` : ""}
            </span>
            <Button
              onClick={() =>
                void onCommand({
                  type: "RestoreRevision",
                  revisionId: rev.id,
                })
              }
            >
              基点にする
            </Button>
          </li>
        ))}
        {(project?.revisions.length ?? 0) === 0 && (
          <li className={styles.empty}>履歴はまだありません</li>
        )}
      </ul>
    </section>
  );
}
