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
  /** 途中で終わった文字起こしの続きがある（始められない理由があれば添える）。 */
  resume?: { blocked: string | undefined } | null;
}

function progressText(lock: RecognitionLock): string {
  if (lock.state === "cancelling") return "取り消し中…";
  const p = lock.progress;
  if (p.kind === "determinate" && p.total > 0) {
    return `${Math.round((p.done / p.total) * 100)}%`;
  }
  return "処理中…";
}

/** 前後の文脈に使う区間があるか（16.2 の前・対象・後）。 */
function contextText(lock: RecognitionLock): string {
  const parts = [
    lock.window.before.kind === "audio" ? "前" : null,
    lock.window.after.kind === "audio" ? "後" : null,
  ].filter(Boolean);
  return parts.length > 0 ? `（${parts.join("・")}の区間を文脈に）` : "";
}

/**
 * 編集画面の認識ジョブの帯: 実行中の再認識（進み具合と取り消し）と、
 * 前回中断した認識の復旧候補（復旧して続きを反映）、途中で止めた文字起こしの続き。どちらも無いときは出さない。
 */
export function AsrJobsBar({ locks, candidates, rate, readOnly, onCommand, resume = null }: AsrJobsBarProps) {
  // `active` は、認識中のままアプリが落ちた記録（まだ一度も復旧を始めていない）。
  const interrupted = candidates.filter(
    (c) => c.lifecycle === "active" || c.lifecycle === "interrupted",
  );
  const [pendingRecovery, setPendingRecovery] = useState<AsrRecoveryCandidateView | null>(null);
  if (locks.length === 0 && interrupted.length === 0 && !resume) return null;
  return (
    <div className={styles.wrap}>
      {locks.map((lock) => (
        <section key={lock.jobId} className={styles.bar} aria-label="再認識の進み具合">
          <p className={styles.text}>
            再認識中 {formatShort(lock.lockedRange.start, rate)}〜
            {formatShort(lock.lockedRange.end, rate)}
            {contextText(lock)} · 発話 {lock.lockedSegmentIds.length} 件 · {progressText(lock)}
          </p>
          <Button
            disabled={lock.state === "cancelling"}
            onClick={() => void onCommand({ type: "CancelJob", jobId: lock.jobId })}
          >
            取り消す
          </Button>
        </section>
      ))}
      {resume && (
        <section className={`${styles.bar} ${styles.warn}`} aria-label="文字起こしの続き">
          <p className={styles.text}>文字起こしが途中で止まっています。</p>
          <Button
            variant="primary"
            disabled={resume.blocked !== undefined}
            title={resume.blocked}
            onClick={() => void onCommand({ type: "StartRecognition" })}
          >
            続きから文字起こし
          </Button>
        </section>
      )}
      {interrupted.map((candidate) => (
        <section
          key={candidate.journalId}
          className={`${styles.bar} ${styles.warn}`}
          aria-label="中断された認識"
        >
          <p className={styles.text}>
            前回中断した認識があります（世代 {candidate.generation}）。復旧すると、認識できていた分を本文に反映します。
          </p>
          <Button
            variant="primary"
            disabled={readOnly}
            title={readOnly ? "読み取り専用です" : undefined}
            onClick={() => setPendingRecovery(candidate)}
          >
            復旧する
          </Button>
        </section>
      ))}
      {pendingRecovery && (
        <ConfirmDialog
          title="中断した認識を復旧します"
          body="保存済みの認識結果を現在のプロジェクト本文へ反映します。復旧中に整合性を確認し、確認が完了するまでは元のジャーナルを保持します。"
          details={[
            { label: "世代", text: String(pendingRecovery.generation) },
            { label: "復旧範囲", text: "最後に保存された連続区間まで" },
          ]}
          confirmLabel="復旧を開始"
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
