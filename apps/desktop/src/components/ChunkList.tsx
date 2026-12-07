import type {
  ChunkView,
  Command,
  DocumentView,
  RecognitionLock,
  RepresentativeSpeakerView,
} from "@desktop-asr/contract";
import { useState, type KeyboardEvent } from "react";
import { Button } from "./Button.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import styles from "./ChunkList.module.css";

export interface ChunkListProps {
  document: DocumentView | null;
  recognitionLocks: RecognitionLock[];
  compact?: boolean;
  readOnly?: boolean;
  onCommand: (command: Command) => Promise<unknown>;
}

function formatRange(chunk: ChunkView, rate: number): string {
  const start = (chunk.start / rate).toFixed(1);
  const end = (chunk.end / rate).toFixed(1);
  return `${start}–${end}s`;
}

function speakerLabel(
  speaker: RepresentativeSpeakerView,
  names: Map<string, string>,
): string {
  switch (speaker.kind) {
    case "single":
      return names.get(speaker.id) ?? "話者";
    case "mixed":
      return `複数（${speaker.ids.length}）`;
    case "unknown":
      return "不明";
  }
}

function areAdjacent(
  chunks: ChunkView[],
  selectedIds: string[],
): boolean {
  if (selectedIds.length < 2) return false;
  const indices = selectedIds
    .map((id) => chunks.findIndex((c) => c.id === id))
    .filter((i) => i >= 0)
    .sort((a, b) => a - b);
  if (indices.length < 2) return false;
  for (let i = 1; i < indices.length; i += 1) {
    if (indices[i] !== indices[i - 1]! + 1) return false;
  }
  return true;
}

/** Left / ChunkList（APP-01 / APP-05 再認識・MergeChunks）。 */
export function ChunkList({
  document,
  recognitionLocks,
  compact = false,
  readOnly = false,
  onCommand,
}: ChunkListProps) {
  const rate = document?.audio?.sampleRate ?? 16_000;
  const chunks = document?.chunks ?? [];
  const names = new Map(
    (document?.speakers ?? []).map((s) => [s.id, s.name] as const),
  );
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [focusIndex, setFocusIndex] = useState(0);
  const [confirmOpen, setConfirmOpen] = useState(false);
  const [mergeError, setMergeError] = useState<string | null>(null);

  const toggle = (chunkId: string) => {
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(chunkId)) next.delete(chunkId);
      else next.add(chunkId);
      return next;
    });
  };

  const canMerge = areAdjacent(chunks, [...selected]);

  const mergeSelected = async () => {
    if (!document || !canMerge) {
      setMergeError("隣り合う Chunk だけ結合できます。");
      return;
    }
    setMergeError(null);
    const result = await onCommand({
      type: "MergeChunks",
      baseDocRevision: document.docRevision,
      chunkIds: [...selected],
    });
    if (
      result &&
      typeof result === "object" &&
      "status" in result &&
      result.status === "rejected" &&
      "message" in result
    ) {
      setMergeError(String(result.message));
      return;
    }
    setSelected(new Set());
  };

  const onListKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (compact || chunks.length === 0) return;
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setFocusIndex((i) => Math.min(chunks.length - 1, i + 1));
    }
    if (event.key === "ArrowUp") {
      event.preventDefault();
      setFocusIndex((i) => Math.max(0, i - 1));
    }
    // 16.22.5 / 16.34.1: Shift+左右は Chunk 単位の選択拡張
    if (event.shiftKey && (event.key === "ArrowRight" || event.key === "ArrowLeft")) {
      event.preventDefault();
      const current = chunks[focusIndex];
      if (!current) return;
      const neighborIndex =
        event.key === "ArrowRight"
          ? Math.min(chunks.length - 1, focusIndex + 1)
          : Math.max(0, focusIndex - 1);
      const neighbor = chunks[neighborIndex];
      if (!neighbor) return;
      setFocusIndex(neighborIndex);
      setSelected((prev) => {
        const next = new Set(prev);
        next.add(current.id);
        next.add(neighbor.id);
        return next;
      });
    }
    if (event.key === " " || event.key === "Enter") {
      const current = chunks[focusIndex];
      if (!current) return;
      if (event.key === " ") {
        event.preventDefault();
        toggle(current.id);
      }
      if (event.key === "Enter" && selected.size > 0) {
        event.preventDefault();
        setConfirmOpen(true);
      }
    }
    if (event.key.toLowerCase() === "m" && selected.size >= 2) {
      event.preventDefault();
      void mergeSelected();
    }
  };

  return (
    <aside
      className={compact ? `${styles.pane} ${styles.compact}` : styles.pane}
      aria-label="チャンク一覧"
      tabIndex={0}
      onKeyDown={onListKeyDown}
    >
      <div className={styles.header}>
        <span>チャンク</span>
        {!compact && (
          <span className={styles.headerActions}>
            <Button
              disabled={readOnly || selected.size < 2 || !canMerge}
              title={
                readOnly
                  ? "読み取り専用です"
                  : canMerge
                    ? "隣り合う Chunk を結合"
                    : "隣り合う Chunk を 2 件以上選んでください"
              }
              onClick={() => void mergeSelected()}
            >
              結合
            </Button>
            <Button
              variant="primary"
              disabled={readOnly || selected.size === 0}
              title={readOnly ? "読み取り専用です" : undefined}
              onClick={() => setConfirmOpen(true)}
            >
              再認識
            </Button>
          </span>
        )}
      </div>
      {mergeError && <p className={styles.error}>{mergeError}</p>}
      {recognitionLocks.length > 0 && (
        <div className={styles.lockBar}>
          {recognitionLocks.map((lock) => (
            <div key={lock.jobId} className={styles.lockItem}>
              <span>
                {lock.state === "cancelling" ? "取消中" : "再認識中"} ·{" "}
                {lock.lockedSegmentIds.length} Segment
              </span>
              {lock.state === "running" && (
                <Button
                  onClick={() =>
                    void onCommand({ type: "CancelJob", jobId: lock.jobId })
                  }
                >
                  取消
                </Button>
              )}
            </div>
          ))}
        </div>
      )}
      <ol className={styles.list} role="listbox" aria-multiselectable="true">
        {chunks.map((chunk, index) => {
          const checked = selected.has(chunk.id);
          const focused = index === focusIndex;
          return (
            <li
              key={chunk.id}
              className={[
                styles.item,
                focused ? styles.focused : "",
                checked ? styles.selected : "",
              ]
                .filter(Boolean)
                .join(" ")}
              role="option"
              aria-selected={checked}
              onClick={() => setFocusIndex(index)}
            >
              {!compact && (
                <input
                  type="checkbox"
                  checked={checked}
                  aria-label={`Chunk ${index + 1} を選択`}
                  onChange={() => toggle(chunk.id)}
                />
              )}
              <span className={styles.num}>{index + 1}</span>
              <div className={styles.meta}>
                <span className={styles.time}>
                  {formatRange(chunk, rate)}
                </span>
                {!compact && (
                  <span className={styles.speaker}>
                    {speakerLabel(chunk.representativeSpeaker, names)} ·{" "}
                    {chunk.state}
                  </span>
                )}
              </div>
            </li>
          );
        })}
      </ol>

      {confirmOpen && (
        <ConfirmDialog
          title="選択した Chunk を再認識します"
          body={
            `対象 Chunk: ${selected.size} 件。\n` +
            "関連 Segment は処理中ロックされ、完了まで編集できません。\n" +
            "音声原本は変更されず、認識結果だけが更新されます。"
          }
          confirmLabel="再認識を開始"
          onCancel={() => setConfirmOpen(false)}
          onConfirm={() => {
            setConfirmOpen(false);
            void onCommand({
              type: "RequestReRecognition",
              chunkIds: [...selected],
            });
            setSelected(new Set());
          }}
        />
      )}
    </aside>
  );
}
