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
import { tr } from "../i18n.ts";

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
      return tr("batchScreen.queuedStateLabel");
    case "running":
      return tr("batchScreen.runningStateLabel");
    case "publishing":
      return tr("batchScreen.publishingStateLabel");
    case "unconfirmed":
      return tr("batchScreen.unconfirmedStateLabel");
    case "completed":
      return tr("batchScreen.completedStateLabel");
    case "failed":
      return tr("batchScreen.failedStateLabel");
    case "interrupted":
      return tr("batchScreen.interruptedStateLabel");
    case "cancelled":
      return tr("common.cancelShort");
    case "needsInput":
      return tr("batchScreen.needsInputStateLabel");
    default:
      return state;
  }
}

function stageLabel(stage: BatchJobView["stage"]): string {
  switch (stage) {
    case "checking":
      return tr("batchScreen.checkingStageLabel");
    case "recognizing":
      return tr("batchScreen.recognizingStageLabel");
    case "saving":
      return tr("batchScreen.savingStageLabel");
    default:
      return "";
  }
}

function throttleLabel(throttle: BatchView["throttle"]): string | null {
  switch (throttle) {
    case "reduced":
      return tr("batchScreen.reducedThrottleLabel");
    case "waiting":
      return tr("batchScreen.waitingThrottleLabel");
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
  if (job.progress.kind === "indeterminate") return tr("batchScreen.progressLabel");
  return "—";
}

/** 処理段階の列: エラー・出力・段階のいずれか。 */
function detailLabel(job: BatchJobView): string {
  if (job.error) return job.error;
  if (job.state === "completed") return tr("batchScreen.detailLabel");
  if (job.state === "needsInput") return tr("batchScreen.detailLabel2");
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
      title={tr("common.batch")}
      description={tr("batchScreen.description")}
    >
      {batch?.unavailable && <p className={styles.warn}>{batch.unavailable}</p>}

      <div className={ws.cards}>
        <section className={ws.card} aria-label={tr("batchScreen.label")}>
          <h2 className={ws.cardTitle}>
            <Upload size={18} aria-hidden="true" />
            {tr("batchScreen.label")}
          </h2>
          <p className={ws.cardText}>
            {tr("batchScreen.text")}
          </p>
          <p className={ws.cardMeta}>{tr("batchScreen.text2", { lastOutputDir: batch?.lastOutputDir ?? "—" })}</p>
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
            {tr("batchScreen.label")}
          </Button>
        </section>
        <section className={ws.card} aria-label={tr("batchScreen.label2")}>
          <h2 className={ws.cardTitle}>
            <ListChecks size={18} aria-hidden="true" />
            {tr("batchScreen.label2")}
          </h2>
          <p className={styles.summary}>
            {tr("batchScreen.text4", { completed: batch?.completed ?? 0, total: batch?.total ?? 0, value: batch?.paused ? tr("batchScreen.text3") : "" })}
          </p>
          <p className={ws.cardMeta}>{tr("batchScreen.text5")}</p>
          {throttle && <p className={ws.cardMeta}>{throttle}</p>}
          <div className={ws.cardActions}>
            {batch?.paused ? (
              <Button onClick={() => void onCommand({ type: "ResumeBatch" })}>
                {tr("common.resume")}
              </Button>
            ) : (
              <Button onClick={() => void onCommand({ type: "PauseBatch" })}>
                {tr("common.pause")}
              </Button>
            )}
            <Button onClick={() => void onCommand({ type: "CancelBatch" })}>
              {tr("batchScreen.text6")}
            </Button>
          </div>
        </section>
        <section className={ws.card} aria-label={tr("batchScreen.label3")}>
          <h2 className={ws.cardTitle}>
            <RotateCcw size={18} aria-hidden="true" />
            {tr("batchScreen.label3")}
          </h2>
          <p className={ws.cardText}>
            {tr("batchScreen.text7", { failed, needsInput })}
          </p>
          <p className={ws.cardMeta}>
            {tr("batchScreen.text8")}
          </p>
          <Button
            className={ws.cardAction}
            onClick={() => void onCommand({ type: "RetryFailedBatch" })}
          >
            {tr("batchScreen.text9")}
          </Button>
        </section>
      </div>

      <section className={ws.panel} aria-label={tr("batchScreen.label4")}>
        <h2 className={ws.panelTitle}>{tr("batchScreen.label4")}</h2>
        <div className={ws.tableWrap}>
          <table className={styles.table}>
            <thead>
              <tr>
                <th scope="col">{tr("batchScreen.text10")}</th>
                <th scope="col">{tr("common.status")}</th>
                <th scope="col">{tr("batchScreen.text11")}</th>
                <th scope="col">{tr("batchScreen.text12")}</th>
                <th scope="col">{tr("common.actions")}</th>
              </tr>
            </thead>
            <tbody>
              {jobs.length === 0 && (
                <tr>
                  <td colSpan={5} className={styles.empty}>
                    {tr("batchScreen.text13")}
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
                      <div className={styles.meta}>{tr("batchScreen.text14", { attempts: job.attempts })}</div>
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
                          {tr("batchScreen.text15")}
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
                          {tr("batchScreen.text16")}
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
                          {tr("common.cancelShort")}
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
                            {tr("common.delete")}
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
          {tr("batchScreen.text17")}
        </p>
        {discarding && (
          <ConfirmDialog
            title={tr("batchScreen.title")}
            body={tr("batchScreen.body", { inputName: discarding.inputName })}
            confirmLabel={tr("batchScreen.confirmLabel")}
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
