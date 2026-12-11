import type { EngineDetailRow } from "../app/engineDetails.ts";
import styles from "./EngineDetails.module.css";

/** エンジン状態の詳細（UX-14）。制限中の機能は理由と解除条件を出す。 */
export function EngineDetails({ rows }: { rows: EngineDetailRow[] }) {
  if (rows.length === 0) return null;
  return (
    <ul className={styles.list} aria-label="エンジンの状態">
      {rows.map((row) => (
        <li key={row.label} className={styles.row}>
          <div className={styles.head}>
            <span className={styles.label}>{row.label}</span>
            <span className={[styles.state, styles[row.tone]].join(" ")}>
              {row.stateLabel}
            </span>
          </div>
          {row.detail && <span className={styles.detail}>{row.detail}</span>}
          {row.remedy && (
            <span className={styles.remedy}>解除: {row.remedy}</span>
          )}
        </li>
      ))}
    </ul>
  );
}
