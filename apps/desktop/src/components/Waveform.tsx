import type { DocumentView } from "@desktop-asr/contract";
import styles from "./Waveform.module.css";

export interface WaveformProps {
  document: DocumentView | null;
}

/** Editor / Vertical waveform（ピークは後続の RequestWaveform）。 */
export function Waveform({ document }: WaveformProps) {
  const chunks = document?.chunks ?? [];
  const total = document?.audio?.totalSamples ?? 1;
  return (
    <aside className={styles.pane} aria-label="縦型波形">
      <div className={styles.header}>波形 · 本文に同期</div>
      <div className={styles.canvas}>
        <div className={styles.lane} />
        {chunks.slice(0, 40).map((chunk) => {
          const top = (chunk.start / total) * 100;
          return (
            <div
              key={chunk.id}
              className={styles.chunkMark}
              style={{ top: `${top}%` }}
              title={`Chunk ${chunk.id}`}
            />
          );
        })}
        <div className={styles.note}>
          上→下に時間進行。ピークタイルは契約 v0.8 の問い合わせで描画。
        </div>
      </div>
    </aside>
  );
}
