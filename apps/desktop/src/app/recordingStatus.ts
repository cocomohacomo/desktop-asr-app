import { t } from "../locales/index.ts";
import type { RecordingState } from "@desktop-asr/contract";

/** 録音を止めた直後に、状態欄へ出す文。文字起こしの発話にはしない。 */
export const RECORDING_STOPPED_NOTE = t("recordingStatus.recordingStoppedNote");

/**
 * 録音が idle に戻ったときだけ案内を出し、次に録音を始めたら消す。
 * まだ録音していないときの idle は案内を出さない。
 */
export function nextRecordingNote(
  previous: RecordingState | null,
  next: RecordingState | null,
  current: string | null,
): string | null {
  if (next === "recording" || next === "starting") return null;
  const wasActive =
    previous === "recording" ||
    previous === "paused" ||
    previous === "starting" ||
    previous === "stopping";
  if (wasActive && next === "idle") return RECORDING_STOPPED_NOTE;
  return current;
}
