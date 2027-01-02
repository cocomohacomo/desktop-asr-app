import type { SegmentView } from "@desktop-asr/contract";
import { ENROLL_MAX_SECONDS, ENROLL_MIN_SECONDS, ENROLL_SNR_DB } from "./limits.ts";
import { tr } from "../i18n.ts";

type EnrollSegment = Pick<
  SegmentView,
  "start" | "end" | "timePrecision" | "speakerSpans" | "locked"
>;

/** 声紋登録に使う音声の条件（コアの品質検査と同じ。確認画面に出す）。 */
export const VOICEPRINT_CONDITIONS =
  tr("voiceprintEligibility.voiceprintConditions", { min: ENROLL_MIN_SECONDS, max: ENROLL_MAX_SECONDS, snr: ENROLL_SNR_DB });

/**
 * 選んだ発話から声紋を登録できない理由（登録できるなら `null`）。
 * 雑音・音割れ・無音を除いた長さは、音声を読むコアが登録のときに確かめて理由を知らせる。
 */
export function voiceprintEnrollBlocker(
  segment: EnrollSegment,
  sampleRate: number,
  hasAudio: boolean,
  readOnly: boolean,
): string | null {
  if (!hasAudio) return tr("voiceprintEligibility.voiceprintEnrollBlocker");
  if (readOnly) return tr("voiceprintEligibility.voiceprintEnrollBlocker2");
  if (segment.locked) return tr("voiceprintEligibility.voiceprintEnrollBlocker3");
  if (!Number.isFinite(sampleRate) || sampleRate <= 0) {
    return tr("voiceprintEligibility.voiceprintEnrollBlocker4");
  }
  if (segment.timePrecision !== "segment" || segment.end <= segment.start) {
    return tr("voiceprintEligibility.voiceprintEnrollBlocker5");
  }
  const seconds = (segment.end - segment.start) / sampleRate;
  if (seconds < ENROLL_MIN_SECONDS) {
    return tr("voiceprintEligibility.voiceprintEnrollBlocker6", { seconds: seconds.toFixed(1), min: ENROLL_MIN_SECONDS });
  }
  if (new Set(segment.speakerSpans.map((span) => span.speakerId)).size > 1) {
    return tr("voiceprintEligibility.voiceprintEnrollBlocker7");
  }
  return null;
}

/** Voiceprint enrollment requires an explicitly selected, precise single-speaker utterance. */
export function canEnrollVoiceprintFromSegment(
  segment: EnrollSegment,
  sampleRate: number,
  hasAudio: boolean,
  readOnly: boolean,
): boolean {
  return (
    voiceprintEnrollBlocker(segment, sampleRate, hasAudio, readOnly) === null
  );
}
