// S3-001: 停止の要求を受けただけで「停止した」と見せず、長引いたら音声の保全を知らせる。
import { describe, expect, it } from "vitest";
import { idleStatus } from "../backend/mock/scenarios.ts";
import { recordingLabel } from "./StatusBar.tsx";

const stopping = (persistence: "ok" | "failed") => {
  const status = idleStatus();
  status.recording = { ...status.recording, state: "stopping", persistence };
  return status;
};

describe("recordingLabel", () => {
  it("停止の直後は止めている途中として出す", () => {
    expect(recordingLabel(stopping("ok"), false)).toBe("録音を止めています");
  });

  it("長引いたら、書き込み済みで復旧できることを出す", () => {
    expect(recordingLabel(stopping("ok"), true)).toContain("書き込み済み");
  });

  it("書き込みに失敗しているときは保全済みと言わない", () => {
    const label = recordingLabel(stopping("failed"), true);
    expect(label).toContain("失敗");
    expect(label).not.toContain("書き込み済み");
  });

  it("停止後は録音停止", () => {
    expect(recordingLabel(idleStatus(), true)).toBe("録音停止");
  });

  it("マイクが変わった一時停止は、開き直し中と音待ちを分けて出す", () => {
    const status = idleStatus();
    status.recording = {
      ...status.recording,
      state: "paused",
      autoResume: "waitingForDevice",
    };
    expect(recordingLabel(status, false)).toContain("開き直しています");
    status.recording.autoResume = "waitingForSound";
    expect(recordingLabel(status, false)).toContain("音を検出したら自動で再開");
    status.recording.autoResume = undefined;
    expect(recordingLabel(status, false)).toContain("再開すると続けて録ります");
  });
});
