import {
  progressDetail,
  progressPercent,
  progressVerb,
  type FileProgress,
} from "../app/fileProgress.ts";
import styles from "./FileProgressLabel.module.css";

/** 「保存中 42%」と細い棒。測れない段階は割合を出さず、棒を動かして実行中だけを示す。 */
export function FileProgressLabel({ progress }: { progress: FileProgress }) {
  const percent = progressPercent(progress);
  const verb = progressVerb(progress);
  return (
    <span
      className={styles.progress}
      role="progressbar"
      aria-label={`${verb}: ${progress.name}`}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={percent ?? undefined}
      title={progressDetail(progress)}
    >
      <span className={styles.text}>
        {verb}
        <span className={styles.percent}>{percent === null ? "…" : `${percent}%`}</span>
      </span>
      <span className={styles.track} aria-hidden="true">
        <span
          className={percent === null ? styles.running : styles.bar}
          style={percent === null ? undefined : { width: `${percent}%` }}
        />
      </span>
    </span>
  );
}
