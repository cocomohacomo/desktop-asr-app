import type { Command, RecoveryView } from "@desktop-asr/contract";
import { formatDateTime } from "../app/format.ts";
import { useState } from "react";
import { Button } from "./Button.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import styles from "./LeftoverBanner.module.css";
import { tr } from "../i18n.ts";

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
      title: tr("recoveryBanner.deleteTextTitle"),
      body:
        tr("recoveryBanner.deleteTextBody"),
    };
  }
  if (isEdits(recovery)) {
    return {
      title: tr("recoveryBanner.deleteTextTitle2"),
      body:
        tr("recoveryBanner.deleteTextBody2"),
    };
  }
  return {
    title: tr("recoveryBanner.deleteTextTitle3"),
    body:
      tr("recoveryBanner.deleteTextBody3"),
  };
}

function durationLabel(recovery: RecoveryView): string {
  const seconds = Math.floor(recovery.frames / Math.max(1, recovery.sampleRate));
  const m = Math.floor(seconds / 60);
  const s = seconds % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

function metaLine(item: RecoveryView): string {
  if (item.problem) return tr("recoveryBanner.metaLine", { problem: item.problem });
  if (isEdits(item)) {
    const parts = [
      tr("recoveryBanner.metaLineParts"),
      item.title ? tr("recoveryBanner.metaLineParts2", { title: item.title }) : null,
      item.projectPath ? tr("recoveryBanner.metaLineParts3", { projectPath: item.projectPath }) : tr("recoveryBanner.metaLineParts4"),
      item.createdAt ? tr("recoveryBanner.metaLineParts5", { dateTime: formatDateTime(item.createdAt) }) : null,
    ];
    return parts.filter(Boolean).join(" · ");
  }
  const parts = [
    tr("recoveryBanner.metaLineParts7", { value: isLinked(item) ? tr("recoveryBanner.metaLineParts6") : tr("common.recording"), durationLabel: durationLabel(item) }),
    `${item.sampleRate} Hz / ch${item.channels}`,
    item.discardedBytes > 0
      ? tr("recoveryBanner.metaLineParts8")
      : null,
    item.createdAt ? tr("recoveryBanner.metaLineParts9", { createdAt: formatDateTime(item.createdAt) }) : null,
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
    <section className={styles.banner} aria-label={tr("recoveryBanner.label")}>
      <h2 className={styles.title}>{tr("recoveryBanner.text")}</h2>
      <p className={styles.summary}>
        {tr("recoveryBanner.text2")}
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
                    {isEdits(item) ? tr("recoveryBanner.text3") : tr("recoveryBanner.text4")}
                  </Button>
                  <Button onClick={() => onDefer(item.id)}>{tr("recoveryBanner.text5")}</Button>
                </>
              )}
              <Button onClick={() => setPendingDelete(item.id)}>{tr("common.delete")}</Button>
            </div>
          </li>
        ))}
      </ul>
      {pending && (
        <ConfirmDialog
          {...deleteText(pending)}
          confirmLabel={tr("common.doDelete")}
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
