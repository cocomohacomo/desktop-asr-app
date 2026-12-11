import type { Command, RecoveryView } from "@desktop-asr/contract";
import { formatDateTime } from "../app/format.ts";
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

function isEdits(recovery: RecoveryView): boolean {
  return recovery.kind === "edits";
}

function durationLabel(recovery: RecoveryView): string {
  const seconds = Math.floor(recovery.frames / Math.max(1, recovery.sampleRate));
  const m = Math.floor(seconds / 60);
  const s = seconds % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

function metaLine(item: RecoveryView): string {
  if (item.problem) return `復旧不可 · ${item.problem}`;
  if (isEdits(item)) {
    const parts = [
      "未保存の編集",
      item.title ? `題名 ${item.title}` : null,
      item.projectPath ? `元 ${item.projectPath}` : "新規相当（保存先なし）",
      item.createdAt ? `最終記録 ${formatDateTime(item.createdAt)}` : null,
    ];
    return parts.filter(Boolean).join(" · ");
  }
  const parts = [
    `録音 · 有効長 ${durationLabel(item)}`,
    `${item.sampleRate} Hz / ch${item.channels}`,
    item.discardedBytes > 0
      ? "最後の数秒が失われた可能性があります"
      : null,
    item.createdAt ? `開始 ${item.createdAt}` : null,
  ];
  return parts.filter(Boolean).join(" · ");
}

/** APP-17: 残った録音・未保存の編集（v0.20）。 */
export function RecoveryBanner({
  recoveries,
  onApply,
  onDefer,
  onDelete,
}: RecoveryBannerProps) {
  const [pendingDelete, setPendingDelete] = useState<string | null>(null);
  if (recoveries.length === 0) return null;

  const pending = recoveries.find((r) => r.id === pendingDelete) ?? null;
  const deleteIsEdits = pending ? isEdits(pending) : false;

  return (
    <section className={styles.banner} aria-label="残った録音と編集">
      <h2 className={styles.title}>残った録音・未保存の編集があります</h2>
      <p className={styles.summary}>
        前回の異常終了で残ったデータを確認できます。録音と編集を分けて表示します。問題があるものは削除だけできます。
      </p>
      <ul className={styles.list}>
        {recoveries.map((item) => (
          <li key={item.id} className={styles.item}>
            <div>
              <div className={styles.target}>
                {isEdits(item)
                  ? item.title ?? item.projectPath ?? item.path
                  : item.path}
              </div>
              <div className={styles.meta}>{metaLine(item)}</div>
            </div>
            <div className={styles.actions}>
              {!item.problem && (
                <>
                  <Button
                    variant="primary"
                    onClick={() => onApply(item.id)}
                  >
                    {isEdits(item) ? "編集を戻す" : "復旧して開く"}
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
          title={
            deleteIsEdits
              ? "未保存の編集を削除します"
              : "残った録音を削除します"
          }
          body={
            deleteIsEdits
              ? "この編集の記録は元に戻せません。\n" +
                "必要な場合は先に「編集を戻す」を選んでください。"
              : "この録音ファイルは元に戻せません。\n" +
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
