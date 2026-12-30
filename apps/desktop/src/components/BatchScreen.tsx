import { t } from "../locales/index.ts";
import type {
  BatchJobView,
  BatchView,
  Command,
  CommandResult,
} from "@desktop-asr/contract";
import { ListChecks, RotateCcw, Upload } from "lucide-react";
import { useState } from "react";
import { Button } from "./Button.tsx";
import { ConfirmDialog } from "./ConfirmDialog.tsx";
import {
  WorkspaceShell,
  type WorkspaceNavHandlers,
} from "./WorkspaceShell.tsx";
import styles from "./BatchScreen.module.css";
import ws from "./WorkspaceCards.module.css";

export interface BatchScreenProps {
  batch: BatchView | null;
  onCommand: (command: Command) => Promise<CommandResult>;
  nav: WorkspaceNavHandlers;
  askEnqueue: () => Promise<{ paths: string[]; outputDir: string } | null>;
  askRelocate: () => Promise<string | null>;
}

function stateLabel(state: string): string {
  switch (state) {
    case "queued":
      return t("batchScreen.stateLabelQueued");
    case "running":
      return t("batchScreen.stateLabelRunning");
    case "publishing":
      return t("batchScreen.stateLabelPublishing");
    case "unconfirmed":
      return t("batchScreen.stateLabelUnconfirmed");
    case "completed":
      return t("batchScreen.stateLabelCompleted");
    case "failed":
      return t("batchScreen.stateLabelFailed");
    case "interrupted":
      return t("batchScreen.stateLabelInterrupted");
    case "cancelled":
      return t("common.undoCancel");
    case "needsInput":
      return t("batchScreen.stateLabelNeedsInput");
    default:
      return state;
  }
}

function stageLabel(stage: BatchJobView["stage"]): string {
  switch (stage) {
    case "checking":
      return t("batchScreen.stageLabelChecking");
    case "recognizing":
      return t("batchScreen.stageLabelRecognizing");
    case "saving":
      return t("batchScreen.stageLabelSaving");
    default:
      return "";
  }
}

function throttleLabel(throttle: BatchView["throttle"]): string | null {
  switch (throttle) {
    case "reduced":
      return t("batchScreen.throttleLabelReduced");
    case "waiting":
      return t("batchScreen.throttleLabelWaiting");
    default:
      return null;
  }
}

/** 個別進捗: 実測した割合だけ出し、測れない段階は「算出不可」。 */
function progressLabel(job: BatchJobView): string {
  if (job.state === "completed") return "100%";
  if (job.progress.kind === "determinate" && job.progress.total > 0) {
    return `${Math.floor((job.progress.done / job.progress.total) * 100)}%`;
  }
  if (job.progress.kind === "indeterminate") return t("batchScreen.progressLabel");
  return "—";
}

/** 処理段階の列: エラー・出力・段階のいずれか。 */
function detailLabel(job: BatchJobView): string {
  if (job.error) return job.error;
  if (job.state === "completed") return t("batchScreen.verified");
  if (job.state === "needsInput") return t("batchScreen.sourceUnverified");
  return stageLabel(job.stage) || "—";
}

/** APP-10 Batch Queue。 */
export function BatchScreen({
  batch,
  onCommand,
  nav,
  askEnqueue,
  askRelocate,
}: BatchScreenProps) {
  const jobs = batch?.jobs ?? [];
  const throttle = throttleLabel(batch?.throttle ?? "full");
  const [discarding, setDiscarding] = useState<BatchJobView | null>(null);
  const failed = jobs.filter(
    (j) => j.state === "failed" || j.state === "unconfirmed",
  ).length;
  const needsInput = jobs.filter((j) => j.state === "needsInput").length;
  return (
    <WorkspaceShell
      active="batch"
      nav={nav}
      title={t("common.batch")}
      description={t("batchScreen.description")}
    >
      {batch?.unavailable && <p className={styles.warn}>{batch.unavailable}</p>}

      <div className={ws.cards}>
        <section className={ws.card} aria-label={t("batchScreen.addFiles")}>
          <h2 className={ws.cardTitle}>
            <Upload size={18} aria-hidden="true" />
            {t("batchScreen.addFiles")}
          </h2>
          <p className={ws.cardText}>
            {t("batchScreen.lead")}
          </p>
          <p className={ws.cardMeta}>{t("batchScreen.outputDir", { lastOutputDir: batch?.lastOutputDir ?? "—" })}</p>
          <Button
            className={ws.cardAction}
            variant="primary"
            disabled={Boolean(batch?.unavailable)}
            onClick={() => {
              void askEnqueue().then((payload) => {
                if (!payload) return;
                void onCommand({
                  type: "EnqueueBatch",
                  paths: payload.paths,
                  outputDir: payload.outputDir,
                });
              });
            }}
          >
            {t("batchScreen.addFiles")}
          </Button>
        </section>
        <section className={ws.card} aria-label={t("batchScreen.overallProgress")}>
          <h2 className={ws.cardTitle}>
            <ListChecks size={18} aria-hidden="true" />
            {t("batchScreen.overallProgress")}
          </h2>
          <p className={styles.summary}>
            {t("batchScreen.completed", { completed: batch?.completed ?? 0, total: batch?.total ?? 0, paused: batch?.paused ? t("batchScreen.pausedSuffix") : "" })}
          </p>
          <p className={ws.cardMeta}>{t("batchScreen.noOverallProgress")}</p>
          {throttle && <p className={ws.cardMeta}>{throttle}</p>}
          <div className={ws.cardActions}>
            {batch?.paused ? (
              <Button onClick={() => void onCommand({ type: "ResumeBatch" })}>
                {t("batchScreen.resume")}
              </Button>
            ) : (
              <Button onClick={() => void onCommand({ type: "PauseBatch" })}>
                {t("batchScreen.pause")}
              </Button>
            )}
            <Button onClick={() => void onCommand({ type: "CancelBatch" })}>
              {t("batchScreen.cancelAll")}
            </Button>
          </div>
        </section>
        <section className={ws.card} aria-label={t("batchScreen.failedFiles")}>
          <h2 className={ws.cardTitle}>
            <RotateCcw size={18} aria-hidden="true" />
            {t("batchScreen.failedFiles")}
          </h2>
          <p className={ws.cardText}>
            {t("batchScreen.failedSummary", { failed, needsInput })}
          </p>
          <p className={ws.cardMeta}>
            {t("batchScreen.failuresIsolated")}
          </p>
          <Button
            className={ws.cardAction}
            onClick={() => void onCommand({ type: "RetryFailedBatch" })}
          >
            {t("batchScreen.retryFailed")}
          </Button>
        </section>
      </div>

      <section className={ws.panel} aria-label={t("batchScreen.perFile")}>
        <h2 className={ws.panelTitle}>{t("batchScreen.perFile")}</h2>
        <div className={ws.tableWrap}>
          <table className={styles.table}>
            <thead>
              <tr>
                <th scope="col">{t("batchScreen.columnFile")}</th>
                <th scope="col">{t("batchScreen.columnState")}</th>
                <th scope="col">{t("batchScreen.columnStage")}</th>
                <th scope="col">{t("batchScreen.columnProgress")}</th>
                <th scope="col">{t("batchScreen.columnActions")}</th>
              </tr>
            </thead>
            <tbody>
              {jobs.length === 0 && (
                <tr>
                  <td colSpan={5} className={styles.empty}>
                    {t("batchScreen.empty")}
                  </td>
                </tr>
              )}
              {jobs.map((job) => (
                <tr key={job.id}>
                  <td>
                    <div className={styles.name}>{job.inputName}</div>
                    {job.outputPath && (
                      <div className={styles.meta}>{job.outputPath}</div>
                    )}
                    {job.attempts > 1 && (
                      <div className={styles.meta}>{t("batchScreen.attempts", { attempts: job.attempts })}</div>
                    )}
                  </td>
                  <td>
                    <span
                      className={[
                        styles.state,
                        job.state === "failed" ||
                        job.state === "unconfirmed" ||
                        job.state === "needsInput"
                          ? styles.stateError
                          : job.state === "completed"
                            ? styles.stateOk
                            : "",
                      ].join(" ")}
                    >
                      {stateLabel(job.state)}
                    </span>
                  </td>
                  <td className={job.error ? styles.error : undefined}>
                    {detailLabel(job)}
                  </td>
                  <td>{progressLabel(job)}</td>
                  <td>
                    <div className={styles.actions}>
                      {(job.state === "failed" ||
                        job.state === "unconfirmed" ||
                        job.state === "interrupted") && (
                        <Button
                          onClick={() =>
                            void onCommand({
                              type: "RetryBatchJob",
                              jobId: job.id,
                            })
                          }
                        >
                          {t("batchScreen.retry")}
                        </Button>
                      )}
                      {(job.state === "needsInput" ||
                        job.state === "failed") && (
                        <Button
                          onClick={() => {
                            void askRelocate().then((path) => {
                              if (!path) return;
                              void onCommand({
                                type: "RelocateBatchInput",
                                jobId: job.id,
                                path,
                              });
                            });
                          }}
                        >
                          {t("batchScreen.changeInput")}
                        </Button>
                      )}
                      {(job.state === "queued" ||
                        job.state === "interrupted" ||
                        job.state === "running") && (
                        <Button
                          onClick={() =>
                            void onCommand({
                              type: "CancelBatchJob",
                              jobId: job.id,
                            })
                          }
                        >
                          {t("common.undoCancel")}
                        </Button>
                      )}
                      {/* 待機・中断は、コアが先に取り消すよう求める。 */}
                      {job.state !== "queued" &&
                        job.state !== "interrupted" &&
                        job.state !== "running" &&
                        job.state !== "publishing" && (
                          <Button
                            onClick={() => {
                              if (job.state === "unconfirmed") {
                                setDiscarding(job);
                                return;
                              }
                              void onCommand({
                                type: "RemoveBatchJob",
                                jobId: job.id,
                              });
                            }}
                          >
                            {t("common.delete")}
                          </Button>
                        )}
                    </div>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
        <p className={styles.note}>
          {t("batchScreen.footnote")}
        </p>
        {discarding && (
          <ConfirmDialog
            title={t("batchScreen.title")}
            body={t("batchScreen.body", { inputName: discarding.inputName })}
            confirmLabel={t("batchScreen.confirmLabel")}
            onConfirm={() => {
              setDiscarding(null);
              void onCommand({
                type: "RemoveBatchJob",
                jobId: discarding.id,
                discardResult: true,
              });
            }}
            onCancel={() => setDiscarding(null)}
          />
        )}
      </section>
    </WorkspaceShell>
  );
}
