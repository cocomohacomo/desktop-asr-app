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
import { tr } from "../i18n.ts";

export interface AsrJobsBarProps {
  locks: readonly RecognitionLock[];
  candidates: readonly AsrRecoveryCandidateView[];
  rate: number;
  readOnly: boolean;
  onCommand: (command: Command) => Promise<CommandResult>;
}

function progressText(lock: RecognitionLock): string {
  if (lock.state === "cancelling") return tr("asrJobsBar.progressText");
  const p = lock.progress;
  if (p.kind === "determinate" && p.total > 0) {
    return `${Math.round((p.done / p.total) * 100)}%`;
  }
  return tr("asrJobsBar.progressText2");
}

/** 前後の文脈に使う区間があるか（16.2 の前・対象・後）。 */
function contextText(lock: RecognitionLock): string {
  const parts = [
    lock.window.before.kind === "audio" ? tr("asrJobsBar.contextTextParts") : null,
    lock.window.after.kind === "audio" ? tr("asrJobsBar.contextTextParts2") : null,
  ].filter(Boolean);
  return parts.length > 0 ? tr("asrJobsBar.contextText", { list: parts.join("・") }) : "";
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
        <section key={lock.jobId} className={styles.bar} aria-label={tr("asrJobsBar.label")}>
          <p className={styles.text}>
            {tr("asrJobsBar.text", { short: formatShort(lock.lockedRange.start, rate), short2: formatShort(lock.lockedRange.end, rate), contextText: contextText(lock), count: lock.lockedSegmentIds.length, progressText: progressText(lock) })}
          </p>
          <Button
            disabled={lock.state === "cancelling"}
            onClick={() => void onCommand({ type: "CancelJob", jobId: lock.jobId })}
          >
            {tr("common.undoThis")}
          </Button>
        </section>
      ))}
      {interrupted.map((candidate) => (
        <section
          key={candidate.journalId}
          className={`${styles.bar} ${styles.warn}`}
          aria-label={tr("asrJobsBar.label2")}
        >
          <p className={styles.text}>
            {tr("asrJobsBar.text2", { generation: candidate.generation })}
          </p>
          <Button
            variant="primary"
            disabled={readOnly}
            title={readOnly ? tr("common.isReadOnly") : undefined}
            onClick={() => setPendingRecovery(candidate)}
          >
            {tr("asrJobsBar.text3")}
          </Button>
        </section>
      ))}
      {pendingRecovery && (
        <ConfirmDialog
          title={tr("asrJobsBar.title")}
          body={tr("asrJobsBar.body")}
          details={[
            { label: tr("asrJobsBar.label3"), text: String(pendingRecovery.generation) },
            { label: tr("asrJobsBar.label4"), text: tr("asrJobsBar.text4") },
          ]}
          confirmLabel={tr("asrJobsBar.confirmLabel")}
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
