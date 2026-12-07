import type { LeftoverView, RecoveryView } from "@desktop-asr/contract";
import { Button } from "./Button.tsx";
import styles from "./LeftoverBanner.module.css";

export interface RecoverySummaryProps {
  recoveries: RecoveryView[];
  leftovers: LeftoverView[];
  onGoHome: () => void;
}

/**
 * 編集画面用のコンパクト表示（§13.1）。
 * 全一覧はホームへ。ヘッダー押し出しを防ぐ。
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
    <section className={styles.banner} aria-label="復旧データの要約">
      <p className={styles.summary}>
        {parts.join(" · ")}があります。一覧はホームで確認してください。
      </p>
      <div className={styles.item}>
        <Button variant="primary" onClick={onGoHome}>
          ホームで確認
        </Button>
      </div>
    </section>
  );
}
