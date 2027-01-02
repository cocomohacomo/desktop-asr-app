// 録音の予約: 時刻の計算と、予約の時刻になったときの手順（画面に依らない部分）。
import type { Command, CommandResult, StatusView } from "@desktop-asr/contract";
import { saveFailedSince } from "./trimSave.ts";
import { recordingActive } from "./windowStatus.ts";
import { tr } from "../i18n.ts";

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
  { minutes: null, label: tr("reservation.reserveLengthsLabel") },
  { minutes: 30, label: tr("reservation.reserveLengthsLabel2") },
  { minutes: 60, label: tr("reservation.reserveLengthsLabel3") },
  { minutes: 90, label: tr("reservation.reserveLengthsLabel4") },
  { minutes: 120, label: tr("reservation.reserveLengthsLabel5") },
  { minutes: 180, label: tr("reservation.reserveLengthsLabel6") },
  { minutes: 240, label: tr("reservation.reserveLengthsLabel7") },
  { minutes: 480, label: tr("reservation.reserveLengthsLabel8") },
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
  const length = RESERVE_LENGTHS.find((l) => l.minutes === r.minutes)?.label ?? tr("reservation.describeReservationLength", { minutes: r.minutes ?? "" });
  return tr("reservation.describeReservation2", { when: formatWhen(r.startAt, now), value: r.minutes === null ? length.replace(tr("reservation.describeReservationReplace"), tr("reservation.describeReservationReplace2")) : tr("reservation.describeReservation", { length }) });
}

/** 保存した予約を読む。壊れていれば無し。 */
export function parseReservation(raw: string | null): Reservation | null {
  try {
    const v = raw ? (JSON.parse(raw) as Partial<Reservation>) : null;
    if (!v || typeof v.startAt !== "number" || !Number.isFinite(v.startAt)) return null;
    const minutes = typeof v.minutes === "number" && Number.isFinite(v.minutes) && v.minutes > 0 ? v.minutes : null;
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
  /** 打っている途中の文字を文書へ入れる。断られたら false。 */
  commitDrafts: () => Promise<boolean>;
  /** 始めるまでの間に、予約が取り消された・変えられた。 */
  cancelled: () => boolean;
  /** 保存していない切り取りがある（保存すると音声を捨てるので、やめてから保存する）。 */
  trimmed: () => boolean;
  /** 動いている再認識の Job。 */
  jobs: () => string[];
  /** 保存先の無い文書を残しておくパス。 */
  rescuePath: () => Promise<string>;
}

export type ReservedResult = { ok: true; rescued: string | null } | { ok: false; reason: string } | { ok: false; cancelled: true };

/**
 * 予約の時刻に録音を始める。だれも見ていないかもしれないので、聞かずに進める。
 * 開いている文書の変更は失わない（保存先があれば保存し、無ければ書類のフォルダーに残す）。
 */
export async function startReserved(deps: ReservedStart): Promise<ReservedResult> {
  const fail = (reason: string): ReservedResult => ({ ok: false, reason });
  const status = deps.status();
  if (status && recordingActive(status.recording.state)) return fail(tr("reservation.startReservedFail"));
  let committed = await deps.commitDrafts();
  // 文字起こしの途中なら止める（後で続きから始められる）。
  const jobs = [status?.asr.jobId, ...deps.jobs()].filter((id): id is string => Boolean(id));
  for (const jobId of jobs) await deps.run({ type: "CancelJob", jobId });
  if (jobs.length > 0) {
    await deps.waitFor(({ asr }) => asr.state !== "running" && asr.state !== "cancelling");
  }
  if (deps.trimmed()) await deps.run({ type: "TrimAudio", keep: null });
  await deps.waitFor(({ save }) => save.state !== "saving");
  // 保存中・再認識中の発話には入れられない。どちらも終わったので、もう一度入れる。
  // それでも入らなければ、新しい文書へ移ると打った文字が消えるので、始めない。
  committed ||= await deps.commitDrafts();
  if (!committed) return fail(tr("reservation.startReservedDrafts"));
  if (deps.cancelled()) return { ok: false, cancelled: true };
  let rescued: string | null = null;
  let created = await deps.run({ type: "NewProject" });
  if (created.status === "rejected" && created.code === "UnsavedChanges") {
    const saved = await settle(deps, { type: "Save" });
    if (!saved) {
      rescued = await deps.rescuePath();
      if (!(await settle(deps, { type: "SaveAs", path: rescued }))) {
        return fail(tr("reservation.startReservedFail2"));
      }
    }
    if (deps.cancelled()) return { ok: false, cancelled: true };
    created = await deps.run({ type: "NewProject" });
  }
  if (created.status === "rejected") return fail(created.message);
  if (deps.cancelled()) return { ok: false, cancelled: true };
  const started = await deps.run({ type: "StartRecording" });
  return started.status === "rejected" ? fail(started.message) : { ok: true, rescued };
}

/** 保存して、終わるまで待つ。保存できたか。 */
async function settle(deps: ReservedStart, command: Command): Promise<boolean> {
  const before = deps.status();
  if ((await deps.run(command)).status === "rejected") return false;
  return (await deps.waitFor(saveSettled(before))).save.state === "saved";
}

/**
 * 今回の保存が終わったか。`before` は保存を頼む前の状態。受け付けた直後は、前の保存の結果（保存済み・失敗）が
 * まだ見えていることがあるので、それでは終わったとみなさない。
 */
export function saveSettled(before: StatusView | null): (status: StatusView) => boolean {
  let saving = false;
  return (status) => {
    const { state, lastSavedAt } = status.save;
    if (state === "saving") saving = true;
    else if (saving) return true;
    // 保存中の状態を見ないまま終わった。
    return state === "saved"
      ? Boolean(lastSavedAt) && lastSavedAt !== before?.save.lastSavedAt
      : saveFailedSince(status, before);
  };
}

/** 保存先の無い文書を残しておくときのファイル名。 */
export function rescueName(name: string, now: number): string {
  const d = new Date(now);
  const stamp = `${d.getFullYear()}${two(d.getMonth() + 1)}${two(d.getDate())}-${two(d.getHours())}${two(d.getMinutes())}${two(d.getSeconds())}`;
  return tr("reservation.rescueName", { name: name.replace(/\.[^.]+$/, ""), stamp });
}
