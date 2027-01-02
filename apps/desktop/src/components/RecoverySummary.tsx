import type { LeftoverView, RecoveryView } from "@desktop-asr/contract";
import { Button } from "./Button.tsx";
import styles from "./RecoverySummary.module.css";
import { tr } from "../i18n.ts";

export interface RecoverySummaryProps {
  recoveries: RecoveryView[];
  leftovers: LeftoverView[];
  onGoHome: () => void;
}

/**
 * 編集画面用の固定高さバー（§15.1）。
 * ページ全体を押し出さず、一覧はホームへ。
 */
export function RecoverySummary({
  recoveries,
  leftovers,
  onGoHome,
}: RecoverySummaryProps) {
  const recoveryCount = recoveries.length;
  const leftoverCount = leftovers.length;
  if (recoveryCount === 0 && leftoverCount === 0) return null;

  const parts: string[] = [];
  if (recoveryCount > 0) {
    parts.push(tr("recoverySummary.push", { recoveryCount }));
  }
  if (leftoverCount > 0) {
    parts.push(tr("recoverySummary.push2", { leftoverCount }));
  }

  return (
    <section className={styles.bar} aria-label={tr("recoverySummary.label")}>
      <p className={styles.text}>
        {tr("recoverySummary.text", { list: parts.join(" · ") })}
      </p>
      <Button variant="primary" onClick={onGoHome}>
        {tr("recoverySummary.text2")}
      </Button>
    </section>
  );
}
