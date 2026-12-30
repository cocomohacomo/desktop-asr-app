import { t } from "../locales/index.ts";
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
      title: t("recoveryBanner.deleteLinkedTitle"),
      body:
        t("recoveryBanner.deleteLinkedBody"),
    };
  }
  if (isEdits(recovery)) {
    return {
      title: t("recoveryBanner.deleteEditsTitle"),
      body:
        t("recoveryBanner.deleteEditsBody"),
    };
  }
  return {
    title: t("recoveryBanner.deleteRecordingTitle"),
    body:
      t("recoveryBanner.deleteRecordingBody"),
  };
}

function durationLabel(recovery: RecoveryView): string {
  const seconds = Math.floor(recovery.frames / Math.max(1, recovery.sampleRate));
  const m = Math.floor(seconds / 60);
  const s = seconds % 60;
  return `${m}:${String(s).padStart(2, "0")}`;
}

function metaLine(item: RecoveryView): string {
  if (item.problem) return t("recoveryBanner.metaLine", { problem: item.problem });
  if (isEdits(item)) {
    const parts = [
      t("recoveryBanner.edits"),
      item.title ? t("recoveryBanner.titleOf", { title: item.title }) : null,
      item.projectPath ? t("recoveryBanner.originalPath", { projectPath: item.projectPath }) : t("recoveryBanner.noDestination"),
      item.createdAt ? t("recoveryBanner.lastRecord", { createdAt: formatDateTime(item.createdAt) }) : null,
    ];
    return parts.filter(Boolean).join(" · ");
  }
  const parts = [
    t("recoveryBanner.validLength", { kind: isLinked(item) ? t("recoveryBanner.recordingWithText") : t("recoveryBanner.recording"), length: durationLabel(item) }),
    `${item.sampleRate} Hz / ch${item.channels}`,
    item.discardedBytes > 0
      ? t("recoveryBanner.mayLoseEnd")
      : null,
    item.createdAt ? t("recoveryBanner.startedAt", { createdAt: formatDateTime(item.createdAt) }) : null,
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
    <section className={styles.banner} aria-label={t("recoveryBanner.ariaLabel")}>
      <h2 className={styles.title}>{t("recoveryBanner.title")}</h2>
      <p className={styles.summary}>
        {t("recoveryBanner.body")}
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
                    {isEdits(item) ? t("recoveryBanner.restoreEdits") : t("recoveryBanner.recover")}
                  </Button>
                  <Button onClick={() => onDefer(item.id)}>{t("recoveryBanner.later")}</Button>
                </>
              )}
              <Button onClick={() => setPendingDelete(item.id)}>{t("common.delete")}</Button>
            </div>
          </li>
        ))}
      </ul>
      {pending && (
        <ConfirmDialog
          {...deleteText(pending)}
          confirmLabel={t("common.deleteConfirm")}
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
