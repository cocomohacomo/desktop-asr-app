import type {
  ChunkView,
  Command,
  DocumentView,
  RecognitionLock,
  RepresentativeSpeakerView,
} from "@desktop-asr/contract";
import { useState } from "react";
import { Button } from "./Button.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import styles from "./ChunkList.module.css";

export interface ChunkListProps {
  document: DocumentView | null;
  recognitionLocks: RecognitionLock[];
  compact?: boolean;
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

/** Left / ChunkList（APP-01 / APP-05 再認識）。 */
export function ChunkList({
  document,
  recognitionLocks,
  compact = false,
  onCommand,
}: ChunkListProps) {
  const rate = document?.audio?.sampleRate ?? 16_000;
  const names = new Map(
    (document?.speakers ?? []).map((s) => [s.id, s.name] as const),
  );
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [confirmOpen, setConfirmOpen] = useState(false);

  const toggle = (chunkId: string) => {
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(chunkId)) next.delete(chunkId);
      else next.add(chunkId);
      return next;
    });
  };

  return (
    <aside
      className={compact ? `${styles.pane} ${styles.compact}` : styles.pane}
      aria-label="チャンク一覧"
    >
      <div className={styles.header}>
        <span>チャンク</span>
        {!compact && (
          <Button
            variant="primary"
            disabled={selected.size === 0}
            onClick={() => setConfirmOpen(true)}
          >
            再認識
          </Button>
        )}
      </div>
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
      <ol className={styles.list}>
        {(document?.chunks ?? []).map((chunk, index) => {
          const checked = selected.has(chunk.id);
          return (
            <li key={chunk.id} className={styles.item}>
              {!compact && (
                <input
                  type="checkbox"
                  checked={checked}
                  aria-label={`Chunk ${index + 1} を再認識対象にする`}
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
