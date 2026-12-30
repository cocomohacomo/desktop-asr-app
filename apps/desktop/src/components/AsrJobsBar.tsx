import { t } from "../locales/index.ts";
import { useState } from "react";
import type {
  AsrRecoveryCandidateView,
  Command,
  CommandResult,
  RecognitionLock,
} from "@desktop-asr/contract";
import { formatShort } from "../app/format.ts";
import { Button } from "./Button.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import styles from "./AsrJobsBar.module.css";

export interface AsrJobsBarProps {
  locks: readonly RecognitionLock[];
  candidates: readonly AsrRecoveryCandidateView[];
  rate: number;
  readOnly: boolean;
  onCommand: (command: Command) => Promise<CommandResult>;
}

function progressText(lock: RecognitionLock): string {
  if (lock.state === "cancelling") return t("asrJobsBar.cancelling");
  const p = lock.progress;
  if (p.kind === "determinate" && p.total > 0) {
    return `${Math.round((p.done / p.total) * 100)}%`;
  }
  return t("asrJobsBar.processing");
}

/** 前後の文脈に使う区間があるか（16.2 の前・対象・後）。 */
function contextText(lock: RecognitionLock): string {
  const parts = [
    lock.window.before.kind === "audio" ? t("asrJobsBar.before") : null,
    lock.window.after.kind === "audio" ? t("asrJobsBar.after") : null,
  ].filter(Boolean);
  return parts.length > 0 ? t("asrJobsBar.withContext", { parts: parts.join(t("asrJobsBar.separator")) }) : "";
}

/**
 * 編集画面の認識ジョブの帯: 実行中の再認識（進み具合と取り消し）と、
 * 前回中断した認識の復旧候補（復旧して続きを反映）。どちらも無いときは出さない。
 */
export function AsrJobsBar({ locks, candidates, rate, readOnly, onCommand }: AsrJobsBarProps) {
  // `active` は、認識中のままアプリが落ちた記録（まだ一度も復旧を始めていない）。
  const interrupted = candidates.filter(
    (c) => c.lifecycle === "active" || c.lifecycle === "interrupted",
  );
  const [pendingRecovery, setPendingRecovery] = useState<AsrRecoveryCandidateView | null>(null);
  if (locks.length === 0 && interrupted.length === 0) return null;
  return (
    <div className={styles.wrap}>
      {locks.map((lock) => (
        <section key={lock.jobId} className={styles.bar} aria-label={t("asrJobsBar.progressLabel")}>
          <p className={styles.text}>
            {t("asrJobsBar.progress", { start: formatShort(lock.lockedRange.start, rate), end: formatShort(lock.lockedRange.end, rate), lock: contextText(lock), count: lock.lockedSegmentIds.length, lock2: progressText(lock) })}
          </p>
          <Button
            disabled={lock.state === "cancelling"}
            onClick={() => void onCommand({ type: "CancelJob", jobId: lock.jobId })}
          >
            {t("asrJobsBar.cancel")}
          </Button>
        </section>
      ))}
      {interrupted.map((candidate) => (
        <section
          key={candidate.journalId}
          className={`${styles.bar} ${styles.warn}`}
          aria-label={t("asrJobsBar.interruptedLabel")}
        >
          <p className={styles.text}>
            {t("asrJobsBar.interrupted", { generation: candidate.generation })}
          </p>
          <Button
            variant="primary"
            disabled={readOnly}
            title={readOnly ? t("common.readOnlyReason") : undefined}
            onClick={() => setPendingRecovery(candidate)}
          >
            {t("asrJobsBar.recover")}
          </Button>
        </section>
      ))}
      {pendingRecovery && (
        <ConfirmDialog
          title={t("asrJobsBar.title")}
          body={t("asrJobsBar.body")}
          details={[
            { label: t("asrJobsBar.generation"), text: String(pendingRecovery.generation) },
            { label: t("asrJobsBar.recoverRange"), text: t("asrJobsBar.detailsText") },
          ]}
          confirmLabel={t("asrJobsBar.confirmLabel")}
          onCancel={() => setPendingRecovery(null)}
          onConfirm={() => {
            const journalId = pendingRecovery.journalId;
            setPendingRecovery(null);
            void onCommand({ type: "RecoverAsrJournal", journalId });
          }}
        />
      )}
    </div>
  );
}
