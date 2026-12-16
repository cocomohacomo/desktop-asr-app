import type { SegmentView } from "@desktop-asr/contract";
import type { ChunkProgress } from "../app/chunkFeedback.ts";
import { excerpt } from "../app/chunkFeedback.ts";
import { formatShort } from "../app/format.ts";
import styles from "./ChunkList.module.css";

export type LiveState = "recording" | "running" | "idle";

const LIVE_LABEL: Record<LiveState, string> = {
  recording: "録音中",
  running: "認識中",
  idle: "待機中",
};

export interface ChunkLiveSummaryProps {
  state: LiveState;
  progress: ChunkProgress;
  /** 認識途中の本文の末尾（無ければ直近の確定を出す）。 */
  partialText: string | null;
  lastSegment: SegmentView | null;
  sampleRate: number;
  onShowErrors: () => void;
  onJumpToSegment?: (segmentId: string) => void;
}

/**
 * 左ペインの上の「今の認識」（R2）。状態・進み・認識途中の 1 行（D-1: 抜粋だけ。全文は本文に出す）。
 * 読み上げは進みの数だけ（認識途中の本文は変わり続けるので読み上げない, R7）。
 */
export function ChunkLiveSummary({
  state,
  progress,
  partialText,
  lastSegment,
  sampleRate,
  onShowErrors,
  onJumpToSegment,
}: ChunkLiveSummaryProps) {
  return (
    <section className={styles.live} aria-label="今の認識">
      <div className={styles.liveHead}>
        <span className={`${styles.dot} ${styles[`dot_${state}`]}`} />
        <span className={styles.liveState}>{LIVE_LABEL[state]}</span>
        <span className={styles.liveCount} aria-live="polite">
          認識済み {progress.recognized} / {progress.total}
        </span>
      </div>
      <div
        className={styles.bar}
        role="progressbar"
        aria-label="認識済みのチャンク"
        aria-valuemin={0}
        aria-valuemax={progress.total}
        aria-valuenow={progress.recognized}
      >
        <span style={{ width: `${Math.round(progress.ratio * 100)}%` }} />
      </div>
      {(progress.recognizing > 0 || progress.error > 0) && (
        <div className={styles.liveChips}>
          {progress.recognizing > 0 && (
            <span className={styles.chipRunning}>
              認識中 {progress.recognizing}
            </span>
          )}
          {progress.error > 0 && (
            <button
              type="button"
              className={styles.chipError}
              onClick={onShowErrors}
            >
              エラー {progress.error}
            </button>
          )}
        </div>
      )}
      {partialText ? (
        <p className={styles.partial}>
          <span className={styles.partialLabel}>認識途中</span>
          {partialText}
        </p>
      ) : lastSegment ? (
        <button
          type="button"
          className={styles.lastFinal}
          onClick={() => onJumpToSegment?.(lastSegment.id)}
        >
          <span className={styles.partialLabel}>
            直近の確定 · {formatShort(lastSegment.start, sampleRate)}
          </span>
          {excerpt(lastSegment.text, 48) || "（本文なし）"}
        </button>
      ) : (
        <p className={styles.partialEmpty}>
          録音か文字起こしを始めると、ここに認識の様子が流れます。
        </p>
      )}
    </section>
  );
}
