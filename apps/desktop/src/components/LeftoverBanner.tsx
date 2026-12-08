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
    <section className={styles.banner} aria-label="復旧データ">
      <h2 className={styles.title}>復旧データがあります</h2>
      <p className={styles.summary}>
        前回の保存が途中で止まった可能性があります。検証に通ったものだけ回収できます。
        破棄すると一時ファイルは削除され、復元できません。
      </p>
      <ul className={styles.list}>
        {leftovers.map((item) => (
          <li key={item.id} className={styles.item}>
            <div>
              <div className={styles.target}>{item.target}</div>
              <div className={styles.meta}>
                {item.verified
                  ? `回収可能 · 更新 ${item.updatedAt ?? "不明"}`
                  : `回収不可 · ${item.problem ?? "検証失敗"}`}
              </div>
            </div>
            <div className={styles.actions}>
              <Button
                variant="primary"
                disabled={!item.verified}
                onClick={() => onRecover(item.id)}
              >
                回収して開く
              </Button>
              <Button
                onClick={() =>
                  void onCommand({
                    type: "DiscardLeftover",
                    leftoverId: item.id,
                  })
                }
              >
                破棄
              </Button>
            </div>
          </li>
        ))}
      </ul>
    </section>
  );
}
