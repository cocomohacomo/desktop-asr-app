// 録音のミニウィンドウ・タスクバーの状態表示・バッチ完了の通知で使う、画面に依らない計算。
import type {
  BatchJobState,
  BatchView,
  DocumentView,
  RecordingState,
  StatusView,
} from "@desktop-asr/contract";
import type { TaskbarStatus } from "../backend/Backend.ts";
import { formatShort } from "./format.ts";
import { tr } from "../i18n.ts";

/** ミニウィンドウに残す確定文の数（長い録音で画面を重くしない）。 */
const RECENT_LINES = 200;

/** 確定した文を古い順に（空の発話は除き、新しいものから `RECENT_LINES` 件まで）。 */
export function confirmedLines(document: DocumentView | null): { id: string; text: string }[] {
  return (document?.segments ?? [])
    .filter((segment) => segment.text.trim())
    .sort((a, b) => a.end - b.end)
    .slice(-RECENT_LINES)
    .map(({ id, text }) => ({ id, text: text.trim() }));
}

/** 録音が動いている（始めている・止めている途中を含む）。 */
export function recordingActive(state: RecordingState): boolean {
  return (
    state === "recording" ||
    state === "paused" ||
    state === "starting" ||
    state === "stopping"
  );
}

const RECORDING_WORDS: Record<RecordingState, string> = {
  idle: tr("windowStatus.recordingWordsIdle"),
  starting: tr("windowStatus.recordingWordsStarting"),
  recording: tr("common.recordingNow"),
  paused: tr("windowStatus.recordingWordsPaused"),
  stopping: tr("windowStatus.recordingWordsStopping"),
  error: tr("windowStatus.recordingWordsError"),
};

export function recordingWord(state: RecordingState): string {
  return RECORDING_WORDS[state];
}

function batchActiveState(state: BatchJobState): boolean {
  return state === "queued" || state === "running" || state === "publishing";
}

/**
 * 最小化しているときに題へ出す状態。録音・バッチの次は、文字起こし、保存、再生の順に出す。
 * 何もしていなければ、保存していない変更があるかを出す。
 */
function minimizedLabel(
  busy: string | null,
  status: StatusView | null,
  playing: boolean,
): string {
  // 録音の印（● ⏸）は、題の頭ではないので外す。
  if (busy) return busy.replace(/^[●⏸] /u, "");
  const asr = status?.asr;
  if (asr?.state === "loadingModel") return tr("windowStatus.minimizedLabel");
  if (asr?.state === "running") {
    const { progress } = asr;
    return progress.kind === "determinate" && progress.total > 0
      ? tr("windowStatus.minimizedLabel2", { value: Math.min(99, Math.floor((progress.done / progress.total) * 100)) })
      : tr("windowStatus.minimizedLabel3");
  }
  if (asr?.state === "cancelling") return tr("windowStatus.minimizedLabel4");
  const save = status?.save.state;
  if (save === "saving") return tr("common.saving");
  if (save === "failed") return tr("windowStatus.minimizedLabel5");
  if (playing) return tr("windowStatus.minimizedLabel6");
  return save === "dirty" ? tr("windowStatus.minimizedLabel7") : tr("windowStatus.recordingWordsIdle");
}

/**
 * タスクバー（最小化しても見える題とボタンの進み具合）の状態。
 * 録音が最優先、次にバッチ、どちらも無ければ消す。
 */
export function taskbarStatus(
  status: StatusView | null,
  capturedUntil: number,
  rate: number,
  batch: BatchView | null,
  playing = false,
): TaskbarStatus {
  const busy = busyStatus(status, capturedUntil, rate, batch);
  return { ...busy, minimizedLabel: minimizedLabel(busy.label, status, playing) };
}

function busyStatus(
  status: StatusView | null,
  capturedUntil: number,
  rate: number,
  batch: BatchView | null,
): Omit<TaskbarStatus, "minimizedLabel"> {
  const recording = status?.recording.state ?? "idle";
  if (recording === "recording") {
    return {
      label: tr("windowStatus.busyStatusLabel", { short: formatShort(capturedUntil, rate) }),
      progress: "recording",
    };
  }
  if (recording === "paused") {
    return {
      label: tr("windowStatus.busyStatusLabel2", { short: formatShort(capturedUntil, rate) }),
      progress: "paused",
      value: 100,
    };
  }
  if (recording === "starting" || recording === "stopping") {
    return { label: recordingWord(recording), progress: "indeterminate" };
  }
  if (recording === "error") {
    return { label: tr("windowStatus.recordingWordsError"), progress: "paused", value: 100 };
  }
  const active = batch?.jobs.some((job) => batchActiveState(job.state)) ?? false;
  if (batch && active) {
    const done = batch.completed;
    const total = Math.max(batch.total, done);
    const label = `${batch.paused ? tr("windowStatus.busyStatusLabel3") : tr("windowStatus.busyStatusLabel4")} ${done}/${total}`;
    if (batch.paused) {
      return {
        label,
        progress: "paused",
        value: total > 0 ? Math.round((done / total) * 100) : 0,
      };
    }
    return total > 0
      ? { label, progress: "normal", value: Math.round((done / total) * 100) }
      : { label, progress: "indeterminate" };
  }
  return { label: null, progress: "none" };
}

/** バッチの一区切り（処理中の仕事が無くなった）の結果。 */
export interface BatchFinish {
  completed: number;
  failed: number;
  /** 出力先（1 件だけ完了したときのファイル、複数なら共通の出力先）。 */
  output: string | null;
}

/**
 * 前の状態で処理中・待ちだった仕事が全部終わったら、その結果を返す（通知 1 回分）。
 * 取り消しだけで終わったときは知らせない。
 */
export function batchFinished(
  previous: BatchView | null,
  next: BatchView | null,
): BatchFinish | null {
  if (!previous || !next) return null;
  const wasActive = new Set(
    previous.jobs.filter((job) => batchActiveState(job.state)).map((job) => job.id),
  );
  if (wasActive.size === 0) return null;
  if (next.jobs.some((job) => batchActiveState(job.state))) return null;
  const finished = next.jobs.filter((job) => wasActive.has(job.id));
  const completed = finished.filter((job) => job.state === "completed");
  const failed = finished.filter(
    (job) =>
      job.state === "failed" ||
      job.state === "unconfirmed" ||
      job.state === "interrupted" ||
      job.state === "needsInput",
  ).length;
  if (completed.length === 0 && failed === 0) return null;
  const output =
    completed.length === 1
      ? (completed[0]?.outputPath ?? completed[0]?.outputDir ?? null)
      : (completed[0]?.outputDir ?? null);
  return { completed: completed.length, failed, output };
}

/** バッチ完了の通知の題と本文。 */
export function batchFinishMessage(finish: BatchFinish): {
  title: string;
  body: string;
  level: "info" | "warning";
} {
  if (finish.failed === 0) {
    return {
      title: tr("windowStatus.batchFinishMessageTitle"),
      body:
        tr("windowStatus.batchFinishMessageBody", { completed: finish.completed }) +
        (finish.output ? tr("windowStatus.batchFinishMessageBody2", { output: finish.output }) : ""),
      level: "info",
    };
  }
  return {
    title: tr("windowStatus.batchFinishMessageTitle2"),
    body: tr("windowStatus.batchFinishMessageBody3", { completed: finish.completed, failed: finish.failed }),
    level: "warning",
  };
}

/**
 * 主のウィンドウを閉じる前に確かめること（無ければそのまま閉じる）。
 * 録音中・保存していない変更・保存中・バッチの処理中。
 */
export function closeBlockers(
  status: StatusView | null,
  batch: BatchView | null,
  /** 予約している録音の時刻（「13:00」）。 */
  reserved: string | null = null,
): string[] {
  const reasons: string[] = [];
  if (reserved) {
    reasons.push(tr("windowStatus.closeBlockersPush", { reserved }));
  }
  if (status && recordingActive(status.recording.state)) {
    reasons.push(tr("windowStatus.closeBlockersPush2"));
  }
  const save = status?.save.state;
  if (save === "dirty" || save === "failed") {
    reasons.push(tr("windowStatus.closeBlockersPush3"));
  } else if (save === "saving") {
    reasons.push(tr("windowStatus.closeBlockersPush4"));
  }
  const active = batch?.jobs.filter((job) => batchActiveState(job.state)).length ?? 0;
  if (active > 0) {
    reasons.push(tr("windowStatus.closeBlockersPush5", { active }));
  }
  return reasons;
}
