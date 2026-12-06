import type {
  ChunkView,
  DocumentView,
  RepresentativeSpeakerView,
} from "@desktop-asr/contract";
import styles from "./ChunkList.module.css";

export interface ChunkListProps {
  document: DocumentView | null;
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

/** Left / ChunkList（APP-01）。 */
export function ChunkList({ document }: ChunkListProps) {
  const rate = document?.audio?.sampleRate ?? 16_000;
  const names = new Map(
    (document?.speakers ?? []).map((s) => [s.id, s.name] as const),
  );
  return (
    <aside className={styles.pane} aria-label="チャンク一覧">
      <div className={styles.header}>チャンク</div>
      <ol className={styles.list}>
        {(document?.chunks ?? []).map((chunk, index) => (
          <li key={chunk.id} className={styles.item}>
            <span className={styles.num}>{index + 1}</span>
            <div className={styles.meta}>
              <span className={styles.time}>{formatRange(chunk, rate)}</span>
              <span className={styles.speaker}>
                {speakerLabel(chunk.representativeSpeaker, names)} · {chunk.state}
              </span>
            </div>
          </li>
        ))}
      </ol>
    </aside>
  );
}
