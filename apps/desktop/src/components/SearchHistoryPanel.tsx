import type { CommandResult, Command, DocumentView, ProjectView } from "@desktop-asr/contract";
import { useMemo, useState } from "react";
import { formatClock, formatDateTime } from "../app/format.ts";
import { Button } from "./Button.tsx";
import { ListTree } from "lucide-react";
import { IconButton } from "./IconButton.tsx";
import { InfoTip } from "./InfoTip.tsx";
import styles from "./SearchHistoryPanel.module.css";

export interface SearchHistoryPanelProps {
  document: DocumentView | null;
  project: ProjectView | null;
  onCommand: (command: Command) => Promise<CommandResult>;
  onJumpToSegment: (segmentId: string) => void;
  /** チャンク・発話の表示に戻る（左ペインの見出し, D-4）。 */
  onBack?: () => void;
}

/** APP-11: 本文検索と Revision 履歴。 */
export function SearchHistoryPanel({
  document,
  project,
  onCommand,
  onJumpToSegment,
  onBack,
}: SearchHistoryPanelProps) {
  const [query, setQuery] = useState("");
  const rate = document?.audio?.sampleRate ?? 16_000;
  const revisions = project?.revisions ?? [];
  const latest = Math.max(0, ...revisions.map((r) => r.generation));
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
      <h2 className={styles.title}>
        検索・履歴
        <InfoTip label="検索・履歴の説明">
          プロジェクトの本文と保存された Revision を確認します。
        </InfoTip>
        {onBack && (
          <span className={styles.titleAction}>
            <IconButton
              icon={ListTree}
              label="チャンク・発話に戻る"
              onClick={onBack}
            />
          </span>
        )}
      </h2>
      <label className={styles.field}>
        本文を検索
        <input
          className={styles.input}
          value={query}
          placeholder="語句を入力"
          onChange={(e) => setQuery(e.target.value)}
        />
      </label>
      {query.trim() && (
        <p className={styles.count}>
          {results.length}件 · 現在のプロジェクト
        </p>
      )}
      <ul className={styles.list}>
        {results.map((hit) => (
          <li key={hit.id} className={styles.row}>
            <button
              type="button"
              className={styles.hit}
              onClick={() => onJumpToSegment(hit.id)}
            >
              <span className={styles.hitTime}>
                {formatClock(hit.start, rate)}
              </span>
              {hit.text}
            </button>
          </li>
        ))}
        {query.trim() && results.length === 0 && (
          <li className={styles.empty}>一致なし</li>
        )}
      </ul>

      <h3 className={styles.subtitle}>
        Revision 履歴
        <span className={styles.count}> {revisions.length}件 / 最大10件</span>
        <InfoTip label="Revision 履歴の説明">
          復元操作だけでは新しい Revision
          は作られません。セッション内の「元に戻す／やり直し」とは別です。
        </InfoTip>
      </h3>
      <ul className={styles.list}>
        {revisions.map((rev) => (
          <li key={rev.id} className={styles.row}>
            <span>
              R{String(rev.generation).padStart(3, "0")} ·{" "}
              {formatDateTime(rev.createdAt)}
              {rev.generation === latest ? " · 現在" : ""}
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
        {revisions.length === 0 && (
          <li className={styles.empty}>履歴はまだありません</li>
        )}
      </ul>
    </section>
  );
}
