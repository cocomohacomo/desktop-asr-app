// 録音のミニウィンドウ・タスクバーの状態表示・バッチ完了の通知で使う、画面に依らない計算。
import type {
  BatchJobState,
  BatchView,
  DocumentView,
  PartialView,
  RecordingState,
  StatusView,
} from "@desktop-asr/contract";
import type { TaskbarStatus } from "../backend/Backend.ts";
import { formatShort } from "./format.ts";

/** 最新の 1 行（認識中の Partial があればそれ、無ければ最後に確定した発話）。 */
export interface LatestLine {
  text: string;
  /** 確定前（Partial）。 */
  pending: boolean;
}

export function latestLine(
  document: DocumentView | null,
  partial: PartialView | null,
): LatestLine | null {
  const draft = partial?.text.trim();
  if (draft) return { text: draft, pending: true };
  const segments = document?.segments ?? [];
  let last: (typeof segments)[number] | null = null;
  for (const segment of segments) {
    if (!segment.text.trim()) continue;
    if (!last || segment.end >= last.end) last = segment;
  }
  return last ? { text: last.text.trim(), pending: false } : null;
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
  idle: "待機中",
  starting: "録音を準備中",
  recording: "録音中",
  paused: "一時停止中",
  stopping: "録音を停止中",
  error: "録音エラー",
};

export function recordingWord(state: RecordingState): string {
  return RECORDING_WORDS[state];
}

function batchActiveState(state: BatchJobState): boolean {
  return state === "queued" || state === "running" || state === "publishing";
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
): TaskbarStatus {
  const recording = status?.recording.state ?? "idle";
  if (recording === "recording") {
    return {
      label: `● 録音中 ${formatShort(capturedUntil, rate)}`,
      progress: "recording",
    };
  }
  if (recording === "paused") {
    return {
      label: `⏸ 一時停止 ${formatShort(capturedUntil, rate)}`,
      progress: "paused",
      value: 100,
    };
  }
  if (recording === "starting" || recording === "stopping") {
    return { label: recordingWord(recording), progress: "indeterminate" };
  }
  if (recording === "error") {
    return { label: "録音エラー", progress: "paused", value: 100 };
  }
  const active = batch?.jobs.some((job) => batchActiveState(job.state)) ?? false;
  if (batch && active) {
    const done = batch.completed;
    const total = Math.max(batch.total, done);
    const label = `${batch.paused ? "バッチ一時停止" : "バッチ処理中"} ${done}/${total}`;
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
      title: "バッチ文字起こしが完了しました",
      body:
        `${finish.completed} 件の文字起こしが終わりました。` +
        (finish.output ? `\n出力先: ${finish.output}` : ""),
      level: "info",
    };
  }
  return {
    title: "バッチ文字起こしが終わりました（失敗あり）",
    body: `完了 ${finish.completed} 件・失敗 ${finish.failed} 件。失敗した仕事はバッチの画面からやり直せます。`,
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
): string[] {
  const reasons: string[] = [];
  if (status && recordingActive(status.recording.state)) {
    reasons.push("録音中です。終了すると録音を止めます。");
  }
  const save = status?.save.state;
  if (save === "dirty" || save === "failed") {
    reasons.push("保存していない変更があります。");
  } else if (save === "saving") {
    reasons.push("保存中です。");
  }
  const active = batch?.jobs.filter((job) => batchActiveState(job.state)).length ?? 0;
  if (active > 0) {
    reasons.push(`バッチ処理が ${active} 件残っています。終了すると中断します。`);
  }
  return reasons;
}
