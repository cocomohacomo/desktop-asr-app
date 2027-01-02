import type { Command, CommandResult, StatusView } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import {
  dayOffset,
  defaultStart,
  describeReservation,
  formatWhen,
  nextAlarm,
  parseReservation,
  rescueName,
  reservationDue,
  saveSettled,
  startReserved,
  startTime,
} from "./reservation.ts";

const at = (h: number, m: number, day = 30) => new Date(2026, 11, day, h, m).getTime();
const now = at(12, 31);

describe("録音の予約の時刻", () => {
  it("5 分より先のきりのよい時刻から始め、日と時刻から組み立てる", () => {
    expect(defaultStart(now)).toBe(at(12, 40));
    expect(startTime(now, 1, 9, 5)).toBe(at(9, 5, 31));
    expect(startTime(now, 2, 0, 0)).toBe(new Date(2027, 0, 1).getTime());
    expect(dayOffset(now, at(0, 0, 31))).toBe(1);
    expect(formatWhen(at(13, 5), now)).toBe("13:05");
    expect(formatWhen(at(9, 0, 31), now)).toBe("12/31 9:00".replace("9:00", "09:00"));
    expect(describeReservation({ startAt: at(13, 0), minutes: 60 }, now)).toBe("13:00 から 1 時間録音");
    expect(describeReservation({ startAt: at(13, 0), minutes: null }, now)).toBe(
      "13:00 から自分で止めるまで録音",
    );
  });

  it("遅れても 10 分以内か、終わりまで残りがあれば始める", () => {
    const open = { startAt: at(13, 0), minutes: null };
    const hour = { startAt: at(13, 0), minutes: 60 };
    expect(reservationDue(open, at(12, 59))).toBe("wait");
    expect(reservationDue(open, at(13, 10))).toBe("start");
    expect(reservationDue(open, at(13, 11))).toBe("missed");
    expect(reservationDue(hour, at(13, 50))).toBe("start");
    expect(reservationDue(hour, at(14, 0))).toBe("missed");
    expect(reservationDue({ ...hour, started: true }, at(13, 59))).toBe("wait");
    expect(reservationDue({ ...hour, started: true }, at(14, 0))).toBe("stop");
    expect(nextAlarm(hour)).toBe(at(13, 0));
    expect(nextAlarm({ ...hour, started: true })).toBe(at(14, 0));
    expect(nextAlarm({ ...open, started: true })).toBeNull();
  });

  it("壊れた保存は捨てる", () => {
    expect(parseReservation('{"startAt":5,"minutes":30}')).toEqual({ startAt: 5, minutes: 30 });
    expect(parseReservation('{"startAt":5,"minutes":"x","started":true}')).toEqual({
      startAt: 5, minutes: null, started: true,
    });
    for (const raw of [null, "", "x", "{}", "3"]) expect(parseReservation(raw)).toBeNull();
    expect(rescueName("会議.wav", now)).toBe("会議_予約録音の前_20261230-123100.vdoc");
  });
});

describe("頼んだ保存の終わり", () => {
  const at = (state: string, lastSavedAt?: string) => ({ save: { state, lastSavedAt } }) as unknown as StatusView;

  it("前の保存の結果が残っているうちは待つ", () => {
    const failed = at("failed", "1");
    const settled = saveSettled(failed);
    expect(settled(failed)).toBe(false);
    expect(settled(at("saving", "1"))).toBe(false);
    expect(settled(at("dirty", "2"))).toBe(true);
    // 取り込んだ直後の、まだ保存していない文書。
    const fresh = at("saved");
    expect(saveSettled(fresh)(fresh)).toBe(false);
    expect(saveSettled(at("saved", "1"))(fresh)).toBe(false);
  });
  it("保存中を見ないまま終わっても分かる", () => {
    const before = at("saved", "1");
    expect(saveSettled(before)(at("saved", "2"))).toBe(true);
    expect(saveSettled(before)(at("failed", "1"))).toBe(true);
  });
});

describe("予約の時刻に始める", () => {
  const ok: CommandResult = { status: "accepted" };
  const no = (code: "UnsavedChanges" | "SaveLocationRequired" | "Locked"): CommandResult => ({
    status: "rejected", code, message: code,
  });
  /** 保存していない文書。`path` が無ければ保存先を求める。 */
  const setup = (init: { dirty?: boolean; path?: boolean; saveFails?: boolean; job?: string; recording?: boolean; trimmed?: boolean; refusals?: number; cancelAfter?: string }) => {
    const state = { ...init };
    let saves = 0;
    const sent: string[] = [];
    const status = () =>
      ({
        recording: { state: state.recording ? "recording" : "idle" },
        asr: { state: state.job ? "running" : "idle", jobId: state.job, resumable: false },
        save: { state: state.dirty ? (state.saveFails ? "failed" : "dirty") : "saved", lastSavedAt: `${saves}` },
      }) as unknown as StatusView;
    const run = async (command: Command): Promise<CommandResult> => {
      sent.push(command.type);
      if (command.type === "CancelJob") state.job = undefined;
      if (command.type === "TrimAudio") state.trimmed = false;
      if (command.type === "NewProject" && state.dirty) return no("UnsavedChanges");
      if (command.type === "Save" && !state.path) return no("SaveLocationRequired");
      if (command.type === "Save" || command.type === "SaveAs") {
        state.dirty = state.saveFails;
        if (!state.saveFails) saves += 1;
      }
      return ok;
    };
    const result = startReserved({
      status,
      run,
      waitFor: async (predicate) => {
        const s = status();
        if (!predicate(s)) throw new Error("終わらない");
        return s;
      },
      commitDrafts: async () => {
        sent.push("drafts");
        return sent.filter((s) => s === "drafts").length > (state.refusals ?? 0);
      },
      cancelled: () => state.cancelAfter !== undefined && sent.includes(state.cancelAfter),
      trimmed: () => Boolean(state.trimmed),
      jobs: () => [],
      rescuePath: async () => "/docs/x.vdoc",
    });
    return result.then((r) => ({ r, sent }));
  };

  it("変更が無ければ新しい文書で始め、保存先のある変更は保存する", async () => {
    expect(await setup({})).toEqual({
      r: { ok: true, rescued: null }, sent: ["drafts", "NewProject", "StartRecording"],
    });
    expect((await setup({ dirty: true, path: true })).sent).toEqual([
      "drafts", "NewProject", "Save", "NewProject", "StartRecording",
    ]);
  });
  it("保存先の無い変更は書類のフォルダーに残してから始める", async () => {
    const { r, sent } = await setup({ dirty: true });
    expect(r).toEqual({ ok: true, rescued: "/docs/x.vdoc" });
    expect(sent).toEqual(["drafts", "NewProject", "Save", "SaveAs", "NewProject", "StartRecording"]);
  });
  it("文字起こしを止め、切り取りはやめてから進む", async () => {
    expect((await setup({ job: "j", trimmed: true })).sent).toEqual([
      "drafts", "CancelJob", "TrimAudio", "NewProject", "StartRecording",
    ]);
  });
  it("打った文字を入れられなければ、止めるものを止めてからもう一度入れ、それでもだめなら始めない", async () => {
    expect((await setup({ job: "j", refusals: 1 })).sent).toEqual([
      "drafts", "CancelJob", "drafts", "NewProject", "StartRecording",
    ]);
    const { r, sent } = await setup({ refusals: 2 });
    expect(r.ok).toBe(false);
    expect(sent).toEqual(["drafts", "drafts"]);
  });
  it("始めるまでの間に取り消されたら、その先へ進まない", async () => {
    const cancelled = { ok: false, cancelled: true };
    expect(await setup({ cancelAfter: "drafts" })).toEqual({ r: cancelled, sent: ["drafts"] });
    const saving = await setup({ dirty: true, path: true, cancelAfter: "Save" });
    expect(saving).toEqual({ r: cancelled, sent: ["drafts", "NewProject", "Save"] });
    expect((await setup({ cancelAfter: "NewProject" })).sent).not.toContain("StartRecording");
  });
  it("録音中や、変更を残せないときは始めない", async () => {
    expect(await setup({ recording: true })).toEqual({ r: { ok: false, reason: "録音中でした" }, sent: [] });
    const failed = await setup({ dirty: true, saveFails: true });
    expect(failed.r.ok).toBe(false);
    expect(failed.sent).not.toContain("StartRecording");
  });
});
