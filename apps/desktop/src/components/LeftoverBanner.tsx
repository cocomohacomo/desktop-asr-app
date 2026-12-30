import { t } from "../locales/index.ts";
import type { CommandResult, Command, LeftoverView } from "@desktop-asr/contract";
import { Button } from "./Button.tsx";
import styles from "./LeftoverBanner.module.css";

export interface LeftoverBannerProps {
  leftovers: LeftoverView[];
  onCommand: (command: Command) => Promise<CommandResult>;
  onRecover: (leftoverId: string) => void;
}

/** APP-17: 残存一時ファイルの状態・影響・次の操作。 */
export function LeftoverBanner({
  leftovers,
  onCommand,
  onRecover,
}: LeftoverBannerProps) {
  if (leftovers.length === 0) return null;
  return (
    <section className={styles.banner} aria-label={t("leftoverBanner.ariaLabel")}>
      <h2 className={styles.title}>{t("leftoverBanner.title")}</h2>
      <p className={styles.summary}>
        {t("leftoverBanner.body")}
      </p>
      <ul className={styles.list}>
        {leftovers.map((item) => (
          <li key={item.id} className={styles.item}>
            <div>
              <div className={styles.target}>{item.target}</div>
              <div className={styles.meta}>
                {item.verified
                  ? t("leftoverBanner.recoverable", { updatedAt: item.updatedAt ?? t("leftoverBanner.unknown") })
                  : t("leftoverBanner.unrecoverable", { problem: item.problem ?? t("leftoverBanner.checkFailed") })}
              </div>
            </div>
            <div className={styles.actions}>
              <Button
                variant="primary"
                disabled={!item.verified}
                onClick={() => onRecover(item.id)}
              >
                {t("leftoverBanner.recover")}
              </Button>
              <Button
                onClick={() =>
                  void onCommand({
                    type: "DiscardLeftover",
                    leftoverId: item.id,
                  })
                }
              >
                {t("leftoverBanner.discard")}
              </Button>
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}
