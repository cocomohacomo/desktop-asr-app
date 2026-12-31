// 再認識の Mock 操作（APP-05）。
import type {
  Command,
  CommandResult,
  CoreEvent,
  DocumentView,
  RecognitionLock,
  StatusView,
} from "@desktop-asr/contract";
import { recognitionWindowPreview } from "../../app/recognitionWindow.ts";
import { id } from "./scenarios.ts";

export interface RecognitionBundle {
  locks: RecognitionLock[];
  nextJobSerial: number;
  timers: ReturnType<typeof setTimeout>[];
}

export function initialRecognitionBundle(
  document: DocumentView,
  locked: boolean,
): RecognitionBundle {
  if (!locked || document.segments.length === 0) {
    return { locks: [], nextJobSerial: 1, timers: [] };
  }
  const segment = document.segments[0]!;
  return {
    locks: [
      {
        jobId: id("j", 90),
        state: "running",
        lockedSegmentIds: [segment.id],
        lockedRange: { start: segment.start, end: segment.end },
        window: {
          before: { kind: "null" },
          target: { start: segment.start, end: segment.end },
          after: { kind: "null" },
        },
        progress: { kind: "indeterminate" },
      },
    ],
    nextJobSerial: 91,
    timers: [],
  };
}

export interface RecognitionMutators {
  getDocument: () => DocumentView;
  setDocument: (document: DocumentView) => void;
  getStatus: () => StatusView;
  setStatus: (status: StatusView) => void;
  emitAll: (events: CoreEvent[]) => void;
  /** 新しいチャンクの認識が終わった。 */
  insertHeard: (command: Extract<Command, { type: "CreateChunk" | "RecutChunk" }>) => void;
}

function applyLocksToDocument(
  document: DocumentView,
  locks: RecognitionLock[],
): DocumentView {
  const lockedIds = new Set(locks.flatMap((l) => l.lockedSegmentIds));
  return {
    ...document,
    locks: structuredClone(locks),
    segments: document.segments.map((s) => ({
      ...s,
      locked: lockedIds.has(s.id),
    })),
  };
}

function emitLocks(
  locks: RecognitionLock[],
  mutators: RecognitionMutators,
) {
  const document = applyLocksToDocument(mutators.getDocument(), locks);
  mutators.setDocument(document);
  const status: StatusView = {
    ...mutators.getStatus(),
    asr:
      locks.length > 0
        ? {
            state: locks.some((l) => l.state === "cancelling")
              ? "cancelling"
              : "running",
            stage: "再認識中",
            progress: { kind: "indeterminate" },
            resumable: false,
          }
        : {
            state: "idle",
            progress: { kind: "none" },
            resumable: false,
          },
  };
  mutators.setStatus(status);
  mutators.emitAll([
    { type: "RecognitionLockChanged", locks: structuredClone(locks) },
    { type: "DocumentSnapshot", document: structuredClone(document) },
    { type: "StatusChanged", status: structuredClone(status) },
  ]);
}

export function recognitionSnapshotEvents(
  bundle: RecognitionBundle,
): CoreEvent[] {
  return [
    {
      type: "RecognitionLockChanged",
      locks: structuredClone(bundle.locks),
    },
  ];
}

export function clearRecognitionTimers(bundle: RecognitionBundle): void {
  for (const timer of bundle.timers) clearTimeout(timer);
  bundle.timers = [];
}

export function handleRecognitionCommand(
  command: Command,
  bundle: RecognitionBundle,
  mutators: RecognitionMutators,
): CommandResult | null {
  if (command.type === "RequestReRecognition") {
    if (command.chunkIds.length === 0) {
      return {
        status: "rejected",
        code: "InvariantViolation",
        message: "再認識するチャンクがありません。",
      };
    }
    const document = mutators.getDocument();
    const chunks = document.chunks.filter((c) =>
      command.chunkIds.includes(c.id),
    );
    if (chunks.length === 0) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "対象のチャンクが見つかりません。",
      };
    }
    const start = Math.min(...chunks.map((c) => c.start));
    const end = Math.max(...chunks.map((c) => c.end));
    const lockedSegmentIds = document.segments
      .filter((s) => s.start < end && start < s.end)
      .map((s) => s.id);
    const jobId = id("j", bundle.nextJobSerial);
    bundle.nextJobSerial += 1;
    const lock: RecognitionLock = {
      jobId,
      state: "running",
      lockedSegmentIds,
      lockedRange: { start, end },
      window: {
        before: { kind: "null" },
        target: { start, end },
        after: { kind: "null" },
      },
      progress: { kind: "indeterminate" },
    };
    bundle.locks = [...bundle.locks, lock];
    emitLocks(bundle.locks, mutators);
    const timer = setTimeout(() => {
      bundle.locks = bundle.locks.filter((l) => l.jobId !== jobId);
      emitLocks(bundle.locks, mutators);
      mutators.emitAll([
        {
          type: "Notice",
          level: "info",
          code: "rerecognitionDone",
          message: "再認識が完了しました（Mock）。",
        },
      ]);
    }, 1500);
    bundle.timers.push(timer);
    return { status: "accepted" };
  }

  if (command.type === "ReRecognizeSelection") {
    const timer = setTimeout(() => {
      mutators.emitAll([
        {
          type: "Notice",
          level: "info",
          code: "reRecognitionDone",
          message: "選んだ文字の再認識が終わりました（Mock）。",
        },
      ]);
    }, 1500);
    bundle.timers.push(timer);
    return { status: "accepted" };
  }

  if (command.type === "ReRecognizeRange") {
    if (command.to <= command.from) {
      return {
        status: "rejected",
        code: "InvariantViolation",
        message: "範囲が不正です。",
      };
    }
    const document = mutators.getDocument();
    const total = document.audio?.totalSamples ?? 0;
    const preview = recognitionWindowPreview(
      command.from,
      command.to,
      total,
      document.chunks.flatMap((chunk) => [chunk.start, chunk.end]),
    );
    if (!preview) {
      return {
        status: "rejected",
        code: "InvariantViolation",
        message: "範囲が不正です。",
      };
    }
    const outerStart =
      preview.before.kind === "audio"
        ? preview.before.start
        : preview.target.start;
    const outerEnd =
      preview.after.kind === "audio" ? preview.after.end : preview.target.end;
    const lockedSegmentIds = document.segments
      .filter((s) => s.start < outerEnd && outerStart < s.end)
      .map((s) => s.id);
    if (lockedSegmentIds.length === 0) {
      return {
        status: "rejected",
        code: "NoTargetSegment",
        message: "範囲にセグメントがありません。",
      };
    }
    const jobId = id("j", bundle.nextJobSerial);
    bundle.nextJobSerial += 1;
    const lock: RecognitionLock = {
      jobId,
      state: "running",
      lockedSegmentIds,
      lockedRange: { start: command.from, end: command.to },
      window: {
        before: preview.before,
        target: preview.target,
        after: preview.after,
      },
      progress: { kind: "indeterminate" },
    };
    bundle.locks = [...bundle.locks, lock];
    emitLocks(bundle.locks, mutators);
    const timer = setTimeout(() => {
      bundle.locks = bundle.locks.filter((l) => l.jobId !== jobId);
      emitLocks(bundle.locks, mutators);
    }, 1500);
    bundle.timers.push(timer);
    return { status: "accepted" };
  }

  if (command.type === "RecutChunk" || (command.type === "CreateChunk" && command.text === null)) {
    const jobId = id("j", bundle.nextJobSerial);
    bundle.nextJobSerial += 1;
    const target = { start: command.from, end: command.to };
    bundle.locks = [
      ...bundle.locks,
      {
        jobId,
        state: "running",
        lockedSegmentIds: mutators
          .getDocument()
          .segments.filter((s) => s.start < target.end && target.start < s.end)
          .map((s) => s.id),
        lockedRange: target,
        window: { before: { kind: "null" }, target, after: { kind: "null" } },
        progress: { kind: "indeterminate" },
      },
    ];
    emitLocks(bundle.locks, mutators);
    const timer = setTimeout(() => {
      const running = bundle.locks.some((l) => l.jobId === jobId && l.state === "running");
      bundle.locks = bundle.locks.filter((l) => l.jobId !== jobId);
      emitLocks(bundle.locks, mutators);
      if (running) mutators.insertHeard(command);
    }, 1500);
    bundle.timers.push(timer);
    return { status: "accepted" };
  }

  if (command.type === "CancelJob") {
    const lock = bundle.locks.find((l) => l.jobId === command.jobId);
    if (!lock) {
      return {
        status: "rejected",
        code: "UnknownItem",
        message: "ジョブが見つかりません。",
      };
    }
    bundle.locks = bundle.locks.map((l) =>
      l.jobId === command.jobId ? { ...l, state: "cancelling" } : l,
    );
    emitLocks(bundle.locks, mutators);
    const timer = setTimeout(() => {
      bundle.locks = bundle.locks.filter((l) => l.jobId !== command.jobId);
      emitLocks(bundle.locks, mutators);
    }, 400);
    bundle.timers.push(timer);
    return { status: "accepted" };
  }

  return null;
}
