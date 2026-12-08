import type { CommandResult, BatchView, Command } from "@desktop-asr/contract";
import { Button } from "./Button.tsx";
import styles from "./BatchScreen.module.css";

export interface BatchScreenProps {
  batch: BatchView | null;
  onCommand: (command: Command) => Promise<CommandResult>;
  onBack: () => void;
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

/** APP-10 Batch Queue。 */
export function BatchScreen({
  batch,
  onCommand,
  onBack,
  askEnqueue,
  askRelocate,
}: BatchScreenProps) {
  return (
    <div className={styles.page}>
      <header className={styles.header}>
        <Button onClick={onBack}>戻る</Button>
        <h1 className={styles.title}>バッチ文字起こし</h1>
        <div className={styles.toolbar}>
          <Button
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
          <Button onClick={() => void onCommand({ type: "RetryFailedBatch" })}>
            失敗のみ再試行
          </Button>
        </div>
      </header>

      {batch?.unavailable && (
        <p className={styles.warn}>{batch.unavailable}</p>
      )}

      <p className={styles.summary}>
        進捗 {batch?.completed ?? 0}/{batch?.total ?? 0}
        {" · "}
        制限 {batch?.throttle ?? "full"}
        {batch?.paused ? " · 一時停止中" : ""}
        {" · "}
        前回出力 {batch?.lastOutputDir ?? "—"}
      </p>

      <ul className={styles.list}>
        {(batch?.jobs ?? []).map((job) => (
          <li key={job.id} className={styles.row}>
            <div>
              <div className={styles.name}>{job.inputName}</div>
              <div className={styles.meta}>
                {stateLabel(job.state)}
                {job.stage ? ` · ${job.stage}` : ""}
                {job.progress.kind === "determinate"
                  ? ` · ${job.progress.done}/${job.progress.total}`
                  : job.progress.kind === "indeterminate"
                    ? " · 不定進捗"
                    : ""}
                {" · 試行 "}
                {job.attempts}
              </div>
              {job.error && <div className={styles.error}>{job.error}</div>}
              {job.outputPath && (
                <div className={styles.meta}>{job.outputPath}</div>
              )}
            </div>
            <div className={styles.actions}>
              {(job.state === "failed" || job.state === "interrupted") && (
                <Button
                  onClick={() =>
                    void onCommand({ type: "RetryBatchJob", jobId: job.id })
                  }
                >
                  再試行
                </Button>
              )}
              {(job.state === "needsInput" || job.state === "failed") && (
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
              {(job.state === "queued" || job.state === "running") && (
                <Button
                  onClick={() =>
                    void onCommand({ type: "CancelBatchJob", jobId: job.id })
                  }
                >
                  取消
                </Button>
              )}
              {job.state !== "running" && job.state !== "publishing" && (
                <Button
                  onClick={() =>
                    void onCommand({ type: "RemoveBatchJob", jobId: job.id })
                  }
                >
                  削除
                </Button>
              )}
            </div>
          </li>
        ))}
      </ul>
    </div>
  );
}
