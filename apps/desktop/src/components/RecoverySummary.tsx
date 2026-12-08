import type { LeftoverView, RecoveryView } from "@desktop-asr/contract";
import { Button } from "./Button.tsx";
import styles from "./RecoverySummary.module.css";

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
    parts.push(`残った録音・編集 ${recoveryCount} 件`);
  }
  if (leftoverCount > 0) {
    parts.push(`残った一時ファイル ${leftoverCount} 件`);
  }

  return (
    <section className={styles.bar} aria-label="復旧データの要約">
      <p className={styles.text}>
        {parts.join(" · ")} · 一覧はホームで確認
      </p>
      <Button variant="primary" onClick={onGoHome}>
        ホームで確認
      </Button>
    </section>
  );
}
