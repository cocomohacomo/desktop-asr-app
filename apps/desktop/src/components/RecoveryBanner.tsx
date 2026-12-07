import type { Command, RecoveryView } from "@desktop-asr/contract";
import { useState } from "react";
import { Button } from "./Button.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import styles from "./LeftoverBanner.module.css";

export interface RecoveryBannerProps {
  recoveries: RecoveryView[];
  onApply: (recoveryId: string) => void;
  onDefer: (recoveryId: string) => void;
  onDelete: (recoveryId: string) => void;
  onCommand?: (command: Command) => Promise<unknown>;
}

function durationLabel(recovery: RecoveryView): string {
  const seconds = Math.floor(recovery.frames / Math.max(1, recovery.sampleRate));
  const m = Math.floor(seconds / 60);
  const s = seconds % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

/** APP-17: 異常終了で残った録音。 */
export function RecoveryBanner({
  recoveries,
  onApply,
  onDefer,
  onDelete,
}: RecoveryBannerProps) {
  const [pendingDelete, setPendingDelete] = useState<string | null>(null);
  if (recoveries.length === 0) return null;

  return (
    <section className={styles.banner} aria-label="残った録音">
      <h2 className={styles.title}>残った録音があります</h2>
      <p className={styles.summary}>
        前回の異常終了で録音ファイルが残っています。開けるものは復旧、問題があるものは削除だけできます。
      </p>
      <ul className={styles.list}>
        {recoveries.map((item) => (
          <li key={item.id} className={styles.item}>
            <div>
              <div className={styles.target}>{item.path}</div>
              <div className={styles.meta}>
                {item.problem
                  ? `復旧不可 · ${item.problem}`
                  : `有効長 ${durationLabel(item)} · ${item.sampleRate} Hz / ch${item.channels}`}
                {item.discardedBytes > 0 &&
                  " · 最後の数秒が失われた可能性があります"}
                {item.createdAt ? ` · 開始 ${item.createdAt}` : ""}
              </div>
            </div>
            <div className={styles.actions}>
              {!item.problem && (
                <>
                  <Button
                    variant="primary"
                    onClick={() => onApply(item.id)}
                  >
                    復旧して開く
                  </Button>
                  <Button onClick={() => onDefer(item.id)}>後で</Button>
                </>
              )}
              <Button onClick={() => setPendingDelete(item.id)}>削除</Button>
            </div>
          </li>
        ))}
      </ul>
      {pendingDelete && (
        <ConfirmDialog
          title="残った録音を削除します"
          body={
            "この録音ファイルは元に戻せません。\n" +
            "必要な場合は先に「復旧して開く」を選んでください。"
          }
          confirmLabel="削除する"
          onCancel={() => setPendingDelete(null)}
          onConfirm={() => {
            onDelete(pendingDelete);
            setPendingDelete(null);
          }}
        />
      )}
    </section>
  );
}
