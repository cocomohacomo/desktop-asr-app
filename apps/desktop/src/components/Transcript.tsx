import type { DocumentView, SegmentView } from "@desktop-asr/contract";
import styles from "./Transcript.module.css";

export interface TranscriptProps {
  document: DocumentView | null;
}

function primarySpeaker(
  segment: SegmentView,
  names: Map<string, string>,
): string {
  const first = segment.speakerSpans[0]?.speakerId;
  if (!first) return "未割当";
  return names.get(first) ?? "話者";
}

function formatStart(samples: number, rate: number): string {
  const total = Math.floor(samples / rate);
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${String(m).padStart(2, "0")}:${String(s).padStart(2, "0")}`;
}

/** Editor / Transcript。Partial/Final は本文のみ（R4）。 */
export function Transcript({ document }: TranscriptProps) {
  const rate = document?.audio?.sampleRate ?? 16_000;
  const names = new Map(
    (document?.speakers ?? []).map((s) => [s.id, s.name] as const),
  );
  return (
    <section className={styles.pane} aria-label="本文">
      <div className={styles.toolbar}>本文 · 話者 / 時刻表示 ON</div>
      <div className={styles.body}>
        {(document?.segments ?? []).map((segment) => {
          const classes = [
            styles.segment,
            segment.locked ? styles.locked : "",
            segment.editProtected ? styles.protected : "",
          ]
            .filter(Boolean)
            .join(" ");
          return (
            <article key={segment.id} className={classes}>
              <span className={styles.time}>
                {formatStart(segment.start, rate)}
              </span>
              <span className={styles.speaker}>
                {primarySpeaker(segment, names)}
              </span>
              <div>
                <p className={styles.text}>{segment.text}</p>
                {segment.autoReplaced && (
                  <span className={styles.hint}>
                    自動で
                    {segment.autoReplaced.kind === "normalized"
                      ? "正文化"
                      : "補正"}
                    しました（Undoで戻せます）
                  </span>
                )}
                {segment.suggestions.length > 0 && (
                  <span className={styles.hint}>
                    提案 {segment.suggestions.length} 件（明示適用のみ）
                  </span>
                )}
              </div>
            </article>
          );
        })}
      </div>
    </section>
  );
}
