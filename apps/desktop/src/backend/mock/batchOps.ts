// バッチ文字起こしの Mock 操作（APP-10）。
import type {
  BatchJobView,
  BatchView,
  Command,
  CommandResult,
  CoreEvent,
  StatusView,
} from "@desktop-asr/contract";

export interface BatchBundle {
  batch: BatchView;
  timers: ReturnType<typeof setInterval>[];
}

export function initialBatchBundle(withJobs: boolean): BatchBundle {
  const jobs: BatchJobView[] = withJobs
    ? [
        {
          id: "batch-1",
          inputPath: "C:/Users/mock/Music/meeting-a.wav",
          inputName: "meeting-a.wav",
          outputDir: "C:/Users/mock/Documents/batch-out",
          outputPath: null,
          state: "running",
          stage: "recognizing",
          progress: { kind: "determinate", done: 2, total: 5 },
          error: null,
          attempts: 1,
        },
        {
          id: "batch-2",
          inputPath: "C:/Users/mock/Music/meeting-b.wav",
          inputName: "meeting-b.wav",
          outputDir: "C:/Users/mock/Documents/batch-out",
          outputPath: null,
          state: "queued",
          stage: null,
          progress: { kind: "none" },
          error: null,
          attempts: 0,
        },
        {
          id: "batch-3",
          inputPath: "C:/Users/mock/Music/missing.wav",
          inputName: "missing.wav",
          outputDir: "C:/Users/mock/Documents/batch-out",
          outputPath: null,
          state: "failed",
          stage: "checking",
          progress: { kind: "none" },
          error: "入力ファイルが見つかりません。",
          attempts: 1,
        },
      ]
    : [];
  return {
    batch: {
      unavailable: null,
      paused: false,
      throttle: withJobs ? "reduced" : "full",
      lastOutputDir: "C:/Users/mock/Documents/batch-out",
      jobs,
      completed: jobs.filter((j) => j.state === "completed").length,
      total: jobs.filter((j) => j.state !== "cancelled").length,
    },
    timers: [],
  };
}

function summarize(
  batch: BatchView,
): { completed: number; total: number } {
  const active = batch.jobs.filter((j) => j.state !== "cancelled");
  return {
    completed: active.filter((j) => j.state === "completed").length,
    total: active.length,
  };
}

function toStatusBatch(batch: BatchView): StatusView["batch"] {
  return {
    running: batch.jobs.filter((j) => j.state === "running").length,
    queued: batch.jobs.filter((j) => j.state === "queued").length,
    progress:
      batch.total === 0
        ? { kind: "none" }
        : {
            kind: "determinate",
            done: batch.completed,
            total: batch.total,
          },
  };
}

export interface BatchMutators {
  getStatus: () => StatusView;
  setStatus: (status: StatusView) => void;
  emitAll: (events: CoreEvent[]) => void;
}

function emitBatch(
  bundle: BatchBundle,
  mutators: BatchMutators,
  notice?: { code: string; message: string; level?: "info" | "warning" | "error" },
) {
  const counts = summarize(bundle.batch);
  bundle.batch = { ...bundle.batch, ...counts };
  const status = {
    ...mutators.getStatus(),
    batch: toStatusBatch(bundle.batch),
  };
  mutators.setStatus(status);
  const events: CoreEvent[] = [
    { type: "BatchChanged", batch: structuredClone(bundle.batch) },
    { type: "StatusChanged", status: structuredClone(status) },
  ];
  if (notice) {
    events.push({
      type: "Notice",
      level: notice.level ?? "info",
      code: notice.code,
      message: notice.message,
    });
  }
  mutators.emitAll(events);
}

export function batchSnapshotEvents(bundle: BatchBundle): CoreEvent[] {
  return [
    { type: "BatchChanged", batch: structuredClone(bundle.batch) },
  ];
}

export function clearBatchTimers(bundle: BatchBundle): void {
  for (const timer of bundle.timers) clearInterval(timer);
  bundle.timers = [];
}

export function handleBatchCommand(
  command: Command,
  bundle: BatchBundle,
  mutators: BatchMutators,
): CommandResult | null {
  if (bundle.batch.unavailable) {
    const batchCommands = new Set([
      "EnqueueBatch",
      "PauseBatch",
      "ResumeBatch",
      "CancelBatchJob",
      "CancelBatch",
      "RetryBatchJob",
      "RetryFailedBatch",
      "RelocateBatchInput",
      "RemoveBatchJob",
    ]);
    if (batchCommands.has(command.type)) {
      return {
        status: "rejected",
        code: "FeatureUnavailable",
        message: bundle.batch.unavailable,
      };
    }
  }

  if (command.type === "EnqueueBatch") {
    if (command.paths.length === 0) {
      return {
        status: "rejected",
        code: "InvariantViolation",
        message: "投入するファイルがありません。",
      };
    }
    const jobs: BatchJobView[] = command.paths.map((path, index) => {
      const name = path.split(/[/\\]/).at(-1) ?? path;
      return {
        id: `batch-${Date.now()}-${index}`,
        inputPath: path,
        inputName: name,
        outputDir: command.outputDir,
        outputPath: null,
        state: "queued" as const,
        stage: null,
        progress: { kind: "none" as const },
        error: null,
        attempts: 0,
      };
    });
    bundle.batch = {
      ...bundle.batch,
      lastOutputDir: command.outputDir,
      jobs: [...bundle.batch.jobs, ...jobs],
      throttle: "reduced",
    };
    // 先頭を running に
    const firstQueued = bundle.batch.jobs.find((j) => j.state === "queued");
    if (firstQueued && !bundle.batch.paused) {
      bundle.batch = {
        ...bundle.batch,
        jobs: bundle.batch.jobs.map((j) =>
          j.id === firstQueued.id
            ? {
                ...j,
                state: "running",
                stage: "recognizing",
                attempts: j.attempts + 1,
                progress: { kind: "indeterminate" },
              }
            : j,
        ),
      };
    }
    emitBatch(bundle, mutators, {
      code: "batchEnqueued",
      message: `${jobs.length} 件をバッチに追加しました。`,
    });
    return { status: "accepted" };
  }

  if (command.type === "PauseBatch") {
    bundle.batch = { ...bundle.batch, paused: true, throttle: "waiting" };
    emitBatch(bundle, mutators, {
      code: "batchPaused",
      message: "バッチを一時停止しました。",
    });
    return { status: "accepted" };
  }

  if (command.type === "ResumeBatch") {
    bundle.batch = { ...bundle.batch, paused: false, throttle: "reduced" };
    emitBatch(bundle, mutators, {
      code: "batchResumed",
      message: "バッチを再開しました。",
    });
    return { status: "accepted" };
  }

  if (command.type === "CancelBatch") {
    bundle.batch = {
      ...bundle.batch,
      jobs: bundle.batch.jobs.map((j) =>
        j.state === "queued" || j.state === "running"
          ? { ...j, state: "cancelled", stage: null, progress: { kind: "none" } }
          : j,
      ),
      paused: false,
      throttle: "full",
    };
    emitBatch(bundle, mutators, {
      code: "batchCancelled",
      message: "実行中・待機中のバッチを取り消しました。",
    });
    return { status: "accepted" };
  }

  if (command.type === "CancelBatchJob") {
    const job = bundle.batch.jobs.find((j) => j.id === command.jobId);
    if (!job) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "バッチジョブが見つかりません。",
      };
    }
    bundle.batch = {
      ...bundle.batch,
      jobs: bundle.batch.jobs.map((j) =>
        j.id === command.jobId
          ? {
              ...j,
              state: "cancelled",
              stage: null,
              progress: { kind: "none" },
            }
          : j,
      ),
    };
    emitBatch(bundle, mutators);
    return { status: "accepted" };
  }

  if (command.type === "RetryBatchJob") {
    const job = bundle.batch.jobs.find((j) => j.id === command.jobId);
    if (!job) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "バッチジョブが見つかりません。",
      };
    }
    if (job.state !== "failed" && job.state !== "interrupted") {
      return {
        status: "rejected",
        code: "InvariantViolation",
        message: "失敗または中断したジョブだけ再試行できます。",
      };
    }
    bundle.batch = {
      ...bundle.batch,
      jobs: bundle.batch.jobs.map((j) =>
        j.id === command.jobId
          ? {
              ...j,
              state: "queued",
              stage: null,
              error: null,
              progress: { kind: "none" },
            }
          : j,
      ),
    };
    emitBatch(bundle, mutators, {
      code: "batchRetry",
      message: `${job.inputName} を再試行待ちにしました。`,
    });
    return { status: "accepted" };
  }

  if (command.type === "RetryFailedBatch") {
    bundle.batch = {
      ...bundle.batch,
      jobs: bundle.batch.jobs.map((j) =>
        j.state === "failed" || j.state === "interrupted"
          ? {
              ...j,
              state: "queued",
              stage: null,
              error: null,
              progress: { kind: "none" },
            }
          : j,
      ),
    };
    emitBatch(bundle, mutators, {
      code: "batchRetryFailed",
      message: "失敗したジョブを再試行待ちにしました。",
    });
    return { status: "accepted" };
  }

  if (command.type === "RelocateBatchInput") {
    const job = bundle.batch.jobs.find((j) => j.id === command.jobId);
    if (!job) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "バッチジョブが見つかりません。",
      };
    }
    const name = command.path.split(/[/\\]/).at(-1) ?? command.path;
    bundle.batch = {
      ...bundle.batch,
      jobs: bundle.batch.jobs.map((j) =>
        j.id === command.jobId
          ? {
              ...j,
              inputPath: command.path,
              inputName: name,
              state: "queued",
              error: null,
            }
          : j,
      ),
    };
    emitBatch(bundle, mutators);
    return { status: "accepted" };
  }

  if (command.type === "RemoveBatchJob") {
    const job = bundle.batch.jobs.find((j) => j.id === command.jobId);
    if (!job) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "バッチジョブが見つかりません。",
      };
    }
    if (job.state === "running" || job.state === "publishing") {
      return {
        status: "rejected",
        code: "InvariantViolation",
        message: "実行中のジョブは削除できません。先に取り消してください。",
      };
    }
    bundle.batch = {
      ...bundle.batch,
      jobs: bundle.batch.jobs.filter((j) => j.id !== command.jobId),
    };
    emitBatch(bundle, mutators);
    return { status: "accepted" };
  }

  return null;
}

/** Mock: 実行中ジョブを完了へ進める（表示確認用）。 */
export function advanceRunningBatch(
  bundle: BatchBundle,
  mutators: BatchMutators,
): void {
  const running = bundle.batch.jobs.find((j) => j.state === "running");
  if (!running || bundle.batch.paused) return;
  bundle.batch = {
    ...bundle.batch,
    jobs: bundle.batch.jobs.map((j) => {
      if (j.id !== running.id) return j;
      return {
        ...j,
        state: "completed",
        stage: null,
        progress: { kind: "determinate", done: 1, total: 1 },
        outputPath: `${j.outputDir}/${j.inputName.replace(/\.[^.]+$/, "")}.vdoc`,
      };
    }),
  };
  const next = bundle.batch.jobs.find((j) => j.state === "queued");
  if (next) {
    bundle.batch = {
      ...bundle.batch,
      jobs: bundle.batch.jobs.map((j) =>
        j.id === next.id
          ? {
              ...j,
              state: "running",
              stage: "recognizing",
              attempts: j.attempts + 1,
              progress: { kind: "indeterminate" },
            }
          : j,
      ),
    };
  } else {
    bundle.batch = { ...bundle.batch, throttle: "full" };
  }
  emitBatch(bundle, mutators, {
    code: "batchJobCompleted",
    message: `${running.inputName} が完了しました。`,
  });
}
