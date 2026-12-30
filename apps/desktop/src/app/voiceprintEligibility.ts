import { t } from "../locales/index.ts";
import type { SegmentView } from "@desktop-asr/contract";

type EnrollSegment = Pick<
  SegmentView,
  "start" | "end" | "timePrecision" | "speakerSpans" | "locked"
>;

/** 声紋登録に使う音声の条件（コアの品質検査と同じ。確認画面に出す）。 */
export const VOICEPRINT_CONDITIONS =
  t("voiceprintEligibility.voiceprintConditions");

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
  if (!hasAudio) return t("voiceprintEligibility.noAudio");
  if (readOnly) return t("voiceprintEligibility.readOnly");
  if (segment.locked) return t("voiceprintEligibility.reRecognizing");
  if (!Number.isFinite(sampleRate) || sampleRate <= 0) {
    return t("voiceprintEligibility.noSampleRate");
  }
  if (segment.timePrecision !== "segment" || segment.end <= segment.start) {
    return t("voiceprintEligibility.uncertainTime");
  }
  const seconds = (segment.end - segment.start) / sampleRate;
  if (seconds < 3) {
    return t("voiceprintEligibility.tooShort", { seconds: seconds.toFixed(1) });
  }
  if (new Set(segment.speakerSpans.map((span) => span.speakerId)).size > 1) {
    return t("voiceprintEligibility.multipleSpeakers");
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
