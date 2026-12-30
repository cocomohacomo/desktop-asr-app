import { t } from "../locales/index.ts";
import type { EngineDetailRow } from "../app/engineDetails.ts";
import { InfoTip } from "./InfoTip.tsx";
import styles from "./EngineDetails.module.css";

const TONE_CLASS: Record<EngineDetailRow["tone"], string | undefined> = {
  ok: styles.ok,
  idle: styles.idle,
  busy: styles.busy,
  limited: styles.limited,
};

/**
 * エンジン状態の詳細（UX-14）。状態は点つきのバッジ（使える: 緑、待機・準備中: 黄、制限中: 赤）。
 * 制限中の機能は理由と解除条件を i に出す。
 */
export function EngineDetails({ rows }: { rows: EngineDetailRow[] }) {
  if (rows.length === 0) return null;
  return (
    <ul className={styles.list} aria-label={t("engineDetails.ariaLabel")}>
      {rows.map((row) => (
        <li key={row.label} className={styles.row}>
          <span className={styles.label}>
            {row.label}
            {(row.detail || row.remedy) && (
              <InfoTip
                label={t("engineDetails.label", { label: row.label })}
                tone={row.tone === "limited" ? "warn" : "info"}
              >
                {row.detail && <span>{row.detail}</span>}
                {row.remedy && <span>{t("engineDetails.remedy", { remedy: row.remedy })}</span>}
              </InfoTip>
            )}
          </span>
          <span className={[styles.state, TONE_CLASS[row.tone]].join(" ")}>
            {row.stateLabel}
          </span>
        </li>
      ))}
    </ul>
  );
}
