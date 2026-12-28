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

/** 同じ録音から来た音声と文字（1 つの文書として戻す）。 */
function isLinked(recovery: RecoveryView): boolean {
  return recovery.kind === "recordingWithEdits";
}

/** 削除の確認。何が消えるかを種類ごとに示す。 */
function deleteText(recovery: RecoveryView): { title: string; body: string } {
  if (isLinked(recovery)) {
    return {
      title: "残った録音と文字を削除します",
      body:
        "録音した音声と文字起こしの両方を消します。元に戻せません。\n" +
        "必要な場合は先に「復旧して開く」を選んでください。",
    };
  }
  if (isEdits(recovery)) {
    return {
      title: "未保存の編集を削除します",
      body:
        "この編集の記録は元に戻せません。\n" +
        "必要な場合は先に「編集を戻す」を選んでください。",
    };
  }
  return {
    title: "残った録音を削除します",
    body:
      "この録音ファイルは元に戻せません。\n" +
      "必要な場合は先に「復旧して開く」を選んでください。",
  };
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
    `${isLinked(item) ? "録音と文字" : "録音"} · 有効長 ${durationLabel(item)}`,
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

  return (
    <section className={styles.banner} aria-label="残った録音と編集">
      <h2 className={styles.title}>残った録音・未保存の編集があります</h2>
      <p className={styles.summary}>
        前回の異常終了で残ったデータを確認できます。同じ録音の音声と文字は、1 つの文書として開きます。問題があるものは削除だけできます。
      </p>
      <ul className={styles.list}>
        {recoveries.map((item) => (
          <li key={item.id} className={styles.item}>
            <div>
              <div className={styles.target}>
                {isEdits(item)
                  ? item.title ?? item.projectPath ?? item.path
                  : isLinked(item)
                    ? (item.title ?? item.path)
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
      {pending && (
        <ConfirmDialog
          {...deleteText(pending)}
          confirmLabel="削除する"
          onCancel={() => setPendingDelete(null)}
          onConfirm={() => {
            onDelete(pending.id);
            setPendingDelete(null);
          }}
        />
      )}
    </section>
  );
}
