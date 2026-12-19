import { describe, expect, it } from "vitest";
import {
  RECORDING_STOPPED_NOTE,
  nextRecordingNote,
} from "./recordingStatus.ts";

describe("録音停止の状態表示", () => {
  it("録音していない間は出さない", () => {
    expect(nextRecordingNote(null, "idle", null)).toBeNull();
    expect(nextRecordingNote("idle", "idle", null)).toBeNull();
  });

  it("録音が止まったら状態の文を出し、次の録音で消す", () => {
    expect(nextRecordingNote("recording", "stopping", null)).toBeNull();
    expect(nextRecordingNote("recording", "idle", null)).toBe(
      RECORDING_STOPPED_NOTE,
    );
    expect(nextRecordingNote("stopping", "idle", null)).toBe(
      RECORDING_STOPPED_NOTE,
    );
    const shown = RECORDING_STOPPED_NOTE;
    expect(nextRecordingNote("idle", "idle", shown)).toBe(shown);
    expect(nextRecordingNote("idle", "recording", shown)).toBeNull();
  });

  it("一時停止は停止として見せず、一時停止から止めたら出す", () => {
    expect(nextRecordingNote("recording", "paused", null)).toBeNull();
    expect(nextRecordingNote("paused", "recording", null)).toBeNull();
    expect(nextRecordingNote("paused", "idle", null)).toBe(
      RECORDING_STOPPED_NOTE,
    );
  });
});
