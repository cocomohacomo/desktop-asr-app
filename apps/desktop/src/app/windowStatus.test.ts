import type { BatchJobView, BatchView, DocumentView, StatusView } from "@desktop-asr/contract";
import { describe, expect, it } from "vitest";
import { idleStatus } from "../backend/mock/scenarios.ts";
import {
  batchFinishMessage,
  batchFinished,
  closeBlockers,
  confirmedLines,
  taskbarStatus,
} from "./windowStatus.ts";

const RATE = 16_000;

const doc = (texts: [string, number][]): DocumentView => ({
  docRevision: 1,
  audio: null,
  chunks: [],
  speakers: [],
  locks: [],
  segments: texts.map(([text, end], i) => ({
    id: `s${i}`,
    text,
    start: end - RATE,
    end,
    timePrecision: "segment",
    chunkIds: ["c"],
    speakerSpans: [],
    language: null,
    editProtected: false,
    locked: false,
  })) as unknown as DocumentView["segments"],
});

const job = (id: string, state: BatchJobView["state"], outputPath: string | null = null): BatchJobView => ({
  id,
  inputPath: `C:/in/${id}.wav`,
  inputName: `${id}.wav`,
  outputDir: "C:/out",
  outputPath,
  state,
  stage: null,
  progress: { kind: "none" },
  error: null,
  attempts: 1,
});

const batch = (jobs: BatchJobView[], completed = 0, paused = false): BatchView => ({
  unavailable: null,
  paused,
  throttle: "full",
  lastOutputDir: null,
  jobs,
  completed,
  total: jobs.filter((j) => j.state !== "cancelled").length,
});

const recording = (state: StatusView["recording"]["state"]): StatusView => ({
  ...idleStatus(),
  recording: { state, persistence: "ok" },
});

describe("confirmedLines", () => {
  it("確定した文を時刻の順に並べ、空の発話は除く", () => {
    const d = doc([["二番目。", RATE * 3], ["一番目。", RATE * 2], ["  ", RATE * 9]]);
    expect(confirmedLines(d).map((l) => l.text)).toEqual(["一番目。", "二番目。"]);
    expect(confirmedLines(null)).toEqual([]);
  });

  it("長い録音では新しい文だけを残す", () => {
    const d = doc(Array.from({ length: 500 }, (_, i): [string, number] => [`${i}`, RATE * i]));
    const lines = confirmedLines(d);
    expect(lines).toHaveLength(200);
    expect(lines.at(-1)?.text).toBe("499");
  });
});

describe("taskbarStatus", () => {
  it("録音中は題に時間を出し、赤の印にする", () => {
    expect(taskbarStatus(recording("recording"), 75 * RATE, RATE, null)).toEqual({
      label: "● 録音中 01:15",
      minimizedLabel: "録音中 01:15",
      progress: "recording",
    });
    expect(taskbarStatus(recording("starting"), 0, RATE, null).progress).toBe("indeterminate");
  });

  it("一時停止中は止めた時間を出し、黄の印にする", () => {
    expect(taskbarStatus(recording("paused"), 75 * RATE, RATE, null)).toEqual({
      label: "⏸ 一時停止 01:15",
      minimizedLabel: "一時停止 01:15",
      progress: "paused",
      value: 100,
    });
  });

  it("録音より後にバッチの進み具合、何も無ければ消す", () => {
    const b = batch([job("a", "completed"), job("b", "running"), job("c", "queued")], 1);
    expect(taskbarStatus(idleStatus(), 0, RATE, b)).toEqual({
      label: "バッチ処理中 1/3",
      minimizedLabel: "バッチ処理中 1/3",
      progress: "normal",
      value: 33,
    });
    expect(taskbarStatus(idleStatus(), 0, RATE, batch([job("b", "running")], 0, true)).progress).toBe(
      "paused",
    );
    expect(taskbarStatus(recording("recording"), 0, RATE, b).progress).toBe("recording");
    expect(taskbarStatus(idleStatus(), 0, RATE, batch([job("a", "completed")], 1))).toEqual({
      label: null,
      minimizedLabel: "待機中",
      progress: "none",
    });
  });

  it("最小化した題には、文字起こし・保存・再生の状態も出す", () => {
    const label = (change: Partial<StatusView>, playing = false) =>
      taskbarStatus({ ...idleStatus(), ...change }, 0, RATE, null, playing).minimizedLabel;
    const asr = {
      state: "running",
      progress: { kind: "determinate", done: 42, total: 100 },
      resumable: false,
    } as const;
    expect(label({ asr })).toBe("文字起こし中 42%");
    expect(label({ save: { ...idleStatus().save, state: "saving" } }, true)).toBe("保存中");
    expect(label({}, true)).toBe("再生中");
    expect(label({ save: { ...idleStatus().save, state: "dirty" } })).toBe("未保存");
  });
});

describe("batchFinished", () => {
  it("処理中の仕事が全部終わったときに 1 回だけ結果を返す", () => {
    const running = batch([job("a", "completed", "C:/out/a.txt"), job("b", "running")], 1);
    const done = batch([job("a", "completed", "C:/out/a.txt"), job("b", "completed", "C:/out/b.txt")], 2);
    // a は前から完了していたので数えない（今回の区切りで終わった仕事だけ）。
    expect(batchFinished(running, done)).toEqual({ completed: 1, failed: 0, output: "C:/out/b.txt" });
    expect(batchFinished(done, done)).toBeNull();
    expect(batchFinished(null, done)).toBeNull();
  });

  it("まだ待ちがあれば知らせず、取り消しだけなら知らせない", () => {
    const two = batch([job("a", "running"), job("b", "queued")]);
    expect(batchFinished(two, batch([job("a", "completed"), job("b", "running")], 1))).toBeNull();
    expect(batchFinished(two, batch([job("a", "cancelled"), job("b", "cancelled")]))).toBeNull();
  });

  it("失敗があれば警告の文にする", () => {
    const finish = batchFinished(
      batch([job("a", "running"), job("b", "queued"), job("c", "queued")]),
      batch([job("a", "completed"), job("b", "failed"), job("c", "completed")], 2),
    );
    expect(finish).toEqual({ completed: 2, failed: 1, output: "C:/out" });
    const message = batchFinishMessage(finish!);
    expect(message.level).toBe("warning");
    expect(message.body).toContain("完了 2 件・失敗 1 件");
    expect(batchFinishMessage({ completed: 1, failed: 0, output: "C:/out/a.txt" }).body).toContain(
      "出力先: C:/out/a.txt",
    );
  });
});

describe("closeBlockers", () => {
  it("何も無ければ空（そのまま閉じる）", () => {
    expect(closeBlockers(idleStatus(), null)).toEqual([]);
    expect(closeBlockers(null, null)).toEqual([]);
  });

  it("録音中・未保存・バッチの残りを挙げる", () => {
    const status: StatusView = {
      ...recording("recording"),
      save: { state: "dirty" },
    };
    const reasons = closeBlockers(status, batch([job("a", "running"), job("b", "completed")]));
    expect(reasons).toHaveLength(3);
    expect(reasons[0]).toContain("録音中");
    expect(reasons[1]).toContain("保存していない");
    expect(reasons[2]).toContain("1 件");
  });
});
