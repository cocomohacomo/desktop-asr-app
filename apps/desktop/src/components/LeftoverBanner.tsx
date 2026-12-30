import type { CommandResult, Command, LeftoverView } from "@desktop-asr/contract";
import { Button } from "./Button.tsx";
import styles from "./LeftoverBanner.module.css";
import { tr } from "../i18n.ts";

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
    <section className={styles.banner} aria-label={tr("leftoverBanner.label")}>
      <h2 className={styles.title}>{tr("leftoverBanner.text")}</h2>
      <p className={styles.summary}>
        {tr("leftoverBanner.text2")}
      </p>
      <ul className={styles.list}>
        {leftovers.map((item) => (
          <li key={item.id} className={styles.item}>
            <div>
              <div className={styles.target}>{item.target}</div>
              <div className={styles.meta}>
                {item.verified
                  ? tr("leftoverBanner.text4", { updatedAt: item.updatedAt ?? tr("leftoverBanner.text3") })
                  : tr("leftoverBanner.text6", { problem: item.problem ?? tr("leftoverBanner.text5") })}
              </div>
            </div>
            <div className={styles.actions}>
              <Button
                variant="primary"
                disabled={!item.verified}
                onClick={() => onRecover(item.id)}
              >
                {tr("leftoverBanner.text7")}
              </Button>
              <Button
                onClick={() =>
                  void onCommand({
                    type: "DiscardLeftover",
                    leftoverId: item.id,
                  })
                }
              >
                {tr("leftoverBanner.text8")}
              </Button>
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}
