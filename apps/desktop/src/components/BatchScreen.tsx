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
      return "待機";
    case "running":
      return "処理中";
    case "publishing":
      return "公開中";
    case "unconfirmed":
      return "要確認";
    case "completed":
      return "完了";
    case "failed":
      return "エラー";
    case "interrupted":
      return "中断";
    case "cancelled":
      return "取消";
    case "needsInput":
      return "入力要";
    default:
      return state;
  }
}

function stageLabel(stage: BatchJobView["stage"]): string {
  switch (stage) {
    case "checking":
      return "入力を確認";
    case "recognizing":
      return "音声認識";
    case "saving":
      return "出力を保存";
    default:
      return "";
  }
}

function throttleLabel(throttle: BatchView["throttle"]): string | null {
  switch (throttle) {
    case "reduced":
      return "リアルタイム処理を優先して速度を制限中";
    case "waiting":
      return "リアルタイム処理を優先して待機中";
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
  if (job.progress.kind === "indeterminate") return "算出不可";
  return "—";
}

/** 処理段階の列: エラー・出力・段階のいずれか。 */
function detailLabel(job: BatchJobView): string {
  if (job.error) return job.error;
  if (job.state === "completed") return "出力を保存・検証済み";
  if (job.state === "needsInput") return "入力元の同一性を確認できません";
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
      title="バッチ処理"
      description="複数の音声を独立したジョブとして処理します。"
    >
      {batch?.unavailable && <p className={styles.warn}>{batch.unavailable}</p>}

      <div className={ws.cards}>
        <section className={ws.card} aria-label="ファイルを追加">
          <h2 className={ws.cardTitle}>
            <Upload size={18} aria-hidden="true" />
            ファイルを追加
          </h2>
          <p className={ws.cardText}>
            音声ファイルと出力先を選び、ジョブとして登録します。
          </p>
          <p className={ws.cardMeta}>出力先：{batch?.lastOutputDir ?? "—"}</p>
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
            ファイルを追加
          </Button>
        </section>
        <section className={ws.card} aria-label="全体の進捗">
          <h2 className={ws.cardTitle}>
            <ListChecks size={18} aria-hidden="true" />
            全体の進捗
          </h2>
          <p className={styles.summary}>
            完了 {batch?.completed ?? 0} / {batch?.total ?? 0} 件
            {batch?.paused ? " · 一時停止中" : ""}
          </p>
          <p className={ws.cardMeta}>全体の進捗率は算出できません</p>
          {throttle && <p className={ws.cardMeta}>{throttle}</p>}
          <div className={ws.cardActions}>
            {batch?.paused ? (
              <Button onClick={() => void onCommand({ type: "ResumeBatch" })}>
                再開
              </Button>
            ) : (
              <Button onClick={() => void onCommand({ type: "PauseBatch" })}>
                一時停止
              </Button>
            )}
            <Button onClick={() => void onCommand({ type: "CancelBatch" })}>
              すべて取消
            </Button>
          </div>
        </section>
        <section className={ws.card} aria-label="失敗したファイル">
          <h2 className={ws.cardTitle}>
            <RotateCcw size={18} aria-hidden="true" />
            失敗したファイル
          </h2>
          <p className={ws.cardText}>
            エラー {failed} 件 · 入力要 {needsInput} 件
          </p>
          <p className={ws.cardMeta}>
            1件のエラーで他のファイルは停止しません。
          </p>
          <Button
            className={ws.cardAction}
            onClick={() => void onCommand({ type: "RetryFailedBatch" })}
          >
            失敗のみ再試行
          </Button>
        </section>
      </div>

      <section className={ws.panel} aria-label="ファイル別の処理">
        <h2 className={ws.panelTitle}>ファイル別の処理</h2>
        <div className={ws.tableWrap}>
          <table className={styles.table}>
            <thead>
              <tr>
                <th scope="col">入力ファイル</th>
                <th scope="col">状態</th>
                <th scope="col">処理段階</th>
                <th scope="col">個別進捗</th>
                <th scope="col">操作</th>
              </tr>
            </thead>
            <tbody>
              {jobs.length === 0 && (
                <tr>
                  <td colSpan={5} className={styles.empty}>
                    ジョブはありません。「ファイルを追加」から登録します。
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
                      <div className={styles.meta}>試行 {job.attempts} 回</div>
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
                          再試行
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
                          入力を変更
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
                          取消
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
                            削除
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
          各行は独立して処理され、1件のエラーで他のファイルは停止しません。
        </p>
        {discarding && (
          <ConfirmDialog
            title="認識の結果を捨てますか？"
            body={`「${discarding.inputName}」の結果は、出力先に保存し終えたことを確かめられていません。一覧から外すと「再試行」で続きを行えなくなり、残してある一時ファイルも消えます。出力先に書けている成果物は消しません。`}
            confirmLabel="捨てて一覧から外す"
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
