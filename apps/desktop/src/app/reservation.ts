// 録音の予約: 時刻の計算と、予約の時刻になったときの手順（画面に依らない部分）。
import { t } from "../locales/index.ts";
import type { Command, CommandResult, StatusView } from "@desktop-asr/contract";
import { recordingActive } from "./windowStatus.ts";

export interface Reservation {
  /** 始める時刻（1970 年からのミリ秒）。 */
  startAt: number;
  /** 録る長さ（分）。`null` なら自分で止める。 */
  minutes: number | null;
  /** 録音を始めた（終わりの時刻を待っている）。 */
  started?: boolean;
}

const MINUTE = 60_000;
/** 時刻を過ぎていても始めてよい遅れ（スリープから戻った・画面を作り直した）。 */
const LATE_LIMIT = 10 * MINUTE;
/** 選べる日数（今日から）。 */
export const RESERVE_DAYS = 7;
export const RESERVE_LENGTHS: readonly { minutes: number | null; label: string }[] = [
  { minutes: null, label: t("reservation.untilStopped") },
  { minutes: 30, label: t("reservation.minutes30") },
  { minutes: 60, label: t("reservation.hour1") },
  { minutes: 90, label: t("reservation.hour1Half") },
  { minutes: 120, label: t("reservation.hours2") },
  { minutes: 180, label: t("reservation.hours3") },
  { minutes: 240, label: t("reservation.hours4") },
  { minutes: 480, label: t("reservation.hours8") },
];

export function endOf(r: Reservation): number | null {
  return r.minutes === null ? null : r.startAt + r.minutes * MINUTE;
}

/** はじめに出す時刻: 5 分より先の、きりのよい 5 分。 */
export function defaultStart(now: number): number {
  const step = 5 * MINUTE;
  return Math.ceil((now + step) / step) * step;
}

/** `now` の日から `day` 日後の時刻。 */
export function startTime(now: number, day: number, hour: number, minute: number): number {
  const date = new Date(now);
  date.setDate(date.getDate() + day);
  date.setHours(hour, minute, 0, 0);
  return date.getTime();
}

/** `at` は `now` の日から何日後か。 */
export function dayOffset(now: number, at: number): number {
  const midnight = (t: number) => new Date(t).setHours(0, 0, 0, 0);
  return Math.round((midnight(at) - midnight(now)) / (24 * 60 * MINUTE));
}

const two = (n: number) => String(n).padStart(2, "0");

/** 「13:00」。今日でなければ「12/31 13:00」。 */
export function formatWhen(at: number, now: number): string {
  const d = new Date(at);
  const time = `${two(d.getHours())}:${two(d.getMinutes())}`;
  return dayOffset(now, at) === 0 ? time : `${d.getMonth() + 1}/${d.getDate()} ${time}`;
}

/** 予約の要約（「13:00 から 1 時間」）。 */
export function describeReservation(r: Reservation, now: number): string {
  const when = formatWhen(r.startAt, now);
  if (r.minutes === null) return t("reservation.summaryUntilStopped", { when });
  const length = RESERVE_LENGTHS.find((l) => l.minutes === r.minutes)?.label ?? t("reservation.describeReservationLength", { minutes: r.minutes });
  return t("reservation.summaryWithLength", { when, length });
}

/** 保存した予約を読む。壊れていれば無し。 */
export function parseReservation(raw: string | null): Reservation | null {
  try {
    const v = raw ? (JSON.parse(raw) as Partial<Reservation>) : null;
    if (!v || typeof v.startAt !== "number" || !Number.isFinite(v.startAt)) return null;
    const minutes = typeof v.minutes === "number" && v.minutes > 0 ? v.minutes : null;
    return { startAt: v.startAt, minutes, ...(v.started === true ? { started: true } : {}) };
  } catch {
    return null;
  }
}

/** 予約が今すべきこと。 */
export function reservationDue(r: Reservation, now: number): "wait" | "start" | "missed" | "stop" {
  const end = endOf(r);
  if (r.started) return end !== null && now >= end ? "stop" : "wait";
  if (now < r.startAt) return "wait";
  // 終わりが決まっていれば、残りがあるうちは始める。
  if (end !== null) return end - now >= MINUTE ? "start" : "missed";
  return now - r.startAt <= LATE_LIMIT ? "start" : "missed";
}

/** 次に知らせてほしい時刻（待つものが無ければ `null`）。 */
export function nextAlarm(r: Reservation | null): number | null {
  if (!r) return null;
  return r.started ? endOf(r) : r.startAt;
}

export interface ReservedStart {
  status: () => StatusView | null;
  /** 状態が条件を満たすまで待つ。 */
  waitFor: (predicate: (status: StatusView) => boolean) => Promise<StatusView>;
  run: (command: Command) => Promise<CommandResult>;
  /** 打っている途中の文字を文書へ入れる。 */
  commitDrafts: () => Promise<unknown>;
  /** 保存していない切り取りがある（保存すると音声を捨てるので、やめてから保存する）。 */
  trimmed: () => boolean;
  /** 動いている再認識の Job。 */
  jobs: () => string[];
  /** 保存先の無い文書を残しておくパス。 */
  rescuePath: () => Promise<string>;
}

export type ReservedResult = { ok: true; rescued: string | null } | { ok: false; reason: string };

/**
 * 予約の時刻に録音を始める。だれも見ていないかもしれないので、聞かずに進める。
 * 開いている文書の変更は失わない（保存先があれば保存し、無ければ書類のフォルダーに残す）。
 */
export async function startReserved(deps: ReservedStart): Promise<ReservedResult> {
  const fail = (reason: string): ReservedResult => ({ ok: false, reason });
  const status = deps.status();
  if (status && recordingActive(status.recording.state)) return fail(t("reservation.wasRecording"));
  await deps.commitDrafts();
  // 文字起こしの途中なら止める（後で続きから始められる）。
  const jobs = [status?.asr.jobId, ...deps.jobs()].filter((id): id is string => Boolean(id));
  for (const jobId of jobs) await deps.run({ type: "CancelJob", jobId });
  if (jobs.length > 0) {
    await deps.waitFor(({ asr }) => asr.state !== "running" && asr.state !== "cancelling");
  }
  if (deps.trimmed()) await deps.run({ type: "TrimAudio", keep: null });
  await deps.waitFor(({ save }) => save.state !== "saving");
  let rescued: string | null = null;
  let created = await deps.run({ type: "NewProject" });
  if (created.status === "rejected" && created.code === "UnsavedChanges") {
    const saved = await settle(deps, { type: "Save" });
    if (!saved) {
      rescued = await deps.rescuePath();
      if (!(await settle(deps, { type: "SaveAs", path: rescued }))) {
        return fail(t("reservation.openDocumentSaveFailed"));
      }
    }
    created = await deps.run({ type: "NewProject" });
  }
  if (created.status === "rejected") return fail(created.message);
  const started = await deps.run({ type: "StartRecording" });
  return started.status === "rejected" ? fail(started.message) : { ok: true, rescued };
}

/** 保存して、終わるまで待つ。保存できたか。 */
async function settle(deps: ReservedStart, command: Command): Promise<boolean> {
  if ((await deps.run(command)).status === "rejected") return false;
  return (await deps.waitFor(saveSettled())).save.state === "saved";
}

/** 保存が終わったか（受け付けた直後の、まだ始まっていない状態では待つ）。 */
export function saveSettled(): (status: StatusView) => boolean {
  let saving = false;
  return ({ save }) => {
    if (save.state === "saving") saving = true;
    return save.state === "saved" || save.state === "failed" || (saving && save.state === "dirty");
  };
}

/** 保存先の無い文書を残しておくときのファイル名。 */
export function rescueName(name: string, now: number): string {
  const d = new Date(now);
  const stamp = `${d.getFullYear()}${two(d.getMonth() + 1)}${two(d.getDate())}-${two(d.getHours())}${two(d.getMinutes())}${two(d.getSeconds())}`;
  return t("reservation.rescueName", { replace: name.replace(/\.[^.]+$/, ""), stamp });
}
